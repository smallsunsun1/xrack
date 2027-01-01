//! The field codecs also handle deletion. The presence mask belongs to the
//! containing block, so even a field with a fixed default can be absent.
use crate::{
    Brush, ChoiceSnapshot, Color, Length, Percent, PropertyRef as Ref, PropertyValue as Input,
    StyledText, TextHorizontalAlignment, TextOverflow, TextVerticalAlignment, TextWrap, Value,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Dimension {
    #[default]
    Auto,
    Absolute(Length),
    Relative(Percent),
}

impl Dimension {
    /// Finite absolute control lengths. Percentages require layout bounds.
    pub fn pixels(self) -> Option<f32> {
        match self {
            Self::Absolute(Length(px)) if px.is_finite() => {
                Some(px.clamp(-1_000_000., 1_000_000.) as f32)
            }
            _ => None,
        }
    }
}
impl From<Length> for Dimension {
    fn from(length: Length) -> Self {
        Self::Absolute(length)
    }
}

impl From<Percent> for Dimension {
    fn from(percent: Percent) -> Self {
        Self::Relative(percent)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    pub x: Dimension,
    pub y: Dimension,
    pub width: Dimension,
    pub height: Dimension,
}

impl Geometry {
    pub(super) const EMPTY: Self = Self {
        x: Dimension::Auto,
        y: Dimension::Auto,
        width: Dimension::Auto,
        height: Dimension::Auto,
    };
}

/// Solid colors do not need a heap-allocated gradient payload.
#[derive(Clone, Debug, PartialEq)]
pub enum SurfacePaint {
    Solid(Color),
    Brush(Rc<Brush>),
}

impl SurfacePaint {
    pub fn color(&self) -> Option<Color> {
        match self {
            Self::Solid(color) => Some(*color),
            Self::Brush(brush) => match brush.as_ref() {
                Brush::Solid(color) => Some(*color),
                _ => None,
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum TextContent {
    #[default]
    Absent,
    Plain(Rc<String>),
    Styled(Rc<StyledText>),
}

impl TextContent {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Plain(text) => Some(text),
            Self::Styled(text) => Some(text.text()),
            Self::Absent => None,
        }
    }
}

pub(super) trait Slot: Sized {
    fn accepts(&self, input: &Input) -> bool;
    fn read(&self) -> Option<Ref<'_>>;
    fn decode(input: Input) -> Result<Self, Input>;
    fn encode(self) -> Option<Input>;
}

impl Slot for Dimension {
    fn accepts(&self, input: &Input) -> bool {
        matches!(input, Input::Length(_) | Input::Percent(_))
    }
    fn read(&self) -> Option<Ref<'_>> {
        match self {
            Self::Auto => None,
            Self::Absolute(px) => Some(Ref::Length(*px)),
            Self::Relative(pct) => Some(Ref::Percent(*pct)),
        }
    }

    fn decode(input: Input) -> Result<Self, Input> {
        match input {
            Input::Length(px) => Ok(Self::Absolute(px)),
            Input::Percent(pct) => Ok(Self::Relative(pct)),
            _ => Err(input),
        }
    }

    fn encode(self) -> Option<Input> {
        match self {
            Self::Auto => None,
            Self::Absolute(px) => Some(Input::Length(px)),
            Self::Relative(pct) => Some(Input::Percent(pct)),
        }
    }
}

impl Slot for Option<SurfacePaint> {
    fn accepts(&self, input: &Input) -> bool {
        matches!(input, Input::Brush(_) | Input::Color(_))
    }
    fn read(&self) -> Option<Ref<'_>> {
        Some(match self.as_ref()? {
            SurfacePaint::Solid(color) => Ref::Color(*color),
            SurfacePaint::Brush(brush) => Ref::Brush(brush),
        })
    }

    fn decode(input: Input) -> Result<Self, Input> {
        Ok(Some(match input {
            Input::Color(color) => SurfacePaint::Solid(color),
            Input::Brush(brush) => SurfacePaint::Brush(brush),
            _ => return Err(input),
        }))
    }

    fn encode(self) -> Option<Input> {
        Some(match self? {
            SurfacePaint::Solid(color) => Input::Color(color),
            SurfacePaint::Brush(brush) => Input::Brush(brush),
        })
    }
}

impl Slot for TextContent {
    fn accepts(&self, input: &Input) -> bool {
        matches!(input, Input::String(_) | Input::StyledText(_))
    }
    fn read(&self) -> Option<Ref<'_>> {
        match self {
            Self::Absent => None,
            Self::Plain(text) => Some(Ref::String(text)),
            Self::Styled(text) => Some(Ref::StyledText(text)),
        }
    }

    fn decode(input: Input) -> Result<Self, Input> {
        match input {
            Input::String(text) => Ok(Self::Plain(text)),
            Input::StyledText(text) => Ok(Self::Styled(text)),
            _ => Err(input),
        }
    }

    fn encode(self) -> Option<Input> {
        match self {
            Self::Absent => None,
            Self::Plain(text) => Some(Input::String(text)),
            Self::Styled(text) => Some(Input::StyledText(text)),
        }
    }
}

impl Slot for Option<Rc<ChoiceSnapshot>> {
    fn accepts(&self, input: &Input) -> bool {
        matches!(input, Input::StringList(_) | Input::Choice(_))
    }
    fn read(&self) -> Option<Ref<'_>> {
        Some(self.as_deref()?.property_ref())
    }
    fn decode(input: Input) -> Result<Self, Input> {
        match input {
            Input::StringList(labels) => Ok(Some(Rc::new(ChoiceSnapshot::strings(
                Rc::unwrap_or_clone(labels),
                None,
            )))),
            Input::Choice(snapshot) => Ok(Some(snapshot)),
            _ => Err(input),
        }
    }
    fn encode(self) -> Option<Input> {
        self.map(Input::Choice)
    }
}

// A value role can hold an open-ended record field type. Only that field
// needs to retain a dynamic value after validation.
impl Slot for Option<Rc<Value>> {
    fn accepts(&self, input: &Input) -> bool {
        input.is_expression_input()
    }
    fn read(&self) -> Option<Ref<'_>> {
        Some(self.as_deref()?.property_ref())
    }
    fn decode(input: Input) -> Result<Self, Input> {
        if !input.is_expression_input() {
            return Err(input);
        }
        Ok(input.into_value().map(Rc::new))
    }
    fn encode(self) -> Option<Input> {
        self.map(|v| Input::from_expression(Rc::unwrap_or_clone(v)))
    }
}

macro_rules! scalar {
    ($ty:ty, $variant:ident) => {
        impl Slot for $ty {
            fn accepts(&self, input: &Input) -> bool {
                matches!(input, Input::$variant(_))
            }
            fn read(&self) -> Option<Ref<'_>> {
                Some(Ref::$variant(*self))
            }
            fn decode(input: Input) -> Result<Self, Input> {
                match input {
                    Input::$variant(v) => Ok(v),
                    _ => Err(input),
                }
            }
            fn encode(self) -> Option<Input> {
                Some(Input::$variant(self))
            }
        }
        impl Slot for Option<$ty> {
            fn accepts(&self, input: &Input) -> bool {
                matches!(input, Input::$variant(_))
            }
            fn read(&self) -> Option<Ref<'_>> {
                self.map(Ref::$variant)
            }
            fn decode(input: Input) -> Result<Self, Input> {
                <$ty>::decode(input).map(Some)
            }
            fn encode(self) -> Option<Input> {
                self.map(Input::$variant)
            }
        }
    };
}
scalar!(bool, Bool);
scalar!(f64, Float);
scalar!(i64, Int);
scalar!(Color, Color);

impl Slot for Option<Rc<String>> {
    fn accepts(&self, input: &Input) -> bool {
        matches!(input, Input::String(_))
    }
    fn read(&self) -> Option<Ref<'_>> {
        self.as_deref().map(Ref::String)
    }
    fn decode(input: Input) -> Result<Self, Input> {
        match input {
            Input::String(text) => Ok(Some(text)),
            _ => Err(input),
        }
    }
    fn encode(self) -> Option<Input> {
        self.map(Input::String)
    }
}

macro_rules! enumeration {
    ($($ty:ident),*) => {$(
        impl Slot for Option<$ty> {
            fn accepts(&self,input:&Input)->bool{matches!(input,Input::$ty(_))}
            fn read(&self) -> Option<Ref<'_>> { self.as_ref().map(Ref::$ty) }
            fn decode(input: Input) -> Result<Self, Input> {
                match input { Input::$ty(v) => Ok(Some(v)), _ => Err(input) }
            }
            fn encode(self) -> Option<Input> { self.map(Into::into) }
        }

    )*};
}
enumeration!(
    TextWrap,
    TextOverflow,
    TextHorizontalAlignment,
    TextVerticalAlignment
);

impl From<ChoiceSnapshot> for Input {
    fn from(snapshot: ChoiceSnapshot) -> Self {
        Self::Choice(Rc::new(snapshot))
    }
}
