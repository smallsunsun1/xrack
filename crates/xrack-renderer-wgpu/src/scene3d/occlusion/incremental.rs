//! One GPU depth history per renderer. Every retained AO sample depends only
//! on depth within 64 texels and the exact projection and sampling uniforms.
use super::*;
use crate::rdg::{
    Argument::{Buffer, Sample},
    ComputeChain, Kernel,
};

static INCREMENTAL: ComputeChain<5, 2> = ComputeChain::new(
    "incremental AO",
    occlusion_source,
    [
        "AO depth",
        "motion parameters",
        "previous depth",
        "affected tiles",
        "AO samples",
    ],
    [
        Kernel {
            label: "XRack compare AO depth",
            entry: "mark_depth",
            bindings: &[(0, 0), (1, 1), (4, 2), (5, 3)],
        },
        Kernel {
            label: "XRack update AO regions",
            entry: "update_occlusion",
            bindings: &[(0, 0), (1, 1), (2, 4), (5, 3)],
        },
    ],
);

#[derive(Default)]
pub(super) struct History {
    resources: Option<Resources>,
    kernels: [Option<(Evaluator, Evaluator)>; screen_depth::MODES],
}
struct Resources {
    size: [u32; 2],
    depth: wgpu::Buffer,
    dirty: wgpu::Buffer,
    raw: Option<wgpu::Buffer>,
    settings: Vec<u8>,
    mode: usize,
    area: [u32; 4],
}

pub(super) fn eligible(
    device: &wgpu::Device,
    [w, h]: [u32; 2],
    settings: OcclusionSettings,
) -> bool {
    let limits = device.limits();
    let pixels = u64::from(w) * u64::from(h);
    settings.softness == 0.
        && (512 * 512..=4096 * 2160).contains(&pixels)
        && limits.max_storage_buffers_per_shader_stage >= 2
        && limits.max_bindings_per_bind_group >= 6
        && pixels * 4
            <= limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
}
impl History {
    pub fn invalidate(&mut self) {
        self.resources = None;
    }
    pub(super) fn ready(
        &self,
        frame: &OcclusionFrame,
        mode: screen_depth::Mode,
        settings: &[u8],
    ) -> bool {
        self.resources.as_ref().is_some_and(|r| {
            r.size == frame.size
                && r.raw.as_ref() == Some(&frame.raw)
                && r.mode == mode as usize
                && r.area == frame.area
                && r.settings == settings
        })
    }

    // A full evaluation replaces raw samples without updating our depth.
    // Keep the allocation, but do not reuse a single sample on re-entry.
    pub(super) fn forget_samples(&mut self) {
        if let Some(state) = &mut self.resources {
            state.raw = None;
        }
    }

    pub fn run(
        &mut self,
        d: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        frame: &OcclusionFrame,
        mode: screen_depth::Mode,
        mut settings: Vec<u8>,
    ) {
        let resume = self.ready(frame, mode, &settings);
        let [width, height] = frame.size;
        if self.resources.as_ref().is_none_or(|v| v.size != frame.size) {
            let dirty = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("AO change mask"),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                size: 4 * u64::from(width.div_ceil(512)) * u64::from(height.div_ceil(16)),
                mapped_at_creation: false,
            });
            self.resources = Some(Resources {
                size: frame.size,
                depth: occlusion_buffer(
                    d,
                    u64::from(width) * u64::from(height) * 4,
                    "Prior AO depth",
                ),
                dirty,
                raw: None,
                settings: vec![],
                mode: 0,
                area: [0; 4],
            });
        }
        let Some(state) = &mut self.resources else {
            return;
        };
        state.raw = Some(frame.raw.clone());
        state.settings.clone_from(&settings);
        state.area = frame.area;
        state.mode = mode as usize;
        if resume {
            let end = settings.len();
            settings[end - 4..].copy_from_slice(&1f32.to_ne_bytes());
        }
        let uniform = buffer(
            d,
            "AO motion settings",
            &settings,
            wgpu::BufferUsages::UNIFORM,
        );
        let (mark, update) = self.kernels[mode as usize].get_or_insert_with(|| {
            (
                Evaluator::new(d, mode, "mark_depth"),
                Evaluator::new(d, mode, "update_occlusion"),
            )
        });
        enc.clear_buffer(&state.dirty, 0, None);
        match INCREMENTAL.prepare([
            Sample(&frame.depth),
            Buffer(&uniform),
            Buffer(&state.depth),
            Buffer(&state.dirty),
            Buffer(&frame.raw),
        ]) {
            Ok(region) => {
                region.record(
                    d,
                    enc,
                    "XRack incremental ambient occlusion",
                    crate::rdg::adaptive(),
                    [
                        mark.launch(frame.size),
                        update.launch([frame.area[2], frame.area[3]]),
                    ],
                );
                return;
            }
            Err(error) => tracing::warn!(%error,"unable to prepare incremental AO graph"),
        }
        let source = wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&frame.depth),
        };
        let params = wgpu::BindGroupEntry {
            binding: 1,
            resource: uniform.as_entire_binding(),
        };
        let mask = wgpu::BindGroupEntry {
            binding: 5,
            resource: state.dirty.as_entire_binding(),
        };
        mark.dispatch(
            d,
            enc,
            &[
                source.clone(),
                params.clone(),
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: state.depth.as_entire_binding(),
                },
                mask.clone(),
            ],
            frame.size,
            "XRack compare AO depth",
        );
        update.dispatch(
            d,
            enc,
            &[
                source,
                params,
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: frame.raw.as_entire_binding(),
                },
                mask,
            ],
            [frame.area[2], frame.area[3]],
            "XRack update AO regions",
        );
    }
}

// Exercise both sides of a mask-word boundary, uncovered pixels and an
// unaligned scissor with samples outside the visible rectangle.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn gpu_delta_matches_full_ao_across_motion_and_resets() -> Result<(), Box<dyn std::error::Error>> {
    use wgpu::{BufferUsages as B, TextureUsages as T};
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let size = [561, 481];
    let depth = attachment_view(
        &device,
        size,
        DEPTH_FORMAT,
        1,
        T::RENDER_ATTACHMENT | T::TEXTURE_BINDING,
        "test AO edits",
    );
    let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @vertex fn plane(@builtin(vertex_index) vertex:u32)->@builtin(position) vec4f{
              let p=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
              return vec4f(p[vertex],0.41,1.);
            }
        "#
            .into(),
        ),
    });
    let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("plane"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let bytes = 16 + 8 * u64::from(size[0]) * u64::from(size[1]);
    let mut frames = [0, 1].map(|_| {
        let map = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes,
            usage: B::STORAGE | B::COPY_SRC,
            mapped_at_creation: false,
        });
        OcclusionFrame {
            depth_dirty: true,
            occlusion_dirty: true,
            softening_dirty: false,
            size,
            area: [0, 0, size[0], size[1]],
            depth: depth.clone(),
            raw: map.clone(),
            map,
        }
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes * 2,
        usage: B::COPY_DST | B::MAP_READ,
        mapped_at_creation: false,
    });
    let camera = SceneCamera::reflection_face([0.; 3], 0, u64::MAX).ok_or("missing camera")?;
    let mut ao = [0, 1].map(|_| AmbientOcclusion::new(&device, &queue));
    ao[0].incremental = None;
    ao[1].incremental = Some(History::default());
    ao[1].comparison = None;
    let mut previous = Vec::new();
    for (iteration, x) in [
        None,
        Some(499),
        Some(509),
        Some(509),
        None,
        Some(8),
        Some(8),
        Some(12),
    ]
    .into_iter()
    .enumerate()
    {
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.52),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if let Some(x) = x {
                pass.set_scissor_rect(x, 221, 27, 17);
                pass.set_pipeline(&pipeline);
                pass.draw(0..3, 0..1);
            }
        }
        let settings = OcclusionSettings {
            radius: 1.5,
            strength: 0.8,
            bias: 0.002,
            samples: if iteration < 6 { 16 } else { 24 },
            dither: iteration >= 6,
            softness: 0.,
        };
        assert!(eligible(&device, size, settings));
        for i in 0..2 {
            if iteration == 3
                && let Some(history) = ao[i].incremental.as_mut()
            {
                history.forget_samples();
            }
            if iteration == 7 {
                ao[i].discard_recorded_maps();
            }
            if iteration >= 5 {
                frames[i].area = [31, 33, 511, 427];
            }
            let (_, report) = crate::rdg::capture(|| {
                ao[i].evaluate(&device, &mut enc, &frames[i], camera, settings)
            });
            assert!(report.issues.is_empty(), "{:?}", report.issues);
            if i == 1 {
                let (_, logical) = report
                    .graphs
                    .iter()
                    .find(|(s, _)| s == "incremental AO")
                    .ok_or("missing history graph")?;
                assert_eq!(logical.passes[1].dependencies, [0]);
                let (_, physical) = report
                    .graphs
                    .iter()
                    .find(|(s, _)| s == "frame attachments")
                    .ok_or("no physical dispatch")?;
                assert_eq!(
                    physical.passes.len(),
                    if crate::rdg::adaptive() { 1 } else { 2 }
                );
            }
            enc.copy_buffer_to_buffer(&frames[i].raw, 0, &read, bytes * i as u64, bytes);
        }
        queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let values = read.slice(..).get_mapped_range()?;
        let (reference, actual) = values.split_at(bytes as usize);
        assert!(reference == actual, "changed AO output at step {iteration}");
        if iteration == 1 || iteration == 2 || iteration == 4 {
            assert!(previous != reference, "edits never reached AO depth");
        }
        previous = reference.to_vec();
        drop(values);
        read.unmap();
    }
    Ok(())
}
