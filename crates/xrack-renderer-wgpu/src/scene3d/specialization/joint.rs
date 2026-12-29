//! Compare whole frames built from each participating stage's two measured
//! choices. Only the current round enters the device's calibration queue.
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

// Bits in a selection indicate which stages use their runner-up. Every
// option is resident. Missing stages never become candidates.
const NAMES: [&str; 8] = [
    "local winners",
    "swap AO",
    "swap Bloom",
    "swap AO + Bloom",
    "swap screen lighting",
    "swap AO + screen lighting",
    "swap Bloom + screen lighting",
    "swap all three",
];

#[derive(Clone, Copy)]
struct Search {
    key: u64,
    champion: u8,
    remaining: u8,
    active: u8,
}

impl Search {
    fn new(key: u64, members: Members) -> Self {
        let active = members.iter().enumerate().fold(0u8, |mask, (i, member)| {
            mask | (u8::from(member.is_some()) << i)
        });
        // Bit k means mask k is still to be compared. Start with the two
        // endpoints so the existing all-stages comparison stays first.
        let mut remaining = 0u8;
        for k in 1..=active {
            if k & !active == 0 {
                remaining |= 1 << k;
            }
        }
        Self {
            key,
            champion: 0,
            remaining,
            active,
        }
    }

    fn round(self) -> (u8, Option<u8>) {
        if self.remaining & (1 << self.active) != 0 {
            return (self.active, None);
        }
        let first = self.remaining.trailing_zeros() as u8;
        let rest = self.remaining & !(1 << first);
        (first, (rest != 0).then(|| rest.trailing_zeros() as u8))
    }

    fn finalists(self) -> bool {
        self.remaining.count_ones() <= 2
    }

    fn family(self, name: &'static str) -> Family<u8> {
        let choice = |id: u8| (NAMES[id as usize], id);
        let (first, other) = self.round();
        let f = Family::new(
            if self.finalists() {
                name
            } else {
                "joint screening"
            },
            3,
            choice(self.champion),
            choice(first),
        );
        if let Some(next) = other {
            f.with_third(choice(next))
        } else {
            f
        }
    }

    fn advance(&mut self, winner: u8) {
        // The final comparison remains active for the usual drift checks.
        if self.finalists() {
            return;
        }
        let (first, second) = self.round();
        self.remaining &= !(1 << first);
        if let Some(next) = second {
            self.remaining &= !(1 << next);
        }
        self.champion = winner;
    }
}

#[derive(Default)]
pub(super) struct Composition {
    pub(super) view: Option<u64>,
    previous: Option<Members>,
    current: Members,
    duplicate: bool,
    overrides: u8,
    applied: u8,
    replayed: bool,
    replay: Option<(u64, u8)>,
    search: Option<Search>,
    trial: Option<FrameCheck>,
}

impl Composition {
    pub fn begin(&mut self) {
        let actual =
            (!self.duplicate && family_name(self.current).is_some()).then_some(self.current);
        if let Some(valid) = self.trial.take()
            && (self.previous != actual || self.applied != self.overrides)
        {
            valid.set(false);
        }
        self.previous = actual;
        self.current = [None; 3];
        self.view = None;
        self.duplicate = false;
        self.overrides = 0;
        self.applied = 0;
        self.replayed = false;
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
        if self.overrides & (1 << i) != 0
            && !self.duplicate
            && !d.sample
            && self
                .previous
                .is_some_and(|expected| expected[i] == Some(member))
        {
            if let Some(index) = d.order.iter().position(|&n| n == member.next) {
                d.order.swap(0, index);
                self.applied |= 1 << i;
            } else {
                self.invalidate();
            }
        }
    }
    pub fn invalidate(&mut self) {
        self.duplicate = true;
    }
}

pub(crate) fn view_signature(key: u64) {
    ACTIVE.with_borrow(|active| {
        if let Some(frame) = active {
            frame.service.0.borrow_mut().composition.view = Some(key);
        }
    });
}

impl super::Service {
    /// Return only the actually submitted combination on a measured frame.
    /// Local trials and invalidated plans must not appear as joint trials.
    pub(crate) fn joint_replay(&self) -> Option<&'static str> {
        let c = self.0.borrow();
        let s = &c.composition;
        (s.replayed && !s.duplicate && s.applied == s.overrides && Some(s.current) == s.previous)
            .then(|| NAMES[s.applied as usize])
    }
    pub(crate) fn joint_trial(&self) -> Option<&'static str> {
        let c = self.0.borrow();
        let s = &c.composition;
        (s.trial.as_ref()?.get()
            && !s.duplicate
            && s.applied == s.overrides
            && Some(s.current) == s.previous)
            .then(|| NAMES[s.applied as usize])
    }
}

// Each cached round is keyed by its incoming incumbent and legal labels.
// A partial set or a new feature set always falls back to local choices.
fn replay(
    mut search: Search,
    name: &'static str,
    mut read: impl FnMut(Family<u8>, u8) -> Option<u8>,
) -> Option<u8> {
    for _ in 0..4 {
        let family = search.family(name);
        let mask = read(family, search.remaining)?;
        if !(0..3).any(|i| family.mask & (1 << i) != 0 && family.choices[i].1 == mask) {
            return None;
        }
        if search.finalists() {
            return Some(mask);
        }
        search.advance(mask);
    }
    None
}

/// Reuse calibration without enqueueing another benchmark in auto mode.
pub(crate) fn restore(size: [u32; 2], graph: impl Hash) -> Option<()> {
    let frame = ACTIVE.with_borrow(Clone::clone)?;
    let (members, prior) = {
        let controller = frame.service.0.borrow();
        if !controller.idle() {
            return None;
        }
        (
            controller.composition.previous?,
            controller.composition.replay,
        )
    };
    let name = family_name(members)?;
    let key = super::controller::signature((size, graph, members));
    let choice = if let Some((_, mask)) = prior.filter(|v| v.0 == key) {
        mask
    } else {
        replay(Search::new(key, members), name, |f, remaining| {
            f.cached(size, (key, remaining))
        })?
    };
    let mut controller = frame.service.0.borrow_mut();
    let c = &mut controller.composition;
    c.replay = Some((key, choice));
    c.replayed = true;
    c.overrides = choice;
    Some(())
}

/// The frame signature and all live local workload keys must match.
/// Ordinary kernel samples always use their independent choices.
pub(crate) fn compare(size: [u32; 2], graph: impl Hash) -> Option<Measurement> {
    let frame = ACTIVE.with_borrow(Clone::clone)?;
    let members = frame.service.0.borrow().composition.previous?;
    let name = family_name(members)?;
    let key = super::controller::signature((size, graph, members));
    let mut search = frame
        .service
        .0
        .borrow()
        .composition
        .search
        .filter(|v| v.key == key)
        .unwrap_or_else(|| Search::new(key, members));
    let plan = search
        .family(name)
        .propose(size, (key, search.remaining), true)?;
    let selected = plan.value;
    if plan.stable() {
        search.advance(selected);
    }
    let tx = plan.graph();
    let mut controller = frame.service.0.borrow_mut();
    controller.composition.search = Some(search);
    if let Some((_, valid)) = &tx {
        controller.composition.trial = Some(valid.clone());
    }
    // A different stage may have reserved this frame for local calibration.
    if controller.idle() {
        controller.composition.overrides = selected;
    }
    tx
}

#[test]
fn specialization_replay_requires_every_round_and_a_valid_choice() {
    let member = Some(Member {
        key: 32,
        winner: 0,
        next: 2,
    });
    let search = Search::new(6, [member; 3]);
    let mut calls = 0;
    assert_eq!(
        replay(search, "stage", |f, _| {
            calls += 1;
            Some(f.choices[1].1)
        }),
        Some(5)
    );
    assert_eq!(calls, 4);
    assert_eq!(replay(search, "stage", |_, _| Some(5)), None);
    assert_eq!(
        replay(search, "stage", |_, m| (m == 254).then_some(7)),
        None
    );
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
    c.overrides = 0b110;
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

#[test]
fn specialization_joint_visits_each_legal_combination_once() {
    for active in [3u8, 5, 6, 7] {
        let members = [0, 1, 2].map(|i| {
            (active & (1 << i) != 0).then_some(Member {
                key: i,
                winner: 0,
                next: 1,
            })
        });
        let name = family_name(members).unwrap();
        for best in 0..=active {
            if best & !active != 0 {
                continue;
            }
            let mut search = Search::new(1, members);
            let mut seen = 1u8;
            let mut rounds = 0;
            loop {
                rounds += 1;
                assert!(rounds <= 4);
                let f = search.family(name);
                let mut winner = search.champion;
                for i in 1..3 {
                    if f.mask & (1 << i) == 0 {
                        continue;
                    }
                    let candidate = f.choices[i].1;
                    assert_eq!(candidate & !active, 0);
                    assert_eq!(seen & (1 << candidate), 0);
                    seen |= 1 << candidate;
                    if candidate == best {
                        winner = candidate;
                    }
                }
                if search.finalists() {
                    assert_eq!(winner, best);
                    assert_eq!(seen.count_ones(), 1 << active.count_ones());
                    break;
                }
                search.advance(winner);
            }
        }
    }
}

#[test]
fn specialization_joint_preserves_local_timing_and_fallback_order() {
    let a = Member {
        key: 4,
        winner: 0,
        next: 2,
    };
    let mut c = Composition {
        previous: Some([None, Some(a), Some(a)]),
        overrides: 2,
        ..Default::default()
    };
    let mut pick = |stage, trial| {
        let mut d = Decision::new(None, 0, trial);
        d.member = Some(a);
        c.register(stage, &mut d);
        d.order
    };
    assert_eq!(pick(Stage::Highlights, None), [2, 1, 0]);
    assert_eq!(pick(Stage::Screen, None), [0, 1, 2]);
    c.begin();
    c.overrides = 2;
    let mut local = Decision::new(None, 0, Some(1));
    local.member = Some(a);
    c.register(Stage::Highlights, &mut local);
    assert_eq!(local.order[0], 1);
}
