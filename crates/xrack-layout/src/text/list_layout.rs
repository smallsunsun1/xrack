//! List gutters are visual geometry. Their markers have no UTF-8 offsets
//! in the editable string and do not become extra caret stops.
use std::sync::Arc;
use unicode_bidi::{Direction, get_base_direction};
use xrack_runtime::{ListItem, ListMarker, StyledText};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListLayout(Option<Arc<[Row]>>);

#[derive(Clone, Debug, PartialEq)]
struct Row {
    start: usize,
    end: usize,
    label: ListMarker,
    depth: u8,
    marker_width: f32,
    rtl: bool,
    gutter: f32,
    gap: f32,
}

impl ListLayout {
    /// Task boxes are drawn as paths. Emoji fallback must never change the
    /// indentation or line breaks when a check is toggled.
    pub fn task_width(body_size: f32) -> f32 {
        body_size * 0.78
    }

    /// A common column per level keeps one- and two-digit numbers aligned.
    pub fn measure(
        document: &StyledText,
        body_size: f32,
        mut width: impl FnMut(&str) -> f32,
    ) -> Self {
        let mut columns = [body_size * 1.6; ListItem::MAX_DEPTH as usize];
        let gap = body_size * 0.42;
        let mut rows = Vec::new();
        for p in document.paragraphs() {
            let Some(item) = p.style.list else { continue };
            let Some(label) = document.list_marker_at(p.start) else {
                continue;
            };
            let depth = item.depth.clamp(1, ListItem::MAX_DEPTH);
            let marker_width = match label {
                ListMarker::Task(_) => Self::task_width(body_size),
                _ => width(&label.to_string()).max(0.),
            };
            let col = &mut columns[usize::from(depth) - 1];
            *col = col.max(marker_width + gap + body_size * 0.15);
            let rtl = p.style.direction.map_or_else(
                || get_base_direction(&document.text()[p.start..p.end]) == Direction::Rtl,
                |dir| dir == xrack_runtime::LayoutDirection::RightToLeft,
            );
            rows.push(Row {
                start: p.start,
                end: p.end,
                label,
                depth,
                marker_width,
                rtl,
                gutter: 0.,
                gap,
            });
        }
        if rows.is_empty() {
            return Self::default();
        }
        for row in &mut rows {
            row.gutter = columns[..usize::from(row.depth)].iter().sum();
        }
        Self(Some(rows.into()))
    }

    fn row(&self, offset: usize) -> Option<&Row> {
        let rows = self.0.as_ref()?;
        rows.get(rows.partition_point(|row| row.end < offset))
            .filter(|row| row.start <= offset)
    }

    pub fn gutter(&self, offset: usize) -> f32 {
        self.row(offset).map_or(0., |r| r.gutter)
    }
    pub(crate) fn leading(&self, offset: usize) -> f32 {
        self.row(offset).filter(|r| !r.rtl).map_or(0., |r| r.gutter)
    }
    pub(crate) fn marker(&self, offset: usize) -> Option<MarkerPlacement> {
        let row = self.row(offset).filter(|r| r.start == offset)?;
        Some(MarkerPlacement {
            label: row.label,
            rtl: row.rtl,
            gutter: row.gutter,
            shift: if row.rtl {
                row.gap
            } else {
                row.gutter - row.gap - row.marker_width
            },
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MarkerPlacement {
    pub label: ListMarker,
    pub rtl: bool,
    pub gutter: f32,
    pub shift: f32,
}
