mod recording;
mod replay_scene;

use driving_sim_ui::DrivingSimulator;
use replay_scene::{MatchedCityReplay, city_step_millis, initialize_presentation_trace};
use xrack_runtime::Component;

fn main() -> Result<(), String> {
    let profile =
        initialize_presentation_trace(std::env::args_os().any(|arg| arg == "--profile-present"))?;
    let mut app = DrivingSimulator::new();
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--recording" {
            let path = arguments.next().ok_or("--recording requires a JSON file")?;
            let recording = recording::Recording::open(std::path::Path::new(&path))?;
            let frames = recording.prepare(&app.get_replay_assets())?;
            app.set_recording(recording::aot_frames(frames));
            app.set_selected(String::new());
            return xrack_platform_winit::run_with_frame_profile(app, profile);
        }
    }
    let matched = std::env::args_os().any(|argument| argument == "--matched-city-replay");
    if matched || std::env::args_os().any(|argument| argument == "--city-replay") {
        app.invoke_set_scenario(1);
        app.invoke_toggle_replay();
    }
    if matched {
        let period = city_step_millis(&app.render_shared())?;
        eprintln!("pilot_step_millis={period}");
        xrack_platform_winit::run_with_frame_profile(
            MatchedCityReplay::new(app, |app| Some(app.get_ticks())),
            profile,
        )
    } else {
        xrack_platform_winit::run_with_frame_profile(app, profile)
    }
}
