use cover_relay_ui::CoverRelay;
use shadow_relay_ui::ShadowRelay;
use sight_probe_ui::SightProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value, Vector3D};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreter(
    source: &str,
    filename: &str,
    name: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn probe_instances() -> Result<(SightProbe, Instance), Box<dyn std::error::Error>> {
    let mut aot = SightProbe::new();
    let interpreted = interpreter(
        include_str!("sight-probe.xr"),
        "examples/relay-outpost/sight-probe.xr",
        "SightProbe",
    )?;
    aot.invoke_setup();
    interpreted.invoke("setup", &[])?;
    Ok((aot, interpreted))
}

#[test]
fn changing_sample_rows_recomputes_exposure_without_a_simulation_step() -> TestResult {
    let (mut native, live) = probe_instances()?;
    for (visible, hidden, expected) in [(1.0, 1.0, 0.5), (3.0, 1.0, 0.75), (0.0, 1.0, 0.0)] {
        native.invoke_set_sample_weights(visible, hidden);
        live.invoke("set-sample-weights", &[visible.into(), hidden.into()])?;
        assert_eq!(native.get_exposure(), expected);
        assert_eq!(live.get("exposure")?, expected.into());
        assert_eq!(native.get_sees_target(), expected > 0.0);
        assert_eq!(live.get("sees-target")?, (expected > 0.0).into());
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn low_cover_exposes_a_standing_courier_and_protects_a_crouching_one() -> TestResult {
    let live = interpreter(
        include_str!("cover-relay.xr"),
        "examples/relay-outpost/cover-relay.xr",
        "CoverRelay",
    )?;
    let mut native = CoverRelay::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let step = |native: &mut CoverRelay| -> TestResult {
        native.invoke_advance(0.125);
        live.invoke("advance", &[0.125.into()])?;
        for (name, expected) in [
            ("exposure", native.get_exposure().into()),
            ("center-occluded", native.get_center_occluded().into()),
            ("courier-position", native.get_courier_position().into()),
            ("caught", native.get_caught().into()),
            ("escaped", native.get_escaped().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(native.get_center_occluded());
    assert_eq!(native.get_exposure(), 0.4);
    assert_eq!(live.get("exposure")?, 0.4.into());
    step(&mut native)?;
    assert!(!native.get_caught());
    step(&mut native)?;
    assert!(native.get_caught());

    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(native.invoke_set_crouched(true));
    assert_eq!(
        live.invoke("set-crouched", &[true.into()])?,
        Some(true.into())
    );
    assert!(native.get_center_occluded());
    assert_eq!(native.get_exposure(), 0.0);
    assert_eq!(live.get("exposure")?, 0.0.into());
    native.invoke_cross();
    live.invoke("cross", &[])?;
    for _ in 0..24 {
        step(&mut native)?;
        assert_eq!(native.get_exposure(), 0.0);
        assert!(!native.get_caught());
        if native.get_escaped() {
            break;
        }
    }
    assert!(native.get_escaped());
    Ok(())
}

fn parity(probe: &SightProbe, interpreted: &Instance) -> TestResult {
    for (name, expected) in [
        ("in-cone", probe.get_in_cone().into()),
        ("sees-target", probe.get_sees_target().into()),
        ("occluder", probe.get_occluder().into()),
        ("state-code", probe.get_state_code().into()),
        ("tracking", probe.get_tracking().into()),
        ("has-last-seen", probe.get_has_last_seen().into()),
        ("last-seen", probe.get_last_seen().into()),
        ("event-position", probe.get_event_position().into()),
        ("acquisitions", probe.get_acquisitions().into()),
        ("losses", probe.get_losses().into()),
        (
            "committed-before-event",
            probe.get_committed_before_event().into(),
        ),
    ] {
        assert_eq!(interpreted.get(name)?, expected, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn sample(probe: &mut SightProbe, interpreted: &Instance, seconds: f64) -> TestResult {
    probe.invoke_advance(seconds);
    interpreted.invoke("advance", &[seconds.into()])?;
    parity(probe, interpreted)
}

fn occlude(probe: &mut SightProbe, interpreted: &Instance, active: bool) -> TestResult {
    probe.invoke_occlude(active);
    interpreted.invoke("occlude", &[active.into()])?;
    parity(probe, interpreted)
}

#[test]
fn sight_checks_the_full_cone_range_and_physics_filters() -> TestResult {
    let (mut probe, interpreted) = probe_instances()?;
    assert!(probe.get_sees_target());
    parity(&probe, &interpreted)?;

    for target in [
        Point3D::new(0.0, 1.0, -4.0),
        Point3D::new(0.0, 1.0, 8.0),
        Point3D::new(0.0, 4.0, 2.0),
    ] {
        probe.set_target(target);
        interpreted.set("target", target.into())?;
        parity(&probe, &interpreted)?;
        assert!(!probe.get_in_cone());
    }
    let edge = Point3D::new(4.0, 1.0, 0.0);
    probe.set_target(edge);
    interpreted.set("target", edge.into())?;
    probe.set_aperture(180.0);
    interpreted.set("aperture", Value::Float(180.0))?;
    parity(&probe, &interpreted)?;
    assert!(probe.get_in_cone());
    probe.set_aperture(70.0);
    interpreted.set("aperture", Value::Float(70.0))?;
    let target = Point3D::new(0.0, 1.0, 4.0);
    probe.set_target(target);
    interpreted.set("target", target.into())?;
    probe.set_ignore_self(false);
    interpreted.set("ignore-self", Value::Bool(false))?;
    parity(&probe, &interpreted)?;
    assert!(probe.get_in_cone() && !probe.get_sees_target() && probe.get_occluder() > 0);
    probe.set_ignore_self(true);
    interpreted.set("ignore-self", Value::Bool(true))?;
    probe.set_recognize_target(false);
    interpreted.set("recognize-target", Value::Bool(false))?;
    parity(&probe, &interpreted)?;
    assert!(probe.get_occluder() > 0 && !probe.get_sees_target());
    probe.set_recognize_target(true);
    interpreted.set("recognize-target", Value::Bool(true))?;
    assert!(probe.get_sees_target());

    occlude(&mut probe, &interpreted, true)?;
    assert!(probe.get_occluder() > 0 && !probe.get_sees_target());
    probe.set_mask(1);
    interpreted.set("mask", Value::Int(1))?;
    parity(&probe, &interpreted)?;
    assert!(probe.get_sees_target());
    probe.set_direction(Vector3D::default());
    interpreted.set("direction", Vector3D::default().into())?;
    parity(&probe, &interpreted)?;
    assert!(!probe.get_in_cone());
    Ok(())
}

#[test]
fn acquisition_and_loss_wait_for_sustained_samples_and_keep_the_last_visible_position() -> TestResult
{
    let (mut probe, interpreted) = probe_instances()?;
    sample(&mut probe, &interpreted, 0.2)?;
    assert_eq!(probe.get_state_code(), 1);
    occlude(&mut probe, &interpreted, true)?;
    sample(&mut probe, &interpreted, 0.1)?;
    assert_eq!(probe.get_state_code(), 0);
    occlude(&mut probe, &interpreted, false)?;
    sample(&mut probe, &interpreted, 0.12)?;
    assert_eq!(probe.get_acquisitions(), 0);
    sample(&mut probe, &interpreted, 0.19)?;
    assert_eq!((probe.get_acquisitions(), probe.get_state_code()), (1, 2));
    let last_seen = probe.get_last_seen();
    assert_eq!(last_seen, Point3D::new(0.0, 1.0, 4.0));
    assert_eq!(probe.get_event_position(), last_seen);

    occlude(&mut probe, &interpreted, true)?;
    sample(&mut probe, &interpreted, 0.22)?;
    assert_eq!(probe.get_state_code(), 3);
    occlude(&mut probe, &interpreted, false)?;
    sample(&mut probe, &interpreted, 0.1)?;
    assert_eq!((probe.get_acquisitions(), probe.get_losses()), (1, 0));

    occlude(&mut probe, &interpreted, true)?;
    let obscured_position = Point3D::new(0.25, 1.0, 4.0);
    probe.set_target(obscured_position);
    interpreted.set("target", obscured_position.into())?;
    sample(&mut probe, &interpreted, 0.19)?;
    sample(&mut probe, &interpreted, f64::NAN)?;
    assert_eq!(probe.get_state_code(), 3);
    sample(&mut probe, &interpreted, 0.22)?;
    assert_eq!((probe.get_state_code(), probe.get_losses()), (0, 1));
    assert_eq!(probe.get_last_seen(), last_seen);
    assert_eq!(probe.get_event_position(), last_seen);
    sample(&mut probe, &interpreted, 1.0)?;
    assert_eq!(probe.get_losses(), 1);
    assert!(probe.get_committed_before_event());

    probe.set_enabled(false);
    interpreted.set("enabled", Value::Bool(false))?;
    sample(&mut probe, &interpreted, 0.1)?;
    assert!(!probe.get_has_last_seen());
    Ok(())
}

#[test]
fn the_open_route_is_detected_and_the_obstructed_route_delivers_on_both_backends() -> TestResult {
    let mut aot = ShadowRelay::new();
    let interpreted = interpreter(
        include_str!("shadow-relay.xr"),
        "examples/relay-outpost/shadow-relay.xr",
        "ShadowRelay",
    )?;
    for covered in [false, true] {
        aot.invoke_dispatch(covered);
        interpreted.invoke("dispatch", &[covered.into()])?;
        let mut passed_occluder = false;
        for _ in 0..300 {
            aot.invoke_advance(1.0 / 60.0);
            interpreted.invoke("advance", &[(1.0 / 60.0).into()])?;
            for (name, expected) in [
                ("courier-position", aot.get_courier_position().into()),
                ("last-seen", aot.get_last_seen().into()),
                ("exposed", aot.get_exposed().into()),
                ("occluded", aot.get_occluded().into()),
                ("caught", aot.get_caught().into()),
                ("delivered", aot.get_delivered().into()),
            ] {
                assert_eq!(interpreted.get(name)?, expected, "{name}");
            }
            assert_eq!(interpreted.take_error(), None);
            passed_occluder |= aot.get_occluded();
            if !aot.get_running() {
                break;
            }
        }
        assert_eq!(aot.get_caught(), !covered);
        assert_eq!(aot.get_delivered(), covered);
        assert_eq!(aot.get_acquisitions(), i64::from(!covered));
        assert_eq!(passed_occluder, covered);
    }
    Ok(())
}
