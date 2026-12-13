use curve_probe_ui::CurveProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
fn interpret(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let path = format!("examples/beacon-relay/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &path, None)?;
    Ok(program.create(name)?)
}
fn probe() -> TestResult<(CurveProbe, Instance)> {
    Ok((
        CurveProbe::new(),
        interpret(
            include_str!("curve-probe.xr"),
            "curve-probe.xr",
            "CurveProbe",
        )?,
    ))
}
fn compare(a: &CurveProbe, p: &Instance) -> TestResult {
    for (name, expected) in [
        ("level", a.get_level().into()),
        ("mixed", a.get_mixed().into()),
        ("connected", a.get_connected().into()),
        ("layers", a.get_layers().into()),
        ("key", a.get_key().into()),
        ("valid", a.get_valid().into()),
        ("seconds", a.get_seconds().into()),
        ("order", a.get_order().into()),
        ("hits", a.get_hits().into()),
        ("ends", a.get_ends().into()),
        ("truncated", a.get_truncated().into()),
        ("flat", Value::Point2D(a.get_flat())),
        ("depth", Value::Point3D(a.get_depth())),
        ("size", Value::Vector3D(a.get_size())),
        ("turn", Value::Quaternion3D(a.get_turn())),
        ("shade", Value::Color(a.get_shade())),
    ] {
        assert_eq!(p.get(name)?, expected, "{name}");
    }
    assert_eq!(p.take_error(), None);
    Ok(())
}

#[test]
fn cubic_tangents_are_units_per_second_and_all_outputs_follow_the_same_sample() -> TestResult {
    let (mut a, p) = probe()?;
    for (t, key, expected) in [
        (0., 0, 0.),
        (1., 0, 1.5),
        (2., 1, 2.),
        (2.9, 1, 2.),
        (3., 2, 0.),
        (3.25, 2, 0.15625),
        (4.25, 3, 0.5),
        (6., 4, -1.),
    ] {
        assert!(a.invoke_seek(t));
        assert_eq!(p.invoke("seek", &[t.into()])?, Some(true.into()));
        compare(&a, &p)?;
        assert_eq!(a.get_level(), expected);
        assert_eq!(a.get_key(), key);
        assert!((a.get_mixed() - (4. + expected)).abs() < 1e-12);
        assert_eq!(a.get_layers(), 3);
        assert_eq!(a.get_depth().x, expected * 8.);
        assert_eq!(a.get_flat().x.0, a.get_depth().x);
        assert_eq!(a.get_size().z, 1. + expected * 6.);
        assert_eq!(a.get_hits(), 0);
    }
    Ok(())
}

#[test]
fn dynamic_invalid_inputs_and_muted_layers_recover_without_partial_results() -> TestResult {
    let (mut a, p) = probe()?;
    for n in [0., 3., -1., f64::NAN, f64::INFINITY, 2.] {
        a.set_middle(n);
        p.set("middle", n.into())?;
        assert_eq!(a.get_valid(), n == 2.);
        assert_eq!(a.get_level(), if n == 2. { 0. } else { -7. });
        compare(&a, &p)?;
    }
    a.set_slope(f64::NAN);
    p.set("slope", f64::NAN.into())?;
    assert!(!a.get_valid());
    compare(&a, &p)?;
    a.set_slope(0.);
    p.set("slope", 0.0.into())?;
    for gain in [1.5, -0.5, f64::NAN] {
        a.set_gain(gain);
        p.set("gain", gain.into())?;
        assert!(!a.get_connected());
        assert_eq!((a.get_mixed(), a.get_layers()), (2., 0));
        compare(&a, &p)?;
    }
    a.set_enabled_layer(false);
    p.set("enabled-layer", false.into())?;
    assert!(a.get_connected());
    assert_eq!((a.get_mixed(), a.get_layers()), (2., 2));
    compare(&a, &p)
}

#[test]
fn exact_ticks_reverse_cues_and_early_seek_during_delivery() -> TestResult {
    let (mut a, p) = probe()?;
    for (count, seconds, order, ends) in [
        (60, 1., "+a", 0),
        (60, 2., "+a+b+c", 0),
        (240, 6., "+a+b+c", 1),
        (1, 6., "+a+b+c", 1),
    ] {
        a.invoke_run_ticks(count);
        p.invoke("run-ticks", &[Value::Int(count)])?;
        compare(&a, &p)?;
        assert_eq!((a.get_seconds(), a.get_ends()), (seconds, ends));
        assert_eq!(a.get_order(), order);
    }
    a.set_speed(-1.);
    p.set("speed", (-1.0).into())?;
    a.invoke_advance(6.);
    p.invoke("advance", &[6.0.into()])?;
    compare(&a, &p)?;
    assert_eq!(a.get_order(), "+a+b+c-b-c-a");
    assert_eq!(a.get_ends(), 2);
    a.set_interrupt(true);
    p.set("interrupt", true.into())?;
    a.invoke_advance(-6.);
    p.invoke("advance", &[(-6.0).into()])?;
    compare(&a, &p)?;
    assert_eq!(a.get_seconds(), 0.25);
    assert_eq!(a.get_ends(), 2);
    assert_eq!(a.get_hits(), 7);
    a.set_interrupt(false);
    p.set("interrupt", false.into())?;
    a.set_looping(true);
    p.set("looping", true.into())?;
    a.invoke_advance(-600.);
    p.invoke("advance", &[(-600.0).into()])?;
    compare(&a, &p)?;
    assert!(a.get_truncated());
    assert_eq!(a.get_hits(), 135);
    Ok(())
}

#[test]
fn a_changed_trajectory_can_miss_a_gate_on_its_cue_frame() -> TestResult {
    let source = include_str!("sky-rings.xr");
    let changed = source.replacen("value: 1.1,", "value: 2.1,", 1);
    for (text, inside) in [(source, true), (changed.as_str(), false)] {
        let app = interpret(text, "sky-rings.xr", "SkyRings")?;
        app.invoke("advance", &[1.0.into()])?;
        assert_eq!(app.get("cues")?, Value::Int(1));
        assert_eq!(app.get("aligned")?, inside.into());
        app.invoke("collect", &[])?;
        assert_eq!(app.get("collected")?, Value::Int(i64::from(inside)));
    }
    Ok(())
}

#[test]
fn fixed_tick_reverse_completion_and_rate_changes_keep_endpoint_order() -> TestResult {
    let (mut app, live) = probe()?;
    app.invoke_seek(6.);
    live.invoke("seek", &[6.0.into()])?;
    app.set_speed(-1.);
    live.set("speed", (-1.0).into())?;
    for (steps, sec, expected, ends) in [
        (240, 2., "-b-c", 0),
        (60, 1., "-b-c-a", 0),
        (60, 0., "-b-c-a", 1),
    ] {
        app.invoke_run_ticks(steps);
        live.invoke("run-ticks", &[Value::Int(steps)])?;
        compare(&app, &live)?;
        assert_eq!(app.get_order(), expected);
        assert_eq!((app.get_seconds(), app.get_ends()), (sec, ends));
    }
    app.set_speed(0.);
    live.set("speed", 0.0.into())?;
    app.invoke_advance(30.);
    live.invoke("advance", &[30.0.into()])?;
    assert_eq!(app.get_seconds(), 0.);
    compare(&app, &live)
}
