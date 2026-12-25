//! Common ability and fixed-step effect rules for ECS storage and UI controllers.
use crate::world::CastGate;

/// Fixed-step services consume a nonnegative elapsed count before actions.
/// Paused frames pass zero, and an already expired timer remains expired.
pub fn remaining(ticks: i64, elapsed: i64) -> i64 {
    ticks.saturating_sub(elapsed.max(0)).max(0)
}

pub fn ready(enabled: bool, remaining: i64) -> bool {
    check(enabled, remaining, 1, 0, 0) == CastGate::Ready
}

pub fn check(enabled: bool, remaining: i64, charges: i64, energy: i64, cost: i64) -> CastGate {
    if !enabled {
        CastGate::Disabled
    } else if remaining > 0 {
        CastGate::CoolingDown
    } else if charges <= 0 {
        CastGate::Empty
    } else if energy < cost {
        CastGate::Insufficient
    } else {
        CastGate::Ready
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stacking {
    Replace,
    Strongest,
    Add { cap: u32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub strength: u32,
    pub remaining: u32,
}
impl Effect {
    pub fn merge(self, old: Option<Self>, policy: Stacking) -> Option<Self> {
        if self.remaining == 0 || self.strength == 0 {
            return None;
        }
        let old = old.unwrap_or(Self {
            strength: 0,
            remaining: 0,
        });
        let strength = match policy {
            Stacking::Replace => self.strength,
            Stacking::Strongest => self.strength.max(old.strength),
            Stacking::Add { cap } => {
                stack(old.strength.into(), self.strength.into(), cap.into()) as u32
            }
        };
        (strength != 0).then_some(Self {
            strength,
            remaining: if policy == Stacking::Replace {
                self.remaining
            } else {
                self.remaining.max(old.remaining)
            },
        })
    }
    pub fn advance(&mut self, ticks: u32) -> bool {
        self.remaining = remaining(self.remaining.into(), ticks.into()) as u32;
        self.remaining == 0
    }
}
pub(super) fn stack(current: i64, amount: i64, limit: i64) -> i64 {
    current.saturating_add(amount).min(limit)
}
