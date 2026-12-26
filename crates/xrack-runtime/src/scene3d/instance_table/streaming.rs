//! Bounded camera-driven instance streaming. Asset work is dispatched
//! through owned requests and never blocks frame preparation.
use super::{InstanceChunks3D, InstanceTable3D};
use crate::{
    Point3D,
    scene3d::{
        SceneCamera,
        bounds::{Bounds3D, SceneBounds3D},
        visibility::{Frustum, VisibilityIndex},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[derive(Clone, Copy, Debug)]
pub struct ChunkSpec3D {
    pub key: u64,
    pub origin: Point3D,
    /// Conservative catalog bounds including the mesh radius, in world coordinates.
    pub bounds: SceneBounds3D,
    pub radius: f32,
    /// Estimated GPU working set including all meshes sharing the chunk.
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct StreamBudget3D {
    pub bytes: u64,
    pub max_in_flight: usize,
    /// Keep previously selected chunks within this many extra world units.
    pub margin: f32,
}

struct Completion {
    key: u64,
    cancelled: Arc<AtomicBool>,
    table: Option<InstanceTable3D>,
}

/// Move to a worker. Drop to report failure. An obsolete request can be
/// abandoned at any time and never publishes over a newer generation.
pub struct ChunkRequest3D {
    pub key: u64,
    message: Option<Completion>,
    queue: mpsc::Sender<Completion>,
}
impl ChunkRequest3D {
    pub fn cancelled(&self) -> bool {
        self.message
            .as_ref()
            .is_none_or(|result| result.cancelled.load(Ordering::Acquire))
    }
    pub fn complete(mut self, table: InstanceTable3D) {
        if let Some(message) = &mut self.message {
            message.table = Some(table);
        }
    }
}
impl Drop for ChunkRequest3D {
    fn drop(&mut self) {
        if let Some(message) = self.message.take() {
            let _ = self.queue.send(message);
        }
    }
}

#[derive(Default)]
pub struct StreamFrame3D {
    pub requests: Vec<ChunkRequest3D>,
    pub visible: Vec<(u64, Point3D, InstanceTable3D)>,
    pub evicted: Vec<u64>,
    pub failed: Vec<u64>,
    pub reserved_bytes: u64,
    pub pending: usize,
    pub skipped: usize,
}

/// A catalog BVH for loading and a second BVH for ready placements.
/// The application owns its executor and file format.
pub struct InstanceStream3D {
    entries: Vec<(ChunkSpec3D, Bounds3D)>,
    index: VisibilityIndex,
    ready: InstanceChunks3D,
    selected: BTreeSet<u64>,
    loading: BTreeMap<u64, Arc<AtomicBool>>,
    queue: mpsc::Sender<Completion>,
    done: mpsc::Receiver<Completion>,
    active: usize,
}
impl InstanceStream3D {
    /// Reject empty or duplicate catalogs and non-finite spatial metadata.
    pub fn new(catalog: impl IntoIterator<Item = ChunkSpec3D>) -> Option<Self> {
        let mut entries = Vec::new();
        for spec in catalog {
            if spec.bytes == 0
                || !spec.radius.is_finite()
                || spec.radius < 0.
                || !spec.bounds.valid()
            {
                return None;
            }
            spec.origin.narrow()?;
            let bounds = Bounds3D {
                min: spec.bounds.min().narrow()?,
                max: spec.bounds.max().narrow()?,
            };
            entries.push((spec, bounds));
        }
        entries.sort_unstable_by_key(|e| e.0.key);
        if entries.windows(2).any(|w| w[0].0.key == w[1].0.key) {
            return None;
        }
        let index = VisibilityIndex::from_bounds(entries.iter().map(|e| e.1).collect())?;
        let (queue, done) = mpsc::channel();
        Some(Self {
            entries,
            index,
            ready: Default::default(),
            selected: Default::default(),
            loading: Default::default(),
            queue,
            done,
            active: 0,
        })
    }
    pub fn ready(&self) -> &InstanceChunks3D {
        &self.ready
    }

    /// Supply velocity times lookahead time as the predicted translation.
    /// Invalid motion or margin does not mutate the working set.
    pub fn update(
        &mut self,
        camera: &SceneCamera,
        travel: [f32; 3],
        budget: StreamBudget3D,
    ) -> Option<StreamFrame3D> {
        if !travel.into_iter().all(f32::is_finite)
            || !budget.margin.is_finite()
            || budget.margin < 0.
        {
            return None;
        }
        let view = Frustum::new(camera);
        let ahead = view.swept(travel, 0.);
        let query = view.swept(travel, budget.margin);
        let eye = nalgebra::Vector3::from(camera.eye_position().map(f64::from));
        let mut candidates = Vec::new();
        self.index.visit_selection(&query, |i, _| {
            let (spec, bounds) = self.entries[i];
            let rank = if view.intersects(bounds) {
                0
            } else if ahead.intersects(bounds) {
                1
            } else if self.selected.contains(&spec.key) {
                2
            } else {
                return;
            };
            candidates.push((rank, bounds.distance_squared(eye), i));
        });
        candidates.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        let mut frame = StreamFrame3D::default();
        let mut next = BTreeSet::new();
        candidates.retain(|&(_, _, i)| {
            let spec = self.entries[i].0;
            if spec.bytes > budget.bytes - frame.reserved_bytes {
                frame.skipped += 1;
                return false;
            }
            frame.reserved_bytes += spec.bytes;
            next.insert(spec.key);
            true
        });
        for &key in self.selected.difference(&next) {
            if let Some(old) = self.loading.remove(&key) {
                old.store(true, Ordering::Release);
            }
            if self.ready.remove(key).is_some() {
                frame.evicted.push(key);
            }
        }
        self.selected = next;
        while let Ok(reply) = self.done.try_recv() {
            self.active -= 1;
            if !self
                .loading
                .get(&reply.key)
                .is_some_and(|flag| Arc::ptr_eq(flag, &reply.cancelled))
            {
                continue;
            }
            self.loading.remove(&reply.key);
            let key = reply.key;
            if !self.accept(reply) {
                frame.failed.push(key);
            }
        }
        for (_, _, i) in candidates {
            if self.active >= budget.max_in_flight {
                break;
            }
            let key = self.entries[i].0.key;
            if self.ready.get(key).is_some()
                || self.loading.contains_key(&key)
                || frame.failed.contains(&key)
            {
                continue;
            }
            let cancelled = Arc::new(AtomicBool::new(false));
            self.loading.insert(key, cancelled.clone());
            self.active += 1;
            frame.requests.push(ChunkRequest3D {
                key,
                queue: self.queue.clone(),
                message: Some(Completion {
                    key,
                    cancelled,
                    table: None,
                }),
            });
        }
        frame.visible = self.ready.visible(camera);
        frame.pending = self.active;
        Some(frame)
    }
    fn accept(&mut self, reply: Completion) -> bool {
        let key = reply.key;
        let Ok(index) = self.entries.binary_search_by_key(&key, |e| e.0.key) else {
            return false;
        };
        let (spec, limit) = self.entries[index];
        let Some(table) = reply.table else {
            return false;
        };
        if table.is_empty() || !self.ready.publish(key, spec.origin, table, spec.radius) {
            return false;
        }
        // Paged bounds include a one-ULP outward guard.
        if self.ready.bounds(key).is_some_and(|b| {
            (0..3).all(|axis| {
                b.min[axis] >= limit.min[axis].next_down()
                    && b.max[axis] <= limit.max[axis].next_up()
            })
        }) {
            return true;
        }
        self.ready.remove(key);
        false
    }
}
impl Drop for InstanceStream3D {
    fn drop(&mut self) {
        for flag in self.loading.values() {
            flag.store(true, Ordering::Release);
        }
    }
}
