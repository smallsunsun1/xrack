use phase_relay_ui::PhaseRelay;
use xrack_interpreter::{Instance, Program};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn pair() -> Result<(PhaseRelay, Instance), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("phase-relay.xr"),
        "examples/beacon-relay/phase-relay.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("PhaseRelay")?;
    live.set("realtime", false.into())?;
    let mut native = PhaseRelay::new();
    native.set_realtime(false);
    Ok((native, live))
}

fn launch(native: &mut PhaseRelay, live: &Instance, reverse: bool, lateral: f64) -> TestResult {
    native.invoke_launch(reverse, 46.0, lateral);
    live.invoke("launch", &[reverse.into(), 46.0.into(), lateral.into()])?;
    Ok(())
}

fn compare(native: &PhaseRelay, live: &Instance) -> TestResult {
    assert_eq!(live.get("position-2d")?, native.get_position_2d().into());
    assert_eq!(live.get("position-3d")?, native.get_position_3d().into());
    assert_eq!(live.get("velocity-2d")?, native.get_velocity_2d().into());
    assert_eq!(live.get("velocity-3d")?, native.get_velocity_3d().into());
    assert_eq!(
        live.get("forward-count")?,
        native.get_forward_count().into()
    );
    assert_eq!(
        live.get("reverse-count")?,
        native.get_reverse_count().into()
    );
    assert_eq!(
        live.get("rejected-count")?,
        native.get_rejected_count().into()
    );
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn advance(native: &mut PhaseRelay, live: &Instance) -> TestResult {
    native.invoke_advance(1);
    live.invoke("advance", &[1_i64.into()])?;
    compare(native, live)
}

#[test]
fn fast_crossing_turns_momentum_and_the_same_bodies_can_return() -> TestResult {
    let (mut native, live) = pair()?;
    launch(&mut native, &live, false, 0.0)?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_forward_count(), 2);
    assert!((native.get_position_2d().x.0 - 260.0).abs() < 0.01);
    assert!((native.get_position_2d().y.0 - 149.67).abs() < 0.02);
    assert!((native.get_position_3d().x - 1.15).abs() < 0.0001);
    assert!((native.get_position_3d().z - 0.0967).abs() < 0.0002);
    assert!((native.get_velocity_2d().y.0 - 4600.0).abs() < 0.01);
    assert!((native.get_velocity_3d().z - 46.0).abs() < 0.001);

    native.invoke_observe();
    live.invoke("observe", &[])?;
    compare(&native, &live)?;
    assert_eq!(native.get_forward_count(), 2);
    assert_eq!(native.get_reverse_count(), 0);

    native.invoke_turn_around(46.0);
    live.invoke("turn-around", &[46.0.into()])?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_reverse_count(), 2);
    assert!(native.get_position_2d().x.0 < 105.0);
    assert!(native.get_position_3d().x < -1.0);
    assert!((native.get_velocity_2d().x.0 + 4600.0).abs() < 0.01);
    assert!((native.get_velocity_3d().x + 46.0).abs() < 0.001);
    Ok(())
}

#[test]
fn collision_clearance_aperture_and_one_way_rules_are_respected() -> TestResult {
    let (mut native, live) = pair()?;
    native.invoke_toggle_shutter();
    live.invoke("toggle-shutter", &[])?;
    launch(&mut native, &live, false, 0.0)?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_forward_count(), 0);
    assert_eq!(native.get_rejected_count(), 2);
    assert!(native.get_position_2d().x.0 < 130.0);
    assert!(native.get_position_3d().x < 0.0);
    assert!((native.get_velocity_3d().x - 46.0).abs() < 0.001);
    native.invoke_observe();
    live.invoke("observe", &[])?;
    assert_eq!(native.get_rejected_count(), 2);
    compare(&native, &live)?;

    native.invoke_launch(false, 120.0, 0.0);
    live.invoke("launch", &[false.into(), 120.0.into(), 0.0.into()])?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_rejected_count(), 2);
    assert_eq!(native.get_forward_count(), 0);

    native.invoke_toggle_shutter();
    live.invoke("toggle-shutter", &[])?;
    launch(&mut native, &live, false, 0.55)?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_forward_count(), 0);
    assert_eq!(native.get_rejected_count(), 0);
    native.set_two_way(false);
    live.set("two-way", false.into())?;
    launch(&mut native, &live, true, 0.0)?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_reverse_count(), 0);
    assert_eq!(native.get_rejected_count(), 0);
    assert!(native.get_position_3d().x > 1.0);
    Ok(())
}

#[test]
fn crew_crosses_and_returns_without_recreating_the_player() -> TestResult {
    let (mut native, live) = pair()?;
    native.set_crew(true);
    live.set("crew", true.into())?;
    launch(&mut native, &live, false, 0.0)?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_forward_count(), 2);
    assert!((native.get_position_2d().x.0 - 260.0).abs() < 0.01);
    assert!((native.get_position_3d().z - 0.0967).abs() < 0.002);
    assert!((native.get_velocity_2d().y.0 - 4600.0).abs() < 0.02);

    native.invoke_observe();
    live.invoke("observe", &[])?;
    assert_eq!(native.get_forward_count(), 2);
    compare(&native, &live)?;

    advance(&mut native, &live)?;
    assert!(native.get_position_3d().z > 0.75);
    assert!(native.get_velocity_3d().z > 45.0);
    native.invoke_turn_around(100.0);
    live.invoke("turn-around", &[100.0.into()])?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_reverse_count(), 2);
    assert!(native.get_position_2d().x.0 < 105.0);
    assert!(native.get_position_3d().x < -1.0);
    Ok(())
}

#[test]
fn crew_cannot_enter_an_occupied_exit() -> TestResult {
    let (mut native, live) = pair()?;
    native.set_crew(true);
    live.set("crew", true.into())?;
    native.invoke_toggle_shutter();
    live.invoke("toggle-shutter", &[])?;
    native.invoke_launch(false, 120.0, 0.0);
    live.invoke("launch", &[false.into(), 120.0.into(), 0.0.into()])?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_forward_count(), 0);
    assert_eq!(native.get_rejected_count(), 2);
    assert!((native.get_position_2d().y.0 - 132.0).abs() < 0.001);
    assert!((native.get_position_3d().z - 0.36).abs() < 0.001);

    native.invoke_toggle_shutter();
    live.invoke("toggle-shutter", &[])?;
    launch(&mut native, &live, false, 0.0)?;
    advance(&mut native, &live)?;
    assert_eq!(native.get_forward_count(), 2);
    assert_eq!(native.get_rejected_count(), 0);
    Ok(())
}
