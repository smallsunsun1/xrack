use crate::*;

#[test]
fn screen_sky_scales_radiance_work_independently_from_ibl() -> TestResult {
    use program_sky_ui::ProgramSkyDemo;
    const SOURCE: &str = "examples/puzzle3d/program_sky.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("ProgramSkyDemo")?;
    let generated = ProgramSkyDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing sky shader demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "raster sky backend mismatch"
        );
        let frame = xrack_assets::decode_png(png)?;
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.procedural_sky_generations,
                stats.screen_sky_dispatches,
                stats.screen_sky_texels,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        assert_eq!(frame.size, [480, 328]);
        Ok((
            frame.rgba.as_chunks::<4>().0[..480 * 232].to_vec(),
            work(&gpu),
        ))
    };
    let surfaces = |image: &[[u8; 4]]| [153, 327].map(|x| image[480 * 116 + x]);
    app.set_light_sky(false);
    dynamic.set("light-sky", Value::Bool(false))?;
    let pixels = 480 * 232;
    let mut samples = 0;
    let mut views = Vec::new();
    for (mode, divided) in [(1, pixels), (2, pixels / 4), (3, pixels / 16)] {
        app.set_sky_mode(mode);
        dynamic.set("sky-mode", Value::Int(mode))?;
        let (image, work) = draw()?;
        samples += divided;
        assert_eq!(work, [0, mode as u64, samples]);
        assert_ne!(image[480 * 20 + 10], image[480 * 210 + 10]);
        views.push(image);
    }
    assert_ne!(views[0], views[2]);
    assert_eq!(surfaces(&views[0]), surfaces(&views[2]));
    app.set_sky_blur(0.7);
    dynamic.set("sky-blur", Value::Float(0.7))?;
    let (same, work) = draw()?;
    assert_eq!(same, views[2]);
    assert_eq!(work, [0, 3, samples]);
    app.set_samples(63);
    dynamic.set("samples", Value::Int(63))?;
    assert_eq!(draw()?.1, [0, 3, samples]);

    app.set_light_sky(true);
    dynamic.set("light-sky", Value::Bool(true))?;
    let (lit, work) = draw()?;
    assert_eq!(work, [1, 3, samples], "enabling IBL reuses screen radiance");
    assert_ne!(surfaces(&lit), surfaces(&same));
    app.set_sky_mode(1);
    dynamic.set("sky-mode", Value::Int(1))?;
    let (sharp, work) = draw()?;
    samples += pixels;
    assert_eq!(
        work,
        [1, 4, samples],
        "background scale is outside the IBL key"
    );
    assert_eq!(surfaces(&sharp), surfaces(&lit));
    app.set_view_yaw(6.0);
    dynamic.set("view-yaw", Value::Float(6.0))?;
    let (turned, work) = draw()?;
    samples += pixels;
    assert_eq!(work, [1, 5, samples]);
    assert_ne!(turned, sharp);
    app.set_show_sky(false);
    dynamic.set("show-sky", Value::Bool(false))?;
    let (hidden, work) = draw()?;
    assert_eq!(work, [1, 5, samples]);
    assert_ne!(hidden[480 * 20 + 10], turned[480 * 20 + 10]);
    Ok(())
}

#[test]
fn oriented_sprites_and_models_share_world_alignment_in_both_backends() -> TestResult {
    use sprite_particles_ui::ParticleOrientationDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Point3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/sprite_particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleOrientationDemo")?;
    let app = ParticleOrientationDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing orientation demo")?;
    app.set_textured(false);
    app.set_show_target(false);
    app.set_target(Point3D::new(3.0, 0.0, 0.0));
    let mut frame = |app: &mut ParticleOrientationDemo, time: f64| -> TestResult<_> {
        app.set_time(time);
        for (name, value) in [
            ("time", Value::Float(time)),
            ("yaw", Value::Float(app.get_yaw())),
            ("turn", Value::Float(app.get_turn())),
            ("billboard", Value::Bool(app.get_billboard())),
            ("comparison", Value::Bool(app.get_comparison())),
            ("textured", Value::Bool(app.get_textured())),
            ("models", Value::Bool(app.get_models())),
            ("show-target", Value::Bool(app.get_show_target())),
            ("alignment", Value::String(app.get_alignment())),
            ("target", Value::Point3D(app.get_target())),
            ("velocity", Value::Vector3D(app.get_velocity())),
            ("gravity", Value::Vector3D(app.get_gravity())),
            ("force", Value::Bool(app.get_force())),
            ("transparency", Value::String(app.get_transparency())),
        ] {
            dynamic.set(name, value)?;
        }
        let latest = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(gpu.scene_draw_stats(), other.scene_draw_stats());
        Ok((
            xrack_assets::decode_png(&png)?,
            latest,
            gpu.scene_draw_stats(),
        ))
    };
    let count = |image: &xrack_assets::Raster, range: std::ops::Range<usize>| {
        image.rgba[..624 * 300 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(index, pixel)| {
                range.contains(&(index % 624)) && pixel[0] > 140 && pixel[1] < 140 && pixel[2] > 100
            })
            .count()
    };
    let right = |image: &xrack_assets::Raster| count(image, 252..624);
    let all = |image: &xrack_assets::Raster| count(image, 0..624);

    app.set_billboard(true);
    let facing = frame(&mut app, 0.0)?.0;
    assert!(right(&facing) > 500);
    app.set_billboard(false);
    let (edge, before, after) = frame(&mut app, 0.0)?;
    assert_eq!(right(&edge), 0);
    assert_eq!(count(&edge, 0..252), count(&facing, 0..252));
    assert_eq!(after.particle_draws - before.particle_draws, 1);
    assert_eq!(after.particle_instances - before.particle_instances, 2);
    app.set_alignment("none".into());
    assert_eq!(right(&frame(&mut app, 0.0)?.0), right(&facing));
    app.set_turn(90.0);
    assert_eq!(right(&frame(&mut app, 0.0)?.0), 0);
    app.set_turn(0.0);
    app.set_alignment("target".into());
    app.set_target(Point3D::default());
    assert_eq!(right(&frame(&mut app, 0.0)?.0), right(&facing));

    app.set_comparison(false);
    app.set_alignment("start-velocity".into());
    assert_eq!(all(&frame(&mut app, 0.0)?.0), 0);
    app.set_gravity(Vector3D::new(0.0, 0.0, -8.0));
    assert_eq!(
        all(&frame(&mut app, 0.4)?.0),
        0,
        "gravity changes motion without changing birth alignment"
    );
    app.set_yaw(90.0);
    assert!(all(&frame(&mut app, 0.4)?.0) > 500);

    app.set_yaw(0.0);
    app.set_gravity(Vector3D::default());
    app.set_alignment("target".into());
    app.set_target(Point3D::new(1.0, 0.0, 1.0));
    let angled = frame(&mut app, 0.0)?.0;
    let approaching = frame(&mut app, 0.5)?.0;
    assert!(all(&approaching) * 4 > all(&angled) * 5);
    assert_eq!(angled.rgba, frame(&mut app, 0.0)?.0.rgba);

    app.set_textured(true);
    for transparency in ["weighted", "linked-list"] {
        app.set_transparency(transparency.into());
        let (projected, _, loaded) = frame(&mut app, 0.0)?;
        let (front, _, retained) = frame(&mut app, 0.5)?;
        assert_ne!(projected.rgba, front.rgba);
        assert_eq!(
            loaded.particle_texture_uploads,
            retained.particle_texture_uploads
        );
    }
    app.set_transparency("sorted".into());
    app.set_textured(false);
    app.set_models(true);
    app.set_target(Point3D::new(3.0, 0.0, 0.0));
    assert_eq!(all(&frame(&mut app, 0.0)?.0), 0);
    app.set_target(Point3D::new(0.0, 0.0, 3.0));
    let (front, before, model) = frame(&mut app, 0.0)?;
    assert!(all(&front) > 100);
    assert_eq!(
        model.particle_model_instances - before.particle_model_instances,
        1
    );

    for models in [false, true] {
        app.set_models(models);
        app.set_alignment("velocity".into());
        app.set_gravity(Vector3D::new(0.0, 0.0, 8.0));
        assert_eq!(all(&frame(&mut app, 0.0)?.0), 0);
        assert!(all(&frame(&mut app, 0.4)?.0) > 100);

        app.set_gravity(Vector3D::default());
        app.set_force(true);
        let born = frame(&mut app, 0.0)?.0;
        let moving = frame(&mut app, 0.4)?.0;
        assert!(all(&moving) > all(&born) + 100);
        assert_eq!(born.rgba, frame(&mut app, 0.0)?.0.rgba);
        app.set_alignment("start-velocity".into());
        assert_eq!(all(&frame(&mut app, 0.4)?.0), 0);
        app.set_force(false);
    }
    Ok(())
}

#[test]
fn raycast_reports_world_distance_and_respects_the_rotated_mesh() -> TestResult {
    use xrack_runtime::{
        Color,
        scene3d::{Ray3D, SceneObject, raycast},
    };

    let tint = Color(0xffff_ffff);
    let closed = SceneObject::cuboid("door", [0.5, 0.0, 0.0], [4.0, 1.0, 0.2], [0.0; 3], tint)
        .ok_or("valid closed door")?;
    let opened = SceneObject::cuboid(
        "door",
        [0.5, 0.0, 0.0],
        [4.0, 1.0, 0.2],
        [90.0, 0.0, 0.0],
        tint,
    )
    .ok_or("valid opened door")?;
    let ball = || SceneObject::sphere("orb", [0.0, 0.0, -2.0], 1.0, tint).ok_or("valid orb");
    let ray = Ray3D::new([0.0, 0.0, 3.0], [0.0, 0.0, -2.0]).ok_or("valid ray")?;
    let closed_room = [closed, ball()?];
    let hit = raycast(&closed_room, ray, 10.0).ok_or("closed door blocks the ray")?;
    assert_eq!(hit.object_id, "door");
    assert!((hit.distance - 2.9).abs() < 1e-5, "{hit:?}");
    assert!((hit.position[2] - 0.1).abs() < 1e-5, "{hit:?}");
    assert_eq!(hit.normal, [0.0, 0.0, 1.0]);

    let opened_room = [opened, ball()?];
    assert!(raycast(&opened_room, ray, 3.5).is_none());
    let hit = raycast(&opened_room, ray, 10.0).ok_or("open door exposes the sphere")?;
    assert_eq!(hit.object_id, "orb");
    assert!((hit.distance - 4.0).abs() < 1e-5, "{hit:?}");
    assert!(hit.normal[2] > 0.99, "{hit:?}");

    let corner = Ray3D::new([0.85, 0.85, 3.0], [0.0, 0.0, -1.0]).ok_or("valid ray")?;
    assert!(raycast(&opened_room, corner, 10.0).is_none());
    Ok(())
}

#[test]
fn imported_material_maps_reuse_uv_transforms_in_both_backends() -> TestResult {
    use material_map_reuse_ui::MaterialMapReuse;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/material_map_reuse.xr";
    const ASSET: &str = "examples/puzzle3d/models/material-map-reuse.gltf";
    let loaded = xrack_scene_import::load_mesh_file(ASSET, Default::default())?.asset;
    let finish = loaded.material("Stripe finish", "");
    let roles = [
        "base-color-map",
        "metallic-roughness-map",
        "emissive-map",
        "clearcoat-map",
    ];
    assert_eq!(finish.map_names().snapshot(), roles);
    assert!(!finish.map("roughness-map").is_valid());
    assert!(loaded.material("missing", "").map_names().is_empty());
    let base = finish.map("base-color-map");
    assert_eq!(finish.base_color_map, base);
    assert_eq!(base.rgba(), loaded.texture("Stripe atlas").rgba());
    assert_ne!(base, loaded.texture("Stripe atlas"));
    assert_eq!(base.wrap_u(), "clamp");
    assert_eq!(base.min_filter(), "nearest");
    assert_eq!(base.mag_filter(), "nearest");
    assert_eq!(base.mip_filter(), "none");
    assert_eq!(base.uv_set(), 0);
    assert_eq!(
        base.uv_transform().coefficients(),
        [0.25, 0.0, 0.0, 1.0, 0.75, 0.0]
    );
    let emission = finish.map("emissive-map");
    assert_eq!(emission.uv_set(), 1);
    assert_eq!(emission.mag_filter(), "linear");
    assert_eq!(
        emission.uv_transform().coefficients(),
        [0.5, 0.0, 0.0, 0.5, 0.125, 0.25]
    );
    assert_eq!(finish.map("clearcoat-map").uv_set(), 1);

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("MaterialMapReuse")?;
    let generated = MaterialMapReuse::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing material map demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut render = |stage: &str| -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut preview_gpu)?, "{stage}");
        let image = xrack_assets::decode_png(png)?;
        let pixels = image.rgba.as_chunks::<4>().0;
        let samples = [90, 296, 502].map(|x| pixels[117 * image.size[0] as usize + x]);
        let counts = |renderer: &Renderer| {
            [
                renderer.scene_mesh_uploads(),
                renderer.scene_draw_stats().scene_image_uploads,
            ]
        };
        assert_eq!(counts(&gpu), counts(&preview_gpu));
        Ok((samples, counts(&gpu)))
    };
    assert_eq!(app.get_roles(), roles);
    assert_eq!(
        dynamic.get("roles")?,
        roles.map(str::to_owned).to_vec().into()
    );
    assert_eq!(app.get_filter(), "nearest");
    assert_eq!(dynamic.get("filter")?, app.get_filter().into());
    assert_eq!(app.get_emission_uv(), 1);
    assert_eq!(dynamic.get("emission-uv")?, 1i64.into());
    assert_eq!(app.get_base_uv(), base.uv_transform());
    assert_eq!(dynamic.get("base-uv")?, base.uv_transform().into());
    assert_eq!(app.get_emission_transform(), emission.uv_transform());
    assert_eq!(
        dynamic.get("emission-transform")?,
        emission.uv_transform().into()
    );

    let (before, uploads) = render("imported and rebound maps")?;
    assert_eq!(before, [before[0]; 3], "{before:?}");
    assert!(before[0][2] > 220 && before[0][0] < 60, "{before:?}");
    app.set_override_uv(true);
    dynamic.set("override-uv", true.into())?;
    let (overridden, reused) = render("explicit offset replaces the inherited transform")?;
    assert_eq!(overridden[..2], before[..2]);
    assert!(
        overridden[2][0] > 220 && overridden[2][2] < 80,
        "{overridden:?}"
    );
    assert_eq!(reused, uploads, "UV edits keep the same mesh and image");

    app.set_external_asset(loaded.clone());
    dynamic.set("external-asset", loaded.into())?;
    assert_eq!(app.get_base_map(), base);
    assert_eq!(dynamic.get("emission")?, emission.into());
    assert_eq!(render("host asset")?.0, overridden);
    app.set_override_uv(false);
    dynamic.set("override-uv", false.into())?;
    assert_eq!(render("restore source mapping")?.0, before);
    Ok(())
}

#[test]
fn quaternion_orientations_match_scene_hierarchy_table_axes_and_picking() -> TestResult {
    use quaternion_scene_ui::QuaternionSceneDemo;
    use std::{
        f64::consts::PI,
        time::{Duration, Instant},
    };

    const NAME: &str = "examples/puzzle3d/quaternion_scene.xr";
    let source = std::fs::read_to_string(NAME)?;
    let document = xrack_compiler::parse(&source)
        .map_err(|diagnostics| format!("parse quaternion scene: {diagnostics:?}"))?;
    let raw_module = xrack_compiler::mlir::lower_module(&document, NAME)
        .map_err(|diagnostics| format!("lower quaternion scene: {diagnostics:?}"))?;
    let reference =
        xrack_interpreter::Program::from_module(&raw_module)?.create("QuaternionSceneDemo")?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("QuaternionSceneDemo")?;
    let generated = QuaternionSceneDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut images = Vec::new();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} != {b}");
    let mut uploads = 0;
    weak.upgrade()
        .ok_or("missing quaternion demo")?
        .set_progress(0.0);
    dynamic.set("progress", Value::Float(0.0))?;
    for (progress, [x, y]) in [(0.0, [1.0, 0.0]), (0.5, [0.0, 1.0]), (1.0, [-1.0, 0.0])] {
        let app = weak.upgrade().ok_or("missing quaternion demo")?;
        near(app.get_progress(), progress);
        assert_eq!(dynamic.get("progress")?, Value::Float(progress));
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image.as_slice(), interpreted.render(&mut preview_gpu)?);
        if progress == 0.0 {
            uploads = gpu.scene_mesh_uploads();
        } else {
            assert_eq!(gpu.scene_mesh_uploads(), uploads);
        }
        images.push(image);
        let center = app.get_center();
        near(center.x, x + 0.75);
        near(center.y, y);
        assert_eq!(dynamic.get("center")?, Value::Point3D(center));
        let direction = app.get_direction();
        near(direction.x, x);
        near(direction.y, y);
        assert_eq!(dynamic.get("direction")?, Value::Vector3D(direction));
        assert_eq!(
            dynamic.get("rotation")?,
            Value::Quaternion3D(app.get_rotation())
        );

        let source = app.get_source_first();
        assert!(source.valid);
        near(source.axis_x.x, -x);
        near(source.axis_x.y, -y);
        assert_eq!(dynamic.get("source-first")?, Value::Instance3D(source));
        let hit = app.get_hit();
        assert!(hit.valid);
        assert_eq!(hit.object_id, "arm");
        assert_eq!(dynamic.get("hit")?, Value::Hit3D(hit));

        let rotate = Point { x: 72.0, y: 294.0 };
        aot.click(rotate);
        interpreted.click(rotate);
    }
    near(
        weak.upgrade()
            .ok_or("missing quaternion demo")?
            .get_progress(),
        0.0,
    );
    assert_eq!(dynamic.get("progress")?, Value::Float(0.0));
    assert!(images.windows(2).all(|pair| pair[0] != pair[1]));

    let play = Point { x: 185.0, y: 294.0 };
    aot.click(play);
    interpreted.click(play);
    let start = Instant::now();
    let mut previous = None;
    for (millis, seconds) in [
        (0, 0.0_f64),
        (250, 0.25),
        (500, 0.5),
        (1000, 1.0),
        (1500, 1.5),
        (2000, 2.0),
        (2250, 2.0),
    ] {
        let now = start + Duration::from_millis(millis);
        aot.advance_at(&mut gpu, now);
        interpreted.advance_at(&mut preview_gpu, now);

        let app = weak.upgrade().ok_or("missing quaternion demo")?;
        let track = app.get_track();
        assert!(track.valid());
        assert_eq!((track.count(), track.duration()), (3, 2.0));
        assert_eq!(dynamic.get("track")?, Value::RotationTrack3D(track));
        let camera_track = app.get_camera_track();
        assert_eq!((camera_track.count(), camera_track.duration()), (2, 2.0));
        assert_eq!(
            dynamic.get("camera-track")?,
            Value::RotationTrack3D(camera_track)
        );
        assert_eq!(dynamic.get("camera-track")?, reference.get("camera-track")?);
        reference.set("progress", Value::Float(seconds))?;
        assert_eq!(dynamic.get("track")?, reference.get("track")?);
        assert_eq!(dynamic.get("rotation")?, reference.get("rotation")?);
        assert_eq!(dynamic.get("hit")?, reference.get("hit")?);
        near(app.get_progress(), seconds);
        assert_eq!(dynamic.get("progress")?, Value::Float(seconds));
        assert_eq!(app.get_playing(), millis < 2000);
        assert_eq!(dynamic.get("playing")?, Value::Bool(app.get_playing()));
        let angle = (1.0 - (seconds - 1.0).abs()) * PI;
        let center = app.get_center();
        near(center.x, angle.cos() + 0.75);
        near(center.y, angle.sin());
        assert_eq!(dynamic.get("center")?, Value::Point3D(center));
        assert_eq!(app.get_hit().object_id, "arm");
        assert_eq!(dynamic.get("hit")?, Value::Hit3D(app.get_hit()));

        let frame = aot.draw_prepared(&mut gpu)?.to_vec();
        assert_eq!(&frame, interpreted.draw_prepared(&mut preview_gpu)?);
        assert_eq!(gpu.scene_mesh_uploads(), uploads);
        if let Some(previous) = previous {
            assert_eq!(frame == previous, millis > 2000);
        }
        previous = Some(frame);
    }
    assert!(aot.next_frame_delay().is_none());
    assert!(interpreted.next_frame_delay().is_none());

    let mut app = weak.upgrade().ok_or("missing quaternion demo")?;
    let first = app.get_track();
    let target = xrack_runtime::Quaternion3D::new(0.0, 0.0, 1.0, 1.0);
    app.set_target(target);
    dynamic.set("target", target.into())?;
    reference.set("target", target.into())?;
    assert_ne!(app.get_track(), first);
    assert_eq!(app.get_track().sample(1.0), target);
    assert_eq!(
        dynamic.get("track")?,
        Value::RotationTrack3D(app.get_track())
    );
    assert_eq!(dynamic.get("track")?, reference.get("track")?);
    Ok(())
}

#[test]
fn anisotropic_material_rotates_highlights_and_imports_direction_maps_in_both_backends()
-> TestResult {
    use material_anisotropy_ui::MaterialAnisotropyDemo;

    const NAME: &str = "examples/puzzle3d/material_anisotropy.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialAnisotropyDemo")?;
    let generated = MaterialAnisotropyDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    #[derive(Clone, Copy, Debug)]
    struct State {
        strength: f64,
        rotation: f64,
        mapped: bool,
        imported: bool,
        inherit: bool,
        sphere: bool,
        probe: bool,
        coat: bool,
        ao: bool,
        yaw: f64,
    }
    struct Frame {
        raster: xrack_assets::Raster,
        meshes: u64,
        mip_levels: u64,
        environment: u64,
        ao_evaluations: u64,
    }
    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing anisotropic material demo")?;
        app.set_strength(state.strength);
        app.set_rotation(state.rotation);
        app.set_mapped(state.mapped);
        app.set_imported(state.imported);
        app.set_inherit(state.inherit);
        app.set_sphere(state.sphere);
        app.set_probe(state.probe);
        app.set_coat(state.coat);
        app.set_ao(state.ao);
        app.set_yaw(state.yaw);
        for (name, value) in [
            ("strength", Value::Float(state.strength)),
            ("rotation", Value::Float(state.rotation)),
            ("mapped", Value::Bool(state.mapped)),
            ("imported", Value::Bool(state.imported)),
            ("inherit", Value::Bool(state.inherit)),
            ("sphere", Value::Bool(state.sphere)),
            ("probe", Value::Bool(state.probe)),
            ("coat", Value::Bool(state.coat)),
            ("ao", Value::Bool(state.ao)),
            ("yaw", Value::Float(state.yaw)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "different brushed material output for {state:?}"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        let after = gpu.scene_draw_stats();
        Ok(Frame {
            raster,
            meshes: gpu.scene_mesh_uploads(),
            mip_levels: after.material_mip_levels_uploaded,
            environment: gpu.scene_environment_uploads(),
            ao_evaluations: after.occlusion_evaluations - before.occlusion_evaluations,
        })
    };
    let pixel = |frame: &Frame, x: usize, y: usize| {
        let offset = 4 * (y * 600 + x);
        std::array::from_fn::<_, 4, _>(|channel| frame.raster.rgba[offset + channel])
    };
    let initial = State {
        strength: 0.85,
        rotation: 0.0,
        mapped: false,
        imported: false,
        inherit: false,
        sphere: false,
        probe: false,
        coat: false,
        ao: false,
        yaw: 0.0,
    };
    let horizontal = render(initial)?;
    let vertical = render(State {
        rotation: 90.0,
        ..initial
    })?;
    assert!(pixel(&horizontal, 300, 120)[0].saturating_sub(pixel(&vertical, 300, 120)[0]) > 30);
    assert_eq!(horizontal.meshes, vertical.meshes);

    let authored = State {
        imported: true,
        mapped: true,
        ..initial
    };
    let direction_map = render(authored)?;
    let inherited = render(State {
        inherit: true,
        ..authored
    })?;
    for (x, y) in [(220, 110), (380, 110), (220, 212), (380, 212)] {
        for (authored, imported) in pixel(&direction_map, x, y)
            .into_iter()
            .zip(pixel(&inherited, x, y))
        {
            assert!(
                authored.abs_diff(imported) <= 1,
                "material and glTF at {x},{y}"
            );
        }
    }
    let isotropic = render(State {
        strength: 0.0,
        ..authored
    })?;
    let top = [220, 380].map(|x| pixel(&direction_map, x, 110)[0]);
    let bottom = [220, 380].map(|x| pixel(&direction_map, x, 212)[0]);
    assert!(top[0].saturating_sub(top[1]) > 30, "{top:?}");
    assert_eq!(bottom, [220, 380].map(|x| pixel(&isotropic, x, 212)[0]));
    assert_eq!(direction_map.meshes, inherited.meshes);

    let combined = State {
        ao: true,
        coat: true,
        ..authored
    };
    let first = render(combined)?;
    let rotated = render(State {
        rotation: 90.0,
        ..combined
    })?;
    assert!(first.ao_evaluations > 0);
    assert_eq!(rotated.ao_evaluations, 0);
    assert!(pixel(&first, 220, 110)[0].abs_diff(pixel(&rotated, 220, 110)[0]) > 25);
    assert_eq!(first.meshes, rotated.meshes);
    assert_eq!(first.mip_levels, rotated.mip_levels);

    let probe = State {
        sphere: true,
        probe: true,
        ..initial
    };
    let before = render(probe)?;
    let after = render(State {
        rotation: 90.0,
        ..probe
    })?;
    let distinct = (70..250)
        .flat_map(|y| (160..440).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            pixel(&before, x, y)
                .into_iter()
                .zip(pixel(&after, x, y))
                .any(|(a, b)| a.abs_diff(b) > 4)
        })
        .count();
    assert!(
        distinct > 500,
        "{distinct} pixels changed in the light probe"
    );
    assert_eq!(before.environment, after.environment);
    assert_eq!(before.meshes, after.meshes);
    Ok(())
}

#[test]
fn subtree_lod_lights_follow_each_view_and_reuse_gpu_buffers() -> TestResult {
    use subtree_lod_lights_ui::SubtreeLodLightingDemo;
    use xrack_runtime::scene3d::viewport_lighting;

    const NAME: &str = "examples/puzzle3d/subtree_lod_lights.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SubtreeLodLightingDemo")?;
    let generated = SubtreeLodLightingDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy, Debug)]
    struct Options {
        imported: bool,
        enabled: bool,
        z: f64,
        fade: f64,
    }
    let mut render = |options: Options| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing scene light demo")?;
        app.set_imported(options.imported);
        app.set_group_enabled(options.enabled);
        app.set_camera_z(options.z);
        app.set_fade(options.fade);
        for (name, value) in [
            ("imported", Value::Bool(options.imported)),
            ("group-enabled", Value::Bool(options.enabled)),
            ("camera-z", Value::Float(options.z)),
            ("fade", Value::Float(options.fade)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreted.render(&mut preview_gpu)?,
            "{options:?}"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [420, 215]);
        let rgb = [105, 315].map(|x| {
            let offset = (80 * 420 + x) * 4;
            [
                raster.rgba[offset],
                raster.rgba[offset + 1],
                raster.rgba[offset + 2],
            ]
        });
        let (viewport, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            viewport.properties.get("model")
        else {
            return Err("missing composed scene".into());
        };
        assert_eq!(
            model.objects().len(),
            1,
            "only the common receiver is geometry"
        );
        let (offline, _, _) = viewport_lighting(viewport, Some(model), 1);
        let offline = offline.ok_or("missing offline light list")?;
        // The primary LOD has six three-light rigs or sixteen warm lamps.
        // With the switch disabled the far branch also supplies its cool fill.
        let primary = if options.imported { 18 } else { 16 };
        assert_eq!(offline.len(), primary + usize::from(!options.enabled));
        assert!(offline[0].radiance[0] > offline[0].radiance[2]);
        assert!(offline.iter().all(|light| light.node_rank > 1));
        let stats = [gpu.scene_draw_stats(), preview_gpu.scene_draw_stats()];
        Ok((rgb, stats))
    };
    let warm = |rgb: [u8; 3]| rgb[0] > rgb[2].saturating_add(30);
    let cool = |rgb: [u8; 3]| rgb[2] > rgb[0].saturating_add(30);
    let options = Options {
        imported: false,
        enabled: true,
        z: 4.0,
        fade: 0.0,
    };

    for imported in [false, true] {
        let initial = Options {
            imported,
            ..options
        };
        let (split, original) = render(initial)?;
        assert!(warm(split[0]) && cool(split[1]), "{initial:?}: {split:?}");
        let (repeat, cached) = render(initial)?;
        assert_eq!(repeat, split);
        for (before, after) in original.iter().zip(&cached) {
            assert!(after.viewport_cache_hits > before.viewport_cache_hits);
            assert_eq!(before.light_buffer_uploads, after.light_buffer_uploads);
        }
        let (far, far_stats) = render(Options { z: 12.0, ..initial })?;
        assert_eq!(far, [split[1]; 2]);
        for (before, after) in original.iter().zip(&far_stats) {
            assert_eq!(
                before.mesh_vertex_bytes_uploaded,
                after.mesh_vertex_bytes_uploaded
            );
            assert_eq!(before.light_buffer_uploads, after.light_buffer_uploads);
        }
        let (approach, _) = render(Options {
            z: 7.75,
            fade: 4.0,
            ..initial
        })?;
        assert_eq!(approach, split);
        let (crossed, _) = render(Options {
            z: 8.0,
            fade: 4.0,
            ..initial
        })?;
        assert_eq!(crossed, far);
        let (all, _) = render(Options {
            z: 12.0,
            enabled: false,
            ..initial
        })?;
        assert_eq!(all[0], all[1]);
        assert!(
            all[0][0] > split[1][0] && all[0][2] > split[0][2],
            "both branches should contribute beyond slot 16: {all:?} vs {split:?}"
        );
    }
    Ok(())
}

#[test]
fn subtree_lod_shares_per_view_choices_between_rendering_and_picking() -> TestResult {
    use std::sync::Arc;
    use subtree_lod_ui::SubtreeLodDemo;
    use xrack_runtime::scene3d::{ScenePreloadCursor, ScenePreloadStep};

    const NAME: &str = "examples/puzzle3d/subtree_lod.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SubtreeLodDemo")?;
    let generated = SubtreeLodDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy, Debug)]
    struct Options {
        z: f64,
        group_z: f64,
        fade: f64,
        enabled: bool,
    }
    let mut render = |options: Options| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing scene detail demo")?;
        app.set_camera_z(options.z);
        app.set_group_z(options.group_z);
        app.set_fade(options.fade);
        app.set_group_enabled(options.enabled);
        for (name, value) in [
            ("camera-z", Value::Float(options.z)),
            ("group-z", Value::Float(options.group_z)),
            ("fade", Value::Float(options.fade)),
            ("group-enabled", Value::Bool(options.enabled)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreted.render(&mut preview_gpu)?,
            "{options:?}"
        );
        let names = [
            app.get_left_object(),
            app.get_right_object(),
            app.get_world_object(),
        ];
        for (name, value) in ["left-object", "right-object", "world-object"]
            .into_iter()
            .zip(&names)
        {
            assert_eq!(dynamic.get(name)?, Value::String(value.clone()));
        }
        let hit = app.get_left_hit();
        assert_eq!(dynamic.get("left-hit")?, Value::Hit3D(hit.clone()));
        let (viewport, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            viewport.properties.get("model")
        else {
            return Err("missing composed scene".into());
        };
        let mut preload = ScenePreloadCursor::default();
        let mut budget = 4;
        let mut count = 0;
        for _ in 0..16 {
            match preload.advance(model, &mut budget) {
                Some(ScenePreloadStep::Mesh(_)) => count += 1,
                Some(ScenePreloadStep::Skipped) => (),
                Some(ScenePreloadStep::Deferred) => return Err("unexpected preload defer".into()),
                None => break,
            }
        }
        assert!(!preload.pending(model));
        assert_eq!(count, 6);
        let projections = [
            model.camera("right-camera", [220.0, 160.0]),
            model.camera("right-camera", [440.0, 320.0]),
        ];
        let first = model.geometry(&projections[0].ok_or("missing right camera")?);
        let second = model.geometry(&projections[1].ok_or("missing resized camera")?);
        assert!(Arc::ptr_eq(&first, &second));
        let objects: Vec<_> = first.iter().map(|object| object.id.clone()).collect();
        if options.enabled {
            let face = |side| {
                SceneCamera::reflection_face([0.0, 0.0, 12.0], side, 1).ok_or("missing cube face")
            };
            let first_face = model.geometry(&face(0)?);
            let last_face = model.geometry(&face(5)?);
            assert!(
                Arc::ptr_eq(&first_face, &last_face),
                "cube faces reuse one subtree choice"
            );
            assert!(first_face.iter().any(|object| object.id == "far-core"));
            assert!(
                first_face
                    .iter()
                    .all(|object| !object.id.starts_with("near-"))
            );
            assert!(objects.iter().any(|id| id == "far-core"));
            assert!(objects.iter().any(|id| id == "far-marker"));
            assert!(objects.iter().all(|id| !id.starts_with("near-")));
        } else {
            assert_eq!(objects.iter().filter(|id| id.ends_with("-core")).count(), 2);
        }
        let stats = [gpu.scene_draw_stats(), preview_gpu.scene_draw_stats()];
        Ok((xrack_assets::decode_png(&png)?, names, hit, stats))
    };

    let base = Options {
        z: 4.0,
        group_z: 0.0,
        fade: 0.0,
        enabled: true,
    };
    let (near, names, hit, stats) = render(base)?;
    assert_eq!(near.size, [440, 234]);
    assert_eq!(
        names.map(|name| name.to_string()),
        ["near-core", "far-core", "near-core"]
    );
    assert_eq!(hit.row_index, 3);
    let (_, _, _, repeated) = render(base)?;
    for (original, cached) in stats.iter().zip(&repeated) {
        assert!(cached.viewport_cache_hits > original.viewport_cache_hits);
        assert_eq!(cached.color_draws, original.color_draws);
    }
    let (_, names, hit, far_stats) = render(Options { z: 12.0, ..base })?;
    assert_eq!(
        names.map(|name| name.to_string()),
        ["far-core", "far-core", "near-core"]
    );
    assert_eq!(hit.row_index, 7);
    for (before, after) in stats.iter().zip(&far_stats) {
        assert_eq!(
            before.mesh_vertex_bytes_uploaded,
            after.mesh_vertex_bytes_uploaded
        );
    }
    let (_, names, hit, _) = render(Options { z: 17.0, ..base })?;
    assert_eq!(names[0].as_str(), "");
    assert!(!hit.valid);
    let (_, names, _, _) = render(Options {
        z: 9.0,
        group_z: 2.0,
        ..base
    })?;
    assert_eq!(names[0].as_str(), "near-core");

    let (fade, names, _, _) = render(Options {
        z: 8.0,
        fade: 4.0,
        ..base
    })?;
    assert_eq!(names[0].as_str(), "far-core");
    let mut red = 0;
    let mut blue = 0;
    for y in 72..88 {
        for x in 102..118 {
            let offset = (y * 440 + x) * 4;
            let pixel = &fade.rgba[offset..offset + 4];
            red += usize::from(pixel[0] > 190 && pixel[2] < 135);
            blue += usize::from(pixel[2] > 190 && pixel[0] < 135);
        }
    }
    assert!(
        red > 80 && blue > 80,
        "fade coverage: red={red}, blue={blue}"
    );
    render(Options {
        enabled: false,
        ..base
    })?;
    Ok(())
}

#[test]
fn axis_grid_uses_local_transforms_and_reuses_gpu_geometry() -> TestResult {
    use axis_grid_ui::AxisGridDemo;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/axis_grid.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AxisGridDemo")?;
    let generated = AxisGridDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut interpreter_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy, Debug)]
    struct State {
        axes: bool,
        planes: [bool; 3],
        x: f64,
        yaw: f64,
        tint: Color,
        opacity: f64,
    }
    let mut render = |state: State| -> TestResult<_> {
        let [xy, xz, yz] = state.planes;
        let mut app = weak.upgrade().ok_or("missing axis grid demo")?;
        app.set_axes(state.axes);
        app.set_xy(xy);
        app.set_xz(xz);
        app.set_yz(yz);
        app.set_guide_x(state.x);
        app.set_guide_yaw(state.yaw);
        app.set_grid_tint(state.tint);
        app.set_grid_opacity(state.opacity);
        for (name, value) in [
            ("axes", Value::Bool(state.axes)),
            ("xy", Value::Bool(xy)),
            ("xz", Value::Bool(xz)),
            ("yz", Value::Bool(yz)),
            ("guide-x", Value::Float(state.x)),
            ("guide-yaw", Value::Float(state.yaw)),
            ("grid-tint", Value::Color(state.tint)),
            ("grid-opacity", Value::Float(state.opacity)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreted.render(&mut interpreter_gpu)?,
            "{state:?}"
        );
        let marker = app.get_marker_position();
        assert!((marker.x - state.x).abs() < 1e-6, "{marker:?}");
        assert_eq!(dynamic.get("marker-position")?, Value::Point3D(marker));
        assert_eq!(app.get_marker_hit().as_str(), "marker");
        assert_eq!(
            dynamic.get("marker-hit")?,
            Value::String(app.get_marker_hit())
        );
        let has_guide = state.axes || state.planes.into_iter().any(|enabled| enabled);
        assert_eq!(
            app.get_guide_status().as_str(),
            if has_guide { "ready" } else { "empty" }
        );
        assert_eq!(
            dynamic.get("guide-status")?,
            Value::String(app.get_guide_status())
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [480, 384]);
        let viewport = raster.rgba[..480 * 300 * 4].to_vec();
        let stats = [gpu.scene_draw_stats(), interpreter_gpu.scene_draw_stats()];
        Ok((viewport, stats))
    };
    let initial = State {
        axes: true,
        planes: [false, true, false],
        x: 0.0,
        yaw: 0.0,
        tint: Color(0xccccccff),
        opacity: 0.5,
    };
    let (floor, before) = render(initial)?;
    let (steady, retained) = render(initial)?;
    assert_eq!(floor, steady);
    for (before, after) in before.iter().zip(&retained) {
        assert!(after.viewport_cache_hits > before.viewport_cache_hits);
        assert_eq!(after.color_draws, before.color_draws);
    }
    let (moved, moved_stats) = render(State {
        x: 0.75,
        yaw: 24.0,
        ..initial
    })?;
    let (styled, styled_stats) = render(State {
        x: 0.75,
        yaw: 24.0,
        tint: Color(0x53e5caff),
        opacity: 0.72,
        ..initial
    })?;
    assert_ne!(floor, moved);
    assert_ne!(moved, styled);
    for ((before, moved), styled) in before.iter().zip(&moved_stats).zip(&styled_stats) {
        assert_eq!(
            moved.mesh_vertex_bytes_uploaded,
            before.mesh_vertex_bytes_uploaded
        );
        assert_eq!(
            styled.mesh_vertex_bytes_uploaded,
            before.mesh_vertex_bytes_uploaded
        );
        assert_eq!(
            styled.mesh_index_bytes_uploaded,
            before.mesh_index_bytes_uploaded
        );
    }

    let (off, _) = render(State {
        axes: false,
        planes: [false; 3],
        ..initial
    })?;
    let (axes, _) = render(State {
        planes: [false; 3],
        ..initial
    })?;
    for axis in 0..3 {
        let lines = axes
            .chunks_exact(4)
            .zip(off.chunks_exact(4))
            .filter(|(a, b)| {
                a != b
                    && a[axis] > 90
                    && [0, 1, 2]
                        .into_iter()
                        .filter(|&other| other != axis)
                        .all(|other| a[axis] > a[other].saturating_add(22))
            })
            .count();
        assert!(lines >= 10, "only {lines} pixels for axis {axis}");
    }
    let mut planes = Vec::new();
    for plane in 0..3 {
        let mask = std::array::from_fn(|index| index == plane);
        let (single, _) = render(State {
            axes: false,
            planes: mask,
            ..initial
        })?;
        assert_ne!(single, off);
        assert!(!planes.contains(&single));
        planes.push(single);
    }
    let (all, _) = render(State {
        axes: false,
        planes: [true; 3],
        ..initial
    })?;
    assert!(!planes.contains(&all));
    Ok(())
}

#[test]
fn authored_topology_updates_draw_ranges_and_queries_in_both_backends() -> TestResult {
    use authored_topology_ui::AuthoredTopologyDemo;
    use xrack_runtime::scene3d::MeshTopology;

    const SOURCE: &str = "examples/puzzle3d/authored_topology.xr";
    let prepared = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("AuthoredTopologyDemo")?;
    let app = AuthoredTopologyDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing topology demo")?;
    let mesh = |scene: &PreviewScene| -> TestResult<Option<Mesh3D>> {
        let (view, _) = inspect(scene)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(world)) = view.properties.get("model")
        else {
            return Err("missing authored scene".into());
        };
        Ok(world
            .iter()
            .find(|object| object.id == "drawing")
            .map(|object| object.mesh.clone()))
    };
    let mut draw = |app: &AuthoredTopologyDemo, mode: &str| -> TestResult<_> {
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png == interpreted.render(&mut preview_gpu)?, "{mode}");
        let aot_mesh = mesh(&generated)?;
        assert_eq!(aot_mesh, mesh(&interpreted)?);
        assert_eq!(Value::Hit3D(app.get_picked()), dynamic.get("picked")?);
        let pixels = xrack_assets::decode_png(&png)?
            .rgba
            .chunks_exact(4)
            .filter(|pixel| pixel[1] > 200)
            .count();
        Ok((
            aot_mesh,
            pixels,
            gpu.scene_draw_stats().mesh_vertex_bytes_uploaded,
        ))
    };

    let (initial, outlines, uploaded) = draw(&app, "split loops")?;
    let Some(Mesh3D::Imported(initial)) = initial else {
        return Err("missing loop mesh".into());
    };
    assert!(outlines > 100 && !app.get_picked().valid);
    let first_mesh = Mesh3D::Imported(initial.clone());
    assert_eq!(
        first_mesh
            .parts()
            .iter()
            .map(|part| part.vertices.clone())
            .collect::<Vec<_>>(),
        [0..6, 6..12]
    );
    assert_eq!(
        first_mesh.vertices()[5].position,
        first_mesh.vertices()[0].position
    );
    assert_eq!(
        first_mesh.vertices()[11].position,
        first_mesh.vertices()[6].position
    );

    app.set_left_slot("renamed".into());
    dynamic.set("left-slot", Value::String("renamed".into()))?;
    let (renamed, same_outline, after) = draw(&app, "renamed slot")?;
    let Some(Mesh3D::Imported(renamed)) = renamed else {
        return Err("missing renamed mesh".into());
    };
    assert_eq!(same_outline, outlines);
    assert_eq!(after, uploaded);
    assert!(std::sync::Arc::ptr_eq(
        initial.vertex_streams(),
        renamed.vertex_streams()
    ));
    assert_eq!(
        Mesh3D::Imported(renamed).material_slots()[0]
            .name
            .as_deref(),
        Some("renamed")
    );

    for (name, split, topology, count, hit) in [
        ("points", true, MeshTopology::Points, 6, false),
        ("lines", false, MeshTopology::Lines, 6, false),
        ("line-strip", true, MeshTopology::Lines, 8, false),
        ("line-strip", false, MeshTopology::Lines, 10, false),
        ("triangle-strip", false, MeshTopology::Triangles, 12, true),
        ("triangle-fan", true, MeshTopology::Triangles, 6, true),
        ("triangles", true, MeshTopology::Triangles, 6, true),
        ("", true, MeshTopology::Triangles, 6, true),
    ] {
        app.set_topology(name.into());
        app.set_split(split);
        dynamic.set("topology", Value::String(name.into()))?;
        dynamic.set("split", Value::Bool(split))?;
        let (mesh, coverage, _) = draw(&app, name)?;
        let mesh = mesh.ok_or("mode should render")?;
        assert_eq!(mesh.vertices().len(), count, "{name}");
        assert!(
            mesh.parts().iter().all(|part| part.topology == topology),
            "{name}"
        );
        assert_eq!(app.get_picked().valid, hit, "{name}");
        assert!(coverage > 0, "{name}");
    }

    app.invoke_change_index(999);
    dynamic.invoke("change-index", &[Value::Int(999)])?;
    let (mesh, coverage, _) = draw(&app, "out of range")?;
    assert!(mesh.is_none() && coverage == 0);
    app.invoke_change_index(2);
    dynamic.invoke("change-index", &[Value::Int(2)])?;
    let (mesh, coverage, _) = draw(&app, "recovered triangle")?;
    assert!(mesh.is_some() && coverage > outlines && app.get_picked().valid);
    app.set_topology("invalid".into());
    dynamic.set("topology", Value::String("invalid".into()))?;
    let (mesh, coverage, _) = draw(&app, "unknown mode")?;
    assert!(mesh.is_none() && coverage == 0 && !app.get_picked().valid);
    Ok(())
}

#[test]
fn native_hierarchy_last_rank_does_not_wrap_into_unscoped_objects() -> TestResult {
    use scene3d_model_ui::{CameraRow, CullScene};
    use xrack_runtime::scene3d::MAX_SCENE_NODES;
    let mut rows = vec![
        CameraRow {
            visible: true,
            scale_x: 1.,
            scale_y: 1.,
            scale_z: 1.,
            ..Default::default()
        };
        MAX_SCENE_NODES + 1
    ];
    rows[0].id = "view".into();
    rows[0].z = 8.;
    rows[0].camera_kind = "perspective".into();
    rows[0].camera_near = 0.1;
    rows[0].camera_far = 40.;
    rows[0].camera_fov = 45.;
    rows[MAX_SCENE_NODES - 2].id = "parent".into();
    rows[MAX_SCENE_NODES - 1].parent = "parent".into();
    rows[MAX_SCENE_NODES - 1].id = "last".into();
    rows[MAX_SCENE_NODES - 1].mesh = "primitive:box".into();
    rows[MAX_SCENE_NODES - 1].color = xrack_runtime::Color(0xffffffff);
    rows[MAX_SCENE_NODES].id = "overflow".into();
    rows[MAX_SCENE_NODES].mesh = "primitive:sphere".into();
    let mut app = CullScene::new();
    app.bind_model_actors(VecModel::from(rows));
    let root = app.render_shared();
    let viewport = root.child_at(0).ok_or("viewport missing")?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = viewport.properties.get("model")
    else {
        return Err("missing model".into());
    };
    assert_eq!(scene.named_row("last"), Some((MAX_SCENE_NODES - 1) as i64));
    assert_eq!(scene.named_row("overflow"), None);
    assert_eq!(scene.objects().len(), 1);
    assert_eq!(scene.objects()[0].lighting_index(), u16::MAX);
    assert_eq!(scene.objects()[0].section_rank(), u16::MAX);
    Ok(())
}
