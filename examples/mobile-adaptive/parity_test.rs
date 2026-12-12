use reports_ui::FieldReports;
use xrack_interpreter::load_mlir_file;
use xrack_runtime::{Component, Value, WindowGeometry};
use xrack_testing::{Size, UiDriver};

fn verify<C: Component>(component: C, protect: impl Fn(&mut C, bool)) {
    let narrow = Size::new(390.0, 540.0);
    let wide = Size::new(890.0, 540.0);
    let geometry = |size: Size| WindowGeometry {
        size: [f64::from(size.width), f64::from(size.height)],
        ..Default::default()
    };
    component.publish_window_geometry(geometry(narrow));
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

    ui.resize(wide);
    ui.update(|app| app.publish_window_geometry(geometry(wide)));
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
    ui.update(|app| app.publish_window_geometry(geometry(narrow)));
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
