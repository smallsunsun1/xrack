use camera_ui::CameraDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(
    component: C,
    opening: impl FnOnce(&mut C),
    captured: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 360.0));
    assert!(ui.try_click("save").is_err());
    assert!(ui.try_click("save-to-library").is_err());
    ui.click("take");
    ui.update(opening);
    assert!(ui.try_click("take").is_err());
    assert!(ui.try_click("choose").is_err());
    assert!(ui.try_click("save").is_err());
    assert!(ui.try_click("save-to-library").is_err());
    ui.update(captured);
    assert_eq!(ui.node("status-label").text("text"), Some("Photo captured"));
    ui.click("choose");
    ui.click("save");
    ui.click("save-to-library");
}

#[test]
fn capture_and_export_controls_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let expected = [
        "take-photo",
        "choose-photos",
        "save-photo",
        "save-to-photos",
    ];
    let mut aot = CameraDemo::new();
    let take = actions.clone();
    let choose = actions.clone();
    let save = actions.clone();
    let save_to_photos = actions.clone();
    aot.on_take_photo(move || take.borrow_mut().push("take-photo"));
    aot.on_choose_photos(move || choose.borrow_mut().push("choose-photos"));
    aot.on_save_photo(move || save.borrow_mut().push("save-photo"));
    aot.on_save_to_photos(move || save_to_photos.borrow_mut().push("save-to-photos"));
    exercise(
        aot,
        |app| app.set_busy(true),
        |app| {
            app.set_busy(false);
            app.set_has_photo(true);
            app.set_status("Photo captured".into());
        },
    );
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("camera.xr"), "camera.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("CameraDemo")?;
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
    exercise(
        interpreted,
        |app| app.set("busy", HostValue::Bool(true)).unwrap(),
        |app| {
            app.set("busy", HostValue::Bool(false)).unwrap();
            app.set("has-photo", HostValue::Bool(true)).unwrap();
            app.set("status", HostValue::String("Photo captured".into()))
                .unwrap();
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
