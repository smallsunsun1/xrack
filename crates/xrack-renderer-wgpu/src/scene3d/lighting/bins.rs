//! Compact the high mask bits instead of halving spatial resolution when
//! a transient light crosses the 32-light boundary. Index order is stable.
use super::{CELLS, DENSE_GRID, GRID, PAIR_GRID, UNIFORM_BYTES};
use xrack_painter::renderer::programs::DevicePrograms as _;
const BYTES: u64 = (CELLS * 16) as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Policy {
    Legacy,
    Dense,
    Packed,
    Gpu,
}
impl Policy {
    pub(super) fn selected() -> Self {
        static MODE: std::sync::OnceLock<Policy> = std::sync::OnceLock::new();
        *MODE.get_or_init(|| match std::env::var("XRACK_LIGHT_GRID").as_deref() {
            Ok("gpu") => Self::Gpu,
            Ok("packed") => Self::Packed,
            Ok("legacy") => Self::Legacy,
            _ => Self::Dense,
        })
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Grid {
    pub dims: [usize; 3],
    pub words: usize,
    pub spill: usize,
}
impl Grid {
    pub fn for_count(count: usize, compact: bool, packed: bool) -> Self {
        let narrow = compact && packed;
        let (dims, words, spill) = match count {
            ..=32 => (DENSE_GRID, 1, 0),
            ..=34 if narrow => ([20, 3, 15], 2, 2),
            ..=36 if narrow => ([18, 3, 15], 2, 4),
            ..=40 if narrow => ([16, 3, 16], 2, 8),
            ..=48 if narrow => ([16, 3, 13], 2, 16),
            ..=64 if compact => (PAIR_GRID, 2, 0),
            _ => (GRID, 4, 0),
        };
        Self { dims, words, spill }
    }
    pub fn tag(self) -> f32 {
        if self.spill == 0 {
            self.words as f32
        } else {
            (self.dims[0] + 32 * self.dims[2]) as f32
        }
    }
    pub fn bit(self, cell: usize, light: usize) -> (usize, usize) {
        if self.spill == 0 {
            return (cell * self.words + light / 32, light % 32);
        }
        if light < 32 {
            return (cell, light);
        }
        let bit = cell * self.spill + light - 32;
        (self.dims.iter().product::<usize>() + bit / 32, bit % 32)
    }
}

/// Each invocation owns one 3D cell. Its low word is private. Adjacent
/// authors of an overflow word only ever OR disjoint bits. There is no
/// readback, sorting or change of the shader ABI. The copy is ordered in
/// the same encoder before any stage consumes the uniform.
pub(super) struct Builder {
    pipeline: wgpu::ComputePipeline,
    output: wgpu::Buffer,
    last: Option<(wgpu::Buffer, wgpu::BindGroup)>,
}
impl Builder {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Forward+ cluster classifier"),
            source: wgpu::ShaderSource::Wgsl(KERNEL.into()),
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Forward+ cluster classifier"),
            layout: None,
            module: &shader,
            entry_point: Some("classify"),
            compilation_options: Default::default(),
            cache: None,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Forward+ ordered light masks"),
            size: BYTES,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            output,
            last: None,
        }
    }
    pub fn prepare(&mut self, d: &wgpu::Device, lights: &wgpu::Buffer) -> Dispatch {
        if self.last.as_ref().is_some_and(|(old, _)| old != lights) {
            self.last = None
        }
        let (_, group) = self.last.get_or_insert_with(|| {
            (
                lights.clone(),
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    layout: &self.pipeline.get_bind_group_layout(0),
                    label: Some("Forward+ classification inputs"),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: lights.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.output.as_entire_binding(),
                        },
                    ],
                }),
            )
        });
        Dispatch {
            pipeline: self.pipeline.clone(),
            group: group.clone(),
            output: self.output.clone(),
            lights: lights.clone(),
        }
    }
}

/// An immutable dispatch can move as a unit with its clear and uniform tail copy.
pub(in crate::scene3d) struct Dispatch {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    output: wgpu::Buffer,
    lights: wgpu::Buffer,
}
impl Dispatch {
    pub fn bytes(&self) -> u64 {
        self.output.size()
    }

    pub fn record(self, e: &mut wgpu::CommandEncoder) {
        e.clear_buffer(&self.output, 0, None);
        crate::rdg::compute_ranges([
            (
                &self.lights,
                0..UNIFORM_BYTES as u64 - BYTES,
                crate::rdg::Access::Uniform,
            ),
            (&self.output, 0..BYTES, crate::rdg::Access::StorageReadWrite),
        ]);
        let _stage = crate::viewport_gpu_timing::deferred::phase("Clusters");
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            e,
            &wgpu::ComputePassDescriptor {
                label: Some("Forward+ cluster classification"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups((CELLS * 4).div_ceil(64) as u32, 1, 1);
        drop(pass);
        e.copy_buffer_to_buffer(
            &self.output,
            0,
            &self.lights,
            UNIFORM_BYTES as u64 - BYTES,
            BYTES,
        );
    }
}

const KERNEL: &str = concat!(
    include_str!("../light_eval.wgsl"),
    r#"
@group(0) @binding(0) var<uniform> lighting: Lighting;
@group(0) @binding(1) var<storage,read_write> bins:array<atomic<u32>>;
@compute @workgroup_size(64)
fn classify(@builtin(global_invocation_id) invocation: vec3u){
    let index=invocation.x;
    let tag=u32(lighting.cluster_origin.w);
    let bits=u32(lighting.cluster_scale.w);
    var extent=vec3u(10,3,8);
    if bits!=0u {extent=vec3u(tag&31u,3,tag>>5u);}
    else if tag==1u {extent=vec3u(20,3,16);}
    else if tag==2u {extent=vec3u(16,3,10);}
    let size=extent.x*extent.y*extent.z;
    if index>=size{return;}
    let cell=vec3f(vec3u(index%extent.x,(index/extent.x)%3u,index/(extent.x*3u)));
    var mask=vec4u(0);
    for(var light=0u;light<u32(lighting.settings.x);light++){
        let pos=lighting.lights[light].position_kind;
        let inv=lighting.lights[light].axis_inverse_range.w;
        if pos.w!=0. && inv>0. {
            let scale=lighting.cluster_scale.xyz;
            let center=(pos.xyz-lighting.cluster_origin.xyz)*scale;
            let radius=scale/sqrt(inv)+0.0001;
            // Clamped boundary cells also cover the unbounded exterior.
            let delta=max(abs(cell+0.5-center)-0.5001,vec3f(0.))/radius;
            if dot(delta,delta)>1.0002{continue;}
        }
        // FXC forces a loop unroll for a dynamically indexed vector write.
        let word=vec4u(light>>5u)==vec4u(0u,1u,2u,3u);
        mask |= select(vec4u(0u),vec4u(1u << (light&31u)),word);
    }
    if bits!=0u {
        atomicStore(&bins[index],mask.x);
        if mask.y!=0u {atomicOr(&bins[size+((index*bits)>>5u)],mask.y<<((index*bits)&31u));}
    } else {
        for(var w=0u;w<tag;w++){atomicStore(&bins[index*tag+w],mask[w]);}
    }
}
"#
);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_indices_are_disjoint_at_every_light_count() {
        for count in 17..=128 {
            let grid = Grid::for_count(count, true, true);
            let n = grid.dims.iter().product::<usize>();
            let mut masks = [0u32; CELLS * 4];
            for cell in 0..n {
                for light in 0..count {
                    let (word, bit) = grid.bit(cell, light);
                    assert_eq!(masks[word] & (1 << bit), 0);
                    masks[word] |= 1 << bit;
                }
            }
            if count == 33 {
                assert_eq!(n, 900);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gpu_masks_match_packed_masks_with_directional_and_local_lights() -> Result<(), String> {
        use super::super::{LightSet, Node, SceneLightSource};
        use wgpu::BufferUsages as Usage;
        let renderer = pollster::block_on(crate::Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let d = &renderer.device;
        let mut builder = Builder::new(d);
        for count in [17, 32, 33, 34, 35, 37, 41, 48, 49, 65, 128] {
            let mut set =
                LightSet::from_node(&Node::new("SceneView3D", None), None, None, u64::MAX);
            let mut lights = vec![set.fallback.unwrap(); count];
            for (i, l) in lights.iter_mut().enumerate().skip(1) {
                l.source = SceneLightSource::Point {
                    position: [i as f32 * 0.31, 0.1, (i % 5) as f32],
                    inverse_range_squared: 0.25,
                };
            }
            set.lights = Some(lights.into());
            let mut cpu = set.encode(false);
            cpu.truncate(UNIFORM_BYTES - BYTES as usize - 32);
            super::super::encode_grid_with(
                &mut cpu,
                set.lights(),
                true,
                true,
                Policy::Packed,
                false,
            );
            let offset = UNIFORM_BYTES - BYTES as usize;
            let mut payload = cpu.clone();
            payload[offset..].fill(0);
            let buffer = super::super::buffer(
                d,
                "test lights",
                &payload,
                Usage::UNIFORM | Usage::COPY_DST | Usage::COPY_SRC,
            );
            let dst = d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: BYTES,
                usage: Usage::COPY_DST | Usage::MAP_READ,
                mapped_at_creation: false,
            });
            let mut e = d.create_command_encoder(&Default::default());
            builder.prepare(d, &buffer).record(&mut e);
            e.copy_buffer_to_buffer(&buffer, offset as u64, &dst, 0, BYTES);
            renderer.queue.submit([e.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            dst.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                let _ = tx.send(v);
            });
            d.poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| e.to_string())?;
            rx.recv()
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            let data = dst
                .slice(..)
                .get_mapped_range()
                .map_err(|e| e.to_string())?;
            // GPU math may conservatively include more boundary lights.
            assert!(
                data.iter().zip(&cpu[offset..]).all(|(a, b)| a & b == *b),
                "lost a light at {count}"
            );
            assert!(data.iter().any(|x| *x != 255));
        }
        Ok(())
    }
}
