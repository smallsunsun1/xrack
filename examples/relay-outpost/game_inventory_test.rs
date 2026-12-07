use inventory_probe_ui::InventoryProbe;
use relay_foundry_ui::RelayFoundry;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/relay-outpost/{file}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn probe() -> TestResult<(InventoryProbe, Instance)> {
    Ok((
        InventoryProbe::new(),
        interpret(
            include_str!("inventory-probe.xr"),
            "inventory-probe.xr",
            "InventoryProbe",
        )?,
    ))
}

fn counts(probe: &InventoryProbe, live: &Instance, expected: [i64; 5]) -> TestResult {
    let actual = [
        probe.get_plates(),
        probe.get_cells(),
        probe.get_relays(),
        probe.get_slots(),
        probe.get_changes(),
    ];
    assert_eq!(actual, expected);
    for (name, value) in ["plates", "cells", "relays", "slots", "changes"]
        .into_iter()
        .zip(expected)
    {
        assert_eq!(live.get(name)?, Value::Int(value), "{name}");
    }
    assert_eq!(probe.get_seen_slots(), expected[3]);
    assert_eq!(live.get("seen-slots")?, Value::Int(expected[3]));
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn result(live: &Instance, name: &str, args: &[Value], native: &str, expected: &str) -> TestResult {
    assert_eq!(native, expected, "{name}");
    assert_eq!(
        live.invoke(name, args)?,
        Some(Value::String(expected.into())),
        "{name}"
    );
    Ok(())
}

fn add(
    probe: &mut InventoryProbe,
    live: &Instance,
    id: &str,
    count: i64,
    expected: &str,
) -> TestResult {
    result(
        live,
        "add",
        &[Value::String(id.into()), count.into()],
        &probe.invoke_add(id.into(), count),
        expected,
    )
}

#[test]
fn stack_limits_and_atomic_recipes_hold_when_a_step_would_fail() -> TestResult {
    let (mut native, live) = probe()?;
    add(&mut native, &live, "plate", 1, "ok")?;
    add(&mut native, &live, "plate", 1, "ok")?;
    counts(&native, &live, [2, 0, 0, 1, 2])?;
    result(
        &live,
        "forge",
        &[1_i64.into()],
        &native.invoke_forge(1),
        "missing",
    )?;
    counts(&native, &live, [2, 0, 0, 1, 2])?;
    add(&mut native, &live, "cell", 1, "ok")?;
    add(&mut native, &live, "plate", 1, "full")?;
    counts(&native, &live, [2, 1, 0, 2, 3])?;
    result(
        &live,
        "forge",
        &[3_i64.into()],
        &native.invoke_forge(3),
        "full",
    )?;
    counts(&native, &live, [2, 1, 0, 2, 3])?;
    result(
        &live,
        "forge",
        &[1_i64.into()],
        &native.invoke_forge(1),
        "ok",
    )?;
    counts(&native, &live, [0, 0, 1, 1, 4])
}

#[test]
fn snapshots_detach_and_invalid_or_overflowing_counts_leave_state_intact() -> TestResult {
    let (mut native, live) = probe()?;
    add(&mut native, &live, "plate", 2, "ok")?;
    native.invoke_save();
    live.invoke("save", &[])?;
    native.invoke_damage_snapshot();
    live.invoke("damage-snapshot", &[])?;
    counts(&native, &live, [2, 0, 0, 1, 1])?;
    result(
        &live,
        "restore-duplicate",
        &[],
        &native.invoke_restore_duplicate(),
        "invalid",
    )?;
    add(&mut native, &live, "unknown", 1, "invalid")?;
    add(&mut native, &live, "plate", -1, "invalid")?;
    add(&mut native, &live, "plate", i64::MAX, "invalid")?;
    native.set_bad_rule(true);
    live.set("bad-rule", true.into())?;
    add(&mut native, &live, "cell", 1, "invalid")?;
    native.set_bad_rule(false);
    live.set("bad-rule", false.into())?;
    counts(&native, &live, [2, 0, 0, 1, 1])?;
    result(&live, "clear", &[], &native.invoke_clear(), "ok")?;
    counts(&native, &live, [0, 0, 0, 0, 2])?;
    result(&live, "restore", &[], &native.invoke_restore(), "ok")?;
    counts(&native, &live, [2, 0, 0, 1, 3])?;

    native.set_capacity(i64::MAX);
    live.set("capacity", i64::MAX.into())?;
    add(&mut native, &live, "plate", i64::MAX - 2, "ok")?;
    let half_slots = i64::MAX / 2 + 1;
    counts(&native, &live, [i64::MAX, 0, 0, half_slots, 4])?;
    add(&mut native, &live, "cell", half_slots, "full")?;
    counts(&native, &live, [i64::MAX, 0, 0, half_slots, 4])?;
    result(
        &live,
        "take",
        &[Value::String("plate".into()), i64::MAX.into()],
        &native.invoke_take("plate".into(), i64::MAX),
        "ok",
    )?;
    counts(&native, &live, [0, 0, 0, 0, 5])
}

fn play<C: Component>(component: C) -> UiDriver<C> {
    let mut ui = UiDriver::headless(component, Size::new(710.0, 469.0));
    ui.click("scrap-button");
    ui.click("plate-button");
    ui.click("plate-button");
    ui.click("cell-button");
    assert_eq!(ui.node("status").text("text"), Some("Pack full"));
    ui.click("build-button");
    assert_eq!(ui.node("status").text("text"), Some("Parts missing"));
    ui.click("scrap-button");
    ui.click("cell-button");
    ui.click("build-button");
    assert_eq!(ui.node("status").text("text"), Some("Relay assembled"));
    ui.click("install-button");
    assert_eq!(ui.node("status").text("text"), Some("Foundry online"));
    ui
}

#[test]
fn the_repair_bench_can_be_completed_through_both_backends() -> TestResult {
    let aot = play(RelayFoundry::new());
    let live = play(interpret(
        include_str!("relay-foundry.xr"),
        "relay-foundry.xr",
        "RelayFoundry",
    )?);
    assert!(aot.component().get_powered());
    assert_eq!(live.component().get("powered")?, Value::Bool(true));
    assert_eq!(live.component().take_error(), None);
    for (name, actual) in [
        ("slots", aot.component().get_slots()),
        ("cells", aot.component().get_cells()),
        ("sheets", aot.component().get_sheets()),
        ("relays", aot.component().get_relays()),
    ] {
        assert_eq!(actual, 0, "{name}");
        assert_eq!(live.component().get(name)?, Value::Int(0), "{name}");
    }
    Ok(())
}
