//! A bounded joint comparison. Compare independent winners against the
//! next measured pair, never an uncompiled Cartesian product of shaders.
use super::{ACTIVE, Decision, Family, FrameCheck};
use std::{hash::Hash, sync::mpsc};
pub(crate) type Measurement = (mpsc::SyncSender<Option<u64>>, FrameCheck);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) struct Member {
    pub key: u64,
    pub winner: usize,
    pub next: usize,
}
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Soften,
    Highlights,
}
#[derive(Default)]
pub(super) struct Composition {
    previous: Option<[Member; 2]>,
    current: [Option<Member>; 2],
    duplicate: bool,
    override_pair: bool,
    trial: Option<FrameCheck>,
}

impl Composition {
    pub fn begin(&mut self) {
        let actual = match self.current {
            [Some(a), Some(b)] if !self.duplicate => Some([a, b]),
            _ => None,
        };
        if let Some(valid) = self.trial.take()
            && self.previous != actual
        {
            valid.set(false);
        }
        self.previous = actual;
        self.current = [None; 2];
        self.duplicate = false;
        self.override_pair = false;
    }

    pub fn register(&mut self, stage: Stage, d: &mut Decision) {
        let i = stage as usize;
        let Some(member) = d.member else {
            self.duplicate = true;
            return;
        };
        if self.current[i].replace(member).is_some() {
            self.duplicate = true;
        }
        if self.override_pair
            && !self.duplicate
            && !d.sample
            && self.previous.is_some_and(|expected| expected[i] == member)
        {
            d.order[0] = member.next;
        }
    }
    pub fn invalidate(&mut self) {
        self.duplicate = true;
    }
}

/// The frame signature and the two local workload keys must all match.
/// Ordinary kernel samples always use their independent choices.
pub(crate) fn compare(size: [u32; 2], graph: impl Hash) -> Option<Measurement> {
    let frame = ACTIVE.with_borrow(Clone::clone)?;
    let members = frame.service.0.borrow().composition.previous?;
    let plan = Family::new(
        "AO + Bloom",
        1,
        ("local winners", false),
        ("paired alternatives", true),
    )
    .propose(size, (graph, members), true)?;
    let swap = plan.value;
    let tx = plan.graph();
    let mut controller = frame.service.0.borrow_mut();
    if let Some((_, valid)) = &tx {
        controller.composition.trial = Some(valid.clone());
    }
    controller.composition.override_pair = swap && controller.idle();
    tx
}

#[test]
fn specialization_joint_rejects_different_members_and_missing_passes() {
    let a = Member {
        key: 4,
        winner: 0,
        next: 2,
    };
    let b = Member {
        key: 7,
        winner: 2,
        next: 1,
    };
    let mut composition = Composition::default();
    for (pair, ok) in [
        ([Some(a), Some(b)], true),
        ([Some(a), None], false),
        ([Some(b), Some(a)], false),
    ] {
        let valid = FrameCheck::new(true.into());
        composition.previous = Some([a, b]);
        composition.trial = Some(valid.clone());
        composition.current = pair;
        composition.begin();
        assert_eq!(valid.get(), ok);
    }
}
