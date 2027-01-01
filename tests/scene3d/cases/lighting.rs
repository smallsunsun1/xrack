use crate::*;

#[test]
fn per_light_ambient_respects_layers_scope_and_diffuse_materials_in_both_backends() -> TestResult {
    use light_ambient_ui::LightAmbientDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/light_ambient.xr";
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
    let dynamic = program.create("LightAmbientDemo")?;
    let generated = LightAmbientDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing ambient light component")?;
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
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "ambient light backend mismatch"
        );
        let image = xrack_assets::decode_png(png)?;
        let samples = [77, 184, 292, 399].map(|x| {
            let offset = (image.size[0] as usize * 100 + x) * 4;
            [
                image.rgba[offset],
                image.rgba[offset + 1],
                image.rgba[offset + 2],
            ]
        });
        Ok((samples, gpu.scene_mesh_uploads(), gpu.scene_shadow_passes()))
    };

    let (original, uploads, shadow_passes) = draw()?;
    assert!(
        original[0][2] > 180 && original[0][2] > original[0][0],
        "{original:?}"
    );
    assert!(
        original[1][0] > 180 && original[1][0] > original[1][2],
        "{original:?}"
    );
    assert_eq!(original[2], [0; 3], "metal has no diffuse lobe");
    assert_eq!(shadow_passes, 0, "ambient-only lights need no maps");

    app.set_red_layer(false);
    dynamic.set("red-layer", Value::Bool(false))?;
    let (without_red, reused, _) = draw()?;
    assert_eq!(without_red, [original[0], [0; 3], [0; 3], original[3]]);
    assert_eq!(reused, uploads);

    app.set_red_layer(true);
    dynamic.set("red-layer", Value::Bool(true))?;
    app.set_swap_scope(true);
    dynamic.set("swap-scope", Value::Bool(true))?;
    let (merged, reused, _) = draw()?;
    assert!(merged[0][0] > original[0][0].saturating_add(50));
    assert_eq!(merged[1], [0; 3]);
    assert_eq!(reused, uploads);

    app.set_blue_fill(false);
    dynamic.set("blue-fill", Value::Bool(false))?;
    assert_eq!(draw()?.0, [original[1], [0; 3], [0; 3], original[3]]);

    app.set_whole_scene(true);
    dynamic.set("whole-scene", Value::Bool(true))?;
    let (combined, reused, shadow_passes) = draw()?;
    assert!(combined[0][1] > original[1][1]);
    assert!(combined[1][1] > 50);
    assert_eq!(combined[2..], original[2..]);
    assert_eq!(reused, uploads);
    assert_eq!(shadow_passes, 0);
    Ok(())
}

#[test]
fn screen_space_occlusion_matches_backends_and_reuses_unchanged_depth() -> TestResult {
    const NAME: &str = "examples/puzzle3d/occlusion.xr";
    const ANALYSIS_PIXELS: u64 = 240 * 124;
    const VIEW_BYTES: usize = 480 * 248 * 4;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("OcclusionDemo")?;
    let generated = occlusion_ui::OcclusionDemo::new();
    let weak = generated.as_weak();
    let mut dynamic_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot_view = PreviewScene::new(Box::new(generated));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        ao: bool,
        orthographic: bool,
        hdr: bool,
        glass: bool,
        strength: f64,
        radius: f64,
        rate: i64,
        dither: bool,
        softness: f64,
        ambient: f64,
        direct: f64,
        angle: f64,
    }
    let base = View {
        ao: false,
        orthographic: false,
        hdr: false,
        glass: false,
        strength: 0.95,
        radius: 1.35,
        rate: 2,
        dither: false,
        softness: 0.0,
        ambient: 1.2,
        direct: 0.2,
        angle: 30.0,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut aot = weak.upgrade().ok_or("missing generated occlusion demo")?;
        aot.set_ao(view.ao);
        aot.set_orthographic(view.orthographic);
        aot.set_hdr(view.hdr);
        aot.set_glass(view.glass);
        aot.set_strength(view.strength);
        aot.set_radius(view.radius);
        aot.set_sample_rate(view.rate);
        aot.set_dither(view.dither);
        aot.set_softness(view.softness);
        aot.set_ambient(view.ambient);
        aot.set_direct(view.direct);
        aot.set_angle(view.angle);
        for (name, value) in [
            ("ao", Value::Bool(view.ao)),
            ("orthographic", Value::Bool(view.orthographic)),
            ("hdr", Value::Bool(view.hdr)),
            ("glass", Value::Bool(view.glass)),
            ("strength", Value::Float(view.strength)),
            ("radius", Value::Float(view.radius)),
            ("sample-rate", Value::Int(view.rate)),
            ("dither", Value::Bool(view.dither)),
            ("softness", Value::Float(view.softness)),
            ("ambient", Value::Float(view.ambient)),
            ("direct", Value::Float(view.direct)),
            ("angle", Value::Float(view.angle)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot_view.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == dynamic_view.render(&mut renderer)?,
            "SSAO color pixels differ between AOT and interpreter"
        );
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [480, 344]);
        Ok((
            image,
            [
                after.occlusion_depth_draws - before.occlusion_depth_draws,
                after.occlusion_evaluations - before.occlusion_evaluations,
                after.occlusion_pixels - before.occlusion_pixels,
            ],
            [
                after.occlusion_sample_slots - before.occlusion_sample_slots,
                after.occlusion_softening_passes - before.occlusion_softening_passes,
            ],
        ))
    };
    let darkening = |previous: &xrack_assets::Raster, current: &xrack_assets::Raster| {
        let (from, _) = previous.rgba[..VIEW_BYTES].as_chunks::<4>();
        let (to, _) = current.rgba[..VIEW_BYTES].as_chunks::<4>();
        let delta = from
            .iter()
            .zip(to)
            .map(|(from, to)| from[0].saturating_sub(to[0]));
        delta.fold((0usize, 0u64), |(pixels, depth), value| {
            (pixels + usize::from(value >= 4), depth + u64::from(value))
        })
    };

    let (plain, off, _) = render(base)?;
    assert_eq!(off, [0, 0, 0]);
    let enabled = View { ao: true, ..base };
    let (occluded, first, initial_quality) = render(enabled)?;
    assert_eq!(initial_quality, [ANALYSIS_PIXELS * 16, 0]);
    assert_eq!(
        first,
        [1, 1, ANALYSIS_PIXELS],
        "the opaque instances share one depth draw"
    );
    let (dark_pixels, total) = darkening(&plain, &occluded);
    assert!(
        dark_pixels > 250,
        "localized occlusion affects {dark_pixels} pixels"
    );
    assert_eq!(
        &plain.rgba[..4],
        &occluded.rgba[..4],
        "background remains unchanged"
    );
    let (lighter, strength_only, _) = render(View {
        strength: 0.5,
        ..enabled
    })?;
    assert_eq!(strength_only, [0, 0, 0]);
    let (_, lighter_total) = darkening(&plain, &lighter);
    assert!(lighter_total > 0 && lighter_total < total);

    let higher = View { rate: 4, ..enabled };
    let (high, depth_reused, high_cost) = render(higher)?;
    assert_eq!(depth_reused, [0, 1, ANALYSIS_PIXELS]);
    assert_eq!(high_cost, [ANALYSIS_PIXELS * 32, 0]);
    assert!(high.rgba[..VIEW_BYTES] != occluded.rgba[..VIEW_BYTES]);

    let medium = View { rate: 3, ..higher };
    let (regular, _, middle_cost) = render(medium)?;
    assert_eq!(middle_cost, [ANALYSIS_PIXELS * 24, 0]);
    let jittered = View {
        dither: true,
        ..medium
    };
    let (dithered, depth_reused, dither_cost) = render(jittered)?;
    assert_eq!(depth_reused, [0, 1, ANALYSIS_PIXELS]);
    assert_eq!(dither_cost, [ANALYSIS_PIXELS * 24, 0]);
    assert!(dithered.rgba[..VIEW_BYTES] != regular.rgba[..VIEW_BYTES]);
    let (held, held_depth, held_cost) = render(jittered)?;
    assert_eq!(held_depth, [0; 3]);
    assert_eq!(held_cost, [0; 2]);
    assert!(held.rgba == dithered.rgba);

    let soft = View {
        softness: 50.0,
        ..jittered
    };
    let (softened, depth_reused, soften_cost) = render(soft)?;
    assert_eq!(
        depth_reused, [0; 3],
        "softness reuses depth and the raw AO map"
    );
    assert_eq!(soften_cost, [0, 1]);
    assert!(softened.rgba[..VIEW_BYTES] != dithered.rgba[..VIEW_BYTES]);
    assert_eq!(&softened.rgba[..4], &plain.rgba[..4]);
    let (less_soft, depth_reused, soften_cost) = render(View {
        softness: 15.0,
        ..soft
    })?;
    assert_eq!(depth_reused, [0; 3]);
    assert_eq!(soften_cost, [0, 1]);
    assert!(less_soft.rgba[..VIEW_BYTES] != softened.rgba[..VIEW_BYTES]);
    let (_, depth_reused, strength_cost) = render(View {
        softness: 15.0,
        strength: 0.5,
        ..soft
    })?;
    assert_eq!(depth_reused, [0; 3]);
    assert_eq!(strength_cost, [0; 2]);
    let (unfiltered, depth_reused, disable_cost) = render(jittered)?;
    assert_eq!(depth_reused, [0; 3]);
    assert_eq!(disable_cost, [0; 2]);
    assert!(unfiltered.rgba[..VIEW_BYTES] == dithered.rgba[..VIEW_BYTES]);

    let _ = render(enabled)?;
    let (_, light_only, _) = render(View {
        direct: 0.8,
        ..enabled
    })?;
    assert_eq!(light_only, [0, 0, 0]);
    let (narrow, radius_only, _) = render(View {
        radius: 0.65,
        ..enabled
    })?;
    assert_eq!(
        radius_only,
        [0, 1, ANALYSIS_PIXELS],
        "a new radius reuses camera depth"
    );
    assert!(darkening(&plain, &narrow).1 < total);
    let (_, camera_change, _) = render(View {
        angle: 46.0,
        ..enabled
    })?;
    assert_eq!(camera_change, first);

    let direct_only = View {
        ambient: 0.0,
        direct: 1.6,
        ..base
    };
    let (direct, _, _) = render(direct_only)?;
    let (direct_ao, no_ambient, _) = render(View {
        ao: true,
        ..direct_only
    })?;
    assert_eq!(no_ambient, [0, 0, 0]);
    assert!(direct.rgba[..VIEW_BYTES] == direct_ao.rgba[..VIEW_BYTES]);
    let (zero, bypassed, _) = render(View {
        strength: 0.0,
        ..enabled
    })?;
    assert_eq!(bypassed, [0, 0, 0]);
    assert!(plain.rgba[..VIEW_BYTES] == zero.rgba[..VIEW_BYTES]);

    let composite = View {
        orthographic: true,
        hdr: true,
        glass: true,
        ..base
    };
    let (unoccluded_hdr, _, _) = render(composite)?;
    let (occluded_hdr, hdr_stats, _) = render(View {
        ao: true,
        ..composite
    })?;
    assert_eq!(
        hdr_stats, first,
        "HDR/MSAA and transparent geometry share the viewport"
    );
    let (hdr_pixels, _) = darkening(&unoccluded_hdr, &occluded_hdr);
    assert!(
        hdr_pixels > 250,
        "orthographic occlusion affects {hdr_pixels} pixels"
    );
    eprintln!(
        "SSAO darkens {dark_pixels} perspective pixels and {hdr_pixels} orthographic HDR pixels; evaluates {ANALYSIS_PIXELS} half-resolution pixels"
    );
    Ok(())
}

#[test]
fn clearcoat_and_emission_match_in_aot_and_interpreted_materials() -> TestResult {
    const NAME: &str = "examples/puzzle3d/materials.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for file in ["coat-channels.png", "coat-normal.png"] {
        assert!(inputs.iter().any(|path| path.ends_with(file)), "{file}");
    }
    let baked = xrack_compiler::compile_preview(&source, NAME, Default::default())?;
    assert_eq!(
        baked
            .rust
            .to_string()
            .matches("MeshImage :: from_packed")
            .count(),
        2
    );

    let dynamic = program.create("MaterialDemo")?;
    let app = material_ui::MaterialDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut render = |hdr, shadows, yaw, filtered| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing material demo")?;
        app.set_hdr(hdr);
        app.set_shadows(shadows);
        app.set_light_yaw(yaw);
        app.set_filtered(filtered);
        for (name, value) in [
            ("hdr", Value::Bool(hdr)),
            ("shadows", Value::Bool(shadows)),
            ("light-yaw", Value::Float(yaw)),
            ("filtered", Value::Bool(filtered)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let pixel_data = generated.render(&mut renderer)?.to_vec();
        let draws = renderer.scene_draw_stats().color_draws - before.color_draws;
        assert!(pixel_data.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(app.get_picked(), "finish");
        assert_eq!(dynamic.get("picked")?, Value::String("finish".into()));
        Ok((
            xrack_assets::decode_png(&pixel_data)?,
            draws,
            renderer.scene_mesh_uploads(),
            renderer.scene_shadow_passes(),
        ))
    };

    let sample = |image: &xrack_assets::Raster, x: usize, y: usize| image.rgba[4 * (480 * y + x)];
    let (direct, draws, meshes, shadow_passes) = render(false, false, 0.0, false)?;
    assert_eq!(direct.size, [480, 300]);
    assert_eq!(draws, 6, "one color draw per material section");
    let matte = sample(&direct, 148, 82);
    let clearcoat = sample(&direct, 240, 82);
    let mask_left = sample(&direct, 313, 67);
    let mask_right = sample(&direct, 350, 67);
    let mask_bottom = sample(&direct, 313, 99);
    assert!(clearcoat > matte + 35, "matte={matte}, coat={clearcoat}");
    assert!(
        mask_left > mask_right + 5,
        "R controls coat amount: R=1 {mask_left}, R=0 {mask_right}"
    );
    assert_ne!(mask_bottom, mask_left, "G controls coat roughness");

    let (hdr, hdr_draws, hdr_meshes, _) = render(true, false, 0.0, false)?;
    assert_eq!(hdr_draws, draws);
    assert_eq!(hdr_meshes, meshes);
    let regular = sample(&hdr, 148, 166);
    let emissive = sample(&hdr, 240, 166);
    assert!(
        emissive > regular + 35,
        "core={regular}, extended={emissive}"
    );

    let (from_left, _, left_meshes, _) = render(false, false, -40.0, false)?;
    let (from_right, _, right_meshes, _) = render(false, false, 40.0, false)?;
    let (_, shadowed_draws, shadow_meshes, next_shadows) = render(false, true, 40.0, false)?;
    assert_eq!(left_meshes, meshes);
    assert_eq!(right_meshes, meshes);
    assert_eq!(shadow_meshes, meshes);
    assert_eq!(shadowed_draws, draws);
    assert!(
        next_shadows > shadow_passes,
        "coat and masked shadows coexist"
    );
    let mapped = [sample(&from_left, 332, 165), sample(&from_right, 332, 165)];
    assert!(
        i16::from(mapped[0]) - i16::from(mapped[1]) > 18,
        "the mirrored coat coordinates reflect the light from the left: {mapped:?}"
    );

    let (filtered_normal, filtered_draws, filtered_meshes, _) = render(false, false, -40.0, true)?;
    assert_eq!(filtered_draws, draws);
    assert_eq!(filtered_meshes, meshes);
    assert_eq!(
        sample(&filtered_normal, 148, 82),
        sample(&from_left, 148, 82)
    );
    let mapped_changes = (139..190)
        .flat_map(|y| (298..365).map(move |x| (x, y)))
        .filter(|&(x, y)| sample(&filtered_normal, x, y) != sample(&from_left, x, y))
        .count();
    assert!(
        mapped_changes > 0,
        "the alpha-masked coat normal map participates in AA"
    );
    eprintln!("specular AA changed {mapped_changes} mapped clearcoat pixels");

    for scene in [&generated, &interpreted] {
        let (node, _) = inspect(scene)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) = node.properties.get("model")
        else {
            return Err("missing prepared clearcoat model".into());
        };
        let materials = objects[0].mesh.materials();
        assert_eq!(materials.len(), 6);
        let pbr = materials[5].pbr.as_ref().ok_or("missing PBR material")?;
        let base = pbr.normal_map.as_ref().ok_or("missing base normal")?;
        let coat = pbr.clearcoat.as_ref().ok_or("missing clearcoat")?;
        let normal = coat.normal_map.as_ref().ok_or("missing clearcoat normal")?;
        assert_eq!([base.texture.uv_slot, normal.texture.uv_slot], [0, 1]);
        assert!(std::sync::Arc::ptr_eq(
            &base.texture.image,
            &normal.texture.image
        ));
        let emissive = materials[4]
            .pbr
            .as_ref()
            .ok_or("missing emission")?
            .emissive;
        assert!((emissive[0] - 1.7).abs() < 0.001);
    }
    eprintln!(
        "Clearcoat swatch red channels (matte / coated / masked R=1 / R=0): {matte} / {clearcoat} / {mask_left} / {mask_right}; HDR emission {regular} / {emissive}; shifted normal {mapped:?}"
    );
    Ok(())
}

#[test]
fn node_look_at_moves_geometry_children_and_mounted_lights_in_both_backends() -> TestResult {
    use camera_aim_ui::LookAtDemo;
    use xrack_runtime::{Point3D, Vector3D, scene3d::SceneLightSource};

    const NAME: &str = "examples/puzzle3d/camera_aim.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("LookAtDemo")?;
    let app = LookAtDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let difference =
        |from: Point3D, to: Point3D| Vector3D::new(to.x - from.x, to.y - from.y, to.z - from.z);
    let length = |v: Vector3D| v.x.hypot(v.y).hypot(v.z);
    let aligned = |a: Vector3D, b: Vector3D| {
        let cosine = (a.x * b.x + a.y * b.y + a.z * b.z) / (length(a) * length(b));
        assert!(
            cosine > 0.99999,
            "angle mismatch for {a:?}, {b:?}: {cosine}"
        );
    };
    let mut render = |target: Point3D,
                      target_id: &str,
                      visible,
                      mirror,
                      reciprocal|
     -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing look-at demo")?;
        app.set_beacon(target);
        app.set_target_id(target_id.into());
        app.set_beacon_visible(visible);
        app.set_mirror(mirror);
        app.set_reciprocal(reciprocal);
        for (property, value) in [
            ("beacon", Value::Point3D(target)),
            ("target-id", target_id.to_owned().into()),
            ("beacon-visible", visible.into()),
            ("mirror", mirror.into()),
            ("reciprocal", reciprocal.into()),
        ] {
            dynamic.set(property, value)?;
        }
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "look-at mismatch for {target_id} at {target:?}, visible={visible}, mirror={mirror}, reciprocal={reciprocal}"
        );
        let pivot = app.get_world_pivot();
        let tip = app.get_tip_world();
        let forward = app.get_world_forward();
        let tip_hit = app.get_tip_hit();
        assert_eq!(tip_hit.object_id, "tip");
        assert_eq!(dynamic.get("world-pivot")?, Value::Point3D(pivot));
        assert_eq!(dynamic.get("tip-world")?, Value::Point3D(tip));
        assert_eq!(dynamic.get("world-forward")?, Value::Vector3D(forward));
        assert_eq!(dynamic.get("tip-hit")?, Value::Hit3D(tip_hit));
        let (node, _) = inspect(&aot)?;
        let (
            Some(xrack_runtime::PropertyRef::SceneObjects(model)),
            Some(xrack_runtime::PropertyRef::SceneLights(lights)),
        ) = (node.properties.get("model"), node.properties.get("lights"))
        else {
            return Err("the viewer did not publish its model and attached light".into());
        };
        let lights = lights.resolve(Some(model));
        let Some(SceneLightSource::Spot { toward_light, .. }) =
            lights.first().map(|light| light.source)
        else {
            return Err("the mounted spotlight did not resolve".into());
        };
        let [x, y, z] = toward_light.map(|v| -f64::from(v));
        aligned(forward, Vector3D::new(x, y, z));
        if reciprocal {
            aligned(app.get_beacon_forward(), difference(target, pivot));
        }
        Ok((png, pivot, tip, forward, renderer.scene_mesh_uploads()))
    };
    let first_target = Point3D::new(1.5, 0.75, -1.4);
    let (authored, original_pivot, original_tip, original_forward, _) =
        render(first_target, "", true, false, false)?;
    let (aimed, pivot, tip, forward, uploads) = render(first_target, "beacon", true, false, true)?;
    assert_ne!(authored, aimed);
    assert!(length(difference(original_pivot, pivot)) < 0.00001);
    aligned(forward, difference(pivot, first_target));
    aligned(difference(pivot, tip), difference(pivot, first_target));
    let inherited_length = length(difference(original_pivot, original_tip));
    assert!((length(difference(pivot, tip)) - inherited_length).abs() < 0.00001);

    let second_target = Point3D::new(-0.6, 1.45, 2.2);
    let (moved, pivot, tip, forward, reused) = render(second_target, "beacon", true, false, false)?;
    assert_ne!(aimed, moved);
    assert_eq!(uploads, reused);
    aligned(forward, difference(pivot, second_target));
    aligned(difference(pivot, tip), difference(pivot, second_target));

    let (_, pivot, tip, forward, _) = render(second_target, "beacon", true, true, false)?;
    aligned(forward, difference(pivot, second_target));
    aligned(difference(pivot, tip), difference(pivot, second_target));
    assert!((length(difference(pivot, tip)) - inherited_length).abs() < 0.00001);
    for (target, id, visible) in [
        (first_target, "tip", true),
        (first_target, "missing", true),
        (first_target, "beacon", false),
        (original_pivot, "beacon", true),
    ] {
        let (_, _, tip, forward, _) = render(target, id, visible, false, false)?;
        assert_eq!(original_tip, tip);
        assert_eq!(original_forward, forward);
    }
    Ok(())
}

#[test]
fn floating_viewport_outputs_preserve_radiance_and_resolve_display_on_demand() -> TestResult {
    use viewport_format_ui::ViewportFormatDemo;

    const NAME: &str = "examples/puzzle3d/viewport_format.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ViewportFormatDemo")?;
    let app = ViewportFormatDemo::new();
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
    let float32 = wgpu::TextureFormat::Rgba32Float
        .guaranteed_format_features(aot_gpu.device.features())
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
    let mut frame = |resolves| -> TestResult<_> {
        let before = [
            aot_gpu.scene_draw_stats(),
            interpreted_gpu.scene_draw_stats(),
        ];
        let png = aot.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreted_gpu)?);
        let stats = [
            aot_gpu.scene_draw_stats(),
            interpreted_gpu.scene_draw_stats(),
        ];
        for (before, after) in before.into_iter().zip(stats) {
            assert_eq!(
                after.viewport_display_resolves - before.viewport_display_resolves,
                resolves
            );
            assert_eq!(after.viewport_inline_renders, 0);
        }
        Ok((xrack_assets::decode_png(png)?.rgba, stats[0]))
    };
    let pixel = |rgba: &[u8], x: usize| -> [u8; 4] {
        let offset = (272 * 64 + x) * 4;
        std::array::from_fn(|channel| rgba[offset + channel])
    };
    let near = |actual: [u8; 4], expected: [u8; 4]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{actual:?} vs {expected:?}"
        );
    };
    let mut app = weak.upgrade().ok_or("missing viewport format demo")?;
    app.set_hidden(true);
    dynamic.set("hidden", true.into())?;
    app.set_show_image(false);
    dynamic.set("show-image", false.into())?;
    let (hidden, stats) = frame(0)?;
    assert_eq!(stats.viewport_renders, 2);
    assert_eq!(pixel(&hidden, 48), [0, 0, 0, 255]);
    assert_eq!(pixel(&hidden, 136), [0, 0, 0, 255]);
    let hdr = [152, 71, 16, 255];
    let sdr = [137, 71, 16, 255];
    near(pixel(&hidden, 224), hdr);

    app.set_hidden(false);
    dynamic.set("hidden", false.into())?;
    app.set_show_image(true);
    dynamic.set("show-image", true.into())?;
    let (visible, stats) = frame(1)?;
    assert_eq!(
        stats.viewport_renders, 2,
        "compositing reuses the existing scene"
    );
    near(pixel(&visible, 48), [128, 68, 19, 255]);
    near(pixel(&visible, 136), pixel(&visible, 48));
    near(pixel(&visible, 224), hdr);
    assert_eq!(frame(0)?.0, visible);

    app.set_format("rgba8".into());
    dynamic.set("format", "rgba8".to_owned().into())?;
    let (rgba8, _) = frame(0)?;
    near(pixel(&rgba8, 48), pixel(&visible, 48));
    near(pixel(&rgba8, 224), sdr);

    app.set_format("rgba32f".into());
    dynamic.set("format", "rgba32f".to_owned().into())?;
    let (rgba32f, _) = frame(u64::from(float32))?;
    near(pixel(&rgba32f, 224), if float32 { hdr } else { sdr });

    app.set_format("rgba16f".into());
    dynamic.set("format", "rgba16f".to_owned().into())?;
    app.set_mips(true);
    dynamic.set("mips", true.into())?;
    let (mips, stats) = frame(0)?;
    assert!(stats.item_texture_mip_passes > 1);
    near(pixel(&mips, 224), hdr);
    assert_eq!(frame(0)?.0, mips);
    Ok(())
}

#[test]
fn dielectric_materials_apply_ior_specular_maps_and_metallic_weight_in_both_backends() -> TestResult
{
    const NAME: &str = "examples/puzzle3d/dielectric.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, resources) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        resources
            .iter()
            .any(|resource| resource.ends_with("dielectric.gltf"))
    );
    let compiled = xrack_compiler::compile_preview(&source, NAME, Default::default())?;
    assert_eq!(
        compiled
            .rust
            .to_string()
            .matches("MeshImage :: from_packed")
            .count(),
        1
    );
    let dynamic = program.create("DielectricDemo")?;
    let app = dielectric_ui::DielectricDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut render = |studio: bool, yaw: f64| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing dielectric demo")?;
        app.set_studio(studio);
        app.set_light_yaw(yaw);
        dynamic.set("studio", Value::Bool(studio))?;
        dynamic.set("light-yaw", Value::Float(yaw))?;
        let before = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(after.color_draws - before.color_draws, 8);
        assert_eq!(after.hdr_resolves - before.hdr_resolves, u64::from(studio));
        Ok((
            xrack_assets::decode_png(&png)?,
            renderer.scene_mesh_uploads(),
        ))
    };
    let (direct, uploads) = render(false, 0.0)?;
    let (rotated, next_uploads) = render(false, 15.0)?;
    let (probe, probe_uploads) = render(true, 0.0)?;
    assert_eq!(uploads, next_uploads);
    assert_eq!(uploads, probe_uploads);
    let pixel = |frame: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        let start = 4 * (480 * y + x);
        [
            frame.rgba[start],
            frame.rgba[start + 1],
            frame.rgba[start + 2],
        ]
    };
    let compare =
        |frame: &xrack_assets::Raster| [72, 184, 296, 408].map(|x| pixel(frame, x, 62)[0]);
    let ior = compare(&direct);
    let environment = compare(&probe);
    eprintln!(
        "IOR [1.5, 1.0, 2.42, 0] under direct and environment lighting: {ior:?}, {environment:?}"
    );
    for brightness in [ior, environment] {
        assert!(brightness[1] < brightness[0]);
        assert!(brightness[0] < brightness[2]);
        assert!(brightness[2] < brightness[3]);
    }
    assert_ne!(compare(&rotated), ior);
    for frame in [&direct, &probe] {
        let baseline = pixel(frame, 72, 62);
        let transparent_strength = pixel(frame, 52, 178);
        let colored = pixel(frame, 92, 178);
        let tint = pixel(frame, 184, 178);
        let total = |rgb: [u8; 3]| rgb.into_iter().map(u32::from).sum::<u32>();
        eprintln!(
            "specular map [zero strength, tinted, white reference]: {transparent_strength:?}, {colored:?}, {baseline:?}"
        );
        assert!(total(colored) > total(transparent_strength) + 20);
        // The HDR panorama is red-biased. The blue tint changes the B/R ratio
        // relative to the untinted material under the same radiance.
        assert!(
            u16::from(colored[2]) * u16::from(baseline[0])
                > u16::from(colored[0]) * u16::from(baseline[2])
        );
        assert!(tint[0] > tint[1].saturating_add(8), "{tint:?}");
        assert_eq!(
            pixel(frame, 296, 178),
            pixel(frame, 408, 178),
            "metallic=1 bypasses dielectric reflectance"
        );
    }
    let (node, _) = inspect(&aot)?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = node.properties.get("model") else {
        return Err("missing dielectric objects".into());
    };
    let dielectric = scene[0].mesh.materials()[4]
        .pbr
        .as_ref()
        .and_then(|pbr| pbr.dielectric.as_ref())
        .ok_or("missing specular maps")?;
    let strength = dielectric
        .specular_texture
        .as_ref()
        .ok_or("missing alpha map")?;
    let color = dielectric
        .color_texture
        .as_ref()
        .ok_or("missing color map")?;
    assert!(std::sync::Arc::ptr_eq(&strength.image, &color.image));
    assert_ne!(strength.transform, color.transform);
    Ok(())
}

#[test]
fn specular_aa_stabilizes_moving_highlights_and_preserves_unlit_pixels() -> TestResult {
    const NAME: &str = "examples/puzzle3d/specular_aa.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SpecularDemo")?;
    let app = specular_aa_ui::SpecularDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut render = |aa, studio, msaa, yaw| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing specular AA demo")?;
        app.set_filtered(aa);
        app.set_studio(studio);
        app.set_msaa(msaa);
        app.set_yaw(yaw);
        for (name, value) in [
            ("filtered", Value::Bool(aa)),
            ("studio", Value::Bool(studio)),
            ("msaa", Value::Bool(msaa)),
            ("yaw", Value::Float(yaw)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(app.get_picked(), "spheres");
        assert_eq!(dynamic.get("picked")?, Value::String("spheres".into()));
        assert_eq!(after.color_draws - before.color_draws, 3);
        assert_eq!(
            after.transparency_composites - before.transparency_composites,
            1
        );
        assert_eq!(after.hdr_resolves - before.hdr_resolves, 1);
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(msaa)
        );
        assert_eq!(after.supersample_resolves, before.supersample_resolves);
        Ok(xrack_assets::decode_png(&png)?)
    };
    let region = |frame: &xrack_assets::Raster, center: usize| -> Vec<u8> {
        (78..122)
            .flat_map(|y| (center - 17..center + 17).map(move |x| (x, y)))
            .map(|(x, y)| frame.rgba[4 * (400 * y + x)])
            .collect()
    };

    let mut peaks = [Vec::new(), Vec::new()];
    for step in 0..12 {
        let yaw = -4.0 + 0.71 * f64::from(step);
        let sharp = render(false, false, false, yaw)?;
        let filtered = render(true, false, false, yaw)?;
        for (sample, image) in peaks.iter_mut().zip([&sharp, &filtered]) {
            let max_red = |center| region(image, center).into_iter().max().unwrap_or(0);
            sample.push([max_red(133), max_red(200)]);
        }
        assert_eq!(region(&sharp, 267), region(&filtered, 267));
    }
    let variation = peaks.map(|values| {
        [0, 1].map(|column| {
            values
                .windows(2)
                .map(|pair| u32::from(pair[0][column].abs_diff(pair[1][column])))
                .sum::<u32>()
        })
    });
    eprintln!("highlight peak variation [metal, clearcoat]: {variation:?}");
    for (sharp, filtered) in variation[0].into_iter().zip(variation[1]) {
        assert!(filtered < sharp, "{sharp} → {filtered}");
    }

    let probe = render(false, true, true, 0.7)?;
    let filtered_probe = render(true, true, true, 0.7)?;
    assert_ne!(region(&probe, 133), region(&filtered_probe, 133));
    assert_ne!(region(&probe, 200), region(&filtered_probe, 200));
    assert_eq!(region(&probe, 267), region(&filtered_probe, 267));
    Ok(())
}

#[test]
fn mixed_lightmaps_keep_live_lights_and_unmapped_receivers_in_both_backends() -> TestResult {
    use baked_room_ui::BakedRoomDemo;
    use xrack_runtime::scene3d::{
        BakeRole, LightmapResolution, Ray3D, ViewportEnvironment, raycast,
    };

    const NAME: &str = "examples/puzzle3d/lightmap_baked_view.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("BakedRoomDemo")?;
    let app = BakedRoomDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let mut other = renderer()?;
    let mut app = weak.upgrade().ok_or("missing baked room")?;
    let mut draw = || -> TestResult<_> {
        let shadow_passes = gpu.scene_shadow_passes();
        let baked_draws = gpu.scene_draw_stats().lightmapped_draws;
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render(&mut other)?);
        let view = xrack_assets::decode_png(&png)?.rgba[..600 * 340 * 4].to_vec();
        assert_eq!(
            gpu.scene_environment_uploads(),
            1,
            "AOT reuses the HDR cubemap"
        );
        assert_eq!(
            other.scene_environment_uploads(),
            1,
            "interpreter reuses the HDR cubemap"
        );
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.lightmap_uploads,
            other.scene_draw_stats().lightmap_uploads
        );
        Ok((
            view,
            gpu.scene_shadow_passes() - shadow_passes,
            stats.lightmapped_draws - baked_draws,
            stats.lightmap_uploads,
        ))
    };
    let (baked, shadow_passes, baked_draws, uploads) = draw()?;
    assert_eq!(shadow_passes, 0);
    assert!(
        baked_draws >= 2,
        "authored and generated charts both receive light"
    );
    assert_eq!(uploads, 1, "mixed resolutions share one GPU atlas");
    let pixel = |frame: &[u8], x: usize, y: usize| -> [u8; 3] {
        let offset = (600 * y + x) * 4;
        std::array::from_fn(|channel| frame[offset + channel])
    };
    let key_intensity = app.get_key_intensity();
    app.set_key_intensity(0.0);
    dynamic.set("key-intensity", Value::Float(0.0))?;
    let (no_key, shadow_passes, _, unchanged) = draw()?;
    assert_eq!(shadow_passes, 0);
    assert_eq!(unchanged, uploads);
    assert_eq!(
        pixel(&baked, 325, 170),
        pixel(&no_key, 325, 170),
        "baked plate"
    );
    assert!(
        pixel(&baked, 265, 160)[0] > pixel(&no_key, 265, 160)[0].saturating_add(60),
        "the unbaked sphere still receives the key light"
    );

    app.set_key_intensity(key_intensity);
    dynamic.set("key-intensity", Value::Float(key_intensity))?;
    app.set_fill_on(false);
    dynamic.set("fill-on", Value::Bool(false))?;
    let (no_fill, shadow_passes, _, unchanged) = draw()?;
    assert_eq!(shadow_passes, 0);
    assert_eq!(unchanged, uploads);
    assert!(
        pixel(&baked, 325, 170)[2] > pixel(&no_fill, 325, 170)[2].saturating_add(35),
        "the baked plate still receives the real-time fill"
    );
    app.set_fill_on(true);
    dynamic.set("fill-on", Value::Bool(true))?;
    app.set_live_shadows(true);
    dynamic.set("live-shadows", Value::Bool(true))?;
    let (with_shadows, shadow_passes, _, unchanged) = draw()?;
    assert!(shadow_passes > 0);
    assert_eq!(unchanged, uploads);
    assert!(
        baked != with_shadows,
        "runtime shadows coexist with the atlas"
    );

    app.set_sphere_shift(1.1);
    dynamic.set("sphere-shift", Value::Float(1.1))?;
    let (moved_shadow, shadow_passes, _, unchanged) = draw()?;
    assert!(
        shadow_passes > 0,
        "the moving sphere updates real-time shadow maps"
    );
    assert_eq!(unchanged, uploads);
    let receiver = pixel(&with_shadows, 348, 128);
    assert!(receiver[2] > pixel(&moved_shadow, 348, 128)[2].saturating_add(25));
    app.set_live_shadows(false);
    dynamic.set("live-shadows", Value::Bool(false))?;
    let (moved_unshadowed, shadow_passes, _, unchanged) = draw()?;
    assert_eq!(shadow_passes, 0);
    assert_eq!(unchanged, uploads);
    assert_eq!(pixel(&baked, 348, 128), pixel(&moved_unshadowed, 348, 128));

    app.set_baked(false);
    dynamic.set("baked", Value::Bool(false))?;
    let (live, _, baked_draws, _) = draw()?;
    assert_eq!(baked_draws, 0);
    assert!(with_shadows != live);
    for preview in [&generated, &interpreted] {
        let (view, _) = inspect(preview)?;
        assert_eq!(view.int("bake-denoise-passes"), Some(2));
        assert_eq!(view.float("bake-indirect-factor"), Some(1.0));
        let environment = ViewportEnvironment::from_node(view).ok_or("missing HDR bake probe")?;
        assert_eq!(environment.intensity, 0.35);
        assert!((environment.orientation.radians()[0].to_degrees() - 25.0).abs() < 0.0001);
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing lightmap role scene model".into());
        };
        for (id, role, resolution) in [
            ("plate", BakeRole::Receiver, LightmapResolution::Size(96)),
            (
                "figure",
                BakeRole::Receiver,
                LightmapResolution::TexelsPerUnit(12.0),
            ),
            ("red", BakeRole::Contributor, LightmapResolution::Inherit),
            ("sphere", BakeRole::Excluded, LightmapResolution::Inherit),
        ] {
            let object = model
                .objects()
                .iter()
                .find(|object| object.id == id)
                .ok_or("missing bake role object")?;
            assert_eq!(object.bake_role, role, "{id}");
            assert_eq!(object.lightmap_resolution, resolution, "{id}");
        }
        let ray = Ray3D::new([0.82, 0.19, 5.0], [0.0, 0.0, -1.0]).ok_or("invalid pick ray")?;
        let hit =
            raycast(model.objects(), ray, 7.0).ok_or("the excluded sphere should be pickable")?;
        assert_eq!(hit.object_id, "sphere");
    }
    Ok(())
}

#[test]
fn indirect_door_rejects_stale_light_and_keeps_screen_effects_single_counted() -> TestResult {
    use screen_indirect_ui::ScreenIndirectDemo;
    const NAME: &str = "examples/puzzle3d/screen_indirect.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ScreenIndirectDemo")?;
    let generated = ScreenIndirectDemo::new();
    let weak = generated.as_weak();
    let mut native = PreviewScene::new(Box::new(generated));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut reference) = (renderer()?, renderer()?);
    let mut draw =
        |closed: bool, rays: bool, screen: bool, warm: bool| -> TestResult<(Vec<u8>, u64)> {
            let mut app = weak.upgrade().ok_or("missing room")?;
            app.set_door_closed(closed);
            app.set_trace_rays(rays);
            app.set_shadow_map(true);
            app.set_global_light(screen);
            app.set_reflect_screen(screen);
            app.set_warm_panel(warm);
            for (name, value) in [
                ("door-closed", closed),
                ("trace-rays", rays),
                ("shadow-map", true),
                ("global-light", screen),
                ("reflect-screen", screen),
                ("warm-panel", warm),
            ] {
                dynamic.set(name, Value::Bool(value))?;
            }
            let before = gpu.scene_draw_stats();
            let png = native.render(&mut gpu)?.to_vec();
            let after = gpu.scene_draw_stats();
            assert!(
                png.as_slice() == live.render(&mut reference)?,
                "host mismatch door={closed} rays={rays} screen={screen}"
            );
            Ok((
                xrack_assets::decode_png(&png)?.rgba[..600 * 340 * 4].to_vec(),
                after.ray_frames - before.ray_frames,
            ))
        };
    // Compare the same receivers, excluding all pixels seeing the emitter
    // directly. The door sits between the wall and the rest of the room.
    let mut spill = [0; 2];
    for (i, closed) in [false, true].into_iter().enumerate() {
        let (red, _) = draw(closed, false, false, true)?;
        let (blue, _) = draw(closed, false, false, false)?;
        let (a, _) = draw(closed, false, true, true)?;
        let (b, _) = draw(closed, false, true, false)?;
        spill[i] = red
            .chunks_exact(4)
            .zip(blue.chunks_exact(4))
            .zip(a.chunks_exact(4).zip(b.chunks_exact(4)))
            .filter(|((x, y), (r, c))| {
                x == y && r[0] > c[0].saturating_add(3) && c[2] > r[2].saturating_add(3)
            })
            .count();
        let (combined, passes) = draw(closed, true, true, false)?;
        assert_eq!(passes, 0, "all four channels already have raster owners");
        assert!(
            b == combined,
            "adding a fully covered ray pass changed radiance"
        );
    }
    eprintln!(
        "indirect receiver pixels, open {} closed {}",
        spill[0], spill[1]
    );
    assert!(spill[0] > 100 && spill[1] < spill[0] / 2, "spill={spill:?}");
    let (open, passes) = draw(false, true, false, true)?;
    assert_eq!(passes, 1, "expected live ray traversal");
    let (closed, passes) = draw(true, true, false, true)?;
    assert_eq!(passes, 1);
    assert!(open != closed);
    let (reopened, passes) = draw(false, true, false, true)?;
    assert_eq!(passes, 1);
    assert!(
        reopened == open,
        "previous occluder leaked into the reopened view"
    );
    Ok(())
}

#[test]
fn typed_scene_lights_require_their_fields() -> TestResult {
    let scene = r#"
        struct Lamp { kind: string }
        export component BadLight inherits Window {
            property <[Lamp]> lamps: [];
            SceneView3D { lights <- root.lamps; }
        }
    "#;
    let missing = xrack_compiler::compile(scene, "bad_scene_lights.xr")
        .err()
        .ok_or("accepted a light without its fields")?;
    assert!(
        missing
            .to_string()
            .contains("3D lights record `Lamp` requires a float field named `x`"),
        "{missing}"
    );
    let complete = scene.replace("kind: string", "kind: string, x: float, y: float, z: float, yaw: float, elevation: float, intensity: float, color: color, range: float, inner-angle: float, outer-angle: float");
    let bad_flag = complete.replace(
        "outer-angle: float",
        "outer-angle: float, casts-shadow: string",
    );
    let diagnostic = xrack_compiler::compile(&bad_flag, "bad_shadow_flag.xr")
        .err()
        .ok_or("accepted non-boolean casts-shadow")?;
    assert!(
        diagnostic
            .to_string()
            .contains("requires a bool field named `casts-shadow`"),
        "{diagnostic}"
    );
    let bad_parent = complete.replace("outer-angle: float", "outer-angle: float, parent: bool");
    let diagnostic = xrack_compiler::compile(&bad_parent, "bad_light_parent.xr")
        .err()
        .ok_or("accepted non-string light parent")?;
    assert!(
        diagnostic
            .to_string()
            .contains("requires a string field named `parent`")
    );
    let module = xrack_compiler::prepare_preview(&complete, "scene_lights.xr", Default::default())?;
    let raw = module.module.to_mlir();
    let bad = raw.replacen(r"\22intensity\22", r"\22power\22", 1);
    assert_ne!(bad, raw);
    let diagnostic = xrack_interpreter::load_mlir(&bad)
        .err()
        .ok_or("accepted a raw light record without intensity")?;
    assert!(
        diagnostic.to_string().contains("field named intensity"),
        "{diagnostic}"
    );
    Ok(())
}

#[test]
fn named_material_channels_relight_without_recapturing_geometry() -> TestResult {
    use capture_material_channels_ui::CaptureMaterialChannelsDemo;

    const NAME: &str = "examples/puzzle3d/capture_material_channels.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "capture_surface_swatch.wgsl",
        "capture_surface_inspector.wgsl",
        "capture_surface_light.wgsl",
        "channel-swatch.png",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(asset)));
    }
    let dynamic = program.create("CaptureMaterialChannelsDemo")?;
    let app = CaptureMaterialChannelsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let pixels = |png: &[u8]| -> TestResult<[[u8; 3]; 6]> {
        let bitmap = xrack_assets::decode_png(png)?;
        Ok([
            (161, 122),
            (379, 122),
            (108, 270),
            (220, 270),
            (330, 270),
            (442, 270),
        ]
        .map(|(x, y)| {
            let start = 4 * (y * 540 + x);
            std::array::from_fn(|channel| bitmap.rgba[start + channel])
        }))
    };
    let work = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [
            stats.scene_capture_passes,
            stats.scene_capture_bytes_allocated,
            stats.scene_capture_geometry_draws,
            stats.scene_capture_projection_uploads,
            stats.mesh_vertex_bytes_uploaded,
        ]
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<([[u8; 3]; 6], [u64; 5])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let stats = work(&gpu);
        assert_eq!(stats, work(&preview_gpu));
        Ok((pixels(png)?, stats))
    };
    let near = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "{actual:?} vs {expected:?}"
        );
    };
    let (base, initial) = draw()?;
    near(base[2], [89, 160, 211]); // Linear RGB from scene_material.
    near(base[3], [137; 3]); // 0.25 metalness, stored separately from RGB.
    near(base[4], [39, 80, 118]); // HDR emission from scene_material.
    near(base[5], [99; 3]); // Raw alpha-channel occlusion from the PNG.
    assert_eq!(&initial[..4], &[1, 270 * 150 * 28, 2, 1]);

    let mut app = weak
        .upgrade()
        .ok_or("missing capture material channels demo")?;
    app.set_light_x(2.0);
    dynamic.set("light-x", Value::Float(2.0))?;
    let (lit, updated_light) = draw()?;
    assert!(base[0][2] > lit[0][2] + 18, "{base:?} -> {lit:?}");
    assert!(lit[1][0] > base[1][0] + 18, "{base:?} -> {lit:?}");
    assert_eq!(&lit[2..], &base[2..]);
    assert_eq!(
        updated_light, initial,
        "the light moves only in the post-effect"
    );

    app.set_metalness(0.8);
    dynamic.set("metalness", Value::Float(0.8))?;
    let (finish, changed) = draw()?;
    near(finish[3], [231; 3]);
    assert_eq!(
        [finish[2], finish[4], finish[5]],
        [base[2], base[4], base[5]]
    );
    assert_eq!(changed, [2, initial[1], 4, initial[3], initial[4]]);

    let mut emission_app = CaptureMaterialChannelsDemo::new();
    emission_app.set_emission_only(true);
    let emission_dynamic = program.create("CaptureMaterialChannelsDemo")?;
    emission_dynamic.set("emission-only", Value::Bool(true))?;
    let mut emission_aot = PreviewScene::new(Box::new(emission_app));
    let mut emission_interpreted = PreviewScene::new(Box::new(emission_dynamic));
    let (mut emission_gpu, mut emission_preview_gpu) = (renderer()?, renderer()?);
    let png = emission_aot.render(&mut emission_gpu)?;
    assert!(png == emission_interpreted.render(&mut emission_preview_gpu)?);
    near(pixels(png)?[0], base[4]);
    assert_eq!(&work(&emission_gpu)[..4], &[1, 270 * 150 * 8, 2, 0]);
    assert_eq!(work(&emission_gpu), work(&emission_preview_gpu));
    Ok(())
}

#[test]
fn capture_wireframe_rasterizes_edges_through_stencil_and_reuses_meshes() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_stencil_demo(true);
    for field in ["offscreen-composition", "stencil-demo"] {
        dynamic.set(field, Value::Bool(true))?;
    }
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<([usize; 3], [u64; 5])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let tint = |start: usize, end: usize| {
            (86..205)
                .map(|y| {
                    (start..end)
                        .filter(|x| image.rgba[4 * (480 * y + x)] > 150)
                        .count()
                })
                .sum()
        };
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.mesh_wireframe_uploads,
                stats.particle_draws,
            ]
        };
        let stats = counts(&gpu);
        assert_eq!(stats, counts(&other_gpu));
        Ok(([tint(112, 270), tint(278, 382), tint(112, 235)], stats))
    };
    let (fill, initial) = draw()?;
    assert!(fill[0] > 10_000 && fill[1] == 0, "{fill:?}");
    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    app.set_capture_polygon_mode("line".into());
    dynamic.set("capture-polygon-mode", Value::String("line".into()))?;
    let (line, stencil) = draw()?;
    assert!(line[0] > 100 && line[0] < fill[0] / 8, "{line:?}");
    assert_eq!(line[1], 0, "line fragments obey the imported stencil");
    assert_eq!(
        stencil,
        [
            initial[0] + 1,
            initial[1],
            initial[2],
            initial[3],
            initial[4]
        ]
    );
    assert_eq!(draw()?.1, stencil);

    app.set_stencil_demo(false);
    dynamic.set("stencil-demo", Value::Bool(false))?;
    app.set_pipeline_enabled(true);
    dynamic.set("pipeline-enabled", Value::Bool(true))?;
    app.set_particle_fixture(true);
    dynamic.set("particle-fixture", Value::Bool(true))?;
    app.set_capture_polygon_mode("fill".into());
    dynamic.set("capture-polygon-mode", Value::String("fill".into()))?;
    let (_, solid) = draw()?;
    app.set_capture_polygon_mode("line".into());
    dynamic.set("capture-polygon-mode", Value::String("line".into()))?;
    let (_, wire) = draw()?;
    assert_eq!(wire[1], solid[1]);
    assert!(
        wire[4] > solid[4],
        "sprite particles reach the wireframe pass"
    );
    if std::env::var_os("XRACK_FORCE_SHADER_WIREFRAME").is_some_and(|value| value == "1") {
        assert!(wire[3] > solid[3] && wire[2] > solid[2], "{wire:?}");
    } else if wire[3] == solid[3] {
        assert_eq!(
            wire[2], solid[2],
            "native polygon lines retain indexed vertices"
        );
    }
    app.set_capture_polygon_mode("fill".into());
    dynamic.set("capture-polygon-mode", Value::String("fill".into()))?;
    assert_eq!(draw()?.1[2..4], wire[2..4]);
    app.set_capture_polygon_mode("line".into());
    dynamic.set("capture-polygon-mode", Value::String("line".into()))?;
    assert_eq!(draw()?.1[2..4], wire[2..4]);
    app.set_capture_scissor(true);
    dynamic.set("capture-scissor", Value::Bool(true))?;
    let (clipped, reused) = draw()?;
    assert_eq!(
        clipped[2], 0,
        "the scissor excludes wireframe fragments on the left"
    );
    assert!(clipped[1] > 100, "{clipped:?}");
    assert_eq!(reused[2..4], wire[2..4]);
    Ok(())
}
