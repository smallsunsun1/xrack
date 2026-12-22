use super::*;
const SENSORS: &str = include_str!("../samples/sensors.xr");

#[test]
fn a_volume_and_downward_probe_rebind_their_targets_before_the_first_restored_step()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::{
        Area3D, AreaEvent3D, GroundSurface, RayCast3D, RayChanged3D, VolumeShape,
    };
    use xrack_game::transform::LocalTransform;
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let actor = map.place("spawn", [18 * 16, 12 * 16])?;
    let solid = map.place("crate", [19 * 16, 12 * 16])?;
    let aim = map.place("target", [20 * 16, 12 * 16])?;
    let volume = Area3D::new(VolumeShape::Sphere, [300; 3]);
    let code = studio::logic::ActorSource {
        source: SENSORS.into(),
        ..Default::default()
    };
    map.set_components(
        actor,
        [
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("Area3D".into(), Inspection::collect(&volume).stored),
            (
                "RayCast3D".into(),
                Inspection::collect(&RayCast3D::default()).stored,
            ),
            ("XRack".into(), Inspection::collect(&code).stored),
        ]
        .into(),
    )?;
    map.set_components(
        solid,
        [("Collider".into(), [("$version".into(), "2".into())].into())].into(),
    )?;
    map.set_components(
        aim,
        [(
            "RayCast3D".into(),
            Inspection::collect(&RayCast3D {
                target: [0., -2., 0.],
                ..Default::default()
            })
            .stored,
        )]
        .into(),
    )?;
    let mut s = profile.start(&map, Default::default())?;
    s.step()?;
    let state = |s: &Session| {
        let w = &s.runtime.app.world;
        let e = s.entity(actor).unwrap();
        let p = w.get::<Appearance>(e).unwrap();
        let ray = w.get::<RayCast3D>(e).unwrap();
        let ground = w
            .get::<RayCast3D>(s.entity(aim).unwrap())
            .unwrap()
            .result
            .unwrap();
        assert!(w.has::<GroundSurface>(ground.target.entity));
        (
            p.scale,
            p.yaw,
            ray.result.map(|v| v.target.id),
            w.get::<Area3D>(e).unwrap().members().len(),
        )
    };
    assert_eq!(state(&s), (125, 15, Some(solid), 1));
    let mut other = s.fork(&map)?;
    assert_eq!(state(&s), state(&other));
    for session in [&mut s, &mut other] {
        session.step()?;
        let w = &session.runtime.app.world;
        assert!(w.current_events::<RayChanged3D>().is_empty());
        assert!(w.current_events::<AreaEvent3D>().is_empty());
        let target = session.entity(solid).unwrap();
        session
            .runtime
            .app
            .world
            .get_mut::<LocalTransform>(target)
            .unwrap()
            .set_position(1., 5., 0.);
        session.step()?;
        assert_eq!(state(session), (100, 15, None, 0));
        assert_eq!(
            session
                .runtime
                .app
                .world
                .current_events::<AreaEvent3D>()
                .len(),
            1
        );
    }
    assert_eq!(
        s.checkpoint(&map)?.state_digest()?,
        other.checkpoint(&map)?.state_digest()?
    );
    Ok(())
}

#[test]
fn spatial_detection_scripts_match_in_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>>
{
    let ast = xrack_compiler::parse_document(SENSORS, "sensors.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "sensors.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = sensors_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    native.on_aim_ray_3d(move |v| out.borrow_mut().push(Value::Vector3D(v)));
    native.on_body_count_3d(|| 0);
    native.on_ray_id_3d(|| 2);
    native.on_overlaps_body_3d(|i| i == 2);
    let out = a.clone();
    native.on_resize(move |n| out.borrow_mut().push(Value::Int(n)));
    let out = a.clone();
    native.on_turn_by(move |n| {
        out.borrow_mut().push(Value::Int(n));
        n
    });
    for call in ["aim-ray-3d", "resize", "turn-by"] {
        let out = b.clone();
        live.on_mut(call, move |a| {
            out.borrow_mut().push(a[0].clone());
            Ok((call == "turn-by").then(|| a[0].clone()))
        })?;
    }
    live.on_mut("body-count-3d", |_| Ok(Some(Value::Int(0))))?;
    live.on_mut("ray-id-3d", |_| Ok(Some(Value::Int(2))))?;
    live.on_mut("overlaps-body-3d", |a| {
        Ok(Some(Value::Bool(matches!(a, [Value::Int(2)]))))
    })?;
    native.invoke_tick(0, 100);
    live.invoke("tick", &[Value::Int(0), Value::Int(100)])?;
    native.emit_body_entered_3d(2);
    live.emit_signal("body-entered-3d", &[Value::Int(2)])?;
    native.emit_ray_changed_3d(0, 2);
    live.emit_signal("ray-changed-3d", &[Value::Int(0), Value::Int(2)])?;
    native.emit_body_exited_3d(2);
    live.emit_signal("body-exited-3d", &[Value::Int(2)])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [
            Value::Vector3D(xrack_runtime::Vector3D::new(6., 0., 0.)),
            Value::Int(125),
            Value::Int(15),
            Value::Int(100)
        ]
    );
    Ok(())
}

#[test]
fn the_spatial_editor_uses_the_same_shapes_as_play_and_rolls_back_invalid_capsules()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::{Area3D, RayCast3D, VolumeShape};
    use xrack_testing::{Size, UiDriver};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("volumes");
    super::projects::create(&root, "arena")?;
    let (app, scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let cmd = |ui: &mut UiDriver<studio_ui::Studio>, verb: &str, n| {
        ui.update(|w| w.invoke_data_action(format!("collision-{verb}"), n, String::new()))
    };
    ui.click("open-data");
    ui.click("data-collision");
    ui.click("collision-dimension");
    ui.click("collision-area");
    ui.click("collision-attach");
    assert!(ui.component().get_collision_form().spatial);
    assert!(ui.component().get_collision_form().attached);
    let before = ui.component().get_collision_form().volume.eye;
    ui.click("camera-left");
    assert_ne!(before, ui.component().get_collision_form().volume.eye);
    ui.click("volume-capsule");
    cmd(&mut ui, "height", 40);
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_collision_form().volume.h, 200);
    cmd(&mut ui, "height", 350);
    ui.click("volume-rotate");
    cmd(&mut ui, "roll", 40);
    ui.click("collision-ray");
    ui.click("collision-attach");
    cmd(&mut ui, "radius", 15);
    let filter = ui.component().get_collision_form();
    assert!(filter.ignore_parent && !filter.ignored);
    assert_eq!((filter.ignore_count, filter.ignore_id), (0, 2));
    for (query, id, rejected) in [
        ("oak", 2, true),
        ("#12", 12, false),
        ("#1", 12, true),
        ("No such actor", 12, true),
        ("  SENTINEL ", 2, false),
    ] {
        ui.click("ray-find");
        ui.fill_focused(query);
        ui.click("ray-exception");
        assert_eq!(
            ui.component().get_failed(),
            rejected,
            "{query} / {}",
            ui.component().get_notice()
        );
        let form = ui.component().get_collision_form();
        assert_eq!((form.ignore_id, form.ignore_count), (id, 0));
    }
    ui.click("ray-parent");
    ui.click("ray-exception");
    ui.click("ray-next");
    assert_eq!(ui.component().get_collision_form().ignore_id, 3);
    ui.click("ray-exception");
    assert_eq!(ui.component().get_collision_form().ignore_count, 2);
    ui.click("ray-previous");
    assert!(ui.component().get_collision_form().ignored);
    ui.click("ray-clear");
    assert_eq!(ui.component().get_collision_form().ignore_count, 0);
    ui.click("collision-undo");
    assert_eq!(ui.component().get_collision_form().ignore_count, 2);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("collision-back");
    ui.click("data-close");
    ui.click("model");
    ui.click("body-tool");
    assert!(ui.component().get_sensor_shapes().len() >= 5);
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let saved = WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let a = studio::play::read::<Area3D>(&saved, 1, "Area3D").unwrap();
    assert_eq!(
        (a.shape, a.size[1], a.angles[2]),
        (VolumeShape::Capsule, 350, 40)
    );
    let ray = studio::play::read::<RayCast3D>(&saved, 1, "RayCast3D").unwrap();
    assert_eq!(ray.radius, 0.15);
    assert!(!ray.filter.exclude_parent && ray.filter.contains(2) && ray.filter.contains(3));
    studio::GameProfile::new()?
        .start(&saved, Default::default())?
        .step()?;
    Ok(())
}

const SCAN: &str = include_str!("../samples/scan.xr");

#[test]
fn targeting_exceptions_round_trip_between_an_action_and_the_next_query()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::RayCast3D;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let actor = map.place("spawn", [18 * 16, 12 * 16])?;
    let front = map.place("front", [19 * 16, 12 * 16])?;
    let back = map.place("back", [21 * 16, 12 * 16])?;
    for id in [front, back] {
        map.set_components(
            id,
            [("Collider".into(), [("$version".into(), "2".into())].into())].into(),
        )?;
    }
    let code = studio::logic::ActorSource {
        source: SCAN.into(),
        ..Default::default()
    };
    map.set_components(
        actor,
        [
            ("InputActions".into(), Default::default()),
            ("Appearance".into(), Default::default()),
            (
                "RayCast2D".into(),
                Inspection::collect(&RayCast2D {
                    x: 600,
                    ..Default::default()
                })
                .stored,
            ),
            (
                "RayCast3D".into(),
                Inspection::collect(&RayCast3D {
                    target: [6., 0., 0.],
                    ..Default::default()
                })
                .stored,
            ),
            ("XRack".into(), Inspection::collect(&code).stored),
        ]
        .into(),
    )?;
    let profile = studio::GameProfile::new()?;
    let mut s = profile.start(&map, Default::default())?;
    let sample = |s: &Session| {
        let e = s.entity(actor).unwrap();
        let w = &s.runtime.app.world;
        let ray = w.get::<RayCast2D>(e).unwrap();
        let ray3 = w.get::<RayCast3D>(e).unwrap();
        assert_eq!(ray.filter, ray3.filter);
        (
            ray.result.map(|h| h.hit.target.id),
            ray3.result.map(|h| h.target.id),
            ray.filter.contains(front),
        )
    };
    s.step()?;
    assert_eq!(sample(&s), (Some(front), Some(front), false));
    assert!(s.input_action("interact", true));
    s.step()?;
    assert_eq!(sample(&s), (Some(front), Some(front), true));
    let mut fork = s.fork(&map)?;
    assert_eq!(sample(&s), sample(&fork));
    for run in [&mut s, &mut fork] {
        run.step()?;
        assert_eq!(sample(run), (Some(back), Some(back), true));
    }
    assert!(s.input_action("interact", false));
    s.step()?;
    assert_eq!(sample(&s), (Some(back), Some(back), false));
    s.step()?;
    assert_eq!(sample(&s), (Some(front), Some(front), false));
    Ok(())
}

#[test]
fn the_scan_script_filters_both_rays_in_the_same_order_in_aot_and_interpreter()
-> Result<(), Box<dyn std::error::Error>> {
    let ast = xrack_compiler::parse_document(SCAN, "scan.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "scan.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = scan_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    native.on_ray_id(|| 2);
    native.on_ray_id_3d(|| 4);
    native.on_has_ray_exception(|i| i != 2);
    native.on_has_ray_exception_3d(|i| i != 4);
    let out = a.clone();
    native.on_set_ray_exception(move |id, ignore| out.borrow_mut().push((id, ignore)));
    let out = a.clone();
    native.on_set_ray_exception_3d(move |id, ignore| out.borrow_mut().push((id, ignore)));
    let out = a.clone();
    native.on_clear_ray_exceptions(move || out.borrow_mut().push((2, false)));
    let out = a.clone();
    native.on_clear_ray_exceptions_3d(move || out.borrow_mut().push((4, false)));
    for (suffix, id) in [("", 2), ("-3d", 4)] {
        live.on_mut(&format!("ray-id{suffix}"), move |_| {
            Ok(Some(Value::Int(id)))
        })?;
        live.on_mut(&format!("has-ray-exception{suffix}"), move |args| {
            Ok(Some(Value::Bool(args != [Value::Int(id)])))
        })?;
        let out = b.clone();
        live.on_mut(&format!("set-ray-exception{suffix}"), move |args| {
            let [Value::Int(n), Value::Bool(ignore)] = args else {
                panic!("Invalid exception arguments")
            };
            out.borrow_mut().push((*n, *ignore));
            Ok(None)
        })?;
        let out = b.clone();
        live.on_mut(&format!("clear-ray-exceptions{suffix}"), move |_| {
            out.borrow_mut().push((id, false));
            Ok(None)
        })?;
    }
    for (key, down) in [("left", true), ("interact", true), ("interact", false)] {
        native.emit_action_changed(key.into(), down);
        live.emit_signal(
            "action-changed",
            &[Value::String(key.into()), Value::Bool(down)],
        )?;
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(*a.borrow(), [(2, true), (4, true), (2, false), (4, false)]);
    Ok(())
}

#[test]
fn prefab_copies_remap_each_probe_exception_to_the_new_sibling()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::RayCast3D;
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let probe = map.place("spawn", [8 * 16, 6 * 16])?;
    let front = map.place("front", [9 * 16, 6 * 16])?;
    let back = map.place("back", [11 * 16, 6 * 16])?;
    let mut ray = RayCast2D {
        x: 600,
        ..Default::default()
    };
    ray.filter.set_exception(front, true)?;
    let volume = RayCast3D {
        target: [6., 0., 0.],
        filter: ray.filter.clone(),
        ..Default::default()
    };
    map.set_components(
        probe,
        [
            ("RayCast2D".into(), Inspection::collect(&ray).stored),
            ("RayCast3D".into(), Inspection::collect(&volume).stored),
        ]
        .into(),
    )?;
    for id in [front, back] {
        map.set_components(
            id,
            [("Collider".into(), [("$version".into(), "2".into())].into())].into(),
        )?;
    }
    let prefab = map.capture_registered("Scanner".into(), &[probe, front, back], &profile)?;
    let instance = map.instantiate(prefab, [22 * 16, 15 * 16])?;
    let restored = WorldMap::from_scene(&map.to_scene()?)?;
    restored.validate_references(&profile)?;
    let mut session = profile.start(&restored, Default::default())?;
    session.step()?;
    for (id, ignore, expected) in [
        (probe, front, back),
        (instance[0], instance[1], instance[2]),
    ] {
        let e = session.entity(id).unwrap();
        let w = &session.runtime.app.world;
        let planar = w.get::<RayCast2D>(e).unwrap();
        let spatial = w.get::<RayCast3D>(e).unwrap();
        assert_eq!(planar.filter, spatial.filter);
        assert!(planar.filter.contains(ignore));
        assert_eq!(planar.filter.exceptions.len(), 1);
        assert_eq!(planar.result.unwrap().hit.target.id, expected);
        assert_eq!(spatial.result.unwrap().target.id, expected);
    }
    Ok(())
}
