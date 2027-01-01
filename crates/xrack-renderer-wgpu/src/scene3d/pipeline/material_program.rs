//! Validate and link custom material programs against texture interfaces.

use super::*;

impl CustomMaterials {
    pub(super) fn get(
        &mut self,
        device: &wgpu::Device,
        (source, augment): (Option<&Arc<str>>, Option<&Arc<str>>),
        (slots, augment_slots): ((usize, ShaderTextureKinds), usize),
        (wireframe, linked, binormals, panorama, line_mode): (
            bool,
            Option<LinkedSamples>,
            bool,
            bool,
            Option<Deformation>,
        ),
        receiver: Option<crate::scene3d::render_world::Receiver>,
        key: VariantKey,
        settings: &CaptureShaderConstants,
        create: impl Fn(
            Option<&wgpu::ShaderModule>,
            bool,
            &ShaderValues,
            &ShaderValues,
        ) -> wgpu::RenderPipeline,
    ) -> Option<&wgpu::RenderPipeline> {
        const RETAINED_PROGRAMS: usize = 16;
        let load = |augment: Option<&str>, specialize: bool| {
            let built_in;
            let wgsl = if let Some(source) = source {
                source
            } else {
                built_in = MaterialHooks::default().prepare("");
                built_in.as_str()
            };
            let bindings = if augment.is_some() { augment_slots } else { 0 };
            if specialize
                && let Some(receiver) = receiver
                && let Some(module) =
                    checked_material_gpu(device, || build_receiver_for(device, receiver, wgsl))
            {
                return Some(module);
            }
            checked_material_gpu(device, || {
                mesh_shader(
                    device,
                    wgsl,
                    slots,
                    (wireframe, linked, binormals, panorama, line_mode),
                    (augment, bindings),
                )
            })
        };
        let compatible = |program: &CustomProgram| {
            program.receiver == receiver
                && program.slots == slots
                && program.augment_slots == augment_slots
                && program.wireframe == wireframe
                && program.linked == linked
                && program.binormals == binormals
                && program.panorama == panorama
                && program.line_mode == line_mode
                && program.source.as_ref() == source
                && program.augment.as_ref() == augment
        };
        let constants = (
            ShaderValues::resolve(source.map(Arc::as_ref), settings),
            ShaderValues::resolve(augment.map(Arc::as_ref), settings),
        );
        let index = self
            .programs
            .iter()
            .position(|program| compatible(program) && program.constants == constants);
        if index != Some(0) {
            let program = index
                .and_then(|index| self.programs.remove(index))
                .unwrap_or_else(|| CustomProgram {
                    receiver,
                    source: source.cloned(),
                    augment: augment.cloned(),
                    slots,
                    augment_slots,
                    wireframe,
                    linked,
                    binormals,
                    panorama,
                    line_mode,
                    module: self
                        .programs
                        .iter()
                        .find(|program| compatible(program))
                        .map(|program| program.module.clone())
                        .unwrap_or_else(|| load(augment.map(Arc::as_ref), true)),
                    constants,
                    pipelines: HashMap::new(),
                });
            self.programs.truncate(RETAINED_PROGRAMS - 1);
            self.programs.push_front(program);
        }
        let program = self.programs.front_mut()?;
        Some(program.pipelines.entry(key).or_insert_with(|| {
            let none = ShaderValues::default();
            let mut build = |module, augmented| {
                self.builds += 1;
                checked_material_gpu(device, || {
                    create(
                        Some(module),
                        augmented,
                        &program.constants.0,
                        &program.constants.1,
                    )
                })
            };
            program
                .module
                .as_ref()
                .and_then(|module| build(module, augment.is_some()))
                .or_else(|| {
                    // Keep the original vertex and material program if the device rejects the link.
                    if (augment.is_some() || receiver.is_some()) && source.is_some() {
                        let module = load(None, false)?;
                        self.builds += 1;
                        checked_material_gpu(device, || {
                            create(Some(&module), false, &program.constants.0, &none)
                        })
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| create(None, false, &none, &none))
        }))
    }
}

pub(super) fn checked_material_gpu<T>(
    device: &wgpu::Device,
    build: impl FnOnce() -> T,
) -> Option<T> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let value = build();
    if let Some(error) = pollster::block_on(scope.pop()) {
        tracing::warn!(%error, "XRack GPU rejected a material program variant");
        None
    } else {
        Some(value)
    }
}

pub(super) fn texture_interface(
    interface: TextureInterface,
    slots: usize,
    positions: bool,
    kinds: ShaderTextureKinds,
) -> String {
    let TextureInterface {
        name,
        flags,
        group,
        textures,
        projections,
    } = interface;
    let bindings: String = (0..slots)
        .map(|slot| {
            let binding = textures + slot as u32;
            let dimension = kinds.wgsl(slot);
            format!(
                "@group({group}) @binding({binding}) var xr_{name}_image_{slot}: texture_{dimension}<f32>;\n"
            )
        })
        .collect();
    let sizes: String = (0..slots)
        .map(|slot| {
            format!("case {slot}u: {{ return textureDimensions(xr_{name}_image_{slot}).xy; }}\n")
        })
        .collect();
    let planar_slots = (0..slots).filter(|slot| kinds.nonplanar() & (1 << slot) == 0);
    let samples: String = planar_slots.clone()
        .map(|slot| format!("case {slot}u: {{ return xr_material_sample(xr_{name}_image_{slot}, uv, flags); }}\n"))
        .collect();
    let samples_lod: String = planar_slots.clone()
        .map(|slot| format!("case {slot}u: {{ return xr_material_sample_lod(xr_{name}_image_{slot}, uv, flags, lod); }}\n"))
        .collect();
    let samples_grad: String = planar_slots.clone()
        .map(|slot| format!("case {slot}u: {{ return xr_material_sample_grad(xr_{name}_image_{slot}, uv, flags, dx, dy); }}\n"))
        .collect();
    let positions = if positions {
        let cases: String = planar_slots.map(|slot| format!(
            "case {slot}u: {{ return xr_material_world_position(xr_{name}_image_{slot}, uv, flags, xr_{name}_capture[{slot}].inverse); }}\n"
        )).collect();
        format!(
            r#"
@group({group}) @binding({projections}) var<uniform> xr_{name}_capture: array<XrCaptureMatrices, {slots}>;
fn {name}_texture_project(index: u32, world: vec3<f32>) -> XrCaptureUv {{
    if !{name}_has_texture(index) {{
        return xr_invalid_capture_uv();
    }}
    return xr_capture_project(world, xr_{name}_capture[index].clip);
}}
fn {name}_texture_world_position(index: u32, uv: vec2<f32>) -> XrCapturePosition {{
    if !{name}_has_texture(index) || !all(abs(uv) <= vec2(1e20)) {{
        return xr_invalid_capture_position();
    }}
    let flags = {flags}[index];
    switch index {{
        {cases}
        default: {{ return xr_invalid_capture_position(); }}
    }}
}}"#
        )
    } else {
        format!(
            "fn {name}_texture_world_position(index: u32, uv: vec2<f32>) -> XrCapturePosition {{ return xr_invalid_capture_position(); }}
             fn {name}_texture_project(index: u32, world: vec3<f32>) -> XrCaptureUv {{ return xr_invalid_capture_uv(); }}"
        )
    };
    format!(
        r#"
{bindings}
fn {name}_has_texture(index: u32) -> bool {{
    return index < {slots}u && ({flags}[index] & 1u) != 0u;
}}
fn {name}_texture_size(index: u32) -> vec2<u32> {{
    if !{name}_has_texture(index) {{ return vec2(0u); }}
    switch index {{
        {sizes}
        default: {{ return vec2(0u); }}
    }}
}}
fn {name}_texture(index: u32, uv: vec2<f32>) -> vec4<f32> {{
    if !{name}_has_texture(index) || !all(abs(uv) <= vec2(1e20)) {{
        return vec4(0.0);
    }}
    let flags = {flags}[index];
    switch index {{
        {samples}
        default: {{ return vec4(0.0); }}
    }}
}}
fn {name}_texture_lod(index: u32, uv: vec2<f32>, lod: f32) -> vec4<f32> {{
    if !{name}_has_texture(index) || !all(abs(uv) <= vec2(1e20)) {{
        return vec4(0.0);
    }}
    let flags = {flags}[index];
    switch index {{
        {samples_lod}
        default: {{ return vec4(0.0); }}
    }}
}}
fn {name}_texture_grad(index: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {{
    if !{name}_has_texture(index) || !all(abs(uv) <= vec2(1e20)) {{
        return vec4(0.0);
    }}
    let flags = {flags}[index];
    switch index {{
        {samples_grad}
        default: {{ return vec4(0.0); }}
    }}
}}
{positions}"#
    )
}

pub(super) fn material_cubemap_interface(slots: usize, kinds: ShaderTextureKinds) -> String {
    let cubemaps = kinds.cubemaps;
    let mut declarations = String::new();
    if kinds.nonplanar() != 0 {
        let sample = if cubemaps != 0 { CUBEMAP_SAMPLING } else { "" };
        declarations = format!(
            "{sample}\n@group(1) @binding({SHADER_SPATIAL_SAMPLER_BINDING}) var xr_material_spatial_sampler: sampler;"
        );
    }
    let cases: String = (0..slots)
        .filter(|slot| cubemaps & (1 << slot) != 0)
        .map(|slot| format!(
            "case {slot}u: {{ return xr_sample_cubemap(xr_material_image_{slot}, xr_material_spatial_sampler, direction, lod); }}\n"
        ))
        .collect();
    format!(
        r#"
{declarations}
fn material_has_cubemap(index: u32) -> bool {{
    return material_has_texture(index) && ({cubemaps}u & (1u << (index & 31u))) != 0u;
}}
fn material_cubemap(index: u32, direction: vec3<f32>) -> vec4<f32> {{
    return material_cubemap_lod(index, direction, 0.0);
}}
fn material_cubemap_lod(index: u32, direction: vec3<f32>, lod: f32) -> vec4<f32> {{
    if !material_has_cubemap(index) {{ return vec4(0.0); }}
    switch index {{
        {cases}
        default: {{ return vec4(0.0); }}
    }}
}}"#
    )
}

#[cfg(xrg_live)]
pub(super) fn material_link() -> Option<MaterialLink> {
    static LINK: std::sync::OnceLock<Option<MaterialLink>> = std::sync::OnceLock::new();
    *LINK.get_or_init(
        || match crate::optimization::setting("XRACK_XRG_MATERIAL").as_deref() {
            Ok("mlir") => Some(MaterialLink::Builtin),
            Ok("import") => Some(MaterialLink::Import),
            _ => None,
        },
    )
}

pub(super) fn link_mesh(source: wgpu::ShaderSource<'_>) -> wgpu::ShaderSource<'_> {
    #[cfg(xrg_live)]
    if let Some(link) = material_link()
        && let wgpu::ShaderSource::Wgsl(text) = &source
    {
        use xrg_plans::graph::naga_ir;
        static PBR: std::sync::OnceLock<Result<naga_ir::Material, String>> =
            std::sync::OnceLock::new();
        let linked = wgpu::naga::front::wgsl::parse_str(text)
            .map_err(|error| error.emit_to_string(text))
            .and_then(|m| {
                if link == MaterialLink::Import {
                    let mut names = vec!["fresnel_edge", "ggx_scale"];
                    if m.functions
                        .iter()
                        .any(|(_, f)| f.name.as_deref() == Some("sheen_scattering"))
                    {
                        names.push("sheen_scattering");
                    }
                    naga_ir::compile_wgsl(&m, &names, false)?.link(m)
                } else {
                    PBR.get_or_init(|| naga_ir::material(false))
                        .as_ref()
                        .map_err(Clone::clone)?
                        .link(m)
                }
            });
        match linked {
            Ok(ir) => return wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(ir)),
            Err(error) => tracing::warn!(%error,"XRS Naga material fallback"),
        }
    }
    source
}
