//! Chunk-level broad phase above the immutable pages of each placement pool.
use super::{HashMap, InstanceSource, InstanceTable3D};
use crate::scene3d::{
    SceneCamera,
    bounds::Bounds3D,
    visibility::{Frustum, VisibilityIndex},
};

struct Chunk {
    key: u64,
    origin: crate::Point3D,
    bounds: Bounds3D,
    table: InstanceTable3D,
}

/// Spatial index for independent world-space placement pools. Publish a
/// snapshot only when that chunk changes. A chunk owns no renderer state.
#[derive(Default)]
pub struct InstanceChunks3D {
    chunks: Vec<Chunk>,
    slots: HashMap<u64, usize>,
    index: Option<VisibilityIndex>,
    rebuilds: u64,
    refits: u64,
}

impl InstanceChunks3D {
    /// The caller supplies an upper bound on distance from each placement
    /// origin to its furthest vertex, including scale and animation. Tables
    /// must be complete local snapshots. Mount them at the returned origin.
    /// Empty pools unload the chunk. Invalid input leaves the old chunk live.
    pub fn publish(
        &mut self,
        key: u64,
        origin: crate::Point3D,
        table: InstanceTable3D,
        radius: f32,
    ) -> bool {
        let Some(offset) = origin.narrow() else {
            return false;
        };
        if !radius.is_finite() || radius < 0. {
            return false;
        }
        let Some(InstanceSource::Paged(pages)) = &table.source else {
            return false;
        };
        if table.rows != (0..pages.len) {
            return false;
        }
        if table.is_empty() {
            self.remove(key);
            return true;
        }
        let bounds = Bounds3D {
            min: std::array::from_fn(|axis| {
                (offset[axis] + pages.bounds[0][axis] - radius).next_down()
            }),
            max: std::array::from_fn(|axis| {
                (offset[axis] + pages.bounds[1][axis] + radius).next_up()
            }),
        };
        if !bounds.is_finite() {
            return false;
        }
        let chunk = Chunk {
            key,
            origin,
            bounds,
            table,
        };
        if let Some(&slot) = self.slots.get(&key) {
            let changed = self.chunks[slot].bounds != bounds;
            self.chunks[slot] = chunk;
            if changed && let Some(index) = &mut self.index {
                if let Some(n) =
                    index.refit_bounds(self.chunks.len(), &[slot as u32], |_| Some(bounds))
                {
                    self.refits += n as u64;
                } else {
                    self.index = None;
                }
            }
        } else {
            self.index = None;
            self.slots.insert(key, self.chunks.len());
            self.chunks.push(chunk);
        }
        true
    }

    /// Drop this index's reference. Existing frames keep their frozen rows.
    pub fn remove(&mut self, key: u64) -> Option<InstanceTable3D> {
        let slot = self.slots.remove(&key)?;
        let chunk = self.chunks.swap_remove(slot);
        if let Some(moved) = self.chunks.get(slot) {
            self.slots.insert(moved.key, slot);
        }
        self.index = None;
        Some(chunk.table)
    }
    pub(super) fn bounds(&self, key: u64) -> Option<Bounds3D> {
        Some(self.chunks[*self.slots.get(&key)?].bounds)
    }

    pub fn get(&self, key: u64) -> Option<&InstanceTable3D> {
        Some(&self.chunks[*self.slots.get(&key)?].table)
    }
    /// Conservative camera candidates ordered by stable chunk key. Query
    /// additional light or simulation volumes separately if needed.
    pub fn visible(&mut self, camera: &SceneCamera) -> Vec<(u64, crate::Point3D, InstanceTable3D)> {
        if self.chunks.is_empty() {
            return Vec::new();
        }
        if self.index.is_none() {
            self.index =
                VisibilityIndex::from_bounds(self.chunks.iter().map(|c| c.bounds).collect());
            self.rebuilds += 1;
        }
        let mut result = Vec::new();
        if let Some(index) = &self.index {
            index.visit_selection(&Frustum::new(camera), |slot, _| {
                let chunk = &self.chunks[slot];
                result.push((chunk.key, chunk.origin, chunk.table.clone()));
            });
        }
        result.sort_unstable_by_key(|r| r.0);
        result
    }
    /// Cumulative full index builds and individual refitted BVH nodes.
    pub fn index_work(&self) -> (u64, u64) {
        (self.rebuilds, self.refits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Point3D,
        scene3d::{
            InstancePool3D, InstanceTableRow,
            camera::{CameraNode, SceneCameraSettings},
        },
    };
    use nalgebra::{UnitQuaternion, Vector3};
    fn camera(x: f32) -> SceneCamera {
        SceneCamera::from_node(
            &CameraNode {
                eye: Vector3::new(x, 0., 8.),
                rotation: UnitQuaternion::identity(),
                settings: SceneCameraSettings::orthographic(4., 2., 0.5, 15.).unwrap(),
                lod_bias: 1.,
                layers: 1,
            },
            [400., 200.],
        )
        .unwrap()
    }
    fn row(x: f64) -> InstanceTableRow {
        InstanceTableRow {
            position: Point3D::new(x, 0., 0.),
            ..Default::default()
        }
    }
    #[test]
    fn hundred_thousand_instances_refit_one_leaf_and_restore_membership() {
        let mut chunks = InstanceChunks3D::default();
        let mut pools: Vec<_> = (0..100)
            .map(|i| {
                let mut pool = InstancePool3D::default();
                for _ in 0..1000 {
                    pool.insert(row(0.)).unwrap();
                }
                assert!(chunks.publish(
                    i,
                    Point3D::new(i as f64 * 10., 0., 0.),
                    pool.snapshot(),
                    0.5
                ));
                pool
            })
            .collect();
        let view = camera(0.);
        let old = chunks.visible(&view);
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].2.len(), 1000);
        assert_eq!(chunks.visible(&camera(990.))[0].0, 99);
        let origin = Point3D::new(120., 0., 0.);
        let handle = pools[12].handle(12).unwrap();
        assert!(pools[12].update(handle, row(-120.)));
        assert!(chunks.publish(12, origin, pools[12].snapshot(), 0.5));
        assert_eq!(
            chunks
                .visible(&view)
                .iter()
                .map(|c| c.0)
                .collect::<Vec<_>>(),
            [0, 12]
        );
        let (builds, refits) = chunks.index_work();
        assert_eq!(builds, 1);
        assert!((1..10).contains(&refits));
        assert!(!chunks.publish(12, origin, pools[12].snapshot().slice(0, 32), 0.));
        assert!(!chunks.publish(12, origin, pools[12].snapshot(), f32::NAN));
        assert!(pools[12].remove(handle));
        chunks.publish(12, origin, pools[12].snapshot(), 0.5);
        assert_eq!(chunks.visible(&view).len(), 1);
        assert_eq!(chunks.index_work().0, 1);
        chunks.remove(0).unwrap();
        assert!(chunks.visible(&view).is_empty());
        assert_eq!(chunks.visible(&camera(990.))[0].0, 99);
        assert_eq!(old[0].2.len(), 1000);
        chunks.publish(
            99,
            Point3D::default(),
            InstancePool3D::default().snapshot(),
            0.,
        );
        assert!(chunks.get(99).is_none());
    }

    #[test]
    fn stream_prefetch_hysteresis_budget_and_stale_completion() {
        use crate::scene3d::{ChunkSpec3D, InstanceStream3D, StreamBudget3D};
        let spec = |key: u64| {
            let x = key as f64 * 12.;
            ChunkSpec3D {
                key,
                origin: Point3D::new(x, 0., 0.),
                bounds: crate::Bounds3D::new(
                    Point3D::new(x - 1., -1., -1.),
                    Point3D::new(x + 1., 1., 1.),
                ),
                radius: 0.5,
                bytes: 1024,
            }
        };
        assert!(InstanceStream3D::new([spec(0), spec(0)]).is_none());
        let mut stream = InstanceStream3D::new((0..100).map(spec)).unwrap();
        let budget = StreamBudget3D {
            bytes: 2048,
            max_in_flight: 3,
            margin: 3.,
        };
        let mut pool = InstancePool3D::default();
        pool.insert(row(0.)).unwrap();
        let mut first = stream.update(&camera(0.), [25., 0., 0.], budget).unwrap();
        assert_eq!(
            first.requests.iter().map(|r| r.key).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!((first.skipped, first.reserved_bytes), (1, 2048));
        let stale = first.requests.pop().unwrap();
        let visible = first.requests.pop().unwrap();
        let snapshot = pool.snapshot();
        std::thread::spawn(move || visible.complete(snapshot))
            .join()
            .unwrap();
        let frame = stream.update(&camera(0.), [0.; 3], budget).unwrap();
        assert_eq!(frame.visible[0].0, 0);
        assert!(stale.cancelled());
        // Outside the 4-unit half width, but still inside the exit margin.
        let frame = stream.update(&camera(6.), [0.; 3], budget).unwrap();
        assert!(frame.visible.is_empty());
        assert!(frame.evicted.is_empty());
        let mut frame = stream.update(&camera(12.), [0.; 3], budget).unwrap();
        assert_eq!(frame.evicted, [0]);
        let newer = frame.requests.pop().unwrap();
        assert_eq!(newer.key, 1);
        stale.complete(pool.snapshot());
        let mut frame = stream.update(&camera(12.), [0.; 3], budget).unwrap();
        assert!(frame.visible.is_empty() && frame.requests.is_empty());
        assert_eq!(frame.pending, 1);
        newer.complete(pool.snapshot());
        frame = stream.update(&camera(12.), [0.; 3], budget).unwrap();
        assert_eq!(frame.visible[0].0, 1);
        assert_eq!(frame.pending, 0);
        assert!(stream.update(&camera(12.), [f32::NAN; 3], budget).is_none());
        assert!(stream.ready().get(1).is_some());
        let zero = StreamBudget3D { bytes: 0, ..budget };
        assert_eq!(
            stream.update(&camera(12.), [0.; 3], zero).unwrap().evicted,
            [1]
        );
        let mut single = StreamBudget3D {
            max_in_flight: 1,
            ..budget
        };
        let frame = stream.update(&camera(0.), [12., 0., 0.], single).unwrap();
        assert_eq!(frame.requests.len(), 1);
        drop(frame);
        single.max_in_flight = 2;
        assert_eq!(
            stream.update(&camera(0.), [0.; 3], single).unwrap().failed,
            [0]
        );
        let mut frame = stream.update(&camera(0.), [0.; 3], single).unwrap();
        pool.insert(row(12.)).unwrap();
        frame.requests.pop().unwrap().complete(pool.snapshot());
        assert_eq!(
            stream.update(&camera(0.), [0.; 3], single).unwrap().failed,
            [0]
        );
        assert!(stream.ready().get(0).is_none());
    }
}
