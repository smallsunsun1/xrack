use reminders_ui::RemindersDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_layout::ChoiceKey;
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(component: C, begin: impl FnOnce(&mut C), finish: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 620.0));
    ui.click("enable");
    ui.click("immediate");
    ui.click("schedule");
    ui.click("delay");
    ui.choice_key(ChoiceKey::End);
    ui.choice_key(ChoiceKey::Accept);
    ui.click("schedule");
    ui.update(begin);
    assert_eq!(ui.node("status-label").text("text"), Some("Scheduling"));
    assert!(!ui.node("cancel").boolean("enabled", true));
    assert!(ui.try_click("cancel").is_err());
    assert!(ui.try_click("delay").is_err());
    ui.update(finish);
    assert!(ui.node("cancel").boolean("enabled", true));
    assert_eq!(
        ui.node("opened-label").text("text"),
        Some("Opened plant reminder")
    );
    ui.click("cancel");
}

#[test]
fn reminder_controls_and_open_route_match() -> Result<(), Box<dyn std::error::Error>> {
    let expected = ["enable-notifications", "show-now", "cancel-reminder"];
    let actions = Rc::new(RefCell::new(Vec::new()));
    let delays = Rc::new(RefCell::new(Vec::new()));
    let mut app = RemindersDemo::new();
    let record = |action| {
        let actions = actions.clone();
        move || actions.borrow_mut().push(action)
    };
    app.on_enable_notifications(record(expected[0]));
    app.on_show_now(record(expected[1]));
    let aot_delays = delays.clone();
    app.on_schedule_reminder(move |seconds| aot_delays.borrow_mut().push(seconds));
    app.on_cancel_reminder(record(expected[2]));
    exercise(
        app,
        |app| {
            app.set_busy(true);
            app.set_status("Scheduling".into());
        },
        |app| {
            app.set_busy(false);
            app.set_opened("Opened plant reminder".into());
        },
    );
    assert_eq!(actions.take(), expected);
    assert_eq!(delays.take(), [8, 90]);

    let compiled = xrack_compiler::compile(include_str!("reminders.xr"), "reminders.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("RemindersDemo")?;
    for name in expected {
        let actions = actions.clone();
        interpreted.on(
            name,
            Rc::new(move |_| {
                actions.borrow_mut().push(name);
                Ok(None)
            }),
        )?;
    }
    let interpreter_delays = delays.clone();
    interpreted.on(
        "schedule-reminder",
        Rc::new(move |arguments| {
            let [HostValue::Int(seconds)] = arguments else {
                panic!("Unexpected schedule arguments: {arguments:?}");
            };
            interpreter_delays.borrow_mut().push(*seconds);
            Ok(None)
        }),
    )?;
    exercise(
        interpreted,
        |app| {
            app.set("busy", HostValue::Bool(true)).unwrap();
            app.set("status", HostValue::String("Scheduling".into()))
                .unwrap();
        },
        |app| {
            app.set("busy", HostValue::Bool(false)).unwrap();
            app.set("opened", HostValue::String("Opened plant reminder".into()))
                .unwrap();
        },
    );
    assert_eq!(actions.take(), expected);
    assert_eq!(delays.take(), [8, 90]);
    Ok(())
}
