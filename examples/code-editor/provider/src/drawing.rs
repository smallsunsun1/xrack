use super::*;
use unicode_segmentation::UnicodeSegmentation;
use xrack::CustomItemDrawing;

pub(super) const HEADER: f32 = 50.;
pub(super) const LEFT: f32 = 68.;
pub(super) const CELL: f32 = 10.;
pub(super) const LEADING: f32 = 24.;
fn text(node: &mut PaintNode, x: f32, y: f32, value: &str, tint: Color, size: f32) {
    node.push(CustomItemDrawing::MonospaceText {
        origin: [x, y],
        text: value.into(),
        size,
        color: tint,
    });
}
impl CodeEditor {
    pub(super) fn caret_rect(&self) -> CustomItemRect {
        let (line, col) = self.position();
        let mark = self
            .marked
            .get(..self.marked_cursor)
            .unwrap_or_default()
            .graphemes(true)
            .count();
        CustomItemRect::new(
            LEFT + CELL * ((col + mark) as f32 - self.column as f32),
            HEADER + LEADING * (line as f32 - self.first as f32),
            1.5,
            LEADING - 2.,
        )
    }
    pub(super) fn draw(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
        node.clear();
        let style = self.style.get();
        let dark = style.tone == EditorTone::Dark;
        let (bg, fg, sub, current, selection, keyword) = if dark {
            (
                0x111c2bff, 0xe0eaf7ff, 0x8095b0ff, 0x19293eff, 0x254c70ff, 0xf7b489ff,
            )
        } else {
            (
                0xfafbfaff, 0x19273aff, 0x567086ff, 0xeaf2faff, 0xc4d9f4ff, 0xa14118ff,
            )
        };
        node.fill(cx.bounds, Color(bg));
        let (active, _) = self.position();
        let width = cx.bounds.width;
        let rows = ((cx.bounds.height - HEADER) / LEADING).ceil() as usize;
        let cols = ((width - LEFT) / CELL).ceil() as usize;
        let marks = self.bookmarks.get().snapshot();
        let notes = self.notes.snapshot();
        for line in self.first..(self.first + rows).min(self.document.paragraph_count()) {
            let value = self.document.paragraph(line).unwrap_or_default();
            let y = HEADER + LEADING * (line - self.first) as f32;
            if line == active {
                node.fill(CustomItemRect::new(0., y, width, LEADING), Color(current));
            }
            if marks.contains(&(line as i64 + 1)) {
                node.fill(CustomItemRect::new(5., y + 4., 4., 16.), style.accent);
            }
            if let Some(note) = notes.iter().find(|note| note.line == line as i64 + 1) {
                text(
                    node,
                    (width - 210.).max(LEFT),
                    y + 2.,
                    &note.message,
                    style.accent,
                    14.,
                );
            }
            text(node, 18., y + 3., &(line + 1).to_string(), Color(sub), 14.);
            let base = self.document.line_offset(line).unwrap_or_default();
            let comment = value.find("//").unwrap_or(usize::MAX);
            let mut quoted = false;
            for (column, (byte, g)) in value
                .grapheme_indices(true)
                .enumerate()
                .take(self.column + cols)
            {
                if g == "\"" {
                    quoted = !quoted;
                }
                if column < self.column {
                    continue;
                }
                let x = LEFT + CELL * (column - self.column) as f32;
                if (self.anchor.min(self.caret)..self.anchor.max(self.caret))
                    .contains(&(byte + base))
                {
                    node.fill(CustomItemRect::new(x, y, CELL, LEADING), Color(selection));
                }
                let ink = if byte >= comment {
                    Color(sub)
                } else if quoted || g == "\"" {
                    style.accent
                } else if "{}()[]!?=".contains(g) {
                    Color(keyword)
                } else {
                    Color(fg)
                };
                if !g.trim().is_empty() {
                    text(node, x, y + 2., g, ink, 16.);
                }
            }
        }
        node.fill(
            CustomItemRect::new(50., HEADER, 1., (cx.bounds.height - HEADER).max(0.)),
            Color(sub & 0xffffff40),
        );
        let caret = self.caret_rect();
        if !self.marked.is_empty() {
            let start = caret.x
                - CELL
                    * self
                        .marked
                        .get(..self.marked_cursor)
                        .unwrap_or_default()
                        .graphemes(true)
                        .count() as f32;
            let w = CELL * self.marked.graphemes(true).count() as f32;
            node.fill(
                CustomItemRect::new(start, caret.y, w, LEADING),
                Color(current),
            );
            text(node, start, caret.y + 2., &self.marked, style.accent, 16.);
            node.fill(
                CustomItemRect::new(start, caret.y + LEADING - 2., w, 1.),
                style.accent,
            );
        }
        if self.focused && caret.y >= HEADER {
            node.fill(caret, style.accent);
        }
    }
}
