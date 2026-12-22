//! Editing operations for an authored, forward-only sequence. Zero is
//! fallthrough. Explicit destinations are one-based, including the exit.
use super::{Beat, Cue, Sequence};
use xrack_ecs::MAX_LIST_ITEMS;

impl Sequence {
    /// Return a fresh sequence with the specified range replaced. Preserve
    /// explicit destinations across insertions and removals. Redirect a
    /// deleted target to its successor, rejecting collapsed choice branches.
    pub fn edited(
        &self,
        range: std::ops::Range<usize>,
        replacement: Vec<Beat>,
    ) -> Result<Self, &'static str> {
        if range.start > range.end || range.end > self.beats.len() || !self.valid() {
            return Err("Invalid sequence edit range");
        }
        let overlap = range.len().min(replacement.len());
        let len = self.beats.len() - range.len();
        if len.saturating_add(replacement.len()) > MAX_LIST_ITEMS {
            return Err("A reflected story can contain up to 64 beats");
        }
        let mut beats = self.beats.clone();
        for (i, b) in beats.iter_mut().enumerate() {
            if range.contains(&i) {
                continue;
            }
            for target in [&mut b.next, &mut b.otherwise] {
                let Some(index) = (*target as usize).checked_sub(1) else {
                    continue;
                };
                if index < range.start + overlap {
                    continue;
                }
                *target = (1 + index.max(range.end) - range.len() + replacement.len()) as u32;
            }
        }
        beats.splice(range, replacement);
        let result = Self {
            beats,
            ..Self::default()
        };
        if !result.valid() {
            return Err("A branch must point forward to a valid, distinct destination");
        }
        Ok(result)
    }

    /// Insert two editable outcomes that rejoin before the previous successor.
    pub fn branch(
        &self,
        index: usize,
        prompt: String,
        yes: String,
        no: String,
    ) -> Result<Self, &'static str> {
        if index > self.beats.len() {
            return Err("Invalid choice position");
        }
        let at = index as u32;
        let outcomes = vec![
            Beat {
                cue: Cue::Choice {
                    prompt,
                    accept: yes.clone(),
                    decline: no.clone(),
                },
                next: at + 2,
                otherwise: at + 3,
                ..Default::default()
            },
            Beat {
                cue: Cue::Dialogue(yes),
                duration: 100,
                next: at + 4,
                ..Default::default()
            },
            Beat {
                cue: Cue::Dialogue(no),
                duration: 100,
                ..Default::default()
            },
        ];
        self.edited(index..index, outcomes)
    }

    /// Static reachability across both choices and fact checks. A condition
    /// without an alternative waits in place until it succeeds.
    pub fn reachable_beats(&self) -> Vec<bool> {
        let mut seen = vec![false; self.beats.len()];
        if let Some(first) = seen.first_mut() {
            *first = true;
        }
        for (i, b) in self.beats.iter().enumerate() {
            if !seen[i] {
                continue;
            }
            let next = (b.next as usize).checked_sub(1).unwrap_or(i + 1);
            if let Some(v) = seen.get_mut(next) {
                *v = true;
            }
            if (matches!(b.cue, Cue::Choice { .. }) || !b.condition.is_empty())
                && let Some(n) = (b.otherwise as usize).checked_sub(1)
                && let Some(v) = seen.get_mut(n)
            {
                *v = true;
            }
        }
        seen
    }

    pub fn dialogue(&self) -> Option<&str> {
        if self.finished() || self.remaining == 0 || self.awaiting_choice {
            return None;
        }
        if let Cue::Dialogue(text) = &self.beats.get(self.cursor as usize)?.cue {
            Some(text)
        } else {
            None
        }
    }
}

#[test]
fn branch_edits_keep_forward_references_and_skip_unselected_lines() {
    let common = Beat {
        cue: Cue::Dialogue("Meet at the gate".into()),
        duration: 45,
        ..Default::default()
    };
    let original = Sequence::default().edited(0..0, vec![common]).unwrap();
    let fork = original
        .branch(0, "Route?".into(), "North".into(), "West".into())
        .unwrap();
    assert_eq!(fork.reachable_beats(), [true; 4]);
    assert!(fork.edited(1..2, vec![]).is_err());
    assert_eq!(fork.beats[0].next, 2);
    let intro = Beat {
        duration: 1,
        ..Default::default()
    };
    let inserted = fork.edited(0..0, vec![intro]).unwrap();
    assert_eq!(
        (inserted.beats[1].next, inserted.beats[1].otherwise),
        (3, 4)
    );
    assert_eq!(inserted.beats[2].next, 5);
    for (accept, expected) in [(true, "North"), (false, "West")] {
        let mut s = inserted.edited(0..1, vec![]).unwrap();
        let mut facts = super::Facts::default();
        s.advance(1, &mut facts, |_, _| {});
        assert_eq!(s.choice(), Some(("Route?", "North", "West")));
        s.choose(0, accept).unwrap();
        s.advance(1, &mut facts, |_, _| {});
        assert_eq!(s.dialogue(), Some(expected));
        s.advance(100, &mut facts, |_, _| {});
        assert_eq!(s.dialogue(), Some("Meet at the gate"));
    }
    let skip = Beat {
        next: 4,
        ..Default::default()
    };
    assert_eq!(
        fork.edited(0..1, vec![skip]).unwrap().reachable_beats(),
        [true, false, false, true]
    );
    assert!(fork.edited(0..0, vec![Beat::default(); 63]).is_err());
}
