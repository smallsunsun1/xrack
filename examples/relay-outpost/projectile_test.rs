use orb_courier_ui::OrbCourier;
use projectile_probe_ui::ProjectileProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, name: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/relay-outpost/{name}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn probe() -> TestResult<(ProjectileProbe, Instance)> {
    Ok((
        ProjectileProbe::new(),
        interpret(
            include_str!("projectile-probe.xr"),
            "projectile-probe.xr",
            "ProjectileProbe",
        )?,
    ))
}

fn compare(instance: &Instance, expected: &[(&str, Value)]) -> TestResult {
    for (name, value) in expected {
        assert_eq!(instance.get(name)?, *value, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

fn start(
    native: &mut ProjectileProbe,
    interpreted: &Instance,
    origin: Point3D,
    velocity: Vector3D,
    expected: bool,
) -> TestResult {
    assert_eq!(native.invoke_start(origin, velocity), expected);
    assert_eq!(
        interpreted.invoke("start", &[origin.into(), velocity.into()])?,
        Some(Value::Bool(expected))
    );
    Ok(())
}

fn tick(native: &mut ProjectileProbe, interpreted: &Instance, dt: f64) -> TestResult {
    native.invoke_tick(dt);
    interpreted.invoke("tick", &[dt.into()])?;
    compare(
        interpreted,
        &[
            ("center", native.get_center().into()),
            ("velocity", native.get_velocity().into()),
            ("age", native.get_age().into()),
            ("hit", Value::PhysicsHit3D(native.get_hit())),
            ("impact-count", native.get_impact_count().into()),
            ("expired-count", native.get_expired_count().into()),
            ("committed", native.get_committed().into()),
            ("flying", native.get_flying().into()),
            ("expired", native.get_expired().into()),
            ("relaunched", native.get_relaunched().into()),
        ],
    )
}

#[test]
fn a_swept_orb_hits_a_thin_off_axis_wall_and_respects_query_filters() -> TestResult {
    let (mut native, interpreted) = probe()?;
    native.invoke_setup();
    interpreted.invoke("setup", &[])?;
    let origin = Point3D::default();
    let speed = Vector3D::new(40.0, 0.0, 0.0);
    start(&mut native, &interpreted, origin, speed, true)?;
    start(&mut native, &interpreted, origin, speed, false)?;
    tick(&mut native, &interpreted, 0.25)?;
    let hit = native.get_hit();
    assert_eq!(hit.body, native.get_wall());
    assert!(!hit.sensor);
    assert!(native.get_center().x < hit.position.x);
    assert!((3.7..3.98).contains(&native.get_center().x), "{hit:?}");
    assert!(native.get_age() < 0.1 && native.get_committed());
    tick(&mut native, &interpreted, 0.25)?;
    assert_eq!(native.get_impact_count(), 1);

    native.set_detect_sensors(true);
    interpreted.set("detect-sensors", true.into())?;
    start(&mut native, &interpreted, origin, speed, true)?;
    tick(&mut native, &interpreted, 0.25)?;
    assert_eq!(native.get_hit().body, native.get_sensor());
    assert!(native.get_hit().sensor);

    native.set_mask(2);
    interpreted.set("mask", 2_i64.into())?;
    start(&mut native, &interpreted, origin, speed, true)?;
    tick(&mut native, &interpreted, 0.25)?;
    assert_eq!(native.get_hit().body, native.get_wall());

    native.set_ignored(native.get_wall());
    interpreted.set("ignored", native.get_wall().into())?;
    start(&mut native, &interpreted, origin, speed, true)?;
    tick(&mut native, &interpreted, 0.25)?;
    assert!(native.get_flying());
    assert_eq!(native.get_center(), Point3D::new(10.0, 0.0, 0.0));
    assert_eq!(native.get_hit().body, 0);
    assert_eq!(native.get_impact_count(), 3);

    native.invoke_clear();
    interpreted.invoke("clear", &[])?;
    native.set_ignored(0);
    interpreted.set("ignored", 0_i64.into())?;
    native.set_relaunch_on_impact(true);
    interpreted.set("relaunch-on-impact", true.into())?;
    start(&mut native, &interpreted, origin, speed, true)?;
    tick(&mut native, &interpreted, 0.25)?;
    assert!(native.get_relaunched() && native.get_flying());
    assert_eq!(native.get_center(), Point3D::new(-1.0, 2.0, 0.0));
    assert_eq!(native.get_hit().body, 0);
    assert_eq!(native.get_age(), 0.0);
    tick(&mut native, &interpreted, 0.25)?;
    assert_eq!(native.get_center(), Point3D::new(-1.5, 2.0, 0.0));
    assert_eq!(native.get_impact_count(), 4);
    Ok(())
}

#[test]
fn lifetime_clips_the_last_step_and_stationary_overlaps_are_reported() -> TestResult {
    let (mut native, interpreted) = probe()?;
    let origin = Point3D::default();
    let speed = Vector3D::new(4.0, 8.0, 0.0);
    native.set_projectile_radius(0.0);
    interpreted.set("projectile-radius", 0.0.into())?;
    start(&mut native, &interpreted, origin, speed, false)?;
    native.set_projectile_radius(0.2);
    interpreted.set("projectile-radius", 0.2.into())?;
    start(
        &mut native,
        &interpreted,
        origin,
        Vector3D::new(f64::NAN, 0.0, 0.0),
        false,
    )?;
    let gravity = Vector3D::new(0.0, -8.0, 0.0);
    native.set_gravity(gravity);
    interpreted.set("gravity", gravity.into())?;
    start(&mut native, &interpreted, origin, speed, true)?;
    native.set_lifetime(2.0);
    interpreted.set("lifetime", 2.0.into())?;
    tick(&mut native, &interpreted, f64::INFINITY)?;
    tick(&mut native, &interpreted, -0.25)?;
    assert_eq!(native.get_age(), 0.0);
    tick(&mut native, &interpreted, 0.75)?;
    assert_eq!(native.get_center(), Point3D::new(3.0, 3.75, 0.0));
    tick(&mut native, &interpreted, 0.75)?;
    assert_eq!(native.get_center(), Point3D::new(4.0, 4.0, 0.0));
    assert_eq!(native.get_age(), 1.0);
    assert!(native.get_expired() && native.get_committed());
    tick(&mut native, &interpreted, 0.25)?;
    assert_eq!(native.get_expired_count(), 1);

    native.invoke_clear();
    interpreted.invoke("clear", &[])?;
    native.invoke_setup();
    interpreted.invoke("setup", &[])?;
    native.set_gravity(Vector3D::default());
    interpreted.set("gravity", Vector3D::default().into())?;
    let inside_wall = Point3D::new(4.0, 0.0, 0.22);
    start(
        &mut native,
        &interpreted,
        inside_wall,
        Vector3D::default(),
        true,
    )?;
    tick(&mut native, &interpreted, 0.05)?;
    assert_eq!(native.get_center(), inside_wall);
    assert_eq!(native.get_hit().body, native.get_wall());
    assert_eq!(native.get_age(), 0.0);
    assert_eq!(native.get_impact_count(), 1);
    Ok(())
}

#[test]
fn two_arcing_hits_can_drain_the_receiver_shield_and_complete_delivery() -> TestResult {
    let mut native = OrbCourier::new();
    let interpreted = interpret(
        include_str!("orb-courier.xr"),
        "orb-courier.xr",
        "OrbCourier",
    )?;
    native.set_realtime(false);
    interpreted.set("realtime", false.into())?;
    for shot in 0..3 {
        if shot == 1 {
            native.invoke_switch_path();
            interpreted.invoke("switch-path", &[])?;
        }
        native.invoke_launch();
        interpreted.invoke("launch", &[])?;
        for _ in 0..105 {
            native.invoke_advance(1.0 / 60.0);
            interpreted.invoke("advance", &[(1.0 / 60.0).into()])?;
            compare(
                &interpreted,
                &[
                    ("impacts", native.get_impacts().into()),
                    ("orb-position", native.get_orb_position().into()),
                    ("impact", Value::PhysicsHit3D(native.get_impact())),
                    ("in-flight", native.get_in_flight().into()),
                    ("delivered", native.get_delivered().into()),
                    ("stopped", native.get_stopped().into()),
                    ("receiver-shield", native.get_receiver_shield().into()),
                ],
            )?;
        }
        assert_eq!(native.get_delivered(), shot == 2);
        assert_eq!(native.get_stopped(), shot == 0);
        assert_eq!(native.get_impact().sensor, shot > 0);
        assert_eq!(native.get_receiver_shield(), if shot == 0 { 1 } else { 0 });
        assert!(!native.get_in_flight());
    }
    assert_eq!(native.get_impacts(), 3);
    native.invoke_launch();
    interpreted.invoke("launch", &[])?;
    assert!(!native.get_in_flight());
    native.invoke_reset();
    interpreted.invoke("reset", &[])?;
    assert_eq!(native.get_receiver_shield(), 1);
    assert!(!native.get_delivered());
    compare(
        &interpreted,
        &[
            ("in-flight", native.get_in_flight().into()),
            ("receiver-shield", native.get_receiver_shield().into()),
            ("delivered", native.get_delivered().into()),
        ],
    )?;
    Ok(())
}
