use moving_platform_ui::MovingPlatformProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

fn instances() -> Result<(MovingPlatformProbe, Instance), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/moving-platform.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("moving-platform.xr"),
        SOURCE,
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("MovingPlatformProbe")?;
    Ok((MovingPlatformProbe::new(), interpreted))
}

fn parity(aot: &MovingPlatformProbe, interpreted: &Instance) -> TestResult {
    for (name, value) in [
        ("position", Value::Point2D(aot.get_position())),
        ("velocity", Value::Vector2D(aot.get_velocity())),
        ("support", Value::String(aot.get_support().into())),
        ("grounded", Value::Bool(aot.get_grounded())),
        ("wall", Value::Bool(aot.get_wall())),
        ("ceiling", Value::Bool(aot.get_ceiling())),
        ("dropping", Value::Bool(aot.get_dropping())),
        ("drop-accepted", Value::Bool(aot.get_drop_accepted())),
        ("landed-cell", Value::Int(aot.get_landed_cell())),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn advance(
    aot: &mut MovingPlatformProbe,
    interpreted: &Instance,
    seconds: f64,
    jump: bool,
) -> TestResult {
    aot.invoke_step(seconds, jump);
    interpreted.invoke("step", &[seconds.into(), jump.into()])?;
    parity(aot, interpreted)
}

fn move_platform(
    aot: &mut MovingPlatformProbe,
    interpreted: &Instance,
    x: f64,
    y: f64,
) -> TestResult {
    let target = point(x, y);
    aot.invoke_move_primary(target);
    interpreted.invoke("move-primary", &[target.into()])?;
    Ok(())
}

#[test]
fn riding_respects_tile_walls_and_jumps_detach_before_carry() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    assert_eq!(aot.get_position(), point(45.0, 65.0));
    assert_eq!(aot.get_support(), "primary");
    assert_eq!(aot.get_landed_cell(), -1);
    move_platform(&mut aot, &interpreted, 50.0, 63.0)?;
    advance(&mut aot, &interpreted, 0.05, false)?;
    assert_eq!(aot.get_position(), point(65.0, 58.0));
    // Reusing an unchanged surface must not apply the same platform displacement twice.
    advance(&mut aot, &interpreted, 0.05, false)?;
    assert_eq!(aot.get_position(), point(65.0, 58.0));
    move_platform(&mut aot, &interpreted, 90.0, 63.0)?;
    advance(&mut aot, &interpreted, 0.05, false)?;
    assert_eq!(aot.get_position(), point(95.0, 58.0));
    assert_eq!(aot.get_support(), "primary");
    assert!(aot.get_wall());

    move_platform(&mut aot, &interpreted, 80.0, 55.0)?;
    advance(&mut aot, &interpreted, 0.025, true)?;
    assert_eq!(aot.get_position(), point(95.0, 49.5));
    assert!(aot.get_support().is_empty() && !aot.get_grounded());
    Ok(())
}

#[test]
fn rising_platform_catches_from_above_and_loses_support_at_a_ceiling() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    let at = point(45.0, 60.0);
    aot.invoke_place(at);
    interpreted.invoke("place", &[at.into()])?;
    move_platform(&mut aot, &interpreted, 30.0, 54.0)?;
    advance(&mut aot, &interpreted, 0.025, false)?;
    assert_eq!(aot.get_position(), point(45.0, 49.0));
    assert_eq!(aot.get_support(), "primary");
    move_platform(&mut aot, &interpreted, 30.0, 37.0)?;
    advance(&mut aot, &interpreted, 0.025, false)?;
    assert!(aot.get_ceiling());
    assert!(aot.get_position().y.0 >= 45.0);
    assert!(aot.get_support().is_empty());
    Ok(())
}

#[test]
fn dropping_ignores_only_the_current_platform_and_teleport_does_not_carry() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    aot.invoke_drop();
    interpreted.invoke("drop", &[])?;
    parity(&aot, &interpreted)?;
    assert!(aot.get_drop_accepted() && aot.get_dropping());
    advance(&mut aot, &interpreted, 1.0, false)?;
    assert_eq!(aot.get_position(), point(45.0, 90.0));
    assert_eq!(aot.get_support(), "lower");
    assert!(!aot.get_dropping());

    let at = point(45.0, 45.0);
    aot.invoke_place(at);
    interpreted.invoke("place", &[at.into()])?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    assert_eq!(aot.get_support(), "primary");
    let target = point(130.0, 75.0);
    aot.invoke_teleport_primary(target);
    interpreted.invoke("teleport-primary", &[target.into()])?;
    advance(&mut aot, &interpreted, 0.05, false)?;
    assert_eq!(aot.get_position().x.0, 45.0);
    assert!(aot.get_support().is_empty());
    Ok(())
}

#[test]
fn jumping_uses_the_last_applied_carry_and_can_disable_it_in_the_air() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    move_platform(&mut aot, &interpreted, 38.0, 66.0)?;
    advance(&mut aot, &interpreted, 0.05, false)?;
    assert_eq!(aot.get_position(), point(53.0, 61.0));

    aot.set_platform_inertia(true);
    interpreted.set("platform-inertia", true.into())?;
    move_platform(&mut aot, &interpreted, 60.0, 60.0)?;
    advance(&mut aot, &interpreted, 0.025, true)?;
    assert_eq!(aot.get_position(), point(57.0, 50.5));
    assert_eq!(aot.get_velocity().x, Length(160.0));
    assert_eq!(aot.get_velocity().y, Length(-420.0));
    assert!(!aot.get_grounded());

    aot.set_platform_inertia(false);
    interpreted.set("platform-inertia", false.into())?;
    advance(&mut aot, &interpreted, 0.01, false)?;
    assert_eq!(aot.get_position().x, Length(57.0));
    assert_eq!(aot.get_velocity().y, Length(-331.0));
    Ok(())
}

#[test]
fn jump_release_keeps_the_last_applied_platform_carry_and_only_cuts_once() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    move_platform(&mut aot, &interpreted, 38.0, 66.0)?;
    advance(&mut aot, &interpreted, 0.05, false)?;
    aot.set_platform_inertia(true);
    interpreted.set("platform-inertia", true.into())?;
    aot.set_jump_cut_factor(0.5);
    interpreted.set("jump-cut-factor", 0.5.into())?;
    advance(&mut aot, &interpreted, 0.025, true)?;
    assert_eq!(aot.get_velocity().y, Length(-420.0));
    for expected in [true, false] {
        assert_eq!(aot.invoke_release_jump(), expected);
        assert_eq!(
            interpreted.invoke("release-jump", &[])?,
            Some(expected.into())
        );
        parity(&aot, &interpreted)?;
        assert_eq!(aot.get_velocity().x, Length(160.0));
        assert_eq!(aot.get_velocity().y, Length(-250.0));
    }
    Ok(())
}

#[test]
fn walking_off_the_moving_platform_keeps_velocity_until_the_next_landing() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.set_platform_inertia(true);
    interpreted.set("platform-inertia", true.into())?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    move_platform(&mut aot, &interpreted, 38.0, 70.0)?;
    aot.invoke_step_with_input(0.13, -1.0, false);
    interpreted.invoke(
        "step-with-input",
        &[0.13.into(), (-1.0).into(), false.into()],
    )?;
    parity(&aot, &interpreted)?;
    let left = aot.get_position();
    assert!(!aot.get_grounded());

    advance(&mut aot, &interpreted, 0.025, false)?;
    assert!((aot.get_position().x.0 - left.x.0 - 8.0 / 0.13 * 0.025).abs() < 1e-6);
    for _ in 0..20 {
        advance(&mut aot, &interpreted, 0.025, false)?;
        if aot.get_grounded() {
            break;
        }
    }
    assert_eq!(aot.get_support(), "lower");
    let landed = aot.get_position();
    advance(&mut aot, &interpreted, 0.025, false)?;
    assert_eq!(aot.get_position(), landed);
    assert_eq!(aot.get_velocity().x, Length(0.0));
    Ok(())
}

#[test]
fn inherited_horizontal_motion_stops_at_walls() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.set_platform_inertia(true);
    interpreted.set("platform-inertia", true.into())?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    move_platform(&mut aot, &interpreted, 75.0, 70.0)?;
    advance(&mut aot, &interpreted, 0.1, false)?;
    assert_eq!(aot.get_position(), point(90.0, 65.0));

    advance(&mut aot, &interpreted, 0.025, true)?;
    assert_eq!(aot.get_position().x, Length(95.0));
    assert!(aot.get_wall());
    assert_eq!(aot.get_velocity().x, Length(0.0));
    advance(&mut aot, &interpreted, 0.025, false)?;
    assert_eq!(aot.get_position().x, Length(95.0));
    assert!(!aot.get_wall());
    Ok(())
}

#[test]
fn dropping_through_a_rising_platform_keeps_only_horizontal_motion() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.set_platform_inertia(true);
    interpreted.set("platform-inertia", true.into())?;
    advance(&mut aot, &interpreted, 0.25, false)?;
    move_platform(&mut aot, &interpreted, 38.0, 66.0)?;
    advance(&mut aot, &interpreted, 0.05, false)?;
    aot.invoke_drop();
    interpreted.invoke("drop", &[])?;
    parity(&aot, &interpreted)?;
    assert!(aot.get_dropping());
    advance(&mut aot, &interpreted, 0.025, false)?;
    assert_eq!(aot.get_position().x, Length(57.0));
    assert!(aot.get_position().y.0 > 61.0);
    assert_eq!(aot.get_velocity().y, Length(110.5));
    Ok(())
}
