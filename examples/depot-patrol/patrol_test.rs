use patrol_ui::DepotPatrol;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn instances() -> Result<(DepotPatrol, Instance), Box<dyn std::error::Error>> {
    const FILE: &str = "examples/depot-patrol/patrol.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("patrol.xr"), FILE, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("DepotPatrol")?;
    Ok((DepotPatrol::new(), interpreted))
}

fn check(aot: &DepotPatrol, interpreted: &Instance) -> TestResult {
    for (name, expected) in [
        ("position", Value::Point3D(aot.get_position())),
        ("anchor", Value::Int(aot.get_anchor())),
        ("route", Value::IntList(aot.model_route().snapshot())),
        ("direct-clear", Value::Bool(aot.get_direct_clear())),
        ("returning", Value::Bool(aot.get_returning())),
        ("blocked", Value::Bool(aot.get_blocked())),
        ("arrived", Value::Bool(aot.get_arrived())),
        ("deliveries", Value::Int(aot.get_deliveries())),
    ] {
        assert_eq!(interpreted.get(name)?, expected, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn tick(aot: &mut DepotPatrol, interpreted: &Instance) -> TestResult {
    aot.invoke_advance();
    interpreted.invoke("advance", &[])?;
    check(aot, interpreted)
}

#[test]
fn physical_blocking_does_not_advance_the_route_and_the_gate_replans_it() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    aot.invoke_set_crate(true);
    interpreted.invoke("set-crate", &[true.into()])?;
    for _ in 0..85 {
        tick(&mut aot, &interpreted)?;
    }
    assert!(aot.get_blocked());
    assert_eq!(aot.get_anchor(), 0);
    assert_eq!(aot.model_route().snapshot(), [0, 1, 2, 3]);
    assert!(
        (-3.8..-3.4).contains(&aot.get_position().x),
        "{:?}",
        aot.get_position()
    );
    assert!(!aot.get_arrived());

    aot.invoke_set_gate(false);
    interpreted.invoke("set-gate", &[false.into()])?;
    assert!(aot.get_direct_clear(), "kinematic target is still pending");
    tick(&mut aot, &interpreted)?;
    assert!(!aot.get_direct_clear());
    assert_eq!(aot.model_route().snapshot(), [0, 1, 4, 5, 2, 3]);
    assert!(aot.get_blocked());

    aot.invoke_set_crate(false);
    interpreted.invoke("set-crate", &[false.into()])?;
    let mut visited_bypass = false;
    for _ in 0..410 {
        tick(&mut aot, &interpreted)?;
        visited_bypass |= aot.get_position().z < -1.2;
        if aot.get_arrived() {
            break;
        }
    }
    assert!(
        visited_bypass && aot.get_arrived(),
        "worker ended at {:?}",
        aot.get_position()
    );
    assert_eq!(aot.get_anchor(), 3);
    assert_eq!(aot.get_deliveries(), 1);
    for _ in 0..20 {
        tick(&mut aot, &interpreted)?;
    }
    assert_eq!(aot.get_deliveries(), 1);
    Ok(())
}

#[test]
fn blocked_link_replans_back_through_the_last_reached_junction() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    for _ in 0..110 {
        tick(&mut aot, &interpreted)?;
        if aot.get_position().x > -1.4 {
            break;
        }
    }
    assert_eq!(aot.get_anchor(), 1);
    assert!((-1.4..-1.2).contains(&aot.get_position().x));
    aot.invoke_set_gate(false);
    interpreted.invoke("set-gate", &[false.into()])?;
    tick(&mut aot, &interpreted)?;
    let closing_position = aot.get_position();
    assert!(aot.get_returning());
    assert_eq!(aot.model_route().snapshot(), [1, 4, 5, 2, 3]);
    for _ in 0..5 {
        tick(&mut aot, &interpreted)?;
    }
    assert!(aot.get_position().x < closing_position.x - 0.15);
    assert_eq!(aot.get_anchor(), 1);
    assert!((aot.get_position().z - closing_position.z).abs() < 0.025);
    Ok(())
}
