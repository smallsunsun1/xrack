//! Build specialized mesh, receiver, and compact shader modules.

use super::*;

fn mesh_input(source: wgpu::ShaderSource<'_>) -> wgpu::ShaderSource<'_> {
    let linked = link_mesh(source);
    #[cfg(all(test, xrg_live))]
    if material_link().is_some() {
        assert!(
            matches!(linked, wgpu::ShaderSource::Naga(_)),
            "unexpected material fallback"
        );
    }
    linked
}

pub(super) fn mesh_shader(
    device: &wgpu::Device,
    custom: &str,
    textures: (usize, ShaderTextureKinds),
    features: (bool, Option<LinkedSamples>, bool, bool, Option<Deformation>),
    augment: (Option<&str>, usize),
) -> wgpu::ShaderModule {
    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack 3D mesh shader"),
        source: crate::rdg::shader_values::source(
            device,
            mesh_input(mesh_source(
                device.adapter_info().backend,
                custom,
                textures,
                features,
                augment,
            )),
        ),
    })
}

pub(super) fn mesh_source(
    backend: wgpu::Backend,
    custom: &str,
    (slots, kinds): (usize, ShaderTextureKinds),
    (wireframe, linked, binormals, panorama, line_mode): (
        bool,
        Option<LinkedSamples>,
        bool,
        bool,
        Option<Deformation>,
    ),
    (augment, augment_slots): (Option<&str>, usize),
) -> wgpu::ShaderSource<'static> {
    let standard = concat!(
        include_str!("../light_eval.wgsl"),
        "\n",
        include_str!("../scene_common.wgsl"),
        "\n",
        include_str!("../material_layers.wgsl"),
        "\n",
        include_str!("../scene.wgsl")
    );
    let sky_radiance = include_str!("../sky_radiance.wgsl");
    let sky_ray = xrack_runtime::scene3d::SKY_RAY_WGSL;
    // SampleId already selects the current sample on Vulkan. Emitting a
    // second, scalar SampleMask output violates VUID-SampleMask-SampleMask-04359.
    // Specialize only the engine template, before appending authored WGSL.
    let scene = if backend == wgpu::Backend::Vulkan {
        std::borrow::Cow::Owned(
            standard
                .replace("@builtin(sample_mask) coverage: u32,", "")
                .replace(", 1u << sample)", ")"),
        )
    } else {
        std::borrow::Cow::Borrowed(standard)
    };
    let scene = if wireframe {
        std::borrow::Cow::Owned(wireframe::mesh(&scene))
    } else {
        scene
    };
    let scene = if let Some(samples) = linked {
        std::borrow::Cow::Owned(linked_transparency::capture_shader(&scene, samples))
    } else {
        scene
    };
    let scene = if binormals {
        std::borrow::Cow::Owned(
            scene
                .replace(
                    "const EXPLICIT_BINORMALS: bool = false;",
                    "const EXPLICIT_BINORMALS: bool = true;",
                )
                .replace(
                    "// XRack vertex binormal varying",
                    "@location(14) morph_binormal: vec3<f32>,",
                )
                .replace("// XRack vertex binormal rest", "vec3(0.0),")
                .replace(
                    "// XRack write morph binormal",
                    "result.morph_binormal = vec3(
                dot(original.model0.xyz, binormal),
                dot(original.model1.xyz, binormal),
                dot(original.model2.xyz, binormal));",
                )
                .replace(
                    "// XRack read morph binormal\n    return vec3(0.0);",
                    "return vertex.morph_binormal;",
                ),
        )
    } else {
        scene
    };
    let scene = if panorama {
        std::borrow::Cow::Owned(scene
            .replace("var probe: texture_cube<f32>;", "var probe: texture_2d<f32>;")
            .replace("const MATERIAL_REFLECTION_MAP: bool = false;", "const MATERIAL_REFLECTION_MAP: bool = true;")
            .replace("return textureSampleLevel(probe, probe_sampler, lookup, lod).rgb;", r#"
                let sample = textureSampleLevel(probe, probe_sampler, reflection_panorama_uv(lookup), lod);
                if material.reflection_options.x == 0.0 {
                    return sample.rgb;
                }
                let straight = max(vec3(0.0), sample.rgb / max(sample.a, 1e-6));
                if material.reflection_options.x > 1.5 {
                    return srgb_to_linear(min(straight, vec3(1.0)));
                }
                return straight;
            "#))
    } else {
        scene
    };
    let scene = if let Some(mode) = line_mode {
        std::borrow::Cow::Owned(crate::scene3d::primitive_raster::line_shader(&scene, mode))
    } else {
        scene
    };
    let textures = if slots == 0 {
        VALIDATION_TEXTURES.to_owned()
    } else {
        let mut textures = texture_interface(
            MATERIAL_INPUTS,
            slots,
            MaterialHooks::from_source(custom).capture_position,
            kinds,
        ) + &material_cubemap_interface(slots, kinds);
        write_volume_interface(&mut textures, kinds.volumes, true);
        textures
    };
    let augment_textures = if augment_slots == 0 {
        std::borrow::Cow::Borrowed(EMPTY_AUGMENT_TEXTURES)
    } else {
        std::borrow::Cow::Owned(texture_interface(
            AUGMENT_INPUTS,
            augment_slots,
            true,
            ShaderTextureKinds::PLANAR,
        ))
    };
    let texture_sampling = if slots != 0 || augment_slots != 0 {
        concat!(
            "
",
            include_str!("../material_sampling.wgsl")
        )
    } else {
        ""
    };
    let uniforms = augment.map_or_else(Vec::new, capture_augment_uniform_fields);
    let scene = if uniforms.is_empty() {
        scene
    } else {
        let count: usize = uniforms.iter().map(|field| field.kind.slots()).sum();
        std::borrow::Cow::Owned(scene.replace(
            "augment_texture_flags: vec4<u32>,",
            &format!("augment_texture_flags: vec4<u32>,\n    augment_uniform_words: array<vec4<u32>, {count}>,"),
        ))
    };
    let uniform_access = uniform_accessor(
        &uniforms,
        "globals.augment_uniform_words",
        CAPTURE_AUGMENT_UNIFORM_ACCESSOR,
        &format!("{CAPTURE_AUGMENT_PREFIX}{CAPTURE_AUGMENT_UNIFORM_TYPE}"),
    );
    let (directives, augment) = augment.and_then(capture_augment_parts).unwrap_or(("", r#"
        const XRACK_AUGMENT_UV_GRADIENTS: bool = false;
        fn xrack_augment_scene_capture_augment(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32> {
            return vec4(0.0);
        }
    "#));
    shader_source(&format!(
        "{directives}\n{custom}\n{augment}\n{uniform_access}\n{INTERFACE}\n{CAPTURE_POSITION}\n{CAPTURE_DEPTH_READ}\n{texture_sampling}\n{textures}\n{augment_textures}\n{VERTEX_APPLICATION}\n{sky_radiance}\n{sky_ray}\n{}\n{}\n{}\n{}\n{}",
        include_str!("../screen_packing.wgsl"),
        include_str!("../volumetric_fog.wgsl"),
        include_str!("../volumetric_fog_profile.wgsl"),
        crate::scene3d::volumetric_fog::noise_source(backend),
        scene
    ))
}

pub(in crate::scene3d) fn receiver_shader(
    device: &wgpu::Device,
    receiver: crate::scene3d::render_world::Receiver,
) -> wgpu::ShaderModule {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let fixed = std::env::var_os("XRACK_SINGLE_PROJECTOR").is_none_or(|v| v != "0");
        let key = u64::from(receiver.taps)
            | (u64::from(receiver.global) << 8)
            | (u64::from(receiver.single) << 9)
            | (u64::from(fixed) << 10)
            | (u64::from(std::env::var_os("XRACK_LIGHT_TAIL").is_none_or(|v| v != "0")) << 11)
            | (u64::from(std::env::var_os("XRACK_LIGHT_PAIR").is_none_or(|v| v != "0")) << 12);
        #[cfg(xrg_live)]
        let key = key | (material_link().map_or(0, |link| link as u64) << 13);
        xrack_painter::renderer::programs::ProgramCache::builtin_shader(
            device,
            "xrack.single-projector.v7",
            key,
            || build_receiver(device, receiver),
        )
    }
    #[cfg(target_arch = "wasm32")]
    build_receiver(device, receiver)
}

fn build_receiver(
    device: &wgpu::Device,
    receiver: crate::scene3d::render_world::Receiver,
) -> wgpu::ShaderModule {
    build_receiver_for(device, receiver, &MaterialHooks::default().prepare(""))
}

fn planar_mesh_shader(device: &wgpu::Device, source_text: &str) -> wgpu::ShaderModule {
    mesh_shader(
        device,
        source_text,
        (0, ShaderTextureKinds::PLANAR),
        (false, None, false, false, None),
        (None, 0),
    )
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "web-3d")))]
pub(super) fn build_receiver_for(
    device: &wgpu::Device,
    _receiver: crate::scene3d::render_world::Receiver,
    source_text: &str,
) -> wgpu::ShaderModule {
    planar_mesh_shader(device, source_text)
}

#[cfg(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-3d"
))]
pub(super) fn build_receiver_for(
    device: &wgpu::Device,
    receiver: crate::scene3d::render_world::Receiver,
    source_text: &str,
) -> wgpu::ShaderModule {
    let crate::scene3d::render_world::Receiver {
        taps,
        global,
        single,
    } = receiver;
    use crate::scene3d::render_world::receiver as naga_ir;
    let source = mesh_input(mesh_source(
        device.adapter_info().backend,
        source_text,
        (0, ShaderTextureKinds::PLANAR),
        (false, None, false, false, None),
        (None, 0),
    ));
    let m = match source {
        wgpu::ShaderSource::Wgsl(text) => naga_ir::parse_wgsl(&text),
        wgpu::ShaderSource::Naga(m) => Ok(m.into_owned()),
        _ => Err("unknown material source".into()),
    }
    .and_then(|m| naga_ir::specialize_material_receiver(m, taps, global, single));
    let Ok(module) = m.inspect_err(|error| tracing::warn!(%error,"XRG receiver fallback")) else {
        return planar_mesh_shader(device, source_text);
    };
    if std::env::var_os("XRACK_XRG_DUMP").is_some() {
        let layout = if single { "adaptive" } else { "single-word" };
        eprintln!("xrg-receiver {layout} PCF{taps} global={global} single={single}");
    }
    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRG view receiver"),
        source: crate::rdg::shader_values::source(
            device,
            wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module)),
        ),
    })
}

pub(in crate::scene3d) fn standard_mesh_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    let build = || planar_mesh_shader(device, &MaterialHooks::default().prepare(""));
    #[cfg(xrg_live)]
    if let Some(link) = material_link() {
        return xrack_painter::renderer::programs::ProgramCache::builtin_shader(
            device,
            "xrack.mesh.xrs.v1",
            link as u64,
            build,
        );
    }
    build()
}

pub(super) fn texture_tables(device: &wgpu::Device) -> bool {
    device.features().contains(
        wgpu::Features::TEXTURE_BINDING_ARRAY
            | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
    ) && crate::scene3d::texture_slots(&device.limits()) >= 8
}

pub(super) fn compact_mesh_shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    #[cfg(xrg_live)]
    if let Some(link) = material_link() {
        // Descriptor indexing and slot limits are invariant for this device.
        return xrack_painter::renderer::programs::ProgramCache::builtin_shader(
            device,
            "xrack.compact-mesh.xrs.v1",
            link as u64,
            || build_compact(device),
        );
    }
    build_compact(device)
}

fn build_compact(device: &wgpu::Device) -> wgpu::ShaderModule {
    // Only add texture array declarations on supported devices. The other
    // compact variants still build without descriptor indexing.
    let source = concat!(
        include_str!("../morph.wgsl"),
        "\n",
        include_str!("../material_color.wgsl"),
        "\n",
        include_str!("../light_eval.wgsl"),
        "\n",
        include_str!("../scene_common.wgsl"),
        "\n",
        include_str!("../compact_scene.wgsl")
    );
    let source = if texture_tables(device) {
        std::borrow::Cow::Owned(
            [
                "enable wgpu_binding_array;\n",
                source,
                "\n",
                &include_str!("../texture_palette.wgsl").replace(
                    "SLOT_COUNT",
                    &crate::scene3d::texture_slots(&device.limits()).to_string(),
                ),
            ]
            .concat(),
        )
    } else {
        std::borrow::Cow::Borrowed(source)
    };
    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack compact mesh shader"),
        source: crate::rdg::shader_values::source(
            device,
            mesh_input(wgpu::ShaderSource::Wgsl(source)),
        ),
    })
}
