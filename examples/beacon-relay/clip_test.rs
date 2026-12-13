use clip_probe_ui::ClipProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn probe() -> TestResult<(ClipProbe, Instance)> {
    let path = "examples/beacon-relay/clip-probe.xr";
    let module =
        xrack_compiler::prepare_preview(include_str!("clip-probe.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&module.module, path, None)?;
    Ok((ClipProbe::new(), program.create("ClipProbe")?))
}
fn compare(a: &ClipProbe, p: &Instance) -> TestResult {
    for (name, value) in [
        ("valid", a.get_valid().into()),
        ("error-index", a.get_error_index().into()),
        ("too-many", a.get_too_many().into()),
        ("index", a.get_index().into()),
        ("next", a.get_next().into()),
        ("time", a.get_time().into()),
        ("local", a.get_local().into()),
        ("next-time", a.get_next_time().into()),
        ("mix", a.get_mix().into()),
        ("duration", a.get_duration().into()),
        ("glow", a.get_glow().into()),
        ("level", a.get_level().into()),
        ("count", a.get_count().into()),
        ("log", a.get_log().into()),
        ("ends", a.get_ends().into()),
        ("overflow", a.get_overflow().into()),
    ] {
        assert_eq!(p.get(name)?, value, "{name}");
    }
    assert_eq!(p.take_error(), None);
    Ok(())
}

#[test]
fn trims_two_crossfades_and_reverse_instances_share_a_library() -> TestResult {
    let (mut a, p) = probe()?;
    assert!(a.get_valid());
    assert_eq!(a.get_duration(), 4.5);
    for (at, index, next, local, other, w) in [
        (-1., 0, -1, 0., 0., 0.),
        (1., 0, -1, 1., 0., 0.),
        (1.5, 0, 1, 1.5, 0.25, 0.),
        (1.625, 0, 1, 1.625, 0.375, 0.15625),
        (1.75, 0, 1, 1.75, 0.5, 0.5),
        (2., 1, -1, 0.75, 0., 0.),
        (2.75, 1, 2, 1.5, 1.75, 0.5),
        (3., 2, -1, 1.5, 0., 0.),
        (3.5, 2, -1, 1., 0., 0.),
        (15., 2, -1, 0., 0., 0.),
    ] {
        assert!(a.invoke_seek(at));
        assert_eq!(p.invoke("seek", &[Value::Float(at)])?, Some(true.into()));
        compare(&a, &p)?;
        assert_eq!(
            (
                a.get_index(),
                a.get_next(),
                a.get_local(),
                a.get_next_time(),
                a.get_mix()
            ),
            (index, next, local, other, w)
        );
        if at == 1.75 {
            assert!((a.get_glow() - 0.45).abs() < 1e-9);
        }
        if at == 1. || at == 3.5 {
            assert_eq!(a.get_level(), 1.2);
        }
        assert_eq!(a.get_count(), 0);
    }
    Ok(())
}

#[test]
fn cues_are_mapped_from_source_time_and_follow_direction_and_seek() -> TestResult {
    let (mut a, p) = probe()?;
    let forward = "+0/Vault/jump+1/Spin/turn-2/Vault/jump";
    for seconds in [6., -6.] {
        assert!(a.invoke_advance(seconds));
        assert_eq!(p.invoke("advance", &[seconds.into()])?, Some(true.into()));
        compare(&a, &p)?;
        if seconds > 0. {
            assert_eq!(a.get_log(), forward);
        }
    }
    assert_eq!(
        a.get_log(),
        format!("{forward}+2/Vault/jump-1/Spin/turn-0/Vault/jump")
    );
    assert_eq!(a.get_ends(), 2);
    a.set_interrupt(true);
    p.set("interrupt", true.into())?;
    a.invoke_advance(9.);
    p.invoke("advance", &[9.0.into()])?;
    compare(&a, &p)?;
    assert_eq!((a.get_time(), a.get_count(), a.get_ends()), (0.25, 7, 2));
    a.set_interrupt(false);
    p.set("interrupt", false.into())?;
    a.set_looping(true);
    p.set("looping", true.into())?;
    a.invoke_advance(450.);
    p.invoke("advance", &[450.0.into()])?;
    assert_eq!(a.get_count(), 135);
    assert!(a.get_overflow());
    compare(&a, &p)
}

#[test]
fn invalid_edits_disable_sampling_then_recover_and_retime_cues() -> TestResult {
    let (mut a, p) = probe()?;
    for speed in [0., -1., f64::NAN, 2.] {
        a.set_speed(speed);
        p.set("speed", speed.into())?;
        assert!(!a.get_valid());
        assert_eq!(a.get_too_many(), speed == 2.);
        assert_eq!(a.get_error_index(), if speed == 2. { 2 } else { 1 });
        assert!(!a.invoke_advance(1.));
        assert_eq!(p.invoke("advance", &[1.0.into()])?, Some(false.into()));
        compare(&a, &p)?;
    }
    a.set_outgoing(0.25);
    p.set("outgoing", 0.25.into())?;
    assert!(a.get_valid());
    assert_eq!(a.get_duration(), 4.);
    a.invoke_advance(1.875);
    p.invoke("advance", &[1.875.into()])?;
    assert_eq!(a.get_count(), 2);
    compare(&a, &p)?;
    for t in [0.25, 3., f64::INFINITY] {
        a.set_trim(t);
        p.set("trim", t.into())?;
        assert!(!a.get_valid());
        assert_eq!(a.get_error_index(), 1);
        compare(&a, &p)?;
    }
    a.set_trim(1.75);
    p.set("trim", 1.75.into())?;
    a.set_source("absent".into());
    p.set("source", Value::String("absent".into()))?;
    assert!(!a.get_valid());
    compare(&a, &p)?;
    a.set_source("Spin".into());
    p.set("source", Value::String("Spin".into()))?;
    assert!(a.get_valid());
    compare(&a, &p)
}

#[test]
fn a_bad_library_or_rate_cannot_run_and_valid_bindings_recover() -> TestResult {
    let (mut app, live) = probe()?;
    app.set_duplicate(true);
    live.set("duplicate", true.into())?;
    compare(&app, &live)?;
    assert!(app.get_ambiguous());
    assert_eq!(live.get("ambiguous")?, true.into());
    assert_eq!((app.get_error_index(), app.get_index()), (1, -1));
    assert_eq!(app.get_glow(), 0.1);
    assert!(!app.invoke_seek(1.));
    assert_eq!(live.invoke("seek", &[1.0.into()])?, Some(false.into()));
    app.set_duplicate(false);
    live.set("duplicate", false.into())?;
    app.set_rate(f64::NAN);
    live.set("rate", f64::NAN.into())?;
    assert!(app.get_invalid_rate());
    assert_eq!(live.get("invalid-rate")?, true.into());
    compare(&app, &live)?;
    app.set_rate(2.);
    live.set("rate", 2.0.into())?;
    assert!(app.invoke_advance(0.5));
    assert_eq!(live.invoke("advance", &[0.5.into()])?, Some(true.into()));
    compare(&app, &live)?;
    assert_eq!(app.get_log(), "+0/Vault/jump");
    Ok(())
}
