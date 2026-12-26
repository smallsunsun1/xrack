//! Asynchronous broad phase for ordinary SceneView3D instance streams.
use std::{
    sync::{Arc, Weak, mpsc},
    task::Poll,
};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::{
    Point3D, Vector3D,
    scene3d::{self, Hit3D, SceneObject},
};

use super::buffer;

type Bounds = ([f32; 3], [f32; 3]);

#[derive(Default)]
pub(super) struct Picker {
    pipeline: Option<wgpu::ComputePipeline>,
    bounds: Option<(Weak<[SceneObject]>, Bounds)>,
}

/// A ray against an immutable snapshot. Drive the device normally and poll
/// until ready. A newer frame cannot change the hit returned by this ticket.
pub struct InstancePick {
    objects: Arc<[SceneObject]>,
    origin: Point3D,
    direction: Vector3D,
    distance: f64,
    layers: Option<i64>,
    readback: Option<mpsc::Receiver<Option<Vec<u32>>>>,
    ready: Option<Hit3D>,
    candidates: Option<usize>,
}

impl InstancePick {
    pub fn uses_gpu(&self) -> bool {
        self.readback.is_some()
    }

    /// Number of rows passed to the exact CPU triangle test once complete.
    pub fn candidate_count(&self) -> Option<usize> {
        self.candidates
    }

    pub fn poll(&mut self) -> Poll<Hit3D> {
        if let Some(hit) = &self.ready {
            return Poll::Ready(hit.clone());
        }
        let mask = match self.readback.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Err(mpsc::TryRecvError::Empty)) => return Poll::Pending,
            Some(Ok(mask)) => mask,
            _ => None,
        };
        let hit = if let Some(mask) = mask {
            self.candidates = Some(mask.iter().map(|v| v.count_ones() as usize).sum());
            scene3d::ray_hit_candidates(
                &self.objects,
                self.origin,
                self.direction,
                self.distance,
                self.layers,
                &mask,
            )
        } else {
            self.candidates = Some(self.objects.len());
            scene3d::ray_hit(
                &self.objects,
                self.origin,
                self.direction,
                self.distance,
                self.layers,
            )
        };
        self.ready = Some(hit.clone());
        Poll::Ready(hit)
    }
}

impl crate::Renderer {
    /// Pick the same object slice as scene3d::ray_hit. For a large resident
    /// draw stream, reject nonintersecting rows on the GPU. Otherwise the
    /// first poll performs the ordinary CPU query. No device waits.
    pub fn pick_instances(
        &mut self,
        objects: &Arc<[SceneObject]>,
        origin: Point3D,
        direction: Vector3D,
        distance: f64,
        layers: Option<i64>,
    ) -> InstancePick {
        let readback = (|| {
            let ray = scene3d::pick_ray_parameters(origin, direction, distance)?;
            if !self.scene3d.compute_instances || objects.len() < 128 {
                return None;
            }
            let instances = &mut self.scene3d.scene.as_mut()?.instances;
            let set = instances.sets.iter().find(|set| {
                set.view.is_none()
                    && std::ptr::addr_eq(set.source.as_ptr(), Arc::as_ptr(objects))
                    && set.vertices.len() == objects.len()
                    && set.buffer.usage().contains(wgpu::BufferUsages::STORAGE)
                    && set.buffer.size()
                        <= u64::from(self.device.limits().max_storage_buffer_binding_size)
            })?;
            instances
                .picks
                .dispatch(&self.device, &self.queue, objects, &set.buffer, ray)
        })();
        InstancePick {
            objects: objects.clone(),
            origin,
            direction,
            distance,
            layers,
            readback,
            ready: None,
            candidates: None,
        }
    }
}

impl Picker {
    // A union in mesh space is conservative for heterogeneous sets too.
    fn bounds(&mut self, objects: &Arc<[SceneObject]>) -> Option<Bounds> {
        if let Some((old, bounds)) = &self.bounds
            && std::ptr::addr_eq(old.as_ptr(), Arc::as_ptr(objects))
        {
            return Some(*bounds);
        }
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for object in objects.iter() {
            let (a, b) = object.render_bounds();
            for i in 0..3 {
                if !a[i].is_finite() || !b[i].is_finite() {
                    return None;
                }
                low[i] = low[i].min(a[i]);
                high[i] = high[i].max(b[i]);
            }
        }
        self.bounds = Some((Arc::downgrade(objects), (low, high)));
        Some((low, high))
    }

    fn dispatch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        objects: &Arc<[SceneObject]>,
        rows: &wgpu::Buffer,
        mut ray: [f32; 8],
    ) -> Option<mpsc::Receiver<Option<Vec<u32>>>> {
        let count = u32::try_from(objects.len()).ok()?;
        let groups = count.div_ceil(64);
        if groups > device.limits().max_compute_workgroups_per_dimension {
            return None;
        }
        let (low, high) = self.bounds(objects)?;
        ray[7] = f32::from_bits(count);
        let params: Vec<_> = ray
            .into_iter()
            .chain(low)
            .chain([0.])
            .chain(high)
            .chain([0.])
            .flat_map(f32::to_ne_bytes)
            .collect();
        let query = buffer(device, "Instance ray", &params, wgpu::BufferUsages::STORAGE);
        let pipeline = self.pipeline.get_or_insert_with(|| {
            let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Instance pick"),
                source: wgpu::ShaderSource::Wgsl(include_str!("pick.wgsl").into()),
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Instance pick"),
                module: &module,
                layout: None,
                entry_point: Some("screen_instances"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let size = u64::from(count.div_ceil(32)) * 4;
        let allocate = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Instance candidate bits"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let mask = allocate(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let output = allocate(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Resident instance query"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[0, 1, 2].map(|binding| wgpu::BindGroupEntry {
                binding,
                resource: [rows, &query, &mask][binding as usize].as_entire_binding(),
            }),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&mask, 0, &output, 0, size);
        queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::channel();
        let bytes = output.clone();
        output
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let data = result.ok().and_then(|_| {
                    let view = bytes.slice(..).get_mapped_range().ok()?;
                    Some(
                        view.chunks_exact(4)
                            .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
                            .collect(),
                    )
                });
                let _ = tx.send(data);
            });
        Some(rx)
    }
}
