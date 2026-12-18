//! A bounded, asynchronous 32-byte readback per pointer query.
use super::*;
use std::task::Poll;
use xrack_runtime::ViewRay3D;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldHit {
    pub actor: u32,
    pub geometry: u32,
    pub triangle: u32,
    pub distance: f32,
    pub normal: Float3,
}
pub struct WorldPick(mpsc::Receiver<Result<Option<WorldHit>>>);
impl WorldPick {
    pub fn poll(&self) -> Poll<Result<Option<WorldHit>>> {
        match self.0.try_recv() {
            Ok(r) => Poll::Ready(r),
            Err(mpsc::TryRecvError::Empty) => Poll::Pending,
            Err(_) => Poll::Ready(Err("GPU pick expired".into())),
        }
    }
}
pub(crate) struct Query {
    data: Vec<u8>,
    ignored: Vec<u8>,
    tx: mpsc::Sender<Result<Option<WorldHit>>>,
}
impl GpuWorld {
    /// Queue a ray against the next prepared view. Exclusions are actor
    /// indices. Poll the ticket after device progress; drawing never waits.
    pub fn pick(&self, ray: ViewRay3D, exclude: &[u32]) -> Result<WorldPick> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive world pick")?;
        if state.picks.len() >= 16 {
            return Err("too many pending GPU picks".into());
        }
        let o = ray.origin;
        let v = ray.direction;
        let len = v.x.hypot(v.y).hypot(v.z);
        let values = [
            o.x,
            o.y,
            o.z,
            ray.near_distance,
            v.x / len,
            v.y / len,
            v.z / len,
            ray.far_distance.min(f64::from(f32::MAX)),
        ]
        .map(|v| v as f32);
        if !ray.valid
            || !len.is_finite()
            || len <= 0.
            || !finite(values)
            || ray.near_distance < 0.
            || ray.far_distance.is_nan()
            || ray.far_distance <= ray.near_distance
        {
            return Err("invalid view ray".into());
        }
        let mut mask = vec![0u32; state.batch.capacity.div_ceil(32) as usize];
        for &id in exclude {
            if id as usize >= state.bindings.len() {
                return Err("invalid pick exclusion".into());
            }
            mask[id as usize / 32] |= 1 << (id % 32);
        }
        let (tx, rx) = mpsc::channel();
        let mut data = Vec::new();
        floats(&mut data, values);
        let mut ignored = Vec::new();
        words(&mut ignored, mask);
        state.picks.push(Query { data, ignored, tx });
        drop(state);
        self.registration.invalidate();
        Ok(WorldPick(rx))
    }
}
pub(super) struct Picker {
    test: wgpu::ComputePipeline,
    reduce: Compute,
    hits: Buffer,
}
impl Resources {
    pub(super) fn pick(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        count: u32,
        queries: &mut Vec<Query>,
    ) {
        if queries.is_empty() {
            return;
        }
        let selection = self
            .paging
            .as_ref()
            .filter(|s| s.clustered())
            .and(self.meshlets.as_ref());
        let device = &self.device;
        let pick = self.picker.get_or_insert_with(|| {
            let module = shader(
                device,
                "World picking",
                concat!(
                    include_str!("../geometry.wgsl"),
                    "\n",
                    include_str!("../pick.wgsl")
                ),
            );
            let hits = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("World hit scratch"),
                size: (self.actors.size() / 80 + 1) * 32,
                usage: Use::COPY_SRC | Use::STORAGE,
                mapped_at_creation: false,
            });
            let test = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Pick world geometry"),
                layout: None,
                module: &module,
                entry_point: Some(if selection.is_some() {
                    "pick_clusters"
                } else {
                    "pick_actor"
                }),
                cache: None,
                compilation_options: Default::default(),
            });
            let reduce = Compute::new(
                device,
                &module,
                "pick_nearest",
                &[&[(0, &self.uniforms), (7, &hits)]],
            );
            Picker { hits, test, reduce }
        });
        for q in queries.drain(..) {
            let ray = buffer(device, "Pick ray", &q.data, Use::UNIFORM);
            let mask = buffer(device, "Unpickable rows", &q.ignored, Use::STORAGE);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("World pick inputs"),
                layout: &pick.test.get_bind_group_layout(0),
                entries: &[
                    (0, &self.uniforms),
                    (1, &self.actors),
                    (2, &self.mesh),
                    (3, &self.poses),
                    (4, &self.flags),
                    selection.map_or((5, &self.ranges), |m| (9, &m.clusters)),
                    (6, &ray),
                    (7, &pick.hits),
                    (8, &mask),
                    (14, &self.pose_map),
                ]
                .map(|(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                }),
            });
            if count > 0 {
                let mut pass = crate::viewport_gpu_timing::compute_pass(
                    enc,
                    &wgpu::ComputePassDescriptor {
                        label: Some("pick_actor"),
                        timestamp_writes: None,
                    },
                );
                pass.set_pipeline(&pick.test);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(count, 1, 1);
            }
            pick.reduce.dispatch(enc, 0, [1; 3]);
            let stage = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("World pick result"),
                size: 32,
                usage: Use::COPY_DST | Use::MAP_READ,
                mapped_at_creation: false,
            });
            enc.copy_buffer_to_buffer(&pick.hits, 0, &stage, 0, 32);
            let view = stage.clone();
            enc.map_buffer_on_submit(&stage, wgpu::MapMode::Read, .., move |status| {
                let result = status.map_err(|e| e.to_string()).and_then(|()| {
                    let bytes = view
                        .slice(..)
                        .get_mapped_range()
                        .map_err(|e| e.to_string())?;
                    let word =
                        |i: usize| u32::from_le_bytes(std::array::from_fn(|k| bytes[i * 4 + k]));
                    Ok(word(1).checked_sub(1).map(|actor| WorldHit {
                        actor,
                        distance: f32::from_bits(word(0)),
                        geometry: word(2),
                        triangle: word(3),
                        normal: std::array::from_fn(|i| f32::from_bits(word(i + 4))),
                    }))
                });
                if result.is_ok() {
                    view.unmap();
                }
                let _ = q.tx.send(result);
            });
        }
    }
}
