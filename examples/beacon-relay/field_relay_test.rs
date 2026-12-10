use field_relay_ui::FieldRelay;
use xrack_interpreter::{Instance, Program};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn pair() -> Result<(FieldRelay, Instance), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("field-relay.xr"),
        "examples/beacon-relay/field-relay.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("FieldRelay")?;
    live.set("realtime", false.into())?;
    let mut native = FieldRelay::new();
    native.set_realtime(false);
    Ok((native, live))
}

fn launch(native: &mut FieldRelay, live: &Instance) -> TestResult {
    native.invoke_launch();
    live.invoke("launch", &[])?;
    assert!(native.get_running());
    assert_eq!(live.get("running")?, true.into());
    Ok(())
}

fn advance(native: &mut FieldRelay, live: &Instance, steps: i64) -> TestResult {
    native.invoke_advance(steps);
    live.invoke("advance", &[steps.into()])?;
    assert_eq!(live.get("position-2d")?, native.get_position_2d().into());
    assert_eq!(live.get("position-3d")?, native.get_position_3d().into());
    assert_eq!(live.get("velocity-2d")?, native.get_velocity_2d().into());
    assert_eq!(live.get("velocity-3d")?, native.get_velocity_3d().into());
    assert_eq!(live.get("delivered")?, native.get_delivered().into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn lift_guides_both_crates_through_the_checkpoint_then_gravity_resumes() -> TestResult {
    let (mut native, live) = pair()?;
    launch(&mut native, &live)?;
    advance(&mut native, &live, 25)?;
    assert!(native.get_velocity_2d().y.0 < 0.0);
    assert!(native.get_velocity_3d().y > 0.0);
    advance(&mut native, &live, 20)?;
    assert!(native.get_delivered());
    let velocity = native.get_velocity_3d().y;
    advance(&mut native, &live, 6)?;
    assert!(native.get_velocity_3d().y < velocity - 0.45);
    Ok(())
}

#[test]
fn power_switch_replaces_the_profile_while_cargo_is_inside() -> TestResult {
    let (mut native, live) = pair()?;
    native.invoke_coast();
    live.invoke("coast", &[])?;
    launch(&mut native, &live)?;
    advance(&mut native, &live, 20)?;
    assert!(native.get_velocity_3d().y.abs() < 0.45);
    assert!(native.get_velocity_2d().y.0.abs() < 45.0);

    native.invoke_power_off();
    live.invoke("power-off", &[])?;
    advance(&mut native, &live, 6)?;
    assert!(native.get_velocity_3d().y < -0.5);
    assert!(native.get_velocity_2d().y.0 > 50.0);

    native.invoke_magnet();
    live.invoke("magnet", &[])?;
    launch(&mut native, &live)?;
    advance(&mut native, &live, 70)?;
    assert!(native.get_position_3d().x.abs() < 0.75);
    assert!((native.get_position_2d().x.0 - 166.0).abs() < 75.0);
    Ok(())
}
