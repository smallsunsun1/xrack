use dialogue_probe_ui::DialogueProbe;
use harbor_signal_ui::HarborSignal;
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

fn probe() -> TestResult<(DialogueProbe, Instance)> {
    Ok((
        DialogueProbe::new(),
        interpret(
            include_str!("dialogue-probe.xr"),
            "dialogue-probe.xr",
            "DialogueProbe",
        )?,
    ))
}

fn parity(native: &DialogueProbe, live: &Instance) -> TestResult {
    for (name, expected) in [
        ("ticket", native.get_ticket().into()),
        ("line", Value::String(native.get_line().into())),
        ("active", native.get_active().into()),
        ("can-advance", native.get_can_advance().into()),
        ("enabled", native.get_enabled().into()),
        ("transitions", native.get_transitions().into()),
        ("previous", Value::String(native.get_previous().into())),
        ("action", Value::String(native.get_action().into())),
        ("ending", Value::String(native.get_ending().into())),
        ("committed", native.get_committed().into()),
    ] {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn start(native: &mut DialogueProbe, live: &Instance, id: &str, expected: bool) -> TestResult {
    assert_eq!(native.invoke_start(id.into()), expected);
    assert_eq!(
        live.invoke("start", &[id.to_owned().into()])?,
        Some(expected.into())
    );
    parity(native, live)
}

fn choose(
    native: &mut DialogueProbe,
    live: &Instance,
    ticket: i64,
    id: &str,
    expected: &str,
) -> TestResult {
    assert_eq!(native.invoke_choose(ticket, id.into()), expected);
    assert_eq!(
        live.invoke("choose", &[ticket.into(), id.to_owned().into()])?,
        Some(Value::String(expected.into()))
    );
    parity(native, live)
}

fn step(live: &Instance, method: &str, ticket: i64, actual: &str, expected: &str) -> TestResult {
    assert_eq!(actual, expected, "{method}");
    assert_eq!(
        live.invoke(method, &[ticket.into()])?,
        Some(Value::String(expected.into())),
        "{method}"
    );
    Ok(())
}

#[test]
fn branching_rechecks_flags_and_rejects_old_choices_even_on_the_same_line() -> TestResult {
    let (mut native, live) = probe()?;
    choose(&mut native, &live, 0, "ask", "inactive")?;
    start(&mut native, &live, "entry", true)?;
    let first = native.get_ticket();
    choose(&mut native, &live, first, "mystery", "unknown-choice")?;
    choose(&mut native, &live, first, "deliver", "locked")?;
    step(
        &live,
        "advance",
        first,
        &native.invoke_advance(first),
        "needs-choice",
    )?;
    assert_eq!(native.get_transitions(), 1);

    choose(&mut native, &live, first, "ask", "accepted")?;
    let aside = native.get_ticket();
    assert_eq!(native.get_line(), "aside");
    assert!(native.get_can_advance());
    step(
        &live,
        "advance",
        aside,
        &native.invoke_advance(aside),
        "accepted",
    )?;
    assert_eq!(native.get_line(), "entry");
    assert_eq!(native.get_previous(), "aside");
    let current = native.get_ticket();

    native.set_permitted(true);
    live.set("permitted", true.into())?;
    assert!(native.get_enabled());
    choose(&mut native, &live, first, "deliver", "stale")?;
    assert_eq!(native.get_transitions(), 3);
    native.set_permitted(false);
    live.set("permitted", false.into())?;
    choose(&mut native, &live, current, "deliver", "locked")?;
    native.set_permitted(true);
    live.set("permitted", true.into())?;
    choose(&mut native, &live, current, "deliver", "accepted")?;
    assert!(!native.get_active());
    assert_eq!(native.get_action(), "give-cell");
    assert_eq!(native.get_ending(), "finished");
    assert_eq!(native.get_transitions(), 4);
    assert!(native.get_committed());
    choose(&mut native, &live, current, "deliver", "stale")?;
    Ok(())
}

#[test]
fn invalid_graphs_leave_the_current_conversation_and_its_choices_usable() -> TestResult {
    let (mut native, live) = probe()?;
    start(&mut native, &live, "unknown", false)?;
    start(&mut native, &live, "entry", true)?;
    let ticket = native.get_ticket();
    for invalid in 1..=4 {
        native.set_invalid(invalid);
        live.set("invalid", invalid.into())?;
        start(&mut native, &live, "entry", false)?;
        assert_eq!(native.get_ticket(), ticket);
        assert_eq!(native.get_line(), "entry");
        assert_eq!(native.get_transitions(), 1);
    }
    choose(&mut native, &live, ticket, "ask", "accepted")?;
    let aside = native.get_ticket();
    step(
        &live,
        "cancel",
        ticket,
        &native.invoke_cancel(ticket),
        "stale",
    )?;
    step(
        &live,
        "cancel",
        aside,
        &native.invoke_cancel(aside),
        "accepted",
    )?;
    parity(&native, &live)?;
    assert_eq!(native.get_previous(), "aside");
    assert_eq!(native.get_ending(), "cancelled");
    assert!(native.get_committed());
    Ok(())
}

fn drive<C: Component>(component: C) -> UiDriver<C> {
    let mut ui = UiDriver::headless(component, Size::new(710.0, 524.0));
    ui.click("talk-button");
    assert_eq!(
        ui.node("second-button").text("text"),
        Some("Hand over the cell")
    );
    assert!(!ui.node("second-button").boolean("enabled", true));
    ui.click("first-button");
    assert!(
        ui.node("speech")
            .text("text")
            .is_some_and(|text| text.starts_with("Take the amber cell"))
    );
    ui.click("continue-button");
    ui.click("cell-button");
    assert!(ui.node("second-button").boolean("enabled", false));
    ui.click("second-button");
    assert_eq!(ui.node("signal-label").text("text"), Some("Signal online"));
    ui.click("continue-button");
    ui.click("talk-button");
    assert!(
        ui.node("speech")
            .text("text")
            .is_some_and(|text| text.starts_with("The signal is stable"))
    );
    ui
}

#[test]
fn the_harbor_choice_delivers_one_inventory_item_in_both_backends() -> TestResult {
    let aot = drive(HarborSignal::new());
    let live = drive(interpret(
        include_str!("harbor-signal.xr"),
        "harbor-signal.xr",
        "HarborSignal",
    )?);
    assert!(aot.component().get_powered());
    assert_eq!(aot.component().get_deliveries(), 1);
    assert_eq!(aot.component().get_cell_count(), 0);
    assert_eq!(live.component().get("powered")?, Value::Bool(true));
    assert_eq!(live.component().get("deliveries")?, Value::Int(1));
    assert_eq!(live.component().get("cell-count")?, Value::Int(0));
    assert_eq!(live.component().take_error(), None);
    Ok(())
}
