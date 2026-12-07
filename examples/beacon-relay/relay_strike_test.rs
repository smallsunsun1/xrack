use relay_strike_ui::RelayStrike;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Value};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted() -> TestResult<Instance> {
    const FILE: &str = "examples/beacon-relay/relay-strike.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("relay-strike.xr"), FILE, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let instance = program.create("RelayStrike")?;
    instance.set("realtime", Value::Bool(false))?;
    Ok(instance)
}

fn drive<C: Component>(component: C, advance: impl Fn(&mut C, f64)) -> UiDriver<C> {
    let mut ui = UiDriver::headless(component, Size::new(552.0, 366.0));
    ui.click("strike-button");
    assert_eq!(ui.node("status").text("text"), Some("Winding up"));
    assert!(!ui.node("strike-button").boolean("enabled", true));
    ui.update(|app| advance(app, 0.49));
    assert_eq!(ui.node("status").text("text"), Some("Winding up"));
    ui.click("move-button");
    ui.update(|app| advance(app, 0.01));
    assert_eq!(ui.node("status").text("text"), Some("Strike missed"));
    ui.update(|app| advance(app, 0.5));
    assert!(ui.node("strike-button").boolean("enabled", false));

    ui.click("strike-button");
    ui.update(|app| advance(app, 0.25));
    ui.click("move-button");
    ui.update(|app| advance(app, 0.25));
    assert_eq!(ui.node("status").text("text"), Some("Relay charged"));
    ui.update(|app| advance(app, 4.0));
    assert_eq!(ui.node("status").text("text"), Some("Relay charged"));
    ui
}

#[test]
fn input_only_starts_the_swing_and_the_contact_frame_decides_the_result() -> TestResult {
    let mut native = RelayStrike::new();
    native.set_realtime(false);
    let aot = drive(native, RelayStrike::invoke_advance);
    let live = drive(interpreted()?, |app, elapsed| {
        app.invoke("advance", &[elapsed.into()]).unwrap();
    });
    assert_eq!(aot.component().get_contact_frame(), 2);
    assert_eq!(aot.component().get_hits(), 1);
    assert_eq!(aot.component().get_misses(), 1);
    for (property, value) in [("contact-frame", 2_i64), ("hits", 1_i64), ("misses", 1_i64)] {
        assert_eq!(live.component().get(property)?, Value::Int(value));
    }
    assert_eq!(live.component().take_error(), None);
    Ok(())
}
