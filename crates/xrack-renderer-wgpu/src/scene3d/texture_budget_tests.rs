use std::sync::Arc;

use xrack_layout::Interaction;
use xrack_runtime::{
    Color, Length, Node, RecordList, RecordValue, Value,
    material_shader::prepare_capture_augment,
    scene_effect::{record_captures, record_passes},
    scene3d::{SkyShader, TextureData2D, prepare_sky_record, record_lights, record_objects},
};

use crate::{RenderDevice, Renderer};

fn row<const N: usize>(fields: [(&str, Value); N]) -> RecordValue {
    RecordValue::new(
        "Row",
        fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

fn scene(coated: bool, opacity: Option<TextureData2D>) -> Node {
    let material = if coated {
        let maps = opacity.is_some();
        let scalar = |channels| {
            Value::TextureData2D(if maps {
                TextureData2D::from_rgba8(1, 1, Vec::from(channels))
            } else {
                TextureData2D::default()
            })
        };
        row([
            ("metalness", Value::Float(if maps { 0.5 } else { 0.0 })),
            ("roughness", Value::Float(0.5)),
            ("metalness-map", scalar([255, 64, 128, 255])),
            ("roughness-map", scalar([0, 64, 0, 255])),
            ("specular-reflection-map", scalar([30, 225, 168, 255])),
            ("height-map", scalar([128, 0, 0, 255])),
            ("height-amount", Value::Float(if maps { 0.15 } else { 0.0 })),
            (
                "iridescence-factor",
                Value::Float(if maps { 0.8 } else { 0.0 }),
            ),
            ("iridescence-map", scalar([204, 0, 0, 255])),
            ("iridescence-thickness-map", scalar([0, 170, 0, 255])),
            (
                "sheen-color",
                Value::Color(if maps {
                    Color(0xffffffff)
                } else {
                    Color(0x000000ff)
                }),
            ),
            ("sheen-roughness", Value::Float(0.8)),
            ("sheen-color-map", scalar([240, 68, 242, 255])),
            ("sheen-roughness-map", scalar([255, 255, 0, 170])),
            ("clearcoat", Value::Float(0.5)),
            (
                "opacity-map",
                Value::TextureData2D(opacity.unwrap_or_default()),
            ),
        ])
    } else {
        row([("unlit", Value::Bool(true))])
    };
    let model = record_objects(
        &RecordList::new(
            "Row",
            vec![row([
                ("id", Value::String("box".into())),
                ("mesh", Value::String("primitive:box".into())),
                ("x", Value::Float(0.0)),
                ("y", Value::Float(0.0)),
                ("z", Value::Float(0.0)),
                ("yaw", Value::Float(0.0)),
                ("pitch", Value::Float(0.0)),
                ("roll", Value::Float(0.0)),
                ("color", Value::Color(Color(0xffffffff))),
                ("scale-x", Value::Float(2.0)),
                ("scale-y", Value::Float(2.0)),
                ("scale-z", Value::Float(2.0)),
                ("material", Value::Record(material)),
            ])],
        ),
        |_| None,
        |_| None,
    );
    let colors = [
        ("red", Color(0xff0000ff)),
        ("green", Color(0x00ff00ff)),
        ("blue", Color(0x0000ffff)),
        ("overflow", Color(0xffffffff)),
    ];
    let mut captures = colors
        .into_iter()
        .map(|(name, color)| {
            row([
                ("name", Value::String(name.into())),
                ("renderables", Value::String("none".into())),
                ("background", Value::Color(color)),
            ])
        })
        .collect::<Vec<_>>();
    let textures = colors
        .into_iter()
        .map(|(name, _)| row([("capture", Value::String(name.into()))]))
        .collect();
    captures.push(row([
        ("name", Value::String("surface".into())),
        ("renderables", Value::String("opaque".into())),
        ("augment-shader", Value::String("augment".into())),
        (
            "augment-textures",
            Value::RecordList(RecordList::new("Row", textures)),
        ),
    ]));
    let shader: Arc<str> = prepare_capture_augment(
        "",
        r#"
        fn xrack_augment_scene_capture_augment(
            input: XrMaterialInput, surface: XrMaterialSurface, index: u32,
        ) -> vec4<f32> {
            let uv = vec2(0.5);
            let r = capture_augment_texture(0u, uv).r;
            let g = capture_augment_texture(1u, uv).g;
            let b = capture_augment_texture(2u, uv).b;
            let overflow = capture_augment_has_texture(3u);
            return vec4(r, g, select(b, 0.0, overflow), 1.0);
        }
        "#,
    )
    .into();
    let captures = record_captures(
        &RecordList::new("Row", captures),
        |_| None,
        |key| (key == "augment").then(|| shader.clone()),
        |_| None,
    );
    let reads = RecordList::new(
        "Row",
        vec![row([
            ("capture", Value::String("surface".into())),
            ("attachment", Value::String("material-data".into())),
        ])],
    );
    let passes = record_passes(
        &RecordList::new(
            "Row",
            vec![row([
                (
                    "shader",
                    Value::String(
                        "fn scene_effect(uv: vec2<f32>) -> vec4<f32> { return scene_buffer_color(0u, uv); }"
                            .into(),
                    ),
                ),
                ("buffers", Value::RecordList(reads)),
            ])],
        ),
        |_| None,
    );

    let mut view = Node::new("SceneView3D", None);
    view.properties.insert("width", Length(64.0).into());
    view.properties.insert("height", Length(64.0).into());
    view.properties.insert("model", Value::SceneObjects(model));
    view.properties
        .insert("scene-captures", Value::SceneCaptures(captures));
    view.properties
        .insert("scene-effects", Value::SceneEffects(passes));
    view.properties.insert(
        "render-overrides",
        Value::String("disable-internal-passes".into()),
    );
    let mut window = Node::new("Window", None);
    window.children.push(view);
    window
}

#[test]
#[ignore = "requires a graphics adapter to exercise native GPU pipelines"]
fn a_sixteen_texture_device_uses_only_the_current_material_budget()
-> Result<(), Box<dyn std::error::Error>> {
    let (instance, adapter, device, queue) = pollster::block_on(async {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await?;
        let supported = adapter.limits();
        let limits = wgpu::Limits {
            max_sampled_textures_per_shader_stage: 16,
            // Match the iOS simulator even on desktop adapters with 16 slots.
            max_inter_stage_shader_variables: 15.min(supported.max_inter_stage_shader_variables),
            ..wgpu::Limits::default().using_resolution(supported)
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            })
            .await?;
        Ok::<_, Box<dyn std::error::Error>>((instance, adapter, device, queue))
    })?;
    assert_eq!(device.limits().max_sampled_textures_per_shader_stage, 16);
    let mut renderer = Renderer::with_device(RenderDevice {
        #[cfg(not(target_arch = "wasm32"))]
        programs: crate::compilation::cache(&device),
        instance,
        adapter,
        device,
        queue,
        system_fonts: Default::default(),
    })?;
    let input = Interaction::default();
    let budget = crate::GameGpuBudget::mobile();
    renderer.set_game_gpu_budget(budget)?;
    let limits = renderer.game_gpu_usage();
    assert_eq!(limits.world.limit, budget.world_bytes);
    assert_eq!(limits.textures.limits.atlas_bytes, budget.atlas_bytes);
    assert_eq!(limits.transient.cache_limit, budget.transient_cache_bytes);
    assert!(
        renderer
            .set_game_gpu_budget(crate::GameGpuBudget {
                world_bytes: 2,
                ..budget
            })
            .is_err()
    );
    assert_eq!(renderer.game_gpu_usage().world.limit, budget.world_bytes);
    let caps = renderer.scene_capabilities();
    let request = crate::SceneRequirements {
        extent: [64, 64],
        clearcoat: false,
        shader_textures: 1,
        require_gpu_light_grid: false,
    };
    assert!(caps.check(request).is_empty());
    assert_eq!(caps.coated_shader_textures, 0);
    assert_eq!(
        caps.check(crate::SceneRequirements {
            clearcoat: true,
            ..request
        })
        .len(),
        1
    );
    assert_eq!(
        caps.check(crate::SceneRequirements {
            extent: [0, 64],
            ..request
        })
        .len(),
        1
    );
    let simple = renderer.snapshot(&scene(false, None), 64, 64, 1.0, &input)?;
    assert_eq!(simple.pixel(32, 32), Some([255, 255, 255, 255]));
    assert_eq!(renderer.scene_draw_stats().scene_capture_passes, 4);
    let coated = renderer.snapshot(&scene(true, None), 64, 64, 1.0, &input)?;
    assert_eq!(coated.pixel(32, 32), Some([0, 0, 0, 255]));
    assert_eq!(renderer.scene_draw_stats().scene_capture_passes, 5);
    let draw = |renderer: &mut Renderer, opacity| {
        let mut scene = scene(true, opacity);
        let properties = &mut scene.children[0].properties;
        properties.remove("scene-captures");
        properties.remove("scene-effects");
        properties.remove("render-overrides");
        properties.insert("ambient-intensity", Value::Float(0.6));
        properties.insert("scene-background", Value::Color(Color(0x000000ff)));
        renderer.snapshot(&scene, 64, 64, 1.0, &input)
    };
    let solid = draw(&mut renderer, None)?;
    let painted = draw(
        &mut renderer,
        Some(TextureData2D::from_rgba8(1, 1, vec![255, 255, 255, 128])),
    )?;
    let transparent = draw(
        &mut renderer,
        Some(TextureData2D::from_rgba8(1, 1, vec![255, 255, 255, 0])),
    )?;
    assert_ne!(solid.pixel(32, 32), painted.pixel(32, 32));
    assert_ne!(painted.pixel(32, 32), transparent.pixel(32, 32));
    assert_eq!(transparent.pixel(32, 32), Some([0, 0, 0, 255]));
    let mixed = |precision: &str| {
        row([
            ("kind", Value::String("directional".into())),
            ("x", Value::Float(0.0)),
            ("y", Value::Float(0.0)),
            ("z", Value::Float(0.0)),
            ("yaw", Value::Float(0.0)),
            ("elevation", Value::Float(30.0)),
            ("outer-angle", Value::Float(30.0)),
            ("inner-angle", Value::Float(0.0)),
            ("range", Value::Float(0.0)),
            ("intensity", Value::Float(1.0)),
            ("color", Value::Color(Color(0xffffffff))),
            ("shadow-map-precision", Value::String(precision.into())),
            ("shadow-filter", Value::String("pcf64".into())),
            ("shadow-world-radius", Value::Float(0.5)),
        ])
    };
    let lights = record_lights(&RecordList::new(
        "Row",
        vec![mixed("depth32"), mixed("depth16")],
    ));
    let mut mixed = scene(true, None);
    let properties = &mut mixed.children[0].properties;
    properties.insert("shadows", Value::Bool(true));
    properties.insert("shadow-map-size", Value::Int(128));
    properties.insert("lights", Value::SceneLights(lights));
    properties.remove("render-overrides");
    let snapshot = renderer.snapshot(&mixed, 64, 64, 1.0, &input)?;
    assert!(snapshot.pixel(32, 32).is_some());
    let stats = renderer.scene_draw_stats();
    // Both native and packed depth fit without taking another sampled texture
    // from the coated material, the environment, or the capture.
    assert!(stats.shadow_packed_passes > 0);
    assert_eq!(stats.shadow_atlas_bytes, 128 * 128 * (4 + 2));

    assert!(
        !renderer
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
    );
    assert!(renderer.viewport_statistics().is_none());
    renderer.set_viewport_statistics_enabled(true);
    let mut window = Node::new("Window", None);
    let mut view = Node::new("SceneView3D", None);
    view.properties.insert("width", Length(64.0).into());
    view.properties.insert("height", Length(64.0).into());
    view.properties
        .insert("environment-skybox", Value::Bool(true));
    let sky = prepare_sky_record(
        row([
            ("shader", "test-sky".to_owned().into()),
            ("skybox-mode", "screen-space-full".to_owned().into()),
        ]),
        |_| {
            Some(Arc::new(SkyShader::new(
            "fn scene_sky(direction: vec3<f32>, parameters: vec3<f32>) -> vec3<f32> { return vec3(0.5); }".into(),
            Vec::new(),
        )))
        },
        |_| Vec::new(),
    );
    view.properties.insert("skybox-sky", sky);
    window.children.push(view);
    renderer.snapshot(&window, 64, 64, 1.0, &input)?;
    let report = renderer
        .viewport_statistics()
        .ok_or("missing untimed viewport statistics")?;
    assert!(!report.gpu_timing_supported && report.gpu.is_none());
    let commands = report
        .views
        .first()
        .ok_or("missing sky viewport commands")?
        .commands;
    assert!(commands.complete);
    assert_eq!(
        (commands.compute_passes, commands.compute_dispatches),
        (1, 1)
    );
    assert!(commands.render_passes > 0 && commands.draw_calls > 0);
    let resources = report
        .resources
        .ok_or("missing renderer resource snapshot")?;
    assert_eq!(resources.frame, report.frame);
    assert_eq!(
        resources.graphics_backend,
        renderer.adapter.get_info().backend.to_str()
    );
    assert!(resources.sky_compute_pipelines > 0);

    use super::{material::Images, resource_statistics::texture_bytes};
    use xrack_runtime::scene_effect::BufferSampling;
    use xrack_runtime::scene3d::TextureColorSpace;
    let image = TextureData2D::from_rgba8(3, 2, vec![128; 24])
        .image()
        .ok_or("missing test texture")?;
    let mut images = Images::default();
    let image_view = |images: &mut Images, color, sampling| {
        images.sampled_input_view(&renderer.device, &renderer.queue, &image, color, sampling)
    };
    let linear = image_view(
        &mut images,
        TextureColorSpace::Linear,
        BufferSampling::DEFAULT,
    );
    let srgb = image_view(
        &mut images,
        TextureColorSpace::Srgb,
        BufferSampling::DEFAULT,
    );
    assert_eq!(
        linear.texture(),
        srgb.texture(),
        "color views share level zero"
    );
    assert_eq!(
        images
            .cached_textures()
            .map(texture_bytes)
            .collect::<Vec<_>>(),
        [24]
    );
    let filtered = image_view(
        &mut images,
        TextureColorSpace::Srgb,
        BufferSampling::DEFAULT.with_mip_filter("linear"),
    );
    assert_eq!(texture_bytes(filtered.texture()), 28);
    assert_eq!(images.cached_textures().map(texture_bytes).sum::<u64>(), 52);
    drop(image);
    images.prune();
    assert_eq!(images.cached_textures().count(), 0);
    for (dimension, depth_or_array_layers, expected) in [
        (wgpu::TextureDimension::D2, 6, (16 + 4 + 1) * 6 * 4),
        (wgpu::TextureDimension::D3, 4, (64 + 8 + 1) * 4),
    ] {
        let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("resource statistics mip footprint test"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers,
            },
            mip_level_count: 3,
            sample_count: 1,
            dimension,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        assert_eq!(texture_bytes(&texture), expected);
    }
    Ok(())
}
