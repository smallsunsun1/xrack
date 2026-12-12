use std::{cell::RefCell, rc::Rc};
use voice_ui::VoiceDemo;
use xrack_platform_winit::{
    ApplicationState, Desktop, LocalTask, spawn_local,
    voice::{VoiceCapture, VoiceFrame, VoicePlaybackWorker, VoicePlaybackWrite},
};

mod note;

xrack_platform_winit::mobile_main!(setup);

#[derive(Default)]
struct Session {
    capture: Option<Rc<VoiceCapture>>,
    playback: Option<Loopback>,
    task: Option<LocalTask<()>>,
}

struct Loopback {
    worker: VoicePlaybackWorker,
    playing: bool,
}

impl Loopback {
    fn write(&mut self, frame: &VoiceFrame) -> Result<bool, String> {
        if self.worker.push(frame).map_err(|error| error.to_string())?
            == VoicePlaybackWrite::Stopped
        {
            return Err("Playback interrupted".into());
        }
        if !self.playing
            && self
                .worker
                .played_samples()
                .map_err(|error| error.to_string())?
                > 0
        {
            self.playing = true;
            return Ok(true);
        }
        Ok(false)
    }
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = VoiceDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The voice window was released.")?;
    let stop_recording = note::attach(desktop, &window, &mut ui)?;
    let session = Rc::new(RefCell::new(Session::default()));
    let stop = {
        let session = session.clone();
        let weak = weak.clone();
        Rc::new(move || {
            let mut session = session.borrow_mut();
            let Some(task) = session.task.take() else {
                return;
            };
            if let Some(capture) = session.capture.take() {
                capture.stop();
            }
            session.playback.take();
            task.abort();
            if let Some(mut ui) = weak.upgrade() {
                ui.set_active(false);
                ui.set_status("Stopped".into());
                ui.set_loopback(false);
                ui.set_playback_status("Playback stopped".into());
            }
        })
    };
    let stop_for_button = stop.clone();
    ui.on_stop_input(move || stop_for_button());
    desktop.on_application_state_changed(move |state| {
        if state == ApplicationState::Background {
            stop();
            stop_recording();
        }
    })?;

    let loopback_session = session.clone();
    let loopback_ui = weak.clone();
    ui.on_start_loopback(move || {
        let Some(mut ui) = loopback_ui.upgrade() else {
            return;
        };
        let mut state = loopback_session.borrow_mut();
        if state.capture.is_none() || state.playback.is_some() {
            return;
        }
        match VoicePlaybackWorker::start() {
            Ok(playback) => {
                state.playback = Some(Loopback {
                    worker: playback,
                    playing: false,
                });
                ui.set_loopback(true);
                ui.set_playback_status("Opening playback".into());
            }
            Err(error) => ui.set_playback_status(error.to_string()),
        }
    });

    let loopback_session = session.clone();
    let loopback_ui = weak.clone();
    ui.on_stop_loopback(move || {
        loopback_session.borrow_mut().playback.take();
        if let Some(mut ui) = loopback_ui.upgrade() {
            ui.set_loopback(false);
            ui.set_playback_status("Playback stopped".into());
        }
    });

    ui.on_start_input(move || {
        let Some(mut ui) = weak.upgrade() else { return };
        if session.borrow().task.is_some() {
            return;
        }
        ui.set_status("Opening microphone".into());
        ui.set_active(true);
        ui.set_packet_count(0);
        ui.set_input_level(0);
        ui.set_playback_status("Playback idle".into());
        let window = window.clone();
        let weak = weak.clone();
        let running = session.clone();
        let task = spawn_local(async move {
            let result = async {
                let capture = Rc::new(window.start_voice_capture().await?);
                running.borrow_mut().capture = Some(capture.clone());
                let mut packets = 0_i64;
                let mut peak = 0.0_f32;
                while let Some(frame) = capture.recv().await.map_err(|error| error.to_string())? {
                    packets = packets.saturating_add(1);
                    let output = running
                        .borrow_mut()
                        .playback
                        .as_mut()
                        .map(|playback| playback.write(&frame));
                    match output {
                        Some(Err(message)) => {
                            running.borrow_mut().playback.take();
                            if let Some(mut ui) = weak.upgrade() {
                                ui.set_loopback(false);
                                ui.set_playback_status(message);
                            }
                        }
                        Some(Ok(true)) => {
                            if let Some(mut ui) = weak.upgrade() {
                                ui.set_playback_status("Playing PCM".into());
                            }
                        }
                        _ => {}
                    }
                    for sample in frame.samples {
                        peak = peak.max(sample.abs());
                    }
                    if packets == 1 || packets % 5 == 0 {
                        let Some(mut ui) = weak.upgrade() else { break };
                        ui.set_status("Receiving PCM".into());
                        ui.set_packet_count(packets);
                        ui.set_input_level((peak.min(1.0) * 100.0).round() as i64);
                        peak = 0.0;
                    }
                }
                Ok::<(), String>(())
            }
            .await;
            running.borrow_mut().capture.take();
            running.borrow_mut().playback.take();
            running.borrow_mut().task.take();
            if let Some(mut ui) = weak.upgrade() {
                ui.set_active(false);
                ui.set_status(result.err().unwrap_or_else(|| "Stopped".into()));
                ui.set_loopback(false);
                ui.set_playback_status("Playback stopped".into());
            }
        });
        match task {
            Ok(task) => session.borrow_mut().task = Some(task),
            Err(error) => {
                ui.set_active(false);
                ui.set_status(error.to_string());
            }
        }
    });
    Ok(())
}
