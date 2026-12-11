use power_ui::PowerDemo;
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(component: C, update: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 400.0));
    assert_eq!(ui.node("power").text("text"), Some("Power saver: Off"));
    assert_eq!(ui.node("thermal").text("text"), Some("Thermal: Unknown"));
    ui.update(update);
    assert_eq!(ui.node("power").text("text"), Some("Power saver: On"));
    assert_eq!(ui.node("thermal").text("text"), Some("Thermal: Serious"));
}

#[test]
fn power_panel_displays_the_same_update_on_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    exercise(PowerDemo::new(), |panel| {
        panel.set_low_power_mode(true);
        panel.set_thermal_state("Serious".into());
    });

    let output = xrack_compiler::compile(include_str!("power.xr"), "power.xr")?;
    exercise(load_mlir(&output.mlir)?.create("PowerDemo")?, |panel| {
        panel.set("low-power-mode", HostValue::Bool(true)).unwrap();
        panel
            .set("thermal-state", HostValue::String("Serious".into()))
            .unwrap();
    });
    Ok(())
}
