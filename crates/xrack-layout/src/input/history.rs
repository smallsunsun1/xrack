use crate::{
    EditAction, Target,
    edit::{AppliedEdit, SelectionState},
};
use std::{collections::VecDeque, time::Duration};
use web_time::Instant;
use xrack_runtime::ItemKind;
use xrack_runtime::{Node, RowKey, StyledAnchor, StyledLink, StyledRun, StyledText};

const EDITORS: usize = 16;
const EDIT_GROUPS: usize = 128;
const EDIT_BYTES: usize = 1024 * 1024;
// A single decoded photo can exceed the text budget. Keep a separate
// ceiling for changed images, without penalizing nearby typing.
const IMAGE_EDIT_BYTES: usize = 16 * 1024 * 1024;
const GROUP_INTERVAL: Duration = Duration::from_millis(750);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EditorKey {
    Mounted(xrack_runtime::MountedItemId, i64),
    Placement {
        path: Vec<usize>,
        row: Option<(usize, RowKey)>,
        document_revision: i64,
    },
}

impl EditorKey {
    pub(crate) fn new(scene: &Node, target: &Target) -> Self {
        // A visual parent can change without changing the edited document.
        // Repeated delegates still belong to the logical row, even on remount.
        if target.row_key.is_none()
            && let Some(id) = target
                .mounted_item()
                .or_else(|| target.node_in(scene)?.mounted_item().map(|item| item.id()))
        {
            return Self::Mounted(id, target.document_revision);
        }
        let mut path = target.path.clone();
        let row = target.row_key.and_then(|key| {
            (1..=path.len()).rev().find_map(|depth| {
                let node = scene.at_path(&path[..depth])?;
                (node.kind == ItemKind::ListRow && node.routing_row_key() == Some(key))
                    .then_some((depth - 1, key))
            })
        });
        if let Some((slot, key)) = row {
            if key.has_view_scope() {
                path.drain(..=slot);
            } else {
                path[slot] = 0;
            }
        }
        Self::Placement {
            path,
            row,
            document_revision: target.document_revision,
        }
    }
}

/// The source of an edit determines whether it can merge with preceding typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditSource {
    Keyboard,
    Ime,
    /// A plain paste is an atomic edit with insertion-point affinity.
    Paste,
    Atomic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Insert,
    Overwrite,
    Backspace,
    Delete,
    Atomic,
}

impl Group {
    pub(crate) fn for_edit(
        source: EditSource,
        action: EditAction<'_>,
        before: &SelectionState,
        edit: &AppliedEdit,
    ) -> Self {
        if source != EditSource::Keyboard || !before.collapsed() {
            return Self::Atomic;
        }
        match action {
            EditAction::Insert(_) if !edit.inserted.contains('\n') => {
                if edit.removed.is_empty() {
                    Self::Insert
                } else {
                    Self::Overwrite
                }
            }
            EditAction::Backspace => Self::Backspace,
            EditAction::Delete => Self::Delete,
            _ => Self::Atomic,
        }
    }
}

/// Store only the changed annotations. A small insertion at the top of a
/// large document just shifts the surviving suffix by a fixed byte count.
#[derive(Clone, Debug)]
struct RangeChange<T> {
    first: usize,
    before: Box<[T]>,
    after: Box<[T]>,
}

impl<T: Clone + Eq> RangeChange<T> {
    fn between(before: &[T], after: &[T], aligned: impl Fn(&T, &T) -> bool) -> Self {
        let first = before.iter().zip(after).take_while(|(a, b)| a == b).count();
        let suffix = before[first..]
            .iter()
            .rev()
            .zip(after[first..].iter().rev())
            .take_while(|(a, b)| aligned(a, b))
            .count();
        Self {
            first,
            before: before[first..before.len() - suffix].into(),
            after: after[first..after.len() - suffix].into(),
        }
    }

    fn bytes(&self) -> usize {
        (self.before.len() + self.after.len()) * std::mem::size_of::<T>()
    }

    fn replay(
        &self,
        source: &[T],
        redo: bool,
        shift: impl Fn(&mut T) -> Option<()>,
    ) -> Option<Vec<T>> {
        let (remove, insert) = if redo {
            (&self.before, &self.after)
        } else {
            (&self.after, &self.before)
        };
        let end = self.first + remove.len();
        if source.get(self.first..end)? != remove.as_ref() {
            return None;
        }
        let mut result = Vec::with_capacity(source.len() - remove.len() + insert.len());
        result.extend_from_slice(&source[..self.first]);
        result.extend_from_slice(insert);
        for mut entry in source[end..].iter().cloned() {
            shift(&mut entry)?;
            result.push(entry);
        }
        Some(result)
    }
}

#[derive(Clone, Debug)]
struct AnnotationChange {
    runs: RangeChange<StyledRun>,
    links: RangeChange<StyledLink>,
    anchors: RangeChange<StyledAnchor>,
    paragraphs: RangeChange<xrack_runtime::StyledParagraph>,
    images: RangeChange<xrack_runtime::StyledImage>,
    image_bytes: usize,
    bytes: usize,
}

impl AnnotationChange {
    fn between(before: &StyledText, after: &StyledText) -> Self {
        let delta = after.text().len() as isize - before.text().len() as isize;
        let aligned = |a: usize, b: usize| a.checked_add_signed(delta) == Some(b);
        let runs = if let Some(first) = after.shifted_runs_from(before) {
            RangeChange {
                first,
                before: Box::default(),
                after: Box::default(),
            }
        } else {
            RangeChange::between(before.runs(), after.runs(), |a, b| {
                aligned(a.start, b.start) && aligned(a.end, b.end) && a.style == b.style
            })
        };
        let links = RangeChange::between(before.links(), after.links(), |a, b| {
            aligned(a.start, b.start) && aligned(a.end, b.end) && a.href == b.href
        });
        let anchors = RangeChange::between(before.anchors(), after.anchors(), |a, b| {
            aligned(a.start, b.start) && a.name == b.name
        });
        let paragraphs = RangeChange::between(before.paragraphs(), after.paragraphs(), |a, b| {
            aligned(a.start, b.start) && aligned(a.end, b.end) && a.style == b.style
        });
        let images = RangeChange::between(before.inline_images(), after.inline_images(), |a, b| {
            aligned(a.start, b.start) && a.image == b.image
        });
        let bytes = runs.bytes()
            + images.bytes()
            + anchors.bytes()
            + anchors
                .before
                .iter()
                .chain(anchors.after.iter())
                .map(|anchor| anchor.name.len())
                .sum::<usize>()
            + paragraphs.bytes()
            + runs
                .before
                .iter()
                .chain(runs.after.iter())
                .filter_map(|run| run.style.font_family.as_ref())
                .map(|family| family.as_str().len())
                .sum::<usize>()
            + links.bytes()
            + links
                .before
                .iter()
                .chain(links.after.iter())
                .map(|link| link.href.len())
                .sum::<usize>();
        let image_bytes = images
            .before
            .iter()
            .chain(images.after.iter())
            .fold(0usize, |n, item| {
                n.saturating_add(item.image.retained_bytes())
            });
        Self {
            runs,
            links,
            anchors,
            paragraphs,
            images,
            image_bytes,
            bytes,
        }
    }

    fn replay(&self, value: &StyledText, text: &str, redo: bool) -> Option<StyledText> {
        let delta = text.len() as isize - value.text().len() as isize;
        let shift = |start: &mut usize, end: &mut usize| {
            *start = start.checked_add_signed(delta)?;
            *end = end.checked_add_signed(delta)?;
            Some(())
        };
        let runs = self.runs.replay(value.runs(), redo, |run| {
            shift(&mut run.start, &mut run.end)
        })?;
        let links = self.links.replay(value.links(), redo, |link| {
            shift(&mut link.start, &mut link.end)
        })?;
        let anchors = self.anchors.replay(value.anchors(), redo, |anchor| {
            anchor.start = anchor.start.checked_add_signed(delta)?;
            Some(())
        })?;
        let paragraphs = self.paragraphs.replay(value.paragraphs(), redo, |p| {
            shift(&mut p.start, &mut p.end)
        })?;
        let images = self.images.replay(value.inline_images(), redo, |item| {
            item.start = item.start.checked_add_signed(delta)?;
            Some(())
        })?;
        StyledText::from_parts(text, runs, links)
            .ok()?
            .with_paragraphs(paragraphs)
            .ok()?
            .with_inline_images(images)
            .ok()?
            .with_anchors(anchors)
            .ok()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Record {
    start: usize,
    removed: String,
    inserted: String,
    before: SelectionState,
    after: SelectionState,
    annotations: Option<Box<AnnotationChange>>,
}

impl Record {
    pub(crate) fn new(
        edit: AppliedEdit,
        before: SelectionState,
        after: SelectionState,
    ) -> (String, Self) {
        (
            edit.text,
            Self {
                start: edit.start,
                removed: edit.removed,
                inserted: edit.inserted,
                before,
                after,
                annotations: None,
            },
        )
    }

    fn bytes(&self) -> usize {
        self.removed.len()
            + self.inserted.len()
            + self.annotations.as_ref().map_or(0, |marks| marks.bytes)
    }

    fn merge(&mut self, next: &Self, group: Group) -> bool {
        if self.after != next.before {
            return false;
        }
        match group {
            Group::Insert if self.start + self.inserted.len() == next.start => {
                self.inserted.push_str(&next.inserted)
            }
            Group::Overwrite if self.start + self.inserted.len() == next.start => {
                self.removed.push_str(&next.removed);
                self.inserted.push_str(&next.inserted);
            }
            Group::Delete if self.start == next.start => self.removed.push_str(&next.removed),
            Group::Backspace if next.start + next.removed.len() == self.start => {
                self.removed.insert_str(0, &next.removed);
                self.start = next.start;
            }
            _ => return false,
        }
        self.after.clone_from(&next.after);
        true
    }

    fn apply(&self, current: &str, redo: bool) -> (String, SelectionState) {
        let (remove, insert, selection) = if redo {
            (&self.removed, &self.inserted, self.after.clone())
        } else {
            (&self.inserted, &self.removed, self.before.clone())
        };
        let range = self.start..self.start + remove.len();
        debug_assert_eq!(&current[range.clone()], remove);
        let mut text = current.to_owned();
        text.replace_range(range, insert);
        (text, selection)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TextHistory {
    expected: String,
    document: Option<StyledText>,
    // Retain the immutable starting value only while coalescing adjacent
    // keystrokes, so a growing group can replace its patch in place.
    group_start: Option<StyledText>,
    undo: VecDeque<Record>,
    redo: Vec<Record>,
    group: Option<(Group, Instant)>,
}

impl TextHistory {
    pub(crate) fn break_group(&mut self) {
        self.group = None;
        self.group_start = None;
    }
    pub(crate) fn observe(&mut self, current: &str) {
        self.observe_content(current, None);
    }

    pub(crate) fn observe_content(&mut self, current: &str, document: Option<&StyledText>) -> bool {
        let changed = self.expected != current || self.document.as_ref() != document;
        if changed {
            self.undo.clear();
            self.redo.clear();
            self.group = None;
            self.group_start = None;
            self.expected.clear();
            self.expected.push_str(current);
            self.document = document.cloned();
        }
        changed
    }

    pub(crate) fn push(&mut self, next: String, record: Record, group: Group, now: Instant) {
        self.push_content(next, record, group, now, None);
    }

    pub(crate) fn push_content(
        &mut self,
        next: String,
        record: Record,
        group: Group,
        now: Instant,
        document: Option<&StyledText>,
    ) {
        let merged = group != Group::Atomic
            && self.group.is_some_and(|(previous, when)| {
                previous == group && now.saturating_duration_since(when) <= GROUP_INTERVAL
            })
            && self
                .undo
                .back_mut()
                .is_some_and(|last| last.merge(&record, group));
        if !merged {
            self.group_start = self.document.take();
            self.undo.push_back(record);
        }
        if let Some((before, after)) = self.group_start.as_ref().zip(document)
            && let Some(last) = self.undo.back_mut()
        {
            last.annotations = Some(Box::new(AnnotationChange::between(before, after)));
        }
        self.document = document.cloned();
        self.expected = next;
        if group == Group::Atomic {
            self.break_group();
        } else {
            self.group = Some((group, now));
        }
        self.redo.clear();
        let mut bytes: usize = self.undo.iter().map(Record::bytes).sum();
        let media = |entry: &Record| entry.annotations.as_ref().map_or(0, |a| a.image_bytes);
        let mut images = self
            .undo
            .iter()
            .map(media)
            .fold(0usize, usize::saturating_add);
        while (self.undo.len() > EDIT_GROUPS || bytes > EDIT_BYTES || images > IMAGE_EDIT_BYTES)
            && let Some(oldest) = self.undo.pop_front()
        {
            bytes -= oldest.bytes();
            images = images.saturating_sub(media(&oldest));
        }
    }

    pub(crate) fn replay(&self, redo: bool) -> Option<(String, SelectionState)> {
        let record = if redo {
            self.redo.last()
        } else {
            self.undo.back()
        }?;
        Some(record.apply(&self.expected, redo))
    }

    pub(crate) fn replay_document(&self, text: &str, redo: bool) -> Option<StyledText> {
        let record = if redo {
            self.redo.last()
        } else {
            self.undo.back()
        }?;
        record
            .annotations
            .as_ref()?
            .replay(self.document.as_ref()?, text, redo)
    }

    pub(crate) fn availability(
        &self,
        current: &str,
        document: Option<&StyledText>,
    ) -> (bool, bool) {
        let (undo, redo) = (!self.undo.is_empty(), !self.redo.is_empty());
        if (undo || redo) && self.expected == current && self.document.as_ref() == document {
            (undo, redo)
        } else {
            (false, false)
        }
    }

    pub(crate) fn commit_replay(&mut self, text: String, redo: bool) {
        self.commit_replay_content(text, redo, None);
    }

    pub(crate) fn commit_replay_content(
        &mut self,
        text: String,
        redo: bool,
        document: Option<StyledText>,
    ) {
        if redo {
            let Some(record) = self.redo.pop() else {
                return;
            };
            self.undo.push_back(record);
        } else {
            let Some(record) = self.undo.pop_back() else {
                return;
            };
            self.redo.push(record);
        }
        self.expected = text;
        self.document = document;
        self.group = None;
        self.group_start = None;
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct EditHistories(VecDeque<(EditorKey, TextHistory)>);

impl EditHistories {
    pub(crate) fn get(&self, key: &EditorKey) -> Option<&TextHistory> {
        self.0
            .iter()
            .find(|(stored, _)| stored == key)
            .map(|(_, history)| history)
    }

    #[expect(
        clippy::expect_used,
        reason = "the deque is appended immediately before returning the new last value"
    )]
    pub(crate) fn entry(&mut self, key: EditorKey) -> &mut TextHistory {
        let old = self
            .0
            .iter()
            .position(|(stored, _)| *stored == key)
            .and_then(|index| self.0.remove(index));
        if self.0.len() == EDITORS {
            self.0.pop_front();
        }
        self.0
            .push_back(old.unwrap_or_else(|| (key, TextHistory::default())));
        &mut self.0.back_mut().expect("inserted editor history").1
    }

    pub(crate) fn get_mut(&mut self, key: &EditorKey) -> Option<&mut TextHistory> {
        self.0
            .iter_mut()
            .find(|(stored, _)| stored == key)
            .map(|(_, history)| history)
    }

    pub(crate) fn break_group(&mut self) {
        for (_, history) in &mut self.0 {
            history.break_group();
        }
    }
}
