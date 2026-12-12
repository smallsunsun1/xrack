use character_gait_relay_ui::CharacterGaitRelay;
use std::time::Duration;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{EventResult, KeyEvent};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn components() -> TestResult<(CharacterGaitRelay, Instance)> {
    let path = "examples/relay-outpost/character-gait-relay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("character-gait-relay.xr"),
        path,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("CharacterGaitRelay")?;
    let mut aot = CharacterGaitRelay::new();
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    Ok((aot, live))
}

fn observe(aot: &mut CharacterGaitRelay, live: &Instance, axis: f64, jump: bool) -> TestResult {
    assert!(aot.invoke_tick(axis, jump));
    assert_eq!(
        live.invoke("tick", &[axis.into(), jump.into()])?,
        Some(true.into())
    );
    for (name, value) in [
        ("flat-grounded", aot.get_flat_grounded().into()),
        ("depth-grounded", aot.get_depth_grounded().into()),
        ("flat-walking", aot.get_flat_walking().into()),
        ("depth-walking", aot.get_depth_walking().into()),
        ("flat-x", aot.get_flat_x().into()),
        ("depth-x", aot.get_depth_x().into()),
        ("flat-height", aot.get_flat_height().into()),
        ("depth-height", aot.get_depth_height().into()),
        ("flat-phase", aot.get_flat_phase().into()),
        ("depth-phase", aot.get_depth_phase().into()),
        ("flat-state", aot.get_flat_state().into()),
        ("depth-state", aot.get_depth_state().into()),
        ("flat-left-support", aot.get_flat_left_support().into()),
        ("flat-right-support", aot.get_flat_right_support().into()),
        ("depth-left-support", aot.get_depth_left_support().into()),
        ("depth-right-support", aot.get_depth_right_support().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn solved_movement_advances_gait_and_a_blocked_actor_settles() -> TestResult {
    let (mut aot, live) = components()?;
    assert!(aot.get_flat_grounded());
    assert!(aot.get_depth_grounded());
    let mut flat_stepped = false;
    let mut depth_stepped = false;
    for _ in 0..230 {
        observe(&mut aot, &live, 1.0, false)?;
        flat_stepped |= aot.get_flat_height() > 0.18 && aot.get_flat_grounded();
        depth_stepped |= aot.get_depth_height() > 0.18 && aot.get_depth_grounded();
    }
    assert!(flat_stepped, "tile character should climb the raised deck");
    assert!(depth_stepped, "capsule should climb the raised deck");
    assert!((aot.get_flat_x() - 4.23).abs() < 0.015);
    assert!((aot.get_depth_x() - 4.23).abs() < 0.025);
    assert_eq!(aot.get_flat_phase(), 0.0);
    assert_eq!(aot.get_depth_phase(), 0.0);
    assert_eq!(aot.get_flat_state(), "Both feet planted");
    assert_eq!(aot.get_depth_state(), "Both feet planted");

    for _ in 0..12 {
        observe(&mut aot, &live, -1.0, false)?;
    }
    assert!(aot.get_flat_x() < 4.05 && aot.get_depth_x() < 4.05);
    assert!(aot.get_flat_walking() && aot.get_depth_walking());
    assert!(aot.get_flat_phase() > 0.2 && aot.get_depth_phase() > 0.2);
    Ok(())
}

#[test]
fn jump_releases_grounding_and_landing_starts_a_fresh_stance() -> TestResult {
    let (mut aot, live) = components()?;
    observe(&mut aot, &live, 0.0, true)?;
    assert_eq!(aot.get_flat_state(), "Airborne");
    assert_eq!(aot.get_depth_state(), "Airborne");
    for _ in 0..14 {
        observe(&mut aot, &live, 0.0, false)?;
    }
    assert!(aot.get_flat_height() > 0.2 && aot.get_depth_height() > 0.2);
    assert_eq!(aot.get_flat_left_support(), 0);
    assert_eq!(aot.get_flat_right_support(), 0);
    assert_eq!(aot.get_depth_left_support(), 0);
    assert_eq!(aot.get_depth_right_support(), 0);

    for _ in 0..62 {
        observe(&mut aot, &live, 0.0, false)?;
    }
    assert_eq!(aot.get_flat_state(), "Both feet planted");
    assert_eq!(aot.get_depth_state(), "Both feet planted");
    assert_eq!(aot.get_flat_phase(), 0.0);
    assert_eq!(aot.get_depth_phase(), 0.0);
    assert!(aot.get_flat_left_support() > 0 && aot.get_flat_right_support() > 0);
    assert!(aot.get_depth_left_support() > 0 && aot.get_depth_right_support() > 0);
    Ok(())
}

#[test]
fn held_arrow_keys_start_and_stop_fixed_step_movement() -> TestResult {
    let (native, live) = components()?;
    let viewport = Size::new(760.0, 436.0);
    let mut native = UiDriver::headless(native, viewport);
    let mut live = UiDriver::headless(live, viewport);
    native.try_click("reset-button")?;
    live.try_click("reset-button")?;
    let right = KeyEvent {
        key: "ArrowRight".into(),
        ..KeyEvent::default()
    };
    for pressed in [true, false] {
        assert_eq!(
            native.dispatch_focus_key(&right, pressed),
            EventResult::Accept
        );
        assert_eq!(
            live.dispatch_focus_key(&right, pressed),
            EventResult::Accept
        );
        for _ in 0..30 {
            native.advance_frame(Duration::from_millis(17));
            live.advance_frame(Duration::from_millis(17));
        }
        assert_eq!(
            live.component().get("flat-x")?,
            native.component().get_flat_x().into()
        );
        assert_eq!(
            live.component().get("depth-x")?,
            native.component().get_depth_x().into()
        );
        assert_eq!(native.component().get_flat_walking(), pressed);
        assert_eq!(native.component().get_depth_walking(), pressed);
        assert!(native.component().get_flat_x() > 1.0);
        assert!(native.component().get_depth_x() > 1.0);
    }
    Ok(())
}
