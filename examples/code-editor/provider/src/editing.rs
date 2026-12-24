use super::*;
use unicode_segmentation::UnicodeSegmentation;
use xrack::{KeyEvent, PointerEvent, PointerEventKind, TextClientEvent};

impl CodeEditor {
    pub(super) fn position(&self) -> (usize, usize) {
        let (row, byte) = self.document.line_column(self.caret).unwrap_or_default();
        let col = self
            .document
            .paragraph(row)
            .and_then(|line| line.get(..byte))
            .map_or(0, |s| s.graphemes(true).count());
        (row, col)
    }
    fn at(&self, row: usize, col: usize) -> usize {
        let row = row.min(self.document.paragraph_count() - 1);
        let text = self.document.paragraph(row).unwrap_or_default();
        self.document.line_offset(row).unwrap_or_default()
            + text
                .grapheme_indices(true)
                .nth(col)
                .map_or(text.len(), |(i, _)| i)
    }
    fn select(&mut self, anchor: usize, focus: usize) -> bool {
        if self.document.line_column(anchor).is_none() || self.document.line_column(focus).is_none()
        {
            return false;
        }
        self.anchor = anchor;
        self.caret = focus;
        self.marked.clear();
        true
    }
    pub(super) fn pointer(&mut self, p: &PointerEvent) -> bool {
        if p.kind == PointerEventKind::Down {
            self.dragging = true;
        }
        if p.kind == PointerEventKind::Cancel {
            self.dragging = false;
            return false;
        }
        if !self.dragging {
            return false;
        }
        let row =
            self.first + ((p.y.0 as f32 - drawing::HEADER) / drawing::LEADING).floor() as usize;
        let col = self.column + ((p.x.0 as f32 - drawing::LEFT) / drawing::CELL).round() as usize;
        let at = self.at(row, col);
        if p.kind == PointerEventKind::Up {
            self.dragging = false;
        }
        self.select(
            if p.kind == PointerEventKind::Down && !p.modifiers.shift {
                at
            } else {
                self.anchor
            },
            at,
        )
    }
    fn replace(&mut self, start: usize, end: usize, text: &str) -> bool {
        if self.locked {
            return false;
        }
        let old = self.document.len();
        if self.document.replace_range(start..end, text).is_err() {
            return false;
        }
        let mut caret = self.document.len() - (old - end);
        while caret < self.document.len() && self.document.line_column(caret).is_none() {
            caret += 1;
        }
        self.select(caret, caret)
    }
    pub(super) fn edit(&mut self, event: TextClientEvent<'_>) -> bool {
        match event {
            TextClientEvent::Select { anchor, focus } => self.select(anchor, focus),
            TextClientEvent::Replace { start, end, text } => self.replace(start, end, text),
            TextClientEvent::Commit(text) => self.replace(
                self.caret.min(self.anchor),
                self.caret.max(self.anchor),
                text,
            ),
            TextClientEvent::Cancel => {
                self.marked.clear();
                true
            }
            TextClientEvent::Preedit { text, cursor } => {
                self.marked = text.to_owned();
                self.marked_cursor = cursor.map_or(text.len(), |(_, b)| b);
                true
            }
        }
    }
    pub(super) fn key(&mut self, k: &KeyEvent) -> bool {
        if k.key == "F3" {
            let line = self.position().0 as i64 + 1;
            let mut marks = self.bookmarks.get().snapshot();
            if let Some(i) = marks.iter().position(|v| *v == line) {
                marks.remove(i);
            } else {
                marks.push(line);
            }
            return self.bookmarks.set(marks.into());
        }
        if k.key == "F2" {
            let mut next = self.style.get();
            next.tone = if next.tone == EditorTone::Dark {
                EditorTone::Light
            } else {
                EditorTone::Dark
            };
            return self.style.set(next.clone()) && self.style_changed.emit(&next).is_ok();
        }
        if k.modifiers.primary {
            match k.key.to_ascii_lowercase().as_str() {
                "a" => return self.select(0, self.document.len()),
                "z" | "y" if !self.locked => {
                    if k.modifiers.shift || k.key.eq_ignore_ascii_case("y") {
                        self.document.redo();
                    } else {
                        self.document.undo();
                    }
                    let mut cursor = self.caret.min(self.document.len());
                    while cursor > 0 && self.document.line_column(cursor).is_none() {
                        cursor -= 1;
                    }
                    return self.select(cursor, cursor);
                }
                _ => return false,
            }
        }
        let (line, col) = self.position();
        let (lo, hi) = (self.anchor.min(self.caret), self.anchor.max(self.caret));
        let left = if col == 0 {
            self.caret.saturating_sub(1)
        } else {
            self.at(line, col - 1)
        };
        let end = self.at(line, usize::MAX);
        let right = if self.caret == end {
            (end + 1).min(self.document.len())
        } else {
            self.at(line, col + 1)
        };
        let next = match k.key.as_str() {
            "ArrowLeft" => {
                if !k.modifiers.shift && lo != hi {
                    lo
                } else {
                    left
                }
            }
            "ArrowRight" => {
                if !k.modifiers.shift && lo != hi {
                    hi
                } else {
                    right
                }
            }
            "ArrowUp" => self.at(line.saturating_sub(1), col),
            "ArrowDown" => self.at(line + 1, col),
            "Home" => self.at(line, 0),
            "End" => end,
            "Backspace" => return self.replace(if lo == hi { left } else { lo }, hi, ""),
            "Delete" => return self.replace(lo, if lo == hi { right } else { hi }, ""),
            "Enter" => return self.edit(TextClientEvent::Commit("\n")),
            "Tab" => return self.edit(TextClientEvent::Commit("    ")),
            _ if !k.text.is_empty() && !k.text.chars().any(char::is_control) => {
                return self.edit(TextClientEvent::Commit(&k.text));
            }
            _ => return false,
        };
        self.select(if k.modifiers.shift { self.anchor } else { next }, next)
    }
}
