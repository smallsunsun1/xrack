use std::{cell::RefCell, rc::Rc};
use transfer_ui::DownloadPage;
use xrack_interpreter::{HostValue, load_mlir_file};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(
    component: C,
    running: impl FnOnce(&mut C),
    completed: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 540.0));
    assert!(ui.try_click("preview").is_err());
    ui.click("start");
    ui.update(running);
    assert_eq!(ui.node("status-label").text("text"), Some("Downloading"));
    assert!(ui.try_click("start").is_err());
    assert!(ui.try_click("preview").is_err());
    ui.click("remove");
    ui.update(completed);
    assert_eq!(ui.node("status-label").text("text"), Some("Downloaded"));
    assert_eq!(ui.node("remove").text("text"), Some("Delete download"));
    ui.click("preview");
}

#[test]
fn download_page_wires_host_actions_and_states_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let record = |name| {
        let actions = actions.clone();
        move || actions.borrow_mut().push(name)
    };
    let expected = ["start", "remove", "preview"];
    let mut generated = DownloadPage::new();
    generated.on_start(record("start"));
    generated.on_remove(record("remove"));
    generated.on_preview(record("preview"));
    exercise(
        generated,
        |app| {
            app.set_active(true);
            app.set_status("Downloading".into());
        },
        |app| {
            app.set_active(false);
            app.set_has_file(true);
            app.set_status("Downloaded".into());
        },
    );
    assert_eq!(actions.take(), expected);

    let module = load_mlir_file("examples/mobile-downloads/transfer.mlir")?;
    let interpreted = module.create("DownloadPage")?;
    for name in expected {
        let record = record(name);
        interpreted.on(
            name,
            Rc::new(move |_| {
                record();
                Ok(None)
            }),
        )?;
    }
    exercise(
        interpreted,
        |app| {
            app.set("active", HostValue::Bool(true)).unwrap();
            app.set("status", HostValue::String("Downloading".into()))
                .unwrap();
        },
        |app| {
            app.set("active", HostValue::Bool(false)).unwrap();
            app.set("has-file", HostValue::Bool(true)).unwrap();
            app.set("status", HostValue::String("Downloaded".into()))
                .unwrap();
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
