//! Bounded, branchable history. Store the user's original value, including a
//! native string vector for saves, and only clone a restore candidate on demand.
use crate::world::*;
use std::collections::VecDeque;

pub struct History<T> {
    entries: VecDeque<(String, T)>,
    cursor: Option<usize>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            cursor: None,
        }
    }
}

impl<T> History<T> {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn index(&self) -> Option<usize> {
        self.cursor
    }
    pub fn current(&self) -> Option<(&str, &T)> {
        let (label, value) = self.entries.get(self.cursor?)?;
        Some((label, value))
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.cursor = None;
    }
    pub fn begin(&mut self, value: T, label: impl Into<String>) {
        self.clear();
        self.entries.push_back((label.into(), value));
        self.cursor = Some(0);
    }
    /// A new edit discards the redo tail. At least the new entry is retained.
    pub fn record(&mut self, value: T, label: impl Into<String>, capacity: usize) -> bool {
        let Some(index) = self.cursor else {
            return false;
        };
        self.entries.truncate(index + 1);
        while self.entries.len() >= capacity.max(1) {
            self.entries.pop_front();
        }
        self.entries.push_back((label.into(), value));
        self.cursor = Some(self.entries.len() - 1);
        true
    }
    fn candidate(&self, index: usize) -> Option<&T> {
        if self.cursor == Some(index) {
            return None;
        }
        self.entries.get(index).map(|(_, state)| state)
    }
    pub fn seek(&mut self, index: usize, apply: impl FnOnce(&T) -> bool) -> bool {
        if !self.candidate(index).is_some_and(apply) {
            return false;
        }
        self.cursor = Some(index);
        true
    }
    pub fn undo(&mut self, apply: impl FnOnce(&T) -> bool) -> bool {
        self.cursor
            .and_then(|n| n.checked_sub(1))
            .is_some_and(|i| self.seek(i, apply))
    }
    pub fn redo(&mut self, apply: impl FnOnce(&T) -> bool) -> bool {
        self.cursor.is_some_and(|i| self.seek(i + 1, apply))
    }
}

enum Snapshot {
    State(CheckpointSnapshot),
    Save(Vec<String>),
}

/// A host callback must run outside the component's mutable service borrow.
/// While a candidate is outstanding, no other operation can change the journal.
#[derive(Default)]
pub struct GameHistory {
    history: History<Snapshot>,
    pending: Option<usize>,
}

pub fn control_history(service: &mut GameHistory, input: HistoryInput) -> HistoryOutput {
    use HistoryOp::*;
    let h = &mut service.history;
    let mut result = HistoryOutput::default();
    result.ok = match input.op {
        Complete => service
            .pending
            .take()
            .is_some_and(|i| h.seek(i, |_| input.applied)),
        _ if service.pending.is_some() => false,
        Clear => {
            h.clear();
            true
        }
        Seek => {
            if let Ok(i) = usize::try_from(input.index)
                && let Some(candidate) = h.candidate(i)
            {
                match candidate {
                    Snapshot::State(state) => result.state = state.clone(),
                    Snapshot::Save(tokens) => result.tokens = tokens.clone(),
                }
                service.pending = Some(i);
                true
            } else {
                false
            }
        }
        BeginState | RecordState | BeginSave | RecordSave => {
            let entry = match input.op {
                BeginState | RecordState if super::replay::checkpoint_ok(&input.state, false) => {
                    Some(Snapshot::State(input.state))
                }
                BeginSave | RecordSave if !input.tokens.is_empty() => {
                    Some(Snapshot::Save(input.tokens))
                }
                _ => None,
            };
            entry.is_some_and(|entry| {
                if matches!(input.op, BeginState | BeginSave) {
                    h.begin(entry, input.label);
                    true
                } else {
                    h.record(
                        entry,
                        input.label,
                        usize::try_from(input.capacity.max(1)).unwrap_or(usize::MAX),
                    )
                }
            })
        }
    };
    result.status = HistoryStatus {
        count: h.len() as i64,
        index: h.index().map_or(-1, |i| i as i64),
        label: h
            .current()
            .map(|(label, _)| label.to_owned())
            .unwrap_or_default(),
    };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declined_restore_and_capacity_changes_keep_a_valid_cursor() {
        let mut history = History::default();
        assert!(!history.record(9, "out of order", 1));
        history.begin(1, "initial");
        for i in 2..=5 {
            assert!(history.record(i, i.to_string(), 3));
        }
        assert_eq!(history.len(), 3);
        assert!(!history.undo(|_| false));
        assert_eq!(history.current(), Some(("5", &5)));
        assert!(history.undo(|v| *v == 4));
        assert!(history.redo(|v| *v == 5));
        assert!(history.seek(0, |v| *v == 3));
        assert!(history.record(7, "branch", 3));
        assert!(!history.redo(|_| true));
        assert_eq!(history.current(), Some(("branch", &7)));
        assert!(history.record(8, "only", 0));
        assert_eq!(history.len(), 1);
        assert_eq!(history.index(), Some(0));
        assert!(!history.undo(|_| true));
    }

    #[test]
    fn archive_restore_is_detached_and_nested_actions_cannot_replace_the_candidate() {
        use HistoryOp::*;
        let mut h = GameHistory::default();
        let run = |h: &mut GameHistory, op| {
            control_history(
                h,
                HistoryInput {
                    op,
                    capacity: 3,
                    ..Default::default()
                },
            )
        };
        let tokens = vec!["".into(), "存档\n\0".into(), "2000".repeat(250)];
        for op in [BeginSave, RecordSave] {
            assert!(
                control_history(
                    &mut h,
                    HistoryInput {
                        op,
                        tokens: tokens.clone(),
                        capacity: 2,
                        ..Default::default()
                    }
                )
                .ok
            );
        }
        let mut pending = run(&mut h, Seek);
        assert!(pending.ok);
        assert_eq!(pending.tokens, tokens);
        pending.tokens.clear();
        for action in [Seek, Clear, RecordState, BeginSave] {
            assert!(!run(&mut h, action).ok);
        }
        let rejected = run(&mut h, Complete);
        assert!(!rejected.ok);
        assert_eq!(rejected.status.index, 1);
        assert_eq!(run(&mut h, Seek).tokens, tokens);
        let yes = control_history(
            &mut h,
            HistoryInput {
                op: Complete,
                applied: true,
                ..Default::default()
            },
        );
        assert!(yes.ok);
        assert_eq!(yes.status.index, 0);
        assert!(!run(&mut h, Complete).ok);
    }
}
