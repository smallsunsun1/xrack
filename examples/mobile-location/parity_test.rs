use location_ui::LocationDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(
    component: C,
    allow: impl FnOnce(&mut C),
    update: impl FnOnce(&mut C),
    tracking: impl Fn(&mut C, bool),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 400.0));
    assert!(ui.try_click("locate").is_err());
    assert!(ui.try_click("track").is_err());
    ui.click("access");
    ui.update(allow);
    ui.click("locate");
    ui.update(update);
    assert_eq!(
        ui.node("coordinates").text("text"),
        Some("37.332000, -122.031000")
    );
    ui.click("track");
    ui.update(|app| tracking(app, true));
    assert_eq!(ui.node("track").text("text"), Some("Stop tracking"));
    assert!(ui.try_click("locate").is_err());
    ui.click("track");
    ui.update(|app| tracking(app, false));
    assert_eq!(ui.node("track").text("text"), Some("Track location"));
}

#[test]
fn location_actions_and_result_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let mut app = LocationDemo::new();
    let access = actions.clone();
    let locate = actions.clone();
    let track = actions.clone();
    app.on_check_access(move || access.borrow_mut().push("check-access"));
    app.on_get_location(move || locate.borrow_mut().push("get-location"));
    app.on_toggle_tracking(move || track.borrow_mut().push("toggle-tracking"));
    exercise(
        app,
        |app| app.set_allowed(true),
        |app| app.set_coordinates("37.332000, -122.031000".into()),
        |app, value| app.set_tracking(value),
    );
    let expected = [
        "check-access",
        "get-location",
        "toggle-tracking",
        "toggle-tracking",
    ];
    assert_eq!(actions.take(), expected);

    let output = xrack_compiler::compile(include_str!("location.xr"), "location.xr")?;
    let app = load_mlir(&output.mlir)?.create("LocationDemo")?;
    for action in ["check-access", "get-location", "toggle-tracking"] {
        let actions = actions.clone();
        app.on(
            action,
            Rc::new(move |_| {
                actions.borrow_mut().push(action);
                Ok(None)
            }),
        )?;
    }
    exercise(
        app,
        |app| app.set("allowed", HostValue::Bool(true)).unwrap(),
        |app| {
            app.set(
                "coordinates",
                HostValue::String("37.332000, -122.031000".into()),
            )
            .unwrap()
        },
        |app, value| app.set("tracking", HostValue::Bool(value)).unwrap(),
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
