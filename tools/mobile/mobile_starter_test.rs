use mobile_starter_ui::App;
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise(component: impl Component) {
    let mut ui = UiDriver::headless(component, Size::new(320.0, 560.0));
    assert_eq!(ui.node("total").text("text"), Some("Taps: 0"));
    assert!(!ui.node("reset").boolean("primary", true));
    assert!(ui.node("add").boolean("primary", false));
    assert!(!ui.node("reset").boolean("enabled", true));
    assert!(ui.try_click("reset").is_err());

    // Rotate the same instance and dock it in a tablet-sized window.
    for (count, (width, height)) in [(320.0, 560.0), (690.0, 272.0), (1024.0, 768.0)]
        .into_iter()
        .enumerate()
    {
        ui.resize(Size::new(width, height));
        let panel = ui.bounds("card");
        assert!(panel.width <= 420.0 && panel.width <= width - 32.0);
        assert!((panel.x + panel.width / 2.0 - width / 2.0).abs() < 1.0);
        assert!((panel.y + panel.height / 2.0 - height / 2.0).abs() < 1.0);
        let add = ui.bounds("add");
        let reset = ui.bounds("reset");
        assert!(reset.x + reset.width <= add.x);
        for button in [add, reset] {
            assert!((44.0..=56.0).contains(&button.height), "{button:?}");
            assert!(button.width >= 44.0);
            assert!(button.x >= 0.0 && button.x + button.width <= width);
            assert!(button.y >= 0.0 && button.y + button.height <= height);
        }
        ui.click("add");
        let expected = format!("Taps: {}", count + 1);
        assert_eq!(ui.node("total").text("text"), Some(expected.as_str()));
        assert!(ui.node("reset").boolean("enabled", false));
    }
    ui.click("reset");
    assert_eq!(ui.node("total").text("text"), Some("Taps: 0"));
    assert!(!ui.node("reset").boolean("enabled", true));
}

#[test]
fn standalone_mobile_starter_works_in_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>>
{
    let source = std::fs::read_to_string("tools/mobile_starter.xr")?;
    let compiled = xrack_compiler::compile(&source, "mobile_starter.xr")?;
    exercise(App::new());
    exercise(xrack_interpreter::load_mlir(&compiled.mlir)?.create("App")?);
    Ok(())
}
