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
