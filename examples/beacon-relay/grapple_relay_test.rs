use grapple_relay_ui::{GrapplePlanarProbe, GrappleRelay};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn load(component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("grapple-relay.xr"),
        "examples/beacon-relay/grapple-relay.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn equal(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn advance(spatial: &mut GrappleRelay, live: &Instance, count: usize) -> TestResult {
    for _ in 0..count {
        let dt = 1.0 / 60.0;
        spatial.invoke_advance(dt);
        live.invoke("advance", &[dt.into()])?;
        equal(
            live,
            &[
                ("active", spatial.get_active().into()),
                ("cargo-position", spatial.get_cargo_position().into()),
                ("cargo-velocity", spatial.get_cargo_velocity().into()),
                ("hook-position", spatial.get_hook_position().into()),
                ("tip", spatial.get_tip().into()),
                ("span", spatial.get_span().into()),
                ("rope-length", spatial.get_rope_length().into()),
                ("attachment-count", spatial.get_attachment_count().into()),
                ("release-count", spatial.get_release_count().into()),
            ],
        )?;
    }
    Ok(())
}

#[test]
fn a_blocker_stops_the_hook_and_the_moving_gantry_transports_the_load() -> TestResult {
    let live = load("GrappleRelay")?;
    let mut native = GrappleRelay::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    native.invoke_reset();
    live.invoke("reset", &[])?;
    native.invoke_toggle_blocker();
    live.invoke("toggle-blocker", &[])?;
    assert!(!native.invoke_fire());
    assert_eq!(live.invoke("fire", &[])?, Some(false.into()));
    assert_eq!(native.get_attachment_count(), 0);
    native.invoke_toggle_blocker();
    live.invoke("toggle-blocker", &[])?;
    assert!(native.invoke_fire());
    assert_eq!(live.invoke("fire", &[])?, Some(true.into()));
    assert!(!native.invoke_fire());
    assert_eq!(live.invoke("fire", &[])?, Some(false.into()));
    assert_eq!(native.get_attachment_count(), 1);
    assert!(native.get_rope_length() > 2.7);

    native.invoke_set_reel(1);
    live.invoke("set-reel", &[1_i64.into()])?;
    advance(&mut native, &live, 115)?;
    assert_eq!(native.get_rope_length(), 0.82);
    assert!(native.get_cargo_position().y > 2.0);
    assert!(native.get_span() < 0.88);
    let tip = native.get_tip();
    native.invoke_move_gantry();
    live.invoke("move-gantry", &[])?;
    advance(&mut native, &live, 140)?;
    assert!(native.get_tip().x > tip.x + 2.8);
    assert!((native.get_tip().x - native.get_hook_position().x).abs() < 0.01);
    assert!(native.get_cargo_position().x > 0.65);

    native.invoke_set_reel(-1);
    live.invoke("set-reel", &[(-1_i64).into()])?;
    advance(&mut native, &live, 16)?;
    assert!(native.get_rope_length() > 1.2);
    let release_position = native.get_cargo_position();
    let velocity = native.get_cargo_velocity();
    assert!(native.invoke_release());
    assert_eq!(live.invoke("release", &[])?, Some(true.into()));
    assert_eq!(native.get_cargo_velocity(), velocity);
    assert!(!native.invoke_release());
    assert_eq!(live.invoke("release", &[])?, Some(false.into()));
    advance(&mut native, &live, 45)?;
    assert!(!native.get_active());
    assert_eq!(native.get_release_count(), 1);
    assert!(native.get_cargo_position().y < release_position.y - 0.7);
    Ok(())
}

fn planar(native: &GrapplePlanarProbe, live: &Instance) -> TestResult {
    equal(
        live,
        &[
            ("active", native.get_active().into()),
            ("result", native.get_result().into()),
            ("ended", native.get_ended().into()),
            ("length", native.get_length().into()),
            ("span", native.get_span().into()),
            ("tip", native.get_tip().into()),
            ("line-start", native.get_line_start().into()),
        ],
    )
}

#[test]
fn planar_reeling_is_once_per_step_and_losing_an_anchor_is_reported_once() -> TestResult {
    let live = load("GrapplePlanarProbe")?;
    let mut native = GrapplePlanarProbe::new();
    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(native.invoke_fire());
    assert_eq!(live.invoke("fire", &[])?, Some(true.into()));
    let initial_length = native.get_length().0;
    assert!((initial_length - 179.0).abs() < 0.01);
    for _ in 0..2 {
        assert!(native.invoke_drive(1.0));
        assert_eq!(live.invoke("drive", &[1.0.into()])?, Some(true.into()));
        assert!((native.get_length().0 - (initial_length - 3.0)).abs() < 1e-8);
        planar(&native, &live)?;
    }
    native.invoke_step();
    live.invoke("step", &[])?;
    assert!(native.invoke_drive(-1.0));
    assert_eq!(live.invoke("drive", &[(-1.0).into()])?, Some(true.into()));
    assert!((native.get_length().0 - initial_length).abs() < 1e-8);
    native.invoke_remove_anchor();
    live.invoke("remove-anchor", &[])?;
    assert!(!native.get_active());
    for _ in 0..2 {
        assert!(!native.invoke_drive(0.0));
        assert_eq!(live.invoke("drive", &[0.0.into()])?, Some(false.into()));
        assert_eq!((native.get_result(), native.get_ended()), (2, 1));
        planar(&native, &live)?;
    }
    Ok(())
}

#[test]
fn disabled_and_broken_ropes_clear_the_session_and_notify_once() -> TestResult {
    let live = load("GrapplePlanarProbe")?;
    let mut native = GrapplePlanarProbe::new();
    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(native.invoke_fire());
    live.invoke("fire", &[])?;
    native.set_enabled(false);
    live.set("enabled", false.into())?;
    assert!(!native.invoke_drive(0.0));
    live.invoke("drive", &[0.0.into()])?;
    assert_eq!((native.get_result(), native.get_ended()), (4, 1));
    assert!(!native.invoke_release());
    planar(&native, &live)?;

    native.set_enabled(true);
    live.set("enabled", true.into())?;
    native.set_break_impulse(0.002);
    live.set("break-impulse", 0.002.into())?;
    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert!(native.invoke_fire());
    live.invoke("fire", &[])?;
    for _ in 0..8 {
        native.invoke_step();
        live.invoke("step", &[])?;
        let active = native.invoke_drive(0.0);
        assert_eq!(live.invoke("drive", &[0.0.into()])?, Some(active.into()));
        planar(&native, &live)?;
        if !active {
            break;
        }
    }
    assert_eq!(
        (native.get_active(), native.get_result(), native.get_ended()),
        (false, 3, 1)
    );
    Ok(())
}
