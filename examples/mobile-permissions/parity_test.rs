use std::{cell::RefCell, rc::Rc};

use permission_ui::PermissionsDemo;
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(component: C, set: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 520.0));
    assert_eq!(
        ui.node("camera-value").text("text"),
        Some("Camera: Unchecked")
    );
    assert_eq!(
        ui.node("microphone-value").text("text"),
        Some("Microphone: Unchecked")
    );
    ui.click("camera");
    ui.click("microphone");
    ui.click("refresh");
    ui.click("settings");
    ui.click("help");
    ui.update(set);
    assert_eq!(ui.node("camera-value").text("text"), Some("Camera: Denied"));
    assert_eq!(
        ui.node("microphone-value").text("text"),
        Some("Microphone: Granted")
    );
    for button in ["camera", "microphone", "refresh", "settings", "help"] {
        assert!(!ui.node(button).boolean("enabled", true));
    }
}

#[test]
fn request_actions_and_permission_labels_match_on_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let mut aot = PermissionsDemo::new();
    let camera = actions.clone();
    let mic = actions.clone();
    let check = actions.clone();
    let settings = actions.clone();
    let help = actions.clone();
    aot.on_request_camera(move || camera.borrow_mut().push("request-camera"));
    aot.on_request_microphone(move || mic.borrow_mut().push("request-microphone"));
    aot.on_check_access(move || check.borrow_mut().push("check-access"));
    aot.on_open_settings(move || settings.borrow_mut().push("open-settings"));
    aot.on_open_help(move || help.borrow_mut().push("open-help"));
    exercise(aot, |ui| {
        ui.set_camera_access("Denied".into());
        ui.set_microphone_access("Granted".into());
        ui.set_busy(true);
    });
    let expected = [
        "request-camera",
        "request-microphone",
        "check-access",
        "open-settings",
        "open-help",
    ];
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("permissions.xr"), "permissions.xr")?;
    let instance = load_mlir(&compiled.mlir)?.create("PermissionsDemo")?;
    for action in expected {
        let actions = actions.clone();
        instance.on(
            action,
            Rc::new(move |_| {
                actions.borrow_mut().push(action);
                Ok(None)
            }),
        )?;
    }
    exercise(instance, |ui| {
        ui.set("camera-access", HostValue::String("Denied".into()))
            .unwrap();
        ui.set("microphone-access", HostValue::String("Granted".into()))
            .unwrap();
        ui.set("busy", HostValue::Bool(true)).unwrap();
    });
    assert_eq!(actions.take(), expected);
    Ok(())
}
