//! Replay performance hints only. Graphs, barriers, slots and handles are
//! always rebuilt against the current device, declarations and byte budget.
use super::*;
use crate::scene3d::xrs_profile::{Cache, hash};
use std::hash::Hash;

enum State {
    Loading,
    Learning,
    Checking {
        prior: Option<Plan>,
        median: u64,
        upper: u64,
    },
    Verified,
}

pub(super) struct Profile {
    cache: Cache,
    key: u64,
    state: State,
}

fn order(plan: &Plan) -> u64 {
    hash((
        plan.allocated_bytes,
        plan.passes.iter().map(|p| p.index).collect::<Vec<_>>(),
    ))
}

impl TimedArena {
    /// Opt into schedule reuse for a repeatable workload. Supply the identity
    /// of opaque commands and their cost-relevant parameters before the first
    /// encode. Resources, device, driver and allocation limit are also keyed.
    pub fn set_workload(&mut self, workload: impl Hash) -> Result<(), String> {
        if self.profile.is_some()
            || self.pending.is_some()
            || !self.warm
            || self.history.is_some()
            || self.invalid != 0
        {
            return Err("register a schedule workload once before encoding".into());
        }
        if self.stable {
            return Ok(());
        }
        let signature = (
            "rdg-costs-v1",
            std::env::var("XRACK_XRG_PROFILE_TAG").unwrap_or_default(),
        );
        let cache = std::env::var_os("XRACK_XRG_PROFILE_CACHE")
            .and_then(|dir| Cache::open(dir.into(), &self.device, "schedules", true, &signature))
            .unwrap_or_else(|| Cache::session(&self.device, &signature));
        self.attach_cache(workload, cache);
        Ok(())
    }

    pub(super) fn attach_cache(&mut self, workload: impl Hash, cache: Cache) {
        let (program, _) = overlap::automatic::identity(&self.graph, self.arena.plan(), &[], &[]);
        let key = hash((program, self.graph.tasks.len(), self.limit, workload));
        self.profile = Some(Profile {
            cache,
            key,
            state: State::Loading,
        });
    }

    /// A restored order is provisional until five new GPU intervals validate
    /// it. This returns false for a rejected or partially read profile.
    pub fn restored(&self) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|p| matches!(p.state, State::Checking { .. } | State::Verified))
    }

    // No blocking I/O on the rendering thread. While a read is pending
    // execute the legal initial plan without taking a learning sample.
    pub(super) fn load_schedule(&mut self) -> bool {
        let Some(profile) = &mut self.profile else {
            return true;
        };
        if !matches!(profile.state, State::Loading) {
            return true;
        }
        if !profile.cache.ready() {
            return false;
        }
        profile.state = State::Learning;
        let base = self.arena.plan();
        let Some((winner, median, upper, ns)) = profile
            .cache
            .lookup_schedule(profile.key, base.passes.len())
        else {
            return true;
        };
        let mut times = vec![0; self.graph.tasks.len()];
        let mut ids = base.passes.iter().map(|p| p.index).collect::<Vec<_>>();
        ids.sort_unstable();
        for (i, value) in ids.into_iter().zip(ns) {
            times[i] = value;
        }
        let prior = if order(base) == winner {
            None
        } else {
            // Recompute the candidate using only live durations. A cached
            // fingerprint is never interpreted as a sequence of commands.
            let Ok(next) = self
                .graph
                .compile_inner(false, true, Some((&times, self.limit)))
            else {
                return true;
            };
            if order(&next) != winner {
                return true;
            }
            let original = base.clone();
            if self.arena.replace_plan(&self.graph, next).is_err() {
                return true;
            }
            Some(original)
        };
        self.history = Some(times);
        profile.state = State::Checking {
            prior,
            median,
            upper,
        };
        event(
            || serde_json::json!({"type":"schedule_replay","phase":"checking","median_ns":median,"upper_ns":upper}),
        );
        true
    }

    pub(super) fn cancel_replay(&mut self) -> Option<Plan> {
        let profile = self.profile.as_mut()?;
        let old = std::mem::replace(&mut profile.state, State::Learning);
        if let State::Checking { prior, .. } = old {
            self.history = None;
            return prior;
        }
        None
    }

    pub(super) fn validate_replay(&mut self, span: u64, high: u64) -> Result<bool, String> {
        let Some(Profile {
            state: State::Checking { median, upper, .. },
            ..
        }) = self.profile.as_ref()
        else {
            return Ok(false);
        };
        let (median, upper) = (*median, *upper);
        let losses = self.rows.iter().filter(|r| r.span > median).count() as u32;
        let reject = reject_regression(median, span, upper, high, losses, true);
        event(|| {
            serde_json::json!({"type":"schedule_replay","phase":if reject {"relearn"} else {"verified"},
            "median_ns":[median,span],"upper_ns":[upper,high]})
        });
        if reject {
            if let Some(plan) = self.cancel_replay() {
                self.arena.replace_plan(&self.graph, plan)?;
            }
            self.warm = true;
        } else {
            self.measurements = [Some(median), Some(span)];
            self.upper = [Some(upper), Some(high)];
            if let Some(profile) = &mut self.profile {
                profile.state = State::Verified;
            }
            self.stable = true;
            self.queries = None;
        }
        Ok(true)
    }

    pub(super) fn save_schedule(&mut self) {
        let (Some(profile), Some(history)) = (&mut self.profile, &self.history) else {
            return;
        };
        let accepted = usize::from(!self.reverted && self.measurements[1].is_some());
        let (Some(span), Some(upper)) = (self.measurements[accepted], self.upper[accepted]) else {
            return;
        };
        let live = history
            .iter()
            .copied()
            .filter(|&t| t != 0)
            .collect::<Vec<_>>();
        if live.len() == self.arena.plan().passes.len() {
            profile
                .cache
                .store_schedule(profile.key, order(self.arena.plan()), span, upper, &live);
        }
    }
}
