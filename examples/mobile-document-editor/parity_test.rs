use document_ui::OpenDocumentDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(
    app: C,
    writable: impl Fn(&mut C, bool),
    open: impl FnOnce(&mut C),
    cancel: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(app, Size::new(392.0, 520.0));
    assert!(ui.try_click("save-button").is_err());
    ui.click("read-only-button");
    ui.update(open);
    assert_eq!(ui.node("draft").text("text"), Some("Original text"));
    assert_eq!(ui.node("draft").int("document-revision"), Some(1));
    assert!(ui.node("draft").boolean("read-only", false));
    assert!(ui.try_click("save-button").is_err());
    assert!(ui.try_click("clear-button").is_err());

    ui.click("open-button");
    ui.update(cancel);
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Selection canceled")
    );
    assert_eq!(ui.node("draft").text("text"), Some("Original text"));
    assert_eq!(ui.node("draft").int("document-revision"), Some(1));
    ui.update(|app| writable(app, true));
    assert!(!ui.node("draft").boolean("read-only", false));
    ui.click("clear-button");
    assert_eq!(ui.node("draft").text("text"), Some(""));
    assert_eq!(ui.node("draft").int("document-revision"), Some(2));
    ui.click("save-button");
}

#[test]
fn document_editor_actions_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let take_action = |action| {
        let actions = actions.clone();
        move || actions.borrow_mut().push(action)
    };
    let mut aot = OpenDocumentDemo::new();
    aot.on_open_read_only(take_action("open-read-only"));
    aot.on_open_document(take_action("open-document"));
    aot.on_save_document(take_action("save-document"));
    exercise(
        aot,
        OpenDocumentDemo::set_writable,
        |ui| {
            ui.set_opened(true);
            ui.invoke_replace_draft("Original text".into());
        },
        |ui| ui.set_status("Selection canceled".into()),
    );
    let expected = ["open-read-only", "open-document", "save-document"];
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("document.xr"), "document.xr")?;
    let instance = load_mlir(&compiled.mlir)?.create("OpenDocumentDemo")?;
    for name in expected {
        let record = take_action(name);
        instance.on(
            name,
            Rc::new(move |_| {
                record();
                Ok(None)
            }),
        )?;
    }
    exercise(
        instance,
        |ui, value| ui.set("writable", HostValue::Bool(value)).unwrap(),
        |ui| {
            ui.set("opened", HostValue::Bool(true)).unwrap();
            ui.invoke(
                "replace-draft",
                &[HostValue::String("Original text".into())],
            )
            .unwrap();
        },
        |ui| {
            ui.set("status", HostValue::String("Selection canceled".into()))
                .unwrap()
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
