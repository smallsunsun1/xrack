use std::{cell::RefCell, rc::Rc};
use voice_ui::VoiceDemo;
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(
    component: C,
    apply_frame: impl FnOnce(&mut C),
    set_output: impl Fn(&mut C, bool, &str),
) {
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
    ui.update(|app| set_output(app, true, "Playing PCM"));
    assert_eq!(
        ui.node("loopback-start").text("text"),
        Some("Stop local loopback")
    );
    ui.click("loopback-start");
    ui.update(|app| set_output(app, false, "Playback stopped"));
    assert_eq!(ui.node("status-value").text("text"), Some("Receiving PCM"));
    assert_eq!(
        ui.node("loopback-start").text("text"),
        Some("Start local loopback")
    );
    ui.click("loopback-start");
    ui.update(|app| set_output(app, true, "Playing PCM"));
    ui.update(|app| set_output(app, false, "Playback interrupted"));
    assert_eq!(
        ui.node("output-value").text("text"),
        Some("Playback interrupted")
    );
    assert_eq!(ui.node("status-value").text("text"), Some("Receiving PCM"));
    assert!(ui.node("stop").boolean("enabled", true));
    assert!(ui.node("loopback-start").boolean("enabled", true));
    ui.click("loopback-start");
    ui.update(|app| set_output(app, true, "Playing PCM"));
    assert_eq!(ui.node("output-value").text("text"), Some("Playing PCM"));
    ui.click("stop");
}

#[test]
fn meter_and_capture_controls_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let expected = [
        "start-input",
        "start-loopback",
        "stop-loopback",
        "start-loopback",
        "start-loopback",
        "stop-input",
    ];
    let mut aot = VoiceDemo::new();
    let start = actions.clone();
    let stop = actions.clone();
    let playback = actions.clone();
    let stop_playback = actions.clone();
    aot.on_start_input(move || start.borrow_mut().push("start-input"));
    aot.on_stop_input(move || stop.borrow_mut().push("stop-input"));
    aot.on_start_loopback(move || playback.borrow_mut().push("start-loopback"));
    aot.on_stop_loopback(move || stop_playback.borrow_mut().push("stop-loopback"));
    exercise(
        aot,
        |app| {
            app.set_active(true);
            app.set_packet_count(5);
            app.set_input_level(25);
            app.set_status("Receiving PCM".into());
        },
        |app, playing, status| {
            app.set_loopback(playing);
            app.set_playback_status(status.into());
        },
    );
    assert_eq!(actions.take(), expected);

    let compiled = xrack_compiler::compile(include_str!("voice.xr"), "voice.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("VoiceDemo")?;
    for name in [
        "start-input",
        "start-loopback",
        "stop-loopback",
        "stop-input",
    ] {
        let actions = actions.clone();
        interpreted.on(
            name,
            Rc::new(move |_| {
                actions.borrow_mut().push(name);
                Ok(None)
            }),
        )?;
    }
    exercise(
        interpreted,
        |app| {
            app.set("active", HostValue::Bool(true)).unwrap();
            app.set("packet-count", HostValue::Int(5)).unwrap();
            app.set("input-level", HostValue::Int(25)).unwrap();
            app.set("status", HostValue::String("Receiving PCM".into()))
                .unwrap();
        },
        |app, playing, status| {
            app.set("loopback", HostValue::Bool(playing)).unwrap();
            app.set("playback-status", HostValue::String(status.into()))
                .unwrap();
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}

fn exercise_note<C: Component>(
    component: C,
    begin: impl FnOnce(&mut C),
    finish: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 800.0));
    assert!(ui.node("note-start").boolean("enabled", true));
    assert!(!ui.node("note-stop").boolean("enabled", true));
    assert!(!ui.node("note-export").boolean("enabled", true));
    ui.click("note-start");
    ui.update(begin);
    assert!(!ui.node("start").boolean("enabled", true));
    assert!(!ui.node("note-export").boolean("enabled", true));
    assert!(ui.node("note-stop").boolean("enabled", true));
    ui.click("note-stop");
    ui.update(finish);
    assert!(ui.node("note-start").boolean("enabled", true));
    assert!(!ui.node("note-stop").boolean("enabled", true));
    assert_eq!(
        ui.node("note-status-value").text("text"),
        Some("Recording ready")
    );
    assert_eq!(
        ui.node("note-duration-value").text("text"),
        Some("Length: 1500 ms")
    );
    ui.click("note-export");
}

#[test]
fn recording_and_export_actions_match_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let expected = ["start-note", "stop-note", "export-note"];
    let mut aot = VoiceDemo::new();
    let start = actions.clone();
    let stop = actions.clone();
    let export = actions.clone();
    aot.on_start_note(move || start.borrow_mut().push("start-note"));
    aot.on_stop_note(move || stop.borrow_mut().push("stop-note"));
    aot.on_export_note(move || export.borrow_mut().push("export-note"));
    exercise_note(
        aot,
        |app| app.set_note_active(true),
        |app| {
            app.set_note_active(false);
            app.set_note_source("voice-note.wav".into());
            app.set_note_duration(1500);
            app.set_note_status("Recording ready".into());
        },
    );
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
    exercise_note(
        interpreted,
        |app| app.set("note-active", HostValue::Bool(true)).unwrap(),
        |app| {
            app.set("note-active", HostValue::Bool(false)).unwrap();
            app.set("note-source", HostValue::String("voice-note.wav".into()))
                .unwrap();
            app.set("note-duration", HostValue::Int(1500)).unwrap();
            app.set("note-status", HostValue::String("Recording ready".into()))
                .unwrap();
        },
    );
    assert_eq!(actions.take(), expected);
    Ok(())
}
