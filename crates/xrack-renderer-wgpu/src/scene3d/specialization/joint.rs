//! A bounded joint comparison. Compare independent winners against the
//! measured runners-up of two or three active stages.
use super::{ACTIVE, Decision, Family, FrameCheck};
use std::{hash::Hash, sync::mpsc};
pub(crate) type Measurement = (mpsc::SyncSender<Option<u64>>, FrameCheck);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) struct Member {
    pub key: u64,
    pub winner: usize,
    pub next: usize,
}
pub(crate) use super::Stage;
type Members = [Option<Member>; 3];
fn family_name(members: Members) -> Option<&'static str> {
    match members {
        [Some(_), Some(_), None] => Some("AO + Bloom"),
        [Some(_), None, Some(_)] => Some("AO + screen lighting"),
        [None, Some(_), Some(_)] => Some("screen lighting + Bloom"),
        [Some(_), Some(_), Some(_)] => Some("AO + screen lighting + Bloom"),
        _ => None,
    }
}
#[derive(Default)]
pub(super) struct Composition {
    previous: Option<Members>,
    current: Members,
    duplicate: bool,
    override_members: bool,
    trial: Option<FrameCheck>,
}

impl Composition {
    pub fn begin(&mut self) {
        let actual =
            (!self.duplicate && family_name(self.current).is_some()).then_some(self.current);
        if let Some(valid) = self.trial.take()
            && self.previous != actual
        {
            valid.set(false);
        }
        self.previous = actual;
        self.current = [None; 3];
        self.duplicate = false;
        self.override_members = false;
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
        if self.override_members
            && !self.duplicate
            && !d.sample
            && self
                .previous
                .is_some_and(|expected| expected[i] == Some(member))
        {
            d.order[0] = member.next;
        }
    }
    pub fn invalidate(&mut self) {
        self.duplicate = true;
    }
}

/// The frame signature and all live local workload keys must match.
/// Ordinary kernel samples always use their independent choices.
pub(crate) fn compare(size: [u32; 2], graph: impl Hash) -> Option<Measurement> {
    let frame = ACTIVE.with_borrow(Clone::clone)?;
    let members = frame.service.0.borrow().composition.previous?;
    let plan = Family::new(
        family_name(members)?,
        2,
        ("local winners", false),
        ("joint alternatives", true),
    )
    .propose(size, (graph, members), true)?;
    let swap = plan.value;
    let tx = plan.graph();
    let mut controller = frame.service.0.borrow_mut();
    if let Some((_, valid)) = &tx {
        controller.composition.trial = Some(valid.clone());
    }
    controller.composition.override_members = swap && controller.idle();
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
        ([Some(a), Some(b), None], true),
        ([Some(a), None, None], false),
        ([Some(b), Some(a), None], false),
    ] {
        let valid = FrameCheck::new(true.into());
        composition.previous = Some([Some(a), Some(b), None]);
        composition.trial = Some(valid.clone());
        composition.current = pair;
        composition.begin();
        assert_eq!(valid.get(), ok);
    }
}

#[test]
fn specialization_joint_tracks_screen_and_duplicate_stages() {
    let mut c = Composition::default();
    let register = |c: &mut Composition, stage: Stage| {
        let mut d = Decision::new(None, 0, None);
        d.member = Some(Member {
            key: stage as u64,
            winner: 0,
            next: 1,
        });
        c.register(stage, &mut d);
        d.order[0]
    };
    assert_eq!(register(&mut c, Stage::Highlights), 0);
    assert_eq!(register(&mut c, Stage::Screen), 0);
    c.begin();
    assert_eq!(
        c.previous.and_then(family_name),
        Some("screen lighting + Bloom")
    );
    c.override_members = true;
    assert_eq!(register(&mut c, Stage::Screen), 1);
    assert_eq!(register(&mut c, Stage::Highlights), 1);
    assert_eq!(register(&mut c, Stage::Soften), 0);
    c.begin();
    assert_eq!(
        c.previous.and_then(family_name),
        Some("AO + screen lighting + Bloom")
    );
    let check = FrameCheck::new(true.into());
    c.trial = Some(check.clone());
    for stage in [
        Stage::Soften,
        Stage::Screen,
        Stage::Highlights,
        Stage::Highlights,
    ] {
        register(&mut c, stage);
    }
    c.begin();
    assert!(!check.get());
    assert_eq!(c.previous, None);
}
