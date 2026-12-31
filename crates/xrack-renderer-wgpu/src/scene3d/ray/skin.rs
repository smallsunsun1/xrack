//! GPU-only posed vertices for native triangle queries. Shared immutable
//! inputs and independent pose outputs keep instanced characters separate.
use super::{
    native,
    scene::{floats, storage},
};
use std::{cell::OnceCell, rc::Rc};
use wgpu as w;
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::scene3d::SceneObject;

pub(super) struct BindPose {
    buffer: w::Buffer,
    pub count: usize,
    joints: usize,
    morph: Option<w::Buffer>,
    targets: usize,
}
impl BindPose {
    pub fn new(d: &w::Device, o: &SceneObject) -> Option<Rc<Self>> {
        let weights = o.mesh.influences()?;
        let vertices = o.mesh.vertices();
        if weights.len() != vertices.len() {
            return None;
        }
        let geometry = o.mesh.morph_geometry();
        let mut offsets = vec![0u32];
        let mut deltas = Vec::new();
        let mut data = Vec::new();
        let mut joints = 0;
        let limit = d.limits().max_storage_buffer_binding_size as usize;
        for (idx, (color, emission)) in
            o.ray_sections(super::path::enabled())
                .flat_map(|(range, m)| {
                    let material = super::path::material(m);
                    range.step_by(3).map(move |idx| (idx, material))
                })
        {
            if data.len() + 208 > limit {
                return None;
            }
            for i in idx..idx + 3 {
                let point = vertices.get(i)?.position;
                if !point.iter().all(|x| x.is_finite()) {
                    return None;
                }
                if let Some(geometry) = geometry {
                    for delta in geometry.vertex_deltas(i)? {
                        if delta.position == [0.; 3] {
                            continue;
                        }
                        deltas.extend_from_slice(&delta.target.to_le_bytes());
                        floats(&mut deltas, delta.position);
                    }
                    // Keep only the vertices in ray sections, in BLAS order.
                    if deltas.len() + (offsets.len() + 1) * 4 > limit {
                        return None;
                    }
                    offsets.push((deltas.len() / 4) as u32);
                }
                let skin = weights.get(i)?;
                for (&joint, &weight) in skin.joints.iter().zip(&skin.weights) {
                    if weight != 0. {
                        joints = joints.max(usize::from(joint) + 1);
                    }
                }
                floats(&mut data, point);
                floats(
                    &mut data,
                    [super::path::vertex_data(emission[i - idx], None)],
                );
                data.extend_from_slice(&skin.packed());
            }
            floats(&mut data, color);
        }
        if data.is_empty() || joints == 0 {
            return None;
        }
        let morph = if deltas.is_empty() {
            None
        } else {
            let table = morph_table(&offsets, &deltas);
            Some(storage(d, "Ray sparse position deltas", &table))
        };
        Some(Rc::new(Self {
            morph,
            targets: geometry.map_or(0, |m| m.target_count()),
            buffer: storage(d, "Ray bind pose", &data),
            count: data.len() / 208,
            joints,
        }))
    }
}

// Offsets are word indices into the same storage binding as the records.
// Equal neighboring offsets represent vertices with no position delta.
fn morph_table(offsets: &[u32], deltas: &[u8]) -> Vec<u8> {
    let head = offsets.len() as u32;
    let mut table = Vec::with_capacity(offsets.len() * 4 + deltas.len());
    for start in offsets {
        table.extend_from_slice(&(head + start).to_le_bytes());
    }
    table.extend_from_slice(deltas);
    table
}

#[derive(Clone)]
pub(super) struct Pose {
    pub input: Rc<BindPose>,
    // Bound traversal degradation on continuously deforming meshes.
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    generation: u8,
    pub vertices: w::Buffer,
    pub surface: w::Buffer,
    pub blas: w::Blas,
    palette: w::Buffer,
    group: Rc<OnceCell<w::BindGroup>>,
}
impl Pose {
    fn new(d: &w::Device, input: Rc<BindPose>) -> Self {
        let count = input.count as u64;
        let create = |label, size, extra| {
            d.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size,
                usage: w::BufferUsages::STORAGE | extra,
                mapped_at_creation: false,
            })
        };
        Self {
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            generation: 0,
            vertices: create(
                "Skinned BLAS vertices",
                count * 48,
                w::BufferUsages::BLAS_INPUT | w::BufferUsages::COPY_SRC,
            ),
            surface: create(
                "Skinned ray surfaces",
                count * 64,
                w::BufferUsages::COPY_SRC,
            ),
            blas: native::dynamic(d, count as u32 * 3),
            palette: create(
                "Ray pose parameters",
                palette_bytes(&input),
                w::BufferUsages::COPY_DST,
            ),
            group: Default::default(),
            input,
        }
    }
}
#[derive(Default)]
pub(super) struct Pipeline(Option<w::ComputePipeline>);
fn palette_bytes(input: &BindPose) -> u64 {
    (1 + input.joints * 3 + input.targets.div_ceil(4)) as u64 * 16
}
pub(super) struct Job {
    pub pose: Pose,
    pub update: bool,
}
impl Job {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub fn refittable(&self) -> bool {
        self.update && !self.pose.generation.is_multiple_of(32)
    }

    pub fn new(
        d: &w::Device,
        q: &w::Queue,
        input: Rc<BindPose>,
        o: &SceneObject,
        prior: Option<&Pose>,
    ) -> Option<Self> {
        let joints = o.skin_palette()?;
        if joints.len() < input.joints {
            return None;
        }
        let morph = o.morph_weights().map_or(&[][..], |m| m.as_ref());
        if !morph.is_empty() && morph.len() != input.targets {
            return None;
        }
        let size = palette_bytes(&input);
        if size > d.limits().max_storage_buffer_binding_size as u64
            || size > d.limits().max_buffer_size
        {
            return None;
        }
        let mut bytes = Vec::with_capacity(size as usize);
        let active = if input.morph.is_some() {
            morph.len()
        } else {
            0
        };
        floats(
            &mut bytes,
            [(1 + input.joints * 3) as f32, active as f32, 0., 0.],
        );
        floats(
            &mut bytes,
            joints[..input.joints].iter().flatten().flatten().copied(),
        );
        floats(&mut bytes, morph.iter().copied());
        let pose = prior.cloned().unwrap_or_else(|| Pose::new(d, input));
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let pose = Pose {
            generation: prior.map_or(0, |p| p.generation.wrapping_add(1)),
            ..pose
        };
        // The slot planner reserves unchanged instances before assigning
        // spares. Each mutable pose has a single writer in this submission.
        q.write_buffer(&pose.palette, 0, &bytes);
        Some(Self {
            pose,
            update: prior.is_some(),
        })
    }
}
impl Pipeline {
    pub fn record(&mut self, d: &w::Device, e: &mut w::CommandEncoder, jobs: &[Job]) {
        if jobs.is_empty() {
            return;
        }
        let pipeline = self.0.get_or_insert_with(|| {
            let module = d.cached_shader_module(w::ShaderModuleDescriptor {
                label: Some("Ray GPU skinning"),
                source: crate::rdg::shader_values::source(
                    d,
                    w::ShaderSource::Wgsl(include_str!("skin.wgsl").into()),
                ),
            });
            d.cached_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some("Ray GPU skinning"),
                layout: None,
                module: &module,
                entry_point: Some("skin"),
                compilation_options: Default::default(),
                cache: None,
            })
        });

        let mut pass = e.begin_compute_pass(&w::ComputePassDescriptor {
            label: Some("Ray GPU skinning"),
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        for job in jobs {
            let pose = &job.pose;
            let group = pose.group.get_or_init(|| {
                d.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("Ray skin"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        super::buf(0, &pose.input.buffer),
                        super::buf(1, &pose.palette),
                        super::buf(2, &pose.vertices),
                        super::buf(3, &pose.surface),
                        super::buf(4, pose.input.morph.as_ref().unwrap_or(&pose.input.buffer)),
                    ],
                })
            });
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups((pose.input.count as u32).div_ceil(128), 1, 1);
        }
    }
}

#[test]
fn sparse_morph_offsets_are_absolute_and_preserve_empty_vertices() {
    let mut deltas = Vec::new();
    for (target, delta) in [(1u32, [1., 2., 3.]), (4, [0., 0., -1.])] {
        deltas.extend_from_slice(&target.to_le_bytes());
        floats(&mut deltas, delta);
    }
    let data = morph_table(&[0, 0, 8, 8], &deltas);
    let words: Vec<_> = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_le_bytes(*v))
        .collect();
    assert_eq!(&words[..4], &[4, 4, 12, 12]);
    assert_eq!(words[4], 1);
    assert_eq!(words[8], 4);
    assert_eq!(f32::from_bits(words[11]), -1.);
}

#[test]
fn combined_pose_shader_validates() -> Result<(), Box<dyn std::error::Error>> {
    use wgpu::naga::{front::wgsl, valid};
    let module = wgsl::parse_str(include_str!("skin.wgsl"))?;
    valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
        .validate(&module)?;
    Ok(())
}
