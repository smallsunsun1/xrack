mod recording;
mod replay_scene;

use recording::{Recording, interpreter_frames};
use std::path::{Path, PathBuf};
use xrack_interpreter::live::{LiveComponent, LiveUi, PreparedUi, SavedSources};
use xrack_runtime::Value;

struct PilotLive {
    _component: LiveComponent<Self>,
}

impl LiveUi for PilotLive {
    fn from_live(component: LiveComponent<Self>) -> Self {
        Self {
            _component: component,
        }
    }
}

fn prepare(source: &Path, saved: &SavedSources) -> Result<PreparedUi, String> {
    let text = saved
        .get(source)
        .ok_or("Pilot source is not available")?
        .as_ref()
        .map_err(|error| format!("{}: {error:?}", source.display()))?;
    let buffers = saved
        .iter()
        .filter(|(path, _)| path.as_path() != source)
        .filter_map(|(path, text)| text.as_ref().ok().map(|text| (path.clone(), text.clone())))
        .collect();
    let source = source.to_str().ok_or("Pilot source path is not UTF-8")?;
    let module = xrack_compiler::prepare_preview(text, source, buffers)
        .map_err(|error| error.to_string())?;
    Ok(PreparedUi {
        mlir: module.module.to_mlir(),
        inputs: module.inputs,
    })
}

fn main() -> Result<(), String> {
    let profile = replay_scene::initialize_presentation_trace(
        std::env::args_os().any(|arg| arg == "--profile-present"),
    )?;
    let project = std::env::var_os("XRACK_LIVE_PROJECT")
        .or_else(|| std::env::var_os("BUILD_WORKSPACE_DIRECTORY"))
        .map_or_else(std::env::current_dir, |path| Ok(PathBuf::from(path)))
        .map_err(|error| error.to_string())?;
    let live = LiveComponent::<PilotLive>::open_with(
        "examples/driving_sim/driving_sim.xr",
        "DrivingSimulator",
        Some(&project),
        prepare,
    )?;
    let app = live.component();
    let path = std::env::args_os()
        .skip(1)
        .find(|arg| arg != "--profile-present")
        .map_or_else(
            || project.join("examples/driving_sim/recording_sample.json"),
            PathBuf::from,
        );
    let recording = Recording::open(&path)?;
    let instance = app.current();
    let Value::SceneObjects(assets) = instance
        .get("replay-assets")
        .map_err(|error| error.to_string())?
    else {
        return Err("Pilot replay assets are unavailable".into());
    };
    instance
        .set("recording", interpreter_frames(recording.prepare(&assets)?))
        .map_err(|error| error.to_string())?;
    instance
        .set("selected", Value::from(String::new()))
        .map_err(|error| error.to_string())?;
    xrack_platform_winit::run_with_frame_profile(app, profile)
}
