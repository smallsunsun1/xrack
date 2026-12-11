use speech_ui::SpeechDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Size, UiDriver};

fn exercise<C: Component>(
    component: C,
    started: impl FnOnce(&mut C),
    stopped: impl FnOnce(&mut C),
) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 460.0));
    assert!(ui.try_click("stop-button").is_err());
    ui.click("read");
    ui.update(started);
    assert!(ui.try_click("read").is_err());
    assert_eq!(ui.node("status-label").text("text"), Some("Reading"));
    ui.click("stop-button");
    ui.update(stopped);
    assert_eq!(
        ui.node("status-label").text("text"),
        Some("Reading stopped")
    );
    ui.click("read");
}

#[test]
fn speech_controls_match_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    let events = Rc::new(RefCell::new(Vec::new()));
    let record = |name| {
        let events = events.clone();
        move || events.borrow_mut().push(name)
    };
    let mut ui = SpeechDemo::new();
    ui.on_speak(record("speak"));
    ui.on_stop(record("stop"));
    exercise(
        ui,
        |ui| {
            ui.set_reading(true);
            ui.set_status("Reading".into());
        },
        |ui| {
            ui.set_reading(false);
            ui.set_status("Reading stopped".into());
        },
    );
    assert_eq!(events.take(), ["speak", "stop", "speak"]);

    let compiled = xrack_compiler::compile(include_str!("reader.xr"), "reader.xr")?;
    let ui = load_mlir(&compiled.mlir)?.create("SpeechDemo")?;
    for name in ["speak", "stop"] {
        let record = record(name);
        ui.on(
            name,
            Rc::new(move |_| {
                record();
                Ok(None)
            }),
        )?;
    }
    exercise(
        ui,
        |ui| {
            ui.set("reading", HostValue::Bool(true)).unwrap();
            ui.set("status", HostValue::String("Reading".into()))
                .unwrap();
        },
        |ui| {
            ui.set("reading", HostValue::Bool(false)).unwrap();
            ui.set("status", HostValue::String("Reading stopped".into()))
                .unwrap();
        },
    );
    assert_eq!(events.take(), ["speak", "stop", "speak"]);
    Ok(())
}
