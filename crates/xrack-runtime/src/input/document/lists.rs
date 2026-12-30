//! Derived marker text never occupies a caret position in a structured list.
use super::{ParagraphStyle, StyledParagraph, StyledText};
use std::fmt;

/// The optional starting number restarts a sequence at this item. Following
/// numbered items on the same level derive their values in source order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Numbered { start: Option<u32> },
    Task { checked: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub kind: ListKind,
    pub depth: u8,
}

impl ListItem {
    pub const MAX_DEPTH: u8 = 8;
    pub const fn new(kind: ListKind) -> Self {
        Self { kind, depth: 1 }
    }
    pub(super) fn continuation(self) -> Self {
        Self {
            kind: match self.kind {
                ListKind::Task { .. } => ListKind::Task { checked: false },
                ListKind::Numbered { .. } => ListKind::Numbered { start: None },
                ListKind::Bullet => ListKind::Bullet,
            },
            ..self
        }
    }
}

impl ParagraphStyle {
    /// Return the style of an untouched item after inserting whole lines
    /// before it. Its contents (including a check) stay with it, while an
    /// ordered sequence now starts on the newly inserted first line.
    pub(super) fn after_prepend(mut self) -> Self {
        if let Some(item) = &mut self.list
            && let ListKind::Numbered { start } = &mut item.kind
        {
            *start = None;
        }
        self
    }

    pub(super) fn prepended(mut self) -> Self {
        if let Some(item) = &mut self.list
            && let ListKind::Task { checked } = &mut item.kind
        {
            *checked = false;
        }
        self
    }

    /// Deleting the first items does not discard an explicit start (e.g. 9).
    /// Do not take a number from a different list across a break or restart.
    pub(super) fn after_deleting_items(
        mut self,
        first: Self,
        middle: impl Iterator<Item = Self>,
    ) -> Self {
        let (
            Some(ListItem {
                depth,
                kind:
                    ListKind::Numbered {
                        start: Some(number),
                    },
            }),
            Some(ListItem {
                depth: last,
                kind: ListKind::Numbered { start: slot @ None },
            }),
        ) = (first.list, &mut self.list)
        else {
            return self;
        };
        if depth == *last {
            let mut number = number;
            for line in middle {
                match line.list {
                    Some(item) if item.depth > depth => continue,
                    Some(ListItem {
                        depth: d,
                        kind: ListKind::Numbered { start },
                    }) if d == depth => {
                        number = start.unwrap_or(number);
                    }
                    _ => return self,
                }
            }
            *slot = Some(number);
        }
        self
    }
}

/// The marker style is independent of the counter and of the nesting level.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum ListStyle {
    #[default]
    Default,
    Circle,
    Square,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}
impl ListStyle {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim() {
            "1" | "decimal" | "disc" => Self::Default,
            "a" | "lower-alpha" | "lower-latin" => Self::LowerAlpha,
            "A" | "upper-alpha" | "upper-latin" => Self::UpperAlpha,
            "i" | "lower-roman" => Self::LowerRoman,
            "I" | "upper-roman" => Self::UpperRoman,
            "circle" => Self::Circle,
            "square" => Self::Square,
            _ => return None,
        })
    }
    pub fn html(self) -> Option<&'static str> {
        Some(match self {
            Self::Default => return None,
            Self::Circle => "circle",
            Self::Square => "square",
            Self::UpperAlpha => "A",
            Self::LowerAlpha => "a",
            Self::UpperRoman => "I",
            Self::LowerRoman => "i",
        })
    }
    pub(crate) fn accepts(self, numbered: bool) -> bool {
        self == Self::Default || numbered != matches!(self, Self::Circle | Self::Square)
    }
    fn render(self, mut n: u32, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self == Self::Circle {
            return f.write_str("◦");
        }
        if self == Self::Square {
            return f.write_str("▪");
        }
        if n == 0 || self == Self::Default {
            return write!(f, "{n}.");
        }
        if matches!(self, Self::UpperAlpha | Self::LowerAlpha) {
            let mut digits = [0u8; 7];
            let mut count = 0;
            let base = if self == Self::UpperAlpha { b'A' } else { b'a' };
            while n > 0 {
                n -= 1;
                digits[count] = base + (n % 26) as u8;
                count += 1;
                n /= 26;
            }
            for digit in digits[..count].iter().rev() {
                write!(f, "{}", char::from(*digit))?;
            }
        } else {
            if n > 3999 {
                return write!(f, "{n}.");
            }
            for (value, letters) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= value {
                    n -= value;
                    for ch in letters.chars() {
                        write!(
                            f,
                            "{}",
                            if self == Self::UpperRoman {
                                ch
                            } else {
                                ch.to_ascii_lowercase()
                            }
                        )?;
                    }
                }
            }
        }
        f.write_str(".")
    }
}

/// A marker resolved for the current immutable snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListMarker {
    Bullet,
    Numbered(u32),
    Styled(ListStyle, u32),
    Task(bool),
}

impl fmt::Display for ListMarker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bullet => f.write_str("•"),
            Self::Styled(style, n) => style.render(*n, f),
            Self::Numbered(value) => write!(f, "{value}."),
            Self::Task(true) => f.write_str("☑"),
            Self::Task(false) => f.write_str("☐"),
        }
    }
}

pub(crate) fn list_numbers(text: &str, paragraphs: &[StyledParagraph]) -> Box<[u32]> {
    let mut levels = [None::<u32>; ListItem::MAX_DEPTH as usize];
    let mut last_end = None;
    let mut last_cell = None;
    paragraphs
        .iter()
        .map(|p| {
            let same = last_cell == p.style.cell;
            last_cell = p.style.cell;
            if !same
                || !last_end.is_some_and(|end| {
                    matches!(
                        text.get(end..p.start),
                        Some("\r" | "\n" | "\r\n" | "\u{2029}")
                    )
                })
            {
                levels.fill(None);
            }
            let Some(item) = p.style.list else {
                last_end = None;
                return 0;
            };
            last_end = Some(p.end);
            let depth = item.depth.clamp(1, ListItem::MAX_DEPTH) as usize;
            levels[depth..].fill(None);
            let counter = &mut levels[depth - 1];
            *counter =
                if let ListKind::Numbered { start } = item.kind {
                    Some(start.unwrap_or_else(|| {
                        counter.map_or(1, |previous| previous.saturating_add(1))
                    }))
                } else {
                    None
                };
            counter.unwrap_or_default()
        })
        .collect()
}

impl StyledText {
    pub fn list_marker_at(&self, offset: usize) -> Option<ListMarker> {
        let paragraphs = self.paragraphs();
        let index = paragraphs.partition_point(|p| p.end < offset);
        let item = paragraphs
            .get(index)
            .filter(|p| p.start <= offset)?
            .style
            .list?;
        let format = paragraphs[index].style.list_style;
        Some(match item.kind {
            _ if format != ListStyle::Default => {
                ListMarker::Styled(format, self.list_number(index))
            }
            ListKind::Bullet => ListMarker::Bullet,
            ListKind::Task { checked } => ListMarker::Task(checked),
            ListKind::Numbered { .. } => ListMarker::Numbered(self.list_number(index)),
        })
    }
}
