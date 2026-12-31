//! Opt-in command timestamps share the submission's readback and clock.
//! A physical render/compute pass gets one pair even when XRG merged draws.
//! Keep all device objects on the recording side of the receipt.
use super::*;
use crate::viewport_gpu_timing::QueryPages;
use std::sync::{Arc, OnceLock};

/// One observed physical group. Equal endpoints mean that the GPU clock
/// cannot distinguish them. No part of a merged duration is estimated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueCommand {
    pub passes: Vec<usize>,
    pub labels: Vec<String>,
    pub pipe: Pipe,
    pub independent: bool,
    pub range: [u64; 2],
}

impl QueueCommand {
    pub(super) fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "passes":self.passes, "labels":self.labels, "pipe":format!("{:?}", self.pipe),
            "queue":if self.independent {"Compute"} else {"Primary"},
            "start_ns":self.range[0], "end_ns":self.range[1]
        })
    }
}

type Raw = Arc<OnceLock<Vec<[u64; 2]>>>;

pub(super) struct Layout {
    /// Indices are the original declaration IDs, even on a re-ordered graph.
    stamps: Vec<Option<usize>>,
    primary_count: usize,
    groups: Vec<QueueCommand>,
    native: Vec<(Range<usize>, Raw)>,
}

impl Layout {
    pub fn new(
        exec: &OverlapArena,
        split: bool,
        base: usize,
        individual: bool,
    ) -> Option<Box<Self>> {
        let arena = &exec.arena;
        let mut stamps = vec![None; arena.tasks.len()];
        let mut groups = Vec::new();
        let mut native = Vec::new();
        let producers = exec.compute_candidates().collect::<BTreeSet<_>>();
        let group = |ids: &[usize], independent| QueueCommand {
            passes: ids.to_vec(),
            labels: ids.iter().map(|&i| arena.tasks[i].name.clone()).collect(),
            pipe: arena.tasks[ids[0]].pipe,
            independent,
            range: [0; 2],
        };
        for p in &arena.plan().passes {
            let i = p.index;
            if split && producers.contains(&i) {
                continue;
            }
            let ids = match &arena.tasks[i].program {
                Some(Program::Shader(_)) if !individual || p.pipe != Pipe::Compute => {
                    let Some(ids) = exec.programs.group(i) else {
                        continue;
                    };
                    ids
                }
                Some(Program::Transfer(t)) if t.is_final() => continue,
                // The caller can replace an encoder. Never issue paired
                // queries around opaque host commands.
                None if !producers.contains(&i) && !exec.primary.contains_key(&i) => continue,
                _ => std::slice::from_ref(&p.index),
            };
            stamps[i] = Some((base + groups.len()) * 2);
            groups.push(group(ids, false));
        }
        let primary_count = groups.len();
        if split {
            for interval in &exec.intervals {
                // This is the command list order used by NativeBatch::claim,
                // including nonconsecutive jobs sharing the same join.
                let begin = groups.len();
                for (_, indices) in &interval.region.joins {
                    for &slot in indices {
                        groups.push(group(&[interval.producers[slot].pass], true));
                    }
                }
                native.push((begin..groups.len(), Raw::default()));
            }
        }
        let bytes = (base as u64 + primary_count as u64).checked_mul(16)?;
        if groups.is_empty() || bytes > arena.device.limits().max_buffer_size {
            return None;
        }
        Some(Box::new(Self {
            stamps,
            primary_count,
            groups,
            native,
        }))
    }

    pub fn extra(&self) -> usize {
        self.primary_count
    }

    pub fn resolve(
        mut self,
        commands: &[u64],
        origin: u64,
        end: u64,
        period: f32,
    ) -> Result<Vec<QueueCommand>, String> {
        if commands.len() != self.primary_count * 2 {
            return Err("incomplete primary command timestamps".into());
        }
        let set = |group: &mut QueueCommand, a: u64, b: u64| -> Result<(), String> {
            if a == 0 || a < origin || b < a || b > end {
                return Err(format!(
                    "command {:?} is outside the submission clock",
                    group.passes
                ));
            }
            group.range = [a, b].map(|v| ((v - origin) as f64 * f64::from(period)).round() as u64);
            Ok(())
        };
        for (item, &[a, b]) in self.groups.iter_mut().zip(commands.as_chunks::<2>().0) {
            set(item, a, b)?;
        }
        for (range, rows) in self.native {
            let ticks = rows
                .get()
                .filter(|t| t.len() == range.len())
                .ok_or("incomplete compute command timestamps")?;
            for (item, &[a, b]) in self.groups[range].iter_mut().zip(ticks) {
                set(item, a, b)?;
            }
        }
        self.groups.sort_by_key(|item| item.range[0]);
        Ok(self.groups)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Stamps<'a>(pub Option<(&'a Layout, &'a QueryPages)>);
impl Stamps<'_> {
    pub fn record(
        self,
        pass: usize,
        enc: &mut wgpu::CommandEncoder,
        work: impl FnOnce(&mut wgpu::CommandEncoder) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some((layout, pages)) = self.0 else {
            return work(enc);
        };
        let Some(i) = layout.stamps[pass] else {
            return work(enc);
        };
        pages.stamp(enc, i);
        work(enc)?;
        pages.stamp(enc, i + 1);
        Ok(())
    }
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(in crate::rdg) struct Reporter {
    done: mpsc::SyncSender<Option<[u64; 3]>>,
    detail: Option<Raw>,
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
impl Reporter {
    pub(super) fn new(
        done: mpsc::SyncSender<Option<[u64; 3]>>,
        layout: Option<&Layout>,
        i: usize,
    ) -> Self {
        Self {
            done,
            detail: layout.and_then(|l| l.native.get(i)).map(|v| v.1.clone()),
        }
    }
    pub fn finish(self, mut times: impl Iterator<Item = Option<[u64; 3]>>) {
        // The normal feedback path keeps only three counters. Detailed
        // diagnostics use the existing native queries after queue retirement.
        let mut rows = Vec::new();
        let result = times.try_fold([u64::MAX, u64::MAX, 0], |[a, b, c], stamp| {
            let [x, y, z] = stamp?;
            if x == 0 || x > y || y >= z {
                return None;
            }
            if self.detail.is_some() {
                rows.push([y, z]);
            }
            Some([a.min(x), b.min(y), c.max(z)])
        });
        if let Some(detail) = self.detail {
            let _ = detail.set(rows);
        }
        let _ = self.done.try_send(result);
    }
}
