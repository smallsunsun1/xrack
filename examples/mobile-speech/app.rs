use speech_ui::SpeechDemo;
use xrack_platform_winit::{Desktop, SpeechOptions, SpeechOutcome, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = SpeechDemo::new();
    let weak = ui.as_weak();
    desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The speech view was released.")?;
    let reader = desktop.clone();
    ui.on_speak(move || {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let weak = weak.clone();
        let reader = reader.clone();
        let text = ui.get_speech_text();
        let language = ui.get_language();
        let options = SpeechOptions {
            language: (!language.trim().is_empty()).then_some(language),
            ..Default::default()
        };
        ui.set_reading(true);
        ui.set_status("Reading".into());
        if let Err(error) = spawn_local(async move {
            let outcome = reader.speak_text(&text, options).await;
            if let Some(mut ui) = weak.upgrade() {
                ui.set_reading(false);
                ui.set_status(match outcome {
                    Ok(SpeechOutcome::Completed) => "Finished reading".into(),
                    Ok(SpeechOutcome::Stopped) => "Reading stopped".into(),
                    Err(error) => error,
                });
            }
        }) {
            ui.set_reading(false);
            ui.set_status(error.to_string());
        }
    });
    let desktop = desktop.clone();
    ui.on_stop(move || {
        let _ = desktop.stop_speech();
    });
    Ok(())
}
