use std::{cell::RefCell, path::PathBuf, rc::Rc};
use tempfile::TempDir;
use voice_ui::VoiceDemo;
use xrack_platform_winit::{Desktop, DesktopWindow, spawn_local, voice::VoiceRecorder};

#[derive(Default)]
struct Note {
    last_file: Option<PathBuf>,
    next: u64,
    recording: Option<Rc<VoiceRecorder>>,
    stop_requested: bool,
}

pub fn attach(
    desktop: &Desktop,
    window: &DesktopWindow,
    ui: &mut VoiceDemo,
) -> Result<impl Fn() + 'static, String> {
    let storage = Rc::new(
        tempfile::Builder::new()
            .prefix("xrack-voice-notes-")
            .tempdir_in(desktop.application_cache_dir()?)
            .map_err(|error| error.to_string())?,
    );
    let note = Rc::new(RefCell::new(Note::default()));
    let weak = ui.as_weak();
    let stop = {
        let note = note.clone();
        let weak = weak.clone();
        move || {
            let Some(mut ui) = weak.upgrade() else { return };
            if !ui.get_note_active() {
                return;
            }
            let mut state = note.borrow_mut();
            state.stop_requested = true;
            if let Some(recorder) = &state.recording {
                recorder.stop();
            }
            ui.set_note_status("Finishing recording".into());
        }
    };
    ui.on_stop_note(stop.clone());

    let record_note = note.clone();
    let record_ui = weak.clone();
    let record_window = window.clone();
    let record_storage = storage.clone();
    ui.on_start_note(move || {
        let Some(mut ui) = record_ui.upgrade() else {
            return;
        };
        if ui.get_active() || ui.get_note_active() || ui.get_note_exporting() {
            return;
        }
        let file = {
            let mut state = record_note.borrow_mut();
            state.next += 1;
            state.stop_requested = false;
            record_storage
                .path()
                .join(format!("voice-note-{}.wav", state.next))
        };
        ui.set_note_active(true);
        ui.set_note_status("Opening recorder".into());
        let weak = record_ui.clone();
        let note = record_note.clone();
        let window = record_window.clone();
        let storage = record_storage.clone();
        if let Err(error) = spawn_local(async move {
            let _storage: Rc<TempDir> = storage;
            let result = async {
                let recording = Rc::new(window.start_voice_recording(file, 300).await?);
                if note.borrow().stop_requested {
                    recording.stop();
                } else if let Some(mut ui) = weak.upgrade() {
                    ui.set_note_status("Recording voice note".into());
                }
                note.borrow_mut().recording = Some(recording.clone());
                recording.wait().await.map_err(|error| error.to_string())
            }
            .await;
            note.borrow_mut().recording = None;
            let Some(mut ui) = weak.upgrade() else { return };
            ui.set_note_active(false);
            match result {
                Ok(recording) => {
                    let path = recording.path().to_path_buf();
                    ui.set_note_source(path.to_string_lossy().into_owned());
                    if let Some(replaced) = note.borrow_mut().last_file.replace(path) {
                        let _ = std::fs::remove_file(replaced);
                    }
                    ui.set_note_duration(recording.duration().as_millis() as i64);
                    ui.set_note_status("Recording ready".into());
                }
                Err(error) => ui.set_note_status(error),
            }
        }) {
            ui.set_note_active(false);
            ui.set_note_status(error.to_string());
        }
    });

    let export_window = window.clone();
    ui.on_export_note(move || {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_note_active() || ui.get_note_exporting() {
            return;
        }
        let Some(path) = note.borrow().last_file.as_ref().cloned() else {
            return;
        };
        ui.set_note_exporting(true);
        let window = export_window.clone();
        let weak = weak.clone();
        let storage = storage.clone();
        if let Err(error) = spawn_local(async move {
            let _storage = storage;
            let result = window.export_file(path).await;
            if let Some(mut ui) = weak.upgrade() {
                ui.set_note_exporting(false);
                ui.set_note_status(match result {
                    Ok(true) => "Recording exported".into(),
                    Ok(false) => "Export canceled".into(),
                    Err(error) => error,
                });
            }
        }) {
            ui.set_note_exporting(false);
            ui.set_note_status(error.to_string());
        }
    });
    Ok(stop)
}
