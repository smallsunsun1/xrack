//! GPU-only posed vertices for native triangle queries. Shared immutable
//! inputs and independent pose outputs keep instanced characters separate.
use super::{
    native,
    scene::{floats, storage},
};
use std::rc::Rc;
use wgpu as w;
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::scene3d::SceneObject;

pub(super) struct BindPose {
    buffer: w::Buffer,
    pub count: usize,
    joints: usize,
}
impl BindPose {
    pub fn new(d: &w::Device, o: &SceneObject) -> Option<Rc<Self>> {
        let weights = o.mesh.influences()?;
        let vertices = o.mesh.vertices();
        if weights.len() != vertices.len() {
            return None;
        }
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
        Some(Rc::new(Self {
            buffer: storage(d, "Ray bind pose", &data),
            count: data.len() / 208,
            joints,
        }))
    }
}

#[derive(Clone)]
pub(super) struct Pose {
    pub input: Rc<BindPose>,
    pub vertices: w::Buffer,
    pub surface: w::Buffer,
    pub blas: w::Blas,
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
            input,
        }
    }
}
#[derive(Default)]
pub(super) struct Pipeline(Option<w::ComputePipeline>);
pub(super) struct Job {
    pub pose: Pose,
    palette: w::Buffer,
    pub update: bool,
}
impl Job {
    pub fn new(
        d: &w::Device,
        input: Rc<BindPose>,
        o: &SceneObject,
        prior: Option<&Pose>,
    ) -> Option<Self> {
        let joints = o.skin_palette()?;
        if joints.len() < input.joints {
            return None;
        }
        let mut bytes = Vec::with_capacity(joints.len() * 48);
        floats(&mut bytes, joints.iter().flatten().flatten().copied());
        let pose = prior.cloned().unwrap_or_else(|| Pose::new(d, input));
        Some(Self {
            pose,
            palette: storage(d, "Ray joint palette", &bytes),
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
                source: w::ShaderSource::Wgsl(include_str!("skin.wgsl").into()),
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
        let layout = pipeline.get_bind_group_layout(0);
        let mut pass = e.begin_compute_pass(&w::ComputePassDescriptor {
            label: Some("Ray GPU skinning"),
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        for job in jobs {
            let pose = &job.pose;
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Ray skin"),
                layout: &layout,
                entries: &[
                    super::buf(0, &pose.input.buffer),
                    super::buf(1, &job.palette),
                    super::buf(2, &pose.vertices),
                    super::buf(3, &pose.surface),
                ],
            });
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((pose.input.count as u32).div_ceil(128), 1, 1);
        }
    }
}
