use std::{cell::RefCell, rc::Rc};
use voice_ui::VoiceDemo;
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(component: C, apply_frame: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 550.0));
    assert!(ui.node("start").boolean("enabled", true));
    assert!(!ui.node("stop").boolean("enabled", true));
    assert!(!ui.node("loopback-start").boolean("enabled", true));
    ui.click("start");
    ui.update(apply_frame);
    assert!(!ui.node("start").boolean("enabled", true));
    assert!(ui.node("stop").boolean("enabled", true));
    assert_eq!(ui.node("status-value").text("text"), Some("Receiving PCM"));
    assert_eq!(ui.node("packet-value").text("text"), Some("PCM frames: 5"));
    assert_eq!(ui.node("level-value").text("text"), Some("Peak level: 25%"));
    assert!(ui.node("loopback-start").boolean("enabled", true));
    ui.click("loopback-start");
    ui.click("stop");
}

#[test]
fn meter_and_capture_controls_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let expected = ["start-input", "start-loopback", "stop-input"];
    let mut aot = VoiceDemo::new();
    let start = actions.clone();
    let stop = actions.clone();
    let playback = actions.clone();
    aot.on_start_input(move || start.borrow_mut().push("start-input"));
    aot.on_stop_input(move || stop.borrow_mut().push("stop-input"));
    aot.on_start_loopback(move || playback.borrow_mut().push("start-loopback"));
    exercise(aot, |app| {
        app.set_active(true);
        app.set_packet_count(5);
        app.set_input_level(25);
        app.set_status("Receiving PCM".into());
    });
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("voice.xr"), "voice.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("VoiceDemo")?;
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
    exercise(interpreted, |app| {
        app.set("active", HostValue::Bool(true)).unwrap();
        app.set("packet-count", HostValue::Int(5)).unwrap();
        app.set("input-level", HostValue::Int(25)).unwrap();
        app.set("status", HostValue::String("Receiving PCM".into()))
            .unwrap();
    });
    assert_eq!(actions.take(), expected);
    Ok(())
}
