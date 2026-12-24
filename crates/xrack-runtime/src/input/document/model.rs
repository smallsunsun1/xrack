//! UTF-8 edits and paragraph invalidation shared by plain and rich editors.
use super::*;
use std::{cell::OnceCell, rc::Rc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentChange {
    pub revision: u64,
    /// Paragraphs to remove from the previous revision and insert from this one.
    pub old: Range<usize>,
    pub new: Range<usize>,
}

pub trait DocumentModel {
    fn revision(&self) -> u64;
    fn paragraph_count(&self) -> usize;
    fn paragraph(&self, line: usize) -> Option<&str>;
    fn replace_range(&mut self, range: Range<usize>, text: &str) -> Result<(), DocumentError>;
    /// None means the caller must resynchronize, including after history expiry.
    fn changes_since(&self, revision: u64) -> Option<Vec<DocumentChange>>;
}

#[derive(Default)]
pub(super) struct Changes {
    revision: u64,
    log: VecDeque<DocumentChange>,
}

impl Changes {
    fn push(&mut self, old: Range<usize>, new: Range<usize>) {
        self.revision += 1;
        self.log.push_back(DocumentChange {
            revision: self.revision,
            old,
            new,
        });
        if self.log.len() > HISTORY_LIMIT {
            self.log.pop_front();
        }
    }
    fn since(&self, revision: u64) -> Option<Vec<DocumentChange>> {
        let count = usize::try_from(self.revision.checked_sub(revision)?).ok()?;
        Some(
            self.log
                .iter()
                .skip(self.log.len().checked_sub(count)?)
                .cloned()
                .collect(),
        )
    }

    pub(super) fn blocks(&mut self, a: &[DocumentBlock], b: &[DocumentBlock]) {
        let equal = |(x, y): (&DocumentBlock, &DocumentBlock)| {
            x.id == y.id
                && match (&x.kind, &y.kind) {
                    (DocumentBlockKind::Paragraph(l), DocumentBlockKind::Paragraph(r)) => l == r,
                    (
                        DocumentBlockKind::Image { source: l, alt: x },
                        DocumentBlockKind::Image { source: r, alt: y },
                    ) => l == r && x == y,
                    _ => false,
                }
        };
        let first = a.iter().zip(b).take_while(|pair| equal(*pair)).count();
        let tail = a[first..]
            .iter()
            .rev()
            .zip(b[first..].iter().rev())
            .take_while(|pair| equal(*pair))
            .count();
        self.push(first..a.len() - tail, first..b.len() - tail);
    }
}

impl DocumentModel for RichDocument {
    fn revision(&self) -> u64 {
        self.changes.revision
    }
    fn paragraph_count(&self) -> usize {
        self.blocks().len()
    }
    fn paragraph(&self, i: usize) -> Option<&str> {
        paragraph(self.blocks().get(i)?).ok().map(StyledText::text)
    }
    fn changes_since(&self, r: u64) -> Option<Vec<DocumentChange>> {
        self.changes.since(r)
    }
    fn replace_range(&mut self, r: Range<usize>, text: &str) -> Result<(), DocumentError> {
        if r.start > r.end {
            return Err(DocumentError::InvalidPosition);
        }
        let selection = DocumentSelection {
            anchor: self.position_at(r.start)?,
            focus: self.position_at(r.end)?,
        };
        self.replace(selection, text)
    }
}

struct Edit {
    line: usize,
    before: Vec<Rc<str>>,
    after: Vec<Rc<str>>,
}

/// A line-oriented document. The Fenwick index stores byte lengths including
/// one LF per line. Within-line edits touch one paragraph and log(n) counters.
/// Changes to the line count rebuild the index without copying other strings.
pub struct TextDocument {
    lines: Vec<Rc<str>>,
    sums: Vec<usize>,
    flat: OnceCell<Rc<str>>,
    changes: Changes,
    undo: VecDeque<Edit>,
    redo: Vec<Edit>,
}
impl TextDocument {
    pub fn new(text: &str) -> Self {
        let mut doc = Self {
            lines: normalize_lines(text).split('\n').map(Rc::from).collect(),
            sums: Vec::new(),
            flat: OnceCell::new(),
            changes: Changes::default(),
            undo: VecDeque::new(),
            redo: Vec::new(),
        };
        doc.reindex();
        doc
    }
    fn reindex(&mut self) {
        self.sums.clear();
        self.sums.resize(self.lines.len() + 1, 0);
        for i in 1..self.sums.len() {
            self.sums[i] += self.lines[i - 1].len() + 1;
            let next = i + (i & i.wrapping_neg());
            if next < self.sums.len() {
                self.sums[next] += self.sums[i];
            }
        }
    }
    fn prefix(&self, mut i: usize) -> usize {
        let mut sum = 0;
        while i != 0 {
            sum += self.sums[i];
            i &= i - 1;
        }
        sum
    }
    pub fn len(&self) -> usize {
        self.prefix(self.lines.len()) - 1
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn line_offset(&self, line: usize) -> Option<usize> {
        (line < self.lines.len()).then(|| self.prefix(line))
    }
    pub fn shared_line(&self, line: usize) -> Option<Rc<str>> {
        self.lines.get(line).cloned()
    }
    /// Flatten only for clients that need a complete string.
    pub fn shared_text(&self) -> Rc<str> {
        self.flat
            .get_or_init(|| Rc::from(self.lines.join("\n")))
            .clone()
    }
    pub fn line_column(&self, byte: usize) -> Option<(usize, usize)> {
        let (mut index, mut remaining) = (0, byte);
        let mut stride = self.lines.len().next_power_of_two();
        while stride != 0 {
            let next = index + stride;
            if next < self.sums.len() && self.sums[next] <= remaining {
                remaining -= self.sums[next];
                index = next;
            }
            stride >>= 1;
        }
        let line = self.lines.get(index)?;
        if !line.is_char_boundary(remaining) || grapheme_ceiling(line, remaining) != remaining {
            return None;
        }
        Some((index, remaining))
    }
    fn apply(&mut self, line: usize, old: usize, new: &[Rc<str>]) {
        self.flat.take();
        if old == new.len() {
            for (n, value) in new.iter().enumerate() {
                let current = &mut self.lines[line + n];
                let mut i = line + n + 1;
                while i < self.sums.len() {
                    self.sums[i] = self.sums[i] - current.len() + value.len();
                    i += i & i.wrapping_neg();
                }
                *current = value.clone();
            }
        } else {
            self.lines.splice(line..line + old, new.iter().cloned());
            self.reindex();
        }
        self.changes.push(line..line + old, line..line + new.len());
    }
    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo.pop_back() else {
            return false;
        };
        self.apply(edit.line, edit.after.len(), &edit.before);
        self.redo.push(edit);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        self.apply(edit.line, edit.before.len(), &edit.after);
        self.undo.push_back(edit);
        true
    }
}

impl DocumentModel for TextDocument {
    fn revision(&self) -> u64 {
        self.changes.revision
    }
    fn paragraph_count(&self) -> usize {
        self.lines.len()
    }
    fn paragraph(&self, line: usize) -> Option<&str> {
        self.lines.get(line).map(AsRef::as_ref)
    }
    fn changes_since(&self, r: u64) -> Option<Vec<DocumentChange>> {
        self.changes.since(r)
    }
    fn replace_range(&mut self, r: Range<usize>, text: &str) -> Result<(), DocumentError> {
        if r.start > r.end {
            return Err(DocumentError::InvalidPosition);
        }
        let (line, left) = self
            .line_column(r.start)
            .ok_or(DocumentError::InvalidPosition)?;
        let (end, right) = self
            .line_column(r.end)
            .ok_or(DocumentError::InvalidPosition)?;
        let combined = format!(
            "{}{}{}",
            &self.lines[line][..left],
            normalize_lines(text),
            &self.lines[end][right..]
        );
        let before = self.lines[line..=end].to_vec();
        let after: Vec<Rc<str>> = combined.split('\n').map(Rc::from).collect();
        if before == after {
            return Ok(());
        }
        self.apply(line, before.len(), &after);
        self.redo.clear();
        self.undo.push_back(Edit {
            line,
            before,
            after,
        });
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.pop_front();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn line_edits_preserve_unrelated_storage_and_reject_partial_graphemes() {
        let mut doc = TextDocument::new("a\n👩‍💻\nend");
        let end = doc.shared_line(2).unwrap();
        assert!(doc.replace_range(6..6, "x").is_err());
        doc.replace_range(0..1, "abc").unwrap();
        assert_eq!(doc.line_offset(1), Some(4));
        assert_eq!(doc.changes_since(0).unwrap()[0].new, 0..1);
        doc.replace_range(3..4, "!\n\n").unwrap();
        assert_eq!(&*doc.shared_text(), "abc!\n\n👩‍💻\nend");
        assert!(Rc::ptr_eq(&end, &doc.shared_line(3).unwrap()));
        assert!(doc.undo() && doc.redo());
        assert_eq!(doc.revision(), 4);
        assert!(doc.changes_since(5).is_none());
    }
    #[test]
    fn both_models_publish_history_and_line_ranges() {
        let mut plain = TextDocument::new("one\ntwo");
        let mut rich = RichDocument::from_text("one\ntwo");
        for doc in [&mut plain as &mut dyn DocumentModel, &mut rich] {
            doc.replace_range(1..5, "A\nB\n").unwrap();
            assert_eq!(doc.paragraph(2), Some("wo"));
            let delta = doc.changes_since(0).unwrap();
            assert_eq!(delta[0].old, 0..2);
            assert_eq!(delta[0].new, 0..3);
        }
    }
}
