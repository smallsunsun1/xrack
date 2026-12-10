use composition_host_aot::{CompositionHost, CompositionKeyboardForm};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn check_host_update<C: Component>(component: C, update: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(340.0, 210.0));
    assert_eq!(ui.node("counter").text("text"), Some("XRack count: 0"));
    ui.click("increment");
    assert_eq!(ui.node("counter").text("text"), Some("XRack count: 1"));
    ui.update(update);
    assert_eq!(ui.node("label").text("text"), Some("Host label B"));
    assert_eq!(ui.node("counter").text("text"), Some("XRack count: 1"));
}

fn check_keyboard_form_resize(component: impl Component) {
    let mut ui = UiDriver::headless(component, Size::new(340.0, 440.0));
    ui.click("editor");
    ui.fill_focused("Mei");
    ui.resize(Size::new(340.0, 215.0));
    assert_eq!(ui.focused(), Some("editor"));
    let submit = ui.bounds("submit");
    assert_eq!(submit.y + submit.height, 199.0);
    ui.click("submit");
    assert_eq!(ui.node("result").text("text"), Some("Saved draft: Mei"));
}

#[test]
fn host_resize_keeps_the_editor_and_bottom_action_live() -> Result<(), Box<dyn std::error::Error>> {
    check_keyboard_form_resize(CompositionKeyboardForm::new());
    let compiled =
        xrack_compiler::compile(include_str!("composition_host.xr"), "composition_host.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    check_keyboard_form_resize(program.create("CompositionKeyboardForm")?);
    Ok(())
}

#[test]
fn host_updates_keep_component_state_until_the_instance_is_replaced()
-> Result<(), Box<dyn std::error::Error>> {
    let viewport = Size::new(340.0, 210.0);
    check_host_update(CompositionHost::new(), |component| {
        component.set_host_label("Host label B".into());
    });
    let replacement = UiDriver::headless(CompositionHost::new(), viewport);
    assert_eq!(
        replacement.node("counter").text("text"),
        Some("XRack count: 0")
    );

    let compiled =
        xrack_compiler::compile(include_str!("composition_host.xr"), "composition_host.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    check_host_update(program.create("CompositionHost")?, |component| {
        component
            .set("host-label", HostValue::String("Host label B".into()))
            .unwrap();
    });
    let replacement = UiDriver::headless(program.create("CompositionHost")?, viewport);
    assert_eq!(
        replacement.node("counter").text("text"),
        Some("XRack count: 0")
    );
    Ok(())
}
