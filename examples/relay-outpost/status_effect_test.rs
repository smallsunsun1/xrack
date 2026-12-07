use reactor_circuit_ui::ReactorCircuit;
use status_effect_probe_ui::StatusEffectProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str, file: &str, source: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &path, None)?;
    Ok(program.create(name)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn check_probe(live: &Instance, aot: &StatusEffectProbe) -> TestResult {
    compare(
        live,
        &[
            ("speed", aot.get_speed().into()),
            ("remaining", aot.get_remaining().into()),
            ("stacks", aot.get_stacks().into()),
            ("pulse-in", aot.get_pulse_in().into()),
            ("active-count", aot.get_active_count().into()),
            ("result", aot.get_result().into()),
            ("trace", aot.get_trace().into()),
        ],
    )
}

fn apply(live: &Instance, aot: &mut StatusEffectProbe, id: &str, result: &str) -> TestResult {
    aot.invoke_apply(id.into());
    live.invoke("apply", &[id.to_owned().into()])?;
    assert_eq!(aot.get_result(), result, "{id}");
    check_probe(live, aot)
}

fn tick(live: &Instance, aot: &mut StatusEffectProbe) -> TestResult {
    aot.invoke_tick();
    live.invoke("tick", &[])?;
    check_probe(live, aot)
}

#[test]
fn stacking_preserves_pulse_phase_and_snapshots_active_definitions() -> TestResult {
    let live = interpret(
        "StatusEffectProbe",
        "status-effect-probe.xr",
        include_str!("status-effect-probe.xr"),
    )?;
    let mut aot = StatusEffectProbe::new();

    for (id, expected) in [
        ("miss", "unknown"),
        ("", "invalid"),
        ("invalid", "invalid"),
        ("duplicate", "invalid"),
    ] {
        apply(&live, &mut aot, id, expected)?;
    }
    assert_eq!(aot.get_active_count(), 0);
    assert!(aot.get_trace().is_empty());
    assert_eq!(aot.get_speed(), 10.0);

    apply(&live, &mut aot, "corrosion", "applied")?;
    assert_eq!(aot.get_speed(), 4.5);
    tick(&live, &mut aot)?;
    assert_eq!(aot.get_pulse_in(), 1);
    apply(&live, &mut aot, "corrosion", "stacked")?;
    assert_eq!(
        (aot.get_stacks(), aot.get_remaining(), aot.get_pulse_in()),
        (2, 4, 1)
    );
    assert_eq!(aot.get_speed(), 2.0);
    apply(&live, &mut aot, "corrosion", "ignored")?;
    apply(&live, &mut aot, "boost", "applied")?;
    assert_eq!(aot.get_speed(), 5.0);

    aot.invoke_edit_definition();
    live.invoke("edit-definition", &[])?;
    tick(&live, &mut aot)?;
    assert_eq!(aot.get_speed(), 5.0);
    assert!(aot.get_trace().ends_with("corrosion/pulse:2,"));
    apply(&live, &mut aot, "corrosion", "refreshed")?;
    assert_eq!((aot.get_remaining(), aot.get_pulse_in()), (4, 2));
    tick(&live, &mut aot)?;
    apply(&live, &mut aot, "repair", "applied")?;
    apply(&live, &mut aot, "repair", "ignored")?;
    aot.invoke_clear_trace();
    live.invoke("clear-trace", &[])?;

    tick(&live, &mut aot)?;
    assert_eq!(aot.get_trace(), "corrosion/pulse:2,");
    tick(&live, &mut aot)?;
    assert_eq!(
        aot.get_trace(),
        "corrosion/pulse:2,boost/expire:1,repair/pulse:1,repair/expire:1,"
    );
    assert_eq!(aot.get_speed(), 2.0);
    tick(&live, &mut aot)?;
    assert!(
        aot.get_trace()
            .ends_with("corrosion/pulse:2,corrosion/expire:2,")
    );
    assert_eq!(aot.get_active_count(), 0);
    assert_eq!(aot.get_speed(), 10.0);

    apply(&live, &mut aot, "corrosion", "applied")?;
    assert_eq!(aot.get_speed(), 8.0);
    aot.invoke_cleanse();
    live.invoke("cleanse", &[])?;
    assert_eq!(aot.get_speed(), 10.0);
    assert!(aot.get_trace().ends_with("corrosion/remove:1,"));
    check_probe(&live, &aot)
}

fn check_reactor(live: &Instance, aot: &ReactorCircuit) -> TestResult {
    compare(
        live,
        &[
            ("integrity", aot.get_integrity().into()),
            ("progress", aot.get_progress().into()),
            ("speed", aot.get_speed().into()),
            ("corrosion-stacks", aot.get_corrosion_stacks().into()),
            ("boost-time", aot.get_boost_time().into()),
            ("repair-time", aot.get_repair_time().into()),
            ("pulses", aot.get_pulses().into()),
            ("evacuated", aot.get_evacuated().into()),
        ],
    )
}

fn advance(live: &Instance, aot: &mut ReactorCircuit) -> TestResult {
    aot.invoke_advance();
    live.invoke("advance", &[])?;
    check_reactor(live, aot)
}

#[test]
fn reactor_effects_change_integrity_and_speed_until_extraction() -> TestResult {
    let live = interpret(
        "ReactorCircuit",
        "reactor-circuit.xr",
        include_str!("reactor-circuit.xr"),
    )?;
    let mut aot = ReactorCircuit::new();
    for id in ["corrosion", "corrosion", "boost", "repair"] {
        aot.invoke_apply_effect(id.into());
        live.invoke("apply-effect", &[id.to_owned().into()])?;
        check_reactor(&live, &aot)?;
    }
    assert_eq!(aot.get_speed(), 0.75);

    advance(&live, &mut aot)?;
    assert_eq!(aot.get_integrity(), 96);
    assert_eq!(aot.get_progress(), 3.0);
    advance(&live, &mut aot)?;
    assert_eq!(aot.get_integrity(), 92);
    assert_eq!(aot.get_progress(), 6.0);
    assert_eq!(aot.get_pulses(), 2);

    aot.invoke_cleanse();
    live.invoke("cleanse", &[])?;
    assert_eq!(aot.get_speed(), 1.5);
    advance(&live, &mut aot)?;
    advance(&live, &mut aot)?;
    assert_eq!(aot.get_integrity(), 96);
    assert_eq!(aot.get_pulses(), 3);
    assert_eq!(aot.get_corrosion_stacks(), 0);
    assert_eq!(aot.get_repair_time(), 0);
    assert_eq!(aot.get_progress(), 18.0);

    for _ in 0..24 {
        advance(&live, &mut aot)?;
        if aot.get_evacuated() {
            break;
        }
    }
    assert!(aot.get_evacuated());
    assert_eq!(aot.get_progress(), 100.0);
    assert_eq!(aot.get_speed(), 1.0);
    aot.invoke_reset();
    live.invoke("reset", &[])?;
    assert_eq!(aot.get_progress(), 0.0);
    assert!(!aot.get_evacuated());
    check_reactor(&live, &aot)
}
