use crate::*;

#[test]
fn shared_scene_projection_preserves_row_reactivity_and_picking() -> TestResult {
    use scene3d_model_ui::{Actor3D, ProjectionReuseScene};
    use xrack_runtime::{Color, RecordList, RecordValue};

    const NAME: &str = "tests/scene3d/scene3d_model.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        NAME,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ProjectionReuseScene")?;
    let mut generated = ProjectionReuseScene::new();

    let actor = |id: String, x, y, z| Actor3D {
        id,
        mesh: "primitive:box".into(),
        x,
        y,
        z,
        scale_x: 0.6,
        scale_y: 0.6,
        scale_z: 0.6,
        color: Color(0x40c2e8ff),
        ..Default::default()
    };
    let record = |row: &Actor3D| {
        RecordValue::new(
            "Actor3D",
            [
                ("id", Value::String(row.id.clone())),
                ("mesh", Value::String(row.mesh.clone())),
                ("x", Value::Float(row.x)),
                ("y", Value::Float(row.y)),
                ("z", Value::Float(row.z)),
                ("scale-x", Value::Float(row.scale_x)),
                ("scale-y", Value::Float(row.scale_y)),
                ("scale-z", Value::Float(row.scale_z)),
                ("yaw", Value::Float(row.yaw)),
                ("pitch", Value::Float(row.pitch)),
                ("roll", Value::Float(row.roll)),
                ("color", Value::Color(row.color)),
                ("group", Value::String(row.group.clone())),
            ]
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect(),
        )
    };
    let mut actors = vec![
        actor("first".into(), 0.0, 0.0, 2.0),
        actor("second".into(), 0.0, 0.0, 0.0),
    ];
    for index in 0..512 {
        actors.push(actor(
            format!("box-{index}"),
            (index % 32) as f64 * 0.7 - 11.2,
            (index / 32) as f64 * 0.7 + 1.2,
            -2.0,
        ));
    }
    let record_rows = RecordList::new("Actor3D", actors.iter().map(record).collect());
    let aot_rows = VecModel::from(actors);
    generated.bind_model_actors(aot_rows.clone());
    interpreted.set("actors", Value::RecordList(record_rows.clone()))?;

    fn measured<T>(
        operation: impl FnOnce() -> TestResult<T>,
    ) -> TestResult<(T, xrack_runtime::update_profile::UpdateSample)> {
        let mut result = None;
        let profile = xrack_runtime::update_profile::measure(|| result = Some(operation()))
            .ok_or("missing update profile")?;
        Ok((result.ok_or("missing profiled result")??, profile))
    }
    fn shared_views(node: &Node) -> TestResult<std::sync::Arc<xrack_runtime::scene3d::SceneModel>> {
        let mut models =
            node.children
                .iter()
                .filter_map(|child| match child.properties.get("model") {
                    Some(xrack_runtime::PropertyRef::SceneObjects(model)) => Some(model),
                    _ => None,
                });
        let left = models.next().ok_or("missing left 3D model")?;
        let right = models.next().ok_or("missing right 3D model")?;
        assert!(std::sync::Arc::ptr_eq(left, right));
        Ok(left.clone())
    }

    let mut compare = |heading, picked: &str, source_row, builds| -> TestResult<_> {
        if generated.get_heading() != heading {
            generated.set_heading(heading);
            interpreted.set("heading", Value::Float(heading))?;
        }
        let ((aot, hit), aot_work) = measured(|| {
            let scene = shared_views(&generated.render())?;
            let hit = generated.get_hit();
            let rays = generated.get_ray_hits();
            assert_eq!(
                rays.first().map(|ray| ray.object_id.as_str()),
                Some(hit.object_id.as_str())
            );
            assert!(!generated.get_missing_camera().valid);
            Ok((scene, hit))
        })?;
        let ((dynamic, dynamic_hit), dynamic_work) = measured(|| {
            let tree = interpreted.try_render()?;
            let scene = shared_views(&tree)?;
            let hit = interpreted.get("hit")?;
            let Value::Hit3DList(rays) = interpreted.get("ray-hits")? else {
                return Err("incorrect interpreted ray result".into());
            };
            let Value::Hit3D(pointed) = &hit else {
                return Err("incorrect interpreted pick result".into());
            };
            assert_eq!(
                rays.row(0).map(|ray| ray.object_id.clone()),
                Some(pointed.object_id.clone())
            );
            let Value::ProjectedPoint3D(projection) = interpreted.get("missing-camera")? else {
                return Err("incorrect interpreted projection".into());
            };
            assert!(!projection.valid);
            Ok((scene, hit))
        })?;
        assert_eq!(hit.object_id, picked);
        assert_eq!(hit.row_index, source_row);
        assert_eq!(dynamic_hit, Value::Hit3D(hit));
        for work in [aot_work, dynamic_work] {
            assert_eq!(work.scene_projections_built, builds);
            assert!(work.scene_projection_cache_hits >= 3);
        }
        Ok([aot, dynamic])
    };

    let cold = compare(0.0, "first", 0, 1)?;
    let warm = compare(0.1, "first", 0, 0)?;
    for (before, after) in cold.iter().zip(&warm) {
        assert!(std::sync::Arc::ptr_eq(before, after));
    }
    let moved = actor("first".into(), 40.0, 0.0, 2.0);
    assert!(aot_rows.set_row(0, moved.clone()));
    assert!(record_rows.model().set_row(0, record(&moved)));
    compare(0.1, "second", 1, 1)?;
    assert!(aot_rows.move_row(1, 0));
    assert!(record_rows.model().move_row(1, 0));
    compare(0.1, "second", 0, 1)?;
    let removed = aot_rows.remove(0).ok_or("missing first row to remove")?;
    let removed_record = record_rows
        .model()
        .remove(0)
        .ok_or("missing interpreted row to remove")?;
    assert_eq!(removed.id, "second");
    assert_eq!(
        removed_record.field("id"),
        Some(&Value::String("second".into()))
    );
    assert!(aot_rows.insert(1, actor("replacement".into(), 0.0, 0.0, 0.0)));
    assert!(
        record_rows
            .model()
            .insert(1, record(&actor("replacement".into(), 0.0, 0.0, 0.0)))
    );
    compare(0.1, "replacement", 1, 1)?;
    eprintln!(
        "Both backends shared a single projection across two viewports and three queries (514 rows, zero warm rebuilds)"
    );
    Ok(())
}

#[test]
fn window_3d_layers_share_paint_and_pointer_order_in_both_backends() -> TestResult {
    use window_layers_ui::WindowLayersDemo;
    use xrack_runtime::{PointerButton, PointerEvent};

    const NAME: &str = "examples/puzzle3d/window_layers.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("WindowLayersDemo")?;
    let app = WindowLayersDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut aot_gpu = renderer()?;
    let mut interpreted_gpu = renderer()?;
    let mut app = weak.upgrade().ok_or("missing window layers demo")?;
    let point = Point { x: 112.0, y: 107.0 };
    let mouse = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let mut ui_hits = 0;
    let mut view_hits = 0;
    for msaa in [false, true] {
        app.set_msaa(msaa);
        dynamic.set("msaa", msaa.into())?;
        let mut overlap = Vec::new();
        for mode in ["underlay", "overlay", "underlay"] {
            app.set_mode(mode.into());
            dynamic.set("mode", Value::String(mode.into()))?;
            let before = [
                aot_gpu.scene_draw_stats(),
                interpreted_gpu.scene_draw_stats(),
            ];
            let png = aot.render(&mut aot_gpu)?;
            assert_eq!(png, interpreted.render(&mut interpreted_gpu)?);
            let raster = xrack_assets::decode_png(png)?;
            let offset = (107 * 384 + 112) * 4;
            overlap.push(raster.rgba[offset..offset + 4].to_vec());
            for (before, after) in before.into_iter().zip([
                aot_gpu.scene_draw_stats(),
                interpreted_gpu.scene_draw_stats(),
            ]) {
                assert_eq!(
                    after.viewport_inline_renders - before.viewport_inline_renders,
                    u64::from(!msaa)
                );
                assert_eq!(
                    after.viewport_texture_composites - before.viewport_texture_composites,
                    u64::from(msaa)
                );
            }
            for scene in [&mut aot, &mut interpreted] {
                scene.press_contact(mouse, point, false);
                scene.finish_contact(mouse, point, true, false);
            }
            ui_hits += i64::from(mode == "underlay");
            view_hits += i64::from(mode == "overlay");
            assert_eq!(app.get_ui_hits(), ui_hits);
            assert_eq!(app.get_view_hits(), view_hits);
            assert_eq!(dynamic.get("ui-hits")?, Value::Int(ui_hits));
            assert_eq!(dynamic.get("view-hits")?, Value::Int(view_hits));
        }
        assert_ne!(
            overlap[0], overlap[1],
            "mode changes the overlapping pixels"
        );
        assert_ne!(
            overlap[1], overlap[2],
            "switching back restores the 2D foreground"
        );
    }
    Ok(())
}

#[test]
fn lod_fade_preserves_opaque_coverage_and_picking_in_both_backends() -> TestResult {
    use lod_fade_ui::LodFadeDemo;

    const NAME: &str = "examples/puzzle3d/lod_fade.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("LodFadeDemo")?;
    let app = LodFadeDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut aot_gpu = renderer()?;
    let mut interpreted_gpu = renderer()?;
    let mut app = weak.upgrade().ok_or("missing LOD fade demo")?;
    let mut image = |detail, fade, span, msaa, reversed| -> TestResult<_> {
        app.set_detail(detail);
        app.set_fade(fade);
        app.set_span(span);
        app.set_msaa(msaa);
        app.set_reversed(reversed);
        for (property, value) in [
            ("detail", detail.into()),
            ("fade", fade.into()),
            ("span", span.into()),
            ("msaa", msaa.into()),
            ("reversed", reversed.into()),
        ] {
            dynamic.set(property, value)?;
        }
        let png = aot.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreted_gpu)?);
        let rgba = xrack_assets::decode_png(png)?.rgba;
        if detail == 1 && fade {
            let (view, _) = inspect(&aot)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                view.properties.get("model")
            else {
                return Err("missing LOD fade model".into());
            };
            let camera = model
                .camera("adaptive", [320.0, 240.0])
                .ok_or("missing LOD fade camera")?;
            let geometry = model.render_geometry(
                &camera,
                f64::from(view.length("lod-fade-width").unwrap_or_default()),
            );
            assert!(geometry.lod_fade);
            assert_eq!(geometry.objects().len(), 2);
            let [fine, coarse] = [
                geometry.objects()[0].lod_coverage(),
                geometry.objects()[1].lod_coverage(),
            ];
            assert!((26..=38).contains(&coarse), "coarse LOD coverage: {coarse}");
            assert_eq!(fine, coarse | 128);
        }
        let picked = app.get_picked();
        assert_eq!(dynamic.get("picked")?, Value::String(picked.clone().into()));
        Ok((rgba, picked))
    };
    let patch = |rgba: &[u8], x0: usize| -> Vec<[u8; 4]> {
        (104..112)
            .flat_map(|y| {
                (x0..x0 + 8).map(move |x| {
                    let start = (320 * y + x) * 4;
                    std::array::from_fn(|channel| rgba[start + channel])
                })
            })
            .collect()
    };
    for (msaa, reversed) in [(false, false), (true, true)] {
        let (fine, picked) = image(0, true, 2.4, msaa, reversed)?;
        assert_eq!(picked, "panel");
        let (coarse, picked) = image(2, true, 2.4, msaa, reversed)?;
        assert!(picked.is_empty());
        let fine_wing = patch(&fine, 214);
        let coarse_wing = patch(&coarse, 214);
        assert_ne!(fine_wing, coarse_wing);

        let (blended, picked) = image(1, true, 2.4, msaa, reversed)?;
        let wing = patch(&blended, 214);
        let fine_pixels = wing.iter().zip(&fine_wing).filter(|(a, b)| a == b).count();
        let coarse_pixels = wing
            .iter()
            .zip(&coarse_wing)
            .filter(|(a, b)| a == b)
            .count();
        assert!(
            (26..=38).contains(&fine_pixels),
            "fine samples: {fine_pixels}"
        );
        assert_eq!(fine_pixels + coarse_pixels, 64);
        assert_eq!(
            patch(&blended, 144),
            patch(&fine, 144),
            "overlap retains full coverage"
        );
        let (hard, hard_pick) = image(1, false, 2.4, msaa, reversed)?;
        assert_eq!(picked, hard_pick);
        assert_eq!(patch(&hard, 214), coarse_wing);
    }
    for gpu in [&aot_gpu, &interpreted_gpu] {
        assert_eq!(gpu.scene_mesh_uploads(), 2);
        assert!(gpu.scene_shadow_passes() > 0);
    }

    for view in [&aot, &interpreted] {
        let (viewport, _) = inspect(view)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            viewport.properties.get("model")
        else {
            return Err("missing prepared LOD scene".into());
        };
        let camera = model
            .camera("adaptive", [320.0, 240.0])
            .ok_or("adaptive camera")?;
        let shifted = model
            .camera("shifted", [320.0, 240.0])
            .ok_or("shifted camera")?;
        let tall = model
            .camera("adaptive", [320.0, 480.0])
            .ok_or("tall camera")?;
        assert!(!camera.same_frustum(&shifted));

        let sample = xrack_runtime::update_profile::measure(|| {
            let blend = model.render_geometry(&camera, 61.0);
            let shifted_blend = model.render_geometry(&shifted.with_layer_mask(Some(2)), 61.0);
            assert!(std::sync::Arc::ptr_eq(&blend, &shifted_blend));
            assert!(blend.lod_fade);

            let tall = model.render_geometry(&tall, 61.0);
            assert!(!tall.lod_fade);
            assert!(!std::sync::Arc::ptr_eq(&tall, &blend));

            let hard = model.render_geometry(&camera, 0.0);
            assert!(!hard.lod_fade);
            assert!(!std::sync::Arc::ptr_eq(&hard, &blend));
            assert!(std::sync::Arc::ptr_eq(
                &model.render_geometry(&camera, 61.0),
                &blend
            ));
        })
        .ok_or("LOD profile was unavailable")?;
        assert_eq!(sample.scene_lod_view_cache_hits, 3);
        assert_eq!(sample.scene_lod_groups_evaluated, 2);
    }
    Ok(())
}

#[test]
fn custom_matrices_match_projection_picking_and_gpu_effects_in_both_backends() -> TestResult {
    use custom_camera_ui::CustomCameraDemo;

    const NAME: &str = "examples/puzzle3d/custom_camera.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CustomCameraDemo")?;
    let app = CustomCameraDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} != {b}");

    let mut draw =
        |parallel: bool, msaa, culling, effects, opengl, reversed, skew| -> TestResult<_> {
            let mut app = weak.upgrade().ok_or("missing matrix camera demo")?;
            app.set_parallel(parallel);
            app.set_msaa(msaa);
            app.set_geometry_culling(culling);
            app.set_effects(effects);
            app.set_opengl(opengl);
            app.set_reversed(reversed);
            app.set_skew(skew);
            for (name, value) in [
                ("parallel", parallel.into()),
                ("msaa", msaa.into()),
                ("geometry-culling", culling.into()),
                ("effects", effects.into()),
                ("opengl", opengl.into()),
                ("reversed", reversed.into()),
                ("skew", Value::Float(skew)),
            ] {
                dynamic.set(name, value)?;
            }
            let projected = app.get_projected();
            let restored = app.get_restored();
            assert!(projected.valid && projected.inside);
            let [x, y, z, w] = if parallel {
                [
                    0.48 * 0.9 + 0.45 * skew * 0.5 - 0.18 * 3.0 + 0.15,
                    0.6 * 0.5 + 0.13 * 3.0 - 0.25,
                    0.5,
                    1.0,
                ]
            } else {
                [
                    1.44 * 0.9 + skew * 0.5 - 0.06 * 3.0 + 0.12,
                    0.12 * 0.9 + 1.6 * 0.5 + 0.02 * 3.0 + 0.08,
                    0.01 * 0.9 - 0.02 * 0.5 + 1.25 * 3.0 - 1.25,
                    0.045 * 0.9 - 0.035 * 0.5 + 3.0,
                ]
            };
            let sign = if app.get_mirrored() { -1.0 } else { 1.0 };
            close(projected.point.x.0, (sign * x / w * 0.5 + 0.5) * 432.0);
            close(projected.point.y.0, (0.5 - y / w * 0.5) * 272.0);
            close(projected.depth, 3.0);
            close(restored.x, 0.9);
            close(restored.y, 0.5);
            close(restored.z, 5.0);
            assert_eq!(app.get_picked(), "cyan");
            assert_eq!(dynamic.get("projected")?, projected.into());
            assert_eq!(dynamic.get("restored")?, restored.into());
            assert_eq!(dynamic.get("picked")?, Value::String("cyan".into()));
            let panel = app.get_panel_projection();
            assert!(panel.inside);
            assert_eq!(app.get_panel_picked(), "peach");
            assert_eq!(dynamic.get("panel-picked")?, Value::String("peach".into()));

            let before = gpu.scene_draw_stats();
            let png = aot.render(&mut gpu)?.to_vec();
            let after = gpu.scene_draw_stats();
            assert_eq!(png.as_slice(), interpreted.render(&mut gpu)?);
            let (node, _) = inspect(&aot)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) =
                node.properties.get("model")
            else {
                return Err("missing custom camera scene".into());
            };
            let camera = scene
                .camera("eye", [432.0, 272.0])
                .ok_or("missing matrix lens")?;
            assert!(camera.has_custom_projection());
            assert_eq!(camera.is_orthographic(), parallel);
            assert_eq!(camera.reverses_winding(), app.get_mirrored());
            let clip = camera.clip_position([0.9, 0.5, 5.0]);
            let [view_matrix, projection, inverse_projection] = camera
                .effect_matrix_rows()
                .ok_or("missing effect matrices")?;
            let multiply = |rows: [[f32; 4]; 4], input: [f32; 4]| {
                rows.map(|row| row.into_iter().zip(input).map(|(a, b)| a * b).sum::<f32>())
            };
            let view_position = multiply(view_matrix, [0.9, 0.5, 5.0, 1.0]);
            let transformed = multiply(projection, view_position);
            for (actual, expected) in transformed.into_iter().zip(clip) {
                close(f64::from(actual), f64::from(expected));
            }
            let reconstructed = multiply(inverse_projection, transformed);
            for (actual, expected) in reconstructed.into_iter().zip(view_position) {
                close(f64::from(actual), f64::from(expected));
            }
            let expected_depth = if app.get_device_reversed() {
                1.0 - z / w
            } else {
                z / w
            };
            assert_eq!(camera.reverse_depth(), app.get_device_reversed());
            close(f64::from(clip[2] / clip[3]), expected_depth);
            for (name, before, after) in [
                (
                    "occlusion",
                    before.occlusion_evaluations,
                    after.occlusion_evaluations,
                ),
                (
                    "reflection",
                    before.screen_reflection_resolves,
                    after.screen_reflection_resolves,
                ),
                (
                    "indirect light",
                    before.screen_indirect_resolves,
                    after.screen_indirect_resolves,
                ),
                (
                    "depth of field",
                    before.depth_of_field_passes,
                    after.depth_of_field_passes,
                ),
            ] {
                assert_eq!(
                    after > before,
                    effects,
                    "{name}, parallel={parallel}, msaa={msaa}"
                );
            }
            let pixels = xrack_assets::decode_png(&png)?.rgba;
            if !effects {
                let x = panel.point.x.0.floor() as usize;
                let y = panel.point.y.0.floor() as usize;
                let start = (y * 432 + x) * 4;
                let [r, _, b, _] = <[u8; 4]>::try_from(&pixels[start..start + 4])?;
                assert!(
                    r > b.saturating_add(8),
                    "single-sided reflected panel pixel {r},{b}, camera mirror {}",
                    app.get_mirrored(),
                );
            }
            Ok((
                pixels[..432 * 272 * 4].to_vec(),
                after.color_instances - before.color_instances,
                gpu.scene_mesh_uploads(),
            ))
        };
    for (parallel, msaa) in [(false, false), (true, true)] {
        let mut app = weak.upgrade().ok_or("missing matrix camera demo")?;
        app.set_mirrored(false);
        dynamic.set("mirrored", false.into())?;
        app.set_device_reversed(false);
        dynamic.set("device-reversed", false.into())?;
        let (all, count, uploads) = draw(parallel, msaa, false, false, false, false, 0.35)?;
        let (culled, kept, _) = draw(parallel, msaa, true, false, false, false, 0.35)?;
        assert_eq!(culled, all);
        assert!(kept < count);
        app.set_mirrored(true);
        dynamic.set("mirrored", true.into())?;
        let (mirrored, _, _) = draw(parallel, msaa, true, false, false, false, 0.35)?;
        assert_ne!(mirrored, culled);
        app.set_device_reversed(true);
        dynamic.set("device-reversed", true.into())?;
        let (with_effects, _, after) = draw(parallel, msaa, true, true, true, true, 0.35)?;
        assert_ne!(with_effects, mirrored);
        assert_eq!(uploads, after);
    }
    Ok(())
}

#[test]
fn oblique_depth_agrees_for_picking_culling_and_screen_effects() -> TestResult {
    use oblique_camera_ui::ObliqueCameraDemo;

    const NAME: &str = "examples/puzzle3d/oblique_camera.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ObliqueCameraDemo")?;
    let app = ObliqueCameraDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut frame = |parallel: bool, msaa, tilted, culling, effects| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing oblique camera demo")?;
        app.set_parallel(parallel);
        app.set_msaa(msaa);
        app.set_tilted(tilted);
        app.set_culling(culling);
        app.set_effects(effects);
        for (name, value) in [
            ("parallel", parallel),
            ("msaa", msaa),
            ("tilted", tilted),
            ("culling", culling),
            ("effects", effects),
        ] {
            dynamic.set(name, value.into())?;
        }

        let before = renderer.scene_draw_stats();
        let image = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(image.as_slice(), interpreted.render(&mut renderer)?);
        for (name, before, after) in [
            (
                "occlusion",
                before.occlusion_evaluations,
                after.occlusion_evaluations,
            ),
            (
                "reflection",
                before.screen_reflection_resolves,
                after.screen_reflection_resolves,
            ),
            (
                "indirect lighting",
                before.screen_indirect_resolves,
                after.screen_indirect_resolves,
            ),
            (
                "depth of field",
                before.depth_of_field_passes,
                after.depth_of_field_passes,
            ),
        ] {
            assert_eq!(
                after > before,
                effects,
                "{name}, parallel={parallel}, msaa={msaa}"
            );
        }
        for (name, hit, expected) in [
            (
                "picked-near-left",
                app.get_picked_near_left(),
                if tilted { "" } else { "near-left" },
            ),
            (
                "picked-near-right",
                app.get_picked_near_right(),
                "near-right",
            ),
            ("picked-far-left", app.get_picked_far_left(), "far-left"),
            (
                "picked-far-right",
                app.get_picked_far_right(),
                if tilted { "" } else { "far-right" },
            ),
        ] {
            assert_eq!(hit, expected);
            assert_eq!(dynamic.get(name)?, hit.into());
        }
        let raster = xrack_assets::decode_png(&image)?;
        Ok((
            raster.rgba[..432 * 252 * 4].to_vec(),
            renderer.scene_mesh_uploads(),
            after.color_instances - before.color_instances,
        ))
    };
    for (parallel, msaa) in [(true, false), (false, true)] {
        let mut app = weak.upgrade().ok_or("missing oblique camera demo")?;
        app.set_device_reversed(false);
        dynamic.set("device-reversed", false.into())?;
        let (flat, uploads, _) = frame(parallel, msaa, false, false, false)?;
        let (unculled, _, full_draws) = frame(parallel, msaa, true, false, false)?;
        let (clipped, same_uploads, culled_draws) = frame(parallel, msaa, true, true, false)?;
        assert_eq!(unculled, clipped);
        assert!(culled_draws < full_draws);
        assert_ne!(clipped, flat);
        assert_eq!(same_uploads, uploads);
        let (shaded, _, _) = frame(parallel, msaa, true, true, true)?;
        assert_ne!(shaded, clipped);
        app.set_device_reversed(true);
        dynamic.set("device-reversed", true.into())?;
        let (reversed, _, _) = frame(parallel, msaa, true, true, true)?;
        assert_ne!(reversed, clipped);
    }
    Ok(())
}

#[test]
fn ground_grid_uses_viewport_depth_without_affecting_picking() -> TestResult {
    use ground_grid_ui::GroundGridDemo;
    use xrack_runtime::ProjectedPoint3D;

    const NAME: &str = "examples/puzzle3d/ground_grid.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("GroundGridDemo")?;
    let app = GroundGridDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy, Debug, Default)]
    struct Options {
        orthographic: bool,
        reverse: bool,
        msaa: bool,
        clipped: bool,
        indirect: bool,
        empty: bool,
        cached: bool,
        inline: bool,
    }
    let mut frame = |options: Options, grid: bool, spacing: f64| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing ground grid demo")?;
        let mode = if options.inline {
            "inline"
        } else {
            "offscreen"
        };
        app.set_grid_enabled(grid);
        app.set_spacing(spacing);
        app.set_orthographic(options.orthographic);
        app.set_reverse_depth(options.reverse);
        app.set_multisampled(options.msaa);
        app.set_clipped(options.clipped);
        app.set_indirect(options.indirect);
        app.set_object_visible(!options.empty);
        app.set_cached(options.cached);
        app.set_mode(mode.into());
        for (property, value) in [
            ("grid-enabled", grid.into()),
            ("spacing", spacing.into()),
            ("orthographic", options.orthographic.into()),
            ("reverse-depth", options.reverse.into()),
            ("multisampled", options.msaa.into()),
            ("clipped", options.clipped.into()),
            ("indirect", options.indirect.into()),
            ("object-visible", (!options.empty).into()),
            ("cached", options.cached.into()),
            ("mode", mode.to_owned().into()),
        ] {
            dynamic.set(property, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(
            after.ground_grid_draws - before.ground_grid_draws,
            u64::from(grid && spacing > 0.0),
            "{options:?}",
        );
        if options.inline {
            assert!(after.viewport_inline_renders > before.viewport_inline_renders);
        }
        if options.indirect {
            assert!(after.screen_indirect_resolves > before.screen_indirect_resolves);
        }
        if options.cached {
            assert_eq!(png.as_slice(), aot.render(&mut renderer)?);
            assert_eq!(
                after.ground_grid_draws,
                renderer.scene_draw_stats().ground_grid_draws
            );
        }
        assert_eq!(
            png.as_slice(),
            interpreted.render(&mut renderer)?,
            "{options:?}"
        );
        let origin = app.get_origin();
        let open = app.get_open_point();
        assert!(!app.get_grid_hit().valid);
        assert_eq!(dynamic.get("origin")?, Value::ProjectedPoint3D(origin));
        assert_eq!(dynamic.get("open-point")?, Value::ProjectedPoint3D(open));
        assert_eq!(
            dynamic.get("object-hit")?,
            Value::Hit3D(app.get_object_hit())
        );
        assert_eq!(dynamic.get("grid-hit")?, Value::Hit3D(app.get_grid_hit()));
        Ok((xrack_assets::decode_png(&png)?, origin, open))
    };

    let neighborhood = |frame: &xrack_assets::Raster, point: ProjectedPoint3D| {
        let [x, y] = [point.point.x.0, point.point.y.0].map(|value| value.round() as usize);
        let width = frame.size[0] as usize;
        (y - 1..=y + 1)
            .flat_map(|y| &frame.rgba[(y * width + x - 1) * 4..(y * width + x + 2) * 4])
            .copied()
            .collect::<Vec<_>>()
    };
    for options in [
        Options::default(),
        Options {
            orthographic: true,
            reverse: true,
            msaa: true,
            ..Options::default()
        },
        Options {
            indirect: true,
            ..Options::default()
        },
        Options {
            inline: true,
            clipped: true,
            ..Options::default()
        },
        Options {
            empty: true,
            cached: true,
            ..Options::default()
        },
    ] {
        let (unmarked, _, _) = frame(options, false, 1.0)?;
        let (marked, origin, open) = frame(options, true, 1.0)?;
        assert!(open.inside && open.point.x.0 < 180.0);
        assert_ne!(
            neighborhood(&unmarked, open),
            neighborhood(&marked, open),
            "{options:?}"
        );
        if !options.empty && !options.clipped {
            assert!(origin.inside);
            assert_eq!(
                neighborhood(&unmarked, origin),
                neighborhood(&marked, origin),
                "{options:?}"
            );
            assert_eq!(
                weak.upgrade()
                    .ok_or("missing ground grid demo")?
                    .get_object_hit()
                    .object_id,
                "block",
            );
        }
        if options.clipped {
            for y in 0..216 {
                let range = (y * 360 + 180) * 4..(y + 1) * 360 * 4;
                assert_eq!(unmarked.rgba[range.clone()], marked.rgba[range], "row {y}");
            }
        }
        let (disabled, _, _) = frame(options, true, 0.0)?;
        // The button still describes the requested state. Compare the viewport.
        assert_eq!(
            &disabled.rgba[..360 * 216 * 4],
            &unmarked.rgba[..360 * 216 * 4]
        );
    }
    Ok(())
}

#[test]
fn perspective_fov_axes_share_projection_picking_culling_and_lod() -> TestResult {
    use off_axis_camera_ui::FieldOfViewDemo;
    use xrack_runtime::Point3D;

    const NAME: &str = "examples/puzzle3d/off_axis_camera.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FieldOfViewDemo")?;
    let app = FieldOfViewDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut frame = |axis: &str, wide, expected: Option<([usize; 2], u64)>| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing field of view demo")?;
        app.set_fov_axis(axis.into());
        app.set_wide(wide);
        dynamic.set("fov-axis", axis.to_owned().into())?;
        dynamic.set("wide", wide.into())?;
        let before = renderer.scene_draw_stats().color_instances;
        let png = aot.render(&mut renderer)?.to_vec();
        let drawn = renderer.scene_draw_stats().color_instances - before;
        assert_eq!(png.as_slice(), interpreted.render(&mut renderer)?, "{axis}");
        let raster = xrack_assets::decode_png(&png)?;
        let stride = raster.size[0] as usize * 4;

        let projected = app.get_side_point();
        let hit = app.get_surface_hit();
        assert_eq!(projected, app.get_direct_point());
        assert_eq!(
            dynamic.get("side-point")?,
            Value::ProjectedPoint3D(projected)
        );
        assert_eq!(dynamic.get("surface-hit")?, Value::Hit3D(hit.clone()));
        let restored = app.get_unprojected();
        assert_eq!(dynamic.get("unprojected")?, Value::Point3D(restored));
        if let Some(([x, y], expected_instances)) = expected {
            assert!(projected.inside);
            assert!((projected.point.x.0 - x as f64).abs() < 0.001);
            assert!((projected.point.y.0 - y as f64).abs() < 0.001);
            assert!((projected.depth - 8.0).abs() < 0.001);
            assert!((restored.x - 4.0).abs() < 0.001);
            assert!((restored.y - 3.0).abs() < 0.001);
            assert!(restored.z.abs() < 0.001);
            assert_eq!(hit.object_id, "side");
            assert_eq!(app.get_top_point().inside, expected_instances == 2);
            assert_eq!(drawn, expected_instances);
            let pixel = y * stride + x * 4;
            assert!(raster.rgba[pixel] > raster.rgba[pixel + 1]);
        } else {
            assert!(!projected.valid && !hit.valid);
            assert_eq!(restored, Point3D::new(-1.0, -1.0, -1.0));
            assert_eq!(drawn, 0);
        }
        let view_width = if wide { 320 } else { 160 };
        let picture: Vec<_> = raster
            .rgba
            .chunks_exact(stride)
            .take(160)
            .flat_map(|row| row[..view_width * 4].iter().copied())
            .collect();
        Ok((picture, hit.position.z, renderer.scene_mesh_uploads()))
    };

    let (vertical, box_surface, _) = frame("vertical", true, Some(([200, 50], 2)))?;
    let (horizontal, sphere_surface, warm_meshes) =
        frame("horizontal", true, Some(([240, 20], 1)))?;
    assert_ne!(vertical, horizontal);
    // The unit sphere extends past the front face of the half-unit box LOD.
    assert!(
        sphere_surface > box_surface + 0.35,
        "{sphere_surface} vs {box_surface}"
    );
    let (square, _, same_meshes) = frame("horizontal", false, Some(([120, 50], 2)))?;
    assert_eq!(same_meshes, warm_meshes);
    let (same_square, _, _) = frame("vertical", false, Some(([120, 50], 2)))?;
    assert_eq!(square, same_square);
    let (default, _, same_meshes) = frame("", true, Some(([200, 50], 2)))?;
    assert_eq!(default, vertical);
    assert_eq!(same_meshes, warm_meshes);
    frame("diagonal", true, None)?;
    Ok(())
}

#[test]
fn filtered_picks_agree_in_both_backends_and_preserve_row_identity() -> TestResult {
    use filtered_picking_ui::FilteredPickingDemo;
    use xrack_runtime::{Hit3D, Length, Point2D};

    const NAME: &str = "examples/puzzle3d/filtered_picking.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FilteredPickingDemo")?;
    let mut app = FilteredPickingDemo::new();
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let mut check = |orbit, rear_only, mask, row, candidates: &[i64], pointer| -> TestResult<_> {
        app.set_orbit(orbit);
        app.set_rear_only(rear_only);
        app.set_mask(mask);
        app.set_target_row(row);
        app.set_candidates(candidates.to_vec());
        app.set_pointer(pointer);
        for (name, value) in [
            ("orbit", Value::Bool(orbit)),
            ("rear-only", Value::Bool(rear_only)),
            ("mask", Value::Int(mask)),
            ("target-row", Value::Int(row)),
            ("candidates", Value::IntList(candidates.to_vec())),
            ("pointer", Value::Point2D(pointer)),
        ] {
            dynamic.set(name, value)?;
        }
        let hits = app.get_hits();
        let ray_hits = app.get_ray_hits();
        let target = app.get_target();
        let ray_target = app.get_ray_target();
        for (property, got) in [("hits", &hits), ("ray-hits", &ray_hits)] {
            let Value::Hit3DList(preview_hits) = dynamic.get(property)? else {
                return Err("filtered hits did not produce a hit list".into());
            };
            assert_eq!(&preview_hits.snapshot(), got, "{property}");
        }
        assert_eq!(dynamic.get("target")?, Value::Hit3D(target.clone()));
        assert_eq!(dynamic.get("ray-target")?, Value::Hit3D(ray_target.clone()));
        let rows = |hits: Vec<Hit3D>| {
            hits.into_iter()
                .map(|hit| hit.row_index)
                .collect::<Vec<_>>()
        };
        Ok((rows(hits), target, rows(ray_hits), ray_target))
    };
    let center = point(269.0, 166.0);
    for orbit in [false, true] {
        let (hits, target, ray, ray_target) = check(orbit, true, 1, 2, &[1, 2], center)?;
        assert_eq!(hits, [2]);
        assert_eq!(ray, [2]);
        assert_eq!(target.object_id, "rear");
        assert_eq!(ray_target.object_id, "rear");
        let (hits, target, ray, ray_target) =
            check(orbit, false, 1, 2, &[2, 1, 2, 999, -1], center)?;
        assert_eq!(hits, [1, 2]);
        assert_eq!(ray, [1, 2]);
        assert_eq!(target.row_index, 2);
        assert_eq!(ray_target.row_index, 2);
        let (hits, target, ray, ray_target) = check(orbit, false, 0, 2, &[1, 2], center)?;
        assert!(hits.is_empty() && ray.is_empty() && !target.valid && !ray_target.valid);
    }
    let (hits, target, _, ray_target) = check(false, false, 3, 3, &[3, 3], point(408.0, 166.0))?;
    assert_eq!(hits, [3]);
    assert!(target.valid && target.object_id.is_empty() && !ray_target.valid);
    let (hits, target, ray, ray_target) = check(false, false, 1, -1, &[], center)?;
    assert!(hits.is_empty() && ray.is_empty() && !target.valid && !ray_target.valid);

    // Compare generated and interpreted viewport feedback for the same pick.
    check(false, true, 1, 2, &[1, 2], center)?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let image = aot.render(&mut gpu)?.to_vec();
    assert_eq!(image, interpreted.render(&mut gpu)?);
    Ok(())
}

#[test]
fn marquee_selects_occluded_rows_once_and_tracks_drag_in_both_backends() -> TestResult {
    use marquee_ui::MarqueeDemo;
    use xrack_runtime::{Length, Point2D, PointerButton, PointerEvent};

    const NAME: &str = "examples/puzzle3d/marquee.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MarqueeDemo")?;
    let app = MarqueeDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let selected = || -> TestResult<Vec<i64>> {
        let aot_rows = weak.upgrade().ok_or("missing marquee demo")?.get_selected();
        let preview_rows = match dynamic.get("selected")? {
            Value::IntModel(rows) => rows.snapshot(),
            Value::IntList(rows) => rows,
            _ => return Err("marquee selection was not an integer list".into()),
        };
        assert_eq!(aot_rows, preview_rows);
        Ok(aot_rows)
    };
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let set = |named, mask, start, end| -> TestResult {
        let mut app = weak.upgrade().ok_or("missing marquee demo")?;
        app.set_named_camera(named);
        app.set_mask(mask);
        app.set_start(start);
        app.set_end(end);
        for (name, value) in [
            ("named-camera", Value::Bool(named)),
            ("mask", Value::Int(mask)),
            ("start", Value::Point2D(start)),
            ("end", Value::Point2D(end)),
        ] {
            dynamic.set(name, value)?;
        }
        Ok(())
    };
    assert!(selected()?.is_empty());
    // A reversed rectangle clipped to the viewport covers the visible objects,
    // including an anonymous sphere and both parts of one imported row.
    set(true, 3, point(760.0, 400.0), point(-20.0, -20.0))?;
    assert_eq!(selected()?, [1, 2, 3, 4]);
    set(true, 1, point(0.0, 0.0), point(634.0, 350.0))?;
    assert_eq!(selected()?, [1, 2, 4]);
    set(true, 2, point(0.0, 0.0), point(634.0, 350.0))?;
    assert_eq!(selected()?, [3]);
    set(true, 0, point(0.0, 0.0), point(634.0, 350.0))?;
    assert!(selected()?.is_empty());
    set(true, 3, point(248.0, 140.0), point(248.0, 200.0))?;
    assert!(selected()?.is_empty());
    set(false, 3, point(228.0, 144.0), point(276.0, 212.0))?;
    let orbit = selected()?;
    assert!(orbit.contains(&1) && orbit.contains(&2), "{orbit:?}");
    assert!(!orbit.contains(&3) && !orbit.contains(&5));

    set(true, 3, point(312.0, 63.0), point(317.0, 68.0))?;
    for (time, expected) in [(0.0, &[4][..]), (0.83, &[][..])] {
        weak.upgrade().ok_or("missing marquee demo")?.set_time(time);
        dynamic.set("time", Value::Float(time))?;
        assert_eq!(selected()?, expected);
    }
    set(true, 3, point(0.0, 0.0), point(0.0, 0.0))?;
    let initial = aot.render(&mut gpu)?.to_vec();
    assert_eq!(initial, interpreted.render(&mut gpu)?);
    let start = Point { x: 220.0, y: 143.0 };
    let end = Point { x: 274.0, y: 208.0 };
    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    aot.press_contact(contact, start, false);
    interpreted.press_contact(contact, start, false);
    aot.move_contact(contact, end);
    interpreted.move_contact(contact, end);
    assert_eq!(selected()?, [1, 2]);
    let dragging = aot.render(&mut gpu)?.to_vec();
    assert_ne!(dragging, initial);
    assert_eq!(dragging, interpreted.render(&mut gpu)?);
    aot.finish_contact(contact, end, false, false);
    interpreted.finish_contact(contact, end, false, false);
    assert_eq!(selected()?, [1, 2]);
    let finished = aot.render(&mut gpu)?.to_vec();
    assert_ne!(finished, dragging);
    assert_eq!(finished, interpreted.render(&mut gpu)?);
    Ok(())
}

#[test]
fn screen_picking_uses_drawn_points_and_lines_in_both_backends() -> TestResult {
    use raster_picking_ui::RasterPickingDemo;
    use xrack_runtime::{Length, Point2D};

    const SOURCE: &str = "examples/puzzle3d/raster_picking.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let app = RasterPickingDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("RasterPickingDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing raster pick demo")?;
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let mut draw = |app: &RasterPickingDemo| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "point and line pixels differ"
        );
        for (name, expected) in [
            ("hit", Value::Hit3D(app.get_hit())),
            ("world-ray", Value::Hit3D(app.get_world_ray())),
            ("logical", Value::Hit3D(app.get_logical())),
            ("picked", Value::String(app.get_picked().into())),
        ] {
            assert_eq!(expected, dynamic.get(name)?, "{name}");
        }
        let Value::Hit3DList(value) = dynamic.get("layers")? else {
            return Err("missing interpreted hit list".into());
        };
        assert_eq!(app.get_layers(), value.snapshot());
        let rows = match dynamic.get("rows")? {
            Value::IntModel(rows) => rows.snapshot(),
            Value::IntList(rows) => rows,
            _ => return Err("missing interpreted selection list".into()),
        };
        assert_eq!(app.get_rows(), rows);
        Ok(xrack_assets::decode_png(&png)?)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        image.rgba.as_chunks::<4>().0[y * image.size[0] as usize + x]
    };

    let image = draw(&app)?;
    assert_eq!(app.get_picked(), "marker");
    assert!(pixel(&image, 49, 34)[0] > 180);
    assert_eq!(app.get_world_ray().object_id, "background");
    let hit = app.get_hit();
    assert!((hit.position.x + 0.9).abs() < 1e-5 && (hit.position.y - 0.65).abs() < 1e-5);
    assert!((hit.u - 0.3).abs() < 1e-5 && (hit.v - 0.7).abs() < 1e-5);
    assert_eq!(app.get_rows(), [1, 2]);
    let hits = app.get_layers();
    assert_eq!(hits.len(), 2);
    assert_eq!(
        (&*hits[0].object_id, &*hits[1].object_id),
        ("marker", "background")
    );
    assert!(hits[0].distance < hits[1].distance);

    app.set_double_resolution(true);
    dynamic.set("double-resolution", Value::Bool(true))?;
    let image = draw(&app)?;
    assert_eq!(app.get_picked(), "background");
    assert!(pixel(&image, 49, 34)[0] < 100);
    assert_eq!(
        app.get_logical().object_id,
        "marker",
        "explicit camera queries use the supplied view size"
    );
    app.set_double_resolution(false);
    app.set_point_pickable(false);
    dynamic.set("double-resolution", Value::Bool(false))?;
    dynamic.set("point-pickable", Value::Bool(false))?;
    let image = draw(&app)?;
    assert_eq!(app.get_picked(), "background");
    assert_eq!(app.get_rows(), [1]);
    assert!(pixel(&image, 49, 34)[0] > 180);

    app.set_cursor(point(73.0, 83.0));
    dynamic.set("cursor", Value::Point2D(point(73.0, 83.0)))?;
    app.set_marquee_start(point(52.0, 82.0));
    app.set_marquee_end(point(57.0, 84.0));
    dynamic.set("marquee-start", Value::Point2D(point(52.0, 82.0)))?;
    dynamic.set("marquee-end", Value::Point2D(point(57.0, 84.0)))?;
    let image = draw(&app)?;
    assert_eq!(app.get_picked(), "stroke");
    assert!(pixel(&image, 73, 83)[1] > 190);
    assert_eq!(app.get_rows(), [1, 3]);
    let hit = app.get_hit();
    assert!((hit.u - 25.0 / 60.0).abs() < 1e-5, "{hit:?}");
    assert!((hit.position.y + 0.5).abs() < 1e-5);

    app.set_masked(true);
    dynamic.set("masked", Value::Bool(true))?;
    app.set_cursor(point(96.0, 83.0));
    dynamic.set("cursor", Value::Point2D(point(96.0, 83.0)))?;
    let image = draw(&app)?;
    assert_eq!(app.get_picked(), "background");
    assert!(pixel(&image, 96, 83)[1] < 100);
    app.set_masked(false);
    dynamic.set("masked", Value::Bool(false))?;
    app.set_cursor(point(100.0, 83.0));
    dynamic.set("cursor", Value::Point2D(point(100.0, 83.0)))?;
    let _ = draw(&app)?;
    assert_eq!(app.get_picked(), "stroke");
    app.set_far_end(5.0);
    dynamic.set("far-end", Value::Float(5.0))?;
    let image = draw(&app)?;
    assert!(pixel(&image, 100, 83)[1] < 100);
    assert_eq!(app.get_picked(), "background");
    Ok(())
}

#[test]
fn puzzle_preview_pixels_orbit_and_depth_pick_match_both_backends() -> TestResult {
    let filename = "examples/puzzle3d/puzzle.xr";
    let source = std::fs::read_to_string(filename)?;
    let prepare = |source: &str| -> TestResult<xrack_interpreter::Program> {
        let mut preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
        let translations = preview.take_translation_catalog();
        let (program, paths) = xrack_interpreter::Program::from_module_with_file_resources(
            &preview.module,
            filename,
            translations,
        )?;
        assert!(paths.iter().any(|path| path.ends_with("models/exit.bin")));
        assert!(paths.iter().any(|path| path.ends_with("models/exit.png")));
        Ok(program)
    };
    let program = prepare(&source)?;
    let preview = xrack_compiler::prepare_preview(&source, filename, Default::default())?;
    let directory = std::path::Path::new(filename)
        .parent()
        .ok_or("missing example directory")?;
    let declared = [
        directory.join("models/amber.glb"),
        directory.join("models/exit.gltf"),
        directory.join("models/glass.gltf"),
        directory.join("models/studio.hdr"),
    ];
    let error = xrack_compiler::check_resources(&preview.module, filename, Some(&declared))
        .err()
        .ok_or("accepted an undeclared glTF buffer")?;
    assert!(error.to_string().contains("not declared"), "{error}");
    let declared_with_buffer = [
        declared[0].clone(),
        declared[1].clone(),
        declared[2].clone(),
        declared[3].clone(),
        directory.join("models/exit.bin"),
    ];
    let error =
        xrack_compiler::check_resources(&preview.module, filename, Some(&declared_with_buffer))
            .err()
            .ok_or("accepted an undeclared glTF texture")?;
    assert!(
        error.to_string().contains("exit.png") && error.to_string().contains("not declared"),
        "{error}"
    );
    let aliased = source.replace(
        "mesh: \"primitive:sphere\", y: 0.14",
        "mesh: @mesh-url(\"./models/amber.glb\"), y: 0.14",
    );
    assert_ne!(aliased, source);
    let packed = xrack_compiler::compile_preview(&aliased, filename, Default::default())?;
    let packed = packed.rust.to_string();
    assert_eq!(packed.matches("Mesh3D :: from_packed").count(), 3);
    assert_eq!(packed.matches("MeshImage :: from_packed").count(), 3);
    let gpu = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let aot = exercise(
        Box::new(Puzzle3D::new()),
        &mut Renderer::with_device(gpu.clone())?,
    )?;
    let dynamic = exercise(
        Box::new(program.create("Puzzle3D")?),
        &mut Renderer::with_device(gpu.clone())?,
    )?;
    assert_eq!(aot, dynamic);
    let mut generated = Puzzle3D::new();
    let interpreted = program.create("Puzzle3D")?;
    generated.set_amber_on(true);
    generated.set_blue_on(true);
    interpreted.set("amber-on", Value::Bool(true))?;
    interpreted.set("blue-on", Value::Bool(true))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let relit_source = source.replace("light-yaw: 42;", "light-yaw: -58;");
    let relit = prepare(&relit_source)?.create("Puzzle3D")?;
    let mut relit = PreviewScene::new(Box::new(relit));
    assert_ne!(aot[0], relit.render(&mut renderer)?);

    let mut opened_aot = PreviewScene::new(Box::new(generated));
    let mut opened_dynamic = PreviewScene::new(Box::new(interpreted));
    let opened_image = opened_aot.render(&mut renderer)?.to_vec();
    assert_eq!(opened_image, opened_dynamic.render(&mut renderer)?);
    assert_ne!(aot[0], opened_image);

    let mut overview_aot = Puzzle3D::new();
    overview_aot.set_map_view(true);
    let overview_runtime = program.create("Puzzle3D")?;
    overview_runtime.set("map-view", Value::Bool(true))?;
    let mut overview_aot = PreviewScene::new(Box::new(overview_aot));
    let mut overview_runtime = PreviewScene::new(Box::new(overview_runtime));
    let overview = overview_aot.render(&mut renderer)?.to_vec();
    assert!(overview == overview_runtime.render(&mut renderer)?);
    assert_ne!(overview, aot[0]);
    let (view, layout) = inspect(&overview_aot)?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing overview scene".into());
    };
    let bounds = layout.bounds;
    let camera = model
        .camera("overview", [bounds.width.into(), bounds.height.into()])
        .ok_or("missing overview camera")?;
    let [x, y, _, w] = camera.clip_position([1.0, 0.15, 0.0]);
    let blue = Point {
        x: bounds.x + bounds.width * (x / w + 1.0) * 0.5,
        y: bounds.y + bounds.height * (1.0 - y / w) * 0.5,
    };
    let contact = PointerContact {
        id: 8,
        primary: true,
        event: Default::default(),
    };
    for scene in [&mut overview_aot, &mut overview_runtime] {
        assert!(scene.press_contact(contact, blue, false));
        assert!(scene.finish_contact(contact, blue, true, false));
    }
    let selected = overview_aot.render(&mut renderer)?.to_vec();
    assert!(selected == overview_runtime.render(&mut renderer)?);
    assert_eq!(
        inspect(&overview_aot)?.0.text("selected-object"),
        Some("blue")
    );
    assert_eq!(
        inspect(&overview_runtime)?.0.text("selected-object"),
        Some("blue")
    );

    let filename = "tests/scene3d/scene3d_model.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        filename,
        Default::default(),
    )?;
    let (fixture, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        filename,
        None,
    )?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("models/studio.hdr"))
    );
    exercise_live_model(&mut renderer, &fixture)?;
    exercise_masked_material(&mut renderer, &fixture)?;
    exercise_blended_material(&mut renderer, &fixture)?;
    exercise_material_sides(&mut renderer, &fixture)?;
    exercise_pbr_materials(&mut renderer, &fixture)?;
    exercise_normal_maps(&mut renderer, &fixture)?;
    exercise_scene_lights(&mut renderer, &fixture)?;
    exercise_shadows(&mut renderer, &fixture)?;
    exercise_point_shadow_faces(&mut renderer, &fixture)?;
    exercise_directional_cascades(&mut renderer, &fixture)?;
    exercise_environment(&mut renderer, &fixture)?;
    exercise_hierarchy(&mut renderer, &fixture)?;
    exercise_named_cameras(&mut renderer, &fixture)?;
    exercise_mounted_lights(&mut renderer, &fixture)?;
    exercise_gltf_animation(&mut renderer, &fixture)?;
    exercise_skinning(&mut renderer, &fixture)?;
    exercise_morph_targets(&mut renderer, &fixture)?;
    exercise_morph_overrides(&mut renderer, &fixture)?;
    exercise_hit_lists(&mut renderer, &fixture)?;
    exercise_frustum_culling(&mut renderer, &fixture)?;
    exercise_posed_culling(&mut renderer, &fixture)?;
    exercise_lod(&mut renderer)
}

#[test]
fn typed_scene_requires_the_same_fields_for_drawing_and_picking() -> TestResult {
    let schema = "id: string, x: float, y: float, z: float, scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float, color: color";
    let body = r#"
        struct Bad { SCHEMA }
        export component Test inherits Window {
            property <[Bad]> room: [];
            BODY
        }
    "#;
    for use_site in [
        "SceneView3D { model: root.room; }",
        "out property <string> hit: Scene3D.pick(root.room, 0, 0, 8, Point2D.new(200px, 200px), Point2D.new(100px, 100px));",
    ] {
        let source = body.replace("SCHEMA", schema).replace("BODY", use_site);
        let error = xrack_compiler::compile(&source, "bad_scene_model.xr")
            .err()
            .expect("invalid model should produce a diagnostic");
        assert!(
            error.to_string().contains(
                "requires `mesh`, `mesh-asset`, a geometry record, or a collision-shapes list"
            ),
            "{error}"
        );
    }
    let complete = body
        .replace("SCHEMA", &format!("{schema}, mesh: string, parent: bool"))
        .replace("BODY", "SceneView3D { model: root.room; }");
    let invalid_parent = xrack_compiler::compile(&complete, "bad_scene_parent.xr")
        .err()
        .ok_or("accepted a non-string scene parent")?;
    assert!(
        invalid_parent
            .to_string()
            .contains("requires a string field named `parent`")
    );
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        "tests/scene3d/scene3d_model.xr",
        Default::default(),
    )?;
    let mlir = preview.module.to_mlir();
    let invalid = mlir.replacen(r"\22mesh\22", r"\22mesh-key\22", 1);
    assert_ne!(invalid, mlir);
    let error = xrack_interpreter::load_mlir(&invalid)
        .err()
        .ok_or("invalid raw scene model was accepted")?;
    let error = error.to_string();
    assert!(
        error.contains("mesh") && error.contains("geometry record"),
        "{error}"
    );
    Ok(())
}

#[test]
fn offscreen_points_round_trip_and_invalid_inputs_use_fallback() -> TestResult {
    use xrack_runtime::{Length, Point2D, Point3D, ProjectedPoint3D, scene3d};
    let viewport = Point2D::new(Length(300.0), Length(200.0));
    let camera = SceneCamera::new(25.0, -20.0, 9.0, [300.0, 200.0]).ok_or("orbit camera")?;
    let world = Point3D::new(15.0, 1.0, -4.0);
    let projected = camera.project(world);
    assert!(projected.valid && !projected.inside);
    let restored = camera
        .unproject(projected.point, projected.depth)
        .ok_or("offscreen inverse")?;
    assert!((restored.x - world.x).abs() < 1e-4);
    assert!((restored.y - world.y).abs() < 1e-4);
    assert!((restored.z - world.z).abs() < 1e-4);

    for world in [
        Point3D::new(0.0, 0.0, 9.0),
        Point3D::new(f64::INFINITY, 0.0, 0.0),
    ] {
        assert_eq!(
            scene3d::project(0.0, 0.0, 8.0, viewport, world),
            ProjectedPoint3D::default()
        );
    }
    assert_eq!(
        scene3d::unproject(0.0, 0.0, 8.0, viewport, projected.point, 0.0, world),
        world
    );
    assert_eq!(
        scene3d::unproject(
            0.0,
            0.0,
            8.0,
            Point2D::default(),
            projected.point,
            1.0,
            world
        ),
        world
    );
    Ok(())
}

#[test]
fn all_hits_keep_the_same_coplanar_priority_as_single_picking() -> TestResult {
    use xrack_runtime::{
        Color,
        scene3d::{
            MeshAlphaMode, MeshMaterial, MeshPart, MeshVertex, Ray3D, SceneObject, raycast,
            raycast_all,
        },
    };

    let layer = |id: &str, alpha_mode| -> TestResult<SceneObject> {
        let vertices =
            [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]].map(|position| MeshVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                uv: [0.0; 2],
                uv1: [0.0; 2],
                color: [1.0; 4],
            });
        let mesh = Mesh3D::imported(
            vertices.into(),
            Vec::new(),
            vec![MeshPart {
                lighting: Default::default(),
                topology: xrack_runtime::scene3d::MeshTopology::Triangles,
                vertices: 0..3,
                material: 0,
                volume_inverse: None,
            }],
            vec![MeshMaterial {
                point_size: 1.0,
                line_width: 1.0,
                opacity: 1.0,
                opacity_texture: None,
                invert_opacity_map_value: false,
                shader: None,
                channels: Default::default(),
                vertex_colors: true,
                vertex_masks: Default::default(),
                cull_mode: Default::default(),
                depth_draw_mode: Default::default(),
                blend_mode: Default::default(),
                base_color: [1.0; 4],
                alpha_mode,
                base_texture: None,
                base_item: None,
                pbr: None,
            }],
        )?;
        SceneObject::from_mesh(
            id.into(),
            mesh,
            [0.0; 3],
            [1.0; 3],
            [0.0; 3],
            Color(0xffffffff),
        )
        .ok_or_else(|| "invalid coplanar test layer".into())
    };
    let scene = [
        layer("blend-first", MeshAlphaMode::Blend)?,
        layer("opaque-first", MeshAlphaMode::Opaque)?,
        layer("opaque-second", MeshAlphaMode::Opaque)?,
        layer("blend-last", MeshAlphaMode::Blend)?,
    ];
    let ray = Ray3D::new([0.0, 0.0, 2.0], [0.0, 0.0, -1.0]).ok_or("invalid test ray")?;
    let hits = raycast_all(&scene, ray, 3.0);
    assert_eq!(
        hits.iter().map(|hit| hit.object_id).collect::<Vec<_>>(),
        ["opaque-first", "opaque-second", "blend-last", "blend-first"],
    );
    assert_eq!(
        raycast(&scene, ray, 3.0).map(|hit| hit.object_id),
        Some(hits[0].object_id)
    );
    Ok(())
}

#[test]
fn nearest_geometry_can_occlude_a_pick() -> TestResult {
    use xrack_runtime::{
        Color, Length, Point2D,
        scene3d::{SceneObject, pick_objects},
    };
    let cube = |id, z| {
        SceneObject::cuboid(id, [0.0, 0.0, z], [1.0; 3], [0.0; 3], Color(0x00ff00ff))
            .ok_or("valid box")
    };
    let viewport = Point2D::new(Length(200.0), Length(200.0));
    let center = Point2D::new(Length(100.0), Length(100.0));
    assert_eq!(
        pick_objects(
            &[cube("back", 0.0)?, cube("front", 2.0)?],
            0.0,
            0.0,
            8.0,
            viewport,
            center
        ),
        "front"
    );
    assert_eq!(
        pick_objects(
            &[cube("", 2.0)?, cube("back", 0.0)?],
            0.0,
            0.0,
            8.0,
            viewport,
            center
        ),
        ""
    );
    Ok(())
}

#[test]
fn controller_touchpoints_route_to_live_panels_with_stable_contacts_and_ordered_handoff()
-> TestResult {
    use item_texture_ui::ControllerTouchDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{
        CheckState, DialInputMode, Length, ListModel, Point2D, PointerButton, PointerEvent,
    };

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ControllerTouchDemo")?;
    let app = ControllerTouchDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut other) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak.upgrade().ok_or("missing controller touch demo")?;

    struct Views<'a> {
        aot: &'a mut PreviewScene,
        interpreted: &'a mut PreviewScene,
        gpu: &'a mut Renderer,
        other: &'a mut Renderer,
    }
    impl Views<'_> {
        fn frame(&mut self) -> TestResult<Vec<u8>> {
            let png = self.aot.render_animated(self.gpu)?.to_vec();
            assert!(png == self.interpreted.render_animated(self.other)?);
            Ok(png)
        }
        fn click(&mut self, point: Point) {
            self.aot.click(point);
            self.interpreted.click(point);
        }
    }
    let mut views = Views {
        aot: &mut aot,
        interpreted: &mut interpreted,
        gpu: &mut gpu,
        other: &mut other,
    };
    let set = |app: &mut ControllerTouchDemo,
               source: &str,
               position: Point2D,
               id: i64,
               pressed: bool|
     -> TestResult {
        app.set_command_source(source.into());
        app.set_command_position(position);
        app.set_command_id(id);
        app.set_command_pressed(pressed);
        dynamic.set("command-source", Value::String(source.into()))?;
        dynamic.set("command-position", Value::Point2D(position))?;
        dynamic.set("command-id", Value::Int(id))?;
        dynamic.set("command-pressed", Value::Bool(pressed))?;
        Ok(())
    };
    let inject = Point { x: 90.0, y: 251.0 };
    let ray = Point { x: 280.0, y: 251.0 };
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let parity = |app: &ControllerTouchDemo| -> TestResult {
        for (key, value) in [
            ("left-count", Value::Int(app.get_left_count())),
            ("button-downs", Value::Int(app.get_button_downs())),
            ("button-ups", Value::Int(app.get_button_ups())),
            ("button-cancels", Value::Int(app.get_button_cancels())),
            ("button-clicks", Value::Int(app.get_button_clicks())),
            ("button-pressed", Value::Bool(app.get_button_pressed())),
            ("left-level", Value::Float(app.get_left_level())),
            ("left-thumb", Value::Float(app.get_left_thumb())),
            ("left-lower", Value::Float(app.get_left_lower())),
            ("left-upper", Value::Float(app.get_left_upper())),
            ("left-lower-thumb", Value::Float(app.get_left_lower_thumb())),
            ("left-upper-thumb", Value::Float(app.get_left_upper_thumb())),
            ("left-tuning", Value::Float(app.get_left_tuning())),
            ("left-survey", Value::CheckState(app.get_left_survey())),
            (
                "left-survey-last",
                Value::CheckState(app.get_left_survey_last()),
            ),
            (
                "left-survey-changes",
                Value::Int(app.get_left_survey_changes()),
            ),
            ("left-profile", Value::Int(app.get_left_profile())),
            (
                "left-profile-changes",
                Value::Int(app.get_left_profile_changes()),
            ),
            ("left-switch-on", Value::Bool(app.get_left_switch_on())),
            (
                "left-switch-changes",
                Value::Int(app.get_left_switch_changes()),
            ),
            ("right-switch-on", Value::Bool(app.get_right_switch_on())),
            (
                "right-switch-changes",
                Value::Int(app.get_right_switch_changes()),
            ),
            ("right-level", Value::Float(app.get_right_level())),
            ("right-thumb", Value::Float(app.get_right_thumb())),
            ("right-count", Value::Int(app.get_right_count())),
            ("left-downs", Value::Int(app.get_left_downs())),
            ("left-ups", Value::Int(app.get_left_ups())),
            ("left-cancels", Value::Int(app.get_left_cancels())),
            ("left-clicks", Value::Int(app.get_left_clicks())),
            ("right-downs", Value::Int(app.get_right_downs())),
            ("right-ups", Value::Int(app.get_right_ups())),
            ("right-cancels", Value::Int(app.get_right_cancels())),
            ("right-clicks", Value::Int(app.get_right_clicks())),
            ("last-left", Value::Point2D(app.get_last_left())),
            ("last-right", Value::Point2D(app.get_last_right())),
            ("last-event", Value::String(app.get_last_event())),
            ("previous-event", Value::String(app.get_previous_event())),
        ] {
            assert_eq!(dynamic.get(key)?, value, "{key}");
        }
        for (key, points) in [
            ("left-touches", app.get_left_touches()),
            ("right-touches", app.get_right_touches()),
        ] {
            let Value::TouchPoints(model) = dynamic.get(key)? else {
                return Err(format!("{key} must be touch points").into());
            };
            assert_eq!(points, model.snapshot_untracked(), "{key}");
        }
        Ok(())
    };

    let idle = views.frame()?;
    let send = |views: &mut Views<'_>,
                app: &mut ControllerTouchDemo,
                source,
                position,
                id,
                pressed|
     -> TestResult<Vec<u8>> {
        set(app, source, position, id, pressed)?;
        views.click(inject);
        let image = views.frame()?;
        parity(app)?;
        Ok(image)
    };
    assert!(
        send(
            &mut views,
            &mut app,
            "controller-left",
            point(40.0, 28.0),
            1,
            true
        )? != idle
    );
    assert_eq!((app.get_left_count(), app.get_left_downs()), (1, 1));
    let Value::TouchPoints(touch_model) = dynamic.get("left-touches")? else {
        return Err("missing the live touch model".into());
    };
    let first_key = touch_model.row_key(0);
    let first_id = app.get_left_touches()[0].id;

    send(
        &mut views,
        &mut app,
        "controller-left",
        point(94.0, 52.0),
        2,
        true,
    )?;
    assert_eq!((app.get_left_count(), app.get_left_downs()), (2, 2));
    assert_ne!(app.get_left_touches()[1].id, first_id);
    assert!(first_id >= xrack_runtime::FIRST_SCENE_TOUCH_FINGER_ID);
    send(
        &mut views,
        &mut app,
        "controller-left",
        point(54.0, 30.0),
        1,
        true,
    )?;
    assert_eq!(touch_model.row_key(0), first_key);
    let moved = app.get_left_touches()[0];
    assert_eq!(
        (
            moved.id,
            moved.x.0,
            moved.y.0,
            moved.start_x.0,
            moved.start_y.0
        ),
        (first_id, 54.0, 30.0, 40.0, 28.0)
    );

    send(
        &mut views,
        &mut app,
        "controller-right",
        point(24.0, 62.0),
        1,
        true,
    )?;
    assert_eq!((app.get_left_count(), app.get_right_count()), (1, 1));
    assert_eq!(
        (
            app.get_left_ups(),
            app.get_right_downs(),
            app.get_left_clicks()
        ),
        (1, 1, 0)
    );
    assert_eq!(app.get_previous_event(), "left-up");
    assert_eq!(app.get_last_event(), "right-down");

    send(&mut views, &mut app, "", point(0.0, 0.0), 2, false)?;
    assert_eq!(
        (
            app.get_left_count(),
            app.get_left_ups(),
            app.get_left_clicks()
        ),
        (0, 2, 0)
    );
    send(
        &mut views,
        &mut app,
        "controller-right",
        point(209.0, 62.0),
        1,
        true,
    )?;
    let outside = app.get_right_touches()[0];
    assert_eq!(app.get_right_count(), 1);
    assert!(!outside.inside);
    assert_eq!(outside.x, Length(209.0));

    app.set_right_visible(false);
    dynamic.set("right-visible", Value::Bool(false))?;
    views.frame()?;
    parity(&app)?;
    assert_eq!((app.get_right_count(), app.get_right_cancels()), (0, 1));
    assert_eq!(app.get_last_event(), "right-cancel");
    app.set_right_visible(true);
    dynamic.set("right-visible", Value::Bool(true))?;
    views.frame()?;

    set(&mut app, "", point(0.0, 0.0), 7, true)?;
    views.click(ray);
    views.frame()?;
    parity(&app)?;
    let hit = app.get_last_left();
    assert!(
        (hit.x.0 - 87.0).abs() < 0.03 && (hit.y.0 - 51.0).abs() < 0.03,
        "{hit:?}"
    );
    assert_eq!(app.get_left_count(), 1);
    let contact = PointerContact {
        id: 27,
        primary: true,
        event: PointerEvent {
            is_touch: true,
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let screen = Point { x: 171.0, y: 110.0 };
    assert!(views.aot.press_contact(contact, screen, false));
    assert!(views.interpreted.press_contact(contact, screen, false));
    let points = app.get_left_touches();
    assert_eq!(app.get_left_count(), 2);
    assert!(points[0].id >= xrack_runtime::FIRST_SCENE_TOUCH_FINGER_ID);
    assert!((1..xrack_runtime::FIRST_SCENE_TOUCH_FINGER_ID).contains(&points[1].id));
    views.aot.finish_contact(contact, screen, false, true);
    views
        .interpreted
        .finish_contact(contact, screen, false, true);
    assert_eq!((app.get_left_count(), app.get_left_cancels()), (1, 1));
    set(&mut app, "", point(0.0, 0.0), 7, false)?;
    views.click(ray);
    views.frame()?;
    parity(&app)?;
    assert_eq!((app.get_left_count(), app.get_left_clicks()), (0, 1));

    set(&mut app, "", point(0.0, 0.0), 8, true)?;
    views.click(ray);
    views.frame()?;
    assert_eq!(app.get_left_count(), 1);
    app.set_view_enabled(false);
    dynamic.set("view-enabled", Value::Bool(false))?;
    views.frame()?;
    parity(&app)?;
    assert_eq!((app.get_left_count(), app.get_left_cancels()), (0, 2));
    app.set_view_enabled(true);
    app.set_controls_mode(true);
    dynamic.set("view-enabled", Value::Bool(true))?;
    dynamic.set("controls-mode", Value::Bool(true))?;
    let neutral = views.frame()?;
    set(&mut app, "", point(0.0, 0.0), 19, true)?;
    views.click(ray);
    let button_pressed = views.frame()?;
    parity(&app)?;
    assert!(app.get_button_pressed());
    assert_eq!(app.get_button_downs(), 1);
    assert_ne!(
        button_pressed, neutral,
        "synthetic press paints the button inside the texture"
    );
    set(&mut app, "", point(0.0, 0.0), 19, false)?;
    views.click(ray);
    views.frame()?;
    parity(&app)?;
    assert!(!app.get_button_pressed());
    assert_eq!((app.get_button_ups(), app.get_button_clicks()), (1, 1));

    send(
        &mut views,
        &mut app,
        "controller-left",
        point(65.0, 24.0),
        20,
        true,
    )?;
    assert!(app.get_button_pressed());
    send(
        &mut views,
        &mut app,
        "controller-left",
        point(15.0, 46.0),
        20,
        true,
    )?;
    assert!(!app.get_button_pressed());
    send(
        &mut views,
        &mut app,
        "controller-left",
        point(15.0, 46.0),
        20,
        false,
    )?;
    assert_eq!(
        (
            app.get_button_ups(),
            app.get_button_cancels(),
            app.get_button_clicks()
        ),
        (1, 1, 1)
    );

    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.01, "{actual} vs {expected}");
    };
    send(
        &mut views,
        &mut app,
        "controller-left",
        point(49.0, 70.0),
        21,
        true,
    )?;
    send(
        &mut views,
        &mut app,
        "controller-right",
        point(49.0, 70.0),
        22,
        true,
    )?;
    near(app.get_left_thumb(), 0.20);
    let initial_thumb = views.frame()?;
    let preview = send(
        &mut views,
        &mut app,
        "controller-left",
        point(126.0, 70.0),
        21,
        true,
    )?;
    assert_ne!(
        initial_thumb, preview,
        "delayed slider preview must paint through the retained texture"
    );
    near(app.get_left_level(), 20.0);
    near(app.get_left_thumb(), 0.20 + 77.0 / 134.0);
    send(
        &mut views,
        &mut app,
        "controller-right",
        point(86.0, 70.0),
        22,
        true,
    )?;
    near(app.get_right_level(), 20.0);
    near(app.get_right_thumb(), 0.20 + 37.0 / 134.0);
    near(app.get_left_thumb(), 0.20 + 77.0 / 134.0);
    send(
        &mut views,
        &mut app,
        "controller-left",
        point(126.0, 70.0),
        21,
        false,
    )?;
    near(app.get_left_level(), 20.0 + 7700.0 / 134.0);
    near(app.get_right_level(), 20.0);
    near(app.get_right_thumb(), 0.20 + 37.0 / 134.0);

    app.set_right_visible(false);
    dynamic.set("right-visible", Value::Bool(false))?;
    views.frame()?;
    app.set_right_visible(true);
    dynamic.set("right-visible", Value::Bool(true))?;
    views.frame()?;
    parity(&app)?;
    near(app.get_right_level(), 20.0);
    near(app.get_right_thumb(), 0.20);
    app.set_slider_live(true);
    dynamic.set("slider-live", Value::Bool(true))?;
    send(
        &mut views,
        &mut app,
        "controller-right",
        point(97.0, 70.0),
        23,
        true,
    )?;
    near(app.get_right_level(), 7700.0 / 134.0);
    send(
        &mut views,
        &mut app,
        "controller-right",
        point(210.0, 70.0),
        23,
        true,
    )?;
    near(app.get_right_level(), 100.0);
    send(
        &mut views,
        &mut app,
        "controller-right",
        point(210.0, 70.0),
        23,
        false,
    )?;
    near(app.get_right_level(), 100.0);

    app.set_advanced_ranges(true);
    app.set_slider_live(false);
    dynamic.set("advanced-ranges", Value::Bool(true))?;
    dynamic.set("slider-live", Value::Bool(false))?;
    views.frame()?;
    let left = |views: &mut Views<'_>, app: &mut ControllerTouchDemo, x, y, id, pressed| {
        send(views, app, "controller-left", point(x, y), id, pressed)
    };
    let grabbed = left(&mut views, &mut app, 62.0, 23.0, 24, true)?;
    near(app.get_left_lower_thumb(), 0.30);
    let moved = left(&mut views, &mut app, 87.0, 23.0, 24, true)?;
    assert_ne!(
        grabbed, moved,
        "preview moves the lower thumb on the 3D panel"
    );
    near(app.get_left_lower(), 30.0);
    near(app.get_left_lower_thumb(), 0.30 + 25.0 / 134.0);
    near(app.get_left_upper_thumb(), 0.70);
    left(&mut views, &mut app, 87.0, 23.0, 24, false)?;
    near(app.get_left_lower(), 30.0 + 2500.0 / 134.0);
    near(app.get_left_upper(), 70.0);

    // Equal handles wait for directional touch slop before choosing one.
    app.set_left_lower(50.0);
    app.set_left_upper(50.0);
    dynamic.set("left-lower", Value::Float(50.0))?;
    dynamic.set("left-upper", Value::Float(50.0))?;
    views.frame()?;
    left(&mut views, &mut app, 87.0, 23.0, 25, true)?;
    left(&mut views, &mut app, 90.0, 23.0, 25, true)?;
    near(app.get_left_lower_thumb(), 0.50);
    near(app.get_left_upper_thumb(), 0.50);
    left(&mut views, &mut app, 117.0, 23.0, 25, true)?;
    near(app.get_left_lower_thumb(), 0.50);
    near(app.get_left_upper_thumb(), 0.50 + 30.0 / 134.0);
    left(&mut views, &mut app, 117.0, 23.0, 25, false)?;
    near(app.get_left_upper(), 50.0 + 3000.0 / 134.0);

    left(&mut views, &mut app, 87.0, 23.0, 26, true)?;
    left(&mut views, &mut app, 57.0, 23.0, 26, true)?;
    near(app.get_left_lower_thumb(), 0.50 - 30.0 / 134.0);
    app.set_view_enabled(false);
    dynamic.set("view-enabled", Value::Bool(false))?;
    views.frame()?;
    parity(&app)?;
    near(app.get_left_lower(), 50.0);
    near(app.get_left_lower_thumb(), 0.50);
    app.set_view_enabled(true);
    dynamic.set("view-enabled", Value::Bool(true))?;
    views.frame()?;

    // The dial keeps tracking beyond its face and wraps at the end of travel.
    left(&mut views, &mut app, 35.0, 70.0, 27, true)?;
    near(app.get_left_tuning(), 50.0);
    left(&mut views, &mut app, 49.0, 70.0, 27, true)?;
    near(app.get_left_tuning(), 50.0 + 1400.0 / 47.0);
    left(&mut views, &mut app, 67.0, 70.0, 27, false)?;
    near(app.get_left_tuning(), 3200.0 / 47.0 - 50.0);
    app.set_dial_mode(DialInputMode::Circular);
    dynamic.set("dial-mode", Value::DialInputMode(DialInputMode::Circular))?;
    views.frame()?;
    left(&mut views, &mut app, 35.5, 54.0, 28, true)?;
    near(app.get_left_tuning(), 50.0);
    left(&mut views, &mut app, 52.0, 70.5, 28, false)?;
    near(app.get_left_tuning(), 75.0);
    app.set_dial_mode(DialInputMode::Vertical);
    dynamic.set("dial-mode", Value::DialInputMode(DialInputMode::Vertical))?;
    views.frame()?;
    left(&mut views, &mut app, 35.5, 72.0, 29, true)?;
    near(app.get_left_tuning(), 75.0);
    left(&mut views, &mut app, 35.5, 81.4, 29, false)?;
    near(app.get_left_tuning(), 55.0);

    app.set_slider_live(true);
    dynamic.set("slider-live", Value::Bool(true))?;
    views.frame()?;
    left(&mut views, &mut app, 42.0, 23.0, 30, true)?;
    near(app.get_left_lower(), 2200.0 / 134.0);
    left(&mut views, &mut app, 20.0, 23.0, 30, false)?;
    near(app.get_left_lower(), 0.0);

    app.set_toggles_mode(true);
    dynamic.set("toggles-mode", Value::Bool(true))?;
    views.frame()?;
    for (index, state) in [
        CheckState::PartiallyChecked,
        CheckState::Checked,
        CheckState::Unchecked,
    ]
    .into_iter()
    .enumerate()
    {
        let id = 31 + index as i64;
        assert_eq!(app.get_left_survey_changes(), index as i64);
        left(&mut views, &mut app, 32.0, 18.0, id, true)?;
        assert_eq!(app.get_left_survey_changes(), index as i64);
        left(&mut views, &mut app, 32.0, 18.0, id, false)?;
        assert_eq!(app.get_left_survey(), state);
        assert_eq!(app.get_left_survey_last(), state);
        assert_eq!(app.get_left_survey_changes(), index as i64 + 1);
    }
    left(&mut views, &mut app, 108.0, 48.0, 34, true)?;
    assert_eq!(app.get_left_profile(), 0);
    left(&mut views, &mut app, 108.0, 48.0, 34, false)?;
    assert_eq!(
        (app.get_left_profile(), app.get_left_profile_changes()),
        (1, 1)
    );
    left(&mut views, &mut app, 108.0, 48.0, 35, true)?;
    left(&mut views, &mut app, 108.0, 48.0, 35, false)?;
    assert_eq!(
        (app.get_left_profile(), app.get_left_profile_changes()),
        (1, 1)
    );

    // The rendered thumb tracks each sample while the bound value stays off.
    left(&mut views, &mut app, 22.0, 81.0, 36, true)?;
    let halfway = left(&mut views, &mut app, 31.0, 81.0, 36, true)?;
    let past_halfway = left(&mut views, &mut app, 35.0, 81.0, 36, true)?;
    assert_ne!(
        halfway, past_halfway,
        "the 3D panel paints intermediate thumb positions"
    );
    assert!(!app.get_left_switch_on());
    assert_eq!(app.get_left_switch_changes(), 0);
    let right = |views: &mut Views<'_>, app: &mut ControllerTouchDemo, x, pressed| {
        send(views, app, "controller-right", point(x, 81.0), 37, pressed)
    };
    right(&mut views, &mut app, 150.0, true)?;
    right(&mut views, &mut app, 137.0, true)?;
    assert!(!app.get_right_switch_on());
    left(&mut views, &mut app, 35.0, 81.0, 36, false)?;
    assert!(app.get_left_switch_on());
    assert_eq!(app.get_left_switch_changes(), 1);
    assert!(!app.get_right_switch_on());
    right(&mut views, &mut app, 137.0, false)?;
    assert!(app.get_right_switch_on());
    assert_eq!(app.get_right_switch_changes(), 1);

    left(&mut views, &mut app, 90.0, 81.0, 38, true)?;
    left(&mut views, &mut app, 90.0, 81.0, 38, false)?;
    assert!(!app.get_left_switch_on());
    assert_eq!(app.get_left_switch_changes(), 2);
    left(&mut views, &mut app, 22.0, 81.0, 39, true)?;
    left(&mut views, &mut app, 22.0, 92.0, 39, false)?;
    assert!(!app.get_left_switch_on());
    assert_eq!(app.get_left_switch_changes(), 2);

    left(&mut views, &mut app, 22.0, 81.0, 40, true)?;
    left(&mut views, &mut app, 35.0, 81.0, 40, true)?;
    app.set_toggles_enabled(false);
    dynamic.set("toggles-enabled", Value::Bool(false))?;
    views.frame()?;
    left(&mut views, &mut app, 35.0, 81.0, 40, false)?;
    assert!(!app.get_left_switch_on());
    assert_eq!(app.get_left_switch_changes(), 2);
    assert_eq!(app.get_left_survey_changes(), 3);
    Ok(())
}

#[test]
fn named_scene_captures_share_targets_and_invalidate_only_on_scene_input_changes() -> TestResult {
    use scene_capture_ui::SceneCaptureDemo;

    const NAME: &str = "examples/puzzle3d/scene_capture.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("scene_capture_display.wgsl"))
    );
    let dynamic = program.create("SceneCaptureDemo")?;
    let app = SceneCaptureDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<([[u8; 3]; 3], [u64; 4])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreter.render(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [(140, 70), (420, 70), (280, 210)].map(|(x, y)| {
            let start = (y * 560 + x) * 4;
            std::array::from_fn(|channel| raster.rgba[start + channel])
        });
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_reuses,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixels, work(&gpu)))
    };

    let (near, first) = draw()?;
    assert_eq!(near, [[227, 69, 64], [227, 69, 64], [81, 188, 131]]);
    assert_eq!(
        &first[..3],
        &[1, 1, 280 * 140 * 8],
        "both aliases share one HDR target"
    );
    assert_eq!(draw()?.1, first, "retained viewport");
    let mut app = weak.upgrade().ok_or("missing scene capture demo")?;

    app.set_exposure(0.4);
    dynamic.set("exposure", Value::Float(0.4))?;
    let (dim, reused) = draw()?;
    assert!(dim[0][0] < near[0][0]);
    assert_eq!(&dim[1..], &near[1..]);
    assert_eq!(reused, [first[0], first[1] + 2, first[2], first[3]]);

    app.set_exposure(1.0);
    app.set_feed_camera("far-eye".into());
    dynamic.set("exposure", Value::Float(1.0))?;
    dynamic.set("feed-camera", Value::String("far-eye".into()))?;
    let (far, changed) = draw()?;
    assert_eq!(far, [[57, 174, 240], [57, 174, 240], near[2]]);
    assert_eq!(changed[0], first[0] + 1);
    assert_eq!(&changed[2..], &first[2..]);

    app.set_feed_camera("near-eye".into());
    app.set_feed_layers(4);
    dynamic.set("feed-camera", Value::String("near-eye".into()))?;
    dynamic.set("feed-layers", Value::Int(4))?;
    let (other_layer, changed) = draw()?;
    assert_eq!(other_layer, [[255, 188, 66], [255, 188, 66], near[2]]);
    assert_eq!(changed[0], first[0] + 2);

    app.set_feed_layers(2);
    app.set_near_color(xrack_runtime::Color(0xb048deff));
    dynamic.set("feed-layers", Value::Int(2))?;
    dynamic.set("near-color", Value::Color(xrack_runtime::Color(0xb048deff)))?;
    let (new_color, changed) = draw()?;
    assert_eq!(new_color, [[176, 72, 222], [176, 72, 222], near[2]]);
    assert_eq!(changed[0], first[0] + 3);
    assert_eq!(changed[2], first[2]);

    app.set_feed_scale(0.75);
    dynamic.set("feed-scale", Value::Float(0.75))?;
    let (scaled, changed) = draw()?;
    assert_eq!(scaled, new_color);
    assert_eq!(changed[0], first[0] + 4);
    assert_eq!(changed[2], first[2] + 420 * 210 * 8);

    app.set_feed_camera("missing".into());
    dynamic.set("feed-camera", Value::String("missing".into()))?;
    let (missing, missing_work) = draw()?;
    assert_eq!(missing, [[66, 72, 82], [66, 72, 82], near[2]]);
    assert_eq!(missing_work, changed);

    app.set_feed_camera("near-eye".into());
    app.set_display_feeds(false);
    dynamic.set("feed-camera", Value::String("near-eye".into()))?;
    dynamic.set("display-feeds", Value::Bool(false))?;
    let (off, unrequested) = draw()?;
    assert_eq!(off, [[36, 58, 82], [36, 58, 82], near[2]]);
    assert_eq!(unrequested, changed);
    Ok(())
}
