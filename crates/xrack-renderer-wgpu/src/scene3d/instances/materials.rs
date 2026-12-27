//! Stable, independently compacted opaque material streams. Each part keeps
//! the mesh's original draw order and owns its own indirect instance count.
use super::super::{
    instance_compact::{Frustum, Occlusion},
    world::{ScenePyramid, ViewDepth},
};
use super::*;
use crate::scene3d::{MeshCache, SceneDrawStats, instance_compact::Batches};

const MAX_OCCLUDERS: usize = 8;
const MAX_COMMANDS: usize = 512;
const MAX_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Cache {
    pub(super) last: Option<wgpu::Buffer>,
    layout: Option<(Weak<InstanceDrawPlan>, Option<Layout>)>,
}

struct Layout {
    batches: Batches,
    offsets: Vec<u32>,
    starts: Vec<u64>,
    draws: Vec<ColorDraw>,
    boxes: Vec<usize>,
    candidates: u32,
}

impl Layout {
    fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: &mut MeshCache,
        set: &InstanceSet,
        objects: &[SceneObject],
        palette: bool,
    ) -> Option<Self> {
        let mut batches = Batches::default();
        // The extended descriptor carries the destination offset. Zero LOD
        // thresholds leave the authored mesh unchanged.
        batches.lod_bins = true;
        let mut offsets = Vec::new();
        let mut starts = Vec::new();
        let mut draws = Vec::new();
        let mut boxes = Vec::new();
        let mut candidates = 0u32;

        for range in set.draw_ranges() {
            let source = range.start as usize;
            let object = &objects[source];
            let kind = &object.mesh;
            if kind.shader_displacement() != 0. {
                return None;
            }
            let mesh = meshes.get(device, queue, kind);
            if mesh.parts.is_empty()
                || offsets.len() + mesh.parts.len() > MAX_COMMANDS
                || mesh.parts.iter().any(|p| {
                    p.joined
                        || !p.visible
                        || p.surface.blend
                        || p.surface.transmission
                        || p.material.program(false).is_some()
                        || p.material.vertex.is_some()
                })
            {
                return None;
            }
            if matches!(kind, Mesh3D::Box) {
                boxes.extend(
                    (range.start..range.end)
                        .take(64 - boxes.len())
                        .map(|i| i as usize),
                );
            }
            let parts = kind.parts();
            let split = mesh.parts.len() > 1;
            if split && mesh.parts.len() != parts.len() {
                return None;
            }

            starts.push(
                super::super::render_world::draws::DrawTable::PARTS.offset(offsets.len() as u64),
            );
            let first = candidates;
            for (index, part) in mesh.parts.iter().enumerate() {
                let bounds = if split {
                    let vertices = kind.vertices().get(parts[index].vertices.clone())?;
                    let mut min = vertices.first()?.position;
                    let mut max = min;
                    for v in vertices {
                        for i in 0..3 {
                            min[i] = min[i].min(v.position[i]);
                            max[i] = max[i].max(v.position[i]);
                        }
                    }
                    (min, max)
                } else {
                    object.render_bounds()
                };
                let base_instance = palette
                    && mesh.index.is_some()
                    && split
                    && device
                        .features()
                        .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
                    && range.len() * mesh.parts.len() <= objects.len();
                offsets.push(if base_instance { first } else { candidates });
                batches.push_bounds(range, bounds, std::slice::from_ref(part), candidates)?;
                if base_instance {
                    batches.first_instance(candidates - first);
                }
                candidates = candidates.checked_add(range.len() as u32)?;
                if u64::from(candidates) * INSTANCE_STRIDE > MAX_OUTPUT_BYTES {
                    return None;
                }
            }
            draws.push(ColorDraw {
                shared_skin: false,
                source: range.start,
                instances: first..first + range.len() as u32,
                compacted: true,
            });
        }
        batches.finish(objects.len() as u32);
        Some(Self {
            batches,
            offsets,
            starts,
            draws,
            boxes,
            candidates,
        })
    }
}

#[derive(Clone, Copy)]
struct Screen {
    rect: [f32; 4],
    far: f32,
}
impl Screen {
    fn area(&self) -> f32 {
        (self.rect[2] - self.rect[0]) * (self.rect[3] - self.rect[1])
    }
    // Maximal uniform scale of an axis-aligned rectangle around the face
    // centroid, constrained by each projected edge. An enclosing screen AABB
    // is never a proof of coverage, particularly for rotated buildings.
    fn face(quad: [[f64; 2]; 4], size: [u32; 2]) -> Option<[f32; 4]> {
        let center: [f64; 2] =
            std::array::from_fn(|i| quad.iter().map(|p| p[i]).sum::<f64>() * 0.25);
        let radius: [f64; 2] = std::array::from_fn(|i| {
            quad.iter()
                .map(|p| (p[i] - center[i]).abs())
                .fold(0., f64::max)
        });
        let mut scale = 1.0_f64;
        let mut winding = 0.;
        for i in 0..4 {
            let [x, y] = quad[i];
            let [u, v] = quad[(i + 1) % 4];
            let cross = (u - x) * (center[1] - y) - (v - y) * (center[0] - x);
            if cross.abs() < 1e-10 || winding * cross < 0. {
                return None;
            }
            winding = cross;
            let reach = (u - x).abs() * radius[1] + (v - y).abs() * radius[0];
            scale = scale.min(cross.abs() / reach);
        }
        let [x, y] = std::array::from_fn(|i| radius[i] * scale - 4.0 / f64::from(size[i]) - 0.0001);
        if x <= 0. || y <= 0. {
            return None;
        }
        let [a, b] = center;
        let rect = [
            (a - x).max(-1.),
            (b - y).max(-1.),
            (a + x).min(1.),
            (b + y).min(1.),
        ];
        (rect[0] < rect[2] && rect[1] < rect[3]).then(|| rect.map(|v| v as f32))
    }

    fn project(object: &SceneObject, camera: &SceneCamera, size: [u32; 2]) -> Option<Self> {
        if !matches!(object.mesh, Mesh3D::Box)
            || object.tint_alpha() != 1.
            || object.is_reflected()
            || object.lod_coverage() != 0
            || object.table_parent().is_some()
        {
            return None;
        }
        let clip = camera.clip_rows();
        let mut points = [[0.; 2]; 8];
        let mut far = 0_f64;
        for (p, [x, y, z]) in points.iter_mut().zip(object.bounds_corners()) {
            let world = [x, y, z, 1.].map(f64::from);
            let [cx, cy, cz, w] = clip.map(|row| {
                row.into_iter()
                    .map(f64::from)
                    .zip(world)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
            });
            if !(w > 0.001 && cz > 0. && cz < w) {
                return None;
            }
            // Reject poorly conditioned projections rather than guessing
            // which side of the near/far plane was rasterized.
            let err = clip.map(|row| {
                row.into_iter()
                    .map(f64::from)
                    .zip(world)
                    .map(|(a, b)| (a * b).abs())
                    .sum::<f64>()
                    * 0.000008
                    / w
            });
            if err.iter().any(|e| !e.is_finite() || *e > 0.00004)
                || cz / w < 0.0001
                || cz / w > 0.9999
            {
                return None;
            }
            *p = [cx / w, cy / w];
            far = far.max(if camera.reverse_depth() {
                1. - cz / w
            } else {
                cz / w
            });
        }
        [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ]
        .into_iter()
        .filter_map(|indices| Self::face(indices.map(|i| points[i]), size))
        .map(|rect| Self {
            rect,
            far: (far + 0.0001) as f32,
        })
        .filter(|s| s.area() > 0.01)
        .max_by(|a, b| a.area().total_cmp(&b.area()))
    }
}

impl InstanceBuffers {
    pub(in crate::scene3d) fn material_plan(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        set: &Arc<InstanceSet>,
        (objects, projection): (
            &[SceneObject],
            Option<(
                &xrack_runtime::scene3d::TableProjection,
                &xrack_runtime::scene3d::TableProjection,
            )>,
        ),
        meshes: &mut MeshCache,
        (camera, size): (&SceneCamera, [u32; 2]),
        stats: &mut SceneDrawStats,
    ) -> Option<Arc<ColorPlan>> {
        if !set.supports_gpu_frustum()
            || self.keep_casters
            || !batch_materials()
            || set.draw_ranges().len() > MAX_COMMANDS
            || camera.has_custom_projection()
            || camera.has_oblique_depth()
            || !set.plan.prepasses[0].is_empty()
            || !set.plan.prepasses[1].is_empty()
            // Only a resident shadow view has already validated group-level
            // primary meshes and detached the complete caster stream.
            || (!(projection.is_some() && self.frustum.deferred.is_some())
                && set.draw_ranges().iter().any(|range| !objects[range.start as usize].instance_lods().is_empty()))
        {
            return None;
        }
        if !self
            .materials
            .layout
            .as_ref()
            .is_some_and(|(plan, _)| plan.as_ptr() == Arc::as_ptr(&set.plan))
        {
            self.materials.layout = Some((
                Arc::downgrade(&set.plan),
                Layout::build(device, queue, meshes, set, objects, !self.reference),
            ));
        }
        let layout = self.materials.layout.as_ref()?.1.as_ref()?;
        let mut occluders: Vec<_> = layout
            .boxes
            .iter()
            .filter_map(|&row| {
                let object = match projection {
                    Some((layout, seed)) => layout.ordinary_in(seed, row)?,
                    None => &objects[row],
                };
                Screen::project(object, camera, size)
            })
            .collect();
        occluders.sort_unstable_by(|a, b| b.area().total_cmp(&a.area()));
        occluders.truncate(MAX_OCCLUDERS);
        if occluders.is_empty() {
            if self.frustum.deferred.is_some() {
                return None;
            }
            if layout.candidates as usize == objects.len() {
                return None;
            }
            // A plain frustum can share one ordered visible stream between
            // all parts. Avoid duplicating every transform for high fan-out
            // materials where the only potential saving is at screen edges.
            // Force mode retains fine-grained frustum tests for comparison.
            if indirect::policy() == indirect::Policy::Auto
                && layout.candidates as usize > objects.len() * 2
            {
                let commands = layout.offsets.len() as u64;
                let plan = self.frustum_plan(
                    (device, queue, encoder, uploads),
                    set,
                    objects,
                    meshes,
                    camera,
                    stats,
                )?;
                self.materials.last = Some(plan.indirect.as_ref()?.args.clone());
                if self.hit {
                    stats.xrg_visibility_hits += 1;
                } else {
                    stats.gpu_frustum_candidates += objects.len() as u64;
                    stats.gpu_frustum_batches += plan.draws.len() as u64;
                    stats.gpu_frustum_dispatches += 1;
                    stats.gpu_material_candidates += objects.len() as u64;
                    stats.gpu_material_commands += commands;
                }
                return Some(plan);
            }
        }
        let mut packed = Vec::with_capacity(16 + 32 * MAX_OCCLUDERS);
        if !occluders.is_empty() {
            for v in [
                occluders.len() as u32,
                u32::from(camera.reverse_depth()),
                0,
                0,
            ] {
                packed.extend(v.to_ne_bytes());
            }
            for o in &occluders {
                append_floats(&mut packed, o.rect);
                append_floats(&mut packed, [o.far, 0., 0., 0.]);
            }
            packed.resize(16 + 32 * MAX_OCCLUDERS, 0);
        }
        let plan = layout.encode(
            (device, queue, encoder, uploads),
            &mut self.frustum,
            set,
            (camera, !self.reference),
            (!packed.is_empty()).then_some(Occlusion::Screens(&packed)),
            stats,
        )?;
        self.materials.last = plan.indirect.as_ref().map(|i| i.args.clone());
        self.recorded = None;
        self.hit = false;
        stats.gpu_occluders += occluders.len() as u64;
        stats.gpu_occlusion_views += u64::from(!occluders.is_empty());
        stats.gpu_frustum_candidates += objects.len() as u64;
        stats.gpu_frustum_batches += layout.draws.len() as u64;
        stats.gpu_frustum_dispatches += 1;
        Some(plan)
    }
}

impl Layout {
    fn encode(
        &self,
        (device, _, encoder, uploads): InstanceGpu<'_>,
        frustum: &mut Frustum,
        set: &Arc<InstanceSet>,
        (camera, palette): (&SceneCamera, bool),
        query: Option<Occlusion<'_>>,
        stats: &mut SceneDrawStats,
    ) -> Option<Arc<ColorPlan>> {
        let (compact, mut indirect) = frustum.encode(
            (device, encoder, uploads),
            &set.buffer,
            set.vertices.len() as u32,
            (camera.clip_rows(), false, query),
            &self.batches,
            stats,
        )?;
        indirect.palette = palette;
        indirect.starts.clone_from(&self.starts);
        indirect.part_rows.clone_from(&self.offsets);
        stats.gpu_material_commands += self.offsets.len() as u64;
        stats.gpu_material_candidates += u64::from(self.candidates);
        Some(Arc::new(ColorPlan {
            source: Arc::downgrade(set),
            visibility: Arc::new(SceneVisibility::all(set.vertices.len())),
            include_blended: false,
            allow_compaction: true,
            probes: None,
            lightmaps: false,
            indirect: Some(indirect),
            compact_lightmaps: None,
            compact: Some(compact),
            compact_data: None,
            compact_rows: Vec::new(),
            draws: self.draws.clone(),
        }))
    }
}

/// A second stream is needed because the depth pass already consumes the
/// first one. The color pass must never mutate a cached depth draw's arguments.
#[derive(Default)]
pub(in crate::scene3d) struct DepthVisibility {
    frustum: Frustum,
    cache: Cache,
}
impl DepthVisibility {
    pub(in crate::scene3d) fn begin_frame(&mut self) {
        self.frustum.used = 0;
        self.cache.last = None;
    }

    pub(in crate::scene3d) fn refine(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        (set, objects): (&Arc<InstanceSet>, &[SceneObject]),
        meshes: &mut MeshCache,
        (pyramid, texture): (&mut Option<ScenePyramid>, &wgpu::TextureView),
        (camera, size): (&SceneCamera, [u32; 2]),
        stats: &mut SceneDrawStats,
    ) -> Option<Arc<ColorPlan>> {
        if !set.supports_gpu_frustum()
            || !batch_materials()
            || set.draw_ranges().len() > MAX_COMMANDS
            || camera.has_custom_projection()
            || camera.has_oblique_depth()
            || set
                .draw_ranges()
                .iter()
                .any(|r| !objects[r.start as usize].instance_lods().is_empty())
            || device.limits().max_storage_buffers_per_shader_stage < 4
        {
            return None;
        }
        if !self
            .cache
            .layout
            .as_ref()
            .is_some_and(|(key, _)| key.as_ptr() == Arc::as_ptr(&set.plan))
        {
            self.cache.layout = Some((
                Arc::downgrade(&set.plan),
                Layout::build(device, queue, meshes, set, objects, true),
            ));
        }
        let layout = self.cache.layout.as_ref()?.1.as_ref()?;
        let depth: ViewDepth = ScenePyramid::record(
            pyramid,
            device,
            encoder,
            texture,
            size,
            camera.reverse_depth(),
        )?;
        stats.scene_depth_pyramids += 1;
        let plan = layout.encode(
            (device, queue, encoder, uploads),
            &mut self.frustum,
            set,
            (camera, true),
            Some(Occlusion::Depth(&depth)),
            stats,
        )?;
        self.cache.last = plan.indirect.as_ref().map(|i| i.args.clone());
        stats.instance_hiz_views += 1;
        Some(plan)
    }
}

impl crate::Renderer {
    /// Copy the last submitted material batch's indirect arguments for a
    /// diagnostic readback. Each native record is five u32 words. The first
    /// two are the element count and visible instance count. No waiting or
    /// CPU readback occurs on the ordinary rendering path.
    #[doc(hidden)]
    pub fn copy_material_commands(&self) -> Option<wgpu::Buffer> {
        let scene = self.scene3d.scene.as_ref()?;
        let source = scene.depth_visibility.cache.last.as_ref().or(scene
            .instances
            .materials
            .last
            .as_ref())?;
        let copy = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Material command snapshot"),
            size: source.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(source, 0, &copy, 0, source.size());
        self.queue.submit([encoder.finish()]);
        Some(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::Color;

    #[test]
    fn inscribed_rectangle_rejects_corners_of_a_rotated_face() {
        let diamond = [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]];
        let rect = Screen::face(diamond, [640, 360]).unwrap();
        assert!(rect[0] > -0.5 && rect[1] > -0.5 && rect[2] < 0.5 && rect[3] < 0.5);
        assert!(rect[2] > 0.46 && rect[3] > 0.46);
        assert!(Screen::face([[0.; 2]; 4], [640, 360]).is_none());
    }

    #[test]
    fn uncertain_occluders_are_rejected() {
        let camera = SceneCamera::new(0., 0., 9., [640., 360.]).unwrap();
        let wall = |x, z, color| {
            SceneObject::cuboid("wall", [x, 0., z], [3., 3., 1.], [0.; 3], Color(color)).unwrap()
        };
        let project = |o| Screen::project(&o, &camera, [640, 360]);
        assert!(project(wall(0., 1., 0xffffffff)).is_some());
        assert!(project(wall(0., 1., 0xffffff80)).is_none());
        assert!(project(wall(0., 9., 0xffffffff)).is_none());
        assert!(project(wall(1000., 1., 0xffffffff)).is_none());
        assert!(project(wall(0., 12., 0xffffffff)).is_none());
    }
}
