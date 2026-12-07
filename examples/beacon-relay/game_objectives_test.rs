use beacon_survey_ui::BeaconSurvey;
use objective_probe_ui::ObjectiveProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, component: &str) -> TestResult<Instance> {
    let filename = format!("examples/beacon-relay/{file}");
    let preview = xrack_compiler::prepare_preview(source, &filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &filename, None)?;
    Ok(program.create(component)?)
}

fn probe() -> TestResult<(ObjectiveProbe, Instance)> {
    Ok((
        ObjectiveProbe::new(),
        interpret(
            include_str!("objective-probe.xr"),
            "objective-probe.xr",
            "ObjectiveProbe",
        )?,
    ))
}

fn parity(native: &ObjectiveProbe, live: &Instance) -> TestResult {
    for (name, value) in [
        ("ticket", native.get_ticket().into()),
        ("west", native.get_west().into()),
        ("east-open", native.get_east_open().into()),
        ("upload-open", native.get_upload_open().into()),
        ("complete", native.get_complete().into()),
        ("ended", native.get_ended().into()),
        ("notifications", native.get_notifications().into()),
        (
            "commits-before-event",
            native.get_commits_before_event().into(),
        ),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn report(
    native: &mut ObjectiveProbe,
    live: &Instance,
    ticket: i64,
    id: &str,
    key: &str,
    count: i64,
    expected: &str,
) -> TestResult {
    assert_eq!(
        native.invoke_report(ticket, id.into(), key.into(), count),
        expected
    );
    assert_eq!(
        live.invoke(
            "report",
            &[
                ticket.into(),
                id.to_owned().into(),
                key.to_owned().into(),
                count.into()
            ]
        )?,
        Some(Value::String(expected.into()))
    );
    parity(native, live)
}

fn expect_status(live: &Instance, name: &str, native: bool, expected: bool) -> TestResult {
    assert_eq!(native, expected, "{name}");
    assert_eq!(
        live.invoke(name, &[])?,
        Some(Value::Bool(expected)),
        "{name}"
    );
    Ok(())
}

#[test]
fn parallel_tasks_unlock_dependents_and_reject_duplicate_or_stale_events() -> TestResult {
    let (mut native, live) = probe()?;
    report(&mut native, &live, 0, "west", "w", 1, "invalid")?;
    expect_status(&live, "begin", native.invoke_begin(), true)?;
    let ticket = native.get_ticket();
    report(&mut native, &live, ticket, "upload", "submit", 1, "locked")?;
    report(&mut native, &live, ticket, "east", "e1", 1, "locked")?;
    report(&mut native, &live, ticket, "west", "w1", 1, "recorded")?;
    report(&mut native, &live, ticket, "west", "w1", 1, "duplicate")?;
    report(&mut native, &live, ticket, "power", "w1", 1, "duplicate")?;
    assert_eq!(native.get_west(), 1);
    assert!(!native.get_east_open());
    report(
        &mut native,
        &live,
        ticket,
        "power",
        "power-1",
        1,
        "recorded",
    )?;
    report(
        &mut native,
        &live,
        ticket,
        "west",
        "w2",
        i64::MAX,
        "recorded",
    )?;
    assert_eq!(native.get_west(), 2);
    assert!(native.get_east_open());
    assert!(!native.get_upload_open());
    report(&mut native, &live, ticket, "west", "w3", 1, "complete")?;
    report(&mut native, &live, ticket, "east", "e1", 1, "recorded")?;
    assert!(native.get_upload_open());
    report(
        &mut native,
        &live,
        ticket,
        "upload",
        "submit",
        1,
        "recorded",
    )?;
    assert!(native.get_ended());
    assert_eq!(native.get_complete(), 4);
    assert_eq!(native.get_notifications(), 5);
    assert!(native.get_commits_before_event());
    expect_status(&live, "begin", native.invoke_begin(), true)?;
    report(&mut native, &live, ticket, "west", "stale", 1, "stale")?;
    assert_eq!(native.get_west(), 0);
    Ok(())
}

#[test]
fn restore_replays_event_history_without_callbacks_and_rejects_corrupt_progress() -> TestResult {
    let (mut native, live) = probe()?;
    expect_status(&live, "begin", native.invoke_begin(), true)?;
    let first = native.get_ticket();
    report(&mut native, &live, first, "west", "w1", 1, "recorded")?;
    native.invoke_save();
    live.invoke("save", &[])?;
    native.invoke_alter_copy();
    live.invoke("alter-copy", &[])?;
    expect_status(&live, "restore-copy", native.invoke_restore_copy(), false)?;
    expect_status(
        &live,
        "restore-locked",
        native.invoke_restore_locked(),
        false,
    )?;
    expect_status(
        &live,
        "restore-duplicate",
        native.invoke_restore_duplicate(),
        false,
    )?;
    assert_eq!(native.get_ticket(), first);
    assert_eq!(native.get_west(), 1);

    for case in 1..=3 {
        native.set_invalid_graph(case);
        live.set("invalid-graph", case.into())?;
        expect_status(&live, "begin", native.invoke_begin(), false)?;
        expect_status(&live, "restore", native.invoke_restore(), false)?;
        assert_eq!(native.get_ticket(), first);
        parity(&native, &live)?;
    }
    native.set_invalid_graph(0);
    live.set("invalid-graph", 0_i64.into())?;
    expect_status(&live, "restore", native.invoke_restore(), true)?;
    let current = native.get_ticket();
    assert!(current > first);
    assert_eq!(native.get_notifications(), 1);
    report(&mut native, &live, first, "west", "w2", 1, "stale")?;
    report(&mut native, &live, current, "west", "w1", 1, "duplicate")?;
    report(&mut native, &live, current, "west", "w2", 0, "invalid")?;
    report(&mut native, &live, current, "west", "w2", 1, "recorded")?;
    assert!(native.get_east_open());
    assert_eq!(native.get_notifications(), 2);
    Ok(())
}

fn survey<C: Component>(component: C) -> UiDriver<C> {
    let mut ui = UiDriver::headless(component, Size::new(680.0, 418.0));
    ui.click("start-button");
    ui.click("uplink-button");
    assert_eq!(
        ui.node("status").text("text"),
        Some("Uplink needs both scans and generator power")
    );
    ui.click("west-button");
    assert_eq!(ui.node("status").text("text"), Some("Station logged"));
    ui.click("power-button");
    ui.click("west-button");
    assert_eq!(
        ui.node("status").text("text"),
        Some("Station already logged")
    );
    ui.click("east-button");
    assert_eq!(ui.node("status").text("text"), Some("Uplink unlocked"));
    ui.click("uplink-button");
    assert_eq!(ui.node("status").text("text"), Some("Survey uploaded"));
    ui
}

#[test]
fn area_events_drive_the_entire_survey_for_aot_and_interpreter() -> TestResult {
    let aot = survey(BeaconSurvey::new());
    let live = survey(interpret(
        include_str!("beacon-survey.xr"),
        "beacon-survey.xr",
        "BeaconSurvey",
    )?);
    assert!(aot.component().get_uploaded());
    assert_eq!(aot.component().get_scanned(), 2);
    assert_eq!(aot.component().get_events(), 4);
    assert_eq!(live.component().get("uploaded")?, Value::Bool(true));
    assert_eq!(live.component().get("scanned")?, Value::Int(2));
    assert_eq!(live.component().get("events")?, Value::Int(4));
    assert_eq!(live.component().take_error(), None);
    Ok(())
}
