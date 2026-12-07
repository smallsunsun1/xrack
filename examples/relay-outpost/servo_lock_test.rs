use servo_lock_ui::ServoLock;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret() -> TestResult<Instance> {
    const PATH: &str = "examples/relay-outpost/servo-lock.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("servo-lock.xr"), PATH, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    Ok(program.create("ServoLock")?)
}

fn compare(live: &Instance, aot: &ServoLock) -> TestResult {
    for (name, value) in [
        ("ready", aot.get_ready().into()),
        ("accepted", aot.get_accepted().into()),
        ("open", aot.get_open().into()),
        ("obstructed", aot.get_obstructed().into()),
        ("aligned", aot.get_aligned().into()),
        ("ticks", aot.get_ticks().into()),
        ("angle", aot.get_angle().into()),
        ("travel", Value::Length(aot.get_travel())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn step(live: &Instance, aot: &mut ServoLock, count: i64) -> TestResult {
    aot.invoke_step(count);
    live.invoke("step", &[count.into()])?;
    compare(live, aot)
}

fn drive(live: &Instance, aot: &mut ServoLock, open: bool, accepted: bool) -> TestResult {
    assert_eq!(aot.invoke_drive(open), accepted);
    assert_eq!(live.invoke("drive", &[open.into()])?, Some(accepted.into()));
    compare(live, aot)
}

#[test]
fn slider_waits_at_a_solid_obstruction_while_the_hinge_reaches_its_target() -> TestResult {
    let live = interpret()?;
    let mut aot = ServoLock::new();
    drive(&live, &mut aot, true, false)?;

    aot.invoke_start();
    live.invoke("start", &[])?;
    compare(&live, &aot)?;
    assert!(aot.get_ready() && aot.get_aligned());

    aot.invoke_toggle_blocker();
    live.invoke("toggle-blocker", &[])?;
    assert!(aot.get_obstructed());
    drive(&live, &mut aot, true, true)?;
    assert_eq!(aot.get_ticks(), 0);
    assert!(aot.get_angle().abs() < 0.001);
    step(&live, &mut aot, 24)?;
    assert!(aot.get_angle() > 1.0);
    assert!(aot.get_travel().0 > 1.0);
    step(&live, &mut aot, 336)?;
    assert!((aot.get_angle() - 62.0).abs() < 0.5, "{}", aot.get_angle());
    assert!(
        (42.0..72.0).contains(&aot.get_travel().0),
        "{}",
        aot.get_travel().0
    );
    assert!(!aot.get_aligned());

    aot.invoke_toggle_blocker();
    live.invoke("toggle-blocker", &[])?;
    assert!(!aot.get_obstructed());
    step(&live, &mut aot, 360)?;
    assert!(
        aot.get_aligned(),
        "{:#?}",
        (aot.get_travel(), aot.get_angle())
    );
    assert!((aot.get_travel().0 - 90.0).abs() < 0.5);
    assert!((aot.get_angle() - 62.0).abs() < 0.5);

    drive(&live, &mut aot, false, true)?;
    step(&live, &mut aot, 360)?;
    assert!(aot.get_aligned());
    assert!(aot.get_travel().0.abs() < 0.5);
    assert!(aot.get_angle().abs() < 0.5);
    Ok(())
}
