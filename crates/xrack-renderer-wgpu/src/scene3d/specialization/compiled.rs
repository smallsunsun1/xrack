//! Two-phase selection for lazily lowered programs. Resolve a candidate
//! before building a pipeline, then arm only the exact code that was encoded.
use super::{ACTIVE, Active, Decision, Family, Probe};
use std::hash::Hash;

#[cfg(xrg_live)]
pub(crate) type FrameCheck = std::rc::Rc<std::cell::Cell<bool>>;

/// Immutable compiler output and workload identity, reusable while the
/// source, extents and device limits remain unchanged. Never cache a ticket.
#[derive(Clone, Copy)]
pub(crate) struct Prepared<T: Copy> {
    family: Family<T>,
    request: super::Request,
}
impl<T: Copy> Prepared<T> {
    pub fn propose(&self) -> Option<Proposal<T>> {
        self.family.select(self.request)
    }

    /// A pending compiler job is transient. Keep it outside the workload
    /// identity and let ready families use the current calibration turn.
    #[cfg(xrg_live)]
    pub fn while_pending(mut self, pending: impl Fn(T) -> bool) -> Self {
        self.request.warming = self.family.choices.map(|(_, value)| pending(value));
        self
    }
}

pub(crate) struct Proposal<T: Copy> {
    #[cfg(xrg_live)]
    options: [T; 3],
    frame: Active,
    decision: Decision,
    pub value: T,
    pub incumbent: T,
}
impl<T: Copy> Family<T> {
    #[cfg(xrg_live)]
    pub(crate) fn cached(&self, size: [u32; 2], work: impl Hash) -> Option<T> {
        let frame = ACTIVE.with_borrow(Clone::clone)?;
        let request = self.request(size, work, true);
        let i = frame
            .service
            .0
            .borrow_mut()
            .cached(&frame.device, request)?;
        Some(self.choices[i].1)
    }
    pub(crate) fn propose(
        &self,
        size: [u32; 2],
        work: impl Hash,
        whole: bool,
    ) -> Option<Proposal<T>> {
        self.select(self.request(size, work, whole))
    }
    #[cfg(xrg_live)]
    pub(crate) fn prepare_frame(&self, size: [u32; 2], work: impl Hash) -> Prepared<T> {
        Prepared {
            family: *self,
            request: self.request(size, work, true),
        }
    }

    pub(crate) fn prepare(&self, size: [u32; 2], work: impl Hash) -> Prepared<T> {
        Prepared {
            family: *self,
            request: self.request(size, work, false),
        }
    }
    fn select(&self, request: super::Request) -> Option<Proposal<T>> {
        let frame = ACTIVE.with_borrow(Clone::clone)?;
        #[cfg(all(test, xrg_live))]
        if frame.service.0.borrow().independent {
            return None;
        }
        let decision = frame.service.select(&frame.device, request);
        Some(Proposal {
            #[cfg(xrg_live)]
            options: self.choices.map(|(_, v)| v),
            frame,
            decision,
            value: self.choices[decision.order[0]].1,
            incumbent: self.choices[decision.incumbent].1,
        })
    }
    /// Map legal compiler shapes to resident pipeline slots. Skip unknown,
    /// duplicate and unsupported shapes and preserve the cost model's seed.
    pub(crate) fn generated(
        name: &'static str,
        revision: u32,
        groups: [[u32; 2]; 3],
        seed: T,
        mut map: impl FnMut([u32; 2]) -> Option<(&'static str, T)>,
    ) -> Option<Self>
    where
        T: Eq,
    {
        let mut rows = [("", seed); 3];
        let mut n = 0;
        for group in groups {
            if group.contains(&0) {
                continue;
            }
            let Some(row) = map(group) else {
                continue;
            };
            if rows[..n].iter().any(|r| r.1 == row.1) {
                continue;
            }
            rows[n] = row;
            if row.1 == seed {
                rows.swap(0, n);
            }
            n += 1;
        }
        if n < 2 {
            return None;
        }
        let pair = Self::new(name, revision, rows[0], rows[1]);
        Some(if n == 3 {
            pair.with_third(rows[2])
        } else {
            pair
        })
    }
}
impl<T: Copy> Proposal<T> {
    #[cfg(xrg_live)]
    pub fn participate(mut self, stage: super::joint::Stage) -> Self {
        self.frame
            .service
            .0
            .borrow_mut()
            .composition
            .register(stage, &mut self.decision);
        self.value = self.options[self.decision.order[0]];
        self
    }
    #[cfg(xrg_live)]
    pub fn sampling(&self) -> bool {
        self.decision.sample
    }

    pub fn stable(&self) -> bool {
        self.decision.settled && !self.decision.sample
    }
    pub fn arm(self, count: usize) -> Option<Probe> {
        if !self.decision.sample {
            return None;
        }
        self.frame.service.0.borrow_mut().begin(
            &self.frame.device,
            self.frame.period,
            count,
            self.decision,
        )
    }
    pub fn unavailable(self, failed: bool) {
        #[cfg(xrg_live)]
        self.frame.service.0.borrow_mut().composition.invalidate();
        if failed {
            self.frame
                .service
                .reject(self.decision, self.decision.order[0]);
        } else {
            self.frame.service.defer(self.decision);
        }
    }
    #[cfg(xrg_live)]
    pub fn graph(self) -> Option<super::joint::Measurement> {
        if !self.decision.sample {
            return None;
        }
        let check = FrameCheck::default();
        let tx = self
            .frame
            .service
            .0
            .borrow_mut()
            .graph_probe(self.decision, check.clone())?;
        Some((tx, check))
    }
}

#[test]
fn specialization_generated_filters_duplicates_and_prioritizes_the_device_seed() {
    let map = |g: [u32; 2]| match g {
        [16, 8] => Some(("wide", 1)),
        [8, 8] => Some(("square", 2)),
        _ => None,
    };
    assert!(Family::generated("test", 1, [[8, 8], [8, 8], [0, 0]], 1, map).is_none());
    let pair = Family::generated("test", 1, [[8, 8], [16, 8], [64, 64]], 1, map).unwrap();
    assert_eq!(pair.mask, 3);
    assert_eq!(pair.choose_frame([16, 16], ()), 1);
}
