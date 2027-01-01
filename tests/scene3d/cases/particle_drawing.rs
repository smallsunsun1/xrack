use crate::*;

#[test]
fn prepared_scene_models_supply_instanced_particles_and_keep_posed_surface_data() -> TestResult {
    use authored_mesh_ui::{AuthoredMorphDemo, SceneParticleDemo};
    use std::sync::Arc;
    use xrack_runtime::scene3d::Mesh3D;

    const NAME: &str = "examples/puzzle3d/authored_mesh.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SceneParticleDemo")?;
    let app = SceneParticleDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let meshes = |node: Node| -> TestResult<Arc<[Mesh3D]>> {
        let view = node
            .children
            .iter()
            .find(|child| child.kind == ItemKind::SceneView3D)
            .ok_or("missing particle viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            view.properties.get("particle-emitters")
        else {
            return Err("missing particle emitters".into());
        };
        let model = emitters
            .first()
            .and_then(|emitter| emitter.model.as_ref())
            .ok_or("missing scene-backed particle model")?;
        Ok(model.meshes.clone())
    };
    let mut frame = |time, weight, debug: &str, from_scene| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing scene particle demo")?;
        app.set_time(time);
        app.set_weight(weight);
        app.set_debug(debug.into());
        app.set_from_scene(from_scene);
        dynamic.set("time", Value::Float(time))?;
        dynamic.set("weight", Value::Float(weight))?;
        dynamic.set("debug", Value::String(debug.to_owned()))?;
        dynamic.set("from-scene", Value::Bool(from_scene))?;
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            live.render(&mut gpu)?,
            "{time}, {weight}, {debug}, {from_scene}"
        );
        let after = gpu.scene_draw_stats();
        assert!(after.particle_model_draws > before.particle_model_draws);
        Ok((png, meshes(app.render())?, gpu.scene_mesh_uploads()))
    };
    let rest = frame(0.7, 0.0, "none", true)?;
    assert_eq!(rest.1.len(), 2);
    assert!(!rest.1[0].tangents().is_empty());
    assert!(rest.1[0].binormals().is_empty());
    assert!(rest.1[0].materials()[0].base_color[0] > rest.1[0].materials()[0].base_color[2]);
    assert!(
        rest.1[1]
            .vertices()
            .iter()
            .all(|vertex| vertex.position[0] > 0.0),
        "the second mesh retains its prototype placement"
    );

    let later = frame(1.1, 0.0, "none", true)?;
    assert_ne!(rest.0, later.0);
    assert!(Arc::ptr_eq(&rest.1, &later.1));
    assert_eq!(rest.2, later.2);

    let base_basis = frame(0.7, 0.0, "binormals", true)?;
    let morphed = frame(0.7, 1.0, "binormals", true)?;
    assert_ne!(base_basis.0, morphed.0);
    assert!(
        morphed.1[0].binormals()[0][0] > 0,
        "the rendered bitangent tilts along X"
    );
    assert!((morphed.1[0].vertices()[0].uv[0] - 0.5).abs() < 1e-6);
    assert!((morphed.1[0].vertices()[0].uv1[1] - 0.6).abs() < 1e-6);
    assert!(morphed.1[0].vertices()[0].color[0] < 0.4);
    assert_eq!(
        rest.1[1], morphed.1[1],
        "an unchanged submesh keeps its baked geometry"
    );
    let builtin = frame(0.7, 1.0, "none", false)?;
    assert_eq!(&*builtin.1, &[Mesh3D::Box]);

    let mut skinned = AuthoredMorphDemo::new();
    skinned.set_extend(1.0);
    skinned.set_bend(90.0);
    let dynamic_skin = program.create("AuthoredMorphDemo")?;
    dynamic_skin.set("extend", Value::Float(1.0))?;
    dynamic_skin.set("bend", Value::Float(90.0))?;
    let mut particle_app = weak.upgrade().ok_or("missing scene particle demo")?;
    particle_app.set_prototype(skinned.get_world());
    particle_app.set_use_prototype(true);
    dynamic.set("prototype", dynamic_skin.get("world")?)?;
    dynamic.set("use-prototype", Value::Bool(true))?;
    let bent = frame(0.7, 1.0, "none", true)?;
    assert_eq!(bent.1.len(), 1);
    let tip = bent.1[0]
        .vertices()
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.position[1].total_cmp(&b.position[1]))
        .ok_or("missing skinned vertices")?
        .0;
    assert!(bent.1[0].vertices()[tip].position[1] > 1.9);
    let [x, y, _, _] = bent.1[0].tangents()[tip];
    assert!(x < -10000 && y > 18000, "{x}, {y}");

    let mut app = weak.upgrade().ok_or("missing scene particle demo")?;
    app.set_prototype(Arc::default());
    dynamic.set("prototype", Value::SceneObjects(Arc::default()))?;
    for node in [app.render(), dynamic.render()] {
        let view = node
            .children
            .iter()
            .find(|child| child.kind == ItemKind::SceneView3D)
            .ok_or("missing particle viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            view.properties.get("particle-emitters")
        else {
            return Err("missing particle emitter projection".into());
        };
        assert!(emitters.is_empty());
    }
    Ok(())
}

#[test]
fn multiple_particle_instance_models_share_one_stream_in_both_backends() -> TestResult {
    use authored_mesh_ui::ParticleInstanceDemo;
    use xrack_runtime::scene3d::ParticleEmitter;

    const NAME: &str = "examples/puzzle3d/authored_mesh.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleInstanceDemo")?;
    let app = ParticleInstanceDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    fn emitters(node: &Node) -> TestResult<&[ParticleEmitter]> {
        let view = node
            .children
            .iter()
            .find(|child| child.kind == ItemKind::SceneView3D)
            .ok_or("missing particle viewport")?;
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            view.properties.get("particle-emitters")
        else {
            return Err("missing particle emitters".into());
        };
        Ok(emitters)
    }
    let verify_binding = |expected| -> TestResult {
        let app = weak.upgrade().ok_or("missing particle instance demo")?;
        let mut node = app.render();
        assert_eq!(
            emitters(&node)?[0]
                .model
                .as_ref()
                .map_or(0, |model| model.meshes.len()),
            expected
        );
        let view = node
            .children_mut()
            .iter_mut()
            .find(|child| child.kind == ItemKind::SceneView3D)
            .ok_or("missing particle viewport")?;
        view.prepare_scene_view(true);
        assert_eq!(
            emitters(&node)?[0]
                .model
                .as_ref()
                .map_or(0, |model| model.meshes.len()),
            expected
        );
        Ok(())
    };
    let mut frame = || -> TestResult<_> {
        let before = gpu.scene_draw_stats();
        let image = generated.render(&mut gpu)?.to_vec();
        assert_eq!(image.as_slice(), live.render(&mut gpu)?);
        let after = gpu.scene_draw_stats();
        let raster = xrack_assets::decode_png(&image)?;
        Ok((
            raster.rgba[..raster.size[0] as usize * 240 * 4].to_vec(),
            after.particle_model_instances - before.particle_model_instances,
            after.particle_model_draws - before.particle_model_draws,
            after.particle_instances - before.particle_instances,
        ))
    };
    let mut app = weak.upgrade().ok_or("missing particle instance demo")?;
    verify_binding(2)?;
    let two = frame()?;
    assert_eq!(
        two.1, 10,
        "five particles per backend share their two model meshes"
    );
    assert_eq!(two.3, 0);
    app.set_second_model(false);
    dynamic.set("second-model", Value::Bool(false))?;
    verify_binding(1)?;
    let one = frame()?;
    assert_eq!(one.1, two.1);
    assert!(two.2 > one.2);
    assert_ne!(one.0, two.0);

    app.set_own_model(true);
    dynamic.set("own-model", Value::Bool(true))?;
    verify_binding(2)?;
    let owned = frame()?;
    assert_eq!(owned.1, one.1);
    assert!(owned.2 > one.2);
    app.set_own_model(false);
    dynamic.set("own-model", Value::Bool(false))?;
    app.set_affected(false);
    dynamic.set("affected", Value::Bool(false))?;
    let unaffected = frame()?;
    assert_eq!(unaffected.1, one.1);
    assert_ne!(unaffected.0, one.0);
    app.set_anchor_x(0.8);
    dynamic.set("anchor-x", Value::Float(0.8))?;
    let moved = frame()?;
    assert_eq!(moved.1, one.1);
    assert_ne!(moved.0, unaffected.0);

    app.set_source("follower".into());
    dynamic.set("source", Value::String("follower".into()))?;
    verify_binding(0)?;
    let follow = frame()?;
    assert!(follow.1 > 0);
    assert_eq!(
        follow.3, 0,
        "the source stays invisible while its children follow it"
    );

    app.set_source("missing".into());
    dynamic.set("source", Value::String("missing".into()))?;
    let missing = frame()?;
    assert_eq!((missing.1, missing.2, missing.3), (0, 0, 0));
    app.set_source("stream".into());
    dynamic.set("source", Value::String("stream".into()))?;
    app.set_duplicate(true);
    dynamic.set("duplicate", Value::Bool(true))?;
    verify_binding(0)?;
    let ambiguous = frame()?;
    assert_eq!((ambiguous.1, ambiguous.2, ambiguous.3), (0, 0, 0));
    assert_eq!(ambiguous.0, missing.0);
    Ok(())
}

#[test]
fn gltf_parent_places_sprite_trails_and_model_particles_in_both_backends() -> TestResult {
    use animation_blend_ui::AnimationBlendDemo;
    use xrack_renderer_wgpu::{RenderDevice, SceneDrawStats};
    use xrack_runtime::Point3D;

    const NAME: &str = "examples/puzzle3d/animation_blend.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AnimationBlendDemo")?;
    let app = AnimationBlendDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;
    let camera = SceneCamera::new(0.0, 0.0, 9.0, [580.0, 244.0]).ok_or("missing camera")?;
    #[derive(Clone, Copy, Debug)]
    struct Settings {
        node: &'static str,
        blend: f64,
        motion_target: &'static str,
        time: f64,
        trail: i64,
        model: &'static str,
        field: &'static str,
        group: &'static str,
        field_node: &'static str,
    }
    let defaults = Settings {
        node: "#1",
        blend: 0.0,
        motion_target: "Turn",
        time: 0.8,
        trail: 0,
        model: "",
        field: "",
        group: "sparks",
        field_node: "#1",
    };
    let mut render = |settings: Settings| -> TestResult<(Vec<u8>, Point3D, SceneDrawStats)> {
        let mut app = weak.upgrade().ok_or("missing animation demo")?;
        app.set_sparks(true);
        app.set_spark_node(settings.node.into());
        app.set_blend(settings.blend);
        app.set_motion_to(settings.motion_target.into());
        app.set_spark_time(settings.time);
        app.set_spark_trail(settings.trail);
        app.set_spark_model(settings.model.into());
        app.set_field_active(!settings.field.is_empty());
        app.set_field_kind(settings.field.into());
        app.set_field_group(settings.group.into());
        app.set_field_node(settings.field_node.into());
        for (name, value) in [
            ("sparks", Value::Bool(true)),
            ("spark-node", Value::String(settings.node.into())),
            ("blend", Value::Float(settings.blend)),
            ("motion-to", Value::String(settings.motion_target.into())),
            ("spark-time", Value::Float(settings.time)),
            ("spark-trail", Value::Int(settings.trail)),
            ("spark-model", Value::String(settings.model.into())),
            ("field-active", Value::Bool(!settings.field.is_empty())),
            ("field-kind", Value::String(settings.field.into())),
            ("field-group", Value::String(settings.group.into())),
            ("field-node", Value::String(settings.field_node.into())),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut renderer)?.to_vec();
        let dynamic_png = interpreted.render(&mut interpreter_renderer)?.to_vec();
        let (generated_view, _) = inspect(&aot)?;
        let (view, _) = inspect(&interpreted)?;
        assert_eq!(
            generated_view.properties.get("particle-emitters"),
            view.properties.get("particle-emitters"),
            "{settings:?}",
        );
        assert_eq!(
            generated_view.properties.get("particle-affectors"),
            view.properties.get("particle-affectors"),
            "{settings:?}",
        );
        assert!(png == dynamic_png, "{settings:?}");
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing scene model".into());
        };
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            view.properties.get("particle-emitters")
        else {
            return Err("missing particle emitters".into());
        };
        let stats = renderer.scene_draw_stats();
        if settings.node == "#999" {
            assert!(emitters.is_empty());
            return Ok((png, Point3D::default(), stats));
        }
        let [emitter] = emitters.as_ref() else {
            return Err("expected one attached emitter".into());
        };
        let rows = emitter
            .motion
            .as_ref()
            .and_then(|motion| motion.placement)
            .ok_or("missing resolved particle parent")?;
        let [x, y, z] = [
            0.65 + settings.time * 0.85,
            0.58 + settings.time * 0.2,
            0.85,
        ];
        let local = Point3D::new(x, y, z);
        let center = if settings.node.is_empty() {
            scene
                .map_position("movement", "", local)
                .ok_or("missing object parent")?
        } else {
            let node = scene.scene_node("movement", settings.node);
            assert!(node.valid());
            Point3D::new(
                node.origin.x + x * node.axis_x.x + y * node.axis_y.x + z * node.axis_z.x,
                node.origin.y + x * node.axis_x.y + y * node.axis_y.y + z * node.axis_z.y,
                node.origin.z + x * node.axis_x.z + y * node.axis_y.z + z * node.axis_z.z,
            )
        };
        for (row, expected) in rows.into_iter().zip([center.x, center.y, center.z]) {
            let actual = row
                .into_iter()
                .map(f64::from)
                .zip([x, y, z, 1.0])
                .map(|(coordinate, factor)| coordinate * factor)
                .sum::<f64>();
            assert!((actual - expected).abs() < 1e-5);
        }
        Ok((png, center, stats))
    };
    let assert_sprite_at = |png: &[u8], point| -> TestResult {
        let screen = camera.project(point);
        assert!(screen.valid && screen.inside);
        let image = xrack_assets::decode_png(png)?;
        let x = screen.point.x.0.round() as u32;
        let y = screen.point.y.0.round() as u32;
        let mut found = false;
        for y in y.saturating_sub(2)..=(y + 2).min(image.size[1] - 1) {
            for x in x.saturating_sub(2)..=(x + 2).min(image.size[0] - 1) {
                let pixel = 4 * (y * image.size[0] + x) as usize;
                let rgb = &image.rgba[pixel..pixel + 3];
                found |= rgb[0] > 170 && rgb[2] > 125 && rgb[1] < 145;
            }
        }
        assert!(found, "expected magenta sprite near {screen:?}");
        Ok(())
    };

    let (original, original_center, initial) = render(defaults)?;
    assert_sprite_at(&original, original_center)?;
    let (turned, turned_center, turned_stats) = render(Settings {
        blend: 1.0,
        ..defaults
    })?;
    assert_sprite_at(&turned, turned_center)?;
    assert!((turned_center.y - original_center.y).abs() > 0.5);
    assert!(turned_stats.particle_instances > initial.particle_instances);
    let (_, _, trail) = render(Settings {
        blend: 1.0,
        trail: 5,
        ..defaults
    })?;
    assert!(trail.particle_trail_segments > turned_stats.particle_trail_segments);
    let (_, _, model) = render(Settings {
        blend: 1.0,
        model: "primitive:box",
        ..defaults
    })?;
    assert!(model.particle_model_instances > trail.particle_model_instances);
    assert!(model.particle_shadow_draws > trail.particle_shadow_draws);
    let (row, row_center, _) = render(Settings {
        node: "",
        blend: 1.0,
        ..defaults
    })?;
    assert_sprite_at(&row, row_center)?;
    assert!((row_center.y - turned_center.y).abs() > 0.5);
    let (_, _, missing) = render(Settings {
        node: "#999",
        ..defaults
    })?;
    let (_, _, missing_again) = render(Settings {
        node: "#999",
        time: 1.4,
        ..defaults
    })?;
    assert_eq!(missing.particle_instances, missing_again.particle_instances);
    assert_eq!(
        missing.particle_trail_segments,
        missing_again.particle_trail_segments
    );
    assert_eq!(
        missing.particle_model_instances,
        missing_again.particle_model_instances
    );
    assert_eq!(
        missing.particle_shadow_draws,
        missing_again.particle_shadow_draws
    );
    let (rewound, _, _) = render(defaults)?;
    assert_eq!(original, rewound);

    let viewport = |png: &[u8]| -> TestResult<Vec<u8>> {
        let image = xrack_assets::decode_png(png)?;
        Ok(image.rgba[..(image.size[0] * 244 * 4) as usize].to_vec())
    };
    let (unmatched, _, unused) = render(Settings {
        field: "gravity",
        group: "dust",
        ..defaults
    })?;
    assert_eq!(viewport(&original)?, viewport(&unmatched)?);
    assert_eq!(unused.particle_affector_uploads, 0);
    let (affected, center, applied) = render(Settings {
        field: "gravity",
        ..defaults
    })?;
    assert_sprite_at(&affected, Point3D::new(center.x + 0.64, center.y, center.z))?;
    assert!(applied.particle_affector_uploads > 0);
    let (_, _, advanced) = render(Settings {
        field: "gravity",
        time: 0.9,
        ..defaults
    })?;
    assert_eq!(
        advanced.particle_affector_uploads,
        applied.particle_affector_uploads
    );
    let (rotated, center, _) = render(Settings {
        blend: 1.0,
        field: "gravity",
        ..defaults
    })?;
    assert_sprite_at(&rotated, Point3D::new(center.x, center.y + 0.64, center.z))?;
    let (missing_field, _, _) = render(Settings {
        blend: 1.0,
        field: "gravity",
        field_node: "#999",
        ..defaults
    })?;
    assert_eq!(viewport(&turned)?, viewport(&missing_field)?);

    // The point rotator uses position relative to the local pivot.
    let (orbiting, _, _) = render(Settings {
        blend: 1.0,
        field: "point-rotator",
        ..defaults
    })?;
    let (sine, cosine) = 64.0_f64.to_radians().sin_cos();
    let x = 0.3 + 1.03 * cosine - 0.24 * sine;
    let y = 0.5 + 1.03 * sine + 0.24 * cosine;
    assert_sprite_at(&orbiting, Point3D::new(-5.5 - y, x, 0.85))?;
    let (attracted, _, _) = render(Settings {
        blend: 1.0,
        field: "attractor",
        ..defaults
    })?;
    assert_sprite_at(
        &attracted,
        Point3D::new(
            -5.5 - (0.74 * 0.2 + 0.5 * 0.8),
            1.33 * 0.2 + 0.3 * 0.8,
            0.85,
        ),
    )?;
    // Curve stretches X by two, so the local repeller reaches twice as far on that axis.
    let (repelled, center, _) = render(Settings {
        blend: 1.0,
        motion_target: "Curve",
        field: "repeller",
        ..defaults
    })?;
    let distance = 1.03_f64.hypot(0.24);
    assert_sprite_at(
        &repelled,
        Point3D::new(
            center.x + 4.0 * 1.03 / distance,
            center.y + 2.0 * 0.24 / distance,
            center.z,
        ),
    )?;
    let (_, _, model_field) = render(Settings {
        blend: 1.0,
        field: "point-rotator",
        model: "primitive:box",
        ..defaults
    })?;
    assert!(model_field.particle_model_instances > model.particle_model_instances);
    assert!(model_field.particle_shadow_draws > model.particle_shadow_draws);
    Ok(())
}

#[test]
fn particle_birth_variation_uses_independent_lifetimes_and_shared_renderer_paths() -> TestResult {
    use sprite_particles_ui::ParticleBirthVariationsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/sprite_particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleBirthVariationsDemo")?;
    let app = ParticleBirthVariationsDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle variation demo")?;
    let mut frame = |app: &mut ParticleBirthVariationsDemo, time: f64| -> TestResult<_> {
        app.set_time(time);
        for (key, value) in [
            ("time", Value::Float(time)),
            ("seed", Value::Int(app.get_seed())),
            ("population", Value::Int(app.get_population())),
            ("lifetime-spread", Value::Float(app.get_lifetime_spread())),
            ("size-spread", Value::Float(app.get_size_spread())),
            ("end-spread", Value::Float(app.get_end_spread())),
            ("spin-spread", Value::Float(app.get_spin_spread())),
            ("trail", Value::Bool(app.get_trail())),
            ("textured", Value::Bool(app.get_textured())),
            ("model-particles", Value::Bool(app.get_model_particles())),
            ("variant", Value::Bool(app.get_variant())),
        ] {
            dynamic.set(key, value)?;
        }
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(gpu.scene_draw_stats(), other.scene_draw_stats());
        Ok((xrack_assets::decode_png(&png)?, gpu.scene_draw_stats()))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        let width = image.size[0] as usize;
        let offset = (y * width + x) * 4;
        [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
        ]
    };
    let pixels = |image: &xrack_assets::Raster, start, end| {
        let test = |pixel: [u8; 3]| {
            pixel[0] > 90 && pixel[2] > 55 && u16::from(pixel[0]) > 2 * u16::from(pixel[1])
        };
        let mut count = 0;
        let mut rows = 0;
        for y in 50..250 {
            for x in start..end {
                if test(pixel(image, x, y)) {
                    count += 1;
                    rows += y;
                }
            }
        }
        (count, rows / count.max(1))
    };
    let right = |image: &xrack_assets::Raster| pixels(image, 330, 570);

    app.set_textured(false);
    app.set_population(1);
    let (start, _) = frame(&mut app, 0.0)?;
    assert!(right(&start).0 > pixels(&start, 55, 300).0 * 2);
    let (shrunk, _) = frame(&mut app, 0.6)?;
    assert!(right(&shrunk).0 * 2 < right(&start).0);
    app.set_end_spread(0.0);
    let (constant_end, _) = frame(&mut app, 0.6)?;
    assert!(right(&constant_end).0 > right(&shrunk).0);
    app.set_end_spread(0.33);

    // Seeds 5 and 2 generate actual lives of about 0.74s and 1.59s.
    let (dead, candidates) = frame(&mut app, 0.9)?;
    assert_eq!(right(&dead).0, 0);
    assert!(pixels(&dead, 55, 300).0 > 0);
    app.set_seed(2);
    let (surviving, _) = frame(&mut app, 1.2)?;
    assert!(right(&surviving).0 > 0);
    assert_eq!(pixels(&surviving, 55, 300).0, 0);
    let (ended, still_candidates) = frame(&mut app, 1.7)?;
    assert_eq!(right(&ended).0, 0);
    assert!(still_candidates.particle_instances > candidates.particle_instances);
    let (_, retired) = frame(&mut app, 1.8)?;
    assert_eq!(
        retired.particle_instances,
        still_candidates.particle_instances
    );
    assert_eq!(surviving.rgba, frame(&mut app, 1.2)?.0.rgba);

    app.set_textured(true);
    app.set_seed(5);
    app.set_spin_spread(0.0);
    let (individual_sequence, _) = frame(&mut app, 0.64)?;
    let matching = |start: usize, color: fn(u8, u8, u8) -> bool| {
        (138..162).any(|y| {
            (start..start + 24).any(|x| {
                let [r, g, b] = pixel(&individual_sequence, x, y);
                color(r, g, b)
            })
        })
    };
    assert!(matching(375, |r, g, b| r > 190 && g > 140 && b < 110));
    assert!(matching(225, |r, g, b| r < 90
        && g > 80
        && b > 135
        && b.saturating_sub(g) > 35));
    app.set_spin_spread(120.0);
    app.set_seed(2);
    let (rotated, _) = frame(&mut app, 0.48)?;
    app.set_spin_spread(0.0);
    let (unrotated, _) = frame(&mut app, 0.48)?;
    assert_ne!(rotated.rgba, unrotated.rgba);

    app.set_seed(5);
    app.set_textured(false);
    app.set_trail(true);
    let (trail, stats) = frame(&mut app, 0.77)?;
    let (fading_trail, later) = frame(&mut app, 0.85)?;
    assert!(right(&trail).0 > 0 && right(&fading_trail).0 > 0);
    assert!(right(&trail).1.abs_diff(right(&fading_trail).1) <= 2);
    assert_ne!(trail.rgba, fading_trail.rgba);
    assert!(later.particle_trail_segments > stats.particle_trail_segments);
    assert_eq!(right(&frame(&mut app, 1.01)?.0).0, 0);

    app.set_trail(false);
    app.set_model_particles(true);
    app.set_seed(2);
    let (still_mesh, before_spin) = frame(&mut app, 0.56)?;
    app.set_spin_spread(115.0);
    let (rotated_mesh, after_spin) = frame(&mut app, 0.56)?;
    assert_ne!(still_mesh.rgba, rotated_mesh.rgba);
    assert!(after_spin.particle_model_instances > before_spin.particle_model_instances);
    assert!(after_spin.particle_shadow_draws > before_spin.particle_shadow_draws);
    frame(&mut app, 0.21)?;
    assert_eq!(rotated_mesh.rgba, frame(&mut app, 0.56)?.0.rgba);
    Ok(())
}

#[test]
fn mesh_particle_emitters_match_backends_and_reuse_surface_tables() -> TestResult {
    use particle_mesh_emitters_ui::ParticleMeshEmittersDemo;

    const NAME: &str = "examples/puzzle3d/particle_mesh_emitters.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleMeshEmittersDemo")?;
    let app = ParticleMeshEmittersDemo::new();
    let original_key = app.get_mesh_key();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut dynamic_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        mesh: Option<&'static str>,
        direction: &'static str,
        stretch: f64,
        turn: f64,
        time: f64,
    }
    let base = State {
        mesh: None,
        direction: "surface-normal",
        stretch: 1.0,
        turn: 0.0,
        time: 0.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mesh = state.mesh.unwrap_or(&original_key);
        let mut app = weak.upgrade().ok_or("missing model surface demo")?;
        app.set_mesh_key(mesh.into());
        app.set_direction(state.direction.into());
        app.set_stretch(state.stretch);
        app.set_turn(state.turn);
        app.set_time(state.time);
        for (name, value) in [
            ("mesh-key", Value::String(mesh.into())),
            ("direction", Value::String(state.direction.into())),
            ("stretch", Value::Float(state.stretch)),
            ("turn", Value::Float(state.turn)),
            ("time", Value::Float(state.time)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut dynamic_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.particle_mesh_uploads,
            dynamic_gpu.scene_draw_stats().particle_mesh_uploads
        );
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_draws - before.particle_draws,
            after.particle_instances - before.particle_instances,
            after.particle_mesh_uploads - before.particle_mesh_uploads,
        ))
    };
    let blue = |p: &[u8; 4]| p[2] > 185 && p[1] > 120 && p[0] < 110;
    let orange = |p: &[u8; 4]| p[0] > 185 && p[1] > 70 && p[2] < 112;
    let footprints = |image: &xrack_assets::Raster, color: fn(&[u8; 4]) -> bool| {
        let width = image.size[0] as usize;
        let mut sides = [(0, 0), (0, 0)];
        for (i, p) in image.rgba[..width * 352 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if color(p) {
                let x = i % width;
                let side = &mut sides[usize::from(x >= width / 2)];
                side.0 += x;
                side.1 += 1;
            }
        }
        sides
    };

    let (birth, draws, instances, uploads) = render(base)?;
    assert_eq!((draws, instances, uploads), (1, 1600, 1));
    assert_eq!(render(base)?.1, 0);
    let blue_points = footprints(&birth, blue);
    assert!(blue_points[0].1 > 200 && blue_points[1].1 > 60);
    assert!(
        blue_points[0].1 > blue_points[1].1 * 3,
        "the larger triangle receives more particles"
    );
    let orange_birth = footprints(&birth, orange);
    let (moving, draws, instances, uploads) = render(State { time: 0.55, ..base })?;
    assert_eq!((draws, instances, uploads), (1, 1600, 0));
    assert_eq!(footprints(&moving, blue), blue_points);
    let orange_moving = footprints(&moving, orange);
    let center = |sum_count: (usize, usize)| sum_count.0 / sum_count.1.max(1);
    assert!(center(orange_moving[0]) + 25 < center(orange_birth[0]));
    assert!(center(orange_moving[1]) > center(orange_birth[1]) + 25);
    let aiming = render(State {
        time: 0.55,
        direction: "target",
        ..base
    })?
    .0;
    let toward_center = footprints(&aiming, orange);
    assert!(center(toward_center[0]) > center(orange_birth[0]) + 25);
    assert!(center(toward_center[1]) + 25 < center(orange_birth[1]));

    let (rotated, _, _, uploads) = render(State { turn: 18.0, ..base })?;
    assert_ne!(rotated.rgba, birth.rgba);
    assert_eq!(
        uploads, 0,
        "rotation reuses the scale-weighted surface table"
    );
    let (scaled, _, _, uploads) = render(State {
        stretch: 1.8,
        ..base
    })?;
    assert_ne!(scaled.rgba, birth.rgba);
    assert_eq!(
        uploads, 1,
        "different scale builds one new table for both emitters"
    );
    let (replay, _, _, uploads) = render(base)?;
    assert_eq!(replay.rgba, birth.rgba);
    assert_eq!(uploads, 0, "cached scale is recovered without an upload");
    let (_, draws, instances, uploads) = render(State {
        mesh: Some("primitive:box"),
        ..base
    })?;
    assert_eq!((draws, instances, uploads), (1, 1600, 1));
    let (_, draws, instances, uploads) = render(State {
        mesh: Some("missing"),
        ..base
    })?;
    assert_eq!(
        (draws, instances, uploads),
        (0, 0, 0),
        "an unresolved mesh has no emission surface"
    );
    Ok(())
}

#[test]
fn model_particles_use_geometry_materials_and_depth_in_both_backends() -> TestResult {
    use particle_models_ui::ParticleModelsDemo;

    const NAME: &str = "examples/puzzle3d/particle_models.xr";
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleModelsDemo")?;
    let app = ParticleModelsDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        imported: bool,
        spin: bool,
        cover: bool,
        translucent: bool,
        light: f64,
    }
    let base = State {
        time: 0.7,
        imported: false,
        spin: true,
        cover: false,
        translucent: false,
        light: 35.0,
    };
    #[derive(Debug)]
    struct Work {
        draws: u64,
        models: u64,
        sprites: u64,
        transparency: u64,
        mesh_uploads: u64,
    }
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing model particle demo")?;
        app.set_time(state.time);
        app.set_imported(state.imported);
        app.set_spin(state.spin);
        app.set_cover(state.cover);
        app.set_translucent(state.translucent);
        app.set_light_angle(state.light);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("imported", Value::Bool(state.imported)),
            ("spin", Value::Bool(state.spin)),
            ("cover", Value::Bool(state.cover)),
            ("translucent", Value::Bool(state.translucent)),
            ("light-angle", Value::Float(state.light)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let uploads = gpu.scene_mesh_uploads();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut other_gpu)?);
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            Work {
                draws: after.particle_model_draws - before.particle_model_draws,
                models: after.particle_model_instances - before.particle_model_instances,
                sprites: after.particle_draws - before.particle_draws,
                transparency: after.transparency_composites - before.transparency_composites,
                mesh_uploads: gpu.scene_mesh_uploads() - uploads,
            },
        ))
    };
    let region = |image: &xrack_assets::Raster, left: bool| -> Vec<[u8; 4]> {
        let range = if left { 166..345 } else { 346..513 };
        (80..226)
            .flat_map(|y| {
                range
                    .clone()
                    .map(move |x| image.rgba.as_chunks::<4>().0[x + y * 670])
            })
            .collect()
    };
    let cyan = |pixels: &[[u8; 4]]| {
        pixels
            .iter()
            .filter(|p| p[1] > 98 && p[2] > 130 && 2 * u16::from(p[0]) < u16::from(p[2]))
            .count()
    };
    let (solid, stats) = render(base)?;
    assert_eq!(
        (stats.draws, stats.models, stats.sprites, stats.transparency),
        (1, 2, 0, 0)
    );
    assert_eq!(
        render(base)?.1.models,
        0,
        "a stationary viewport reuses its frame"
    );
    let left = region(&solid, true);
    assert!(cyan(&left) > 150);
    let stationary = render(State {
        spin: false,
        ..base
    })?
    .0;
    assert_ne!(
        left,
        region(&stationary, true),
        "particle rotation changes the model silhouette"
    );
    let relit = render(State {
        light: -135.0,
        ..base
    })?
    .0;
    assert_ne!(
        left,
        region(&relit, true),
        "particle normals use the viewport lighting"
    );

    let hidden = render(State {
        cover: true,
        ..base
    })?
    .0;
    assert!(cyan(&region(&hidden, true)) < cyan(&left) / 6);
    assert_eq!(
        region(&solid, false),
        region(&hidden, false),
        "the cover only occludes the nearby particle"
    );
    let (faded, stats) = render(State {
        translucent: true,
        ..base
    })?;
    assert_eq!((stats.models, stats.draws, stats.transparency), (2, 2, 1));
    assert_ne!(region(&faded, true), left);
    assert_eq!(region(&faded, false), region(&solid, false));

    let moved = render(State { time: 1.14, ..base })?.0;
    assert_ne!(region(&moved, true), left);
    assert_eq!(render(base)?.0.rgba, solid.rgba);

    let imported = State {
        imported: true,
        ..base
    };
    let (model, stats) = render(imported)?;
    assert!(stats.mesh_uploads > 0 && stats.draws > 0);
    assert_ne!(region(&model, true), left);
    let (model_later, later_stats) = render(State {
        time: 1.16,
        ..imported
    })?;
    assert_ne!(model_later.rgba, model.rgba);
    assert_eq!(
        later_stats.mesh_uploads, 0,
        "animation only changes instance transforms"
    );
    assert_eq!(render(imported)?.0.rgba, model.rgba);
    Ok(())
}

#[test]
fn model_particle_shadows_and_sliced_reflections_match_in_both_backends() -> TestResult {
    use particle_lighting_ui::ParticleLightingDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/particle_lighting.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleLightingDemo")?;
    let app = ParticleLightingDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let work = |earlier: SceneDrawStats, later: SceneDrawStats| {
        [
            later.particle_shadow_draws - earlier.particle_shadow_draws,
            later.particle_reflection_instances - earlier.particle_reflection_instances,
            later.reflection_capture_faces - earlier.reflection_capture_faces,
            later.reflection_cubemap_updates - earlier.reflection_cubemap_updates,
        ]
    };
    let mut render =
        |time: f64, cast: bool, reflect: bool, receive: bool, slicing: &str| -> TestResult<_> {
            let mut app = weak.upgrade().ok_or("missing particle lighting demo")?;
            app.set_time(time);
            app.set_cast_shadow(cast);
            app.set_cast_reflection(reflect);
            app.set_receive_shadow(receive);
            app.set_slicing(slicing.into());
            for (name, value) in [
                ("time", Value::Float(time)),
                ("cast-shadow", Value::Bool(cast)),
                ("cast-reflection", Value::Bool(reflect)),
                ("receive-shadow", Value::Bool(receive)),
                ("slicing", Value::String(slicing.into())),
            ] {
                dynamic.set(name, value)?;
            }
            let old_aot = gpu.scene_draw_stats();
            let old_preview = preview_gpu.scene_draw_stats();
            let png = aot.render_animated(&mut gpu)?.to_vec();
            assert!(
                png == interpreted.render_animated(&mut preview_gpu)?,
                "{time} {slicing}"
            );
            let counters = work(old_aot, gpu.scene_draw_stats());
            assert_eq!(counters, work(old_preview, preview_gpu.scene_draw_stats()));
            Ok((xrack_assets::decode_png(&png)?, counters))
        };
    let region =
        |image: &xrack_assets::Raster, x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
            let pixels = image.rgba.as_chunks::<4>().0;
            y.flat_map(|row| {
                pixels[row * 600 + x.start..row * 600 + x.end]
                    .iter()
                    .copied()
            })
            .collect::<Vec<_>>()
        };
    let mirror = |image: &xrack_assets::Raster| region(image, 382..471, 113..196);
    let wall = |image: &xrack_assets::Raster| region(image, 225..350, 165..276);

    let (unlit, initial) = render(0.65, false, false, false, "none")?;
    assert_eq!(initial, [0, 0, 6, 1]);
    let (lit, with_shadows) = render(0.65, true, false, false, "none")?;
    assert_eq!(with_shadows, [1, 0, 0, 0]);
    let darkened = wall(&unlit)
        .iter()
        .zip(wall(&lit))
        .filter(|(before, after)| before[0] > after[0].saturating_add(20))
        .count();
    assert!(
        darkened > 150,
        "particle shadow darkened {darkened} wall pixels"
    );
    let (moving, updated) = render(1.2, true, false, false, "none")?;
    assert_eq!(updated, [1, 0, 0, 0]);
    assert!(wall(&moving) != wall(&lit));
    assert_eq!(render(1.2, true, false, false, "none")?.1, [0, 0, 0, 0]);

    let (near, reflected) = render(0.65, false, true, true, "none")?;
    assert_eq!(
        reflected,
        [0, 1, 6, 1],
        "six faces share one instance stream"
    );
    assert!(
        mirror(&near) != mirror(&unlit),
        "the particle appears in the mirror"
    );
    let (far, moved_reflection) = render(1.6, false, true, true, "none")?;
    assert_eq!(moved_reflection, [0, 1, 6, 1]);
    assert!(mirror(&near) != mirror(&far));

    // The second face onward sees a newer app time. Publish all six faces
    // from the same first sample, then converge to the newer snapshot.
    for step in 0..24 {
        let time = if step == 0 { 0.65 } else { 1.6 };
        let (frame, counters) = render(time, false, true, true, "individual-faces")?;
        let slice = step % 12;
        let capture = u64::from(slice < 6);
        assert_eq!(
            counters,
            [0, capture, capture, u64::from(slice == 11)],
            "{step}"
        );
        let target = if (11..23).contains(&step) {
            &near
        } else {
            &far
        };
        assert!(
            mirror(&frame) == mirror(target),
            "incoherent particle reflection at step {step}"
        );
    }
    assert_eq!(
        render(1.6, false, true, true, "individual-faces")?.1,
        [0, 0, 0, 0]
    );

    // Keep transform, time, and emitters fixed while changing capacity.
    // Both the shadow atlas and the reflection cubemap must be regenerated.
    let mut app = weak.upgrade().ok_or("missing particle lighting demo")?;
    app.set_population(3);
    dynamic.set("population", 3_i64.into())?;
    for (view_limit, emitter_limit, budget) in [
        (2_i64, 4096_i64, 2_u64),
        (1, 4096, 1),
        (0, 4096, 0),
        (8192, 2, 2),
        (8192, 1, 1),
        (8192, 0, 0),
    ] {
        app.set_particle_limit(view_limit);
        app.set_emitter_limit(emitter_limit);
        dynamic.set("particle-limit", view_limit.into())?;
        dynamic.set("emitter-limit", emitter_limit.into())?;
        let (_, counters) = render(0.65, true, true, true, "none")?;
        assert_eq!(
            counters,
            [2 * u64::from(budget > 0), budget, 6, 1],
            "budget {budget}"
        );
        assert_eq!(render(0.65, true, true, true, "none")?.1, [0, 0, 0, 0]);
    }
    Ok(())
}
