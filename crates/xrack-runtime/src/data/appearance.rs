use crate::Color;
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageFit {
    Fill,
    #[default]
    Contain,
    Cover,
    Preserve,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageTileMode {
    #[default]
    Stretch,
    Repeat,
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageHorizontalAlignment {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageVerticalAlignment {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageRendering {
    #[default]
    Smooth,
    Pixelated,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonDisplay {
    IconOnly,
    TextOnly,
    #[default]
    TextBesideIcon,
    TextUnderIcon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutAlignment {
    #[default]
    Stretch,
    Center,
    Start,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrossAxisAlignment {
    #[default]
    Auto,
    Stretch,
    Start,
    End,
    Center,
    Baseline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlickDirection {
    #[default]
    Both,
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlickBoundsBehavior {
    #[default]
    StopAtBounds,
    DragOverBounds,
    OvershootBounds,
    DragAndOvershootBounds,
}

impl FlickBoundsBehavior {
    pub fn allows_overshoot(self, flick: bool) -> bool {
        matches!(
            (self, flick),
            (Self::DragAndOvershootBounds, _)
                | (Self::DragOverBounds, false)
                | (Self::OvershootBounds, true)
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlickBoundsMovement {
    #[default]
    FollowBoundsBehavior,
    StopAtBounds,
}

impl FlickDirection {
    pub fn allows(self, axis: Orientation) -> bool {
        matches!(
            (self, axis),
            (Self::Both, _)
                | (Self::Horizontal, Orientation::Horizontal)
                | (Self::Vertical, Orientation::Vertical)
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutDirection {
    #[default]
    LeftToRight,
    RightToLeft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexboxLayoutDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexboxLayoutWrap {
    #[default]
    Wrap,
    NoWrap,
    WrapReverse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerEdge {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollBarPolicy {
    #[default]
    AsNeeded,
    AlwaysOn,
    AlwaysOff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextWrap {
    #[default]
    WordWrap,
    NoWrap,
    CharWrap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseSelectionMode {
    #[default]
    Characters,
    Words,
    Caret,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextHorizontalAlignment {
    #[default]
    Start,
    End,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextVerticalAlignment {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextOverflow {
    #[default]
    Clip,
    Elide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    #[default]
    Unchecked,
    PartiallyChecked,
    Checked,
}

impl From<bool> for CheckState {
    fn from(checked: bool) -> Self {
        if checked {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

impl CheckState {
    pub fn next(self, tristate: bool) -> Self {
        match self {
            Self::Checked => Self::Unchecked,
            Self::Unchecked if tristate => Self::PartiallyChecked,
            _ => Self::Checked,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub color: Color,
    /// Position along the gradient in the range 0.0 to 1.0.
    pub offset: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    Solid(Color),
    Linear {
        angle_degrees: f64,
        stops: Arc<[GradientStop]>,
    },
    Radial {
        stops: Arc<[GradientStop]>,
    },
}

impl Brush {
    /// A Canvas gradient whose default colors are supplied until its first stop is set.
    #[doc(hidden)]
    pub fn canvas_gradient() -> Self {
        Self::Linear {
            angle_degrees: 0.0,
            stops: Arc::from([]),
        }
    }

    #[doc(hidden)]
    pub fn with_canvas_stop(self, offset: f64, color: Color) -> Self {
        if !(0.0..=1.0).contains(&offset) {
            return self;
        }
        let stops_with_replacement = |stops: &[GradientStop]| -> Arc<[GradientStop]> {
            let start = stops.partition_point(|stop| stop.offset < offset);
            let end = stops.partition_point(|stop| stop.offset <= offset);
            let mut updated = Vec::with_capacity(stops.len() - (end - start) + 1);
            updated.extend_from_slice(&stops[..start]);
            updated.push(GradientStop { offset, color });
            updated.extend_from_slice(&stops[end..]);
            updated.into()
        };
        match self {
            Self::Linear {
                angle_degrees,
                stops,
            } => Self::Linear {
                angle_degrees,
                stops: stops_with_replacement(&stops),
            },
            Self::Radial { stops } => Self::Radial {
                stops: stops_with_replacement(&stops),
            },
            Self::Solid(_) => self,
        }
    }
}

impl Default for Brush {
    fn default() -> Self {
        Self::Solid(Color::default())
    }
}

/// Priority of accessibility announcements for changes to a text label.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccessibleLive {
    #[default]
    Off,
    Polite,
    Assertive,
}

/// A string fragment consumed by generated concatenation code.
#[doc(hidden)]
pub enum TextFragment<'a> {
    Static(&'a str),
    Owned(String),
    Shared(Rc<String>),
}

impl AsRef<str> for TextFragment<'_> {
    fn as_ref(&self) -> &str {
        match self {
            Self::Static(value) => value,
            Self::Owned(value) => value,
            Self::Shared(value) => value.as_str(),
        }
    }
}

/// Join already evaluated fragments using a single allocation for the result.
#[doc(hidden)]
pub fn concat_text<T: AsRef<str>>(parts: impl AsRef<[T]>) -> String {
    let parts = parts.as_ref();
    let mut result = String::with_capacity(parts.iter().map(|part| part.as_ref().len()).sum());
    for part in parts {
        result.push_str(part.as_ref());
    }
    result
}
/// Window placement and rendering preference for a 3D viewport.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneViewRenderMode {
    #[default]
    Offscreen,
    Inline,
    Underlay,
    Overlay,
}

impl SceneViewRenderMode {
    pub const fn window_layer(self) -> i8 {
        match self {
            Self::Underlay => -1,
            Self::Offscreen | Self::Inline => 0,
            Self::Overlay => 1,
        }
    }
}
