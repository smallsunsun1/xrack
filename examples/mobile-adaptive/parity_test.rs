#![cfg(test)]

use reports_ui::FieldReports;
use xrack_interpreter::load_mlir_file;
use xrack_runtime::{Component, Value};
use xrack_testing::{Size, UiDriver};

fn verify<C: Component>(component: C, protect: impl Fn(&mut C, bool)) {
    let narrow = Size::new(390.0, 540.0);
    let wide = Size::new(890.0, 540.0);
    let mut ui = UiDriver::headless(component, narrow);
    assert_eq!(ui.node("layout-status").text("text"), Some("One pane"));
    ui.click("pump");
    assert!(ui.try_click("pump").is_err());
    ui.click("site-button");
    assert_eq!(
        ui.node("site-label").text("text"),
        Some("North intake site")
    );
    ui.click("draft-input");
    ui.fill_focused("Inspect the coupling");
    assert_eq!(ui.focused(), Some("draft-input"));

    // Split view selection follows the safe content width, not the full screen.
    ui.set_window_geometry(wide, [100.0, 0.0, 100.0, 0.0], None)
        .unwrap();
    assert_eq!(ui.node("layout-status").text("text"), Some("One pane"));
    assert_eq!(ui.focused(), Some("draft-input"));
    ui.set_window_geometry(wide, [44.0, 0.0, 44.0, 21.0], None)
        .unwrap();
    assert_eq!(ui.node("layout-status").text("text"), Some("Two panes"));
    assert!(ui.can_hit("pump") && ui.can_hit("draft-input"));
    assert_eq!(ui.focused(), Some("draft-input"));
    assert_eq!(
        ui.node("draft-input").text("text"),
        Some("Inspect the coupling")
    );
    assert_eq!(
        ui.node("site-label").text("text"),
        Some("North intake site")
    );
    assert!(ui.bounds("draft-input").x > ui.bounds("pump").x + ui.bounds("pump").width);

    ui.resize(narrow);
    assert_eq!(ui.node("layout-status").text("text"), Some("One pane"));
    assert!(ui.try_click("pump").is_err());
    assert_eq!(ui.focused(), Some("draft-input"));
    assert_eq!(
        ui.node("draft-input").text("text"),
        Some("Inspect the coupling")
    );
    assert_eq!(
        ui.node("site-label").text("text"),
        Some("North intake site")
    );

    ui.update(|app| protect(app, true));
    ui.click("back-button");
    assert!(ui.can_hit("draft-input"));
    ui.update(|app| protect(app, false));
    ui.click("back-button");
    assert!(ui.can_hit("pump"));
    assert!(ui.try_click("draft-input").is_err());
    ui.click("valve");
    assert_eq!(
        ui.node("draft-input").text("text"),
        Some("Replace the seal")
    );
    ui.click("back-button");
    ui.click("pump");
    assert_eq!(
        ui.node("draft-input").text("text"),
        Some("Inspect the coupling")
    );
}

#[test]
fn resize_preserves_the_same_detail_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    verify(FieldReports::new(), FieldReports::set_protect_detail);
    let mlir = load_mlir_file("examples/mobile-adaptive/field-reports.mlir")?;
    verify(mlir.create("FieldReports")?, |app, value| {
        app.set("protect-detail", Value::Bool(value)).unwrap();
    });
    Ok(())
}
