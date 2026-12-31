//! Carry timing tickets across one-shot graph submissions on one device.
//! Retain no image, bind group, command encoder or transient heap. A busy
//! key can submit its current winner but cannot advance another trial.
use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

struct Session {
    trial: crate::specialization::QueueTrial,
    queries: Option<crate::viewport_gpu_timing::QueryPages>,
    pending: Option<Tracked>,
    last: Option<QueueSample>,
    details: Vec<QueueSample>,
}
#[derive(Default)]
struct Store {
    leased: BTreeMap<u64, QueuePolicy>,
    cache: VecDeque<(u64, Session)>,
}
#[derive(Clone, Default)]
pub(in crate::rdg) struct Sessions(Arc<Mutex<Store>>);
pub(super) struct Lease {
    saved: Option<Session>,
    pool: Sessions,
    key: u64,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let evicted = if let Ok(mut store) = self.pool.0.lock() {
            store.leased.remove(&self.key);
            if let Some(saved) = self.saved.take() {
                store.cache.push_front((self.key, saved));
            }
            if store.cache.len() > 32 {
                store.cache.pop_back()
            } else {
                None
            }
        } else {
            None
        };
        drop(evicted);
    }
}

impl Sessions {
    /// Reserve a stable primary result only when no sampling ticket is
    /// outstanding. Dropping the lease before submit consumes no hold time.
    pub(super) fn serial(&self, key: u64) -> Option<Box<Lease>> {
        let mut store = self.0.lock().ok()?;
        if store.leased.contains_key(&key) {
            return None;
        }
        let i = store
            .cache
            .iter()
            .position(|(k, s)| *k == key && s.pending.is_none() && s.trial.can_reuse_serial())?;
        let (_, saved) = store.cache.remove(i)?;
        store.leased.insert(key, QueuePolicy::Serial);
        Some(Box::new(Lease {
            pool: self.clone(),
            key,
            saved: Some(saved),
        }))
    }
}
impl OverlapArena {
    /// The caller takes a lease only while preparing and submitting a
    /// single frame. Never hold the registry lock across GPU API calls.
    pub(in crate::rdg) fn submit_cached(
        &mut self,
        policy: QueuePolicy,
    ) -> Result<
        (
            wgpu::SubmissionIndex,
            crate::specialization::Feedback,
            Option<QueueSample>,
        ),
        String,
    > {
        let mut lease = self.serial_lease.take().map(|v| *v);
        let replay = lease.is_some();
        let mut selected = policy;
        if !replay
            && self.ephemeral
            && policy == QueuePolicy::Auto
            && self.can_compare()
            && !self
                .tuning
                .as_ref()
                .is_some_and(tuning::Participant::probing)
        {
            let key = self.signature;
            let pool = self.lane.sessions.clone();
            {
                let mut store = pool.0.lock().map_err(|_| "queue sessions poisoned")?;
                if let Some(&winner) = store.leased.get(&key) {
                    selected = winner;
                } else {
                    let saved = store
                        .cache
                        .iter()
                        .position(|(k, _)| *k == key)
                        .and_then(|i| store.cache.remove(i))
                        .map(|(_, s)| s);
                    let preferred = saved
                        .as_ref()
                        .map_or(self.preferred(), |s| Self::policies()[s.trial.winner()]);
                    store.leased.insert(key, preferred);
                    lease = Some(Lease {
                        pool: pool.clone(),
                        key,
                        saved,
                    });
                }
            }
        }
        if let Some(saved) = lease.as_mut().and_then(|l| l.saved.take()) {
            self.trial = saved.trial;
            self.queries = saved.queries;
            self.pending = saved.pending;
            self.last = saved.last;
            self.details = saved.details;
        }
        if lease.is_some() && self.trial.key().is_none() {
            self.select_workload((), false);
        }
        let result = self.submit_managed(selected);
        if result.is_ok() && replay {
            let consumed = self.trial.reuse_serial();
            debug_assert!(consumed);
        }
        let feedback = self.feedback();
        let last = self.last_sample();
        if let Some(mut guard) = lease {
            guard.saved = Some(Session {
                trial: std::mem::replace(&mut self.trial, crate::specialization::QueueTrial::new()),
                queries: self.queries.take(),
                pending: self.pending.take(),
                last,
                details: std::mem::take(&mut self.details),
            });
        }
        Ok((result?, feedback, last))
    }
}
