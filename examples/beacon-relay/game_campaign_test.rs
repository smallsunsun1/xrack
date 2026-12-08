use campaign_probe_ui::CampaignProbe;
use relay_circuit_ui::RelayCircuit;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, ItemKind, Node, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/beacon-relay/{file}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn probe() -> TestResult<(CampaignProbe, Instance)> {
    Ok((
        CampaignProbe::new(),
        interpret(
            include_str!("campaign-probe.xr"),
            "campaign-probe.xr",
            "CampaignProbe",
        )?,
    ))
}

fn check(probe: &CampaignProbe, instance: &Instance) -> TestResult {
    for (property, expected) in [
        ("ticket", probe.get_ticket().into()),
        ("level", Value::String(probe.get_level().into())),
        ("completed", probe.get_completed().into()),
        ("finished", probe.get_finished().into()),
        ("cleared", probe.get_cleared().into()),
        ("entries", probe.get_entries().into()),
        ("wins", probe.get_wins().into()),
        ("event-state", probe.get_event_state().into()),
        ("advanced-unlocked", probe.get_advanced_unlocked().into()),
    ] {
        assert_eq!(instance.get(property)?, expected, "{property}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

macro_rules! action {
    ($probe:ident, $instance:ident, $method:ident, $name:literal, $accepted:expr $(, $argument:expr)?) => {{
        let expected = $accepted;
        assert_eq!($probe.$method($($argument.clone())?), expected, $name);
        assert_eq!($instance.invoke($name, &[$($argument.into())?])?, Some(Value::Bool(expected)), $name);
        check(&$probe, &$instance)?;
    }};
}

#[test]
fn ordered_levels_reject_locked_entries_and_stale_attempts() -> TestResult {
    let (mut native, interpreted) = probe()?;
    action!(
        native,
        interpreted,
        invoke_complete,
        "complete",
        false,
        0_i64
    );
    action!(native, interpreted, invoke_start, "start", true);
    let first = native.get_ticket();
    assert_eq!(native.get_level(), "a");
    action!(
        native,
        interpreted,
        invoke_play,
        "play",
        false,
        "b".to_owned()
    );
    action!(native, interpreted, invoke_advance, "advance", false);
    action!(native, interpreted, invoke_retry, "retry", true);
    let second = native.get_ticket();
    assert!(second > first && native.get_event_state());
    action!(
        native,
        interpreted,
        invoke_complete,
        "complete",
        false,
        first
    );
    action!(
        native,
        interpreted,
        invoke_complete,
        "complete",
        true,
        second
    );
    action!(
        native,
        interpreted,
        invoke_complete,
        "complete",
        false,
        second
    );
    assert_eq!((native.get_completed(), native.get_wins()), (1, 1));
    assert!(native.get_event_state() && native.get_advanced_unlocked());

    action!(native, interpreted, invoke_advance, "advance", true);
    assert_eq!(native.get_level(), "b");
    for level in ["b", "c"] {
        assert_eq!(native.get_level(), level);
        let ticket = native.get_ticket();
        action!(
            native,
            interpreted,
            invoke_complete,
            "complete",
            true,
            ticket
        );
        action!(native, interpreted, invoke_advance, "advance", level == "b");
    }
    assert!(native.get_finished());
    assert_eq!(native.get_wins(), 3);
    action!(
        native,
        interpreted,
        invoke_play,
        "play",
        true,
        "a".to_owned()
    );
    assert!(native.get_finished() && !native.get_cleared());
    Ok(())
}

#[test]
fn saved_progress_resumes_with_a_new_attempt_and_failed_load_keeps_the_current_level() -> TestResult
{
    let (mut native, interpreted) = probe()?;
    action!(native, interpreted, invoke_start, "start", true);
    let ticket = native.get_ticket();
    action!(
        native,
        interpreted,
        invoke_complete,
        "complete",
        true,
        ticket
    );
    action!(native, interpreted, invoke_advance, "advance", true);
    let previous = native.get_ticket();
    let state = native.invoke_save();
    assert_eq!(state, ["xrack-campaign-2", "b", "active", "a"]);
    assert_eq!(interpreted.invoke("save", &[])?, Some(state.clone().into()));

    native.set_repeat_id(true);
    interpreted.set("repeat-id", true.into())?;
    action!(native, interpreted, invoke_start, "start", false);
    assert!(!native.invoke_load(state.clone().into()));
    assert_eq!(
        interpreted.invoke("load", &[Value::StringModel(state.clone().into())])?,
        Some(false.into())
    );
    check(&native, &interpreted)?;
    assert_eq!(native.get_ticket(), previous);
    native.set_repeat_id(false);
    interpreted.set("repeat-id", false.into())?;

    for (index, bad) in [(0, "bad-version"), (1, "c"), (2, "cleared"), (3, "b")] {
        let mut broken = state.clone();
        broken[index] = bad.into();
        assert!(!native.invoke_load(broken.clone().into()));
        assert_eq!(
            interpreted.invoke("load", &[Value::StringModel(broken.into())])?,
            Some(false.into())
        );
        assert_eq!(native.invoke_save(), state);
        check(&native, &interpreted)?;
    }

    assert!(native.invoke_load(state.clone().into()));
    assert_eq!(
        interpreted.invoke("load", &[Value::StringModel(state.clone().into())])?,
        Some(true.into())
    );
    assert!(native.get_ticket() > previous);
    assert_eq!(native.get_level(), "b");
    check(&native, &interpreted)?;
    action!(
        native,
        interpreted,
        invoke_complete,
        "complete",
        false,
        previous
    );

    let (mut resumed, resumed_interpreter) = probe()?;
    assert!(resumed.invoke_load(state.clone().into()));
    assert_eq!(
        resumed_interpreter.invoke("load", &[Value::StringModel(state.into())])?,
        Some(true.into())
    );
    assert_eq!(
        (resumed.get_level().as_str(), resumed.get_completed()),
        ("b", 1)
    );
    check(&resumed, &resumed_interpreter)?;

    let legacy = vec!["xrack-campaign-1".into(), "a".into(), "a".into()];
    assert!(resumed.invoke_load(legacy.clone().into()));
    assert_eq!(
        resumed_interpreter.invoke("load", &[Value::StringList(legacy)])?,
        Some(true.into())
    );
    assert_eq!(
        (resumed.get_level().as_str(), resumed.get_completed()),
        ("a", 1)
    );
    assert!(!resumed.get_cleared());
    check(&resumed, &resumed_interpreter)
}

fn find_button(node: &Node, label: &str, path: &mut Vec<usize>) -> bool {
    if node.kind == ItemKind::Button && node.text("text") == Some(label) {
        return true;
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        if find_button(child, label, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn click<C: Component>(ui: &mut UiDriver<C>, label: &str) {
    let mut path = Vec::new();
    assert!(find_button(ui.scene(), label, &mut path), "{label}");
    ui.click_at_path(&path);
}

fn play<C: Component>(component: C) {
    let mut ui = UiDriver::headless(component, Size::new(620.0, 429.0));
    ui.click("start-button");
    assert_eq!(ui.node("room-title").text("text"), Some("Entry relays"));
    assert!(!ui.node("next-button").boolean("enabled", true));
    click(&mut ui, "Flip B + C");
    ui.click("retry-button");
    click(&mut ui, "Flip A + B");
    assert_eq!(ui.node("status").text("text"), Some("Room cleared"));

    ui.click("next-button");
    assert_eq!(ui.node("room-title").text("text"), Some("West junction"));
    click(&mut ui, "Flip A + B");
    assert!(!ui.node("next-button").boolean("enabled", true));
    click(&mut ui, "Flip B + C");

    ui.click("next-button");
    assert_eq!(ui.node("room-title").text("text"), Some("Core switchboard"));
    click(&mut ui, "Flip all");
    click(&mut ui, "Flip A + B");
    assert_eq!(ui.node("status").text("text"), Some("Circuit restored"));
    assert!(!ui.node("next-button").boolean("enabled", true));
}

#[test]
fn the_same_three_rooms_can_be_completed_through_real_ui_input() -> TestResult {
    play(RelayCircuit::new());
    play(interpret(
        include_str!("relay-circuit.xr"),
        "relay-circuit.xr",
        "RelayCircuit",
    )?);
    Ok(())
}
