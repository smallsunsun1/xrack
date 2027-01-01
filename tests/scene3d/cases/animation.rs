use crate::*;

#[test]
fn animation_crossfade_shares_one_pose_between_pixels_skin_morph_and_rays() -> TestResult {
    use animation_blend_ui::AnimationBlendDemo;
    use xrack_runtime::{
        MeshNode3D, Vector3D,
        scene3d::{Point3D, ProjectedPoint3D, SceneObject},
    };

    const NAME: &str = "examples/puzzle3d/animation_blend.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AnimationBlendDemo")?;
    let app = AnimationBlendDemo::new();
    assert_eq!(
        dynamic.get("dolly")?,
        Value::ProjectedPoint3D(app.get_dolly())
    );
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let cursor = SceneCamera::new(0.0, 0.0, 9.0, [580.0, 244.0])
        .ok_or("missing orbit camera")?
        .project(Point3D::new(-4.5, 0.0, 0.0))
        .point;
    #[derive(Clone, Copy, Debug)]
    struct Request {
        blend: f64,
        time: [f64; 2],
        looping: [bool; 2],
        target: &'static str,
    }
    struct Frame {
        scene_pixels: Vec<u8>,
        objects: Vec<SceneObject>,
        picked: String,
        dolly: ProjectedPoint3D,
        dolly_node: MeshNode3D,
        moving_node: MeshNode3D,
        badge_center: Point3D,
        badge_right: Vector3D,
        uploads: [u64; 4],
    }
    let mut frame = |request: Request| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing animation demo")?;
        app.set_blend(request.blend);
        app.set_from_time(request.time[0]);
        app.set_to_time(request.time[1]);
        app.set_from_loop(request.looping[0]);
        app.set_to_loop(request.looping[1]);
        app.set_motion_to(request.target.into());
        app.set_cursor(cursor);
        for (name, value) in [
            ("blend", Value::Float(request.blend)),
            ("from-time", Value::Float(request.time[0])),
            ("to-time", Value::Float(request.time[1])),
            ("from-loop", Value::Bool(request.looping[0])),
            ("to-loop", Value::Bool(request.looping[1])),
            ("motion-to", Value::String(request.target.into())),
            ("cursor", Value::Point2D(cursor)),
        ] {
            dynamic.set(name, value)?;
        }
        let picked = app.get_picked();
        let dolly = app.get_dolly();
        assert_eq!(dynamic.get("picked")?, Value::String(picked.clone()));
        assert_eq!(dynamic.get("dolly")?, Value::ProjectedPoint3D(dolly));
        let dolly_node = app.get_dolly_node();
        let moving_node = app.get_moving_node();
        assert_eq!(dynamic.get("dolly-node")?, Value::from(dolly_node.clone()));
        assert_eq!(
            dynamic.get("moving-node")?,
            Value::from(moving_node.clone())
        );
        let badge_center = app.get_badge_center();
        let badge_right = app.get_badge_right();
        assert_eq!(dynamic.get("badge-center")?, Value::Point3D(badge_center));
        assert_eq!(dynamic.get("badge-right")?, Value::Vector3D(badge_right));
        assert_eq!(dynamic.get("badge-hit")?, Value::Hit3D(app.get_badge_hit()));
        assert_eq!(app.get_badge_hit().object_id, "badge");
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "{request:?}"
        );
        let (view, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing crossfade model".into());
        };
        // The controls also show the inactive playback time, outside the viewport.
        let image = xrack_assets::decode_png(&png)?;
        let viewport_bytes = 4 * image.size[0] as usize * 244;
        Ok(Frame {
            scene_pixels: image.rgba[..viewport_bytes].to_vec(),
            objects: scene.to_vec(),
            picked,
            dolly,
            dolly_node,
            moving_node,
            badge_center,
            badge_right,
            uploads: [
                renderer.scene_mesh_uploads(),
                renderer.scene_skin_uploads(),
                renderer.scene_morph_uploads(),
                renderer.scene_shadow_passes(),
            ],
        })
    };
    let defaults = Request {
        blend: 0.5,
        time: [1.0; 2],
        looping: [false; 2],
        target: "Turn",
    };
    let from = frame(Request {
        blend: 0.0,
        ..defaults
    })?;
    let inactive_target = frame(Request {
        blend: -0.2,
        time: [1.0, 0.4],
        target: "Curve",
        ..defaults
    })?;
    assert!(inactive_target.scene_pixels == from.scene_pixels);
    assert_eq!(inactive_target.uploads, from.uploads);
    let to = frame(Request {
        blend: 1.0,
        ..defaults
    })?;
    let inactive_source = frame(Request {
        blend: 2.0,
        time: [0.25, 1.0],
        ..defaults
    })?;
    assert!(inactive_source.scene_pixels == to.scene_pixels);
    assert_eq!(inactive_source.uploads, to.uploads);
    let blended = frame(defaults)?;
    assert!(blended.scene_pixels != from.scene_pixels);
    assert!(blended.scene_pixels != to.scene_pixels);
    assert_eq!(blended.picked, "movement");
    assert_eq!(from.picked, "backdrop");
    assert_eq!(to.picked, "backdrop");
    assert_eq!(blended.uploads[0], from.uploads[0]);
    assert!(
        blended.uploads[1..]
            .iter()
            .zip(to.uploads[1..].iter())
            .all(|(new, old)| new > old)
    );

    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} != {b}");
    let rows = blended.objects[0].transform_rows();
    near(rows[0][3], -4.5);
    near(rows[0][0], 0.5_f32.sqrt());
    near(rows[1][0], 0.5_f32.sqrt());
    assert!(blended.moving_node.valid() && blended.moving_node.has_mesh);
    near(blended.moving_node.origin.x as f32, rows[0][3]);
    near(blended.moving_node.axis_x.y as f32, rows[1][0]);
    let badge = blended
        .objects
        .iter()
        .find(|object| object.id == "badge")
        .ok_or("missing attached badge")?;
    let badge_rows = badge.transform_rows();
    near(
        blended.badge_center.x as f32,
        rows[0][3] + 0.60 * rows[0][0],
    );
    near(
        blended.badge_center.y as f32,
        rows[1][3] + 0.60 * rows[1][0],
    );
    near(blended.badge_center.z as f32, 0.35);
    near(blended.badge_right.x as f32, rows[0][0]);
    near(blended.badge_right.y as f32, rows[1][0]);
    near(badge_rows[0][3], blended.badge_center.x as f32);
    near(badge_rows[1][3], blended.badge_center.y as f32);
    assert_ne!(from.badge_center, to.badge_center);
    let hero = &blended.dolly_node;
    assert!(hero.valid() && hero.has_camera && !hero.has_mesh);
    assert_eq!((hero.source_index, hero.parent_index), (1, 0));
    near(from.dolly_node.origin.x as f32, 1.5);
    near(to.dolly_node.origin.x as f32, 3.1);
    near(hero.origin.x as f32, 2.3);
    near(hero.origin.y as f32, 0.25);
    near(hero.origin.z as f32, 3.0);
    near(hero.axis_x.x as f32, 1.0);
    assert_eq!(from.dolly_node, inactive_target.dolly_node);
    assert_eq!(to.dolly_node, inactive_source.dolly_node);
    let palette = |frame: &Frame| -> TestResult<_> {
        Ok(frame
            .objects
            .iter()
            .find(|object| object.id == "skin")
            .and_then(SceneObject::skin_palette)
            .ok_or("missing blended skin")?
            .clone())
    };
    let [a, b, mixed] = [palette(&from)?, palette(&to)?, palette(&blended)?];
    assert_ne!(a, b);
    for ((&mixed, &a), &b) in mixed
        .iter()
        .flatten()
        .flatten()
        .zip(a.iter().flatten().flatten())
        .zip(b.iter().flatten().flatten())
    {
        near(mixed, (a + b) * 0.5);
    }
    let morph = |frame: &Frame| -> Vec<Vec<f32>> {
        frame
            .objects
            .iter()
            .filter(|object| object.id == "morph")
            .map(|object| {
                object
                    .morph_weights()
                    .map_or_else(|| vec![0.0; 2], |weights| weights.to_vec())
            })
            .collect()
    };
    let [a, b, mixed] = [morph(&from), morph(&to), morph(&blended)];
    assert!(mixed.len() == 2 && a != b);
    for ((a, b), mixed) in a
        .into_iter()
        .flatten()
        .zip(b.into_iter().flatten())
        .zip(mixed.into_iter().flatten())
    {
        near(mixed, (a + b) * 0.5);
    }
    assert!(blended.dolly.valid && to.dolly.point != from.dolly.point);
    near(
        blended.dolly.point.x.0 as f32,
        ((from.dolly.point.x.0 + to.dolly.point.x.0) * 0.5) as f32,
    );

    let step = frame(Request {
        time: [0.25, 1.0],
        target: "#1",
        ..defaults
    })?;
    near(step.objects[0].transform_rows()[0][3], -4.25);
    let scale = frame(Request {
        target: "Curve",
        ..defaults
    })?;
    near(scale.objects[0].transform_rows()[0][0], 1.5);
    let clamped = frame(Request {
        time: [0.25, 0.5],
        ..defaults
    })?;
    let looped = frame(Request {
        time: [2.25, 2.5],
        looping: [true; 2],
        ..defaults
    })?;
    assert!(looped.scene_pixels == clamped.scene_pixels);
    assert_eq!(looped.dolly, clamped.dolly);
    let rest = frame(Request {
        blend: 1.0,
        target: "missing",
        ..defaults
    })?;
    near(rest.objects[0].transform_rows()[0][3], -5.5);
    near(rest.objects[0].transform_rows()[0][0], 1.0);
    let mut app = weak.upgrade().ok_or("missing animation demo")?;
    app.set_badge_node("missing".into());
    dynamic.set("badge-node", Value::String("missing".into()))?;
    let fallback = Point3D::new(100.0, 100.0, 100.0);
    assert_eq!(app.get_badge_center(), fallback);
    assert_eq!(dynamic.get("badge-center")?, Value::Point3D(fallback));
    assert!(!app.get_badge_hit().valid);
    let missing = aot.render(&mut renderer)?.to_vec();
    assert!(missing == interpreted.render(&mut renderer)?);
    let (view, _) = inspect(&interpreted)?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model") else {
        return Err("missing crossfade model".into());
    };
    assert!(scene.iter().all(|object| object.id != "badge"));
    Ok(())
}

#[test]
fn authored_skin_reuses_vertices_and_picks_poses_in_both_backends() -> TestResult {
    use authored_mesh_ui::{AuthoredSkinDemo, SkinWeight};
    use xrack_runtime::{RecordList, RecordValue};

    const NAME: &str = "examples/puzzle3d/authored_mesh.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AuthoredSkinDemo")?;
    let mut app = AuthoredSkinDemo::new();
    let record = |weight: &SkinWeight| {
        RecordValue::new(
            "SkinWeight",
            [
                ("vertex".into(), Value::Int(weight.vertex)),
                ("joint".into(), Value::Int(weight.joint)),
                ("weight".into(), Value::Float(weight.weight)),
            ]
            .into_iter()
            .collect(),
        )
    };
    let initial = app.get_weights();
    let records = RecordList::new("SkinWeight", initial.iter().map(record).collect());
    let weights = VecModel::from(initial);
    app.bind_model_weights(weights.clone());
    dynamic.set("weights", Value::RecordList(records.clone()))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut frame = |angle, joint: &str| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing authored skin demo")?;
        app.set_bend(angle);
        app.set_joint_name(joint.to_owned());
        dynamic.set("bend", Value::Float(angle))?;
        dynamic.set("joint-name", joint.to_owned().into())?;
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "bend={angle}, joint={joint}"
        );
        let right = app.get_right_hit();
        let bent = app.get_bent_hit();
        assert_eq!(dynamic.get("right-hit")?, Value::Hit3D(right.clone()));
        assert_eq!(dynamic.get("bent-hit")?, Value::Hit3D(bent.clone()));
        let palette = app
            .get_world()
            .iter()
            .find(|object| object.id == "ribbon")
            .and_then(|object| object.skin_palette())
            .cloned();
        Ok((png, right, bent, palette, renderer.scene_mesh_uploads()))
    };
    let rest = frame(0.0, "hinge")?;
    assert_eq!(rest.1.object_id, "ribbon");
    assert!(!rest.2.valid);
    let bent = frame(90.0, "hinge")?;
    assert!(!bent.1.valid);
    assert_eq!(bent.2.object_id, "ribbon");
    assert_ne!(rest.0, bent.0);
    assert_ne!(rest.3, bent.3);
    assert_eq!(rest.4, bent.4);
    let invalid = frame(90.0, "missing")?;
    assert!(!invalid.1.valid && !invalid.2.valid && invalid.3.is_none());
    for (row, vertex) in [(6, 4), (7, 5)] {
        let weight = SkinWeight {
            vertex,
            joint: 0,
            weight: 1.0,
        };
        assert!(records.model().set_row(row, record(&weight)));
        assert!(weights.set_row(row, weight));
    }
    let edited = frame(90.0, "hinge")?;
    assert_eq!(edited.1.object_id, "ribbon");
    assert!(!edited.2.valid);
    assert_ne!(edited.0, bent.0);
    Ok(())
}

#[test]
fn authored_morph_weights_reuse_geometry_and_precede_skinning_in_both_backends() -> TestResult {
    use authored_mesh_ui::{AuthoredMorphDemo, RibbonDelta};
    use xrack_runtime::{RecordList, RecordValue, Vector3D, scene3d::SceneObject};

    const NAME: &str = "examples/puzzle3d/authored_mesh.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AuthoredMorphDemo")?;
    let mut app = AuthoredMorphDemo::new();
    let record = |delta: &RibbonDelta| {
        RecordValue::new(
            "RibbonDelta",
            [
                ("target".into(), Value::String(delta.target.clone())),
                ("vertex".into(), Value::Int(delta.vertex)),
                ("position".into(), Value::Vector3D(delta.position)),
                ("normal".into(), Value::Vector3D(delta.normal)),
                ("tangent".into(), Value::Vector3D(delta.tangent)),
            ]
            .into_iter()
            .collect(),
        )
    };
    let initial = app.get_deltas();
    let records = RecordList::new("RibbonDelta", initial.iter().map(record).collect());
    let deltas = VecModel::from(initial.clone());
    app.bind_model_deltas(deltas.clone());
    dynamic.set("deltas", Value::RecordList(records.clone()))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut frame = |extend, angle, debug| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing authored morph demo")?;
        app.set_extend(extend);
        app.set_bend(angle);
        dynamic.set("extend", Value::Float(extend))?;
        dynamic.set("bend", Value::Float(angle))?;
        app.set_tangent_debug(debug);
        dynamic.set("tangent-debug", Value::Bool(debug))?;
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "extend={extend}, bend={angle}"
        );
        let right = app.get_right_hit();
        let bent = app.get_bent_hit();
        assert_eq!(dynamic.get("right-hit")?, Value::Hit3D(right.clone()));
        assert_eq!(dynamic.get("bent-hit")?, Value::Hit3D(bent.clone()));
        let world = app.get_world();
        let panel = world.iter().find(|object| object.id == "panel");
        let weights = panel.and_then(SceneObject::morph_weights).cloned();
        Ok((
            png,
            right,
            bent,
            panel.is_some(),
            weights,
            renderer.scene_mesh_uploads(),
        ))
    };
    let rest = frame(0.0, 0.0, false)?;
    assert!(rest.3 && rest.4.is_none());
    assert!(!rest.1.valid && !rest.2.valid);
    let extended = frame(1.0, 0.0, false)?;
    assert_eq!(extended.1.object_id, "panel");
    assert!(!extended.2.valid);
    assert!(extended.1.normal.y > 0.1);
    assert_eq!(extended.4.as_deref(), Some([1.0, 0.0].as_slice()));
    assert_ne!(rest.0, extended.0);
    let bent = frame(1.0, 90.0, false)?;
    assert!(!bent.1.valid);
    assert_eq!(bent.2.object_id, "panel");
    assert_ne!(extended.0, bent.0);
    assert_eq!(rest.5, bent.5);
    let restored = frame(0.0, 0.0, false)?;
    assert_eq!(rest.0, restored.0);
    assert_eq!(rest.5, restored.5);
    let with_tangent = frame(1.0, 0.0, true)?;
    for (row, original) in initial.iter().enumerate().take(2) {
        let delta = RibbonDelta {
            tangent: Vector3D::default(),
            ..original.clone()
        };
        assert!(records.model().set_row(row, record(&delta)));
        assert!(deltas.set_row(row, delta));
    }
    let without_tangent = frame(1.0, 0.0, true)?;
    assert_eq!(with_tangent.1, without_tangent.1);
    assert_ne!(
        with_tangent.0, without_tangent.0,
        "the material uses the morphed tangent"
    );

    for (row, vertex) in [(0, 2), (1, 3)] {
        let delta = RibbonDelta {
            target: "extend".into(),
            vertex,
            position: Vector3D::new(0.4, 0.0, 0.0),
            normal: Vector3D::default(),
            tangent: Vector3D::default(),
        };
        assert!(records.model().set_row(row, record(&delta)));
        assert!(deltas.set_row(row, delta));
    }
    let edited = frame(1.0, 90.0, false)?;
    assert!(edited.3 && !edited.1.valid && !edited.2.valid);
    assert_ne!(edited.0, bent.0);
    assert!(edited.5 > bent.5);

    assert!(records.model().set_row(1, record(&initial[0])));
    assert!(deltas.set_row(1, initial[0].clone()));
    assert!(!frame(1.0, 90.0, false)?.3, "duplicate target and vertex");
    assert!(records.model().set_row(1, record(&initial[1])));
    assert!(deltas.set_row(1, initial[1].clone()));
    assert!(frame(1.0, 90.0, false)?.3, "valid geometry recovers");
    Ok(())
}

#[test]
fn imported_node_overrides_reach_skinning_picking_and_mounted_children() -> TestResult {
    use animation_blend_ui::{NodePoseDemo, NodePoseEdit};
    use xrack_runtime::{
        Point3D, Quaternion3D, RecordList, RecordValue, Vector3D,
        scene3d::{SceneModel, ray_hit_row},
    };

    const NAME: &str = "examples/puzzle3d/animation_blend.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("NodePoseDemo")?;
    let mut app = NodePoseDemo::new();
    let edit = |node: &str, angle, weight| NodePoseEdit {
        node: node.to_owned(),
        rotation: Quaternion3D::from_axis_angle(Vector3D::new(0.0, 0.0, 1.0), angle),
        weight,
    };
    let record = |entry: &NodePoseEdit| {
        RecordValue::new(
            "NodePoseEdit",
            [
                ("node".into(), Value::String(entry.node.clone())),
                ("rotation".into(), Value::Quaternion3D(entry.rotation)),
                ("weight".into(), Value::Float(entry.weight)),
            ]
            .into_iter()
            .collect(),
        )
    };
    let start = edit("#2", 90.0, 0.0);
    let rows = VecModel::from(vec![start.clone()]);
    let records = RecordList::new("NodePoseEdit", vec![record(&start)]);
    app.bind_model_edits(rows.clone());
    dynamic.set("edits", Value::RecordList(records.clone()))?;
    let change = |entry| {
        assert!(records.model().set_row(0, record(&entry)));
        assert!(rows.set_row(0, entry));
    };
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-4, "{a} != {b}");
    let mut frame = |angle: f64| -> TestResult<_> {
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "override angle {angle}"
        );
        let app = weak.upgrade().ok_or("missing node pose demo")?;
        let joint = app.get_joint();
        let marker = app.get_marker_position();
        let hit = app.get_marker_hit();
        assert!(joint.valid());
        assert_eq!(dynamic.get("joint")?, Value::from(joint.clone()));
        assert_eq!(dynamic.get("marker-position")?, Value::Point3D(marker));
        assert_eq!(hit.object_id, "marker");
        assert_eq!(dynamic.get("marker-hit")?, Value::Hit3D(hit));
        // Bend's translation survives a rotation-only override.
        near(joint.origin.x, 0.5);
        near(joint.axis_x.x, angle.to_radians().cos());
        near(joint.axis_x.y, angle.to_radians().sin());
        near(marker.x, joint.origin.x + 0.34 * joint.axis_x.x);
        near(marker.y, joint.origin.y + 0.34 * joint.axis_x.y);
        let Value::SceneObjects(model) = dynamic.get("world")? else {
            return Err("missing interpreted pose".into());
        };
        Ok((app.get_world(), model, png, renderer.scene_mesh_uploads()))
    };

    let base = frame(0.0)?;
    change(edit("#2", 90.0, 0.5));
    let half = frame(45.0)?;
    change(edit("#2", 90.0, 1.0));
    let full = frame(90.0)?;
    assert_ne!(base.2, half.2);
    assert_ne!(half.2, full.2);
    assert_eq!(base.3, full.3);
    let palette = |model: &SceneModel| {
        model
            .iter()
            .find_map(|object| object.skin_palette().cloned())
            .ok_or("missing joint palette")
    };
    assert_ne!(palette(&base.0)?, palette(&full.0)?);
    assert_eq!(palette(&full.0)?, palette(&full.1)?);
    let ray = |model: &SceneModel, x, y| {
        ray_hit_row(
            model,
            Point3D::new(x, y, 5.0),
            Vector3D::new(0.0, 0.0, -1.0),
            10.0,
            0,
            None,
        )
    };
    let changed_ray = (-30..=30)
        .flat_map(|x| (-15..=15).map(move |y| (x, y)))
        .map(|(x, y)| (f64::from(x) * 0.1, f64::from(y) * 0.1))
        .find(|&(x, y)| ray(&base.0, x, y).valid != ray(&full.0, x, y).valid)
        .ok_or("the deformed skin must change its pickable surface")?;
    let (x, y) = changed_ray;
    assert_eq!(ray(&base.0, x, y), ray(&base.1, x, y));
    assert_eq!(ray(&full.0, x, y), ray(&full.1, x, y));

    change(edit("#999", 90.0, 1.0));
    let missing = frame(0.0)?;
    assert_eq!(base.2, missing.2);
    assert_eq!(base.3, missing.3);

    use xrack_renderer_wgpu::{
        SceneExtensionPrepare, SceneRenderExtension, register_scene_extension,
    };
    struct RedrawPanel;
    impl SceneRenderExtension for RedrawPanel {
        fn prepare(&self, mut ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
            let names = vec!["panel".into()];
            ctx.draw_opaque_models(names.clone(), false, Default::default())?;
            ctx.take_models(names, false)
        }
    }
    let _registered = register_scene_extension("test/redraw-skinned-panel", RedrawPanel)?;
    let app = weak.upgrade().ok_or("missing node pose demo")?;
    let mut snapshot = |mut scene: xrack_runtime::Node, redraw: bool| -> TestResult<_> {
        let view = scene
            .children_mut()
            .iter_mut()
            .find(|node| node.kind == xrack_runtime::ItemKind::SceneView3D)
            .ok_or("missing skinned viewport")?;
        view.write_input("cache-rendering", true);
        if redraw {
            view.write_input(
                "render-extensions",
                vec!["test/redraw-skinned-panel".to_owned()],
            );
        }
        let image = renderer.snapshot(&scene, 460, 310, 1.0, &Default::default())?;
        Ok((image.rgba, renderer.scene_mesh_uploads()))
    };
    let mut previous = None;
    for weight in [0.0, 1.0] {
        change(edit("#2", 90.0, weight));
        let authored = snapshot(app.render(), false)?;
        let native = snapshot(app.render(), true)?;
        let interpreted = snapshot(xrack_runtime::Component::render(&dynamic), true)?;
        assert!(
            authored == native && native == interpreted,
            "native redraw changed the prepared skin"
        );
        if let Some(previous) = previous {
            assert!(authored.0 != previous, "the replay follows the new pose");
        }
        previous = Some(authored.0);
    }
    Ok(())
}

#[test]
fn animation_layers_share_masked_transforms_skin_morph_and_picking() -> TestResult {
    use animation_blend_ui::{AnimationBlendDemo, BlendLayer};
    use xrack_runtime::{RecordList, RecordValue, scene3d::SceneModel};

    const NAME: &str = "examples/puzzle3d/animation_blend.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AnimationBlendDemo")?;
    let mut app = AnimationBlendDemo::new();
    app.set_blend(0.0);
    dynamic.set("blend", Value::Float(0.0))?;
    let layer = |clip: &str, mode: &str, root: &str, time, weight| BlendLayer {
        clip: clip.into(),
        time,
        looping: false,
        weight,
        root_node: root.into(),
        mode: mode.into(),
    };
    let record = |row: &BlendLayer| {
        RecordValue::new(
            "BlendLayer",
            [
                ("clip", Value::String(row.clip.clone())),
                ("time", Value::Float(row.time)),
                ("looping", Value::Bool(row.looping)),
                ("weight", Value::Float(row.weight)),
                ("root-node", Value::String(row.root_node.clone())),
                ("mode", Value::String(row.mode.clone())),
            ]
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect(),
        )
    };
    let initial = [
        layer("Turn", "override", "#1", 1.0, 0.0),
        layer("Turn", "additive", "#1", 1.0, 0.0),
        // Slide has a translation channel on #0, so the mask initially excludes it.
        layer("Slide", "override", "#1", 0.0, 1.0),
    ];
    let overrides = VecModel::from(initial.to_vec());
    let records = RecordList::new("BlendLayer", initial.iter().map(record).collect());
    app.bind_model_movement_layers(overrides.clone());
    dynamic.set("movement-layers", Value::RecordList(records.clone()))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut frame = || -> TestResult<(std::sync::Arc<SceneModel>, u64)> {
        let rendered = aot.render(&mut renderer)?.to_vec();
        assert!(rendered == interpreted.render(&mut renderer)?);
        let (view, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing layered scene model".into());
        };
        let app = weak.upgrade().ok_or("missing layer demo")?;
        let node = app.get_moving_node();
        assert_eq!(node, model.scene_node_at("movement", 1));
        assert_eq!(dynamic.get("moving-node")?, Value::from(node));
        assert_eq!(app.get_badge_hit().object_id, "badge");
        assert_eq!(dynamic.get("badge-hit")?, Value::Hit3D(app.get_badge_hit()));
        Ok((model.clone(), renderer.scene_mesh_uploads()))
    };
    let angle = |model: &SceneModel| {
        let axis = model.scene_node_at("movement", 1).axis_x;
        axis.y.atan2(axis.x).to_degrees()
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
    };
    let base = frame()?;
    near(angle(&base.0), 0.0);
    let base_x = base.0.scene_node_at("movement", 0).origin.x;
    near(base_x, -3.5);
    let edit = |index, row: BlendLayer| {
        assert!(records.model().set_row(index, record(&row)));
        assert!(overrides.set_row(index, row));
    };
    edit(0, layer("Turn", "override", "#1", 1.0, 0.5));
    edit(1, layer("Turn", "additive", "#1", 1.0, 0.5));
    let overlapped = frame()?;
    near(angle(&overlapped.0), 90.0);
    near(overlapped.0.scene_node_at("movement", 0).origin.x, base_x);
    assert_eq!(overlapped.1, base.1);
    assert!(overrides.move_row(1, 0));
    assert!(records.model().move_row(1, 0));
    let reordered = frame()?;
    near(angle(&reordered.0), 67.5);
    edit(2, layer("Slide", "override", "#0", 0.0, 1.0));
    let full_subtree = frame()?;
    near(angle(&full_subtree.0), 67.5);
    near(full_subtree.0.scene_node_at("movement", 0).origin.x, -5.5);
    edit(2, layer("Slide", "override", "#999", 0.0, 1.0));
    let missing_subtree = frame()?;
    near(
        missing_subtree.0.scene_node_at("movement", 0).origin.x,
        base_x,
    );

    let mut app = weak.upgrade().ok_or("missing layer demo")?;
    app.set_layer_weight(0.5);
    dynamic.set("layer-weight", Value::Float(0.5))?;
    let layered = frame()?;
    let joint_x = |model: &SceneModel| model.scene_node_at("skin", 2).origin.x;
    near(joint_x(&layered.0) - joint_x(&base.0), 1.0);
    let skin_palette = |model: &SceneModel| {
        model
            .iter()
            .find(|object| object.id == "skin")
            .and_then(|object| object.skin_palette())
            .cloned()
            .ok_or("missing skin palette")
    };
    assert_ne!(skin_palette(&layered.0)?, skin_palette(&base.0)?);
    let morph = |model: &SceneModel| -> Vec<Vec<f32>> {
        model
            .iter()
            .filter(|object| object.id == "morph")
            .filter_map(|object| object.morph_weights().map(|weights| weights.to_vec()))
            .collect()
    };
    assert_eq!(morph(&base.0), [vec![1.0, 0.5], vec![1.0, 1.0]]);
    assert_eq!(morph(&layered.0), [vec![1.0, 0.5], vec![1.0, 0.5]]);
    assert_eq!(layered.1, base.1);
    let warm = frame()?;
    assert!(std::sync::Arc::ptr_eq(&layered.0, &warm.0));
    assert_eq!(warm.1, layered.1);
    Ok(())
}

#[test]
fn particle_birth_tracks_preserve_birth_poses_and_reuse_gpu_keys() -> TestResult {
    use particle_trails_ui::ParticleBirthTrackDemo;
    use xrack_renderer_wgpu::{RenderDevice, SceneDrawStats};
    use xrack_runtime::Point3D;

    const PATH: &str = "examples/puzzle3d/particle_trails.xr";
    let source = std::fs::read_to_string(PATH)?;
    let preview = xrack_compiler::prepare_preview(&source, PATH, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let dynamic = program.create("ParticleBirthTrackDemo")?;
    let mut app = ParticleBirthTrackDemo::new();
    let keys = VecModel::from(app.get_keys());
    app.bind_model_keys(keys.clone());
    let dynamic_keys = dynamic.record_model("keys")?;
    dynamic.set("keys", Value::RecordList(dynamic_keys.clone()))?;
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut frame = |time: f64, start: f64, ribbons: i64, mesh: &str| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing particle birth demo")?;
        app.set_time(time);
        app.set_start(start);
        app.set_ribbons(ribbons);
        app.set_particle_mesh(mesh.into());
        for (name, value) in [
            ("time", Value::Float(time)),
            ("start", Value::Float(start)),
            ("ribbons", Value::Int(ribbons)),
            ("particle-mesh", Value::String(mesh.into())),
        ] {
            dynamic.set(name, value)?;
        }
        let png = generated.render(&mut renderer)?.to_vec();
        let other_png = interpreted.render(&mut other)?.to_vec();
        let (aot_view, _) = inspect(&generated)?;
        let (interpreter_view, _) = inspect(&interpreted)?;
        assert_eq!(
            aot_view.properties.get("particle-emitters"),
            interpreter_view.properties.get("particle-emitters")
        );
        assert!(png == other_png, "{time}, {start}, {ribbons}, {mesh}");
        Ok((xrack_assets::decode_png(&png)?, renderer.scene_draw_stats()))
    };
    let pink = |pixel: &[u8]| pixel[0] > 170 && pixel[2] > 125 && pixel[1] < 145;
    let at = |image: &xrack_assets::Raster, x: f64, y: f64| {
        let cx = (312.0 + x * 284.0 / 6.0).round() as i32;
        let cy = (142.0 - y * 284.0 / 6.0).round() as i32;
        assert!(
            ((cy - 2)..=(cy + 2)).any(|py| {
                ((cx - 2)..=(cx + 2)).any(|px| {
                    let index = (py as usize * image.size[0] as usize + px as usize) * 4;
                    pink(&image.rgba[index..index + 4])
                })
            }),
            "missing sprite born near {x}, {y}"
        );
    };
    let (first, uploaded): (_, SceneDrawStats) = frame(0.75, 0.0, 0, "")?;
    assert_eq!(uploaded.particle_track_uploads, 1);
    at(&first, -3.0, 0.375);
    at(&first, -1.5, 0.125);
    let (later, reused) = frame(1.75, 0.0, 0, "")?;
    assert_eq!(
        reused.particle_track_uploads,
        uploaded.particle_track_uploads
    );
    at(&later, -3.0, 0.875);
    at(&later, -1.5, 0.625);
    let rise = 0.125 * 0.5_f64.sqrt();
    at(&later, 1.5 + rise, rise);
    let (offset, _) = frame(0.95, 0.2, 0, "")?;
    let view_bytes = 624 * 284 * 4;
    assert_eq!(first.rgba[..view_bytes], offset.rgba[..view_bytes]);
    assert_eq!(first.rgba, frame(0.75, 0.0, 0, "")?.0.rgba);

    let (_, trails) = frame(1.75, 0.0, 8, "")?;
    assert!(trails.particle_trail_segments > reused.particle_trail_segments);
    let (_, models) = frame(1.75, 0.0, 0, "primitive:box")?;
    assert!(models.particle_model_instances > trails.particle_model_instances);
    assert!(models.particle_shadow_draws > trails.particle_shadow_draws);
    assert_eq!(
        models.particle_track_uploads,
        uploaded.particle_track_uploads
    );

    let mut app = weak.upgrade().ok_or("missing birth track demo")?;
    app.set_loop_births(true);
    dynamic.set("loop-births", Value::Bool(true))?;
    let (looped, loop_stats) = frame(2.75, 0.0, 0, "")?;
    at(&looped, -1.5, 0.125);
    assert_eq!(
        loop_stats.particle_track_uploads,
        uploaded.particle_track_uploads
    );
    let (_, loop_models) = frame(2.75, 0.0, 0, "primitive:box")?;
    assert!(loop_models.particle_model_instances > loop_stats.particle_model_instances);
    assert!(loop_models.particle_shadow_draws > loop_stats.particle_shadow_draws);
    app.set_loop_births(false);
    dynamic.set("loop-births", Value::Bool(false))?;

    let mut key = keys.row(2).ok_or("missing final key")?;
    key.position = Point3D::new(4.0, 0.0, 0.7);
    assert!(keys.set_row(2, key.clone()));
    let edited = dynamic_keys
        .model()
        .row(2)
        .and_then(|record| record.with_field(&["position".into()], Value::Point3D(key.position)))
        .ok_or("missing interpreted key position")?;
    assert!(dynamic_keys.model().set_row(2, edited.clone()));
    let (changed, changed_stats) = frame(1.75, 0.0, 0, "")?;
    assert_eq!(
        changed_stats.particle_track_uploads,
        uploaded.particle_track_uploads + 1
    );
    at(&changed, 2.0 + rise, rise);
    at(&changed, -3.0, 0.875);

    key.time = 0.5;
    assert!(keys.set_row(2, key));
    let unordered = edited
        .with_field(&["time".into()], Value::Float(0.5))
        .ok_or("missing interpreted key time")?;
    assert!(dynamic_keys.model().set_row(2, unordered));
    let (invalid, invalid_stats) = frame(1.75, 0.0, 0, "")?;
    assert_eq!(
        changed_stats.particle_track_uploads,
        invalid_stats.particle_track_uploads
    );
    assert!(!invalid.rgba[..view_bytes].chunks_exact(4).any(pink));
    Ok(())
}

#[test]
fn particle_birth_animation_bakes_ancestors_and_preserves_exact_step_keys() -> TestResult {
    use animation_blend_ui::ParticleClipDemo;
    use xrack_renderer_wgpu::{RenderDevice, SceneDrawStats};
    use xrack_runtime::scene3d::ParticleEmissionTrack;

    const NAME: &str = "examples/puzzle3d/animation_blend.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleClipDemo")?;
    let app = ParticleClipDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut render = |clip: &str, node: &str, time: f64, rate: f64| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing animation emission demo")?;
        app.set_clip(clip.into());
        app.set_node_selector(node.into());
        app.set_time(time);
        app.set_sample_rate(rate);
        for (name, value) in [
            ("clip", Value::String(clip.into())),
            ("node-selector", Value::String(node.into())),
            ("time", Value::Float(time)),
            ("sample-rate", Value::Float(rate)),
        ] {
            dynamic.set(name, value)?;
        }
        let a = aot.render(&mut renderer)?.to_vec();
        let b = interpreted.render(&mut other)?;
        assert!(a == b, "{clip}, {node}, {time}, {rate}");
        let (view, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            view.properties.get("particle-emitters")
        else {
            return Err("missing particle bindings".into());
        };
        let track = emitters
            .first()
            .map(|emitter| emitter.emission_track.clone());
        Ok((
            xrack_assets::decode_png(&a)?,
            track,
            renderer.scene_draw_stats(),
        ))
    };
    let at = |image: &xrack_assets::Raster, x: f64, y: f64| {
        let cx = (312.0 + x * 284.0 / 6.0).round() as i32;
        let cy = (142.0 - y * 284.0 / 6.0).round() as i32;
        ((cy - 2)..=(cy + 2)).any(|py| {
            ((cx - 2)..=(cx + 2)).any(|px| {
                let index = (py as usize * image.size[0] as usize + px as usize) * 4;
                let pixel = &image.rgba[index..index + 4];
                pixel[0] > 170 && pixel[2] > 125 && pixel[1] < 145
            })
        })
    };
    let (slide, first_track, first_stats): (_, Option<ParticleEmissionTrack>, SceneDrawStats) =
        render("Slide", "#1", 0.75, 60.0)?;
    let first_track = first_track.ok_or("missing Slide track")?;
    assert_eq!(
        first_track.keys().first().ok_or("empty Slide track")?[0],
        -3.0
    );
    assert_eq!(
        first_track.keys().last().ok_or("empty Slide track")?[0],
        3.0
    );
    assert!(at(&slide, -2.345, 0.1875));
    assert!(at(&slide, 0.405, 0.0625));
    let (moved, again, carried) = render("Slide", "#1", 1.1, 60.0)?;
    assert!(at(&moved, -2.17, 0.275));
    assert!(at(&moved, 3.33, 0.025));
    assert!(std::ptr::eq(
        first_track.keys(),
        again.ok_or("missing retained track")?.keys()
    ));
    assert_eq!(
        first_stats.particle_track_uploads,
        carried.particle_track_uploads
    );
    let (rewound, _, _) = render("Slide", "#1", 0.75, 60.0)?;
    assert_eq!(slide.rgba, rewound.rgba);

    let (step, stepped, _) = render("Step", "/#0/#1", 0.75, 1.0)?;
    let step_keys = stepped.ok_or("missing Step track")?;
    let [initial, before, after] = step_keys.keys() else {
        return Err("expected initial pose and both sides of the step".into());
    };
    assert_eq!(
        (initial[3], before[3], after[3]),
        (0.0, 1.0_f32.next_down(), 1.0)
    );
    assert_eq!((before[0], after[0]), (-3.0, 3.0));
    assert!(at(&step, -2.595, 0.0625));
    assert!(!at(&step, 0.405, 0.0625));
    let (after_step, _, _) = render("Step", "#1", 1.1, 1.0)?;
    assert!(at(&after_step, 3.33, 0.025));

    let (turned, _, _) = render("Turn", "#1", 0.75, 60.0)?;
    let cosine = 0.5_f64.sqrt();
    assert!(at(
        &turned,
        -3.0 + (0.28 + 0.25 * (0.5 - 0.25)) * cosine,
        (0.28 + 0.25 * (0.5 + 0.25)) * cosine,
    ));
    let (_, sibling, _) = render("Turn", "#2", 0.75, 60.0)?;
    assert_eq!(
        sibling.ok_or("missing static sibling track")?.keys().len(),
        1
    );
    assert!(render("missing", "#1", 1.1, 60.0)?.1.is_none());
    assert!(render("Step", "#999", 1.1, 60.0)?.1.is_none());

    let (_, clamped_track, clamped_stats) = render("Slide", "#1", 1.75, 60.0)?;
    let mut app = weak.upgrade().ok_or("missing animation emission demo")?;
    app.set_loop_births(true);
    dynamic.set("loop-births", Value::Bool(true))?;
    let (looped, wrap_track, wrap_stats) = render("Slide", "#1", 1.75, 60.0)?;
    assert!(at(&looped, -1.845, 0.4375));
    assert!(at(&looped, 0.905, 0.3125));
    assert!(at(&looped, -2.345, 0.1875));
    assert!(at(&looped, 0.405, 0.0625));
    assert!(std::ptr::eq(
        clamped_track.ok_or("missing clamped track")?.keys(),
        wrap_track.ok_or("missing looped track")?.keys(),
    ));
    assert_eq!(
        clamped_stats.particle_track_uploads,
        wrap_stats.particle_track_uploads
    );
    let (back, _, back_stats) = render("Slide", "#1", 0.75, 60.0)?;
    assert_eq!(
        wrap_stats.particle_track_uploads,
        back_stats.particle_track_uploads
    );
    assert!(at(&back, -2.345, 0.1875));
    let (again, _, _) = render("Slide", "#1", 1.75, 60.0)?;
    assert_eq!(looped.rgba, again.rgba);

    // Three births per cycle exercise the fractional phase and its carry.
    app.set_rate(3.0);
    dynamic.set("rate", Value::Float(3.0))?;
    let (boundary, _, _) = render("Slide", "#1", 1.1, 60.0)?;
    assert!(at(&boundary, -2.67, 0.025));
    assert!(!at(&boundary, 3.33, 0.025));
    let (step_loop, _, _) = render("Step", "#1", 1.1, 1.0)?;
    assert!(at(&step_loop, -2.67, 0.025));
    assert!(!at(&step_loop, 3.33, 0.025));

    app.set_rate(0.0);
    app.set_scheduled(true);
    dynamic.set("rate", Value::Float(0.0))?;
    dynamic.set("scheduled", Value::Bool(true))?;
    let (early, _, before_bursts) = render("Slide", "#1", 0.125, 60.0)?;
    assert!(!at(&early, -1.22, 0.0));
    let (overlap, _, sprites) = render("Slide", "#1", 0.7, 60.0)?;
    assert!(at(&overlap, -0.995, 0.1125));
    assert!(at(&overlap, 0.38, 0.05));
    assert_eq!(sprites.particle_draws - before_bursts.particle_draws, 1);
    assert_eq!(
        sprites.particle_instances - before_bursts.particle_instances,
        2
    );
    let (crossed, _, crossed_stats) = render("Slide", "#1", 1.1, 60.0)?;
    assert!(at(&crossed, 1.955, 0.0875));
    assert!(at(&crossed, -2.67, 0.025));
    assert!(!at(&crossed, 3.33, 0.025));
    assert_eq!(
        crossed_stats.particle_instances - sprites.particle_instances,
        4
    );
    assert_eq!(overlap.rgba, render("Slide", "#1", 0.7, 60.0)?.0.rgba);
    app.set_loop_births(false);
    dynamic.set("loop-births", Value::Bool(false))?;
    let (clamped, _, _) = render("Slide", "#1", 1.1, 60.0)?;
    assert!(at(&clamped, 3.33, 0.025));
    assert!(!at(&clamped, -2.67, 0.025));

    // Mutating a shared list also has to invalidate its prepared schedule.
    let authored = app.model_scheduled_bursts();
    let Value::RecordList(interpreted_bursts) = dynamic.get("scheduled-bursts")? else {
        return Err("missing interpreted schedule".into());
    };
    let event = authored.row(0).ok_or("missing scheduled burst")?;
    let interpreted_event = interpreted_bursts
        .model()
        .row(0)
        .ok_or("missing interpreted burst")?;
    let (.., before_batch_split) = render("Slide", "#1", 0.85, 60.0)?;
    for _ in 0..18 {
        authored.push(event.clone());
        interpreted_bursts.model().push(interpreted_event.clone());
    }
    let (_, _, batches) = render("Slide", "#1", 0.85, 60.0)?;
    assert_eq!(
        batches.particle_draws - before_batch_split.particle_draws,
        2
    );
    assert_eq!(
        batches.particle_instances - before_batch_split.particle_instances,
        21
    );
    Ok(())
}

#[test]
fn camera_target_up_and_picking_share_one_pose_in_both_backends() -> TestResult {
    use camera_aim_ui::CameraAimDemo;
    use xrack_runtime::{Point3D, Quaternion3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/camera_aim.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CameraAimDemo")?;
    let app = CameraAimDemo::new();
    let weak = app.as_weak();
    let focus = app.get_focus();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let standard_eye = Point3D::new(0.0, 2.5, 8.0);
    let moving_eye = Point3D::new(0.9, 3.6, 8.3);
    let overhead = Point3D::new(focus.x, 8.0, focus.z);
    let target = Point3D::new(1.6, 0.5, -0.6);
    let world_up = Vector3D::new(0.0, 1.0, 0.0);
    let map_up = Vector3D::new(0.0, 0.0, -1.0);
    let view = [440.0, 274.0];
    let near = |a: f64, b: f64| assert!((a - b).abs() < 2e-3, "{a} != {b}");
    let camera = |preview: &PreviewScene| -> TestResult<SceneCamera> {
        let (node, _) = inspect(preview)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = node.properties.get("model")
        else {
            return Err("missing prepared camera scene".into());
        };
        scene
            .camera("eye", view)
            .ok_or("missing aimed camera".into())
    };
    let mut pictures = Vec::new();
    let mut uploads = None;
    for (eye, up, follow, visible, expected) in [
        (standard_eye, world_up, false, true, "point"),
        (moving_eye, world_up, true, true, "target"),
        (
            moving_eye,
            Vector3D::new(1.0, 0.0, 0.0),
            true,
            true,
            "target",
        ),
        (overhead, map_up, true, false, "point"),
        (overhead, world_up, true, false, "point"),
    ] {
        let mut app = weak.upgrade().ok_or("missing camera aim demo")?;
        app.set_eye(eye);
        app.set_target(target);
        app.set_up(up);
        app.set_follow_node(follow);
        app.set_show_target(visible);
        for (name, value) in [
            ("eye", eye.into()),
            ("target", target.into()),
            ("up", up.into()),
            ("follow-node", follow.into()),
            ("show-target", visible.into()),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut renderer)?.to_vec();
        assert_eq!(png.as_slice(), interpreted.render(&mut renderer)?);
        let current_uploads = renderer.scene_mesh_uploads();
        assert_eq!(*uploads.get_or_insert(current_uploads), current_uploads);
        pictures.push(png);

        let projected = app.get_projected();
        assert!(projected.inside);
        near(projected.point.x.0, view[0] / 2.0);
        near(projected.point.y.0, view[1] / 2.0);
        assert_eq!(dynamic.get("projected")?, projected.into());
        assert_eq!(app.get_aimed_hit().object_id, expected);
        assert_eq!(dynamic.get("aimed-hit")?, app.get_aimed_hit().into());
        assert_eq!(dynamic.get("marker-aim")?, app.get_marker_aim().into());
        assert_eq!(dynamic.get("view-aim")?, app.get_view_aim().into());
        let pose = camera(&aot)?;
        assert!(pose.same_frustum(&camera(&interpreted)?));
        if eye == overhead {
            let north = pose.project(Point3D::new(focus.x, focus.y, focus.z - 1.0));
            near(north.point.x.0, view[0] / 2.0);
            assert!(north.point.y.0 < view[1] / 2.0);
        }
    }
    assert_ne!(pictures[0], pictures[1]);
    assert_ne!(pictures[1], pictures[2]);
    assert_ne!(pictures[2], pictures[3]);

    let mut app = weak.upgrade().ok_or("missing camera aim demo")?;
    let roll = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 0.0, 1.0), 90.0);
    app.set_eye(focus);
    app.set_authored_orientation(roll);
    dynamic.set("eye", focus.into())?;
    dynamic.set("authored-orientation", roll.into())?;
    let png = aot.render(&mut renderer)?.to_vec();
    assert_eq!(png.as_slice(), interpreted.render(&mut renderer)?);
    let pose = camera(&aot)?;
    let ahead = pose.project(Point3D::new(focus.x, focus.y, focus.z - 3.0));
    near(ahead.point.x.0, view[0] / 2.0);
    near(ahead.point.y.0, view[1] / 2.0);
    let up = pose.project(Point3D::new(focus.x - 1.0, focus.y, focus.z - 3.0));
    near(up.point.x.0, view[0] / 2.0);
    assert!(up.point.y.0 < view[1] / 2.0);
    Ok(())
}

#[test]
fn named_viewport_textures_compose_into_live_images_and_retained_layers() -> TestResult {
    use viewport_image_ui::ViewportImageDemo;

    const NAME: &str = "examples/puzzle3d/viewport_image.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ViewportImageDemo")?;
    let app = ViewportImageDemo::new();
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
    let mut frame = |renders| -> TestResult<_> {
        let before = aot_gpu.scene_draw_stats().viewport_renders;
        let other = interpreted_gpu.scene_draw_stats().viewport_renders;
        let png = aot.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreted_gpu)?);
        let stats = aot_gpu.scene_draw_stats();
        assert_eq!(stats.viewport_renders - before, renders);
        assert_eq!(
            interpreted_gpu.scene_draw_stats().viewport_renders - other,
            renders
        );
        Ok((xrack_assets::decode_png(png)?.rgba, stats))
    };
    let pixel = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
        let offset = (436 * y + x) * 4;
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
    let (initial, stats) = frame(1)?;
    assert_eq!(stats.item_texture_captures, 2);
    assert_eq!(
        stats.viewport_texture_composites, 0,
        "the hidden viewport never paints itself"
    );
    assert_eq!(
        pixel(&initial, 20, 60),
        [0, 0, 0, 255],
        "contain leaves letterboxing"
    );
    near(pixel(&initial, 42, 55), [0, 76, 128, 255]);
    near(pixel(&initial, 245, 56), [0, 76, 128, 255]);
    assert_eq!(initial, frame(0)?.0);

    let mut app = weak.upgrade().ok_or("missing live image demo")?;
    app.set_orange(true);
    dynamic.set("orange", true.into())?;
    let (orange, stats) = frame(1)?;
    near(pixel(&orange, 42, 55), [128, 54, 0, 255]);
    near(pixel(&orange, 245, 56), [128, 54, 0, 255]);
    assert_eq!(stats.item_texture_captures, 4);

    app.set_tinted(true);
    dynamic.set("tinted", true.into())?;
    let (tint, _) = frame(0)?;
    near(pixel(&tint, 245, 56), [104, 69, 125, 255]);
    app.set_tiled(true);
    dynamic.set("tiled", true.into())?;
    let (tiles, _) = frame(0)?;
    let mut swatch = std::collections::BTreeSet::new();
    for y in 45..71 {
        for x in 229..255 {
            let actual = pixel(&tiles, x, y);
            swatch.insert(actual);
            assert_eq!(actual, pixel(&tiles, x + 32, y));
            assert_eq!(actual, pixel(&tiles, x, y + 32));
        }
    }
    assert!(
        swatch.len() > 1,
        "the cropped tile includes the edge of the model"
    );
    app.set_tiled(false);
    dynamic.set("tiled", false.into())?;
    app.set_feedback(true);
    dynamic.set("feedback", true.into())?;
    let (cycle, _) = frame(0)?;
    assert_eq!(pixel(&cycle, 245, 56), [0, 0, 0, 255]);
    assert_eq!(cycle, frame(0)?.0);
    app.set_show_feed(false);
    dynamic.set("show-feed", false.into())?;
    let (missing, _) = frame(0)?;
    assert_eq!(pixel(&missing, 42, 55), [0, 0, 0, 255]);
    Ok(())
}

#[test]
fn sprite_sheets_animate_share_textures_and_preserve_both_backends() -> TestResult {
    use sprite_particles_ui::SpriteParticlesDemo;

    const NAME: &str = "examples/puzzle3d/sprite_particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("SpriteParticlesDemo")?;
    let app = SpriteParticlesDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut interpreter_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        animation: &'static str,
        interpolate: bool,
        random: bool,
        weighted: bool,
        cells: i64,
    }
    let base = State {
        time: 0.1,
        animation: "loop",
        interpolate: false,
        random: true,
        weighted: true,
        cells: 4,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing sprite particle demo")?;
        app.set_time(state.time);
        app.set_playback(state.animation.into());
        app.set_interpolate_frames(state.interpolate);
        app.set_random_start(state.random);
        app.set_weighted(state.weighted);
        app.set_cells(state.cells);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("playback", Value::String(state.animation.into())),
            ("interpolate-frames", Value::Bool(state.interpolate)),
            ("random-start", Value::Bool(state.random)),
            ("weighted", Value::Bool(state.weighted)),
            ("cells", Value::Int(state.cells)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut interpreter_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.particle_texture_uploads,
            interpreter_gpu.scene_draw_stats().particle_texture_uploads
        );
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_draws - before.particle_draws,
            after.particle_instances - before.particle_instances,
            after.particle_texture_uploads - before.particle_texture_uploads,
        ))
    };
    let viewport_pixel = |image: &xrack_assets::Raster| scene_pixel(image, [66, 77]);
    let (first, draws, sprites, uploads) = render(base)?;
    let [red, green, blue, _] = viewport_pixel(&first);
    assert!(red > 235 && green < 65 && blue < 80);
    assert_eq!((draws, sprites, uploads), (2, 46, 2));
    assert_eq!(
        render(base)?.1,
        0,
        "the stationary viewport caches its texture"
    );

    let (next, draws, sprites, uploads) = render(State { time: 0.42, ..base })?;
    let [red, green, blue, _] = viewport_pixel(&next);
    assert!(green > 225 && red < 95 && blue < 115);
    assert_eq!((draws, sprites, uploads), (2, 46, 0));
    let repeated = render(State { time: 1.3, ..base })?.0;
    assert_eq!(viewport_pixel(&repeated), viewport_pixel(&render(base)?.0));

    let reversed = render(State {
        animation: "reverse",
        ..base
    })?
    .0;
    let [red, green, blue, _] = viewport_pixel(&reversed);
    assert!(red > 235 && green > 170 && blue < 75);
    let back = render(State {
        time: 0.92,
        animation: "ping-pong",
        ..base
    })?
    .0;
    let [red, green, blue, _] = viewport_pixel(&back);
    assert!(blue > 235 && green > 135 && red < 85);
    let reverse_ping = render(State {
        animation: "ping-pong-reverse",
        ..base
    })?
    .0;
    assert_eq!(viewport_pixel(&reversed), viewport_pixel(&reverse_ping));
    let once = render(State {
        time: 1.7,
        animation: "once",
        ..base
    })?
    .0;
    assert_eq!(viewport_pixel(&reversed), viewport_pixel(&once));
    let held = render(State {
        time: 0.94,
        animation: "single-frame",
        ..base
    })?
    .0;
    assert_eq!(viewport_pixel(&repeated), viewport_pixel(&held));

    let mixed = render(State {
        time: 0.15,
        interpolate: true,
        ..base
    })?
    .0;
    let [red, green, blue, _] = viewport_pixel(&mixed);
    assert!(red > 145 && green > 145 && blue < 110, "linear frame blend");
    let (_, draws, sprites, uploads) = render(State {
        weighted: false,
        ..base
    })?;
    assert_eq!(
        (draws, sprites, uploads),
        (3, 46, 0),
        "source-over keeps A/B/A order"
    );
    let still = render(State {
        random: false,
        ..base
    })?
    .0;
    let randomized = render(base)?.0;
    assert_eq!(viewport_pixel(&still), viewport_pixel(&randomized));
    assert_ne!(
        still.rgba[..620 * 320 * 4],
        randomized.rgba[..620 * 320 * 4]
    );

    let (fallback, draws, sprites, uploads) = render(State { cells: 5, ..base })?;
    let [red, green, blue, _] = viewport_pixel(&fallback);
    assert!(
        red > 235 && green > 235 && blue > 235,
        "invalid sheet uses the soft disc"
    );
    assert_eq!((draws, sprites, uploads), (2, 46, 0));
    Ok(())
}

#[test]
fn tracked_click_bursts_keep_world_pose_and_retained_row_seeds_in_both_backends() -> TestResult {
    use particle_trails_ui::ParticleImpactDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/particle_trails.xr";
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleImpactDemo")?;
    let app = ParticleImpactDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing impact demo")?;
    app.set_count(3);
    app.set_spread(false);
    dynamic.set("count", Value::Int(3))?;
    dynamic.set("spread", Value::Bool(false))?;
    let mut frame = |app: &mut ParticleImpactDemo,
                     clock: f64,
                     click: Option<Point>|
     -> TestResult<_> {
        app.set_time(clock);
        dynamic.set("time", Value::Float(clock))?;
        if let Some(point) = click {
            generated.render(&mut gpu)?;
            interpreted.render(&mut other)?;
            let contact = PointerContact {
                id: 1,
                primary: true,
                event: xrack_runtime::PointerEvent {
                    button: xrack_runtime::PointerButton::Primary,
                    ..Default::default()
                },
            };
            for (scene, renderer) in [(&mut generated, &mut gpu), (&mut interpreted, &mut other)] {
                assert!(scene.press_contact(contact, point, false));
                scene.render(renderer)?;
                assert!(scene.finish_contact(contact, point, true, false));
            }
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(
            dynamic.get("impact-count")?,
            Value::Int(app.get_impact_count())
        );
        Ok((
            xrack_assets::decode_png(&png)?,
            before,
            gpu.scene_draw_stats(),
        ))
    };
    let magenta = |pixel: &[u8]| pixel[0] > 170 && pixel[2] > 125 && pixel[1] < 145;
    let at = |image: &xrack_assets::Raster, x: usize, y: usize| {
        ((y - 2)..=(y + 2)).any(|py| {
            ((x - 2)..=(x + 2)).any(|px| {
                let index = (py * image.size[0] as usize + px) * 4;
                magenta(&image.rgba[index..index + 4])
            })
        })
    };
    let (_, before, missed) = frame(&mut app, 0.2, Some(Point { x: 30.0, y: 142.0 }))?;
    assert_eq!(app.get_impact_count(), 0);
    assert_eq!(before.particle_instances, missed.particle_instances);
    let (first, before, added) = frame(&mut app, 0.2, Some(Point { x: 163.0, y: 142.0 }))?;
    assert_eq!(
        app.model_impacts().len(),
        1,
        "the release should record a world hit"
    );
    assert_eq!(app.get_impact_count(), 1);
    assert_eq!(added.particle_instances - before.particle_instances, 1);
    assert!(at(&first, 163, 142));
    app.set_upward(false);
    dynamic.set("upward", Value::Bool(false))?;
    frame(&mut app, 0.4, Some(Point { x: 439.0, y: 142.0 }))?;
    assert_eq!(app.get_impact_count(), 2);
    let (both, before, after) = frame(&mut app, 0.8, None)?;
    assert!(at(&both, 163, 99) && at(&both, 163, 114) && at(&both, 163, 128));
    assert!(at(&both, 439, 142) && at(&both, 453, 142) && at(&both, 467, 142));
    assert_eq!(after.particle_draws - before.particle_draws, 1);
    assert_eq!(after.particle_instances - before.particle_instances, 6);

    app.set_parent_name("missing-anchor".into());
    dynamic.set("parent-name", Value::String("missing-anchor".into()))?;
    assert_eq!(both.rgba, frame(&mut app, 0.8, None)?.0.rgba);
    app.set_parent_name(String::new());
    dynamic.set("parent-name", Value::String(String::new()))?;
    app.set_track(true);
    app.set_rate(2.0);
    dynamic.set("track", Value::Bool(true))?;
    dynamic.set("rate", Value::Float(2.0))?;
    let (mixed, before, after) = frame(&mut app, 0.81, None)?;
    assert!(at(&mixed, 163, 99) && at(&mixed, 467, 142));
    assert!(at(&mixed, 334, 251));
    assert_eq!(after.particle_draws - before.particle_draws, 2);
    assert_eq!(
        after.particle_track_uploads - before.particle_track_uploads,
        1
    );

    app.set_track(false);
    app.set_rate(0.0);
    app.set_spread(true);
    dynamic.set("track", Value::Bool(false))?;
    dynamic.set("rate", Value::Float(0.0))?;
    dynamic.set("spread", Value::Bool(true))?;
    let spread = frame(&mut app, 0.8, None)?.0;
    let Value::RecordList(events) = dynamic.get("impacts")? else {
        return Err("missing impact event model".into());
    };
    assert!(app.model_impacts().remove(0).is_some());
    assert!(events.model().remove(0).is_some());
    let retained = frame(&mut app, 0.8, None)?.0;
    for (before, after) in spread.rgba[..624 * 284 * 4]
        .chunks_exact(624 * 4)
        .zip(retained.rgba.chunks_exact(624 * 4))
    {
        assert_eq!(
            &before[312 * 4..],
            &after[312 * 4..],
            "pruning changed the retained event"
        );
    }
    let (_, before, future) = frame(&mut app, 0.1, None)?;
    assert_eq!(before.particle_instances, future.particle_instances);
    assert_eq!(retained.rgba, frame(&mut app, 0.8, None)?.0.rgba);

    app.set_ribbons(true);
    dynamic.set("ribbons", Value::Bool(true))?;
    let (_, before, trails) = frame(&mut app, 0.85, None)?;
    assert!(trails.particle_trail_segments > before.particle_trail_segments);
    app.set_model_particles(true);
    dynamic.set("model-particles", Value::Bool(true))?;
    let (_, before, model) = frame(&mut app, 0.85, None)?;
    assert!(model.particle_model_instances > before.particle_model_instances);
    let (view, _) = inspect(&generated)?;
    let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
        view.properties.get("particle-emitters")
    else {
        return Err("missing positioned caster".into());
    };
    let emitter = emitters.first().ok_or("missing emitter")?;
    let sample = emitter
        .samples(0.85, 16)
        .next()
        .ok_or("missing impact sample")?;
    let [min, max] = emitter
        .shadow_bounds(&sample, None, std::iter::empty())
        .ok_or("missing caster bounds")?;
    assert!(min[0] > 2.3 && max[0] > 3.5, "{min:?} through {max:?}");
    Ok(())
}

#[test]
fn closest_point_queries_track_pose_target_and_layers_in_both_backends() -> TestResult {
    use closest_surface_ui::ClosestSurfaceDemo;
    use xrack_runtime::Hit3D;

    const NAME: &str = "examples/puzzle3d/closest_surface.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ClosestSurfaceDemo")?;
    let mut app = ClosestSurfaceDemo::new();
    #[derive(Clone, Copy, Debug)]
    struct Query<'a> {
        x: f64,
        radius: f64,
        target: &'a str,
        time: f64,
        layers: i64,
        skin: bool,
        visible: bool,
        pickable: bool,
        yaw: f64,
    }
    let base = Query {
        x: 0.25,
        radius: 2.2,
        target: "",
        time: 0.0,
        layers: 1,
        skin: false,
        visible: true,
        pickable: true,
        yaw: 0.0,
    };
    let mut query = |query: Query<'_>| -> TestResult<Hit3D> {
        app.set_probe_x(query.x);
        app.set_reach(query.radius);
        app.set_target(query.target.into());
        app.set_time(query.time);
        app.set_layers(query.layers);
        app.set_skin(query.skin);
        app.set_visible_wall(query.visible);
        app.set_pickable_wall(query.pickable);
        app.set_wall_yaw(query.yaw);
        for (name, value) in [
            ("probe-x", Value::Float(query.x)),
            ("reach", Value::Float(query.radius)),
            ("target", Value::String(query.target.into())),
            ("time", Value::Float(query.time)),
            ("layers", Value::Int(query.layers)),
            ("skin", Value::Bool(query.skin)),
            ("visible-wall", Value::Bool(query.visible)),
            ("pickable-wall", Value::Bool(query.pickable)),
            ("wall-yaw", Value::Float(query.yaw)),
        ] {
            dynamic.set(name, value)?;
        }
        let result = app.get_result();
        assert_eq!(dynamic.get("result")?, Value::Hit3D(result.clone()));
        Ok(result)
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 1e-3, "{actual} != {expected}");
    };
    let wall = query(base)?;
    assert!(wall.valid);
    assert_eq!((&*wall.object_id, wall.row_index), ("wall", 1));
    near(wall.position.x, 0.25);
    near(wall.position.y, 0.3);
    near(wall.position.z, 0.45);
    near(wall.local_position.z, 0.5);
    near(wall.distance, 1.4);
    near(wall.normal.z, 1.0);

    let tilted = query(Query { yaw: 30.0, ..base })?;
    assert!(tilted.valid);
    near(tilted.distance, 1.85 * 30.0_f64.to_radians().cos() - 0.45);
    near(tilted.normal.x.abs(), 0.5);
    near(tilted.normal.z, 30.0_f64.to_radians().cos());

    for case in [
        Query { layers: 0, ..base },
        Query {
            radius: 1.39,
            ..base
        },
        Query {
            radius: -1.0,
            ..base
        },
        Query {
            pickable: false,
            radius: 1.6,
            ..base
        },
        Query {
            visible: false,
            radius: 1.6,
            ..base
        },
        Query {
            target: "missing",
            ..base
        },
        Query {
            target: "beacon",
            ..base
        },
    ] {
        assert_eq!(query(case)?, Hit3D::default(), "{case:?}");
    }

    let beacon = query(Query {
        target: "beacon",
        layers: 3,
        x: 2.7,
        ..base
    })?;
    assert!(beacon.valid && beacon.object_id == "beacon" && beacon.row_index == 2);
    near(beacon.position.z, 0.72);
    near(beacon.distance, 1.13);

    for skin in [false, true] {
        let first = Query {
            target: "panel",
            x: if skin { -3.55 } else { -2.02 },
            radius: 4.0,
            skin,
            ..base
        };
        let initial = query(first)?;
        let moved = query(Query {
            time: 0.83,
            ..first
        })?;
        assert!(initial.valid && moved.valid && moved.object_id == "panel");
        assert!(
            (initial.distance - moved.distance).abs() > 0.02,
            "initial={initial:?}, moved={moved:?}, skin={skin}"
        );
        assert_ne!(initial.local_position, moved.local_position);
        assert!((0.0..=1.0).contains(&moved.u) && (0.0..=1.0).contains(&moved.v));
        assert_eq!(query(first)?, initial);
    }
    Ok(())
}

#[test]
fn scene_shape_particles_share_posed_surface_across_backends_and_consumers() -> TestResult {
    use particle_mesh_emitters_ui::ParticleSceneShapeDemo;

    const NAME: &str = "examples/puzzle3d/particle_mesh_emitters.xr";
    const WIDTH: usize = 640;
    const HEIGHT: usize = 340;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleSceneShapeDemo")?;
    let app = ParticleSceneShapeDemo::new();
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
        attract: bool,
        exclude: bool,
        hide: bool,
        crop: bool,
        move_root: f64,
        root: &'static str,
    }
    let base = State {
        time: 0.82,
        attract: false,
        exclude: false,
        hide: false,
        crop: false,
        move_root: 0.0,
        root: "rig",
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing scene shape demo")?;
        app.set_time(state.time);
        app.set_attract(state.attract);
        app.set_exclude_right(state.exclude);
        app.set_hide_right(state.hide);
        app.set_crop(state.crop);
        app.set_move_root(state.move_root);
        app.set_root_id(state.root.into());
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("attract", Value::Bool(state.attract)),
            ("exclude-right", Value::Bool(state.exclude)),
            ("hide-right", Value::Bool(state.hide)),
            ("crop", Value::Bool(state.crop)),
            ("move-root", Value::Float(state.move_root)),
            ("root-id", Value::String(state.root.into())),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats().particle_mesh_uploads;
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == dynamic.render(&mut other_gpu)?,
            "scene sampler mismatch at time {}, attract={}, exclude={}, hide={}, crop={}, root={}, move={}",
            state.time,
            state.attract,
            state.exclude,
            state.hide,
            state.crop,
            state.root,
            state.move_root,
        );
        let image = xrack_assets::decode_png(&png)?;
        let points: Vec<_> = image.rgba[..WIDTH * HEIGHT * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                (p[0] > 100 && p[0] > p[2].saturating_add(27)).then_some([i % WIDTH, i / WIDTH])
            })
            .collect();
        Ok((
            points,
            gpu.scene_draw_stats().particle_mesh_uploads - before,
        ))
    };
    let in_band = |points: &[[usize; 2]], from, to| {
        points
            .iter()
            .filter(|[x, _]| (from..to).contains(x))
            .count()
    };
    let (births, uploads) = render(base)?;
    assert_eq!(uploads, 1);
    assert!(in_band(&births, 175, 293) > 1200);
    assert!(in_band(&births, 366, 443) > 300);
    assert_eq!(
        in_band(&births, 296, 355),
        0,
        "hidden geometry is not sampled"
    );
    assert_eq!(
        in_band(&births, 460, 640),
        0,
        "the unrelated node is outside the subtree"
    );
    assert_eq!(render(State { time: 1.1, ..base })?.1, 0);
    let (targets, uploads) = render(State {
        attract: true,
        ..base
    })?;
    assert_eq!(
        uploads, 0,
        "emitter and attractor share the GPU surface table"
    );
    assert!(in_band(&targets, 175, 293) > 1200 && in_band(&targets, 366, 443) > 300);
    assert!(targets.iter().all(|[_, y]| *y < 201));

    let (filtered, filtered_uploads) = render(State {
        exclude: true,
        ..base
    })?;
    assert_eq!(
        filtered_uploads, 1,
        "changing the sampled triangles builds a new table"
    );
    assert!(in_band(&filtered, 175, 293) > 1000);
    assert_eq!(
        in_band(&filtered, 360, 443),
        0,
        "excluding a group excludes its children"
    );
    let (hidden, hidden_uploads) = render(State { hide: true, ..base })?;
    assert_eq!(
        hidden_uploads, 0,
        "hiding and excluding select identical triangles"
    );
    assert!(in_band(&hidden, 175, 293) > 1000);
    assert_eq!(in_band(&hidden, 360, 443), 0);
    assert!(
        render(State {
            root: "unknown",
            ..base
        })?
        .0
        .is_empty()
    );

    let crop = State { crop: true, ..base };
    let (clipped, clipped_uploads) = render(crop)?;
    assert_eq!(clipped_uploads, 1, "new clipping bounds use a new table");
    assert!(clipped.len() > 300 && clipped.iter().all(|[x, _]| (192..252).contains(x)));
    let (moved, _) = render(State {
        move_root: 1.3,
        ..crop
    })?;
    let x_min = |points: &[[usize; 2]]| points.iter().map(|p| p[0]).min().unwrap_or(0);
    let shift = x_min(&moved).saturating_sub(x_min(&clipped));
    assert!((70..=76).contains(&shift), "measured shift: {shift}px");
    Ok(())
}

#[test]
fn joint_mechanisms_match_in_aot_and_interpreter() -> TestResult {
    use physics_joints_ui::PhysicsJointsDemo;

    const NAME: &str = "examples/puzzle3d/physics_joints.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("PhysicsJointsDemo")?;
    let demo = PhysicsJointsDemo::new();
    let weak = demo.as_weak();
    let mut native_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut native_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut demo = weak.upgrade().ok_or("missing joint mechanisms demo")?;
    let mut snapshot = || -> TestResult<Vec<u8>> {
        let image = native_view.render(&mut native_gpu)?.to_vec();
        assert_eq!(
            image.as_slice(),
            interpreter_view.render(&mut interpreter_gpu)?
        );
        Ok(image)
    };
    let advance = |demo: &mut PhysicsJointsDemo, steps| -> TestResult {
        for _ in 0..steps {
            demo.invoke_advance();
            interpreted.invoke("advance", &[])?;
        }
        Ok(())
    };

    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    for joint in [
        demo.get_fixed_joint(),
        demo.get_hinge(),
        demo.get_rail(),
        demo.get_ball_joint(),
        demo.get_tether(),
    ] {
        assert!(joint > 0);
    }
    let initial_image = snapshot()?;
    demo.set_inspect_rig(true);
    interpreted.set("inspect-rig", Value::Bool(true))?;
    assert_ne!(initial_image, snapshot()?);
    demo.set_inspect_rig(false);
    interpreted.set("inspect-rig", Value::Bool(false))?;
    assert_eq!(initial_image, snapshot()?);
    let knob = demo.get_knob_position();
    let swing = demo.get_swing_position();
    demo.invoke_nudge();
    interpreted.invoke("nudge", &[])?;
    advance(&mut demo, 36)?;
    assert!(demo.get_swing_position().x > swing.x + 0.3);
    assert!((demo.get_tether_span() - 1.35).abs() < 0.025);
    assert_eq!(
        interpreted.get("swing-position")?,
        Value::Point3D(demo.get_swing_position())
    );
    assert_eq!(
        interpreted.get("tether-span")?,
        Value::Float(demo.get_tether_span())
    );
    advance(&mut demo, 110)?;
    assert!(
        (demo.get_door_angle() - 70.0).abs() < 1.5,
        "{}",
        demo.get_door_angle()
    );
    assert!((demo.get_slider_travel() - 1.2).abs() < 0.025);
    assert!(demo.get_knob_position().z < knob.z - 0.8);
    assert_eq!(
        interpreted.get("knob-position")?,
        Value::Point3D(demo.get_knob_position())
    );
    assert_ne!(initial_image, snapshot()?);

    demo.invoke_tighten();
    interpreted.invoke("tighten", &[])?;
    advance(&mut demo, 90)?;
    assert!((demo.get_door_angle() - 25.0).abs() < 1.5);
    assert!((demo.get_slider_travel() - 0.5).abs() < 0.025);
    demo.invoke_drive(false);
    interpreted.invoke("drive", &[Value::Bool(false)])?;
    advance(&mut demo, 90)?;
    assert!((demo.get_door_angle() + 20.0).abs() < 1.5);
    assert!((demo.get_slider_travel() + 0.5).abs() < 0.025);
    assert_eq!(
        interpreted.get("door-angle")?,
        Value::Float(demo.get_door_angle())
    );
    assert_eq!(
        interpreted.get("slider-travel")?,
        Value::Float(demo.get_slider_travel())
    );
    let _ = snapshot()?;
    let post = demo.get_post();
    let door = demo.get_door();
    let hinge = demo.get_hinge();
    let rail = demo.get_rail();
    let knob_joint = demo.get_fixed_joint();
    let door_pose = demo.get_door_position();
    let slider_pose = demo.get_slider_position();
    let apply = |demo: &mut PhysicsJointsDemo, broken| -> TestResult {
        demo.invoke_apply_rig(true, broken);
        interpreted.invoke("apply-rig", &[Value::Bool(true), Value::Bool(broken)])?;
        assert_eq!(demo.get_accepted(), !broken);
        for (name, handle) in [
            ("post", demo.get_post()),
            ("door", demo.get_door()),
            ("rail", demo.get_rail()),
            ("hinge", demo.get_hinge()),
            ("fixed-joint", demo.get_fixed_joint()),
        ] {
            assert_eq!(interpreted.get(name)?, Value::Int(handle));
        }
        assert_eq!(demo.get_door(), door);
        assert_eq!(demo.get_rail(), rail);
        assert_eq!(demo.get_fixed_joint(), knob_joint);
        assert_eq!(demo.get_door_position(), door_pose);
        assert_eq!(demo.get_slider_position(), slider_pose);
        Ok(())
    };
    apply(&mut demo, true)?;
    assert_eq!(demo.get_post(), post);
    assert_eq!(demo.get_hinge(), hinge);
    assert!(!demo.get_wide_post());
    let rejected = snapshot()?;
    apply(&mut demo, false)?;
    assert_ne!(demo.get_post(), post);
    assert_ne!(demo.get_hinge(), hinge);
    assert!(demo.get_wide_post());
    assert_ne!(snapshot()?, rejected);
    Ok(())
}

#[test]
fn meshopt_buffer_views_preserve_geometry_lines_and_animation_in_both_backends() -> TestResult {
    use meshopt_assets_ui::MeshoptAssetsDemo;

    const SOURCE: &str = "examples/puzzle3d/meshopt_assets.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    for file in [
        "models/meshopt-reference.glb",
        "models/meshopt-v0.glb",
        "models/meshopt-v1.gltf",
        "models/meshopt-v1.bin",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(file)));
    }
    assert!(
        !inputs
            .iter()
            .any(|path| path.ends_with("meshopt-fallback.bin")),
        "only the compressed buffer is a runtime dependency"
    );
    let app = MeshoptAssetsDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("MeshoptAssetsDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing meshopt demo")?;
    let mut draw = |app: &mut MeshoptAssetsDemo, encoding: i64, time: f64| -> TestResult<_> {
        app.set_encoding(encoding);
        app.set_pose_time(time);
        dynamic.set("encoding", Value::Int(encoding))?;
        dynamic.set("pose-time", Value::Float(time))?;
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "encoding={encoding}, time={time}"
        );
        let hit = app.get_contact();
        assert_eq!(Value::Hit3D(hit.clone()), dynamic.get("contact")?);
        assert!(
            hit.valid && hit.object_id == "panel" && hit.mesh_node_index == 0,
            "{hit:?}"
        );
        Ok((png, hit))
    };

    let mut previous = None;
    for time in [0.0, 0.65] {
        let (raw, raw_hit) = draw(&mut app, 0, time)?;
        for encoding in [1, 2] {
            let (compressed, hit) = draw(&mut app, encoding, time)?;
            assert!(
                raw == compressed,
                "meshopt and raw pixels diverged at {time}, encoding {encoding}"
            );
            assert_eq!(hit, raw_hit);
        }
        assert!(previous.as_ref().is_none_or(|frame| *frame != raw));
        previous = Some(raw);
    }
    Ok(())
}

#[test]
fn draco_triangle_meshes_preserve_skin_morph_and_picking_in_both_backends() -> TestResult {
    use draco_assets_ui::DracoAssetsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/draco_assets.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    for file in [
        "draco-card-reference.glb",
        "draco-card-required.glb",
        "draco-card-external.gltf",
        "draco-card-compressed.bin",
        "draco-card-animation.bin",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(file)));
    }
    assert!(
        !inputs
            .iter()
            .any(|path| path.ends_with("draco-card-fallback.bin"))
    );
    let app = DracoAssetsDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("DracoAssetsDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing Draco demo")?;
    let mut previous = None;
    for time in [0.0, 0.65] {
        app.set_pose_time(time);
        dynamic.set("pose-time", Value::Float(time))?;
        let mut baseline = None;
        for encoding in 0..=2 {
            app.set_encoding(encoding);
            dynamic.set("encoding", Value::Int(encoding))?;
            let frame = aot.render(&mut gpu)?;
            assert!(
                frame == interpreted.render(&mut preview_gpu)?,
                "{encoding}, {time}"
            );
            let contact = app.get_contact();
            assert!(
                contact.valid && contact.object_id == "panel" && contact.mesh_node_index == 0,
                "{contact:?}"
            );
            if let Some((raw_frame, raw_contact)) = &baseline {
                assert!(
                    frame == raw_frame,
                    "Draco pixels diverged at {time}, encoding {encoding}"
                );
                assert_eq!(&contact, raw_contact);
            } else {
                assert!(previous.as_ref().is_none_or(|old| old != frame));
                previous = Some(frame.to_vec());
                baseline = Some((frame.to_vec(), contact.clone()));
            }
            assert_eq!(Value::Hit3D(contact), dynamic.get("contact")?);
        }
    }
    Ok(())
}

#[test]
fn shared_hdr_material_spheres_isolate_skin_diffusion_in_both_hosts() -> TestResult {
    use material_study_ui::MaterialStudy;
    const NAME: &str = "examples/puzzle3d/material_study.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialStudy")?;
    let generated = MaterialStudy::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other) = (renderer()?, renderer()?);
    let mut draw = |scatter: bool, power: f64, angle: f64| -> TestResult<Vec<u8>> {
        let mut demo = weak.upgrade().ok_or("missing study")?;
        demo.set_scatter(scatter);
        demo.set_environment_power(power);
        demo.set_angle(angle);
        dynamic.set("scatter", Value::Bool(scatter))?;
        dynamic.set("environment-power", Value::Float(power))?;
        dynamic.set("angle", Value::Float(angle))?;
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(
            image.as_slice() == live.render(&mut other)?,
            "material study disagrees at {scatter} {power} {angle}"
        );
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("study-{scatter}-{power}-{angle}.png")),
                &image,
            )?;
        }
        Ok(xrack_assets::decode_png(&image)?.rgba[..800 * 240 * 4].to_vec())
    };
    let differences = |a: &[u8], b: &[u8]| {
        let mut changes = [0usize; 4];
        for (i, (left, right)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
            if left[..3]
                .iter()
                .zip(right)
                .any(|(&l, &r)| l.abs_diff(r) > 1)
            {
                changes[(i % 800) / 200] += 1;
            }
        }
        changes
    };
    let plain = draw(false, 0.6, 72.)?;
    let skin = draw(true, 0.6, 72.)?;
    let [metal, glass, skin_pixels, cloth] = differences(&plain, &skin);
    assert_eq!([metal, glass, cloth], [0; 3]);
    assert!(skin_pixels > 100, "skin pixels {skin_pixels}");
    let environment = differences(&skin, &draw(true, 0., 72.)?);
    assert!(
        environment.iter().all(|&v| v > 100),
        "HDR response {environment:?}"
    );
    let rotated = differences(&skin, &draw(true, 0.6, -72.)?);
    assert!(
        rotated.iter().all(|&v| v > 25),
        "light rotation {rotated:?}"
    );
    assert!(skin == draw(true, 0.6, 72.)?);
    eprintln!(
        "skin pixels {skin_pixels}, HDR response {environment:?}, light rotation {rotated:?}"
    );
    Ok(())
}

#[test]
fn rigid_bvh_respects_masking_and_coplanar_draw_order() -> TestResult {
    use xrack_runtime::{
        Color, Point3D, Vector3D,
        scene3d::{MeshAlphaMode, MeshMaterial, MeshPart, MeshVertex, SceneObject, ray_hit},
    };

    for layer_mode in [MeshAlphaMode::Opaque, MeshAlphaMode::Blend] {
        let mut vertices = Vec::new();
        let mut parts = Vec::new();
        let mut triangle = |x, z, u, alpha, material| {
            let start = vertices.len();
            vertices.extend(
                [[-0.5, -0.5], [0.5, -0.5], [0.0, 0.5]].map(|[dx, y]| MeshVertex {
                    position: [x + dx, y, z],
                    normal: [0.0, 0.0, 1.0],
                    uv: [u, 0.5],
                    uv1: [0.0; 2],
                    color: [1.0, 1.0, 1.0, alpha],
                }),
            );
            parts.push(MeshPart {
                lighting: Default::default(),
                topology: xrack_runtime::scene3d::MeshTopology::Triangles,
                vertices: start..start + 3,
                material,
                volume_inverse: None,
            });
        };
        triangle(0.0, 0.125, 0.0, 0.0, 0);
        triangle(0.0, 0.0, 0.125, 1.0, 1);
        for x in 1..80 {
            triangle(x as f32 * 2.0, 0.0, 1.0, 1.0, 2);
        }
        triangle(0.0, 0.0, 0.375, 1.0, 2);
        triangle(0.0, 0.0, 0.75, 1.0, 2);
        let materials =
            [MeshAlphaMode::Mask(0.5), MeshAlphaMode::Blend, layer_mode].map(|alpha_mode| {
                MeshMaterial {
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
                }
            });
        let mesh = Mesh3D::imported(vertices, Vec::new(), parts, materials.into())?;
        // An anonymous surface is still a valid hit and can block another object.
        let object = SceneObject::from_mesh(
            "".into(),
            mesh,
            [0.0; 3],
            [1.0; 3],
            [0.0; 3],
            Color(0xffffffff),
        )
        .ok_or("invalid test mesh")?;
        let objects = [object];
        let origin = Point3D::new(0.0, 0.0, 1.0);
        let direction = Vector3D::new(0.0, 0.0, -1e-80);
        let hit = ray_hit(&objects, origin, direction, 2.0, None);
        assert!(hit.valid && hit.object_id.is_empty());
        assert_eq!(hit.distance, 1.0);
        assert_eq!(hit.local_normal, Vector3D::new(0.0, 0.0, 1.0));
        assert_eq!(
            hit.u,
            if layer_mode == MeshAlphaMode::Opaque {
                0.375
            } else {
                0.75
            }
        );
        assert!(!ray_hit(&objects, origin, direction, 0.5, None).valid);
        assert!(!ray_hit(&objects, origin, Vector3D::default(), 2.0, None).valid);
    }
    Ok(())
}

#[test]
fn mesh_catalog_drives_variants_and_animation_in_both_backends() -> TestResult {
    use gpu_instancing_ui::MeshCatalogDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/gpu_instancing.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MeshCatalogDemo")?;
    let generated = MeshCatalogDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing mesh catalog demo")?;
    let strings = |key, items: &[&str]| -> TestResult {
        let expected = items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>();
        assert_eq!(dynamic.get(key)?, Value::StringList(expected), "{key}");
        Ok(())
    };
    let mut frame = |expected: &str| -> TestResult<_> {
        let probe = weak.upgrade().ok_or("missing mesh catalog demo")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // Either render can deliver pending imports for both instances.
            // Check readiness before recording the frames that will be compared.
            if probe.get_status() == expected
                && dynamic.get("status")? == expected.to_owned().into()
            {
                let compiled = aot.render(&mut gpu)?.to_vec();
                let preview = interpreted.render(&mut preview_gpu)?;
                assert!(compiled.as_slice() == preview, "asset state {expected}");
                return Ok((
                    compiled,
                    gpu.scene_mesh_uploads(),
                    preview_gpu.scene_mesh_uploads(),
                ));
            }
            // Either draw can publish a completed import. Observe that
            // result before deciding whether to issue another polling frame.
            if Instant::now() > deadline {
                return Err(format!(
                    "expected asset state {expected}, got AOT {} and interpreter {:?}",
                    probe.get_status(),
                    dynamic.get("status")?
                )
                .into());
            }
            aot.render(&mut gpu)?;
            interpreted.render(&mut preview_gpu)?;
            std::thread::sleep(Duration::from_millis(15));
        }
    };

    let (original, aot_uploads, dynamic_uploads) = frame("ready")?;
    assert_eq!(app.get_compiled_variants(), ["Blue"]);
    assert_eq!(app.get_variants(), ["Blue"]);
    assert_eq!(app.get_compiled_clips(), ["Slide"]);
    assert_eq!(app.get_clips(), ["Slide"]);
    for property in ["variants", "compiled-variants"] {
        strings(property, &["Blue"])?;
    }
    for property in ["clips", "compiled-clips"] {
        strings(property, &["Slide"])?;
    }
    assert_eq!(app.get_slots(), ["Clay"]);
    assert_eq!(app.get_compiled_slots(), ["Clay"]);
    strings("slots", &["Clay"])?;
    assert_eq!(app.get_duration(), 1.0);
    assert_eq!(app.get_compiled_duration(), 1.0);
    assert_eq!(dynamic.get("duration")?, Value::Float(1.0));
    assert_eq!(dynamic.get("compiled-duration")?, Value::Float(1.0));

    app.set_use_variant(true);
    dynamic.set("use-variant", true.into())?;
    let (variant, now_aot, now_dynamic) = frame("ready")?;
    assert_ne!(original, variant);
    assert_eq!((aot_uploads, dynamic_uploads), (now_aot, now_dynamic));
    assert_eq!(app.get_slots(), ["Blue shell"]);
    assert_eq!(app.get_compiled_slots(), ["Blue shell"]);
    strings("slots", &["Blue shell"])?;
    strings("compiled-slots", &["Blue shell"])?;

    app.set_time(app.get_duration());
    dynamic.set("time", 1.0.into())?;
    let (moved, ..) = frame("ready")?;
    assert_ne!(moved, variant);
    app.set_path(String::new());
    dynamic.set("path", String::new().into())?;
    frame("empty")?;
    assert!(
        app.get_variants().is_empty() && app.get_clips().is_empty() && app.get_slots().is_empty()
    );
    assert_eq!(app.get_duration(), 0.0);
    strings("slots", &[])?;
    strings("variants", &[])?;
    strings("clips", &[])?;
    strings("compiled-variants", &["Blue"])?;
    Ok(())
}

#[test]
fn instance_root_composes_model_local_offsets_after_each_placement() -> TestResult {
    use instance_root_ui::InstanceRootDemo;
    use xrack_runtime::{Hit3D, Length, Point2D, Point3D, Vector3D, scene3d::ray_hit_model};

    const NAME: &str = "examples/puzzle3d/instance_root.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("InstanceRootDemo")?;
    let generated = InstanceRootDemo::new();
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

    #[derive(Clone, Copy)]
    struct State {
        root: &'static str,
        copy_root: &'static str,
        visible: bool,
        turn: bool,
        shift: f64,
    }
    let base = State {
        root: "anchor",
        copy_root: "",
        visible: true,
        turn: false,
        shift: 0.0,
    };
    let mut frame = |state: State, expected: Option<([[f64; 2]; 2], f64)>| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing instance root demo")?;
        let points = expected.map_or([[0.0, 0.0]; 2], |(points, _)| points);
        let viewport =
            |[x, y]: [f64; 2]| Point2D::new(Length(300.0 + 40.0 * x), Length(160.0 - 40.0 * y));
        app.set_root_name(state.root.into());
        app.set_copy_root(state.copy_root.into());
        app.set_anchor_visible(state.visible);
        app.set_shift(state.shift);
        app.set_turn(state.turn);
        app.set_box_pointer(viewport(points[0]));
        app.set_mesh_pointer(viewport(points[1]));
        for (key, value) in [
            ("root-name", Value::String(state.root.into())),
            ("copy-root", Value::String(state.copy_root.into())),
            ("anchor-visible", Value::Bool(state.visible)),
            ("shift", Value::Float(state.shift)),
            ("turn", Value::Bool(state.turn)),
            ("box-pointer", Value::Point2D(viewport(points[0]))),
            ("mesh-pointer", Value::Point2D(viewport(points[1]))),
        ] {
            dynamic.set(key, value)?;
        }

        let hits = [app.get_box_hit(), app.get_mesh_hit()];
        for (name, hit) in ["box-hit", "mesh-hit"].into_iter().zip(&hits) {
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit.clone()));
        }
        let frame = app.get_frame_origin();
        assert_eq!(dynamic.get("frame-origin")?, Value::Point3D(frame));
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing instance root model".into());
        };

        if let Some((points, frame_x)) = expected {
            assert_eq!(frame, Point3D::new(frame_x, 0.0, 0.0));
            let ids = [("copy", 3, -1), ("group", 4, 1)];
            let key = |hit: &Hit3D| (hit.object_id.clone(), hit.row_index, hit.instance_index);
            let camera = model
                .camera("view", [600.0, 320.0])
                .ok_or("missing view camera")?;
            let selected = model.geometry(&camera);
            assert_eq!(selected.lod_objects, 1);
            let mut submitted = selected.iter().filter(|object| {
                object.id == "copy" || object.imported_placement() == Some((0, Some(1)))
            });
            for (([x, y], (id, row, instance)), hit) in points.into_iter().zip(ids).zip(&hits) {
                let placed = submitted.next().ok_or("missing transformed placement")?;
                let [render_x, render_y, _] = placed.transform_rows().map(|row| row[3]);
                assert!((f64::from(render_x) - x).abs() < 1e-4);
                assert!((f64::from(render_y) - y).abs() < 1e-4);
                assert!(hit.valid);
                assert_eq!(key(hit), (id.into(), row, instance));
                let physical = ray_hit_model(
                    model,
                    Point3D::new(x, y, 12.0),
                    Vector3D::new(0.0, 0.0, -1.0),
                    20.0,
                    None,
                );
                assert_eq!(key(&physical), key(hit));
            }
        } else {
            assert!(hits.iter().all(|hit| !hit.valid));
            assert!(model.is_empty());
        }

        Ok((image, gpu.scene_mesh_uploads()))
    };
    let (original, cached) = frame(base, Some(([[-1.0, 0.0], [4.0, -2.0]], -2.0)))?;
    let (turned, uploads) = frame(
        State { turn: true, ..base },
        Some(([[-2.0, 1.0], [4.0, -2.0]], -2.0)),
    )?;
    assert_ne!(turned, original);
    assert_eq!(uploads, cached);
    let (shifted, uploads) = frame(
        State {
            turn: true,
            shift: 1.0,
            ..base
        },
        Some(([[-1.0, 1.0], [5.0, -2.0]], -1.0)),
    )?;
    assert_ne!(shifted, turned);
    assert_eq!(uploads, cached);
    frame(
        State {
            turn: true,
            copy_root: "alternate",
            ..base
        },
        Some(([[0.0, -1.0], [4.0, -2.0]], 0.0)),
    )?;
    frame(
        State { root: "", ..base },
        Some(([[-3.0, 0.0], [1.0, -1.1]], -3.0)),
    )?;
    for state in [
        State {
            root: "missing",
            ..base
        },
        State {
            root: "copy",
            ..base
        },
        State {
            visible: false,
            ..base
        },
    ] {
        frame(state, None)?;
    }
    Ok(())
}

#[test]
fn fog_attachments_follow_affine_poses_and_each_camera_lod_in_both_backends() -> TestResult {
    use subtree_lod_fog_ui::SubtreeLodFogDemo;

    const NAME: &str = "examples/puzzle3d/subtree_lod_fog.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SubtreeLodFogDemo")?;
    let app = SubtreeLodFogDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        camera: f64,
        x: f64,
        roll: f64,
        scale: f64,
        visible: bool,
        anchor: &'static str,
        node: &'static str,
        fade: f64,
    }
    let initial = State {
        camera: 5.0,
        x: 0.0,
        roll: 0.0,
        scale: 1.0,
        visible: true,
        anchor: "near-fog",
        node: "",
        fade: 0.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing fog scene")?;
        app.set_camera_z(state.camera);
        app.set_near_x(state.x);
        app.set_near_roll(state.roll);
        app.set_near_scale_x(state.scale);
        app.set_near_visible(state.visible);
        app.set_near_anchor(state.anchor.into());
        app.set_imported_node(state.node.into());
        app.set_fade(state.fade);
        for (name, value) in [
            ("camera-z", Value::Float(state.camera)),
            ("near-x", Value::Float(state.x)),
            ("near-roll", Value::Float(state.roll)),
            ("near-scale-x", Value::Float(state.scale)),
            ("near-visible", Value::Bool(state.visible)),
            ("near-anchor", Value::String(state.anchor.into())),
            ("imported-node", Value::String(state.node.into())),
            ("fade", Value::Float(state.fade)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(&mut other_gpu)?);
        Ok((
            xrack_assets::decode_png(&png)?,
            gpu.scene_draw_stats(),
            other_gpu.scene_draw_stats(),
        ))
    };
    let pixel = |image: &xrack_assets::Raster, view: usize, x: usize, y: usize| -> [u8; 3] {
        let offset = (y * image.size[0] as usize + view * 180 + x) * 4;
        std::array::from_fn(|channel| image.rgba[offset + channel])
    };
    let orange = |[r, _, b]: [u8; 3]| r > b.saturating_add(80);
    let blue = |[r, g, b]: [u8; 3]| b > r.saturating_add(60) && g > 95;
    let blank = |[r, _, b]: [u8; 3]| r < 70 && b < 90;
    let (near, first, other_first) = render(initial)?;
    assert_eq!(near.size, [540, 200]);
    assert!(orange(pixel(&near, 0, 111, 72)));
    assert!(blue(pixel(&near, 1, 90, 72)));
    assert!(orange(pixel(&near, 2, 111, 72)));

    // The moving camera and the named capture choose the same dominant branch.
    let (fade_near, _, _) = render(State {
        camera: 7.8,
        fade: 2.0,
        ..initial
    })?;
    assert!(orange(pixel(&fade_near, 0, 111, 72)));
    let (fade_far, _, _) = render(State {
        camera: 8.2,
        fade: 2.0,
        ..initial
    })?;
    assert!(blue(pixel(&fade_far, 0, 90, 72)));
    assert!(blue(pixel(&fade_far, 2, 90, 72)));
    let (far, _, _) = render(State {
        camera: 12.0,
        ..initial
    })?;
    assert!((0..3).all(|view| blue(pixel(&far, view, 90, 72))));

    // The local offset is mirrored and stretched before rotation and translation.
    let (rotated, _, _) = render(State {
        x: -1.1,
        roll: 90.0,
        scale: -1.5,
        ..initial
    })?;
    assert!(orange(pixel(&rotated, 0, 50, 105)));
    assert!(blank(pixel(&rotated, 0, 111, 72)));
    assert!(orange(pixel(&rotated, 2, 50, 105)));
    let (imported, _, _) = render(State {
        node: "Moving light",
        ..initial
    })?;
    assert!(orange(pixel(&imported, 0, 54, 61)));
    assert!(blank(pixel(&imported, 0, 142, 72)));
    for state in [
        State {
            anchor: "missing",
            ..initial
        },
        State {
            node: "missing",
            ..initial
        },
        State {
            visible: false,
            ..initial
        },
    ] {
        let (missing, _, _) = render(state)?;
        assert!(blank(pixel(&missing, 0, 111, 72)));
        assert!(blank(pixel(&missing, 2, 111, 72)));
        assert!(blue(pixel(&missing, 1, 90, 72)));
    }
    let (restored, changed, other_changed) = render(initial)?;
    assert_eq!(restored.rgba, near.rgba);
    let (warm, cached, other_cached) = render(initial)?;
    assert_eq!(warm.rgba, near.rgba);
    for (first, changed, cached) in [
        (first, changed, cached),
        (other_first, other_changed, other_cached),
    ] {
        assert_eq!(
            first.mesh_vertex_bytes_uploaded,
            changed.mesh_vertex_bytes_uploaded
        );
        assert_eq!(changed.viewport_renders, cached.viewport_renders);
        assert!(cached.viewport_cache_hits > changed.viewport_cache_hits);
    }
    Ok(())
}

#[test]
fn scene_effect_data_formats_and_independent_sampling_match_between_backends() -> TestResult {
    use effect_buffer_formats_ui::EffectBufferFormatsDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/effect_buffer_formats.xr";
    const FIELD_PIXELS: u64 = 120 * 60;
    const OUTPUT_PIXELS: u64 = 480 * 240;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("EffectBufferFormatsDemo")?;
    let app = EffectBufferFormatsDemo::new();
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
    let wide_formats = [
        ("r32f", wgpu::TextureFormat::R32Float),
        ("rg32f", wgpu::TextureFormat::Rg32Float),
        ("rgba32f", wgpu::TextureFormat::Rgba32Float),
    ]
    .map(|(name, format)| (name, output_format_supported(&gpu, format, false)));
    let r16 = output_format_supported(&gpu, wgpu::TextureFormat::R16Unorm, false);
    let mut draw = || -> TestResult<(xrack_assets::Raster, SceneDrawStats)> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let stats = gpu.scene_draw_stats();
        let other = preview_gpu.scene_draw_stats();
        assert_eq!(stats.custom_effect_passes, other.custom_effect_passes);
        assert_eq!(stats.custom_effect_pipelines, other.custom_effect_pipelines);
        assert_eq!(
            stats.custom_effect_bytes_allocated,
            other.custom_effect_bytes_allocated
        );
        Ok((xrack_assets::decode_png(png)?, stats))
    };
    let half = |frame: &xrack_assets::Raster, x: usize| -> Vec<u8> {
        frame
            .rgba
            .chunks_exact(480 * 4)
            .take(240)
            .flat_map(|row| row[x * 4..(x + 240) * 4].iter().copied())
            .collect()
    };
    let mut app = weak.upgrade().ok_or("missing buffer format demo")?;
    let (base, initial) = draw()?;
    assert_eq!(initial.custom_effect_passes, 2);
    assert_eq!(initial.custom_effect_pipelines, 2);
    assert_eq!(initial.custom_effect_target_allocations, 2);
    assert_eq!(
        initial.custom_effect_bytes_allocated,
        FIELD_PIXELS + OUTPUT_PIXELS * 8
    );

    app.set_linear_filter(true);
    dynamic.set("linear-filter", Value::Bool(true))?;
    let (linear, sampled) = draw()?;
    assert_ne!(half(&linear, 0), half(&base, 0));
    assert_eq!(half(&linear, 240), half(&base, 240));
    assert_eq!(
        sampled.custom_effect_pipelines,
        initial.custom_effect_pipelines
    );
    assert_eq!(
        sampled.custom_effect_bytes_allocated,
        initial.custom_effect_bytes_allocated
    );

    let mut previous = linear;
    for mode in ["repeat", "mirror"] {
        app.set_addressing(mode.into());
        dynamic.set("addressing", Value::String(mode.into()))?;
        let (next, stats) = draw()?;
        assert_ne!(half(&next, 0), half(&previous, 0), "{mode}");
        assert_eq!(half(&next, 240), half(&base, 240));
        assert_eq!(
            stats.custom_effect_pipelines,
            initial.custom_effect_pipelines
        );
        assert_eq!(
            stats.custom_effect_bytes_allocated,
            initial.custom_effect_bytes_allocated
        );
        previous = next;
    }

    let mut bytes = initial.custom_effect_bytes_allocated;
    let mut pipelines = initial.custom_effect_pipelines;
    let center = (121 * 480 + 300) * 4;
    let mut ldr_blue = 0;
    for (format, texel_bytes) in [
        ("r16f", 2),
        ("rg8", 2),
        ("rg16f", 4),
        ("rgba8", 4),
        ("rgba16f", 8),
    ] {
        app.set_buffer_format(format.into());
        dynamic.set("buffer-format", Value::String(format.into()))?;
        let (next, stats) = draw()?;
        bytes += FIELD_PIXELS * texel_bytes;
        pipelines += 1;
        assert_eq!(stats.custom_effect_bytes_allocated, bytes, "{format}");
        assert_eq!(stats.custom_effect_pipelines, pipelines, "{format}");
        match format {
            "rg16f" => assert!(next.rgba[center + 1] > 160, "signed channel was lost"),
            "rgba8" => ldr_blue = next.rgba[center + 2],
            "rgba16f" => assert!(
                next.rgba[center + 2] > ldr_blue + 10,
                "HDR channel was clipped"
            ),
            _ => assert!(next.rgba[center + 1] < 70),
        }
    }
    app.set_precision_check(true);
    dynamic.set("precision-check", Value::Bool(true))?;
    for (format, support) in [("r16f", false)].into_iter().chain(wide_formats) {
        app.set_buffer_format(format.into());
        dynamic.set("buffer-format", Value::String(format.into()))?;
        let (frame, _) = draw()?;
        let value = frame.rgba[center];
        if support {
            assert!(value.abs_diff(188) <= 2, "{format} retained delta: {value}");
        } else {
            assert_eq!(value, 0, "{format} rounded to half precision");
        }
    }
    app.set_buffer_format("r16".into());
    dynamic.set("buffer-format", Value::String("r16".into()))?;
    let value = draw()?.0.rgba[center];
    if r16 {
        assert!(
            (174..=199).contains(&value),
            "unorm16 retained delta: {value}"
        );
    } else {
        assert_eq!(value, 255, "unorm8 fallback has a larger quantization step");
    }
    Ok(())
}
