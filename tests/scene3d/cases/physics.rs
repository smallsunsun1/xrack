use crate::*;

#[test]
fn sphere_walk_steps_snaps_and_respects_slope_and_headroom_in_both_backends() -> TestResult {
    use sphere_walk_ui::SphereWalkDemo;
    use xrack_runtime::scene3d::{Point3D, Vector3D, capsule_trigger_crossings};

    const NAME: &str = "examples/puzzle3d/sphere_walk.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SphereWalkDemo")?;
    let app = SphereWalkDemo::new();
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
    let mut render = || -> TestResult<Vec<u8>> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(&mut other_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..620 * 360 * 4].to_vec())
    };
    #[derive(Clone, Copy)]
    struct Case {
        center: Point3D,
        drive: f64,
        vertical: f64,
        steps: bool,
        snapping: bool,
        ceiling: bool,
        ramp: f64,
    }
    let initial = Case {
        center: Point3D::new(-2.4, 0.4, 0.0),
        drive: 1.8,
        vertical: 0.0,
        steps: true,
        snapping: true,
        ceiling: false,
        ramp: 30.0,
    };
    let apply = |case: Case| -> TestResult<Point3D> {
        let mut app = weak.upgrade().ok_or("missing grounded movement example")?;
        app.set_center(case.center);
        app.set_drive(case.drive);
        app.set_vertical(case.vertical);
        app.set_steps(case.steps);
        app.set_snapping(case.snapping);
        app.set_ceiling(case.ceiling);
        app.set_ramp_angle(case.ramp);
        for (name, value) in [
            ("center", Value::Point3D(case.center)),
            ("drive", Value::Float(case.drive)),
            ("vertical", Value::Float(case.vertical)),
            ("steps", Value::Bool(case.steps)),
            ("snapping", Value::Bool(case.snapping)),
            ("ceiling", Value::Bool(case.ceiling)),
            ("ramp-angle", Value::Float(case.ramp)),
        ] {
            dynamic.set(name, value)?;
        }
        let endpoint = app.get_endpoint();
        assert_eq!(dynamic.get("endpoint")?, Value::Point3D(endpoint));
        Ok(endpoint)
    };
    let climbed = apply(initial)?;
    assert!((climbed.x + 0.6).abs() < 1e-8, "{climbed:?}");
    assert!((0.64..0.641).contains(&climbed.y), "{climbed:?}");
    let raised_image = render()?;
    let blocked = apply(Case {
        steps: false,
        ..initial
    })?;
    assert!(
        blocked.x < -0.95 && (blocked.y - 0.4).abs() < 1e-6,
        "{blocked:?}"
    );
    assert!(render()? != raised_image);

    let headroom = apply(Case {
        ceiling: true,
        ..initial
    })?;
    assert!(headroom.y < 0.41 && headroom.x < -0.95, "{headroom:?}");
    let deck = Case {
        center: climbed,
        drive: 1.3,
        ..initial
    };
    let descended = apply(deck)?;
    assert!((descended.x - 0.7).abs() < 1e-8, "{descended:?}");
    assert!((0.4..0.401).contains(&descended.y), "{descended:?}");
    let stayed_high = apply(Case {
        snapping: false,
        ..deck
    })?;
    assert!((stayed_high.y - climbed.y).abs() < 1e-8, "{stayed_high:?}");

    let floating = apply(Case {
        center: Point3D::new(-3.0, 0.6, 0.0),
        drive: 0.35,
        ..initial
    })?;
    assert!((floating.y - 0.6).abs() < 1e-8, "{floating:?}");
    let jumping = apply(Case {
        drive: -0.35,
        vertical: 0.2,
        ..initial
    })?;
    assert!((jumping.y - 0.6).abs() < 1e-8, "{jumping:?}");

    let slope = Case {
        center: Point3D::new(-0.65, 0.4, -2.2),
        drive: 2.0,
        steps: false,
        ..initial
    };
    let gentle = apply(slope)?;
    assert!(gentle.y > 0.6 && gentle.x > 0.8, "{gentle:?}");
    let steep = apply(Case {
        ramp: 65.0,
        ..slope
    })?;
    assert!(steep.y < 0.41 && steep.x < 1.2, "{steep:?}");
    let still = apply(Case {
        drive: 0.0,
        ..initial
    })?;
    assert_eq!(still, initial.center);

    let mut app = weak.upgrade().ok_or("missing capsule movement example")?;
    app.set_upright(true);
    dynamic.set("upright", Value::Bool(true))?;
    let blocked = apply(Case {
        center: Point3D::new(-2.4, 0.85, 0.0),
        ..initial
    })?;
    assert!(blocked.x < -0.9 && blocked.x > -1.5, "{blocked:?}");
    assert!(render()? != raised_image);
    let capsule_slope = Case {
        center: Point3D::new(-0.65, 0.85, -2.2),
        ..slope
    };
    let climbed_slope = apply(capsule_slope)?;
    assert!(
        climbed_slope.y > 1.05 && climbed_slope.x > 0.8,
        "{climbed_slope:?}"
    );
    let stood_on_steep_ground = apply(Case {
        ramp: 65.0,
        ..capsule_slope
    })?;
    assert!(stood_on_steep_ground.y < 0.86, "{stood_on_steep_ground:?}");

    let probe = Point3D::new(-2.4, 1.22, 0.0);
    app.set_center(probe);
    dynamic.set("center", Value::Point3D(probe))?;
    let hit = app.get_first_contact();
    assert_eq!(Value::Hit3D(hit.clone()), dynamic.get("first-contact")?);
    assert_eq!(hit.object_id, "beam");
    assert!((hit.distance - 1.47).abs() < 1e-5, "{hit:?}");
    assert!((hit.position.x + 0.53).abs() < 1e-5);
    let slide = app.get_slide_target();
    assert_eq!(Value::Point3D(slide), dynamic.get("slide-target")?);
    assert!((-0.931..=-0.929).contains(&slide.x), "{slide:?}");

    let inside = Point3D::new(-0.4, 1.22, 0.0);
    app.set_center(inside);
    dynamic.set("center", Value::Point3D(inside))?;
    let Value::Hit3DList(contacts) = dynamic.get("contacts")? else {
        return Err("missing capsule overlaps".into());
    };
    assert_eq!(contacts.len(), 1);
    let contact = contacts.row(0).ok_or("missing beam overlap")?;
    assert_eq!(contact.object_id, "beam");
    assert_eq!(app.get_contacts(), vec![contact]);

    let start = Point3D::new(-2.4, 0.85, 0.0);
    let middle = Point3D::new(-1.8, 0.85, 0.0);
    let end = Point3D::new(-1.0, 0.85, 0.0);
    app.set_center(start);
    dynamic.set("center", Value::Point3D(start))?;
    for (point, expected) in [
        (middle, [1, 0, 1]),
        (middle, [1, 0, 1]),
        (Point3D::new(-1.65, 0.85, 0.0), [1, 0, 1]),
        (end, [1, 1, 0]),
        (start, [2, 2, 0]),
    ] {
        app.invoke_commit_move(point);
        dynamic.invoke("commit-move", &[Value::Point3D(point)])?;
        assert_eq!(
            [
                app.get_entries(),
                app.get_exits(),
                app.get_active_triggers()
            ],
            expected
        );
        for (name, count) in ["entries", "exits", "active-triggers"]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(dynamic.get(name)?, Value::Int(count), "{name}");
        }
    }
    app.set_upright(false);
    dynamic.set("upright", Value::Bool(false))?;
    app.set_steps(true);
    dynamic.set("steps", Value::Bool(true))?;
    app.set_center(initial.center);
    dynamic.set("center", Value::Point3D(initial.center))?;
    app.set_entries(0);
    app.set_exits(0);
    dynamic.set("entries", Value::Int(0))?;
    dynamic.set("exits", Value::Int(0))?;
    let direction = Vector3D::new(initial.drive, 0.0, 0.0);
    app.invoke_commit_walk(direction);
    dynamic.invoke("commit-walk", &[Value::Vector3D(direction)])?;
    assert_eq!(app.get_center(), climbed);
    assert_eq!(dynamic.get("center")?, Value::Point3D(climbed));
    assert_eq!([app.get_entries(), app.get_exits()], [1, 1]);
    assert_eq!(dynamic.get("entries")?, Value::Int(1));
    assert_eq!(dynamic.get("exits")?, Value::Int(1));
    assert!(app.get_grounded() && !app.get_hit_wall() && !app.get_hit_ceiling());
    assert_eq!(dynamic.get("grounded")?, Value::Bool(true));
    assert_eq!(dynamic.get("hit-wall")?, Value::Bool(false));
    assert_eq!(dynamic.get("hit-ceiling")?, Value::Bool(false));
    let landed_on_step = app.get_last_shape_hit();
    assert_eq!(landed_on_step.object_id, "step");
    assert!(landed_on_step.normal.y > 0.999);
    assert_eq!(dynamic.get("last-shape-hit")?, Value::Hit3D(landed_on_step));

    let support = app.get_ground_contact();
    assert!(support.valid && support.normal.y > 0.999);
    assert_eq!(support.object_id, "step");
    assert_eq!(dynamic.get("ground-contact")?, Value::Hit3D(support));
    for delta in [Vector3D::new(0.0, 0.14, 0.0), Vector3D::new(0.0, 0.0, 0.45)] {
        let center = app.get_center();
        let platform = app.get_platform_position();
        app.invoke_move_platform(delta);
        dynamic.invoke("move-platform", &[Value::Vector3D(delta)])?;
        assert!(!app.get_platform_blocked());
        assert_eq!(dynamic.get("platform-blocked")?, Value::Bool(false));
        assert_eq!(
            app.get_center(),
            Point3D::new(center.x + delta.x, center.y + delta.y, center.z + delta.z)
        );
        assert_eq!(
            app.get_platform_position(),
            Point3D::new(
                platform.x + delta.x,
                platform.y + delta.y,
                platform.z + delta.z
            )
        );
        assert_eq!(dynamic.get("center")?, Value::Point3D(app.get_center()));
        assert_eq!(
            dynamic.get("platform-position")?,
            Value::Point3D(app.get_platform_position())
        );
        assert_eq!(app.get_ground_contact().object_id, "step");
        assert_eq!(
            dynamic.get("ground-contact")?,
            Value::Hit3D(app.get_ground_contact())
        );
        let _ = render()?;
    }
    let center = app.get_center();
    let platform = app.get_platform_position();
    let blocked = Vector3D::new(0.0, 0.75, 0.0);
    app.invoke_move_platform(blocked);
    dynamic.invoke("move-platform", &[Value::Vector3D(blocked)])?;
    assert!(app.get_platform_blocked());
    assert_eq!(dynamic.get("platform-blocked")?, Value::Bool(true));
    assert_eq!(app.get_center(), center);
    assert_eq!(app.get_platform_position(), platform);
    assert_eq!(dynamic.get("center")?, Value::Point3D(center));
    assert_eq!(dynamic.get("platform-position")?, Value::Point3D(platform));

    let air = Point3D::new(-2.0, 2.0, 0.0);
    app.set_center(air);
    dynamic.set("center", Value::Point3D(air))?;
    app.invoke_move_platform(blocked);
    dynamic.invoke("move-platform", &[Value::Vector3D(blocked)])?;
    assert!(!app.get_ground_contact().valid);
    assert_eq!(app.get_center(), air);
    assert_eq!(app.get_platform_position(), platform);
    assert_eq!(dynamic.get("center")?, Value::Point3D(air));
    assert_eq!(dynamic.get("platform-position")?, Value::Point3D(platform));

    for ceiling in [false, true] {
        app.set_ceiling(ceiling);
        dynamic.set("ceiling", Value::Bool(ceiling))?;
        app.invoke_reset_walk();
        dynamic.invoke("reset-walk", &[])?;
        app.invoke_jump();
        dynamic.invoke("jump", &[])?;
        assert!(app.get_jumping());
        let mut apex = app.get_center().y;
        let mut touched_ceiling = false;
        for _ in 0..80 {
            if !app.get_jumping() {
                break;
            }
            app.invoke_tick_jump();
            dynamic.invoke("tick-jump", &[])?;
            assert_eq!(dynamic.get("center")?, Value::Point3D(app.get_center()));
            for (name, state) in [
                ("grounded", app.get_grounded()),
                ("hit-ceiling", app.get_hit_ceiling()),
                ("jumping", app.get_jumping()),
            ] {
                assert_eq!(dynamic.get(name)?, Value::Bool(state), "{name}");
            }
            apex = apex.max(app.get_center().y);
            if app.get_hit_ceiling() {
                let hit = app.get_last_shape_hit();
                assert_eq!(hit.object_id, "ceiling");
                assert!(hit.normal.y < -0.999);
                assert_eq!(dynamic.get("last-shape-hit")?, Value::Hit3D(hit));
                touched_ceiling = true;
            }
        }
        assert!(!app.get_jumping() && app.get_grounded());
        assert_eq!(app.get_jump_bumped(), ceiling);
        assert_eq!(dynamic.get("jump-bumped")?, Value::Bool(ceiling));
        assert_eq!(touched_ceiling, ceiling);
        let floor = app.get_last_shape_hit();
        assert_eq!(floor.object_id, "floor");
        assert!(floor.normal.y > 0.999);
        assert_eq!(dynamic.get("last-shape-hit")?, Value::Hit3D(floor));
        assert!(
            if ceiling {
                (0.46..0.48).contains(&apex)
            } else {
                apex > 1.2
            },
            "apex: {apex}"
        );
    }
    let _ = render()?;
    let (view, _) = inspect(&aot)?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing trigger scene model".into());
    };
    let events = capsule_trigger_crossings(model, start, end, 0.4, 0.9, None);
    assert_eq!(events.len(), 2);
    let entered = events.row(0).ok_or("missing entry")?;
    let exited = events.row(1).ok_or("missing exit")?;
    assert!(entered.entering && !exited.entering);
    assert_eq!(entered.object_id, "checkpoint");
    assert_eq!(exited.object_id, "checkpoint");
    assert!((entered.distance - 0.1).abs() < 1e-5);
    assert!((exited.distance - 1.1).abs() < 1e-5);
    assert!(entered.normal.x < -0.99 && exited.normal.x > 0.99);
    assert!(capsule_trigger_crossings(model, start, end, 0.4, 0.9, Some(4)).is_empty());
    Ok(())
}

#[test]
fn rigid_body_world_drives_the_same_scene_in_both_backends() -> TestResult {
    use rigid_bodies_ui::RigidBodiesDemo;

    const NAME: &str = "examples/puzzle3d/rigid_bodies.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("RigidBodiesDemo")?;
    let app = RigidBodiesDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing rigid body demo")?;
    let mut render = || -> TestResult<Vec<u8>> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png.as_slice(), interpreter.render(&mut other_gpu)?);
        Ok(png)
    };

    app.invoke_reset();
    dynamic.invoke("reset", &[])?;
    assert!(app.get_first() > 0 && app.get_second() > app.get_first());
    let before = render()?;
    for _ in 0..70 {
        app.invoke_advance();
        dynamic.invoke("advance", &[])?;
    }
    assert_eq!(app.get_ticks(), 70);
    assert_eq!(dynamic.get("ticks")?, Value::Int(70));
    let landed = app.get_crate_position();
    assert!((landed.y - 0.75).abs() < 0.04, "{landed:?}");
    assert_eq!(dynamic.get("crate-position")?, Value::Point3D(landed));
    assert!(render()? != before);
    let second_before = app.get_second_position();
    app.invoke_launch();
    dynamic.invoke("launch", &[])?;
    assert!(app.get_first_velocity().x > 5.0);
    assert_eq!(
        dynamic.get("first-velocity")?,
        Value::Vector3D(app.get_first_velocity())
    );
    for _ in 0..40 {
        app.invoke_advance();
        dynamic.invoke("advance", &[])?;
    }
    let second = app.get_second_position();
    assert!(second.x > second_before.x + 0.15, "{second:?}");
    assert_eq!(dynamic.get("second-position")?, Value::Point3D(second));
    assert_eq!(
        dynamic.get("first-position")?,
        Value::Point3D(app.get_first_position())
    );
    assert_eq!(
        dynamic.get("crate-rotation")?,
        Value::Vector3D(app.get_crate_rotation())
    );
    let lowered = render()?;
    app.set_lift_raised(true);
    dynamic.set("lift-raised", Value::Bool(true))?;
    for _ in 0..60 {
        app.invoke_advance();
        dynamic.invoke("advance", &[])?;
    }
    let lift = app.get_lift_position();
    assert!((lift.y - 1.35).abs() < 0.001, "{lift:?}");
    assert_eq!(dynamic.get("lift-position")?, Value::Point3D(lift));
    let lifted = app.get_crate_position();
    assert!(lifted.y > landed.y + 1.1, "{lifted:?}");
    assert_eq!(dynamic.get("crate-position")?, Value::Point3D(lifted));
    assert_ne!(lowered, render()?);
    assert!(app.get_sensor_active());
    assert_eq!(app.get_sensor_count(), 1);
    assert_eq!(app.get_sensor_entries(), 1);
    assert_eq!(app.get_sensor_exits(), 0);
    assert_eq!(dynamic.get("sensor-active")?, Value::Bool(true));
    assert_eq!(dynamic.get("sensor-count")?, Value::Int(1));
    assert_eq!(dynamic.get("sensor-entries")?, Value::Int(1));
    app.invoke_enable_sensor(false);
    dynamic.invoke("enable-sensor", &[Value::Bool(false)])?;
    assert!(app.get_sensor_active());
    assert_eq!(dynamic.get("sensor-active")?, Value::Bool(true));
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    assert!(!app.get_sensor_active());
    assert_eq!(app.get_sensor_exits(), 1);
    assert_eq!(dynamic.get("sensor-count")?, Value::Int(0));
    assert_eq!(dynamic.get("sensor-exits")?, Value::Int(1));
    app.invoke_enable_sensor(true);
    dynamic.invoke("enable-sensor", &[Value::Bool(true)])?;
    app.invoke_advance();
    dynamic.invoke("advance", &[])?;
    assert!(app.get_sensor_active());
    assert_eq!(app.get_sensor_entries(), 2);
    assert_eq!(dynamic.get("sensor-count")?, Value::Int(1));
    assert_eq!(dynamic.get("sensor-entries")?, Value::Int(2));
    let _ = render()?;
    app.set_lift_raised(false);
    dynamic.set("lift-raised", Value::Bool(false))?;
    for _ in 0..80 {
        app.invoke_advance();
        dynamic.invoke("advance", &[])?;
    }
    assert!(!app.get_sensor_active());
    assert_eq!(app.get_sensor_entries(), 2);
    assert_eq!(app.get_sensor_exits(), 2);
    assert_eq!(dynamic.get("sensor-active")?, Value::Bool(false));
    assert_eq!(dynamic.get("sensor-exits")?, Value::Int(2));
    let _ = render()?;
    Ok(())
}

#[test]
fn physics_character_matches_across_aot_and_interpreter_for_stairs_platform_and_push() -> TestResult
{
    use physics_character_ui::PhysicsCharacterDemo;

    const NAME: &str = "examples/puzzle3d/physics_character.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("PhysicsCharacterDemo")?;
    let demo = PhysicsCharacterDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut demo = weak.upgrade().ok_or("missing physics character demo")?;
    let advance = |demo: &mut PhysicsCharacterDemo, count| -> TestResult {
        for _ in 0..count {
            demo.invoke_advance();
            interpreted.invoke("advance", &[])?;
            assert_eq!(
                interpreted.get("position")?,
                Value::Point3D(demo.get_position())
            );
            assert_eq!(interpreted.get("support")?, Value::Int(demo.get_support()));
            assert_eq!(
                interpreted.get("grounded")?,
                Value::Bool(demo.get_grounded())
            );
            assert_eq!(
                interpreted.get("wall-hit")?,
                Value::Bool(demo.get_wall_hit())
            );
            let Value::PhysicsContact3DList(hits) = interpreted.get("step-hits")? else {
                return Err("expected a typed character hit list".into());
            };
            assert_eq!(demo.get_step_hits(), hits.snapshot_untracked());
        }
        Ok(())
    };
    let mut render = || -> TestResult {
        assert_eq!(
            aot_view.render(&mut aot_gpu)?,
            interpreter_view.render(&mut interpreter_gpu)?
        );
        Ok(())
    };
    demo.invoke_setup(0);
    interpreted.invoke("setup", &[Value::Int(0)])?;
    assert!(demo.get_player() > 0);
    advance(&mut demo, 80)?;
    assert_eq!(demo.get_support(), demo.get_stair());
    assert!(demo.get_position().y > 0.9, "{:?}", demo.get_position());
    render()?;
    advance(&mut demo, 86)?;
    assert!(demo.get_wall_hit());
    assert!((demo.get_position().x - 1.714).abs() < 0.05);
    let wall_hit = demo.get_impact();
    assert_eq!(wall_hit.body, demo.get_wall());
    assert!((wall_hit.position.x - 2.0).abs() < 0.01, "{wall_hit:?}");
    assert!(wall_hit.normal.x < -0.99, "{wall_hit:?}");
    assert_eq!(wall_hit.normal_impulse, 0.0);
    assert_eq!(
        interpreted.get("impact")?,
        Value::PhysicsContact3D(wall_hit)
    );
    render()?;

    demo.invoke_setup(1);
    interpreted.invoke("setup", &[Value::Int(1)])?;
    advance(&mut demo, 41)?;
    let lifted = demo.get_position();
    assert!(lifted.y > 1.45 && lifted.x > -0.7, "{lifted:?}");
    assert_eq!(demo.get_support(), demo.get_platform());
    advance(&mut demo, 14)?;
    assert!((demo.get_position().x - lifted.x).abs() < 1e-5);
    assert!((demo.get_position().y - lifted.y).abs() < 0.015);
    render()?;

    demo.invoke_setup(2);
    interpreted.invoke("setup", &[Value::Int(2)])?;
    advance(&mut demo, 94)?;
    assert!(
        demo.get_crate_position().x > 0.6,
        "{:?}",
        demo.get_crate_position()
    );
    assert_eq!(demo.get_entries(), 1);
    assert_eq!(interpreted.get("entries")?, Value::Int(1));
    let push_hit = demo.get_impact();
    assert_eq!(push_hit.body, demo.get_crate_body());
    assert!(push_hit.normal_impulse > 0.0, "{push_hit:?}");
    assert_eq!(
        interpreted.get("impact")?,
        Value::PhysicsContact3D(push_hit)
    );
    let pushed = demo.get_crate_position();
    let position = demo.get_position();
    render()?;

    demo.invoke_enable_hit_reports(false);
    interpreted.invoke("enable-hit-reports", &[Value::Bool(false)])?;
    demo.invoke_setup(2);
    interpreted.invoke("setup", &[Value::Int(2)])?;
    advance(&mut demo, 94)?;
    assert_eq!(demo.get_crate_position(), pushed);
    assert_eq!(demo.get_position(), position);
    assert_eq!(demo.get_hit_count(), 0);
    assert!(demo.get_step_hits().is_empty());
    assert_eq!(interpreted.get("hit-count")?, Value::Int(0));
    render()?;
    Ok(())
}

#[test]
fn physics_ray_queries_are_reactive_and_match_between_backends() -> TestResult {
    use physics_ray_cast_ui::PhysicsRayDemo;
    use xrack_runtime::PhysicsHit3D;

    const NAME: &str = "examples/puzzle3d/physics_ray_cast.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("PhysicsRayDemo")?;
    let mut demo = PhysicsRayDemo::new();

    let same = |demo: &PhysicsRayDemo| -> TestResult {
        let nearest = demo.get_nearest();
        assert_eq!(interpreted.get("nearest")?, Value::PhysicsHit3D(nearest));
        assert_eq!(
            interpreted.get("second")?,
            Value::PhysicsHit3D(demo.get_second())
        );
        assert_eq!(
            interpreted.get("hit-count")?,
            Value::Int(demo.get_hit_count())
        );
        assert_eq!(
            interpreted
                .physics_hit3d_model("hits")?
                .snapshot_untracked(),
            demo.get_hits()
        );
        assert_eq!(
            interpreted
                .physics_hit3d_model("nearest-list")?
                .snapshot_untracked(),
            demo.get_nearest_list(),
        );
        Ok(())
    };

    same(&demo)?;
    assert_eq!(demo.get_nearest(), PhysicsHit3D::default());
    assert_eq!(demo.get_hit_count(), 0);
    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    same(&demo)?;
    assert_eq!(demo.get_hit_count(), 2);
    let first = demo.get_nearest();
    assert_eq!(first.body, demo.get_moving_body());
    assert_eq!(demo.get_second().body, demo.get_back_body());
    assert!((first.distance - 2.65).abs() < 1e-5, "{first:?}");
    assert_eq!(first.normal, xrack_runtime::Vector3D::new(-1.0, 0.0, 0.0));

    demo.set_include_sensors(true);
    interpreted.set("include-sensors", Value::Bool(true))?;
    same(&demo)?;
    assert_eq!(demo.get_hit_count(), 3);
    let sensor = demo.get_nearest();
    assert_eq!(sensor.body, demo.get_sensor_body());
    assert!(sensor.sensor);
    assert_eq!(demo.get_second(), first);

    demo.set_group_only(true);
    interpreted.set("group-only", Value::Bool(true))?;
    same(&demo)?;
    assert_eq!(demo.get_nearest().body, demo.get_back_body());
    demo.invoke_make_front_group_visible();
    interpreted.invoke("make-front-group-visible", &[])?;
    same(&demo)?;
    assert_eq!(demo.get_nearest(), first);
    demo.set_skip_moving(true);
    interpreted.set("skip-moving", Value::Bool(true))?;
    same(&demo)?;
    assert_eq!(demo.get_nearest().body, demo.get_back_body());
    demo.set_skip_moving(false);
    interpreted.set("skip-moving", Value::Bool(false))?;

    for _ in 0..2 {
        demo.invoke_advance();
        interpreted.invoke("advance", &[])?;
        same(&demo)?;
    }
    assert_eq!(demo.get_hit_count(), 1);
    assert_eq!(demo.get_nearest().body, demo.get_back_body());

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted));
    assert_eq!(
        aot_view.render(&mut renderer)?,
        interpreter_view.render(&mut renderer)?
    );
    Ok(())
}

#[test]
fn physics_shape_queries_match_in_aot_and_interpreter() -> TestResult {
    use physics_ray_cast_ui::PhysicsRayDemo;
    use xrack_runtime::PhysicsHit3D;

    const NAME: &str = "examples/puzzle3d/physics_ray_cast.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsRayDemo")?;
    let mut demo = PhysicsRayDemo::new();
    let weak = demo.as_weak();
    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsRayDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut same = |demo: &PhysicsRayDemo| -> TestResult {
        assert_eq!(
            interpreted.get("nearest")?,
            Value::PhysicsHit3D(demo.get_nearest())
        );
        assert_eq!(
            interpreted
                .physics_hit3d_model("hits")?
                .snapshot_untracked(),
            demo.get_hits()
        );
        assert_eq!(
            interpreted.int_model("overlaps")?.snapshot_untracked(),
            demo.get_overlaps()
        );
        assert_eq!(
            aot_view.render(&mut renderer)?,
            interpreter_view.render(&mut renderer)?
        );
        Ok(())
    };

    demo.set_mode(1);
    interpreted.set("mode", Value::Int(1))?;
    same(&demo)?;
    let sphere = demo.get_nearest();
    assert_eq!(sphere.body, demo.get_ledge_body());
    assert!((sphere.distance - 1.692).abs() < 0.003, "{sphere:?}");
    assert!(sphere.normal.y < -0.7);
    assert_eq!(demo.get_hits()[0], sphere);
    assert_eq!(demo.get_hits()[1].body, demo.get_moving_body());

    demo.set_mode(2);
    interpreted.set("mode", Value::Int(2))?;
    same(&demo)?;
    let compound = demo.get_nearest();
    assert_eq!(compound.body, demo.get_ledge_body());
    assert!((compound.distance - 1.525).abs() < 0.002, "{compound:?}");
    assert_eq!(
        demo.get_hits()
            .iter()
            .filter(|hit| hit.body == compound.body)
            .count(),
        1
    );

    demo.set_group_only(true);
    interpreted.set("group-only", Value::Bool(true))?;
    same(&demo)?;
    assert_eq!(demo.get_nearest().body, demo.get_back_body());
    demo.set_group_only(false);
    interpreted.set("group-only", Value::Bool(false))?;

    demo.set_mode(3);
    interpreted.set("mode", Value::Int(3))?;
    same(&demo)?;
    assert_eq!(demo.get_overlaps(), vec![demo.get_ledge_body()]);
    assert_eq!(demo.get_nearest(), PhysicsHit3D::default());
    demo.set_include_sensors(true);
    interpreted.set("include-sensors", Value::Bool(true))?;
    same(&demo)?;
    assert_eq!(
        demo.get_overlaps(),
        vec![demo.get_sensor_body(), demo.get_ledge_body()]
    );
    Ok(())
}

#[test]
fn kinematic_contact_modes_match_in_aot_and_interpreter() -> TestResult {
    use kinematic_reports_ui::KinematicReportsDemo;
    const NAME: &str = "examples/puzzle3d/kinematic_reports.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("KinematicReportsDemo")?;
    let demo = KinematicReportsDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing KinematicReportsDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    let mut previous_frame = None;
    for (fixed, pair) in [(false, false), (true, false), (false, true), (true, true)] {
        demo.invoke_configure(fixed, pair);
        interpreted.invoke("configure", &[Value::Bool(fixed), Value::Bool(pair)])?;
        for touching in [false, true] {
            demo.invoke_place(touching);
            interpreted.invoke("place", &[Value::Bool(touching)])?;
            assert_eq!(demo.get_report_fixed(), fixed);
            assert_eq!(demo.get_report_pair(), pair);
            assert_eq!(demo.get_fixed_count() > 0, fixed && touching);
            assert_eq!(demo.get_pair_count() > 0, pair && touching);
            assert_eq!(
                interpreted.get("blue-position")?,
                Value::Point3D(demo.get_blue_position())
            );
            assert_eq!(
                interpreted.get("teal-position")?,
                Value::Point3D(demo.get_teal_position())
            );
            assert_eq!(
                interpreted.get("blue-contact")?,
                Value::PhysicsContact3D(demo.get_blue_contact())
            );
            assert_eq!(
                interpreted.get("teal-contact")?,
                Value::PhysicsContact3D(demo.get_teal_contact())
            );
        }
        if fixed {
            let contact = demo.get_blue_contact();
            assert_eq!(contact.body, demo.get_fixed());
            assert!(contact.normal.x < -0.99);
            assert_eq!(contact.normal_impulse, 0.0);
        }
        if pair {
            let contact = demo.get_teal_contact();
            assert_eq!(contact.body, demo.get_parked());
            assert!(contact.normal.x < -0.99);
            assert_eq!(contact.normal_impulse, 0.0);
        }
        assert!((demo.get_blue_position().x + 0.28).abs() < 1e-5);
        let png = aot_view.render(&mut renderer)?.to_vec();
        assert_eq!(png, interpreted_view.render(&mut renderer)?);
        assert_ne!(previous_frame.as_ref(), Some(&png));
        previous_frame = Some(png);
    }
    Ok(())
}

#[test]
fn declarative_body_synchronization_matches_in_aot_and_interpreter() -> TestResult {
    use authored_physics_ui::AuthoredPhysicsDemo;
    use std::sync::Arc;
    use xrack_runtime::{
        Point3D, Vector3D,
        scene3d::{Ray3D, SceneModel, raycast},
    };

    fn model(view: &PreviewScene) -> TestResult<Arc<SceneModel>> {
        let (view, _) = inspect(view)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing projected model".into());
        };
        Ok(model.clone())
    }

    fn check_ball(model: &SceneModel, position: Point3D) -> TestResult<Point3D> {
        let center = model
            .map_position("ball", "", Point3D::default())
            .ok_or("missing ball transform")?;
        assert!(
            (center.x - position.x).abs() < 1e-6
                && (center.y - position.y).abs() < 1e-6
                && (center.z - position.z).abs() < 1e-6,
            "scene center {center:?}, physics center {position:?}"
        );
        let ray = Ray3D::new([center.x as f32, center.y as f32, 4.0], [0.0, 0.0, -1.0])
            .ok_or("invalid ball test ray")?;
        assert_eq!(
            raycast(model, ray, 6.0).map(|hit| hit.object_id),
            Some("ball")
        );
        model
            .map_position("marker", "", Point3D::default())
            .ok_or_else(|| "missing child transform".into())
    }
    const NAME: &str = "examples/puzzle3d/authored_physics.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("AuthoredPhysicsDemo")?;
    let demo = AuthoredPhysicsDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing AuthoredPhysicsDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    assert_eq!(demo.get_ball(), 0);
    assert_eq!(interpreted.get("ball")?, Value::Int(0));
    assert_eq!(
        aot_view.render(&mut renderer)?,
        interpreted_view.render(&mut renderer)?
    );
    let fallback = model(&aot_view)?;
    let fallback_marker = check_ball(&fallback, demo.get_ball_position())?;
    demo.invoke_freeze_view();
    interpreted.invoke("freeze-view", &[])?;
    demo.invoke_launch();
    interpreted.invoke("launch", &[])?;
    assert_eq!(
        aot_view.render(&mut renderer)?,
        interpreted_view.render(&mut renderer)?
    );
    assert!(Arc::ptr_eq(&model(&aot_view)?, &fallback));
    assert_ne!(demo.get_displayed_center(), demo.get_ball_position());
    demo.invoke_freeze_view();
    interpreted.invoke("freeze-view", &[])?;
    let ball = demo.get_ball();
    let wall = demo.get_wall();
    let position = demo.get_ball_position();
    let velocity = demo.get_ball_velocity();
    assert!(ball > 0 && wall > 0);
    assert!(position.x > -1.5 && velocity.x > 0.0);
    let launched = aot_view.render(&mut renderer)?.to_vec();
    assert_eq!(launched, interpreted_view.render(&mut renderer)?);
    let launched_model = model(&aot_view)?;
    let moved_marker = check_ball(&launched_model, position)?;
    assert_eq!(
        check_ball(&*model(&interpreted_view)?, position)?,
        moved_marker
    );
    assert_ne!(moved_marker, fallback_marker);
    let mut previous = launched_model;

    for (reverse, shift, duplicate) in [
        (true, false, false),
        (true, true, false),
        (false, false, true),
    ] {
        demo.invoke_commit(reverse, shift, duplicate);
        interpreted.invoke(
            "commit",
            &[
                Value::Bool(reverse),
                Value::Bool(shift),
                Value::Bool(duplicate),
            ],
        )?;
        assert_eq!(demo.get_accepted(), !duplicate);
        assert_eq!(interpreted.get("accepted")?, Value::Bool(!duplicate));
        assert_eq!(demo.get_ball(), ball);
        assert_eq!(interpreted.get("ball")?, Value::Int(ball));
        assert_eq!(demo.get_ball_position(), position);
        assert_eq!(interpreted.get("ball-position")?, Value::Point3D(position));
        assert_eq!(demo.get_ball_velocity(), velocity);
        assert_eq!(interpreted.get("ball-velocity")?, Value::Vector3D(velocity));
        assert_eq!(interpreted.get("wall")?, Value::Int(demo.get_wall()));
        assert_eq!(wall == demo.get_wall(), !shift && !duplicate);
        let frame = aot_view.render(&mut renderer)?.to_vec();
        assert_eq!(frame, interpreted_view.render(&mut renderer)?);
        assert_eq!(frame == launched, !shift && !duplicate);
        let current = model(&aot_view)?;
        assert_eq!(check_ball(&current, position)?, moved_marker);
        let wall_pose = current
            .map_position("wall", "", Point3D::default())
            .ok_or("missing wall transform")?;
        assert!((wall_pose.x - if shift || duplicate { 2.8 } else { 1.85 }).abs() < 1e-6);
        assert_eq!(wall_pose.z, 0.0);
        let local_forward = Vector3D::new(0.0, 0.0, 1.0);
        assert_eq!(
            current.map_direction("wall", "", local_forward),
            Some(local_forward)
        );
        assert_eq!(Arc::ptr_eq(&previous, &current), !shift || duplicate);
        previous = current;
    }
    demo.invoke_advance();
    interpreted.invoke("advance", &[])?;
    assert!(demo.get_ball_position().x > position.x);
    assert_eq!(
        interpreted.get("ball-position")?,
        Value::Point3D(demo.get_ball_position()),
    );
    assert_eq!(
        aot_view.render(&mut renderer)?,
        interpreted_view.render(&mut renderer)?
    );
    let advanced = model(&aot_view)?;
    assert_eq!(demo.get_position_before_step(), position);
    assert_eq!(
        interpreted.get("position-before-step")?,
        Value::Point3D(position)
    );
    assert_ne!(
        check_ball(&advanced, demo.get_ball_position())?,
        moved_marker
    );
    assert!(!Arc::ptr_eq(&previous, &advanced));

    demo.invoke_set_smoothing(true);
    interpreted.invoke("set-smoothing", &[Value::Bool(true)])?;
    demo.invoke_advance();
    interpreted.invoke("advance", &[])?;
    let smoothed = demo.get_smoothed_position();
    assert_ne!(demo.get_ball_position(), smoothed);
    assert_eq!(
        interpreted.get("smoothed-position")?,
        Value::Point3D(smoothed)
    );
    assert_eq!(
        aot_view.render(&mut renderer)?,
        interpreted_view.render(&mut renderer)?
    );
    let displayed = model(&aot_view)?;
    check_ball(&displayed, smoothed)?;
    assert!(Arc::ptr_eq(&displayed, &demo.get_displayed_scene()));
    let Value::SceneObjects(interpreted_scene) = interpreted.get("displayed-scene")? else {
        return Err("expected a public scene snapshot from the interpreter".into());
    };
    assert!(Arc::ptr_eq(&interpreted_scene, &model(&interpreted_view)?));
    assert_eq!(demo.get_displayed_center(), smoothed);
    assert_eq!(demo.get_displayed_hit().object_id, "ball");
    assert_eq!(
        interpreted.get("displayed-hit")?,
        Value::Hit3D(demo.get_displayed_hit())
    );

    demo.invoke_freeze_view();
    interpreted.invoke("freeze-view", &[])?;
    let frozen = aot_view.render(&mut renderer)?.to_vec();
    demo.invoke_advance();
    interpreted.invoke("advance", &[])?;
    assert_ne!(demo.get_smoothed_position(), smoothed);
    assert_eq!(aot_view.render(&mut renderer)?, frozen);
    assert_eq!(interpreted_view.render(&mut renderer)?, frozen);
    assert!(Arc::ptr_eq(&model(&aot_view)?, &displayed));
    assert_eq!(demo.get_displayed_center(), smoothed);
    assert_eq!(
        interpreted.get("displayed-center")?,
        Value::Point3D(smoothed)
    );
    assert_eq!(demo.get_displayed_hit().object_id, "ball");

    demo.invoke_freeze_view();
    interpreted.invoke("freeze-view", &[])?;
    let current = aot_view.render(&mut renderer)?;
    assert_ne!(current, frozen);
    assert_eq!(current, interpreted_view.render(&mut renderer)?);
    assert_eq!(demo.get_displayed_center(), demo.get_smoothed_position());
    Ok(())
}

#[test]
fn ccd_and_world_units_match_in_aot_and_interpreter() -> TestResult {
    use physics_ccd_ui::PhysicsCcdDemo;
    const NAME: &str = "examples/puzzle3d/physics_ccd.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsCcdDemo")?;
    let demo = PhysicsCcdDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsCcdDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut last = None;
    for (speculative, dynamic_wall, units) in [
        (false, false, 1.0),
        (false, true, 1.0),
        (true, false, 1.0),
        (false, false, 100.0),
    ] {
        demo.set_speculative(speculative);
        demo.set_dynamic_wall(dynamic_wall);
        demo.set_units(units);
        interpreted.set("speculative", Value::Bool(speculative))?;
        interpreted.set("dynamic-wall", Value::Bool(dynamic_wall))?;
        interpreted.set("units", Value::Float(units))?;
        demo.invoke_shoot();
        interpreted.invoke("shoot", &[])?;
        let blue = demo.get_blue_position();
        let gold = demo.get_gold_position();
        assert!(blue.x > 1.5 && gold.x < 0.0, "{blue:?} {gold:?}");
        assert_eq!(demo.get_solver_length(), units);
        assert_eq!(demo.get_gold_full(), !speculative);
        assert_eq!(demo.get_budget(), if speculative { 0 } else { 4 });
        assert_eq!(demo.get_horizon(), if speculative { 4.0 } else { 0.0 });
        for (name, value) in [
            ("blue-position", Value::Point3D(blue)),
            ("gold-position", Value::Point3D(gold)),
            ("solver-length", Value::Float(units)),
            ("budget", Value::Int(demo.get_budget())),
            ("horizon", Value::Float(demo.get_horizon())),
            ("gold-full", Value::Bool(demo.get_gold_full())),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
        let image = aot_view.render(&mut renderer)?.to_vec();
        assert_eq!(image, interpreted_view.render(&mut renderer)?);
        assert_ne!(last.as_ref(), Some(&image));
        last = Some(image);
    }
    Ok(())
}

#[test]
fn physics_debug_lines_match_in_aot_and_interpreter_with_retained_views() -> TestResult {
    use physics_debug_ui::PhysicsDebugDemo;
    const NAME: &str = "examples/puzzle3d/physics_debug.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsDebugDemo")?;
    let demo = PhysicsDebugDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsDebugDemo")?;
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let mut preview_gpu = renderer()?;
    let mut frame = |gpu: &mut Renderer, preview_gpu: &mut Renderer| -> TestResult<Vec<u8>> {
        let actual = aot_view.render(gpu)?.to_vec();
        assert_eq!(actual, interpreted_view.render(preview_gpu)?);
        Ok(actual)
    };

    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    assert!(demo.get_compound() > 0 && demo.get_platform() > 0 && demo.get_surface() > 0);
    let initial = frame(&mut gpu, &mut preview_gpu)?;
    let whole = gpu.scene_draw_stats();
    assert_eq!(whole.physics_debug_draws, 1);
    assert_eq!(whole.physics_debug_uploads, 1);
    assert!(whole.physics_debug_lines > 70);
    assert_eq!(
        whole.physics_debug_lines,
        preview_gpu.scene_draw_stats().physics_debug_lines
    );

    for _ in 0..3 {
        assert_eq!(frame(&mut gpu, &mut preview_gpu)?, initial);
    }
    assert_eq!(gpu.scene_draw_stats().physics_debug_uploads, 1);
    assert!(gpu.scene_draw_stats().viewport_cache_hits > whole.viewport_cache_hits);

    demo.invoke_move_colliders();
    interpreted.invoke("move-colliders", &[])?;
    let moved = frame(&mut gpu, &mut preview_gpu)?;
    assert_ne!(moved, initial);
    let changed = gpu.scene_draw_stats();
    assert_eq!(changed.physics_debug_uploads, 2);
    assert_eq!(
        changed.physics_debug_lines - whole.physics_debug_lines,
        whole.physics_debug_lines
    );

    demo.set_focus(true);
    interpreted.set("focus", Value::Bool(true))?;
    let focused_image = frame(&mut gpu, &mut preview_gpu)?;
    assert_ne!(focused_image, moved);
    let focused = gpu.scene_draw_stats();
    let local_lines = focused.physics_debug_lines - changed.physics_debug_lines;
    assert!(local_lines > 12 && local_lines < whole.physics_debug_lines);
    assert_eq!(focused.physics_debug_uploads, 3);

    demo.set_show_model(false);
    interpreted.set("show-model", Value::Bool(false))?;
    let debug_only = frame(&mut gpu, &mut preview_gpu)?;
    let no_meshes = gpu.scene_draw_stats();
    assert_eq!(no_meshes.color_draws, focused.color_draws);
    assert_eq!(
        no_meshes.physics_debug_draws,
        focused.physics_debug_draws + 1
    );
    assert_eq!(
        no_meshes.physics_debug_uploads,
        focused.physics_debug_uploads
    );

    demo.set_debug(false);
    interpreted.set("debug", Value::Bool(false))?;
    assert_ne!(frame(&mut gpu, &mut preview_gpu)?, debug_only);
    let disabled = gpu.scene_draw_stats();
    assert_eq!(disabled.physics_debug_draws, no_meshes.physics_debug_draws);
    assert_eq!(
        disabled.physics_debug_uploads,
        no_meshes.physics_debug_uploads
    );
    Ok(())
}

#[test]
fn physics_kinematic_handoff_matches_in_aot_and_interpreter() -> TestResult {
    use physics_kinematic_ui::PhysicsKinematicDemo;
    use xrack_runtime::Vector3D;

    const NAME: &str = "examples/puzzle3d/physics_kinematic.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsKinematicDemo")?;
    let demo = PhysicsKinematicDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsKinematicDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let exact = |demo: &PhysicsKinematicDemo| -> TestResult {
        for (name, value) in [
            ("arm", Value::Int(demo.get_arm())),
            ("entries", Value::Int(demo.get_entries())),
            ("controlled", Value::Bool(demo.get_controlled())),
            ("mass", Value::Float(demo.get_mass())),
            ("position", Value::Point3D(demo.get_position())),
            ("rotation", Value::Vector3D(demo.get_rotation())),
            ("speed", Value::Vector3D(demo.get_speed())),
            ("spin", Value::Vector3D(demo.get_spin())),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let mut render_pair = || -> TestResult {
        assert_eq!(
            aot_view.render(&mut renderer)?,
            interpreted_view.render(&mut renderer)?
        );
        Ok(())
    };

    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    let handle = demo.get_arm();
    let start = demo.get_position();
    assert!(handle > 0 && !demo.get_controlled());
    demo.invoke_take();
    interpreted.invoke("take", &[])?;
    assert!(demo.get_controlled());
    assert_eq!(demo.get_speed(), Vector3D::default());
    for _ in 0..4 {
        let prior = demo.get_position();
        demo.invoke_queue_next();
        interpreted.invoke("queue-next", &[])?;
        assert_eq!(demo.get_position(), prior);
        exact(&demo)?;
        demo.invoke_advance();
        interpreted.invoke("advance", &[])?;
        exact(&demo)?;
    }
    let held = demo.get_position();
    let rotation = demo.get_rotation();
    let linear = demo.get_speed();
    let angular = demo.get_spin();
    assert!((rotation.x - 32.0).abs() < 1e-4);
    assert!((angular.y - 8.0_f64.to_radians() / 0.05).abs() < 1e-5);
    assert_eq!(held.y, start.y);
    assert_eq!(demo.get_entries(), 1);
    render_pair()?;

    demo.invoke_queue_next();
    interpreted.invoke("queue-next", &[])?;
    demo.invoke_release();
    interpreted.invoke("release", &[])?;
    exact(&demo)?;
    assert!(!demo.get_controlled());
    assert_eq!(demo.get_arm(), handle);
    assert_eq!(demo.get_mass(), 2.5);
    assert_eq!(demo.get_position(), held);
    assert_eq!(demo.get_rotation(), rotation);
    assert_eq!(demo.get_speed(), linear);
    assert_eq!(demo.get_spin(), angular);
    for _ in 0..4 {
        demo.invoke_advance();
        interpreted.invoke("advance", &[])?;
        exact(&demo)?;
    }
    assert!(demo.get_position().y < held.y - 0.04);
    assert!(demo.get_rotation().x > 50.0);
    assert_eq!(demo.get_entries(), 1);
    render_pair()?;
    Ok(())
}

#[test]
fn physics_mass_modes_match_in_aot_and_interpreter() -> TestResult {
    use physics_mass_ui::PhysicsMassDemo;
    use xrack_runtime::Vector3D;

    const NAME: &str = "examples/puzzle3d/physics_mass.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsMassDemo")?;
    let demo = PhysicsMassDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsMassDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let exact = |demo: &PhysicsMassDemo| -> TestResult {
        for (name, value) in [
            ("density", Value::Float(demo.get_density())),
            ("amber-mass", Value::Float(demo.get_amber_mass())),
            ("teal-mass", Value::Float(demo.get_teal_mass())),
            ("amber-center", Value::Point3D(demo.get_amber_center())),
            (
                "amber-local-center",
                Value::Point3D(demo.get_amber_local_center()),
            ),
            ("amber-inertia", Value::Vector3D(demo.get_amber_inertia())),
            ("amber-column", Value::Vector3D(demo.get_amber_column())),
            ("amber-spin", Value::Vector3D(demo.get_amber_spin())),
            ("teal-spin", Value::Vector3D(demo.get_teal_spin())),
            ("amber-speed", Value::Vector3D(demo.get_amber_speed())),
            ("teal-speed", Value::Vector3D(demo.get_teal_speed())),
            ("amber-position", Value::Point3D(demo.get_amber_position())),
            ("teal-position", Value::Point3D(demo.get_teal_position())),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let kick = |demo: &mut PhysicsMassDemo| -> TestResult {
        demo.invoke_kick();
        interpreted.invoke("kick", &[])?;
        exact(demo)
    };
    let mut render_after_steps = |demo: &mut PhysicsMassDemo| -> TestResult {
        for _ in 0..15 {
            demo.invoke_advance();
            interpreted.invoke("advance", &[])?;
            exact(demo)?;
        }
        assert_eq!(
            aot_view.render(&mut renderer)?,
            interpreted_view.render(&mut renderer)?
        );
        Ok(())
    };

    demo.invoke_reset(0);
    interpreted.invoke("reset", &[Value::Int(0)])?;
    assert_eq!((demo.get_amber_mass(), demo.get_teal_mass()), (1.0, 4.0));
    kick(&mut demo)?;
    assert_eq!(
        (demo.get_amber_speed().x, demo.get_teal_speed().x),
        (2.0, 0.5)
    );
    demo.invoke_toggle_density();
    interpreted.invoke("toggle-density", &[])?;
    assert_eq!((demo.get_amber_mass(), demo.get_teal_mass()), (2.0, 4.0));
    kick(&mut demo)?;
    assert_eq!(
        (demo.get_amber_speed().x, demo.get_teal_speed().x),
        (3.0, 1.0)
    );
    render_after_steps(&mut demo)?;

    demo.invoke_reset(1);
    interpreted.invoke("reset", &[Value::Int(1)])?;
    assert!((demo.get_amber_local_center().y - 0.65).abs() < 1e-6);
    kick(&mut demo)?;
    assert!((demo.get_amber_spin().z - 1.625).abs() < 1e-5);
    assert_eq!(demo.get_teal_spin(), Vector3D::default());
    render_after_steps(&mut demo)?;

    demo.invoke_reset(2);
    interpreted.invoke("reset", &[Value::Int(2)])?;
    assert!((demo.get_amber_column().y - 0.75).abs() < 1e-5);
    kick(&mut demo)?;
    assert!((demo.get_amber_spin().y + 1.5 / 2.4375).abs() < 1e-5);
    assert_eq!(demo.get_teal_spin(), Vector3D::new(1.0, 0.0, 0.0));
    render_after_steps(&mut demo)?;
    Ok(())
}

#[test]
fn physics_material_changes_match_in_aot_and_interpreter() -> TestResult {
    use physics_materials_ui::PhysicsMaterialsDemo;

    const NAME: &str = "examples/puzzle3d/physics_materials.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsMaterialsDemo")?;
    let demo = PhysicsMaterialsDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsMaterialsDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let exact = |demo: &PhysicsMaterialsDemo| -> TestResult {
        for (name, value) in [
            ("amber-position", Value::Point3D(demo.get_amber_position())),
            ("teal-position", Value::Point3D(demo.get_teal_position())),
            ("grip", Value::Float(demo.get_grip())),
            ("slide", Value::Float(demo.get_slide())),
            ("elasticity", Value::Float(demo.get_elasticity())),
            ("peak", Value::Float(demo.get_peak())),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let advance = |demo: &mut PhysicsMaterialsDemo, count| -> TestResult {
        for _ in 0..count {
            demo.invoke_advance();
            interpreted.invoke("advance", &[])?;
            exact(demo)?;
        }
        Ok(())
    };
    let mut render_pair = || -> TestResult {
        assert_eq!(
            aot_view.render(&mut renderer)?,
            interpreted_view.render(&mut renderer)?
        );
        Ok(())
    };

    demo.invoke_reset(0);
    interpreted.invoke("reset", &[Value::Int(0)])?;
    demo.invoke_push(3.0);
    interpreted.invoke("push", &[Value::Float(3.0)])?;
    advance(&mut demo, 36)?;
    assert!((demo.get_amber_position().x + 2.0).abs() < 0.003);
    assert!(demo.get_teal_position().x > -1.7);
    render_pair()?;

    demo.invoke_change_grip();
    interpreted.invoke("change-grip", &[])?;
    exact(&demo)?;
    assert_eq!(demo.get_grip(), demo.get_slide());
    advance(&mut demo, 20)?;
    assert!(demo.get_amber_position().x > -1.89);
    render_pair()?;

    demo.invoke_reset(0);
    interpreted.invoke("reset", &[Value::Int(0)])?;
    demo.invoke_push(14.0);
    interpreted.invoke("push", &[Value::Float(14.0)])?;
    advance(&mut demo, 20)?;
    assert!(demo.get_amber_speed().x > 3.5);

    demo.invoke_reset(1);
    interpreted.invoke("reset", &[Value::Int(1)])?;
    advance(&mut demo, 57)?;
    assert!(demo.get_peak() > 0.35);
    assert!(demo.get_amber_position().y > demo.get_teal_position().y + 0.25);
    render_pair()?;
    Ok(())
}

#[test]
fn scripted_dynamic_body_controls_match_in_aot_and_interpreter() -> TestResult {
    use body_dynamics_ui::BodyDynamicsDemo;

    const NAME: &str = "examples/puzzle3d/body_dynamics.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("BodyDynamicsDemo")?;
    let demo = BodyDynamicsDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut demo = weak.upgrade().ok_or("missing dynamics demo")?;
    let advance = |demo: &mut BodyDynamicsDemo| -> TestResult {
        demo.invoke_advance();
        interpreted.invoke("advance", &[])?;
        assert_eq!(
            interpreted.get("position")?,
            Value::Point3D(demo.get_position())
        );
        assert_eq!(interpreted.get("speed")?, Value::Vector3D(demo.get_speed()));
        assert_eq!(interpreted.get("spin")?, Value::Vector3D(demo.get_spin()));
        Ok(())
    };
    let mut render = || -> TestResult {
        assert_eq!(
            aot_view.render(&mut aot_gpu)?,
            interpreter_view.render(&mut interpreter_gpu)?
        );
        Ok(())
    };
    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    let body = demo.get_body();
    let start = demo.get_position();
    let zero = xrack_runtime::Vector3D::default();
    assert!(body > 0);
    demo.invoke_push_once();
    interpreted.invoke("push-once", &[])?;
    assert_eq!(demo.get_speed(), zero);
    advance(&mut demo)?;
    let one_step = demo.get_speed().x;
    assert!((one_step - 0.096).abs() < 1e-5, "{one_step}");
    advance(&mut demo)?;
    assert_eq!(demo.get_speed().x, one_step);
    demo.invoke_drive(true);
    interpreted.invoke("drive", &[Value::Bool(true)])?;
    for _ in 0..12 {
        advance(&mut demo)?;
    }
    assert!((demo.get_speed().x - one_step - 0.576).abs() < 1e-5);
    render()?;

    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    assert_eq!(demo.get_body(), body);
    assert_eq!(demo.get_position(), start);
    assert_eq!(demo.get_speed(), zero);
    demo.invoke_kick();
    interpreted.invoke("kick", &[])?;
    assert_eq!(demo.get_speed().x, 2.0);
    assert!(demo.get_spin().z < -1.0);
    for _ in 0..8 {
        advance(&mut demo)?;
    }
    assert!(demo.get_orientation().z.abs() > 5.0);
    render()?;

    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    demo.invoke_lock(true);
    interpreted.invoke("lock", &[Value::Bool(true)])?;
    demo.invoke_kick();
    interpreted.invoke("kick", &[])?;
    assert_eq!(demo.get_spin(), zero);
    assert_eq!(demo.get_speed().x, 2.0);
    demo.invoke_enable_gravity(true);
    interpreted.invoke("enable-gravity", &[Value::Bool(true)])?;
    for _ in 0..20 {
        advance(&mut demo)?;
    }
    assert!(demo.get_position().y < 0.6);
    assert_eq!(demo.get_orientation(), zero);
    render()?;
    Ok(())
}

#[test]
fn body_contact_reports_have_matching_points_and_behavior_in_both_backends() -> TestResult {
    use body_contacts_ui::BodyContactsDemo;

    const NAME: &str = "examples/puzzle3d/body_contacts.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("BodyContactsDemo")?;
    let demo = BodyContactsDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut demo = weak.upgrade().ok_or("missing body contact demo")?;
    let mut frame = || -> TestResult<Vec<u8>> {
        let png = aot_view.render(&mut aot_gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreter_view.render(&mut interpreter_gpu)?
        );
        Ok(png)
    };

    demo.invoke_launch();
    interpreted.invoke("launch", &[])?;
    let before = frame()?;
    let mut saw_contact = false;
    for _ in 0..29 {
        demo.invoke_advance();
        interpreted.invoke("advance", &[])?;
        let contacts = demo.get_step_contacts();
        let Value::PhysicsContact3DList(interpreted_contacts) = interpreted.get("step-contacts")?
        else {
            return Err("expected a typed contact list".into());
        };
        assert_eq!(contacts, interpreted_contacts.snapshot_untracked());
        saw_contact |= !contacts.is_empty();
    }
    assert!(saw_contact && demo.get_reported() > 0);
    assert_eq!((demo.get_entered(), demo.get_exited()), (1, 1));
    assert_eq!(interpreted.get("entered")?, Value::Int(1));
    assert_eq!(interpreted.get("exited")?, Value::Int(1));
    let impact = demo.get_impact();
    assert_eq!(impact.body, demo.get_wall());
    assert!(
        impact.position.x > 0.0 && impact.position.x < 0.25,
        "{impact:?}"
    );
    assert!(impact.normal.x < -0.99 && impact.impulse.x < -9.0);
    assert_eq!(interpreted.get("impact")?, Value::PhysicsContact3D(impact));
    assert!(demo.get_step_contacts().is_empty());
    let rebound = demo.get_position();
    assert!(rebound.x < -0.3);
    assert_ne!(before, frame()?);

    demo.invoke_enable_reports(false);
    interpreted.invoke("enable-reports", &[Value::Bool(false)])?;
    demo.invoke_launch();
    interpreted.invoke("launch", &[])?;
    for _ in 0..29 {
        demo.invoke_advance();
        interpreted.invoke("advance", &[])?;
    }
    assert_eq!(demo.get_reported(), 0);
    assert_eq!(interpreted.get("reported")?, Value::Int(0));
    assert_eq!(demo.get_impact().body, 0);
    assert_eq!(demo.get_position(), rebound);
    assert_eq!(interpreted.get("position")?, Value::Point3D(rebound));
    assert_eq!((demo.get_entered(), demo.get_exited()), (1, 1));
    let _ = frame()?;

    demo.invoke_launch();
    interpreted.invoke("launch", &[])?;
    demo.invoke_advance_batch(0.64, 40);
    interpreted.invoke("advance-batch", &[Value::Float(0.64), Value::Int(40)])?;
    let wall = demo.get_wall();
    assert_eq!(demo.get_ticks(), 40);
    assert_eq!(demo.get_step_entered(), [wall]);
    assert_eq!(demo.get_step_exited(), [wall]);
    assert_eq!(interpreted.get("step-entered")?, Value::IntList(vec![wall]));
    assert_eq!(interpreted.get("step-exited")?, Value::IntList(vec![wall]));
    assert!(demo.get_touching().is_empty());
    let _ = frame()?;
    Ok(())
}

#[test]
fn asset_colliders_share_rest_geometry_and_height_samples_in_both_backends() -> TestResult {
    use mesh_colliders_ui::MeshCollidersDemo;

    const NAME: &str = "examples/puzzle3d/mesh_colliders.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("MeshCollidersDemo")?;
    let demo = MeshCollidersDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut demo = weak.upgrade().ok_or("missing mesh collider demo")?;

    for (mode, steps) in [(1, 20), (2, 20), (0, 100)] {
        demo.invoke_launch(mode);
        interpreted.invoke("launch", &[Value::Int(mode)])?;
        assert!(
            demo.get_terrain_body() > 0 && demo.get_panels_body() > 0 && demo.get_projectile() > 0
        );
        if mode == 0 {
            demo.set_running(true);
            interpreted.set("running", Value::Bool(true))?;
        }
        for _ in 0..steps {
            demo.invoke_advance();
            interpreted.invoke("advance", &[])?;
            if mode == 0 && !demo.get_running() {
                break;
            }
        }
        let position = demo.get_position();
        match mode {
            1 => assert!(position.z > 1.0, "open gap: {position:?}"),
            2 => assert!(position.z < -0.12, "mirrored glTF panel: {position:?}"),
            _ => {
                assert!(!demo.get_running());
                assert_eq!(interpreted.get("running")?, Value::Bool(false));
                let surface = demo.get_surface();
                assert!(surface.valid);
                let clearance = position.y - surface.position.y;
                assert!(
                    (clearance - 0.25).abs() < 0.06,
                    "terrain clearance: {clearance}"
                );
            }
        }
        assert_eq!(interpreted.get("position")?, Value::Point3D(position));
        assert_eq!(
            interpreted.get("angles")?,
            Value::Vector3D(demo.get_angles())
        );
        assert_eq!(
            aot_view.render(&mut aot_gpu)?,
            interpreter_view.render(&mut interpreter_gpu)?
        );
    }
    Ok(())
}

#[test]
fn compound_bodies_preserve_the_gate_opening_and_trigger_identity() -> TestResult {
    use compound_bodies_ui::CompoundBodiesDemo;

    const NAME: &str = "examples/puzzle3d/compound_bodies.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("CompoundBodiesDemo")?;
    let demo = CompoundBodiesDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreter_view = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut demo = weak.upgrade().ok_or("missing compound body demo")?;
    let mut frame = || -> TestResult<Vec<u8>> {
        let png = aot_view.render(&mut aot_gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreter_view.render(&mut interpreter_gpu)?
        );
        Ok(png)
    };
    let check_lane = |demo: &mut CompoundBodiesDemo, open| -> TestResult {
        demo.invoke_launch(open);
        interpreted.invoke("launch", &[Value::Bool(open)])?;
        assert!(demo.get_gate() != 0 && demo.get_sensor() != 0 && demo.get_ball() != 0);
        for _ in 0..43 {
            demo.invoke_advance();
            interpreted.invoke("advance", &[])?;
        }
        let position = demo.get_ball_position();
        if open {
            assert!(position.x > 2.4, "{position:?}");
            assert_eq!(demo.get_entries(), 1);
            assert_eq!(demo.get_exits(), 1);
        } else {
            assert!(position.x < -0.36, "{position:?}");
            assert_eq!(demo.get_entries(), 0);
            assert_eq!(demo.get_exits(), 0);
        }
        assert_eq!(interpreted.get("ball-position")?, Value::Point3D(position));
        assert_eq!(interpreted.get("entries")?, Value::Int(demo.get_entries()));
        assert_eq!(interpreted.get("exits")?, Value::Int(demo.get_exits()));
        Ok(())
    };
    check_lane(&mut demo, true)?;
    let through = frame()?;
    check_lane(&mut demo, false)?;
    let blocked = frame()?;
    assert_ne!(through, blocked);
    demo.invoke_set_gate_raised(true);
    interpreted.invoke("set-gate-raised", &[Value::Bool(true)])?;
    demo.invoke_advance();
    interpreted.invoke("advance", &[])?;
    let gate = demo.get_gate_position();
    assert!((gate.y - 1.1).abs() < 0.001);
    assert_eq!(interpreted.get("gate-position")?, Value::Point3D(gate));
    assert_ne!(blocked, frame()?);
    Ok(())
}

#[test]
fn motion_vectors_reproject_rigid_surfaces_and_discard_disocclusions() -> TestResult {
    use temporal_aa_ui::TemporalAaDemo;

    const NAME: &str = "examples/puzzle3d/temporal_aa.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TemporalAaDemo")?;
    dynamic.set("motion-vectors", Value::Bool(true))?;
    let mut app = TemporalAaDemo::new();
    app.set_motion_vectors(true);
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
    let mut preview_gpu = renderer()?;
    let mut draw = |angle, scope, should_draw, history, pending| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing motion-vectors demo")?;
        app.set_angle(angle);
        dynamic.set("angle", Value::Float(angle))?;
        gpu.set_scene_observation(scope, false);
        preview_gpu.set_scene_observation(scope, false);
        let before = gpu.scene_draw_stats();
        let png = generated.render_animated(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render_animated(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.motion_vector_draws > before.motion_vector_draws,
            should_draw
        );
        assert_eq!(
            after.temporal_reprojections - before.temporal_reprojections,
            u64::from(history)
        );
        assert_eq!(after.temporal_aa_blends, before.temporal_aa_blends);
        assert_eq!(after.progressive_aa_samples, before.progressive_aa_samples);
        assert_eq!(gpu.needs_redraw(), pending);
        assert_eq!(interpreted.next_frame_delay().is_some(), pending);
        Ok((
            xrack_assets::decode_png(&png)?,
            [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
        ))
    };
    let _ = draw(0.0, 1, true, false, true)?;
    for index in 1..8 {
        let _ = draw(0.0, 1, true, true, index < 7)?;
    }
    let _ = draw(0.0, 1, false, false, false)?;
    // A separate scope starts cold at the same subpixel phase. History must
    // contribute real color to the warm render, beyond just drawing vectors.
    let (warm, _) = draw(3.0, 1, true, true, true)?;
    let (cold, _) = draw(3.0, 2, true, false, true)?;
    let pixel = |image: &xrack_assets::Raster, [x, y]: [usize; 2]| -> [u8; 4] {
        let start = 4 * (y * image.size[0] as usize + x);
        std::array::from_fn(|channel| image.rgba[start + channel])
    };
    let viewport_changes = (40..280)
        .flat_map(|y| (390..743).map(move |x| [x, y]))
        .filter(|&at| pixel(&warm, at) != pixel(&cold, at))
        .count();
    assert!(
        viewport_changes > 5,
        "history changed only {viewport_changes} pixels"
    );

    let (moved, _) = draw(85.0, 1, true, true, true)?;
    let background = pixel(&moved, [15, 40]);
    let mut newly_visible = 0;
    for y in 40..280 {
        for x in 16..370 {
            let safely_background = (-2..=2).all(|dy| {
                (-2..=2).all(|dx| {
                    pixel(&moved, [(x as i32 + dx) as usize, (y as i32 + dy) as usize])
                        == background
                })
            });
            if safely_background && pixel(&warm, [x, y]) != background {
                newly_visible += 1;
                assert_eq!(
                    pixel(&moved, [x + 374, y]),
                    background,
                    "old silhouette at {x}, {y}"
                );
            }
        }
    }
    assert!(newly_visible > 100);
    let change_bar_motion = |enabled, scale| -> TestResult {
        let mut app = weak.upgrade().ok_or("missing motion-vectors demo")?;
        app.set_bar_motion(enabled);
        app.set_bar_motion_scale(scale);
        dynamic.set("bar-motion", Value::Bool(enabled))?;
        dynamic.set("bar-motion-scale", Value::Float(scale))?;
        Ok(())
    };
    let (masked, scaled) = {
        let mut warm_pose = |scope| -> TestResult<_> {
            for index in 0..8 {
                let _ = draw(0.0, scope, true, index != 0, index < 7)?;
            }
            draw(3.0, scope, true, true, true)
        };
        change_bar_motion(false, 1.0)?;
        let masked = warm_pose(3)?;
        change_bar_motion(true, 0.0)?;
        let scaled = warm_pose(4)?;
        (masked.0, scaled)
    };
    change_bar_motion(true, 0.5)?;
    let (_, uploads) = draw(3.0, 4, true, true, true)?;
    let (scaled, previous_uploads) = scaled;
    assert_eq!(
        uploads, previous_uploads,
        "motion metadata reuses color buffers"
    );

    let changed_pixels = |a, b, xs: std::ops::Range<usize>| {
        (40..280)
            .flat_map(|y| xs.clone().map(move |x| [x, y]))
            .filter(|&at| pixel(a, at) != pixel(b, at))
            .count()
    };
    assert!(changed_pixels(&warm, &cold, 390..552) > 5);
    assert_eq!(
        changed_pixels(&masked, &cold, 390..552),
        0,
        "disabled coverage"
    );
    assert!(changed_pixels(&scaled, &warm, 390..552) > 5);
    assert_eq!(
        changed_pixels(&masked, &warm, 600..743),
        0,
        "unaffected motion"
    );
    assert_eq!(changed_pixels(&scaled, &warm, 600..743), 0);
    assert!(changed_pixels(&warm, &cold, 600..743) > 5);

    eprintln!(
        "Reprojected {viewport_changes} pixels and rejected {newly_visible} disoccluded pixels"
    );
    Ok(())
}

#[test]
fn parametric_geometry_keeps_rendering_and_collision_in_sync_and_reuses_meshes() -> TestResult {
    use parametric_geometry_ui::ParametricGeometryDemo;

    const NAME: &str = "examples/puzzle3d/parametric_geometry.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParametricGeometryDemo")?;
    let generated = ParametricGeometryDemo::new();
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
        shape: &'static str,
        radius: f64,
        resolution: i64,
        offset: f64,
        tint: xrack_runtime::Color,
        shadows: bool,
        duplicate: bool,
        auxiliary: bool,
    }
    struct Frame {
        raster: xrack_assets::Raster,
        center_hit: String,
        ring_hit: String,
        sweep: xrack_runtime::Hit3D,
        uploads: u64,
        submitted_vertices: u64,
        depth_draws: u64,
        motion_draws: u64,
        indexed_uploads: u64,
        geometry_bytes: u64,
        shadow_passes: u64,
    }
    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing parametric geometry demo")?;
        app.set_shape(state.shape.into());
        app.set_radius(state.radius);
        app.set_resolution(state.resolution);
        app.set_offset(state.offset);
        app.set_tint(state.tint);
        app.set_shadows(state.shadows);
        app.set_duplicate(state.duplicate);
        app.set_auxiliary(state.auxiliary);
        for (name, value) in [
            ("shape", Value::String(state.shape.into())),
            ("radius", Value::Float(state.radius)),
            ("resolution", Value::Int(state.resolution)),
            ("offset", Value::Float(state.offset)),
            ("tint", Value::Color(state.tint)),
            ("shadows", Value::Bool(state.shadows)),
            ("duplicate", Value::Bool(state.duplicate)),
            ("auxiliary", Value::Bool(state.auxiliary)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "different output for {state:?}"
        );
        let center_hit = app.get_center_hit();
        let ring_hit = app.get_ring_hit();
        let sweep = app.get_center_sweep();
        assert_eq!(
            dynamic.get("center-hit")?,
            Value::String(center_hit.clone())
        );
        assert_eq!(dynamic.get("ring-hit")?, Value::String(ring_hit.clone()));
        assert_eq!(dynamic.get("center-sweep")?, Value::Hit3D(sweep.clone()));
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        let after = gpu.scene_draw_stats();
        Ok(Frame {
            raster,
            center_hit: center_hit.to_string(),
            ring_hit: ring_hit.to_string(),
            sweep,
            uploads: gpu.scene_mesh_uploads(),
            submitted_vertices: after.color_vertices - before.color_vertices,
            depth_draws: after.material_depth_prepass_draws - before.material_depth_prepass_draws,
            motion_draws: after.motion_vector_draws - before.motion_vector_draws,
            indexed_uploads: after.indexed_mesh_uploads,
            geometry_bytes: after.mesh_vertex_bytes_uploaded + after.mesh_index_bytes_uploaded,
            shadow_passes: gpu.scene_shadow_passes(),
        })
    };
    let pixel = |frame: &Frame, x: usize, y: usize| {
        let start = (y * 600 + x) * 4;
        std::array::from_fn::<_, 4, _>(|channel| frame.raster.rgba[start + channel])
    };
    let initial = State {
        shape: "torus",
        radius: 0.9,
        resolution: 32,
        offset: 0.0,
        tint: xrack_runtime::Color(0xec843fff),
        shadows: false,
        duplicate: false,
        auxiliary: false,
    };
    let clear = [0x22, 0x33, 0x4b, 255];
    let warm = render(State {
        shape: "plane",
        resolution: 1,
        ..initial
    })?;
    let ring = render(initial)?;
    assert_eq!(ring.indexed_uploads, warm.indexed_uploads + 1);
    let compact_bytes = ring.geometry_bytes - warm.geometry_bytes;
    let direct_bytes = ring.submitted_vertices * xrack_runtime::scene3d::MeshVertex::STRIDE as u64;
    assert!(
        compact_bytes * 3 < direct_bytes,
        "{compact_bytes} vs {direct_bytes}"
    );
    eprintln!(
        "Procedural torus GPU geometry: {compact_bytes} bytes indexed vs {direct_bytes} bytes expanded"
    );
    assert_eq!(pixel(&ring, 300, 160), clear);
    assert_eq!(pixel(&ring, 372, 160), [0xec, 0x84, 0x3f, 255]);
    assert_eq!(ring.center_hit, "");
    assert_eq!(ring.ring_hit, "piece");
    assert!(!ring.sweep.valid);
    let moved = render(State {
        offset: 0.12,
        ..initial
    })?;
    let tint = render(State {
        tint: xrack_runtime::Color(0x496aaaff),
        ..initial
    })?;
    assert_eq!(moved.uploads, ring.uploads);
    assert_eq!(tint.uploads, ring.uploads);
    assert_eq!(pixel(&tint, 372, 160), [0x49, 0x6a, 0xaa, 255]);

    let copy = render(State {
        duplicate: true,
        ..initial
    })?;
    assert_eq!(copy.uploads, ring.uploads);
    assert_eq!(copy.geometry_bytes, ring.geometry_bytes);
    assert_eq!(copy.submitted_vertices, 2 * ring.submitted_vertices);
    assert_eq!(pixel(&copy, 564, 160), [0x66, 0xb8, 0xff, 255]);
    let coarse = render(State {
        resolution: 7,
        ..initial
    })?;
    assert!(coarse.uploads > copy.uploads);
    assert!(coarse.submitted_vertices < ring.submitted_vertices);
    let restored = render(initial)?;
    assert_eq!(restored.uploads, coarse.uploads);
    assert!(restored.raster.rgba == ring.raster.rgba);

    for shape in ["plane", "box", "sphere", "cylinder", "cone", "capsule"] {
        let solid = render(State { shape, ..initial })?;
        assert_eq!(solid.center_hit, "piece", "{shape}");
        assert!(solid.sweep.valid, "{shape}");
        // The cone begins at Y = 0. Sample a pixel above that edge.
        let sample_y = if shape == "cone" { 120 } else { 160 };
        assert_eq!(
            pixel(&solid, 300, sample_y),
            [0xec, 0x84, 0x3f, 255],
            "{shape}"
        );
    }
    let invalid = render(State {
        shape: "capsule",
        radius: 1.5,
        ..initial
    })?;
    assert_eq!(invalid.center_hit, "");
    assert_eq!(pixel(&invalid, 300, 160), clear);

    let box_state = State {
        shape: "box",
        ..initial
    };
    let solid = render(box_state)?;
    let unused_radius = render(State {
        radius: 1.03,
        ..box_state
    })?;
    assert_eq!(solid.uploads, unused_radius.uploads);

    let shadow_state = State {
        shadows: true,
        ..initial
    };
    let shadow = render(shadow_state)?;
    let next = render(State {
        radius: 1.08,
        ..shadow_state
    })?;
    assert!(shadow.shadow_passes > 0 && next.shadow_passes > shadow.shadow_passes);
    let shadow_diff = (175..312)
        .flat_map(|y| (420..580).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&shadow, x, y)[0].abs_diff(pixel(&next, x, y)[0]) > 5)
        .count();
    assert!(shadow_diff > 100, "{shadow_diff} differing shadow pixels");
    let auxiliary = render(State {
        auxiliary: true,
        ..shadow_state
    })?;
    assert!(auxiliary.depth_draws > 0 && auxiliary.motion_draws > 0);
    assert_eq!(auxiliary.ring_hit, "piece");
    assert_eq!(auxiliary.uploads, next.uploads);
    Ok(())
}

#[test]
fn authored_mesh_tracks_nested_model_edits_and_keeps_rendering_and_collision_in_sync() -> TestResult
{
    use authored_mesh_ui::AuthoredMeshDemo;

    const NAME: &str = "examples/puzzle3d/authored_mesh.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AuthoredMeshDemo")?;
    let generated = AuthoredMeshDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing authored mesh demo")?;
    let world_stamp = || {
        let Value::RecordList(model) = dynamic.get("world")? else {
            return Err(xrack_interpreter::Error::Unsupported(
                "missing world model".into(),
            ));
        };
        Ok(model.model().edit_stamp())
    };
    let outer = world_stamp()?;

    struct Frame {
        raster: xrack_assets::Raster,
        hit: String,
        sweep: xrack_runtime::Hit3D,
        uploads: u64,
        submitted: u64,
    }
    let mut render = |app: &mut AuthoredMeshDemo| -> TestResult<Frame> {
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "authored mesh backend mismatch"
        );
        let hit = app.get_corner_hit();
        let sweep = app.get_corner_sweep();
        assert_eq!(dynamic.get("corner-hit")?, Value::String(hit.clone()));
        assert_eq!(dynamic.get("corner-sweep")?, Value::Hit3D(sweep.clone()));
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        Ok(Frame {
            raster,
            hit: hit.to_string(),
            sweep,
            uploads: gpu.scene_mesh_uploads(),
            submitted: gpu.scene_draw_stats().color_vertices - before.color_vertices,
        })
    };
    let pixel = |frame: &Frame, x: usize, y: usize| {
        let start = (y * 600 + x) * 4;
        std::array::from_fn::<_, 4, _>(|channel| frame.raster.rgba[start + channel])
    };
    let clear = [0x22, 0x33, 0x4b, 255];
    let orange = [0xed, 0x99, 0x51, 255];
    let full = render(&mut app)?;
    assert_eq!(pixel(&full, 250, 112), orange);
    assert_eq!(full.hit, "panel");
    assert_eq!(full.sweep.object_id, "panel");
    assert_eq!(full.submitted, 6);

    app.invoke_move_corner();
    dynamic.invoke("move-corner", &[])?;
    assert_eq!(app.get_before_edit(), "panel");
    assert_eq!(app.get_after_edit(), "");
    assert_eq!(dynamic.get("before-edit")?, Value::String("panel".into()));
    assert_eq!(dynamic.get("after-edit")?, Value::String("".into()));
    assert_eq!(world_stamp()?, outer);
    let cut = render(&mut app)?;
    assert_eq!(pixel(&cut, 250, 112), clear);
    assert_eq!(cut.hit, "");
    assert!(!cut.sweep.valid);
    assert_eq!(cut.uploads, full.uploads + 1);

    app.invoke_move_corner();
    dynamic.invoke("move-corner", &[])?;
    assert_eq!(world_stamp()?, outer);
    let restored = render(&mut app)?;
    assert_eq!(pixel(&restored, 250, 112), orange);
    assert_eq!(restored.uploads, cut.uploads);
    assert_eq!(restored.sweep, full.sweep);

    app.invoke_set_last_index(1);
    dynamic.invoke("set-last-index", &[Value::Int(1)])?;
    assert_eq!(world_stamp()?, outer);
    let indexed = render(&mut app)?;
    assert_eq!(pixel(&indexed, 250, 112), clear);
    assert!(!indexed.sweep.valid);
    assert_eq!(indexed.uploads, restored.uploads + 1);

    app.invoke_set_last_index(999);
    dynamic.invoke("set-last-index", &[Value::Int(999)])?;
    let invalid = render(&mut app)?;
    assert_eq!(invalid.submitted, 0);
    assert_eq!(pixel(&invalid, 350, 200), clear);
    assert_eq!(invalid.uploads, indexed.uploads);

    app.invoke_set_last_index(3);
    dynamic.invoke("set-last-index", &[Value::Int(3)])?;
    assert_eq!(world_stamp()?, outer);
    let repaired = render(&mut app)?;
    assert_eq!(repaired.hit, "panel");
    assert_eq!(repaired.sweep, full.sweep);
    assert_eq!(repaired.uploads, indexed.uploads);
    assert_eq!(pixel(&repaired, 250, 112), orange);

    // A copied instance and a color/transform edit only affect the instance resources.
    app.set_duplicate(true);
    dynamic.set("duplicate", Value::Bool(true))?;
    app.set_tint(xrack_runtime::Color(0x77aeffff));
    dynamic.set("tint", Value::Color(xrack_runtime::Color(0x77aeffff)))?;
    app.set_offset(0.1);
    dynamic.set("offset", Value::Float(0.1))?;
    let before = gpu.scene_draw_stats();
    let png = aot.render(&mut gpu)?.to_vec();
    assert!(png == interpreted.render(&mut preview_gpu)?);
    assert_eq!(gpu.scene_mesh_uploads(), repaired.uploads);
    assert_eq!(
        gpu.scene_draw_stats().color_vertices - before.color_vertices,
        12
    );
    Ok(())
}
