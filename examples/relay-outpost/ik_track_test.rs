use crane_loop_ui::CraneLoop;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret() -> TestResult<Instance> {
    let path = "examples/relay-outpost/crane-loop.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("crane-loop.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    Ok(program.create("CraneLoop")?)
}

fn distance(a: Point3D, b: Point3D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z)
}

fn compare(app: &CraneLoop, live: &Instance) -> TestResult {
    for (name, value) in [
        ("seconds", app.get_seconds().into()),
        ("segment", app.get_segment().into()),
        ("tip-2d", Value::Point2D(app.get_tip_2d())),
        ("tip-3d", Value::Point3D(app.get_tip_3d())),
        ("rig-tip", Value::Point3D(app.get_rig_tip())),
        ("elbow", Value::Point3D(app.get_elbow())),
        ("marks", app.get_marks().into()),
        ("last-event", app.get_last_event().into()),
        ("planar-marks", app.get_planar_marks().into()),
        ("overflow", app.get_overflow().into()),
        ("valid", app.get_valid().into()),
        ("reached", app.get_reached().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert!(app.get_valid() && app.get_reached());
    assert!((distance(app.get_elbow(), Point3D::new(0., 0., 0.)) - 1.25).abs() < 1e-5);
    assert!((distance(app.get_elbow(), app.get_tip_3d()) - 1.05).abs() < 1e-5);
    assert!(distance(app.get_tip_3d(), app.get_rig_tip()) < 1e-5);
    let tip = app.get_tip_2d();
    assert!(((tip.x.0 - 175.) / 65. - app.get_tip_3d().x).abs() < 1e-5);
    assert!(((160. - tip.y.0) / 65. - app.get_tip_3d().y).abs() < 1e-5);
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn keys_sample_both_solvers_and_the_gl_tf_hierarchy_without_delivering_events() -> TestResult {
    let mut app = CraneLoop::new();
    let live = interpret()?;
    for (time, index, x) in [
        (-2., 0, 0.6),
        (0.25, 0, 0.7875),
        (1., 1, 1.8),
        (1.25, 1, 1.8),
        (1.75, 2, 0.9),
        (2.0, 3, 0.),
        (3.0, 4, -1.8),
        (4.5, 5, 0.6),
        (f64::NAN, 5, 0.6),
    ] {
        app.invoke_seek(time);
        live.invoke("seek", &[time.into()])?;
        compare(&app, &live)?;
        assert_eq!(app.get_segment(), index);
        assert!((app.get_tip_3d().x - x).abs() < 1e-6);
        assert_eq!(app.get_marks(), 0);
        assert_eq!(app.get_planar_marks(), 0);
    }
    Ok(())
}

#[test]
fn markers_follow_travel_across_wrap_reverse_and_overflow() -> TestResult {
    let mut app = CraneLoop::new();
    let live = interpret()?;
    for (delta, time, count, last) in [
        (1., 1., 1, "grab"),
        (0.2, 1.2, 1, "grab"),
        (-0.2, 1., 2, "back grab"),
        (-2., 3., 3, "back drop"),
        (5., 0., 6, "drop"),
        // The batch stops at event 128, the second event of lap 43.
        (400., 0., 134, "lift"),
    ] {
        app.invoke_advance(delta);
        live.invoke("advance", &[delta.into()])?;
        compare(&app, &live)?;
        assert!((app.get_seconds() - time).abs() < 1e-6);
        assert_eq!(app.get_marks(), count);
        assert_eq!(app.get_planar_marks(), count);
        assert_eq!(app.get_last_event(), last);
        assert_eq!(app.get_overflow(), delta == 400.);
    }
    app.set_looping(false);
    live.set("looping", false.into())?;
    app.invoke_advance(20.);
    live.invoke("advance", &[20.0.into()])?;
    compare(&app, &live)?;
    assert_eq!(app.get_seconds(), 4.);
    assert_eq!(app.get_marks(), 137);
    assert!(!app.get_overflow());
    Ok(())
}

#[test]
fn invalid_dynamic_input_recovers_and_seek_inside_a_marker_cancels_the_batch() -> TestResult {
    let path = "examples/relay-outpost/ik-track-probe.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("ik-track-probe.xr"),
        path,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("IKTrackProbe")?;
    let mut native = ik_track_probe_ui::IKTrackProbe::new();
    for time in [0., -1., 2., 3., f64::NAN, f64::INFINITY] {
        native.set_second(time);
        live.set("second", time.into())?;
        assert!(!native.get_valid() && !native.get_solved());
        assert_eq!(native.get_key_index(), -1);
        assert_eq!(live.get("valid")?, false.into());
        assert_eq!(live.get("solved")?, false.into());
        assert_eq!(live.get("key-index")?, Value::Int(-1));
        assert!(!native.invoke_step());
        assert_eq!(live.invoke("step", &[])?, Some(false.into()));
    }
    native.set_second(1.);
    live.set("second", Value::Float(1.))?;
    native.set_coordinate(f64::NAN);
    live.set("coordinate", f64::NAN.into())?;
    assert!(!native.get_valid());
    assert_eq!(live.get("valid")?, false.into());
    native.set_coordinate(5.);
    live.set("coordinate", Value::Float(5.))?;
    native.set_redirect(true);
    live.set("redirect", true.into())?;
    assert!(native.get_valid() && native.get_solved());
    assert_eq!(live.get("valid")?, true.into());
    assert!(native.invoke_step());
    assert_eq!(live.invoke("step", &[])?, Some(true.into()));
    assert_eq!(native.get_order(), "open");
    assert_eq!(native.get_time(), 0.25);
    assert_eq!(live.get("time")?, Value::Float(0.25));
    assert_eq!(live.get("order")?, Value::String("open".into()));
    native.set_redirect(false);
    live.set("redirect", false.into())?;
    assert!(native.invoke_step());
    assert_eq!(live.invoke("step", &[])?, Some(true.into()));
    assert_eq!(native.get_order(), "openopenclose");
    assert_eq!(live.get("order")?, Value::String("openopenclose".into()));
    Ok(())
}

#[test]
fn recursive_advance_from_a_marker_is_rejected_at_compile_time() -> TestResult {
    let recursive =
        include_str!("ik-track-probe.xr").replace("track.seek(0.25);", "track.advance(0.25);");
    let error = xrack_compiler::prepare_preview(
        &recursive,
        "examples/relay-outpost/ik-track-probe.xr",
        Default::default(),
    )
    .err()
    .ok_or("expected a callback cycle")?
    .to_string();
    assert!(
        error.contains("cyclic property binding or callback call"),
        "{error}"
    );
    Ok(())
}
