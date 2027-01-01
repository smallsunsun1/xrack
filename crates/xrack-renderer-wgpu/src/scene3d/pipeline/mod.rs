mod fixed_function;
mod layouts;
mod material_program;
mod shaders;
mod variants;

use fixed_function::blend_state;
pub(super) use fixed_function::{
    color_writes, culled_face, depth_compare, fixed_state, mesh_primitive, orient_depth_compare,
    override_blend, stencil_state, uses_material_prepass,
};
use layouts::globals_layout;
pub(super) use layouts::material_layout;
#[cfg(xrg_live)]
use material_program::{checked_material_gpu, material_link};
use material_program::{link_mesh, material_cubemap_interface, texture_interface};
#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "web-3d")))]
use shaders::build_receiver_for;
#[cfg(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-3d"
))]
use shaders::build_receiver_for;
#[cfg(test)]
use shaders::mesh_source;
use shaders::{compact_mesh_shader, mesh_shader, texture_tables};
pub(super) use shaders::{receiver_shader, standard_mesh_shader};

use xrack_painter::renderer::programs::DevicePrograms as _;
mod compact;
#[cfg(any(
    xrg_live,
    target_os = "ios",
    target_os = "windows",
    all(test, not(target_arch = "wasm32"))
))]
pub(in crate::scene3d) mod owned;
#[cfg(xrg_live)]
mod trials;

pub(super) use compact::CompactPipelineKey;

#[cfg(target_os = "macos")]
const MAX_INITIAL_PIPELINES: usize = 4;

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use crate::scene3d::{
    COLOR_FORMAT, DEPTH_FORMAT, HDR_FORMAT, INSTANCE_STRIDE,
    color_capture::{CaptureMask, attachment_format},
    material::{
        CLEARCOAT_SETTINGS_BINDING, CLEARCOAT_TEXTURES, FIRST_SHADER_TEXTURE_BINDING,
        MATERIAL_TEXTURES, MaterialProgram, SCALAR_MAP_BINDINGS, SHADER_CAPTURE_BINDING,
        SHADER_SPATIAL_SAMPLER_BINDING, shader_texture_slots, shader_view_dimension,
    },
};
use xrack_runtime::{
    material_shader::{
        CAPTURE_AUGMENT_PREFIX, CAPTURE_AUGMENT_UNIFORM_ACCESSOR, CAPTURE_AUGMENT_UNIFORM_TYPE,
        CUBEMAP_SAMPLING, EMPTY_AUGMENT_TEXTURES, INTERFACE, MAX_TEXTURES, MaterialHooks,
        VALIDATION_TEXTURES, VERTEX_APPLICATION, capture_augment_parts,
        capture_augment_uniform_fields,
    },
    scene_effect::{
        CAPTURE_DEPTH_READ, CAPTURE_POSITION, CaptureAttachment, CaptureAttachmentBlend,
        CaptureBlend, CaptureBlendComponent, CaptureBlendFactor, CaptureBlendOp,
        CaptureDepthCompare, CapturePipelineState, CaptureRenderables, CaptureShaderConstants,
        CaptureStencilOp, MATERIAL_DATA_ATTACHMENTS, ShaderTextureKinds, write_volume_interface,
    },
    scene3d::{MeshBlendMode, MeshCullMode, MeshDepthDraw, MeshTopology, MeshVertex},
    shader_uniforms::uniform_accessor,
};

use super::deform::{Deformation, DeformationLayouts, SKIN_LAYOUT, shader_source};
use super::multisampling::SampleCount;
use super::transparency::{ACCUMULATION, REVEALAGE};
use super::volumetric_fog::FogMode;
use super::wireframe::{self, RasterMode};
use super::{
    linked_transparency::{self, LinkedSamples},
    screen_lighting::{IndirectLayout, surface_targets},
    vertex_program::ShaderValues,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VolumeMode {
    Off,
    Volume,
    Dispersion,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum BinormalSource {
    Derived,
    Morph,
    Vertex,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Surface {
    pub wide_points: bool,
    pub wide_lines: bool,
    pub replace_instance_rgb: bool,
    pub unlit_primitive: bool,
    pub topology: MeshTopology,
    pub blend: bool,
    pub alpha_mask: bool,
    pub texture_maps: bool,
    pub imported_material: bool,
    pub pbr_material: bool,
    pub blend_mode: MeshBlendMode,
    pub depth_draw: MeshDepthDraw,
    pub channel_remapping: bool,
    pub separate_surface_maps: bool,
    pub reflection_map: bool,
    pub height_mapped: bool,
    pub tinted_dielectric: bool,
    pub iridescent: bool,
    pub sheen: bool,
    pub scattering: bool,
    pub diffuse_transmission: bool,
    pub vertex_colors: bool,
    pub all_white_colors: bool,
    pub packed_vertices: bool,
    pub vertex_masks: bool,
    pub custom_base_fresnel: bool,
    pub custom_coat_fresnel: bool,
    pub transmission: bool,
    pub volume: VolumeMode,
    pub cull: MeshCullMode,
    pub vertex_tangents: bool,
    pub binormals: BinormalSource,
    pub anisotropy: bool,
    pub clearcoat: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorPass {
    Opaque,
    Transmission,
    Transparent,
    Weighted,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum GeometryOutput {
    Surface,
    Named(CaptureMask),
    Sampled(CaptureMask, DataTargets),
    Data(DataTargets),
    Combined(CaptureMask, DataTargets),
}

type DataTargets = [Option<wgpu::TextureFormat>; MATERIAL_DATA_ATTACHMENTS.len()];

pub(super) const NAMED_GEOMETRY_ATTACHMENTS: [CaptureAttachment; 4] = [
    CaptureAttachment::NormalRoughness,
    CaptureAttachment::BaseColorMetalness,
    CaptureAttachment::EmissiveOcclusion,
    CaptureAttachment::Depth,
];

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum CompactProjection {
    #[default]
    General,
    Perspective,
    Orthographic,
    OrthographicModelBasis,
    FlatOrthographic,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ColorOutput<'a> {
    pub attachment_blends: Option<&'a Arc<[CaptureAttachmentBlend]>>,
    pub hdr: bool,
    pub format_override: Option<wgpu::TextureFormat>,
    pub encode_srgb: bool,
    pub sample_count: SampleCount,
    pub pass: ColorPass,
    pub renderables: CaptureRenderables,
    pub pipeline_state: CapturePipelineState,
    pub depth_format: wgpu::TextureFormat,
    pub raster: RasterMode,
    pub reverse_winding: bool,
    pub reverse_depth: bool,
    pub lod_fade: bool,
    pub screen_reflections: bool,
    pub screen_indirect_light: IndirectLayout,
    pub capture_geometry: Option<GeometryOutput>,
    pub named_geometry: bool,
    pub lightmapped: bool,
    pub model_particles: bool,
    pub linked_transparency: bool,
    pub debug_material: bool,
    pub depthless: bool,
    pub light_ambient: bool,
    pub direct_lighting: bool,
    pub compact_view: bool,
    pub compact_projection: CompactProjection,
    pub selection_highlight: bool,
    pub receiver: super::render_world::Receiver,
    pub no_sections: bool,
    pub global_directional_count: Option<u8>,
    pub fog: FogMode,
}

pub(super) const GEOMETRY_LAYOUTS: [Option<wgpu::VertexBufferLayout<'static>>; 2] = [
    Some(wgpu::VertexBufferLayout {
        array_stride: MeshVertex::STRIDE as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 9 => Float32x2],
    }),
    Some(wgpu::VertexBufferLayout {
        array_stride: INSTANCE_STRIDE,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Uint32x2],
    }),
];

const COMPACT_VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: MeshVertex::STRIDE as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &[
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 32,
            shader_location: 3,
        },
    ],
};

const PACKED_VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<[f32; 6]>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
};

// Skin and lightmap streams are mutually exclusive and reuse location 11.
pub(super) const INSTANCE_DATA_LAYOUT: Option<wgpu::VertexBufferLayout<'static>> =
    Some(wgpu::VertexBufferLayout {
        array_stride: 16,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![15 => Float32x4],
    });

pub(super) struct Pipelines {
    #[cfg(xrg_live)]
    receiver_trials: trials::Trials,
    specialize_materials: bool,
    pub capture_augment: Option<Arc<str>>,
    pub capture_augment_color: bool,
    pub capture_augment_slots: usize,
    pub capture_shader_constants: CaptureShaderConstants,
    pub globals: wgpu::BindGroupLayout,
    pub compact_material: wgpu::BindGroupLayout,
    pub palette_material: wgpu::BindGroupLayout,
    pub texture_palette: Option<wgpu::BindGroupLayout>,
    augment_globals: [Option<wgpu::BindGroupLayout>; MAX_TEXTURES],
    linked_globals: [Option<wgpu::BindGroupLayout>; 2],
    pub materials: [wgpu::BindGroupLayout; 2],
    pub environment: wgpu::BindGroupLayout,
    pub panorama: wgpu::BindGroupLayout,
    pub shader_materials: [[Option<wgpu::BindGroupLayout>; 2]; 2],
    pub deformations: DeformationLayouts,
    layouts: [[std::sync::OnceLock<wgpu::PipelineLayout>; 8]; 2],
    receivers: [std::sync::OnceLock<wgpu::ShaderModule>; 12],
    shader: std::sync::OnceLock<wgpu::ShaderModule>,
    compact_shader: std::sync::OnceLock<wgpu::ShaderModule>,
    compact_layouts: [std::sync::OnceLock<wgpu::PipelineLayout>; 6],
    compact_variants: HashMap<CompactPipelineKey, wgpu::RenderPipeline>,
    #[cfg(target_os = "macos")]
    compact_preparation_attempted: bool,
    #[cfg(target_os = "macos")]
    compact_shader_worker: Option<std::thread::JoinHandle<wgpu::ShaderModule>>,
    wire_shader: Option<wgpu::ShaderModule>,
    line_shaders: HashMap<(Deformation, usize, bool, bool), wgpu::ShaderModule>,
    linked_shaders: [Option<wgpu::ShaderModule>; 4],
    binormal_shaders: [Option<wgpu::ShaderModule>; 6],
    panorama_shaders: [Option<wgpu::ShaderModule>; 12],
    variants: [[Option<wgpu::RenderPipeline>; 64]; 24],
    weighted: [[Option<wgpu::RenderPipeline>; 32]; 24],
    skybox: [Option<wgpu::RenderPipeline>; 64 * FogMode::COUNT],
    skybox_formats: HashMap<
        (
            usize,
            wgpu::TextureFormat,
            wgpu::TextureFormat,
            bool,
            SampleCount,
            Option<CapturePipelineState>,
        ),
        wgpu::RenderPipeline,
    >,
    specialized: HashMap<VariantKey, wgpu::RenderPipeline>,
    custom: CustomMaterials,
}

type LightingKey = (bool, Option<u8>, super::render_world::Receiver, bool);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LayerFeatures {
    iridescence: bool,
    sheen: bool,
    scattering: bool,
    diffuse_transmission: bool,
}

type VariantKey = (
    (usize, SampleCount),
    usize,
    bool,
    IndirectLayout,
    bool,
    bool,
    bool,
    FogMode,
    MeshBlendMode,
    MeshDepthDraw,
    MeshCullMode,
    (
        (
            LightingKey,
            bool,
            bool,
            bool,
            bool,
            bool,
            bool,
            bool,
            bool,
            LayerFeatures,
        ),
        bool,
        bool,
        bool,
        bool,
        bool,
        Option<GeometryOutput>,
        (CapturePipelineState, Option<Arc<[CaptureAttachmentBlend]>>),
        wgpu::TextureFormat,
        RasterMode,
        Option<wgpu::TextureFormat>,
        (
            bool,
            bool,
            bool,
            bool,
            (bool, bool),
            bool,
            BinormalSource,
            MeshTopology,
            bool,
            bool,
            bool,
            bool,
        ),
    ),
);

#[derive(Default)]
struct CustomMaterials {
    programs: VecDeque<CustomProgram>,
    builds: u64,
}

struct CustomProgram {
    receiver: Option<super::render_world::Receiver>,
    source: Option<Arc<str>>,
    augment: Option<Arc<str>>,
    slots: (usize, ShaderTextureKinds),
    augment_slots: usize,
    wireframe: bool,
    linked: Option<LinkedSamples>,
    binormals: bool,
    panorama: bool,
    line_mode: Option<Deformation>,
    module: Option<wgpu::ShaderModule>,
    constants: (ShaderValues, ShaderValues),
    pipelines: HashMap<VariantKey, wgpu::RenderPipeline>,
}

pub(super) const AUGMENT_TEXTURE_BINDING: u32 = 9;
pub(super) const AUGMENT_CAPTURE_BINDING: u32 = AUGMENT_TEXTURE_BINDING + MAX_TEXTURES as u32;
pub(super) const PACKED_SHADOW_BINDING: u32 = AUGMENT_CAPTURE_BINDING + 1;

struct TextureInterface {
    name: &'static str,
    flags: &'static str,
    group: u32,
    textures: u32,
    projections: u32,
}

const MATERIAL_INPUTS: TextureInterface = TextureInterface {
    name: "material",
    flags: "material.shader_texture_flags",
    group: 1,
    textures: FIRST_SHADER_TEXTURE_BINDING,
    projections: SHADER_CAPTURE_BINDING,
};

const AUGMENT_INPUTS: TextureInterface = TextureInterface {
    name: "capture_augment",
    flags: "globals.augment_texture_flags",
    group: 0,
    textures: AUGMENT_TEXTURE_BINDING,
    projections: AUGMENT_CAPTURE_BINDING,
};

#[cfg(xrg_live)]
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
enum MaterialLink {
    Builtin = 1,
    Import = 2,
}

// The host shader can still contain authored WGSL. Resolve its functions
// after all mesh variants are assembled. Leave the original source intact
// on an unsupported signature, parse error or validation failure.

#[cfg(all(test, xrg_live))]
#[test]
fn naga_mesh_links_both_real_shader_variants() -> Result<(), Box<dyn std::error::Error>> {
    if material_link().is_none() {
        return Ok(());
    }
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let cache = crate::compilation::cache(&device);
    let standard = standard_mesh_shader(&device);
    let compact = compact_mesh_shader(&device);
    let receiver = super::render_world::Receiver {
        taps: 16,
        global: true,
        single: true,
    };
    let module = receiver_shader(&device, receiver);
    if cache.active() {
        assert_eq!(standard, standard_mesh_shader(&device));
        assert_eq!(compact, compact_mesh_shader(&device));
        assert_eq!(module, receiver_shader(&device, receiver));
        assert_ne!(
            module,
            receiver_shader(
                &device,
                super::render_world::Receiver {
                    taps: 8,
                    ..receiver
                }
            )
        );
        assert_ne!(standard, compact);
        assert_ne!(standard, module);
    }
    let original = "fn other() {}";
    assert!(matches!(
        link_mesh(wgpu::ShaderSource::Wgsl(original.into())),
        wgpu::ShaderSource::Wgsl(_)
    ));
    Ok(())
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
#[test]
fn rdg_vulkan_mesh_specializations_preserve_sample_shading() -> Result<(), String> {
    use spirv::{BuiltIn, Decoration, Op};
    use wgpu::naga::{self as n, back::spv};
    let custom = MaterialHooks {
        surface: true,
        ..Default::default()
    }
    .prepare(
        "fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
            var result = surface;
            result.base_color *= 0.75;
            return result;
        }",
    );
    let wgpu::ShaderSource::Wgsl(text) = mesh_source(
        wgpu::Backend::Vulkan,
        &custom,
        (0, ShaderTextureKinds::PLANAR),
        (false, None, false, false, None),
        (None, 0),
    ) else {
        return Err("missing mesh source".into());
    };
    let mut module = n::front::wgsl::parse_str(&text).map_err(|e| e.emit_to_string(&text))?;
    assert!(crate::rdg::shader_values::lower(&mut module)?);
    let info = n::valid::Validator::new(
        n::valid::ValidationFlags::all(),
        n::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|e| e.to_string())?;
    for name in [
        "fragment_solid",
        "fragment_capture_lit_msaa",
        "fragment_capture_lit_msaa_coat",
        "fragment_capture_depth_msaa",
    ] {
        let stage = n::ShaderStage::Fragment;
        let (specialized, info) = n::back::pipeline_constants::process_overrides(
            &module,
            &info,
            Some((stage, name)),
            &Default::default(),
        )
        .map_err(|e| format!("{name}: {e}"))?;
        let words = spv::write_vec(
            &specialized,
            &info,
            &spv::Options {
                lang_version: (1, 6),
                ..Default::default()
            },
            Some(&spv::PipelineOptions {
                shader_stage: stage,
                entry_point: name.into(),
            }),
        )
        .map_err(|e| format!("{name}: {e}"))?;
        let mut id = None;
        let mut read = false;
        let mut code = &words[5..];
        while !code.is_empty() {
            let (op, rest) = code.split_at((code[0] >> 16) as usize);
            match Op::from_u32(op[0] & 0xffff) {
                Some(Op::Decorate) if op[2] == Decoration::BuiltIn as u32 => {
                    assert_ne!(op[3], BuiltIn::SampleMask as u32);
                    if op[3] == BuiltIn::SampleId as u32 {
                        id = Some(op[1]);
                    }
                }
                Some(Op::Load) if Some(op[3]) == id => read = true,
                _ => {}
            }
            code = rest;
        }
        assert_eq!(read, name.contains("msaa"), "{name}");
    }
    Ok(())
}

#[test]
fn clustered_receiver_visits_light_masks_in_order_on_gpu() -> Result<(), Box<dyn std::error::Error>>
{
    use super::render_world::receiver as naga_ir;
    let wgpu::ShaderSource::Wgsl(text) = mesh_source(
        wgpu::Backend::Vulkan,
        &MaterialHooks::default().prepare(""),
        (0, ShaderTextureKinds::PLANAR),
        (false, None, false, false, None),
        (None, 0),
    ) else {
        return Err("missing standard library".into());
    };
    // Call the production Naga function through a test-only compute entry.
    // Probe starts on both sides of every word boundary and empty words.
    let check = r#"
        @group(0) @binding(31) var<storage,read_write> checks: array<atomic<u32>,2>;
        @compute @workgroup_size(32)
        fn probe_lights(@builtin(global_invocation_id) id: vec3u) {
            let n = id.y;
            let start = id.x;
            if start > 128u { return; }
            var bits = vec4u(0);
            switch id.z {
                case 1u: { bits = vec4u(0xffffffffu); }
                case 2u: { bits = vec4u(0x80000000u,1u,0u,1u); }
                case 3u: { bits.y = 0x80000000u; }
                case 4u: { bits = vec4u(0x2468ace0u,0x13579bdfu,1u,0u); }
                case 5u: { bits.w = 0x80000000u; }
                default: {}
            }
            var wanted = start;
            if n > 16u {
                while wanted < n && (bits[wanted>>5u] & (1u<<(wanted&31u))) == 0u {
                    wanted += 1u;
                }
            }
            let got = next_light(bits, start, n);
            atomicAdd(&checks[select(0u,1u,got!=wanted)],1u);
        }
    "#;
    let module = naga_ir::specialize_material_receiver(
        naga_ir::parse_wgsl(&format!("{text}\n{check}"))?,
        16,
        true,
        true,
    )?;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Clustered light lookup test"),
        source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module)),
    });
    let kernel = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("probe_lights"),
        compilation_options: Default::default(),
        cache: None,
    });
    let checks = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &kernel.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 31,
            resource: checks.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&kernel);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(5, 129, 6);
    }
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &checks.slice(..), move |result| {
        let _ = tx.send(result.map(|view| view.to_vec()));
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let counts = rx.recv()??;
    assert_eq!(&counts[4..], &0u32.to_ne_bytes());
    assert_eq!(&counts[..4], &(129u32 * 129 * 6).to_ne_bytes());
    Ok(())
}

#[test]
fn receiver_reuses_the_real_shadow_helper() -> Result<(), String> {
    use super::render_world::receiver as naga_ir;
    let source = mesh_source(
        wgpu::Backend::Vulkan,
        &MaterialHooks::default().prepare(""),
        (0, ShaderTextureKinds::PLANAR),
        (false, None, false, false, None),
        (None, 0),
    );
    let wgpu::ShaderSource::Wgsl(text) = source else {
        return Err("missing standard library".into());
    };
    let m = naga_ir::parse_wgsl(&text)?;
    for n in [4, 8, 16] {
        let module = naga_ir::specialize_receiver(m.clone(), n)?;
        let func = |name: &str| {
            module
                .functions
                .iter()
                .find(|(_, f)| f.name.as_deref() == Some(name))
                .unwrap()
        };
        let (sample, _) = func("compare_filtered");
        let (_, pcf) = func("sample_planar_shadow");
        let calls = pcf
            .body
            .iter()
            .filter(|s| matches!(s,wgpu::naga::Statement::Call{function,..} if *function==sample))
            .count();
        assert_eq!(calls, n as usize);
    }
    let direct = naga_ir::specialize_material_receiver(m.clone(), 16, true, true)?;
    let (_, planar) = direct
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some("sample_planar_shadow"))
        .unwrap();
    assert_eq!(
        planar
            .expressions
            .iter()
            .filter(|(_, expr)| matches!(expr, wgpu::naga::Expression::ImageSample { .. }))
            .count(),
        16
    );
    let global = naga_ir::specialize_material_receiver(m.clone(), 16, true, false)?;
    let scope = global
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some("light_reaches"))
        .unwrap()
        .1;
    assert!(scope.expressions.iter().any(|(_, e)| matches!(
        e,
        wgpu::naga::Expression::Literal(wgpu::naga::Literal::Bool(true))
    )));
    assert!(naga_ir::specialize_receiver(m, 32).is_err());
    Ok(())
}

// Portable UI shaders use WGSL directly. The Naga input variant also
// links its validator into WebGPU, even if no scene pipeline is requested.

// Naga modules have no WGSL cache key. Only fixed, engine-owned recipes
// may share these modules. Custom materials retain their full source identity.

const ADDITIVE: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::One,
    dst_factor: wgpu::BlendFactor::One,
    operation: wgpu::BlendOperation::Add,
};

pub(super) const WEIGHTED_TARGETS: [Option<wgpu::ColorTargetState>; 2] = [
    Some(wgpu::ColorTargetState {
        format: ACCUMULATION,
        blend: Some(wgpu::BlendState {
            color: ADDITIVE,
            alpha: ADDITIVE,
        }),
        write_mask: wgpu::ColorWrites::ALL,
    }),
    Some(wgpu::ColorTargetState {
        format: REVEALAGE,
        blend: Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        }),
        write_mask: wgpu::ColorWrites::RED,
    }),
];
