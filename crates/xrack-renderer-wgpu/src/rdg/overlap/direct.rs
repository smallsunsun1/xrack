//! Direct hand-off from queue 1 into a sealed, read-only fullscreen draw.
//! The callback interface never receives the private buffer or its encoder.
use super::*;
use xrack_painter::renderer::programs::DevicePrograms;

pub(super) struct Draw {
    source: Resource,
    output: Resource,
    view: Option<wgpu::TextureView>,
    pipeline: wgpu::RenderPipeline,
    ordinary: Option<wgpu::BindGroup>,
    native: Option<wgpu::BindGroup>,
}

const TEMPLATE: &str = r#"
@group(0) @binding(0) var<storage,read> state:array<u32>;
@vertex fn rdg_vertex(@builtin(vertex_index) id:u32)->@builtin(position) vec4f {
    let p=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
    return vec4f(p[id],0.,1.);
}
@fragment fn rdg_fragment(@builtin(position) p:vec4f)->@location(0) vec4f {
    return shade(vec2u(p.xy));
}
"#;

fn validate(source: &str) -> Result<String, String> {
    use wgpu::naga::{self, AddressSpace, StorageAccess};
    let src = format!("{TEMPLATE}\n{source}");
    let module = naga::front::wgsl::parse_str(&src).map_err(|e| e.emit_to_string(&src))?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    )
    .validate(&module)
    .map_err(|e| e.to_string())?;
    let (id, input) = module
        .global_variables
        .iter()
        .next()
        .ok_or("missing storage")?;
    if module.entry_points.len() != 2
        || module.global_variables.len() != 1
        || !module.overrides.is_empty()
        || !matches!(input.space,AddressSpace::Storage{access} if access==StorageAccess::LOAD)
        || info.get_entry_point(1)[id].is_empty()
    {
        return Err("storage draw requires exactly one read-only buffer".into());
    }
    Ok(src)
}

impl FrameGraph {
    /// Declare a managed fullscreen draw. The WGSL defines
    /// `fn shade(pixel:vec2u)->vec4f` and reads `state:array<u32>`. The
    /// executor can keep an unexported input on the private queue when all
    /// consumers use this interface. Linked inputs are rebound at execution.
    pub fn storage_draw(
        &mut self,
        name: impl Into<String>,
        source: Resource,
        target: Resource,
        wgsl: &str,
    ) -> Result<usize, String> {
        let get = |id: Resource| {
            self.resources
                .get(id.0)
                .filter(|r| r.id == id)
                .ok_or("foreign storage draw binding")
        };
        let src = get(source)?;
        let dst = get(target)?;
        if src.sized_binding
            || !matches!(src.kind,Kind::Buffer{bytes} if bytes>=4 && bytes.is_multiple_of(4))
        {
            return Err("expected a whole storage buffer".into());
        }
        if !matches!(
            dst.kind,
            Kind::Image {
                mips: 1,
                layers: 1,
                format: wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba16Float,
                ..
            }
        ) {
            return Err("expected a single 2D RGBA8 or RGBA16F color target".into());
        }
        let module = validate(wgsl)?;
        let pass = self.pass(
            name,
            Pipe::Graphics,
            [source.all(Access::StorageRead), target.all(Access::Color)],
            false,
        );
        self.tasks[pass].program = Some(Program::StorageDraw(module.into()));
        Ok(pass)
    }
}

impl Draw {
    pub(super) fn prepare(
        executor: &OverlapArena,
        graph: &FrameGraph,
        position: usize,
        module: &str,
    ) -> Result<Self, String> {
        let pass = &executor.arena.plan().passes[position];
        let [input, target] = pass.uses.as_slice() else {
            return Err("unexpected storage draw layout".into());
        };
        if input.access != Access::StorageRead
            || target.access != Access::Color
            || !pass.resolves.is_empty()
            || !pass.discard.is_empty()
        {
            return Err("storage draw requires a stored color attachment".into());
        }
        let Kind::Image { format, .. } = graph.resources[target.resource.0].kind else {
            return Err("storage draw requires an image".into());
        };
        let d = &executor.lane.device;
        if graph.resources[input.resource.0].kind.bytes()
            > d.limits().max_storage_buffer_binding_size
        {
            return Err("storage draw exceeds the device binding limit".into());
        }
        let shader = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RDG storage reader"),
            source: crate::rdg::shader_values::source(d, wgpu::ShaderSource::Wgsl(module.into())),
        });
        let pipeline = d.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("RDG storage reader"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("rdg_vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("rdg_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let native = if executor.independent()
            && let Some(r) = executor
                .intervals
                .iter()
                .find(|r| r.range.contains(&position))
            && position >= r.region.end
            && r.region.direct.contains_key(&schedule::ViewKey::of(input))
        {
            let buffer = r
                .private
                .get(&schedule::ViewKey::of(input))
                .ok_or("missing private storage group")?
                .buffer()?;
            Some(d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RDG private read"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            }))
        } else {
            None
        };
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        let native = None;
        Ok(Self {
            source: input.resource,
            output: target.resource,
            pipeline,
            view: None,
            ordinary: None,
            native,
        })
    }

    pub(super) fn invalidate(&mut self, id: Resource) {
        if id == self.source {
            self.ordinary = None;
        }
        if id == self.output {
            self.view = None;
        }
    }

    pub(super) fn bind(&mut self, d: &wgpu::Device, arena: &Arena) -> Result<(), String> {
        if self.view.is_none() {
            self.view = Some(arena.texture(self.output)?.create_view(&Default::default()));
        }
        if self.ordinary.is_none() {
            self.ordinary = Some(d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RDG primary storage draw"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: arena.shader_binding(self.source)?,
                }],
            }));
        }
        Ok(())
    }

    pub(super) fn reads_private(&self) -> bool {
        self.native.is_some()
    }

    pub(super) fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        direct: bool,
    ) -> Result<(), String> {
        let input = if direct {
            self.native
                .as_ref()
                .ok_or("missing private storage binding")?
        } else {
            self.ordinary
                .as_ref()
                .ok_or("missing primary storage binding")?
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("RDG storage draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.view.as_ref().ok_or("missing storage draw target")?,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, input, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}

#[test]
fn rdg_direct_rejects_other_inputs_and_writes() {
    assert!(validate("fn shade(p:vec2u)->vec4f{return vec4f(f32(state[p.x]));}").is_ok());
    assert!(validate("fn shade(p:vec2u)->vec4f{return vec4f(0.);}").is_err());
    assert!(validate("fn shade(p:vec2u)->vec4f{state[0]=p.x;return vec4f(0.);}").is_err());
    assert!(validate("@group(0) @binding(1) var<uniform> x:u32; fn shade(p:vec2u)->vec4f{return vec4f(f32(state[x]));}").is_err());
}
