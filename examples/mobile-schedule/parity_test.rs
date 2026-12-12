use schedule_ui::NativeSchedule;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::{Component, Date, Time};
use xrack_testing::{Size, UiDriver};

const LEAP_DAY: Date = Date {
    year: 2028,
    month: 2,
    day: 29,
};
const SELECTED_TIME: Time = Time {
    hour: 14,
    minute: 38,
    second: 28,
};

fn exercise<C: Component>(
    component: C,
    busy: impl Fn(&mut C, bool),
    select_date: impl FnOnce(&mut C),
    select_time: impl FnOnce(&mut C),
    cancel: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(392.0, 450.0));
    assert_eq!(ui.node("date-label").text("text"), Some("Date 2028-02-28"));
    assert_eq!(ui.node("time-label").text("text"), Some("Time 14:37:28"));
    ui.click("select-date");
    ui.update(|app| busy(app, true));
    for id in ["select-date", "select-time"] {
        assert!(
            ui.try_click(id).is_err(),
            "{id} must be disabled while busy"
        );
    }
    ui.update(|app| {
        select_date(app);
        busy(app, false);
    });
    assert_eq!(ui.node("date-label").text("text"), Some("Date 2028-02-29"));

    ui.click("select-time");
    ui.update(select_time);
    assert_eq!(ui.node("time-label").text("text"), Some("Time 14:38:28"));

    ui.click("select-time");
    ui.update(cancel);
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Selection canceled")
    );
    assert_eq!(ui.node("time-label").text("text"), Some("Time 14:38:28"));
}

#[test]
fn date_and_time_writeback_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let record = |name| {
        let actions = Rc::clone(&actions);
        move || actions.borrow_mut().push(name)
    };

    let mut app = NativeSchedule::new();
    app.on_choose_date(record("choose-date"));
    app.on_choose_time(record("choose-time"));
    exercise(
        app,
        NativeSchedule::set_busy,
        |app| app.set_selected_date(LEAP_DAY),
        |app| app.set_selected_time(SELECTED_TIME),
        |app| app.set_status("Selection canceled".into()),
    );
    let expected = ["choose-date", "choose-time", "choose-time"];
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("schedule.xr"), "schedule.xr")?;
    let app = load_mlir(&compiled.mlir)?.create("NativeSchedule")?;
    for name in ["choose-date", "choose-time"] {
        let record = record(name);
        app.on(
            name,
            Rc::new(move |_| {
                record();
                Ok(None)
            }),
        )?;
    }
    exercise(
        app,
        |app, busy| app.set("busy", HostValue::Bool(busy)).unwrap(),
        |app| app.set("selected-date", HostValue::Date(LEAP_DAY)).unwrap(),
        |app| {
            app.set("selected-time", HostValue::Time(SELECTED_TIME))
                .unwrap()
        },
        |app| {
            app.set("status", HostValue::String("Selection canceled".into()))
                .unwrap()
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
