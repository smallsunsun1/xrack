use patrol_probe_ui::PatrolProbe;
use relay_decoy_ui::RelayDecoy;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreted(
    source: &str,
    filename: &str,
    name: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn properties<const N: usize>(instance: &Instance, expected: [(&str, Value); N]) -> TestResult {
    for (name, value) in expected {
        assert_eq!(instance.get(name)?, value, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

fn step_probe(aot: &mut PatrolProbe, instance: &Instance, seconds: f64) -> TestResult {
    aot.invoke_advance(seconds);
    instance.invoke("advance", &[seconds.into()])?;
    properties(
        instance,
        [
            ("state-code", aot.get_state_code().into()),
            ("destination", aot.get_destination().into()),
            ("position", aot.get_position().into()),
            ("changes", aot.get_changes().into()),
            ("projected", aot.get_projected().into()),
            ("state-committed", aot.get_state_committed().into()),
        ],
    )
}

#[test]
fn a_closed_route_prevents_pursuit_through_an_unreachable_waypoint() -> TestResult {
    let mut aot = PatrolProbe::new();
    let instance = interpreted(
        include_str!("patrol-probe.xr"),
        "examples/relay-outpost/patrol-probe.xr",
        "PatrolProbe",
    )?;
    assert!(!aot.invoke_start(-1));
    assert_eq!(
        instance.invoke("start", &[(-1_i64).into()])?,
        Some(Value::Bool(false))
    );
    assert!(aot.invoke_start(0));
    assert_eq!(
        instance.invoke("start", &[0_i64.into()])?,
        Some(Value::Bool(true))
    );
    step_probe(&mut aot, &instance, 0.1)?;
    assert_eq!((aot.get_projected(), aot.get_state_code()), (2, 2));
    step_probe(&mut aot, &instance, 0.2)?;
    assert_eq!(aot.get_position(), Point3D::default());

    aot.set_alarm(true);
    instance.set("alarm", Value::Bool(true))?;
    step_probe(&mut aot, &instance, 0.1)?;
    assert_eq!((aot.get_destination(), aot.get_state_code()), (2, 3));
    assert!(aot.get_position().x > 0.0);

    aot.set_gate_open(false);
    instance.set("gate-open", Value::Bool(false))?;
    step_probe(&mut aot, &instance, 0.1)?;
    assert_eq!((aot.get_projected(), aot.get_destination()), (-1, -1));
    aot.set_alarm(false);
    instance.set("alarm", Value::Bool(false))?;
    step_probe(&mut aot, &instance, 0.1)?;
    assert_eq!(aot.get_state_code(), 5);
    step_probe(&mut aot, &instance, 0.3)?;
    assert_eq!(aot.get_state_code(), 5);
    step_probe(&mut aot, &instance, 0.21)?;
    assert_eq!((aot.get_state_code(), aot.get_destination()), (1, 0));
    assert!(aot.get_state_committed());

    aot.invoke_stop();
    instance.invoke("stop", &[])?;
    let stopped = aot.get_position();
    step_probe(&mut aot, &instance, 1.0)?;
    assert_eq!((aot.get_state_code(), aot.get_position()), (0, stopped));
    Ok(())
}

fn tick_game(aot: &mut RelayDecoy, instance: &Instance) -> TestResult {
    aot.invoke_advance(1.0 / 60.0);
    instance.invoke("advance", &[(1.0 / 60.0).into()])?;
    properties(
        instance,
        [
            ("pursuing", aot.get_pursuing().into()),
            ("investigating", aot.get_investigating().into()),
            ("searching", aot.get_searching().into()),
            ("guard-position", aot.get_guard_position().into()),
            ("investigation-point", aot.get_investigation_point().into()),
            ("can-recover", aot.get_can_recover().into()),
            ("recovered", aot.get_recovered().into()),
            ("destination", aot.get_destination().into()),
            ("visits", aot.get_visits().into()),
        ],
    )
}

#[test]
fn the_guard_visits_the_last_signal_then_returns_to_patrol() -> TestResult {
    let mut aot = RelayDecoy::new();
    let instance = interpreted(
        include_str!("relay-decoy.xr"),
        "examples/relay-outpost/relay-decoy.xr",
        "RelayDecoy",
    )?;
    assert!(!aot.invoke_recover());
    assert_eq!(instance.invoke("recover", &[])?, Some(Value::Bool(false)));
    assert!(aot.invoke_deploy());
    assert_eq!(instance.invoke("deploy", &[])?, Some(Value::Bool(true)));
    let mut pursued = false;
    let mut investigated = false;
    for _ in 0..300 {
        tick_game(&mut aot, &instance)?;
        pursued |= aot.get_pursuing();
        investigated |= aot.get_investigating();
        if aot.get_can_recover() {
            break;
        }
    }
    assert!(pursued && investigated && aot.get_searching());
    assert_eq!(aot.get_visits(), 1);
    assert_eq!(aot.get_investigation_point(), Point3D::new(2.78, 0.72, 1.5));
    assert_eq!(aot.get_guard_position(), Point3D::new(2.6, 0.52, 1.5));
    assert!(aot.invoke_recover());
    assert_eq!(instance.invoke("recover", &[])?, Some(Value::Bool(true)));
    assert!(!aot.invoke_recover());
    assert_eq!(instance.invoke("recover", &[])?, Some(Value::Bool(false)));
    for _ in 0..180 {
        tick_game(&mut aot, &instance)?;
    }
    assert!(!aot.get_searching());
    assert!((0..=1).contains(&aot.get_destination()));
    assert!(aot.get_guard_position().x < 1.5);
    assert!(aot.get_recovered());
    assert_eq!(aot.get_visits(), 1);
    Ok(())
}
