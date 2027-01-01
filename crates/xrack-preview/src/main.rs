//! Long-lived offscreen preview host used by the VS Code extension.

mod dispatch;
mod inspection;
mod physics;
mod render;

use inspection::{
    has_scene_viewport, inspect, is_false, render_schedule, viewport_statistics_json,
};
use physics::{world_batch, world_offset, world_snapshot};

#[cfg(xrack_windows_allocator)]
use xrack_windows_allocator as _;

mod dialog;
mod game_file;
mod replay;
mod scene_edit;
mod scene_measure;
mod timeline;
mod windows;

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::PathBuf,
    rc::Rc,
};
use windows::Windows;
use xrack_compiler::PreviewModule;
use xrack_interpreter::debugger::{Action as DebugAction, Breakpoints, Debugger, Stop};
use xrack_interpreter::{Error, Instance, Program};
use xrack_layout::{ActivationKey, EditAction, NavigationKey, Point};
use xrack_renderer_wgpu::{
    HeadlessRendererStartup, Renderer,
    preview::{GamepadInput, PointerContact, PreviewScene},
};
use xrack_runtime::ItemKind;
use xrack_runtime::{CursorShape, KeyEvent, KeyModifiers, PointerButton, PointerEvent, Value};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SplitPhase {
    Start,
    Move,
    Finish,
    Cancel,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PointerPhase {
    Press,
    Move,
    Release,
    Cancel,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ContactButton {
    #[default]
    Primary,
    Secondary,
    Middle,
}

impl From<ContactButton> for PointerButton {
    fn from(button: ContactButton) -> Self {
        match button {
            ContactButton::Primary => Self::Primary,
            ContactButton::Secondary => Self::Secondary,
            ContactButton::Middle => Self::Middle,
        }
    }
}

fn primary_contact() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DelayKey {
    Enter,
    Space,
}

impl From<DelayKey> for ActivationKey {
    fn from(key: DelayKey) -> Self {
        match key {
            DelayKey::Enter => Self::Enter,
            DelayKey::Space => Self::Space,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
enum CompositionPhase {
    Start,
    Update { text: String },
    Commit { text: String },
    Cancel,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Load {
        filename: String,
        text: String,
        #[serde(default)]
        buffers: BTreeMap<PathBuf, String>,
        component: Option<String>,
        scale: Option<f32>,
        startup: Option<String>,
        #[serde(default)]
        keep_game: bool,
    },
    LoadMlir {
        filename: PathBuf,
        component: Option<String>,
    },
    Activate {
        scene_selection: Option<scene_edit::ReloadSelection>,
    },
    DebugBreakpoints {
        breakpoints: Breakpoints,
    },
    DebugResume {
        action: ResumeAction,
        breakpoints: Breakpoints,
    },
    Frame,
    AnimationGraph {
        id: String,
    },
    WorldOffset {
        child: i64,
        ticket: String,
        parent: i64,
        parent_ticket: String,
    },
    WorldStep {
        steps: i64,
        threshold: Option<f64>,
    },
    WorldDrive {
        id: String,
        first_ticket: String,
        second_ticket: String,
        target: f64,
    },
    WorldImpulse {
        index: i64,
        ticket: String,
        amount: [f64; 3],
    },
    WorldBatch {
        edits: Vec<PlacementEdit>,
    },
    WorldFrame {
        index: i64,
        ticket: String,
        center: [f64; 2],
        position: [f64; 3],
        transform: Option<PlacementTransform>,
    },
    WorldSnapshot {
        #[serde(default)]
        id: String,
        since: Option<String>,
        views: Option<scene_edit::WorldViews>,
    },
    CurveFrame {
        time: f64,
        slot: i64,
        values: [f64; 4],
    },
    IkFrame {
        time: f64,
        slot: i64,
        point: [f64; 3],
    },
    JointFrame {
        clip: String,
        time: f64,
        yaw: f64,
        pitch: f64,
        strength: f64,
        joints: [Vec<i64>; 2],
    },
    PauseSimulation {
        paused: bool,
    },
    StepSimulation,
    RecordSimulation {
        enabled: bool,
        revision: u32,
    },
    SeekSimulation {
        index: usize,
        revision: u32,
    },
    LoadReplay {
        tokens: Vec<String>,
    },
    SaveReplay,
    LoadGameSave {
        tokens: Vec<String>,
    },
    SaveGameSave,
    LoadStage {
        contents: String,
    },
    ReloadStage {
        contents: String,
    },
    SaveStage,
    Inspect,
    SceneTree,
    SelectSceneNode {
        viewport_path: Vec<usize>,
        row: Option<u32>,
        id: String,
        node_reference: Option<String>,
    },
    SelectSceneInstance {
        viewport_path: Vec<usize>,
        row: u32,
        mesh_node: i64,
        index: i64,
        node_reference: Option<String>,
    },
    FrameSceneSelection {
        viewport_path: Vec<usize>,
        row: u32,
        instance: Option<[i64; 2]>,
    },
    UseSceneCamera {
        viewport_path: Vec<usize>,
        row: u32,
        id: String,
    },
    NavigateSceneCamera {
        orbit: [f64; 2],
        pan: [f64; 2],
        zoom: f64,
    },
    ResetSceneCamera,
    PickSceneObject {
        x: f32,
        y: f32,
        #[serde(default)]
        parent: bool,
    },
    MeasureScenePoint {
        x: f32,
        y: f32,
        #[serde(default)]
        follow_surface: bool,
    },
    UndoSceneMeasurement,
    ClearSceneMeasurement,
    ViewportStatistics {
        enabled: bool,
    },
    RestoreWindow,
    Scale {
        scale: f32,
    },
    SelectWindow {
        window: Option<u64>,
    },
    NativeDialogResult {
        id: u64,
        #[serde(flatten)]
        result: dialog::Response,
    },
    ClipboardResult {
        id: u64,
        success: bool,
        #[serde(default)]
        text: String,
    },
    Escape,
    Gamepad {
        input: serde_json::Value,
    },
    Key {
        key: String,
        text: String,
        pressed: bool,
        repeat: bool,
        control: bool,
        shift: bool,
        alt: bool,
        meta: bool,
        primary: bool,
        #[serde(default)]
        macos: Option<bool>,
    },
    Click {
        x: f32,
        y: f32,
    },
    ContextMenu {
        x: f32,
        y: f32,
    },
    Hover {
        x: f32,
        y: f32,
    },
    Leave,
    Pointer {
        phase: PointerPhase,
        x: f32,
        y: f32,
        #[serde(default)]
        click: bool,
        #[serde(default)]
        pan: bool,
        #[serde(default)]
        contact: u64,
        #[serde(default = "primary_contact")]
        primary: bool,
        #[serde(default)]
        touch: bool,
        #[serde(default)]
        button: ContactButton,
        #[serde(default)]
        control: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
    },
    FileDrag {
        sequence: u64,
        x: f32,
        y: f32,
        paths: Vec<String>,
        #[serde(default)]
        drop: bool,
    },
    FileDragLeave {
        sequence: u64,
    },
    DelayKey {
        key: Option<DelayKey>,
        pressed: bool,
    },
    SplitDrag {
        phase: SplitPhase,
        x: f32,
        y: f32,
        start: Option<(f32, f32)>,
    },
    Wheel {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        control: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        meta: bool,
        lines: Option<(f32, f32)>,
    },
    Edit {
        action: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        select: bool,
    },
    Composition {
        id: u64,
        #[serde(flatten)]
        phase: CompositionPhase,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ResumeAction {
    Continue,
    StepIn,
    Next,
    StepOut,
    Disconnect,
}

#[derive(Debug, Default, Serialize)]
struct Reply {
    #[serde(skip_serializing_if = "Option::is_none")]
    debug_locations: Option<Breakpoints>,
    components: Vec<String>,
    inputs: Vec<PathBuf>,
    component: Option<String>,
    error: Option<String>,
    unsupported: bool,
    image_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    joint_frame: Option<JointFrame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ik_frame: Option<IkPose>,
    #[serde(skip_serializing_if = "Option::is_none")]
    curve_frame: Option<BTreeMap<String, f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    animation_graph: Option<AnimationGraphSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    world_snapshot: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    world_offset: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    world_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    world_advance: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<[u32; 2]>,
    next_frame_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    simulation: Option<SimulationSnapshot>,
    table_tab_enabled: bool,
    control_navigation_enabled: bool,
    menu_open: bool,
    cursor: Option<&'static str>,
    ime_area: Option<[f32; 3]>,
    delay_keyboard_enabled: bool,
    #[serde(skip_serializing_if = "is_false")]
    gamepad_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    clipboard: Option<Clipboard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_dialog: Option<dialog::Panel>,
    #[serde(skip_serializing_if = "is_false")]
    window_closed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_minimized: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    windows: Vec<windows::Description>,
    window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inspection: Option<Inspection>,
    #[serde(skip_serializing_if = "is_false")]
    scene_editing: bool,
    #[serde(skip_serializing_if = "is_false")]
    camera_framed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    replay_files: Option<game_file::FileCapabilities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replay_loaded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replay_tokens: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game_save_files: Option<game_file::FileCapabilities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game_save_loaded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game_save_tokens: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage_files: Option<game_file::FileCapabilities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage_loaded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage_contents: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    camera_overridden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_object: Option<scene_edit::InspectedSceneObject>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_tree: Option<scene_edit::SceneTree>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_measurement: Option<scene_measure::MeasurementReadout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    viewport_statistics: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct SimulationSnapshot {
    paused: bool,
    steps: u64,
    clocks: Vec<GameClockSample>,
    values: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeline: Option<timeline::Status>,
}

#[derive(Debug, Serialize)]
struct GameClockSample {
    // JS numbers cannot represent every tick counter exactly.
    tick: String,
    rate: u32,
    scale: f64,
}

#[derive(Debug, Serialize)]
struct Inspection {
    elements: Vec<InspectedElement>,
    truncated: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    properties: Vec<InspectedProperty>,
}

#[derive(Debug, Serialize)]
struct InspectedProperty {
    name: String,
    kind: String,
    writable: bool,
}

/// A declaration can be anonymous or have the same id as another mount.
/// Index by the compiled module's preorder slot, never by the label.
type RenderSchedule = BTreeMap<u32, RenderBranch>;

#[derive(Clone, Debug, Serialize)]
struct RenderBranch {
    component: String,
    slot: usize,
    inputs: Vec<String>,
}

#[derive(Debug, Serialize)]
struct InspectedElement {
    #[serde(skip_serializing_if = "Option::is_none")]
    render_branch: Option<RenderBranch>,
    path: Vec<usize>,
    kind: &'static str,
    id: Option<String>,
    bounds: [f32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    tab_close_bounds: Option<[f32; 4]>,
    enabled: bool,
    focused: bool,
    label: Option<String>,
}

#[derive(Debug, Serialize)]
struct Clipboard {
    id: u64,
    text: Option<String>,
}

#[derive(Debug)]
struct PreviewError {
    message: String,
    unsupported: bool,
}

impl From<Error> for PreviewError {
    fn from(error: Error) -> Self {
        Self {
            unsupported: matches!(error, Error::Unsupported(_)),
            message: error.to_string(),
        }
    }
}

#[derive(Deserialize)]
struct PlacementTransform {
    rotation: [f64; 3],
    scale: [f64; 3],
}

#[derive(Deserialize)]
struct PlacementEdit {
    index: i64,
    ticket: String,
    center: [f64; 2],
    position: [f64; 3],
    rotation: [f64; 3],
    scale: [f64; 3],
}

// Resolve the record schema from the injected callback. Named imports can
// change its canonical type name. All rows are validated before one invocation.

// Query the rigid local pose without modifying the mounted preview. Inverting
// the projected map or decomposing a scaled world matrix would lose information.

// Keep native physics handles private. Match samples against both the dense
// part index and the exact generation before adding them to the tree.

// Project the exact solved point into the two viewports. No physics handles,
// application records or unvalidated endpoints cross the preview protocol.

// Index pairs are scoped to this exact frame. The private DSL adapter
// resolves generation-checked handles, including children, before transport.

// Both frame endpoints must belong to this same committed snapshot. The
// editor identifies a motor by logical ID and both exact owner generations.

// The inspector's isolated scene supplies a typed projection. Never expose
// per-entity payload tokens or arbitrary properties in the webview protocol.

#[derive(Debug, Serialize)]
struct AnimationGraphSnapshot {
    state: i64,
    transition: i64,
    ticket: String,
}

#[derive(Debug, Serialize)]
struct IkPose {
    anchor: [f64; 3],
    target: [f64; 3],
    pole: [f64; 3],
    joint: [f64; 3],
    tip: [f64; 3],
    upper: f64,
    lower: f64,
    valid: bool,
    reached: bool,
    clockwise: bool,
}

#[derive(Debug, Serialize)]
struct JointFrame {
    duration: f64,
    valid: bool,
    points: [Vec<Option<[f64; 3]>>; 2],
}

struct Preview {
    schedule: Rc<RenderSchedule>,
    filename: String,
    component: String,
    scope: u64,
    program: Program,
    timeline: timeline::Timeline,
    instance: Instance,
    windows: Windows,
}

enum LoadMode<'a> {
    Live,
    Startup(&'a str),
    KeepGame,
}

#[derive(Default)]
struct Host {
    // Keep syntax, checked components and optimized bytecode in this host.
    // Recheck the import graph and external resources for every snapshot.
    compiler: xrack_compiler::PreviewCompiler,
    debugger: Option<Rc<Debugger>>,
    active: Option<Preview>,
    pending: Option<Preview>,
    renderer: Option<Renderer>,
    renderer_startup: Option<HeadlessRendererStartup>,
    scale: Option<f32>,
    check: bool,
    scope: u64,
    activation: u64,
}

fn ime_area(scene: &PreviewScene) -> Option<[f32; 3]> {
    scene.ime_area().map(|area| [area.x, area.y, area.height])
}

fn cursor_name(shape: CursorShape) -> &'static str {
    match shape {
        CursorShape::Auto => "auto",
        CursorShape::Default => "default",
        CursorShape::Pointer => "pointer",
        CursorShape::Text => "text",
        CursorShape::Crosshair => "crosshair",
        CursorShape::Move => "move",
        CursorShape::Grab => "grab",
        CursorShape::Grabbing => "grabbing",
        CursorShape::NotAllowed => "not-allowed",
        CursorShape::Wait => "wait",
        CursorShape::Help => "help",
        CursorShape::ResizeHorizontal => "ew-resize",
        CursorShape::ResizeVertical => "ns-resize",
        CursorShape::ZoomIn => "zoom-in",
        CursorShape::ZoomOut => "zoom-out",
    }
}

fn next_frame_ms(windows: &Windows) -> Option<u64> {
    windows
        .next_frame_delay()
        .map(|delay| u64::try_from(delay.as_millis()).unwrap_or(u64::MAX))
}

fn failure(error: impl Into<String>) -> PreviewError {
    PreviewError {
        message: error.into(),
        unsupported: false,
    }
}

fn write_frame(header: &impl Serialize, png: &[u8]) -> io::Result<()> {
    let header = serde_json::to_vec(header)?;
    let length = u32::try_from(header.len()).map_err(io::Error::other)?;
    let mut output = io::stdout().lock();
    output.write_all(&length.to_be_bytes())?;
    output.write_all(&header)?;
    output.write_all(png)?;
    output.flush()
}

fn debug_stop(debugger: &Debugger, stop: Stop) -> DebugAction {
    use serde_json::json;
    let frames: Vec<_> = stop
        .frames
        .iter()
        .map(|frame| {
            let location = frame.location.as_ref().map(|location| {
            json!({ "file": location.file, "line": location.line, "column": location.column })
        });
            json!({ "name": frame.name, "location": location })
        })
        .collect();
    let header = json!({
        "image_length": 0,
        "debug_stop": {
            "breakpoint": stop.breakpoint, "frames": frames,
            "locals": stop.locals, "properties": stop.properties,
        },
    });
    if write_frame(&header, &[]).is_err() {
        return DebugAction::Disconnect;
    }
    // The interpreter is paused on this thread. Only control messages go
    // through the pipe until the in-flight preview request finishes.
    let mut line = String::new();
    if io::stdin()
        .read_line(&mut line)
        .ok()
        .filter(|size| *size != 0)
        .is_none()
    {
        return DebugAction::Disconnect;
    }
    let Ok(Request::DebugResume {
        action,
        breakpoints,
    }) = serde_json::from_str(&line)
    else {
        return DebugAction::Disconnect;
    };
    debugger.set_breakpoints(breakpoints);
    match action {
        ResumeAction::Continue => DebugAction::Continue,
        ResumeAction::StepIn => DebugAction::StepIn,
        ResumeAction::Next => DebugAction::Next,
        ResumeAction::StepOut => DebugAction::StepOut,
        ResumeAction::Disconnect => DebugAction::Disconnect,
    }
}

fn run() -> io::Result<()> {
    #[allow(unexpected_cfgs)] // This feature is supplied by the Bazel media profile.
    #[cfg(feature = "media_backend")]
    xrack_media::install();
    #[allow(unexpected_cfgs)]
    #[cfg(feature = "media_backend")]
    if let Some(path) = std::env::args_os().nth(2).filter(|_| {
        std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-media"))
    }) {
        xrack_media::check_native_backend().map_err(io::Error::other)?;
        let mut decoder = xrack_media::VideoDecoder::open(std::path::Path::new(&path))
            .map_err(io::Error::other)?;
        let frame = decoder
            .next_frame()
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("no media frame"))?;
        println!("media={}x{}", frame.size[0], frame.size[1]);
        return Ok(());
    }
    let mut host = Host {
        check: std::env::args().any(|arg| arg == "--check"),
        debugger: std::env::args()
            .any(|arg| arg == "--debug")
            .then(|| Rc::new(Debugger::new(debug_stop))),
        ..Host::default()
    };
    let mut line = String::new();
    while io::stdin().read_line(&mut line)? != 0 {
        let result = serde_json::from_str(&line)
            .map_err(|error| failure(error.to_string()))
            .and_then(|request| host.request(request));
        line.clear();
        let (mut reply, png) = result.unwrap_or_else(|error| {
            (
                Reply {
                    error: Some(error.message),
                    unsupported: error.unsupported,
                    ..Reply::default()
                },
                Vec::new(),
            )
        });
        reply.image_length = png.len();
        write_frame(&reply, &png)?;
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--replay-ui-test") {
        let (Some(test), Some(output)) = (args.next(), args.next()) else {
            return Err(io::Error::other("expected a .xrtest and output directory"));
        };
        return replay::run(&PathBuf::from(test), &PathBuf::from(output)).map_err(io::Error::other);
    }

    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .with_writer(io::stderr)
        .finish();
    tracing::subscriber::with_default(subscriber, run)
}

#[cfg(test)]
mod tests;
