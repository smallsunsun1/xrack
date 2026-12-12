use barcode_ui::BarcodeReaderDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

const ACTIONS: [(&str, &str); 6] = [
    ("live", "scan-live"),
    ("take", "take-photo"),
    ("choose", "choose-photo"),
    ("sample", "scan-sample"),
    ("blank", "scan-blank"),
    ("save", "save-sample"),
];
const CONTENTS: &str = "code128: XRACK-042 | qr: https://example.org/票据";

fn exercise<C: Component>(component: C, start: impl FnOnce(&mut C), finish: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 540.0));
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Scan live or choose an image")
    );
    ui.click("live");
    ui.update(start);
    for (id, _) in ACTIONS {
        assert!(
            ui.try_click(id).is_err(),
            "{id} must be disabled while busy"
        );
    }
    ui.update(finish);
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Barcodes decoded")
    );
    assert_eq!(ui.node("contents-label").text("text"), Some(CONTENTS));
    for (id, _) in &ACTIONS[1..] {
        ui.click(id);
    }
}

#[test]
fn actions_and_decode_result_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let record = |name| {
        let actions = actions.clone();
        move || actions.borrow_mut().push(name)
    };
    let mut aot = BarcodeReaderDemo::new();
    aot.on_scan_live(record("scan-live"));
    aot.on_take_photo(record("take-photo"));
    aot.on_choose_photo(record("choose-photo"));
    aot.on_scan_sample(record("scan-sample"));
    aot.on_scan_blank(record("scan-blank"));
    aot.on_save_sample(record("save-sample"));
    exercise(
        aot,
        |app| app.set_busy(true),
        |app| {
            app.set_busy(false);
            app.set_status("Barcodes decoded".into());
            app.set_contents(CONTENTS.into());
        },
    );
    let expected = ACTIONS.map(|(_, name)| name);
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("reader.xr"), "reader.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("BarcodeReaderDemo")?;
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
        |app| app.set("busy", HostValue::Bool(true)).unwrap(),
        |app| {
            app.set("busy", HostValue::Bool(false)).unwrap();
            app.set("status", HostValue::String("Barcodes decoded".into()))
                .unwrap();
            app.set("contents", HostValue::String(CONTENTS.into()))
                .unwrap();
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
