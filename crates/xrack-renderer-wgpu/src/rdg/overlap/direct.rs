//! Direct hand-off from queue 1 into a sealed, read-only fullscreen draw.
//! The callback interface never receives the private buffer or its encoder.
use super::*;

pub(super) struct Draw {
    target: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    ordinary: wgpu::BindGroup,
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
        naga::valid::Capabilities::empty(),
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

impl OverlapArena {
    /// Install a fullscreen consumer at the first dependency. Pass WGSL
    /// defining `fn shade(pixel:vec2u)->vec4f`, reading the supplied
    /// `state:array<u32>`. The graph must declare one StorageRead of the
    /// complete unexported producer and one private Color image (RGBA8/16F).
    /// The executor records this draw on both serial and independent paths.
    pub fn with_storage_draw(mut self, source: &str) -> Result<Self, String> {
        let [producer] = self.producers.as_slice() else {
            return Err("direct storage draw requires one producer".into());
        };
        let output = self.arena.storage_target(self.cut, producer.output)?;
        let texture = self.arena.texture(output)?;
        let d = &self.lane.device;
        let module = validate(source)?;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RDG storage reader"),
            source: wgpu::ShaderSource::Wgsl(module.into()),
        });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                targets: &[Some(texture.format().into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let ordinary = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RDG serial read"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: self.arena.buffer(producer.output)?.as_entire_binding(),
            }],
        });
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let native = self.slots.first().map(|slot| slot.read_group(d, &layout));
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        let native = None;
        self.draw = Some(Draw {
            pipeline,
            target: texture.create_view(&Default::default()),
            ordinary,
            native,
        });
        self.trial = crate::specialization::QueueTrial::new();
        self.pending = None;
        self.queries = None;
        self.last = None;
        self.used = false;
        self.direct = false;
        Ok(self)
    }
}

impl Draw {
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
            &self.ordinary
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("RDG storage draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.target,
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
