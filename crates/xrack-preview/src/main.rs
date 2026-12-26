//! Long-lived offscreen preview host used by the VS Code extension.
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

fn viewport_statistics_json(report: &xrack_runtime::ViewportStatistics) -> serde_json::Value {
    use serde_json::json;
    let views = report
        .views
        .iter()
        .map(|view| {
            let mut result = json!({
                "path": view.path, "id": view.id, "work": view.work.name(),
                "outputSize": view.output_size, "rasterSize": view.raster_size,
                "samples": view.samples, "cpuRecordMicros": view.cpu_record_micros,
                "commandsComplete": view.commands.complete,
                "commandPassesTruncated": view.command_passes_truncated,
                "commandPasses": view.command_passes.iter().map(|pass| json!({
                    "name": pass.name, "kind": pass.kind.name(), "count": pass.count(),
                    "complete": pass.commands.complete,
                    "drawCalls": pass.commands.draw_calls,
                    "drawVertexReferences": pass.commands.draw_vertex_references,
                    "computeDispatches": pass.commands.compute_dispatches,
                })).collect::<Vec<_>>(),
                "assets": {
                    "truncated": view.assets.truncated,
                    "meshes": view.assets.meshes.iter().map(|mesh| json!({
                        "label": mesh.label, "vertexBytes": mesh.vertex_bytes,
                        "indexBytes": mesh.index_bytes, "draws": mesh.draws,
                    })).collect::<Vec<_>>(),
                    "textures": view.assets.textures.iter().map(|texture| json!({
                        "format": texture.format, "extent": texture.extent, "mipLevels": texture.mip_levels,
                        "bytes": texture.bytes, "bindings": texture.bindings,
                    })).collect::<Vec<_>>(),
                },
                "linkedWorkingBytes": view.linked_working_bytes,
                "particles": view.particles.as_ref().map(|work| json!({
                    "budget": work.budget, "candidates": work.candidates, "submitted": work.submitted,
                    "cpuPrepareMicros": work.cpu_prepare_micros,
                    "emitters": work.emitters.iter().map(|emitter| json!({
                        "id": emitter.id.as_ref(), "limit": emitter.limit, "candidates": emitter.candidates,
                    })).collect::<Vec<_>>(),
                })),
            });
            for (key, value) in view.counts() {
                result[key] = value.into();
            }
            result
        })
        .collect::<Vec<_>>();
    let gpu = report.gpu.as_ref().map(|frame| {
        json!({
            "frame": frame.frame,
            "truncated": frame.truncated,
            "views": frame.views.iter().map(|view| json!({
                "path": view.path, "id": view.id, "gpuNanos": view.gpu_nanos,
                "passes": view.passes.iter().map(|pass| json!({
                    "name": pass.name, "count": pass.count, "gpuNanos": pass.gpu_nanos,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    });
    let resources = report.resources.map(|stats| {
        let mut result = json!({
            "frame": stats.frame,
            "graphicsBackend": stats.graphics_backend,
            "deviceAllocator": stats.allocator.map(|memory| json!({
                "allocations": memory.allocations,
                "allocatedBytes": memory.allocated_bytes,
                "reservedBytes": memory.reserved_bytes,
            })),
        });
        for (key, value) in stats.counts() {
            result[key] = value.into();
        }
        result
    });
    let frame_timing = report.frame_timing.map(|timing| {
        let cadence = |sample: xrack_runtime::FrameCadenceSample| {
            json!({
                "frame": sample.frame,
                "framesPerSecond": sample.frames_per_second,
                "intervalMicros": sample.interval_micros,
                "maxIntervalMicros": sample.max_interval_micros,
                "truncated": sample.truncated,
            })
        };
        json!({
            "submitted": cadence(timing.submitted),
            "presented": timing.presented.map(cadence),
        })
    });
    json!({
        "frame": report.frame,
        "views": views,
        "truncated": report.truncated,
        "gpuTimingSupported": report.gpu_timing_supported,
        "gpu": gpu,
        "resources": resources,
        "frameTiming": frame_timing,
    })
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

impl SimulationSnapshot {
    fn capture(instance: &Instance, windows: &Windows) -> Self {
        let paused = windows.paused();
        let scene = windows.selected();
        let clocks = if paused {
            scene
                .game_clocks()
                .take(16)
                .map(|(tick, rate, scale)| GameClockSample {
                    tick: tick.to_string(),
                    rate,
                    scale,
                })
                .collect()
        } else {
            Vec::new()
        };
        let values = if paused && windows.selection().is_none() {
            let include_text = scene
                .inspect_frame()
                .is_some_and(|(root, _, _)| !contains_password(root));
            instance.cached_preview_values(include_text)
        } else {
            Vec::new()
        };
        Self {
            paused,
            steps: windows.manual_steps(),
            timeline: None,
            clocks,
            values,
        }
    }
}

fn contains_password(root: &xrack_runtime::Node) -> bool {
    root.is_password()
        || root
            .materialized_children()
            .any(|(_, child)| contains_password(child))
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

fn render_schedule(module: &xrack_compiler::mlir::Module) -> RenderSchedule {
    use xrack_compiler::mlir::OperationKind;
    let mut schedule = BTreeMap::new();
    if !module.has_visual_cache_plan() {
        return schedule;
    }
    for component in module
        .operations()
        .filter(|op| op.kind() == OperationKind::Component && op.render_slot_count() > 0)
    {
        let Some(name) = component.attribute("sym_name") else {
            continue;
        };
        let mut remaining: Vec<_> = component.children_of(OperationKind::Element).collect();
        while let Some(element) = remaining.pop() {
            remaining.extend(element.children_of(OperationKind::Element));
            if let Some(slot) = element.render_slot()
                && let Some(range) = element.i64_array_attribute("xr.render_plan")
                && let Some(first) = range.first().and_then(|v| u32::try_from(*v).ok())
                && let Some(inputs) = element.string_array_attribute("xr.render_inputs")
            {
                schedule.insert(
                    first,
                    RenderBranch {
                        component: name.to_owned(),
                        slot,
                        inputs: inputs.into_iter().map(str::to_owned).collect(),
                    },
                );
            }
        }
    }
    schedule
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

fn inspect(scene: &PreviewScene, schedule: &RenderSchedule) -> Result<Inspection, PreviewError> {
    let (scene, layout, focus) = scene
        .inspect_frame()
        .ok_or_else(|| failure("no preview frame"))?;
    Ok(inspect_nodes(scene, layout, focus, schedule))
}

fn has_scene_viewport(scene: &PreviewScene) -> bool {
    scene.inspect_frame().is_some_and(|(root, _, _)| {
        root.contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport)
    })
}

fn inspect_nodes(
    scene: &xrack_runtime::Node,
    layout: &xrack_layout::LayoutNode,
    focus: Option<&[usize]>,
    schedule: &RenderSchedule,
) -> Inspection {
    let mut elements = Vec::new();
    let mut remaining = vec![(scene, layout, Vec::new())];
    while let Some((node, layout, path)) = remaining.pop() {
        let Some(bounds) = layout
            .tab_header
            .or_else(|| layout.visible.then_some(layout.bounds))
        else {
            continue;
        };
        if elements.len() == 512 {
            return Inspection {
                elements,
                truncated: true,
                properties: Vec::new(),
            };
        }
        let rect = layout.visible_window_bounds(bounds);
        elements.push(InspectedElement {
            render_branch: node
                .render_plan()
                .and_then(|plan| schedule.get(&plan.declarations().start))
                .cloned(),
            kind: node.kind.name(),
            id: node.element_id().map(str::to_owned),
            bounds: [rect.x, rect.y, rect.width, rect.height],
            tab_close_bounds: layout.tab_close.and_then(|close| {
                let rect = layout.visible_window_bounds(close);
                (rect.width > 0.0 && rect.height > 0.0).then_some([
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                ])
            }),
            enabled: layout.enabled,
            focused: focus == Some(path.as_slice()),
            label: (!node.is_password())
                .then(|| {
                    node.text("accessible-name")
                        .or_else(|| {
                            node.text(if node.kind == ItemKind::Tab {
                                "title"
                            } else {
                                "text"
                            })
                        })
                        .map(|text| text.chars().take(160).collect())
                })
                .flatten(),
            path: path.clone(),
        });
        for (index, child) in node.materialized_children().rev() {
            if let Some(item) = layout.child_at(index) {
                let mut path = path.clone();
                path.push(index);
                remaining.push((child, item, path));
            }
        }
    }
    Inspection {
        elements,
        truncated: false,
        properties: Vec::new(),
    }
}

fn is_false(value: &bool) -> bool {
    !value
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
fn world_batch(instance: &Instance, edits: Vec<PlacementEdit>) -> Result<(), PreviewError> {
    use xrack_interpreter::ValueType;
    use xrack_runtime::{
        Length, Point2D, RecordList, RecordValue,
        scene3d::{Point3D, Vector3D},
    };
    const METHOD: &str = "xrack-world-batch";
    if edits.is_empty() || edits.len() > 512 {
        return Err(failure("Invalid placement batch length"));
    }
    let Some((_, [ValueType::RecordList(name)], Some(ValueType::Bool))) = instance
        .callbacks()
        .find(|(method, _, _)| *method == METHOD)
    else {
        return Err(failure("Missing layout batch method"));
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut rows = Vec::with_capacity(edits.len());
    let vector = |[x, y, z]: [f64; 3]| Value::Vector3D(Vector3D::new(x, y, z));
    for edit in edits {
        let ticket = edit
            .ticket
            .parse::<i64>()
            .map_err(|_| failure("Invalid placement ticket"))?;
        if !(0..2048).contains(&edit.index)
            || !seen.insert(edit.index)
            || ticket <= 0
            || !edit
                .center
                .into_iter()
                .chain(edit.position)
                .chain(edit.rotation)
                .all(f64::is_finite)
            || !edit.scale.into_iter().all(|v| (0.01..=100.).contains(&v))
        {
            return Err(failure("Invalid or duplicate placement in batch"));
        }
        let [x, y, z] = edit.position;
        rows.push(RecordValue::new(
            name.clone(),
            [
                ("index".into(), Value::Int(edit.index)),
                ("ticket".into(), Value::Int(ticket)),
                (
                    "center".into(),
                    Value::Point2D(Point2D::new(Length(edit.center[0]), Length(edit.center[1]))),
                ),
                ("position".into(), Value::Point3D(Point3D::new(x, y, z))),
                ("rotation".into(), vector(edit.rotation)),
                ("scale".into(), vector(edit.scale)),
            ]
            .into(),
        ));
    }
    let value = Value::RecordList(RecordList::new(name.clone(), rows));
    if instance.invoke(METHOD, &[value])? != Some(Value::Bool(true)) {
        return Err(failure("The placement group is no longer active."));
    }
    Ok(())
}

// Query the rigid local pose without modifying the mounted preview. Inverting
// the projected map or decomposing a scaled world matrix would lose information.
fn world_offset(
    instance: &Instance,
    child: i64,
    ticket: &str,
    parent: i64,
    parent_ticket: &str,
) -> Result<serde_json::Value, PreviewError> {
    let generation = |s: &str| {
        s.parse::<i64>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| failure("Invalid part ticket"))
    };
    if child == parent || !(0..2048).contains(&child) || !(0..2048).contains(&parent) {
        return Err(failure("Invalid part or parent"));
    }
    let Some(Value::Record(row)) = instance.invoke(
        "xrack-world-offset",
        &[
            Value::Int(child),
            Value::Int(generation(ticket)?),
            Value::Int(parent),
            Value::Int(generation(parent_ticket)?),
        ],
    )?
    else {
        return Err(failure("Missing prefab offset"));
    };
    let (
        Some(Value::Bool(true)),
        Some(Value::Point2D(c)),
        Some(Value::Point3D(p)),
        Some(Value::Quaternion3D(q)),
    ) = (
        row.field("valid"),
        row.field("center"),
        row.field("position"),
        row.field("orientation"),
    )
    else {
        return Err(failure("The part or parent changed. Select them again."));
    };
    if ![c.x.0, c.y.0, p.x, p.y, p.z]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(failure("Invalid local pose"));
    }
    Ok(
        serde_json::json!({"center":[c.x.0,c.y.0],"position":[p.x,p.y,p.z],"orientation":q.components()}),
    )
}

// Keep native physics handles private. Match samples against both the dense
// part index and the exact generation before adding them to the tree.
fn world_motions(
    items: &mut [serde_json::Value],
    snapshot: &xrack_runtime::RecordValue,
) -> Result<(), PreviewError> {
    let Some(Value::RecordList(rows)) = snapshot.field("motions") else {
        return Ok(());
    };
    if rows.model().len() > items.len() {
        return Err(failure("Too many body samples"));
    }
    for i in 0..rows.model().len() {
        let row = rows
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing body sample"))?;
        let (
            Some(Value::Int(index)),
            Some(Value::Int(ticket)),
            Some(Value::String(mode)),
            Some(Value::Float(mass)),
            Some(Value::Bool(sleeping)),
            Some(Value::Vector3D(v)),
            Some(Value::Vector3D(spin)),
            Some(Value::Vector2D(map)),
        ) = (
            row.field("index"),
            row.field("ticket"),
            row.field("mode"),
            row.field("mass"),
            row.field("sleeping"),
            row.field("velocity"),
            row.field("spin"),
            row.field("map-speed"),
        )
        else {
            return Err(failure("Invalid body sample"));
        };
        let Some(item) = usize::try_from(*index).ok().and_then(|i| items.get_mut(i)) else {
            return Err(failure("Invalid rigid body index"));
        };
        if *ticket <= 0
            || item["ticket"].as_str().and_then(|v| v.parse::<i64>().ok()) != Some(*ticket)
            || item["parent"] != -1
            || !item["motion"].is_null()
            || !matches!(mode.as_str(), "Fixed" | "Planar" | "Spatial")
            || ![
                *mass, v.x, v.y, v.z, spin.x, spin.y, spin.z, map.x.0, map.y.0,
            ]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(failure("Invalid or expired rigid body"));
        }
        item["motion"] = serde_json::json!({
            "mode":mode,"mass":mass,"sleeping":sleeping,"velocity":[v.x,v.y,v.z],
            "spin":[spin.x,spin.y,spin.z],"mapSpeed":[map.x.0,map.y.0]
        });
    }
    Ok(())
}

// Project the exact solved point into the two viewports. No physics handles,
// application records or unvalidated endpoints cross the preview protocol.
fn world_impacts(
    snapshot: &xrack_runtime::RecordValue,
    items: &[serde_json::Value],
    projection: Option<&scene_edit::WorldProjection<'_>>,
) -> Result<Vec<serde_json::Value>, PreviewError> {
    let Some(Value::RecordList(pairs)) = snapshot.field("impacts") else {
        return Ok(Vec::new());
    };
    if pairs.model().len() > 16384 {
        return Err(failure("Too many contact pairs to inspect"));
    }
    let mut result = Vec::with_capacity(pairs.model().len());
    let mut seen = std::collections::BTreeSet::new();
    let mut budget = 65536;
    for i in 0..pairs.model().len() {
        let pair = pairs
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing contact pair"))?;
        let endpoint = |key, generation| {
            let (Some(Value::Int(index)), Some(Value::Int(ticket))) =
                (pair.field(key), pair.field(generation))
            else {
                return Err(failure("Invalid body contact endpoint"));
            };
            let Some(row) = usize::try_from(*index).ok().and_then(|at| items.get(at)) else {
                return Err(failure("Invalid contact index"));
            };
            if *ticket <= 0
                || row["motion"].is_null()
                || row["ticket"].as_str().and_then(|v| v.parse::<i64>().ok()) != Some(*ticket)
            {
                return Err(failure("Expired contact endpoint"));
            }
            Ok(*index)
        };
        let body = endpoint("body", "ticket")?;
        let other = endpoint("other", "other-ticket")?;
        let (Some(Value::Bool(touching)), Some(Value::RecordList(samples))) =
            (pair.field("touching"), pair.field("points"))
        else {
            return Err(failure("Invalid body contact"));
        };
        if body == other
            || !seen.insert((body.min(other), body.max(other)))
            || samples.model().len() > budget
            || (!touching && samples.model().is_empty())
        {
            return Err(failure("Invalid or duplicate body contact"));
        }
        budget -= samples.model().len();
        let mut points = Vec::with_capacity(samples.model().len());
        let mut total = 0.;
        for j in 0..samples.model().len() {
            let sample = samples
                .model()
                .row(j)
                .ok_or_else(|| failure("Missing contact point"))?;
            let (
                Some(Value::Point3D(p)),
                Some(Value::Point2D(center)),
                Some(Value::Vector3D(n)),
                Some(Value::Vector2D(map)),
                Some(Value::Vector3D(impulse)),
                Some(Value::Float(strength)),
            ) = (
                sample.field("position"),
                sample.field("center"),
                sample.field("normal"),
                sample.field("map-normal"),
                sample.field("impulse"),
                sample.field("strength"),
            )
            else {
                return Err(failure("Invalid contact point"));
            };
            total += *strength;
            if *strength <= 0.
                || ![
                    p.x, p.y, p.z, center.x.0, center.y.0, n.x, n.y, n.z, map.x.0, map.y.0,
                    impulse.x, impulse.y, impulse.z, total,
                ]
                .into_iter()
                .all(f64::is_finite)
            {
                return Err(failure("Invalid contact geometry"));
            }
            points.push(serde_json::json!({"position":[p.x,p.y,p.z],"normal":[n.x,n.y,n.z],
                "mapNormal":[map.x.0,map.y.0],"impulse":[impulse.x,impulse.y,impulse.z],"strength":strength,
                "handles":projection.map(|views|views.project(*center,*p))}));
        }
        result.push(serde_json::json!({"body":body,"other":other,"touching":touching,"points":points,"strength":total}));
    }
    Ok(result)
}

// Index pairs are scoped to this exact frame. The private DSL adapter
// resolves generation-checked handles, including children, before transport.
fn world_contacts(
    report: &mut serde_json::Value,
    snapshot: &xrack_runtime::RecordValue,
    projection: Option<&scene_edit::WorldProjection<'_>>,
    count: usize,
) -> Result<(), PreviewError> {
    let Some(Value::RecordList(volumes)) = snapshot.field("boxes") else {
        return Ok(());
    };
    let mut boxes = Vec::new();
    let mut roles = BTreeMap::new();
    // The inspector bounds the wireframe data independently of the
    // part limit. A compound can have many shapes but only one role.
    let mut pieces = BTreeMap::new();
    if volumes.model().len() > 16384 {
        return Err(failure("Too many world volumes"));
    }
    for i in 0..volumes.model().len() {
        let v = volumes
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing world volume"))?;
        let (
            Some(Value::Int(index)),
            Some(Value::Bool(sensor)),
            Some(Value::Int(layer)),
            Some(Value::Int(mask)),
            Some(Value::Point2D(center)),
            Some(Value::Vector2D(map_size)),
            Some(Value::Float(angle)),
            Some(Value::Point3D(position)),
            Some(Value::Vector3D(size)),
            Some(Value::Quaternion3D(q)),
        ) = (
            v.field("index"),
            v.field("sensor"),
            v.field("layer"),
            v.field("mask"),
            v.field("center"),
            v.field("map-size"),
            v.field("angle"),
            v.field("position"),
            v.field("size"),
            v.field("orientation"),
        )
        else {
            return Err(failure("Invalid world volume"));
        };
        let (Some(Value::Int(piece)), Some(Value::String(kind))) =
            (v.field("piece"), v.field("kind"))
        else {
            return Err(failure("Missing collider shape"));
        };
        let expected = pieces.entry(*index).or_insert(0_i64);
        if !(0..count as i64).contains(index)
            || !matches!(kind.as_str(), "Box" | "Sphere" | "Capsule")
            || *piece != *expected
            || roles
                .insert(*index, *sensor)
                .is_some_and(|role| role != *sensor)
        {
            return Err(failure("Invalid volume owner"));
        }
        *expected += 1;
        boxes.push(serde_json::json!({
            "index":index, "piece":piece, "kind":kind, "sensor":sensor, "layer":layer, "mask":mask,
            "mapSize":[map_size.x.0,map_size.y.0], "angle":angle,
            "size":[size.x,size.y,size.z], "orientation":q.components(),
            "handles":projection.map(|views|views.project(*center,*position))
        }));
    }
    let mut contacts = Vec::new();
    if let Some(Value::RecordList(rows)) = snapshot.field("contacts") {
        if rows.model().len() > 65536 {
            return Err(failure("Too many overlapping sensor pairs to inspect"));
        }
        for i in 0..rows.model().len() {
            let r = rows
                .model()
                .row(i)
                .ok_or_else(|| failure("Missing sensor pair"))?;
            let (Some(Value::Int(sensor)), Some(Value::Int(body)), Some(Value::Bool(planar))) =
                (r.field("sensor"), r.field("body"), r.field("planar"))
            else {
                return Err(failure("Invalid sensor pair"));
            };
            if roles.get(sensor) != Some(&true) || roles.get(body) != Some(&false) {
                return Err(failure("Expired sensor pair"));
            }
            contacts.push(serde_json::json!({"sensor":sensor,"body":body,"view":if *planar {"map"} else {"scene"}}));
        }
    }
    report["boxes"] = boxes.into();
    report["contacts"] = contacts.into();
    report["sensing"] = matches!(snapshot.field("sensing"), Some(Value::Bool(true))).into();
    if let Some(views) = projection {
        report["clips"] = views.clips();
    }
    Ok(())
}

// Both frame endpoints must belong to this same committed snapshot. The
// editor identifies a motor by logical ID and both exact owner generations.
fn world_joints(
    snapshot: &xrack_runtime::RecordValue,
    items: &[serde_json::Value],
    projection: Option<&scene_edit::WorldProjection<'_>>,
) -> Result<Vec<serde_json::Value>, PreviewError> {
    let Some(Value::RecordList(links)) = snapshot.field("joints") else {
        return Ok(Vec::new());
    };
    if links.model().len() > 4096 {
        return Err(failure("Too many active joints to inspect"));
    }
    let mut result = Vec::with_capacity(links.model().len());
    let mut names = std::collections::BTreeSet::new();
    for i in 0..links.model().len() {
        let link = links
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing world joint"))?;
        let endpoint = |index, ticket, point, center| {
            let (
                Some(Value::Int(index)),
                Some(Value::Int(ticket)),
                Some(Value::Point3D(p)),
                Some(Value::Point2D(map)),
            ) = (
                link.field(index),
                link.field(ticket),
                link.field(point),
                link.field(center),
            )
            else {
                return Err(failure("Invalid joint endpoint"));
            };
            let Some(row) = usize::try_from(*index).ok().and_then(|at| items.get(at)) else {
                return Err(failure("Invalid joint body"));
            };
            if *ticket <= 0
                || row["motion"].is_null()
                || row["ticket"].as_str().and_then(|v| v.parse::<i64>().ok()) != Some(*ticket)
                || ![p.x, p.y, p.z, map.x.0, map.y.0]
                    .into_iter()
                    .all(f64::is_finite)
            {
                return Err(failure("Invalid or expired joint endpoint"));
            }
            Ok(
                serde_json::json!({"index":index, "ticket":ticket.to_string(), "position":[p.x,p.y,p.z],
                "handles":projection.map(|v|v.project(*map,*p))}),
            )
        };
        let a = endpoint("first", "first-ticket", "a", "map-a")?;
        let b = endpoint("second", "second-ticket", "b", "map-b")?;
        let (
            Some(Value::String(id)),
            Some(Value::String(kind)),
            Some(Value::Bool(motor)),
            Some(Value::Vector3D(axis)),
            Some(Value::Vector2D(map)),
        ) = (
            link.field("id"),
            link.field("kind"),
            link.field("motor"),
            link.field("axis"),
            link.field("map-axis"),
        )
        else {
            return Err(failure("Invalid joint data"));
        };
        if a["index"] == b["index"]
            || id.trim().is_empty()
            || !names.insert(id.clone())
            || !matches!(
                kind.as_str(),
                "Fixed" | "Spherical" | "Prismatic" | "Revolute" | "Distance"
            )
            || ![axis.x, axis.y, axis.z, map.x.0, map.y.0]
                .into_iter()
                .all(f64::is_finite)
        {
            return Err(failure("Invalid joint identity or axis"));
        }
        let mut data = serde_json::json!({"id":id,"kind":kind,"motor":motor,"first":a,"second":b,
            "axis":[axis.x,axis.y,axis.z],"mapAxis":[map.x.0,map.y.0]});
        for key in ["min", "max", "position", "target", "linear", "angular"] {
            match link.field(key) {
                Some(Value::Float(value)) if value.is_finite() => {
                    data[key] = serde_json::json!(value)
                }
                _ => return Err(failure("Invalid joint telemetry")),
            }
        }
        result.push(data);
    }
    Ok(result)
}

// The inspector's isolated scene supplies a typed projection. Never expose
// per-entity payload tokens or arbitrary properties in the webview protocol.
fn world_snapshot(
    instance: &Instance,
    projection: Option<&scene_edit::WorldProjection<'_>>,
) -> Result<serde_json::Value, PreviewError> {
    let Some(Value::Record(snapshot)) = instance.invoke("xrack-world-snapshot", &[])? else {
        return Err(failure("Expected a world snapshot"));
    };
    let (Some(Value::String(room)), Some(Value::Int(visit)), Some(Value::RecordList(rows))) = (
        snapshot.field("room"),
        snapshot.field("visit"),
        snapshot.field("rows"),
    ) else {
        return Err(failure("Missing world snapshot fields"));
    };
    let count = rows.model().len();
    if count > 2048 {
        return Err(failure("The world inspector supports up to 2048 parts."));
    }
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let item = rows
            .model()
            .row(index)
            .ok_or_else(|| failure("Missing world row"))?;
        let mut fields = serde_json::Map::new();
        for name in ["id", "part", "prefab", "kind", "scope", "home"] {
            let Some(Value::String(text)) = item.field(name) else {
                return Err(failure("Invalid world identity"));
            };
            fields.insert(name.into(), serde_json::json!(text));
        }
        for name in ["parent", "slot", "ticket", "value"] {
            let Some(Value::Int(n)) = item.field(name) else {
                return Err(failure("Invalid world generation"));
            };
            fields.insert(
                name.into(),
                if matches!(name, "value" | "ticket") {
                    serde_json::json!(n.to_string())
                } else {
                    serde_json::json!(n)
                },
            );
        }
        let (
            Some(Value::Bool(removed)),
            Some(Value::Point2D(center)),
            Some(Value::Point3D(position)),
        ) = (
            item.field("removed"),
            item.field("center"),
            item.field("position"),
        )
        else {
            return Err(failure("Invalid world pose"));
        };
        fields.insert("removed".into(), serde_json::json!(removed));
        fields.insert("center".into(), serde_json::json!([center.x.0, center.y.0]));
        fields.insert(
            "position".into(),
            serde_json::json!([position.x, position.y, position.z]),
        );
        if fields["parent"] == -1 {
            for key in ["rotation", "scale"] {
                if let Some(Value::Vector3D(v)) = item.field(key) {
                    fields.insert(key.into(), serde_json::json!([v.x, v.y, v.z]));
                }
            }
        }
        if let Some(views) = projection
            && fields["ticket"] != "0"
            && fields["parent"] == -1
        {
            fields.insert("handles".into(), views.project(*center, *position));
        }
        items.push(serde_json::Value::Object(fields));
    }
    world_motions(&mut items, &snapshot)?;
    let impacts = world_impacts(&snapshot, &items, projection)?;
    let joints = world_joints(&snapshot, &items, projection)?;
    let mut report = serde_json::json!({"room":room,"visit":visit.to_string(),"rows":items});
    if let Some(Value::Bool(ready)) = snapshot.field("physics-ready") {
        report["physicsReady"] = serde_json::json!(ready);
    }
    if projection.is_some()
        && let Some(Value::RecordList(spaces)) = snapshot.field("spaces")
    {
        let mut bases = serde_json::Map::new();
        for i in 0..spaces.model().len().min(512) {
            let row = spaces
                .model()
                .row(i)
                .ok_or_else(|| failure("Missing map basis"))?;
            let Some(Value::String(name)) = row.field("name") else {
                return Err(failure("Missing map name"));
            };
            let axis = |key| match row.field(key) {
                Some(Value::Vector2D(v)) => Ok([v.x.0, v.y.0]),
                _ => Err(failure("Invalid map basis")),
            };
            bases.insert(
                name.to_string(),
                serde_json::json!([axis("x")?, axis("y")?, axis("z")?]),
            );
        }
        report["spaces"] = serde_json::Value::Object(bases);
    }
    world_contacts(&mut report, &snapshot, projection, count)?;
    report["joints"] = joints.into();
    if let Some(Value::Bool(enabled)) = snapshot.field("reporting") {
        report["reporting"] = serde_json::json!(enabled);
        report["impacts"] = impacts.into();
    }
    Ok(report)
}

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
    // Resolve dependencies every time, but reuse unchanged syntax trees
    // across successive editor snapshots in this host.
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

impl Host {
    fn start_renderer(&mut self) {
        if !self.check && self.renderer.is_none() {
            self.renderer_startup
                .get_or_insert_with(HeadlessRendererStartup::start);
        }
    }

    fn load(
        &mut self,
        filename: &str,
        text: &str,
        buffers: BTreeMap<PathBuf, String>,
        component: Option<String>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.load_with_mode(filename, text, buffers, component, LoadMode::Live)
    }

    fn load_with_mode(
        &mut self,
        filename: &str,
        text: &str,
        buffers: BTreeMap<PathBuf, String>,
        component: Option<String>,
        mode: LoadMode<'_>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.pending = None;
        self.start_renderer();
        let preview = self
            .compiler
            .prepare(text, filename, buffers)
            .map_err(|error| failure(error.to_string()))?;
        self.stage_module(preview, filename, component, mode)
    }

    fn stage_module(
        &mut self,
        mut preview: PreviewModule,
        filename: &str,
        component: Option<String>,
        mode: LoadMode<'_>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let translations = preview.take_translation_catalog();
        let (program, assets) = if let Some(debugger) = &self.debugger {
            Program::from_module_for_debugging(
                &preview.module,
                filename,
                translations,
                debugger.clone(),
            )?
        } else {
            Program::from_module_with_file_resources(&preview.module, filename, translations)?
        };
        preview.inputs.extend(assets);
        self.stage(
            filename,
            (program, Rc::new(render_schedule(&preview.module))),
            preview.components,
            preview.inputs.into_iter().collect(),
            component,
            mode,
        )
    }

    fn stage(
        &mut self,
        filename: &str,
        (program, schedule): (Program, Rc<RenderSchedule>),
        components: Vec<String>,
        inputs: Vec<PathBuf>,
        component: Option<String>,
        mode: LoadMode<'_>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let selected = component
            .filter(|name| components.contains(name))
            .or_else(|| components.first().cloned())
            .ok_or_else(|| failure("this file has no component to preview"))?;
        let scope = if let Some(active) = &self.active
            && active.filename == filename
            && active.component == selected
        {
            active.scope
        } else {
            self.scope = self.scope.wrapping_add(1);
            self.scope
        };
        let instance = program.create(&selected).map_err(PreviewError::from)?;
        if matches!(mode, LoadMode::KeepGame) {
            let active = self
                .active
                .as_ref()
                .filter(|active| {
                    self.debugger.is_none()
                        && active.filename == filename
                        && active.component == selected
                        && !active.windows.closed()
                })
                .ok_or_else(|| failure("Keep game requires the same live component."))?;
            // Import into the isolated candidate. In particular, do not share a
            // writable model that a rejected import could mutate in the old game.
            game_file::restore_on_edit(&active.instance, &instance)?;
        } else {
            if let Some(active) = &self.active
                && active.filename == filename
            {
                instance.restore_preview_state(&active.instance)?;
            }
            if let LoadMode::Startup(startup) = mode
                && instance.invoke(startup, &[])? != Some(Value::Bool(true))
            {
                return Err(failure(
                    "Stage could not be loaded. Check diagnostics in the stage editor.",
                ));
            }
        }
        let mut windows = Windows::new(Box::new(instance.clone()));
        if let Some(active) = &self.active
            && active.filename == filename
            && active.component == selected
        {
            windows.release_restored_gamepads(&active.windows);
            windows.set_paused(active.windows.paused());
        }
        let history = if matches!(mode, LoadMode::KeepGame)
            && let Some(previous) = &self.active
            && previous.timeline.is_recording()
            && previous.windows.timeline_available()
        {
            windows.restore_paused_steps(previous.windows.manual_steps());
            previous.timeline.clone()
        } else {
            timeline::Timeline::new(&instance)
        };
        let initial_scene = instance.try_render().map_err(PreviewError::from)?;
        let png = if self.check {
            Vec::new()
        } else {
            if self.renderer.is_none() {
                let startup = self
                    .renderer_startup
                    .take()
                    .unwrap_or_else(HeadlessRendererStartup::start);
                let (renderer, _) = startup.finish(&initial_scene).map_err(failure)?;
                self.renderer = Some(renderer);
            }
            drop(initial_scene);
            let renderer = self
                .renderer
                .as_mut()
                .ok_or_else(|| failure("preview renderer was not initialized"))?;
            windows
                .render(renderer, self.scale.unwrap_or(1.0), scope)
                .map_err(failure)?
        };
        if let Some(error) = instance.take_error() {
            return Err(error.into());
        }
        let reply = Reply {
            debug_locations: self.debugger.as_ref().map(|debugger| debugger.locations()),
            components,
            inputs,
            component: Some(selected.clone()),
            next_frame_ms: next_frame_ms(&windows),
            simulation: self
                .debugger
                .is_none()
                .then(|| SimulationSnapshot::capture(&instance, &windows)),
            windows: windows.descriptions(),
            window: windows.selection(),
            window_minimized: windows.selected().window_status().minimized,
            gamepad_enabled: windows.selected().accepts_gamepad(),
            size: (!png.is_empty()).then(|| windows.selected().logical_size()),
            ime_area: ime_area(windows.selected()),
            scene_editing: has_scene_viewport(windows.selected()),
            viewport_statistics: self
                .renderer
                .as_ref()
                .and_then(Renderer::viewport_statistics)
                .map(viewport_statistics_json),
            ..Reply::default()
        };
        self.pending = Some(Preview {
            schedule,
            filename: filename.into(),
            component: selected,
            scope,
            program,
            timeline: history,
            instance,
            windows,
        });
        Ok((reply, png))
    }

    fn interact(
        &mut self,
        action: impl FnOnce(&mut PreviewScene),
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.interact_if(|scene| {
            action(scene);
            true
        })
    }

    fn interact_if(
        &mut self,
        action: impl FnOnce(&mut PreviewScene) -> bool,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.interact_with(|scene, _| action(scene))
    }

    fn interact_with(
        &mut self,
        action: impl FnOnce(&mut PreviewScene, &mut Renderer) -> bool,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let (windows, renderer) = match (&mut self.active, &mut self.renderer) {
            (Some(preview), Some(renderer)) => (&mut preview.windows, renderer),
            (None, _) => return Err(failure("no preview component is loaded")),
            _ => return Err(failure("no preview renderer is active")),
        };
        let _canvas = windows.selected().canvas_callback_scope(renderer);
        let redraw = !windows.closed() && action(windows.selected_mut(), renderer);
        self.render_active(redraw)
    }

    fn active_windows(&mut self) -> Result<&mut Windows, PreviewError> {
        self.active
            .as_mut()
            .map(|preview| &mut preview.windows)
            .ok_or_else(|| failure("no preview component is loaded"))
    }

    fn edit_measurement(
        &mut self,
        action: scene_measure::MeasureAction,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let measurement = self.active_windows()?.edit_measurement(action);
        Ok((
            Reply {
                scene_measurement: Some(measurement),
                ..Reply::default()
            },
            Vec::new(),
        ))
    }

    fn render_active(&mut self, redraw: bool) -> Result<(Reply, Vec<u8>), PreviewError> {
        let Preview {
            instance,
            windows,
            scope,
            ..
        } = self
            .active
            .as_mut()
            .ok_or_else(|| failure("no preview component is loaded"))?;
        if let Some(error) = instance.take_error() {
            return Err(error.into());
        }
        if windows.closed() {
            return Ok((
                Reply {
                    window_closed: true,
                    ..Reply::default()
                },
                Vec::new(),
            ));
        }
        if !redraw {
            return Ok((Reply::default(), Vec::new()));
        }
        if self.check {
            instance.try_render()?;
            return Ok((
                Reply {
                    simulation: self
                        .debugger
                        .is_none()
                        .then(|| SimulationSnapshot::capture(instance, windows)),
                    ..Reply::default()
                },
                Vec::new(),
            ));
        }
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| failure("no preview renderer is active"))?;
        renderer.poll_viewport_gpu_timing();
        instance.try_render().map_err(PreviewError::from)?;
        let png = windows
            .render(renderer, self.scale.unwrap_or(1.0), *scope)
            .map_err(failure)?;
        if let Some(error) = instance.take_error() {
            return Err(error.into());
        }
        let clipboard = windows.take_clipboard_request().map(|request| Clipboard {
            id: request.id,
            text: request.text,
        });
        let native_dialog = windows.begin_native_dialog().map(dialog::Panel::from);
        let scene = windows.selected();
        Ok((
            Reply {
                clipboard,
                native_dialog,
                window_closed: windows.closed(),
                window_minimized: scene.window_status().minimized,
                gamepad_enabled: scene.accepts_gamepad(),
                simulation: self
                    .debugger
                    .is_none()
                    .then(|| SimulationSnapshot::capture(instance, windows)),
                next_frame_ms: next_frame_ms(windows)
                    .into_iter()
                    .chain(renderer.render_stats_pending().then_some(8))
                    .min(),
                windows: windows.descriptions(),
                window: windows.selection(),
                size: (!png.is_empty()).then(|| scene.logical_size()),
                table_tab_enabled: scene.table_tab_enabled(),
                control_navigation_enabled: scene.control_navigation_enabled(),
                menu_open: scene.menu_open(),
                cursor: Some(cursor_name(scene.cursor_shape())),
                ime_area: ime_area(scene),
                scene_editing: has_scene_viewport(scene),
                camera_framed: scene.is_viewport_framed(),
                camera_overridden: scene.has_viewport_camera_override(),
                scene_measurement: windows.measurement(),
                delay_keyboard_enabled: scene.delay_keyboard_enabled(),
                viewport_statistics: renderer.viewport_statistics().map(viewport_statistics_json),
                ..Reply::default()
            },
            png,
        ))
    }

    // The joint editor owns a separate preview process. Sample after rendering
    // so hit targets use the exact fitted cameras that produced this PNG.
    // Lanes and layer weights are editable only in the instrumented copy.
    // Read all values before returning the matching image from this instance.
    fn curve_frame(
        &mut self,
        time: f64,
        slot: i64,
        values: [f64; 4],
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        if !time.is_finite()
            || time < 0.0
            || !(-1..64 * 512).contains(&slot)
            || !values.into_iter().all(f64::is_finite)
        {
            return Err(failure("Invalid curve sample"));
        }
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| failure("No curve scene is loaded"))?;
        active.windows.set_paused(true);
        let [at, value, incoming, outgoing] = values.map(Value::Float);
        let Some(Value::Record(sample)) = active.instance.invoke(
            "xrack-curve-sample",
            &[
                Value::Float(time),
                Value::Int(slot),
                at,
                value,
                incoming,
                outgoing,
            ],
        )?
        else {
            return Err(failure("Expected curve values"));
        };
        let mut fields = BTreeMap::new();
        for (name, value) in sample.fields() {
            let Value::Float(n) = value else {
                return Err(failure("Expected a numeric track"));
            };
            if !n.is_finite() || fields.len() >= 66 {
                return Err(failure("Invalid curve response"));
            }
            fields.insert(name.to_owned(), *n);
        }
        let (mut reply, png) = self.render_active(true)?;
        reply.curve_frame = Some(fields);
        Ok((reply, png))
    }

    // The IK editor compiles an in-memory copy of the scene with a typed
    // sampler. Seek and draw the very same instance with game clocks paused.
    fn ik_frame(
        &mut self,
        time: f64,
        slot: i64,
        point: [f64; 3],
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        if !time.is_finite()
            || time < 0.
            || !(-1..1024).contains(&slot)
            || !point.into_iter().all(f64::is_finite)
        {
            return Err(failure("Invalid IK sample"));
        }
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| failure("No IK scene is loaded"))?;
        active.windows.set_paused(true);
        let pos = xrack_runtime::Point3D::new(point[0], point[1], point[2]);
        let Some(Value::Record(data)) = active.instance.invoke(
            "xrack-ik-sample",
            &[Value::Float(time), Value::Int(slot), Value::Point3D(pos)],
        )?
        else {
            return Err(failure("Expected an IK sample record"));
        };
        let xyz = |field| match data.field(field) {
            Some(Value::Point3D(p)) if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() => {
                Ok([p.x, p.y, p.z])
            }
            _ => Err(failure("Missing or non-finite IK coordinate")),
        };
        let scalar = |field| match data.field(field) {
            Some(Value::Float(n)) if n.is_finite() => Ok(*n),
            _ => Err(failure("Missing or non-finite IK length")),
        };
        let flag = |field| match data.field(field) {
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(failure("Missing IK flag")),
        };
        let pose = IkPose {
            anchor: xyz("anchor")?,
            target: xyz("target")?,
            pole: xyz("pole")?,
            joint: xyz("joint")?,
            tip: xyz("tip")?,
            upper: scalar("upper")?,
            lower: scalar("lower")?,
            valid: flag("valid")?,
            reached: flag("reached")?,
            clockwise: flag("clockwise")?,
        };
        let (mut reply, png) = self.render_active(true)?;
        reply.ik_frame = Some(pose);
        Ok((reply, png))
    }

    fn joint_frame(
        &mut self,
        clip: String,
        time: f64,
        yaw: f64,
        pitch: f64,
        strength: f64,
        joints: [Vec<i64>; 2],
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        if joints
            .iter()
            .any(|side| side.len() > 512 || side.iter().any(|id| *id < 0))
            || !time.is_finite()
            || time < 0.0
            || !yaw.is_finite()
            || !(-89.0..=89.0).contains(&pitch)
            || !(0.0..=1.0).contains(&strength)
        {
            return Err(failure("Invalid joint preview parameters"));
        }
        let view = self
            .active
            .as_ref()
            .filter(|p| p.component == "XrackJointPreview")
            .ok_or_else(|| failure("Open a joint preview before sampling"))?;
        let instance = view.instance.clone();
        for (name, value) in [
            ("clip-name", Value::String(clip)),
            ("time", Value::Float(time)),
            ("yaw", Value::Float(yaw)),
            ("pitch", Value::Float(pitch)),
            ("strength", Value::Float(strength)),
        ] {
            instance.set(name, value)?;
        }
        let (mut reply, png) = self.render_active(true)?;
        let mut points = [Vec::new(), Vec::new()];
        for (side, indices) in joints.into_iter().enumerate() {
            for id in indices {
                let Some(Value::ProjectedPoint3D(p)) =
                    instance.invoke("joint-at", &[Value::Bool(side == 1), Value::Int(id)])?
                else {
                    return Err(failure("Expected a projected joint"));
                };
                points[side].push((p.valid && p.inside).then_some([
                    p.point.x.0,
                    p.point.y.0,
                    p.depth,
                ]));
            }
        }
        let (Value::Float(duration), Value::Bool(valid)) =
            (instance.get("duration")?, instance.get("valid")?)
        else {
            return Err(failure("Invalid retarget preview state"));
        };
        reply.joint_frame = Some(JointFrame {
            duration,
            valid,
            points,
        });
        Ok((reply, png))
    }

    fn game_file_instance(&self) -> Result<&Instance, PreviewError> {
        let active = self
            .active
            .as_ref()
            .ok_or_else(|| failure("No preview is loaded."))?;
        if self.debugger.is_some()
            || active.windows.selection().is_some()
            || active.windows.closed()
        {
            return Err(failure("Open the main live preview to use game files."));
        }
        Ok(&active.instance)
    }

    fn load_game_file(
        &mut self,
        kind: game_file::GameFile,
        value: Value,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let accepted = game_file::load(self.game_file_instance()?, kind, value)?;
        if accepted && let Some(preview) = &mut self.active {
            preview.timeline.clear();
        }
        let (mut reply, frame) = self.render_active(!self.check)?;
        match kind {
            game_file::GameFile::Replay => reply.replay_loaded = Some(accepted),
            game_file::GameFile::Save => reply.game_save_loaded = Some(accepted),
            game_file::GameFile::Stage => reply.stage_loaded = Some(accepted),
        }
        Ok((reply, frame))
    }

    fn save_game_file(&self, kind: game_file::GameFile) -> Result<(Reply, Vec<u8>), PreviewError> {
        let value = game_file::save(self.game_file_instance()?, kind)?;
        let reply = match (kind, value) {
            (game_file::GameFile::Replay, Value::StringList(tokens)) => Reply {
                replay_tokens: Some(tokens),
                ..Reply::default()
            },
            (game_file::GameFile::Save, Value::StringList(tokens)) => Reply {
                game_save_tokens: Some(tokens),
                ..Reply::default()
            },
            (game_file::GameFile::Stage, Value::String(contents)) => Reply {
                stage_contents: Some(contents),
                ..Reply::default()
            },
            _ => return Err(failure("Unexpected data from the game file callback.")),
        };
        Ok((reply, Vec::new()))
    }

    fn request(&mut self, request: Request) -> Result<(Reply, Vec<u8>), PreviewError> {
        let staged = matches!(request, Request::Load { .. } | Request::LoadMlir { .. });
        let sample = !matches!(
            request,
            Request::Frame
                | Request::AnimationGraph { .. }
                | Request::WorldSnapshot { .. }
                | Request::WorldFrame { .. }
                | Request::WorldStep { .. }
                | Request::WorldImpulse { .. }
                | Request::WorldDrive { .. }
                | Request::WorldBatch { .. }
                | Request::WorldOffset { .. }
                | Request::CurveFrame { .. }
                | Request::IkFrame { .. }
                | Request::JointFrame { .. }
                | Request::Scale { .. }
                | Request::SeekSimulation { .. }
                | Request::ViewportStatistics { .. }
        );
        let (mut reply, frame) = self.dispatch(request)?;
        if let Some(simulation) = &mut reply.simulation {
            let preview = if staged {
                &mut self.pending
            } else {
                &mut self.active
            };
            if let Some(preview) = preview {
                if !preview.windows.timeline_available() {
                    preview.timeline.clear();
                } else if !staged && sample {
                    preview
                        .timeline
                        .observe(&preview.instance, &preview.windows);
                }
                simulation.timeline = preview.timeline.status(&preview.windows);
            }
        }
        Ok((reply, frame))
    }

    fn dispatch(&mut self, request: Request) -> Result<(Reply, Vec<u8>), PreviewError> {
        match request {
            Request::RecordSimulation { enabled, revision } => {
                self.record_simulation(enabled, revision)
            }
            Request::SeekSimulation { index, revision } => self.seek_simulation(index, revision),
            Request::DebugBreakpoints { breakpoints } => {
                self.debugger
                    .as_ref()
                    .ok_or_else(|| failure("preview was not started with debugging"))?
                    .set_breakpoints(breakpoints);
                Ok((Reply::default(), Vec::new()))
            }
            Request::DebugResume { .. } => Err(failure("preview is not paused")),
            Request::Load {
                filename,
                text,
                buffers,
                component,
                scale,
                startup,
                keep_game,
            } => {
                if let Some(scale) = scale {
                    self.scale = Some(scale);
                }
                match (keep_game, startup.as_deref()) {
                    (true, Some(_)) => {
                        self.pending = None;
                        Err(failure("Keep game cannot run a stage startup callback."))
                    }
                    (true, None) => self.load_with_mode(
                        &filename,
                        &text,
                        buffers,
                        component,
                        LoadMode::KeepGame,
                    ),
                    (false, Some(startup)) => self.load_with_mode(
                        &filename,
                        &text,
                        buffers,
                        component,
                        LoadMode::Startup(startup),
                    ),
                    (false, None) => self.load(&filename, &text, buffers, component),
                }
            }
            Request::LoadMlir {
                filename,
                component,
            } => {
                self.pending = None;
                let source = std::fs::read_to_string(&filename)
                    .map_err(|error| failure(format!("{}: {error}", filename.display())))?;
                let filename = filename.to_string_lossy();
                self.start_renderer();
                let preview = xrack_compiler::prepare_mlir_preview(&source, &filename)
                    .map_err(|error| failure(error.to_string()))?;
                self.stage_module(preview, &filename, component, LoadMode::Live)
            }
            Request::Activate { scene_selection } => {
                let mut preview = self
                    .pending
                    .take()
                    .ok_or_else(|| failure("no preview to activate"))?;
                let previous = self
                    .active
                    .as_ref()
                    .filter(|active| active.scope == preview.scope);
                if let Some(active) = previous {
                    preview.windows.restore_root_measurement(&active.windows);
                }
                let scene_object = scene_selection.and_then(|selection| {
                    let active = previous?;
                    if active.windows.selection().is_some() || preview.windows.selection().is_some()
                    {
                        return None;
                    }
                    let (old, old_layout, _) = active.windows.selected().inspect_frame()?;
                    let (new, new_layout, _) = preview.windows.selected().inspect_frame()?;
                    scene_edit::restore_selection((old, old_layout), (new, new_layout), &selection)
                });
                let reply = Reply {
                    replay_files: if self.debugger.is_none() {
                        game_file::capabilities(&preview.instance, game_file::GameFile::Replay)
                    } else {
                        None
                    },
                    game_save_files: if self.debugger.is_none() {
                        game_file::capabilities(&preview.instance, game_file::GameFile::Save)
                    } else {
                        None
                    },
                    stage_files: if self.debugger.is_none() {
                        game_file::capabilities(&preview.instance, game_file::GameFile::Stage)
                    } else {
                        None
                    },
                    native_dialog: preview
                        .windows
                        .begin_native_dialog()
                        .map(dialog::Panel::from),
                    window_closed: preview.windows.closed(),
                    scene_object,
                    scene_measurement: preview.windows.measurement(),
                    ..Reply::default()
                };
                self.activation = self.activation.wrapping_add(1);
                self.active = Some(preview);
                Ok((reply, Vec::new()))
            }
            Request::Frame => self.render_active(true),
            Request::WorldOffset {
                child,
                ticket,
                parent,
                parent_ticket,
            } => {
                let active = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                let offset =
                    world_offset(&active.instance, child, &ticket, parent, &parent_ticket)?;
                Ok((
                    Reply {
                        world_offset: Some(offset),
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::WorldStep { steps, threshold } => {
                if !(1..=4).contains(&steps) || threshold.is_some_and(|v| !v.is_finite() || v <= 0.)
                {
                    return Err(failure(
                        "Expected one to four steps and a positive impulse threshold",
                    ));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                active.windows.set_paused(true);
                let mut completed = 0;
                let mut paused = false;
                // Check every fixed tick, including the middle of a batch.
                for _ in 0..steps {
                    let Some(Value::Float(peak)) =
                        active.instance.invoke("xrack-world-step", &[])?
                    else {
                        return Err(failure("Missing world step sample"));
                    };
                    if !peak.is_finite() || peak < 0. {
                        return Err(failure(
                            "The world could not step. Check its active dynamic bodies.",
                        ));
                    }
                    completed += 1;
                    if threshold.is_some_and(|limit| peak >= limit) {
                        paused = true;
                        break;
                    }
                }
                let (mut reply, bytes) = self.render_active(true)?;
                reply.world_advance = Some(serde_json::json!({"steps":completed,"paused":paused}));
                Ok((reply, bytes))
            }
            Request::WorldDrive {
                id,
                first_ticket,
                second_ticket,
                target,
            } => {
                let parse = |text: &str| {
                    text.parse::<i64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| failure("Invalid joint ticket"))
                };
                let a = parse(&first_ticket)?;
                let b = parse(&second_ticket)?;
                if a == b || id.trim().is_empty() || !target.is_finite() || target.abs() > 1e6 {
                    return Err(failure("Invalid joint target"));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                active.windows.set_paused(true);
                if active.instance.invoke(
                    "xrack-world-drive",
                    &[
                        Value::String(id),
                        Value::Int(a),
                        Value::Int(b),
                        Value::Float(target),
                    ],
                )? != Some(Value::Bool(true))
                {
                    return Err(failure(
                        "Select an active motor and a target inside its limits.",
                    ));
                }
                self.render_active(true)
            }
            Request::WorldImpulse {
                index,
                ticket,
                amount,
            } => {
                let ticket = ticket
                    .parse::<i64>()
                    .map_err(|_| failure("Invalid rigid body ticket"))?;
                if !(0..2048).contains(&index)
                    || ticket <= 0
                    || !amount.into_iter().all(|v| v.abs() <= 1e6)
                {
                    return Err(failure("Invalid impulse"));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                let [x, y, z] = amount;
                let impulse = Value::Vector3D(xrack_runtime::scene3d::Vector3D::new(x, y, z));
                active.windows.set_paused(true);
                if active.instance.invoke(
                    "xrack-world-impulse",
                    &[Value::Int(index), Value::Int(ticket), impulse],
                )? != Some(Value::Bool(true))
                {
                    return Err(failure("Select an active dynamic body and check its axes."));
                }
                self.render_active(true)
            }
            Request::WorldBatch { edits } => {
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                world_batch(&active.instance, edits)?;
                active.windows.set_paused(true);
                self.render_active(true)
            }
            Request::WorldFrame {
                index,
                ticket,
                center,
                position,
                transform,
            } => {
                use xrack_runtime::{
                    Length, Point2D,
                    scene3d::{Point3D, Vector3D},
                };
                let ticket = ticket
                    .parse::<i64>()
                    .map_err(|_| failure("Invalid placement ticket"))?;
                if !(0..2048).contains(&index)
                    || ticket <= 0
                    || !center.into_iter().chain(position).all(f64::is_finite)
                {
                    return Err(failure("Invalid placement sample"));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                active.windows.set_paused(true);
                let (method, a, b) = if let Some(shape) = transform {
                    if !shape.rotation.into_iter().all(f64::is_finite)
                        || !shape.scale.into_iter().all(|s| (0.01..=100.).contains(&s))
                    {
                        return Err(failure("Invalid placement rotation or scale"));
                    }
                    let vector = |[x, y, z]: [f64; 3]| Value::Vector3D(Vector3D::new(x, y, z));
                    (
                        "xrack-world-transform",
                        vector(shape.rotation),
                        vector(shape.scale),
                    )
                } else {
                    (
                        "xrack-world-drag",
                        Value::Point2D(Point2D::new(Length(center[0]), Length(center[1]))),
                        Value::Point3D(Point3D::new(position[0], position[1], position[2])),
                    )
                };
                let result = active
                    .instance
                    .invoke(method, &[Value::Int(index), Value::Int(ticket), a, b])?;
                if result != Some(Value::Bool(true)) {
                    return Err(failure("The placement is no longer active."));
                }
                self.render_active(true)
            }
            Request::WorldSnapshot { id, since, views } => {
                let preview = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("No world scene is running."))?;
                // Reloading the same component preserves its selection scope.
                // A newly activated instance can reuse the old revision, so
                // only cache within one activation. A missing revision forces
                // a full report.
                let world_revision = preview
                    .instance
                    .cached_preview_child_integer(&id, "revision", None)
                    .map(|revision| format!("{}:{id}:{revision}", self.activation));
                // The camera and layout may change without a world mutation.
                let report =
                    if views.is_none() && world_revision.is_some() && since == world_revision {
                        None
                    } else {
                        let projection =
                            views.as_ref().and_then(|views| {
                                preview.windows.selected().inspect_frame().map(
                                    |(root, layout, _)| {
                                        scene_edit::WorldProjection::new(root, layout, views)
                                    },
                                )
                            });
                        Some(world_snapshot(&preview.instance, projection.as_ref())?)
                    };
                Ok((
                    Reply {
                        world_snapshot: report,
                        world_revision,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::AnimationGraph { id } => {
                let active = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("No scene is running."))?;
                let read = |name, field| {
                    active
                        .instance
                        .cached_preview_child_integer(&id, name, field)
                };
                let animation_graph =
                    read("playback", Some("ticket")).map(|ticket| AnimationGraphSnapshot {
                        state: read("state-index", None).unwrap_or(-1),
                        transition: read("transition-index", None).unwrap_or(-1),
                        ticket: ticket.to_string(),
                    });
                Ok((
                    Reply {
                        animation_graph,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::CurveFrame { time, slot, values } => self.curve_frame(time, slot, values),
            Request::IkFrame { time, slot, point } => self.ik_frame(time, slot, point),
            Request::JointFrame {
                clip,
                time,
                yaw,
                pitch,
                strength,
                joints,
            } => self.joint_frame(clip, time, yaw, pitch, strength, joints),
            Request::PauseSimulation { paused } => {
                if self.debugger.is_some() {
                    return Err(failure("Clock controls require a live preview"));
                }
                self.active_windows()?.set_paused(paused);
                self.render_active(true)
            }
            Request::StepSimulation => {
                if self.debugger.is_some() || !self.active_windows()?.step() {
                    return Err(failure("Pause the simulation before stepping"));
                }
                self.render_active(true)
            }
            Request::LoadReplay { tokens } => {
                self.load_game_file(game_file::GameFile::Replay, Value::StringList(tokens))
            }
            Request::SaveReplay => self.save_game_file(game_file::GameFile::Replay),
            Request::LoadGameSave { tokens } => {
                self.load_game_file(game_file::GameFile::Save, Value::StringList(tokens))
            }
            Request::SaveGameSave => self.save_game_file(game_file::GameFile::Save),
            Request::LoadStage { contents } => {
                self.load_game_file(game_file::GameFile::Stage, Value::String(contents))
            }
            Request::ReloadStage { contents } => {
                let accepted = game_file::reload_stage(self.game_file_instance()?, contents)?;
                if accepted && let Some(preview) = &mut self.active {
                    preview.timeline.clear();
                }
                let (mut reply, frame) = self.render_active(accepted && !self.check)?;
                reply.stage_loaded = Some(accepted);
                Ok((reply, frame))
            }
            Request::SaveStage => self.save_game_file(game_file::GameFile::Stage),
            Request::ViewportStatistics { enabled } => {
                let renderer = self
                    .renderer
                    .as_mut()
                    .ok_or_else(|| failure("no preview renderer is active"))?;
                renderer.set_viewport_statistics_enabled(enabled);
                self.render_active(true)
            }
            Request::Inspect => {
                let Preview {
                    instance,
                    windows,
                    schedule,
                    ..
                } = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("no preview component is loaded"))?;
                let mut inspection = inspect(windows.selected(), schedule)?;
                if windows.selection().is_none() {
                    inspection.properties = instance
                        .properties()
                        .take(128)
                        .map(|(name, ty, writable)| InspectedProperty {
                            name: name.into(),
                            kind: format!("{ty:?}"),
                            writable,
                        })
                        .collect();
                }
                Ok((
                    Reply {
                        inspection: Some(inspection),
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::SceneTree => {
                let scene = self.active_windows()?.selected();
                let scene_tree = scene
                    .inspect_frame()
                    .map(|(node, layout, _)| scene_edit::tree(node, layout));
                Ok((
                    Reply {
                        scene_tree,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::SelectSceneNode {
                viewport_path,
                row,
                id,
                node_reference,
            } => {
                let scene = self.active_windows()?.selected();
                let scene_object = scene.inspect_frame().and_then(|(node, layout, _)| {
                    let row = match node_reference.as_deref() {
                        Some(reference) => Some(scene_edit::resolve_node_row(
                            node,
                            &viewport_path,
                            reference,
                        )?),
                        None => row,
                    };
                    scene_edit::select(node, layout, &viewport_path, row, &id)
                });
                Ok((
                    Reply {
                        scene_object,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::SelectSceneInstance {
                viewport_path,
                row,
                mesh_node,
                index,
                node_reference,
            } => {
                let scene = self.active_windows()?.selected();
                let scene_object = scene.inspect_frame().and_then(|(node, layout, _)| {
                    let row = match node_reference.as_deref() {
                        Some(reference) => {
                            scene_edit::resolve_node_row(node, &viewport_path, reference)?
                        }
                        None => row,
                    };
                    scene_edit::select_instance(
                        node,
                        layout,
                        &viewport_path,
                        row,
                        [mesh_node, index],
                    )
                });
                Ok((
                    Reply {
                        scene_object,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::FrameSceneSelection {
                viewport_path,
                row,
                instance,
            } => {
                let windows = self.active_windows()?;
                let scene = windows.selected();
                let (node, layout, _) = scene
                    .inspect_frame()
                    .ok_or_else(|| failure("no preview frame"))?;
                let (target, bounds) =
                    scene_edit::frame_selection(node, layout, &viewport_path, row, instance)
                        .ok_or_else(|| failure("the selection has no frameable geometry"))?;
                windows
                    .selected_mut()
                    .set_viewport_camera_fit(target, bounds);
                self.render_active(true)
            }
            Request::UseSceneCamera {
                viewport_path,
                row,
                id,
            } => {
                let windows = self.active_windows()?;
                let scene = windows.selected();
                let (node, layout, _) = scene
                    .inspect_frame()
                    .ok_or_else(|| failure("no preview frame"))?;
                let (target, reference) =
                    scene_edit::preview_camera_selection(node, layout, &viewport_path, row, &id)
                        .ok_or_else(|| failure("the selected camera is no longer available"))?;
                windows
                    .selected_mut()
                    .set_viewport_camera(target, id, reference);
                self.render_active(true)
            }
            Request::ResetSceneCamera => {
                let redraw = self
                    .active_windows()?
                    .selected_mut()
                    .reset_viewport_camera();
                self.render_active(redraw)
            }
            Request::NavigateSceneCamera { orbit, pan, zoom } => {
                let redraw = self
                    .active_windows()?
                    .selected_mut()
                    .navigate_viewport_camera(orbit, pan, zoom);
                self.render_active(redraw)
            }
            Request::PickSceneObject { x, y, parent } => {
                let scene = self.active_windows()?.selected();
                let scene_object = scene.inspect_frame().and_then(|(node, layout, _)| {
                    scene_edit::pick(node, layout, Point { x, y }, parent)
                });
                Ok((
                    Reply {
                        scene_object,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::MeasureScenePoint {
                x,
                y,
                follow_surface,
            } => {
                let point = Point { x, y };
                self.edit_measurement(if follow_surface {
                    scene_measure::MeasureAction::Follow(point)
                } else {
                    scene_measure::MeasureAction::Add(point)
                })
            }
            Request::UndoSceneMeasurement => {
                self.edit_measurement(scene_measure::MeasureAction::Undo)
            }
            Request::ClearSceneMeasurement => {
                self.edit_measurement(scene_measure::MeasureAction::Clear)
            }
            Request::RestoreWindow => self.interact(PreviewScene::request_window_restore),
            Request::Scale { scale } => {
                self.scale = Some(scale);
                self.render_active(true)
            }
            Request::SelectWindow { window } => {
                let changed = self.active_windows()?.select(window);
                self.render_active(changed)
            }
            Request::NativeDialogResult { id, result } => {
                let changed = self
                    .active_windows()?
                    .finish_native_dialog(id, result.into());
                self.render_active(changed)
            }
            Request::ClipboardResult { id, success, text } => {
                let changed = self.active_windows()?.finish_clipboard(id, success, &text);
                self.render_active(changed)
            }
            Request::Escape => self.interact(PreviewScene::escape),
            Request::Gamepad { input } => {
                let input = GamepadInput::decode(input).map_err(failure)?;
                if self.check {
                    self.active_windows()?.selected_mut().gamepad_input(input);
                    Ok((Reply::default(), Vec::new()))
                } else {
                    self.interact_if(|scene| scene.gamepad_input(input))
                }
            }
            Request::Composition { id, phase } => match phase {
                CompositionPhase::Start => {
                    self.interact_with(|scene, renderer| scene.begin_text_composition(renderer, id))
                }
                CompositionPhase::Update { text } => {
                    self.interact_if(|scene| scene.update_text_composition(id, text))
                }
                CompositionPhase::Commit { text } => {
                    self.interact_if(|scene| scene.finish_text_composition(id, &text))
                }
                CompositionPhase::Cancel => {
                    self.interact_if(|scene| scene.cancel_text_composition(id))
                }
            },
            Request::Key {
                key,
                text,
                pressed,
                repeat,
                control,
                shift,
                alt,
                meta,
                primary,
                macos,
            } => {
                let event = KeyEvent {
                    key,
                    text,
                    repeat,
                    modifiers: KeyModifiers {
                        control,
                        shift,
                        alt,
                        meta,
                        primary,
                    },
                };
                self.interact_with(|scene, renderer| {
                    scene.keyboard_for_platform(
                        renderer,
                        &event,
                        pressed,
                        macos.unwrap_or(cfg!(target_os = "macos")),
                    )
                })
            }
            Request::Click { x, y } if x.is_finite() && y.is_finite() => {
                self.interact(|scene| scene.click(Point { x, y }))
            }
            Request::Click { .. } => Err(failure("invalid click position")),
            Request::ContextMenu { x, y } if x.is_finite() && y.is_finite() => {
                self.interact_if(|scene| scene.open_context_menu(Some(Point { x, y })))
            }
            Request::Hover { x, y } if x.is_finite() && y.is_finite() => {
                self.interact_if(|scene| scene.hover(Point { x, y }))
            }
            Request::Leave => self.interact_if(PreviewScene::leave),
            Request::ContextMenu { .. } | Request::Hover { .. } => {
                Err(failure("invalid menu pointer position"))
            }
            Request::Pointer {
                phase,
                x,
                y,
                click,
                pan,
                contact,
                primary,
                touch,
                button,
                control,
                shift,
                alt,
                meta,
            } if x.is_finite() && y.is_finite() => {
                let point = Point { x, y };
                let contact = PointerContact {
                    id: contact,
                    primary,
                    event: PointerEvent {
                        button: if pan {
                            PointerButton::Middle
                        } else {
                            button.into()
                        },
                        is_touch: touch,
                        modifiers: KeyModifiers {
                            control,
                            shift,
                            alt,
                            meta,
                            primary: if cfg!(target_os = "macos") {
                                meta
                            } else {
                                control
                            },
                        },
                        ..Default::default()
                    },
                };
                self.interact_if(|scene| match phase {
                    PointerPhase::Press => scene.press_contact(contact, point, pan),
                    PointerPhase::Move => scene.move_contact(contact, point),
                    PointerPhase::Release => scene.finish_contact(contact, point, click, false),
                    PointerPhase::Cancel => scene.finish_contact(contact, point, false, true),
                })
            }
            Request::Pointer { .. } => Err(failure("invalid pointer position")),
            Request::FileDrag {
                sequence,
                x,
                y,
                paths,
                drop,
            } if x.is_finite() && y.is_finite() => {
                self.interact_if(|scene| scene.file_drag(sequence, Point { x, y }, paths, drop))
            }
            Request::FileDrag { .. } => Err(failure("invalid file drop position")),
            Request::FileDragLeave { sequence } => {
                self.interact_if(|scene| scene.leave_file_drag(sequence))
            }
            Request::DelayKey { key, pressed } => {
                self.interact_if(|scene| match (key.map(ActivationKey::from), pressed) {
                    (Some(key), true) => scene.press_delay_key(key),
                    (Some(key), false) => scene.release_delay_key(key),
                    (None, _) => scene.cancel_delay_key(),
                })
            }
            Request::SplitDrag { phase, x, y, start }
                if x.is_finite()
                    && y.is_finite()
                    && start.is_none_or(|(x, y)| x.is_finite() && y.is_finite()) =>
            {
                let point = Point { x, y };
                self.interact_if(|scene| match phase {
                    SplitPhase::Start => start.is_some_and(|(x, y)| {
                        scene.begin_split_drag(Point { x, y }) && scene.move_split_drag(point)
                    }),
                    SplitPhase::Move => scene.move_split_drag(point),
                    SplitPhase::Finish => {
                        scene.move_split_drag(point);
                        scene.finish_split_drag()
                    }
                    SplitPhase::Cancel => scene.finish_split_drag(),
                })
            }
            Request::SplitDrag { .. } => Err(failure("invalid split position")),
            Request::Wheel {
                x,
                y,
                dx,
                dy,
                shift,
                control,
                alt,
                meta,
                lines,
            } if [x, y, dx, dy].into_iter().all(f32::is_finite)
                && lines.is_none_or(|(x, y)| x.is_finite() && y.is_finite()) =>
            {
                let event = xrack_runtime::WheelEvent {
                    delta_x: xrack_runtime::Length(f64::from(dx)),
                    delta_y: xrack_runtime::Length(f64::from(dy)),
                    lines_x: lines.map_or(0.0, |(x, _)| f64::from(x)),
                    lines_y: lines.map_or(0.0, |(_, y)| f64::from(y)),
                    is_line: lines.is_some(),
                    modifiers: KeyModifiers {
                        shift,
                        control,
                        alt,
                        meta,
                        primary: if cfg!(target_os = "macos") {
                            meta
                        } else {
                            control
                        },
                    },
                    ..Default::default()
                };
                self.interact_with(|scene, renderer| {
                    scene.wheel_event_with_renderer(renderer, Point { x, y }, event);
                    true
                })
            }
            Request::Wheel { .. } => Err(failure("invalid wheel input")),
            Request::Edit {
                action,
                text,
                select,
            } => {
                let action = match action.as_str() {
                    "paste" => return self.interact(|scene| scene.paste(&text)),
                    "undo" => return self.interact(|scene| scene.replay_edit(false)),
                    "redo" => return self.interact(|scene| scene.replay_edit(true)),
                    "tab" => return self.interact(|scene| scene.table_tab(select)),
                    "up" => {
                        return self.interact(|scene| scene.navigate(NavigationKey::Up, select));
                    }
                    "down" => {
                        return self.interact(|scene| scene.navigate(NavigationKey::Down, select));
                    }
                    "page_up" => {
                        return self
                            .interact(|scene| scene.navigate(NavigationKey::PageUp, select));
                    }
                    "page_down" => {
                        return self
                            .interact(|scene| scene.navigate(NavigationKey::PageDown, select));
                    }
                    "insert" => EditAction::Insert(&text),
                    "backspace" => EditAction::Backspace,
                    "delete" => EditAction::Delete,
                    "left" => EditAction::Left(select),
                    "right" => EditAction::Right(select),
                    "home" => EditAction::Home(select),
                    "end" => EditAction::End(select),
                    "select_all" => EditAction::SelectAll,
                    _ => return Err(failure("unknown text edit action")),
                };
                self.interact(|scene| scene.edit(action))
            }
        }
    }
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
mod tests {
    use super::*;

    #[test]
    fn world_offset_guards_both_part_tickets_and_returns_only_pose_fields() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"struct Offset { valid:bool, center:point2d, position:point3d, orientation:quaternion3d, secret:string }
            export component Demo inherits Window {
                public function xrack-world-offset(i:int,t:int,p:int,u:int)->Offset {
                    Offset {valid:i==2 && p==3 && t==9007199254740993 && u==5, center:Point2D.new(-2px, 5px),
                        position:Point3D.new(1,2,3), orientation:Quaternion3D.identity(), secret:"payload"}
                }
            }"#;
        host.load("links.xr", source, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let query = |parent, parent_ticket: &str| Request::WorldOffset {
            child: 2,
            ticket: "9007199254740993".into(),
            parent,
            parent_ticket: parent_ticket.into(),
        };
        assert!(host.request(query(2, "5")).is_err());
        assert!(host.request(query(3, "6")).is_err());
        assert!(host.request(query(3, "0")).is_err());
        let (reply, bytes) = host.request(query(3, "5")).unwrap();
        assert!(bytes.is_empty());
        assert_eq!(
            reply.world_offset.unwrap(),
            serde_json::json!({"center":[-2.,5.],"position":[1.,2.,3.],"orientation":[0.,0.,0.,1.]})
        );
    }

    #[test]
    fn world_batch_checks_all_rows_and_invokes_the_typed_method_once() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let text = r#"struct Delta {
            index:int, ticket:int, center:point2d, position:point3d, rotation:vector3d, scale:vector3d,
        }
        export component Demo inherits Window {
            out property <int> calls;
            out property <float> total;
            public function xrack-world-batch(edits:[Delta]) -> bool {
                root.calls += 1;
                let mut sum = 0.0;
                for edit in edits {
                    if edit.ticket != 9007199254740993 + edit.index { return false; }
                    sum += edit.position.z + edit.center.y / 1px + edit.rotation.x * edit.scale.y;
                }
                root.total = sum;
                true
            }
        }"#;
        host.load("group.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let active = host.active.as_ref().unwrap().instance.clone();
        let edit = |i: i64| PlacementEdit {
            index: i,
            ticket: (9007199254740993_i64 + i).to_string(),
            center: [1., 2.],
            position: [0., 0., 3.],
            rotation: [4., 0., 0.],
            scale: [1., 0.5, 1.],
        };
        let mut send = |edits| host.request(Request::WorldBatch { edits });
        assert!(send(vec![]).is_err());
        assert!(send(vec![edit(1), edit(1)]).is_err());
        let mut invalid = edit(2);
        invalid.scale[0] = 0.;
        assert!(send(vec![edit(1), invalid]).is_err());
        assert_eq!(active.get("calls").unwrap(), Value::Int(0));
        send(vec![edit(1), edit(2)]).unwrap();
        assert_eq!(active.get("calls").unwrap(), Value::Int(1));
        assert_eq!(active.get("total").unwrap(), Value::Float(14.));
        let mut stale = edit(2);
        stale.ticket = "1".into();
        assert!(send(vec![edit(1), stale]).is_err());
        assert_eq!(active.get("total").unwrap(), Value::Float(14.));
    }

    #[test]
    fn world_steps_and_impulses_require_a_live_generation_and_bounded_inputs() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let text = r#"export component Demo inherits Window {
            out property <int> ticks;
            out property <float> velocity;
            public function xrack-world-drive(id:string,a:int,b:int,x:float) -> bool {
                if id != "lift" || a != 9007199254740993 || b != 9 || x < 0 || x > 1.5 { return false; }
                root.velocity=x; true
            }
            public function xrack-world-step() -> float { root.ticks += 1; root.ticks == 3 ? 4.5 : 0.0 }
            public function xrack-world-impulse(i:int,t:int,v:vector3d) -> bool {
                if i != 0 || t != 9007199254740993 {return false;}
                root.velocity += v.y; true
            }
        }"#;
        host.load("motion.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let app = host.active.as_ref().unwrap().instance.clone();
        for steps in [-1, 0, 5, i64::MAX] {
            assert!(
                host.request(Request::WorldStep {
                    steps,
                    threshold: None
                })
                .is_err()
            );
        }
        let kick = |ticket: &str, y| Request::WorldImpulse {
            index: 0,
            ticket: ticket.into(),
            amount: [0., y, 0.],
        };
        let key = "9007199254740993";
        assert!(host.request(kick("9007199254740992", 1.)).is_err());
        assert!(host.request(kick(key, f64::NAN)).is_err());
        let drive = |a: &str, b: &str, target: f64| Request::WorldDrive {
            id: "lift".into(),
            first_ticket: a.into(),
            second_ticket: b.into(),
            target,
        };
        assert!(host.request(drive("9007199254740992", "9", 1.)).is_err());
        assert!(host.request(drive(key, "8", 1.)).is_err());
        assert!(host.request(drive(key, "9", f64::NAN)).is_err());
        assert!(host.request(drive(key, "9", 2.)).is_err());
        assert_eq!(app.get("velocity").unwrap(), Value::Float(0.));
        host.request(drive(key, "9", 1.25)).unwrap();
        assert_eq!(app.get("velocity").unwrap(), Value::Float(1.25));
        host.request(drive(key, "9", 0.)).unwrap();
        host.request(kick(key, 4.8)).unwrap();
        for threshold in [0., -0.01, f64::NAN, f64::INFINITY] {
            assert!(
                host.request(Request::WorldStep {
                    steps: 1,
                    threshold: Some(threshold)
                })
                .is_err()
            );
        }
        let advance = host
            .request(Request::WorldStep {
                steps: 4,
                threshold: Some(4.5),
            })
            .unwrap()
            .0
            .world_advance
            .unwrap();
        assert_eq!(advance, serde_json::json!({"steps":3,"paused":true}));
        assert_eq!(app.get("velocity").unwrap(), Value::Float(4.8));
        assert_eq!(app.get("ticks").unwrap(), Value::Int(3));
        let normal = host
            .request(Request::WorldStep {
                steps: 4,
                threshold: None,
            })
            .unwrap()
            .0
            .world_advance
            .unwrap();
        assert_eq!(normal, serde_json::json!({"steps":4,"paused":false}));
        assert_eq!(app.get("ticks").unwrap(), Value::Int(7));
        assert!(host.active.as_ref().unwrap().windows.paused());
    }

    #[test]
    fn world_drag_checks_the_generation_and_preserves_the_exact_coordinates() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let text = r#"export component Demo inherits Window {
            out property <float> height-read;
            public function xrack-world-transform(index:int,ticket:int,angles:vector3d,factors:vector3d) -> bool {
                if index != 1 || ticket != 9007199254740993 { return false; }
                root.height-read = angles.z * factors.y;
                true
            }
            public function xrack-world-drag(index:int,ticket:int,center:point2d,position:point3d) -> bool {
                if index != 1 || ticket != 9007199254740993 { return false; }
                root.height-read = center.y / 1px + position.z;
                true
            }
        }"#;
        host.load("edit.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let query = |index, ticket: &str, z| Request::WorldFrame {
            index,
            ticket: ticket.to_owned(),
            center: [3., 10.],
            position: [-1., 2., z],
            transform: None,
        };
        let app = host.active.as_ref().unwrap().instance.clone();
        let key = "9007199254740993";
        assert!(host.request(query(1, "9007199254740992", 4.)).is_err());
        assert!(host.request(query(1, key, f64::INFINITY)).is_err());
        assert!(host.request(query(-1, key, 2.)).is_err());
        assert_eq!(app.get("height-read").unwrap(), Value::Float(0.));
        host.request(query(1, key, 0.25)).unwrap();
        assert_eq!(app.get("height-read").unwrap(), Value::Float(10.25));
        let sample = |sy| {
            serde_json::from_value::<Request>(serde_json::json!({
                "type":"world_frame","index":1,"ticket":key,"center":[0.,0.],"position":[0.,0.,0.],
                "transform":{"rotation":[0.,10.,-45.],"scale":[1.,sy,1.]}
            }))
            .unwrap()
        };
        assert!(host.request(sample(0.)).is_err());
        assert!(host.request(sample(100.1)).is_err());
        assert_eq!(app.get("height-read").unwrap(), Value::Float(10.25));
        host.request(sample(1.5)).unwrap();
        assert_eq!(app.get("height-read").unwrap(), Value::Float(-67.5));
        assert!(host.active.as_ref().unwrap().windows.paused());
    }

    #[test]
    fn world_snapshot_keeps_tickets_exact_and_omits_custom_payloads() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let query = |since| Request::WorldSnapshot {
            id: "world".into(),
            since,
            views: None,
        };
        assert!(host.request(query(None)).is_err());
        let text = r#"struct Item { id:string, part:string, prefab:string, kind:string, scope:string, home:string,
            parent:int, slot:int, ticket:int, value:int, removed:bool, center:point2d, position:point3d, data:string }
            struct BoxInfo {index:int,piece:int,kind:string,sensor:bool, layer:int, mask:int, center:point2d,
                map-size:vector2d, angle:float, position:point3d, size:vector3d, orientation:quaternion3d}
            struct Telemetry {index:int,ticket:int,mode:string,mass:float,sleeping:bool,velocity:vector3d,spin:vector3d,map-speed:vector2d}
            struct Sample {position:point3d,center:point2d,normal:vector3d,map-normal:vector2d,impulse:vector3d,strength:float}
            struct Hit {body:int,other:int,ticket:int,other-ticket:int,touching:bool,points:[Sample]}
            struct Constraint {id:string,kind:string,first:int,second:int,first-ticket:int,second-ticket:int,
                a:point3d,b:point3d,map-a:point2d,map-b:point2d,axis:vector3d,map-axis:vector2d,
                motor:bool,min:float,max:float,position:float,target:float,linear:float,angular:float}
            struct Report { room:string,visit:int,rows:[Item], boxes:[BoxInfo], sensing:bool, impacts:[Hit],reporting:bool,joints:[Constraint],
                motions:[Telemetry],physics-ready:bool }
            component Store inherits Rectangle {
                out property <int> revision;
                public function touch() { root.revision += 1; }
                public function reset() { root.revision = 2; }
            }
            export component Demo inherits Window {
                world := Store {}
                public function reset() { world.reset(); }
                out property <int> reads;
                in-out property <int> target: 2;
                in-out property <int> endpoint: 2;
                public function touch() { world.touch(); }
                public function xrack-world-snapshot() -> Report {
                    root.reads += 1;
                    Report {room:"hall",visit:2,rows:[Item { id:"player",part:"arm",prefab:"Rig",kind:"rod",
                        scope:"world",home:"",parent:-1,slot:4,ticket:9007199254740993,value:6,removed:false,
                        center:Point2D.new(12px,32px),position:Point3D.new(1,2,3),data:"private" },
                        Item {id:"deck",part:"base",prefab:"Tile",kind:"ground",scope:"world",home:"",parent:-1,
                            slot:3,ticket:2,value:0,removed:false,center:Point2D.new(0px,0px),position:Point3D.new(0,0,0),data:"private"}],
                        joints:[Constraint{id:"rail",kind:"Prismatic",first:0,second:1,first-ticket:9007199254740993,second-ticket:root.endpoint,
                            a:Point3D.new(1,0,0),b:Point3D.new(1,1,0),map-a:Point2D.new(10px,10px),map-b:Point2D.new(10px,0px),
                            axis:Vector3D.new(0,1,0),map-axis:Vector2D.new(0px,-10px),motor:true,min:0,max:2,position:1,target:1.5,linear:0.3,angular:0}],
                        reporting:true,impacts:[Hit{body:0,other:1,ticket:9007199254740993,other-ticket:root.target,touching:true,
                            points:[Sample {position:Point3D.new(0,0,0),center:Point2D.new(0px,0px),normal:Vector3D.new(0,1,0),
                                map-normal:Vector2D.new(0px,-32px),impulse:Vector3D.new(0,4,0),strength:4}]}],
                        motions:[Telemetry {index:0,ticket:9007199254740993,mode:"Planar",mass:1.5,sleeping:false,
                            velocity:Vector3D.new(0,3,0),spin:Vector3D.new(0,0,2),map-speed:Vector2D.new(0px,-96px)},
                            Telemetry {index:1,ticket:2,mode:"Fixed",mass:0,sleeping:false,
                                velocity:Vector3D.new(0,0,0),spin:Vector3D.new(0,0,0),map-speed:Vector2D.new(0px,0px)}],
                        physics-ready:true,sensing:true,boxes:[BoxInfo {index:0,piece:0,kind:"Box",sensor:true,layer:2,mask:4294967295,
                            center:Point2D.new(12px,32px),map-size:Vector2D.new(28px,15px),angle:30,
                            position:Point3D.new(1,2,3),size:Vector3D.new(3,2,1),orientation:Quaternion3D.identity()},
                            BoxInfo {index:0,piece:1,kind:"Sphere",sensor:true,layer:2,mask:4294967295,
                            center:Point2D.new(2px,3px),map-size:Vector2D.new(10px,10px),angle:0,
                            position:Point3D.new(1,0,3),size:Vector3D.new(1,1,1),orientation:Quaternion3D.identity()}]}
                }
            }"#;
        host.load("world.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let app = host.active.as_ref().unwrap().instance.clone();
        app.invoke("touch", &[]).unwrap();
        let (reply, bytes) = host.request(query(None)).unwrap();
        let revision = reply.world_revision.unwrap();
        let cached = host.request(query(Some(revision.clone()))).unwrap().0;
        assert!(cached.world_snapshot.is_none());
        assert_eq!(cached.world_revision.as_deref(), Some(revision.as_str()));
        assert_eq!(app.get("reads").unwrap(), Value::Int(1));
        app.invoke("touch", &[]).unwrap();
        let changed = host.request(query(Some(revision.clone()))).unwrap().0;
        assert!(changed.world_snapshot.is_some());
        assert_ne!(changed.world_revision, Some(revision));
        assert_eq!(app.get("reads").unwrap(), Value::Int(2));
        assert!(bytes.is_empty());
        let data = reply.world_snapshot.unwrap();
        assert_eq!(data["rows"][0]["ticket"], "9007199254740993");
        assert_eq!(data["sensing"], true);
        assert_eq!(data["boxes"][0]["mapSize"], serde_json::json!([28., 15.]));
        assert_eq!(data["boxes"][0]["mask"], 4294967295_u32);
        assert_eq!(data["boxes"][0]["angle"], 30.);
        assert_eq!(data["boxes"][1]["piece"], 1);
        assert_eq!(data["boxes"][1]["kind"], "Sphere");
        assert_eq!(data["physicsReady"], true);
        assert_eq!(data["impacts"][0]["strength"], 4.);
        assert_eq!(
            data["impacts"][0]["points"][0]["normal"],
            serde_json::json!([0., 1., 0.])
        );
        let rail = &data["joints"][0];
        assert_eq!(rail["first"]["ticket"], "9007199254740993");
        assert_eq!(rail["second"]["position"], serde_json::json!([1., 1., 0.]));
        assert_eq!(rail["position"], 1.);
        assert_eq!(rail["target"], 1.5);
        app.set("endpoint", Value::Int(4)).unwrap();
        assert!(host.request(query(None)).is_err());
        app.set("endpoint", Value::Int(2)).unwrap();
        app.set("target", Value::Int(3)).unwrap();
        assert!(host.request(query(None)).is_err());
        // Reload preserves public inputs. Restore the correct generation
        // before staging the next scene.
        app.set("target", Value::Int(2)).unwrap();
        assert_eq!(data["rows"][0]["motion"]["mass"], 1.5);
        assert_eq!(
            data["rows"][0]["motion"]["mapSpeed"],
            serde_json::json!([0., -96.])
        );
        assert_eq!(data["rows"][0]["center"], serde_json::json!([12., 32.]));
        assert!(!data.to_string().contains("private"));

        let old = changed.world_revision.unwrap();
        host.load(
            "world.xr",
            &text.replace("hall", "dock"),
            Default::default(),
            None,
        )
        .unwrap();
        // Staging a new candidate must not invalidate the active game.
        let pending = host.request(query(Some(old.clone()))).unwrap().0;
        assert!(pending.world_snapshot.is_none());
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let next = &host.active.as_ref().unwrap().instance;
        next.invoke("reset", &[]).unwrap();
        assert_eq!(
            next.cached_preview_child_integer("world", "revision", None),
            Some(2)
        );
        let reloaded = host.request(query(Some(old.clone()))).unwrap().0;
        assert_ne!(reloaded.world_revision, Some(old));
        assert_eq!(reloaded.world_snapshot.unwrap()["room"], "dock");
    }

    #[test]
    fn graph_observation_reads_only_cached_public_members_and_preserves_ticket_precision() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let query = |id: &str| Request::AnimationGraph { id: id.to_owned() };
        assert!(host.request(query("graph")).is_err());
        let text = r#"struct Playback {ticket: int}
            component Graph inherits Rectangle {
                out property <int> state-index: -1;
                private property <int> transition-index: 8;
                out property <Playback> playback;
                callback go() => {
                    root.state-index = 2;
                    root.playback = Playback { ticket: 9007199254740993 };
                }
            }
            export component Stage inherits Window {
                graph := Graph {}
                callback go() => { graph.go(); }
            }"#;
        host.load("graph.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        host.active
            .as_ref()
            .unwrap()
            .instance
            .invoke("go", &[])
            .unwrap();
        assert!(
            host.request(query("missing"))
                .unwrap()
                .0
                .animation_graph
                .is_none()
        );
        let (reply, bytes) = host.request(query("graph")).unwrap();
        assert!(bytes.is_empty());
        let graph = reply.animation_graph.unwrap();
        assert_eq!(graph.state, 2);
        assert_eq!(graph.transition, -1);
        assert_eq!(graph.ticket, "9007199254740993");
    }

    #[test]
    fn curve_samples_validate_overrides_and_read_the_paused_scene() {
        let query = |time, slot, slope| Request::CurveFrame {
            time,
            slot,
            values: [0.25, 2.0, slope, 1.],
        };
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        assert!(host.request(query(0., 0, 0.)).is_err());
        let text = r#"struct Values { time:float, t0:float, m0:float }
            export component App inherits Window {
                out property <float> current;
                callback xrack-curve-sample(time:float,slot:int,at:float,v:float,left:float,right:float) -> Values => {
                    root.current=time;
                    Values {time:time,t0:v,m0:slot==2 ? v+left+right : at}
                }
            }"#;
        host.load("curves.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        assert!(host.request(query(-1., 0, 0.)).is_err());
        assert!(host.request(query(0., 32768, 0.)).is_err());
        assert!(host.request(query(0., 0, f64::NAN)).is_err());
        let values = host
            .request(query(1.25, 2, -0.5))
            .unwrap()
            .0
            .curve_frame
            .unwrap();
        assert_eq!(values["t0"], 2.);
        assert_eq!(values["m0"], 2.5);
        let active = host.active.as_ref().unwrap();
        assert!(active.windows.paused());
        assert_eq!(active.instance.get("current").unwrap(), Value::Float(1.25));
    }

    #[test]
    fn ik_editor_seeks_and_renders_one_paused_instance() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let sample = |time, slot| Request::IkFrame {
            time,
            slot,
            point: [3., 4., 5.],
        };
        assert!(host.request(sample(0., -1)).is_err());
        let text = r#"struct TestPose { anchor: point3d, joint: point3d, tip: point3d,
            target: point3d, pole: point3d, valid: bool, reached: bool, clockwise: bool, upper: float, lower: float }
            export component Arm inherits Window {
                out property <float> cursor;
                callback xrack-ik-sample(seconds:float, slot:int, p:point3d) -> TestPose => {
                    root.cursor=seconds;
                    TestPose {anchor:p,joint:p,tip:p,target:p,pole:p,valid:true,reached:slot==0,clockwise:false,upper:1,lower:2}
                }
            }"#;
        host.load("arm.xr", text, Default::default(), None).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        assert!(host.request(sample(f64::NAN, 0)).is_err());
        assert!(host.request(sample(0., 1024)).is_err());
        let (reply, _) = host.request(sample(0.45, 0)).unwrap();
        let pose = reply.ik_frame.unwrap();
        assert_eq!(pose.tip, [3., 4., 5.]);
        assert!(pose.reached);
        let active = host.active.as_ref().unwrap();
        assert!(active.windows.paused());
        assert_eq!(active.instance.get("cursor").unwrap(), Value::Float(0.45));
    }

    #[test]
    fn joint_sampling_reports_projected_slots_and_rejects_invalid_requests() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let query = |weight, count| Request::JointFrame {
            clip: "Walk".into(),
            time: 0.25,
            yaw: 15.,
            pitch: 5.,
            strength: weight,
            joints: [vec![1; count], vec![2, 3]],
        };
        assert!(host.request(query(1., 1)).is_err());
        let text = r#"export component XrackJointPreview inherits Window {
            in-out property <string> clip-name;
            in-out property <float> time;
            in-out property <float> yaw;
            in-out property <float> pitch;
            in-out property <float> strength;
            out property <float> duration: 2.0;
            out property <bool> valid <- root.clip-name == "Walk" && root.time == 0.25 && root.strength == 0.5;
            callback joint-at(target: bool, index: int) -> projectedpoint3d => {
                Scene3D.project(root.yaw,root.pitch,4,Point2D.new(300px,240px),
                    Point3D.new(index == 3 ? 100 : 0,target ? 0.2 : 0,0))
            }
        }"#;
        host.load("joints.xr", text, Default::default(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        assert!(host.request(query(1.1, 1)).is_err());
        assert!(host.request(query(1., 513)).is_err());
        let (reply, _) = host.request(query(0.5, 1)).unwrap();
        let frame = reply.joint_frame.unwrap();
        assert!(frame.valid);
        assert_eq!(frame.duration, 2.);
        assert!(frame.points[0][0].is_some());
        assert!(frame.points[1][0].is_some());
        assert!(frame.points[1][1].is_none());
    }

    #[test]
    fn replay_files_use_only_the_active_components_typed_callbacks() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"
            export component Replay inherits Window {
                in-out property <[string]> recorded: ["initial"];
                callback import-replay(tokens: [string]) -> bool => {
                    let valid = Model.at(tokens, 0, "") == "archive";
                    if valid { root.recorded = tokens; }
                    valid
                }
                callback export-replay() -> [string] => { root.recorded }
            }
            export component Other inherits Window {
                callback import-replay(tokens: string) -> bool => { true }
                callback export-replay() -> int => { 1 }
            }
        "#;
        host.load(
            "preview-replay.xr",
            source,
            BTreeMap::new(),
            Some("Replay".into()),
        )
        .unwrap();
        assert!(
            host.request(Request::SaveReplay).is_err(),
            "a staged scene is not active"
        );
        let activated = host
            .request(Request::Activate {
                scene_selection: None,
            })
            .unwrap()
            .0;
        let capabilities = activated.replay_files.unwrap();
        assert!(capabilities.load && capabilities.save);
        let archive = vec!["archive".to_owned(), "航线".to_owned()];
        let loaded = host
            .request(Request::LoadReplay {
                tokens: archive.clone(),
            })
            .unwrap()
            .0;
        assert_eq!(loaded.replay_loaded, Some(true));
        let rejected = host
            .request(Request::LoadReplay {
                tokens: vec!["wrong format".into()],
            })
            .unwrap()
            .0;
        assert_eq!(rejected.replay_loaded, Some(false));
        assert!(
            host.request(Request::LoadReplay {
                tokens: vec!["archive".to_owned(), "a".repeat(1024 * 1024)]
            })
            .is_err()
        );
        assert!(
            host.request(Request::LoadReplay {
                tokens: vec!["archive".to_owned(), "\0".repeat(180_000)],
            })
            .is_err(),
            "escaping can exceed the file limit even when the decoded string fits",
        );
        let saved = host.request(Request::SaveReplay).unwrap().0;
        assert_eq!(saved.replay_tokens, Some(archive));

        host.load(
            "preview-replay.xr",
            source,
            BTreeMap::new(),
            Some("Other".into()),
        )
        .unwrap();
        let activated = host
            .request(Request::Activate {
                scene_selection: None,
            })
            .unwrap()
            .0;
        assert!(activated.replay_files.is_none());
        assert!(
            host.request(Request::LoadReplay {
                tokens: vec!["archive".to_owned()]
            })
            .is_err()
        );
        assert!(host.request(Request::SaveReplay).is_err());
    }

    #[test]
    fn game_save_files_do_not_dispatch_to_replay_callbacks() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"
            export component World inherits Window {
                in-out property <[string]> state: ["fresh"];
                callback import-save(tokens: [string]) -> bool => {
                    let valid = Model.at(tokens, 0, "") == "world";
                    if valid { root.state = tokens; }
                    valid
                }
                callback export-save() -> [string] => { root.state }
            }
        "#;
        host.load(
            "preview-save.xr",
            source,
            BTreeMap::new(),
            Some("World".into()),
        )
        .unwrap();
        let activated = host
            .request(Request::Activate {
                scene_selection: None,
            })
            .unwrap()
            .0;
        assert!(activated.replay_files.is_none());
        let capabilities = activated.game_save_files.unwrap();
        assert!(capabilities.load && capabilities.save);
        assert!(host.request(Request::SaveReplay).is_err());
        let snapshot = vec!["world".into(), "基地".into()];
        let loaded = host
            .request(Request::LoadGameSave {
                tokens: snapshot.clone(),
            })
            .unwrap()
            .0;
        assert_eq!(loaded.game_save_loaded, Some(true));
        let invalid = host
            .request(Request::LoadGameSave {
                tokens: vec!["replay".into()],
            })
            .unwrap()
            .0;
        assert_eq!(invalid.game_save_loaded, Some(false));
        assert!(
            host.request(Request::LoadGameSave {
                tokens: vec!["\0".repeat(180_000)]
            })
            .is_err()
        );
        let saved = host.request(Request::SaveGameSave).unwrap().0;
        assert_eq!(saved.game_save_tokens, Some(snapshot));
    }

    #[test]
    fn keep_game_imports_only_into_the_matching_staged_instance() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"
            export component World inherits Window {
                out property <int> score;
                out property <int> imports;
                in-out property <[string]> log: ["base"];
                callback advance() => { root.score += 1; Model.append(root.log, "live"); }
                callback import-save(tokens: [string]) -> bool => {
                    root.score = Strings.to-int(Model.at(tokens, 0, ""), -1);
                    Model.append(root.log, "candidate");
                    root.imports += 1;
                    true
                }
                callback export-save() -> [string] => { [Strings.format("{}", root.score)] }
            }
            export component Other inherits Window {}
        "#;
        let load = |file: &str, component: &str, text: &str, keep: bool| {
            serde_json::from_value::<Request>(serde_json::json!({
                "type": "load", "filename": file, "component": component, "text": text, "keep_game": keep,
            })).unwrap()
        };
        let current = |host: &Host| host.active.as_ref().unwrap().instance.clone();
        let activate = || Request::Activate {
            scene_selection: None,
        };
        host.request(load("game.xr", "World", source, false))
            .unwrap();
        host.request(activate()).unwrap();
        current(&host).invoke("advance", &[]).unwrap();
        host.active.as_mut().unwrap().windows.set_paused(true);
        for rejected in [
            load("game.xr", "World", &source.replace("true", "false"), true),
            load(
                "game.xr",
                "World",
                &source.replace("import-save", "removed"),
                true,
            ),
            load("other.xr", "World", source, true),
            load("game.xr", "Other", source, true),
            load("game.xr", "World", "invalid", true),
        ] {
            assert!(host.request(rejected).is_err());
            assert!(host.pending.is_none());
            assert_eq!(current(&host).get("score").unwrap(), Value::Int(1));
            assert_eq!(current(&host).get("imports").unwrap(), Value::Int(0));
            assert_eq!(
                current(&host).get("log").unwrap(),
                Value::StringList(vec!["base".into(), "live".into()])
            );
        }
        let (reply, _) = host
            .request(load("game.xr", "World", source, true))
            .unwrap();
        assert!(reply.simulation.unwrap().paused);
        assert_eq!(current(&host).get("imports").unwrap(), Value::Int(0));
        host.request(activate()).unwrap();
        assert_eq!(current(&host).get("score").unwrap(), Value::Int(1));
        assert_eq!(current(&host).get("imports").unwrap(), Value::Int(1));
        assert_eq!(
            current(&host).get("log").unwrap(),
            Value::StringList(vec!["base".into(), "candidate".into()])
        );
        host.request(load("game.xr", "World", source, false))
            .unwrap();
        host.request(activate()).unwrap();
        assert_eq!(current(&host).get("score").unwrap(), Value::Int(0));
    }

    #[test]
    fn keep_game_skips_an_empty_save_but_enforces_file_limits() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"export component Game inherits Window {
            in-out property <[string]> state;
            callback export-save() -> [string] => { root.state }
            callback import-save(tokens: [string]) -> bool => { false }
        }"#;
        host.load("game.xr", source, BTreeMap::new(), None).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        host.load_with_mode("game.xr", source, BTreeMap::new(), None, LoadMode::KeepGame)
            .unwrap();
        host.active
            .as_ref()
            .unwrap()
            .instance
            .set("state", Value::StringList(vec!["x".repeat(1_048_576)]))
            .unwrap();
        let failure = host
            .load_with_mode("game.xr", source, BTreeMap::new(), None, LoadMode::KeepGame)
            .unwrap_err();
        assert!(failure.message.contains("limit"));
        assert!(host.pending.is_none());
    }

    #[test]
    fn stage_files_preserve_text_and_use_the_stage_hooks() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"
            export component Workshop inherits Window {
                in-out property <string> stage: "";
                callback import-stage(contents: string) -> bool => {
                    let valid = Strings.contains(contents, "[markers]");
                    if valid { root.stage = contents; }
                    valid
                }
                callback reload-stage(contents: string) -> bool => {
                    let valid = Strings.contains(contents, "[markers]") && root.stage != "";
                    if valid { root.stage = contents; }
                    valid
                }
                callback export-stage() -> string => { root.stage }
            }
            export component WrongTypes inherits Window {
                callback import-stage(tokens: [string]) -> bool => { true }
                callback export-stage() -> [string] => { ["not stage text"] }
            }
        "#;
        host.load(
            "preview-stage.xr",
            source,
            BTreeMap::new(),
            Some("Workshop".into()),
        )
        .unwrap();
        assert!(host.request(Request::SaveStage).is_err());
        let active = host
            .request(Request::Activate {
                scene_selection: None,
            })
            .unwrap()
            .0;
        let capabilities = active.stage_files.unwrap();
        assert!(capabilities.load && capabilities.save);
        assert!(active.replay_files.is_none() && active.game_save_files.is_none());
        assert!(host.request(Request::SaveStage).is_err(), "empty stage");
        let stage = "S . G\r\n[markers]\r\npickup 电芯 1 0 battery\r\n";
        let loaded = host
            .request(Request::LoadStage {
                contents: stage.into(),
            })
            .unwrap()
            .0;
        assert_eq!(loaded.stage_loaded, Some(true));
        let rejected = host
            .request(Request::LoadStage {
                contents: "invalid stage".into(),
            })
            .unwrap()
            .0;
        assert_eq!(rejected.stage_loaded, Some(false));
        assert!(
            host.request(Request::LoadStage {
                contents: "a".repeat(1024 * 1024 + 1),
            })
            .is_err()
        );
        let saved = host.request(Request::SaveStage).unwrap().0;
        assert_eq!(saved.stage_contents.as_deref(), Some(stage));
        assert!(saved.game_save_tokens.is_none() && saved.replay_tokens.is_none());

        let draft = stage.replace("battery", "charge");
        let active = host.active.as_ref().unwrap().scope;
        let refreshed = host
            .request(Request::ReloadStage {
                contents: draft.clone(),
            })
            .unwrap()
            .0;
        assert_eq!(refreshed.stage_loaded, Some(true));
        assert_eq!(host.active.as_ref().unwrap().scope, active);
        assert!(host.pending.is_none());
        let rejected = host
            .request(Request::ReloadStage {
                contents: "invalid stage".into(),
            })
            .unwrap()
            .0;
        assert_eq!(rejected.stage_loaded, Some(false));
        assert_eq!(
            host.request(Request::SaveStage).unwrap().0.stage_contents,
            Some(draft)
        );

        host.load(
            "preview-stage.xr",
            source,
            BTreeMap::new(),
            Some("WrongTypes".into()),
        )
        .unwrap();
        let active = host
            .request(Request::Activate {
                scene_selection: None,
            })
            .unwrap()
            .0;
        assert!(active.stage_files.is_none());
        assert!(host.request(Request::SaveStage).is_err());
        assert!(
            host.request(Request::ReloadStage {
                contents: stage.into()
            })
            .is_err()
        );
    }

    #[test]
    fn gamepad_protocol_orders_snapshots_and_neutralizes_held_input_on_reload() {
        let file = "/preview/gamepad.xr";
        let source = r#"
export component Probe inherits Window {
    in-out property <int> held: 0;
    in-out property <int> presses: 0;
    in-out property <int> releases: 0;
    in-out property <float> horizontal: 0;
    gamepad-changed(device, connected, left, right, buttons, lt, rt) => {
        if root.held == 0 && buttons == 1 { root.presses += 1; }
        if root.held == 1 && buttons == 0 { root.releases += 1; }
        root.held = buttons;
        root.horizontal = left.x;
    }
}
"#;
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let stage = |host: &mut Host| {
            assert!(
                host.load(file, source, BTreeMap::new(), None)
                    .unwrap()
                    .0
                    .gamepad_enabled
            );
        };
        let activate = |host: &mut Host| {
            host.request(Request::Activate {
                scene_selection: None,
            })
            .unwrap();
        };
        let input = |host: &mut Host, reset, samples| {
            host.request(Request::Gamepad {
                input: serde_json::json!({ "reset": reset, "samples": samples }),
            })
        };
        let button = |buttons| {
            serde_json::json!({
                "device": 1, "connected": true, "left": [0.75, -0.4], "right": [0, 0],
                "triggers": [0, 0.5], "buttons": buttons
            })
        };
        let read = |host: &Host, name| host.active.as_ref().unwrap().instance.get(name).unwrap();

        stage(&mut host);
        activate(&mut host);
        input(&mut host, false, vec![button(1), button(1), button(0)]).unwrap();
        assert_eq!(read(&host, "presses"), xrack_interpreter::HostValue::Int(1));
        assert_eq!(
            read(&host, "releases"),
            xrack_interpreter::HostValue::Int(1)
        );
        input(&mut host, false, vec![button(1)]).unwrap();
        assert_eq!(
            read(&host, "horizontal"),
            xrack_interpreter::HostValue::Float(0.75)
        );

        let mut malformed = button(0);
        malformed["buttons"] = serde_json::json!(-1);
        assert!(input(&mut host, true, vec![malformed]).is_err());
        assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(1));

        stage(&mut host);
        assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(1));
        activate(&mut host);
        assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(0));
        assert_eq!(
            read(&host, "releases"),
            xrack_interpreter::HostValue::Int(2)
        );
        assert_eq!(
            read(&host, "horizontal"),
            xrack_interpreter::HostValue::Float(0.0)
        );

        input(&mut host, false, vec![button(1)]).unwrap();
        input(&mut host, true, Vec::new()).unwrap();
        assert_eq!(read(&host, "held"), xrack_interpreter::HostValue::Int(0));
        assert_eq!(read(&host, "presses"), xrack_interpreter::HostValue::Int(3));
        assert_eq!(
            read(&host, "releases"),
            xrack_interpreter::HostValue::Int(3)
        );
    }

    #[test]
    fn debugger_steps_across_assignments_and_nested_callbacks() {
        use std::cell::RefCell;
        use std::collections::VecDeque;
        use xrack_interpreter::HostValue::Int;

        let filename = "/debug-source/stepper.xr";
        let source = r#"
export component Stepper inherits Window {
    out property <int> count: 0;
    Text { text <- "Count " + root.count; }
    callback add(int);
    add(delta) => {
        let amount = delta + 1;
        root.count += amount;
        root.count += 4;
    }
    callback run();
    run => {
        root.count += 1;
        root.add(2);
        root.count += 10;
    }
}
"#;
        let line = |text| source.lines().position(|line| line.contains(text)).unwrap() + 1;
        let stops = Rc::new(RefCell::new(Vec::new()));
        let actions = RefCell::new(VecDeque::from([
            DebugAction::Next,
            DebugAction::StepIn,
            DebugAction::Next,
            DebugAction::StepOut,
            DebugAction::Continue,
        ]));
        let debugger = Rc::new(Debugger::new({
            let stops = stops.clone();
            move |_, stop| {
                stops.borrow_mut().push(stop);
                actions
                    .borrow_mut()
                    .pop_front()
                    .unwrap_or(DebugAction::Continue)
            }
        }));
        let mut host = Host {
            check: true,
            debugger: Some(debugger.clone()),
            ..Host::default()
        };
        let (reply, _) = host.load(filename, source, BTreeMap::new(), None).unwrap();
        assert!(reply.debug_locations.unwrap()[filename].contains(&line("count += 1;")));
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        host.request(Request::DebugBreakpoints {
            breakpoints: BTreeMap::from([(filename.to_owned(), vec![line("count += 1;")])]),
        })
        .unwrap();
        let instance = &host.active.as_ref().unwrap().instance;
        instance.invoke("run", &[]).unwrap();
        assert_eq!(instance.get("count").unwrap(), Int(18));

        let stops = stops.borrow();
        let current_line = |stop: &Stop| stop.frames[0].location.as_ref().unwrap().line;
        assert_eq!(
            stops.iter().map(current_line).collect::<Vec<_>>(),
            [
                line("count += 1;"),
                line("root.add(2)"),
                line("let amount"),
                line("count += amount"),
                line("count += 10"),
            ]
        );
        assert!(stops[0].breakpoint);
        assert_eq!(stops[0].properties, [("count".into(), "0".into())]);
        assert_eq!(stops[1].properties, [("count".into(), "1".into())]);
        assert_eq!(
            stops[3].locals,
            [("amount".into(), "3".into()), ("delta".into(), "2".into())]
        );
        assert_eq!(stops[3].frames.len(), 2);
        assert_eq!(
            stops[3].frames[1].location.as_ref().unwrap().line,
            line("root.add(2)")
        );
        assert_eq!(stops[4].frames.len(), 1);
    }

    #[test]
    fn paused_properties_use_cached_public_state_without_forcing_bindings() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let text = r#"export component Probe inherits Window {
            out property <int> tick: 3;
            out property <string> stage: "Dock";
            private property <int> hidden: 12;
            out property <int> unused <- root.tick * 11;
            Text { text <- root.stage + " " + root.tick + " " + root.hidden; }
        }"#;
        host.load("clock.xr", text, BTreeMap::new(), None).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let active = host.active.as_mut().unwrap();
        assert!(!active.windows.step());
        active.windows.set_paused(true);
        let values = active.instance.cached_preview_values(true);
        assert_eq!(values.len(), 2, "{values:?}");
        assert!(values.contains(&("tick".into(), "3".into())));
        assert!(values.contains(&("stage".into(), "\"Dock\"".into())));
        assert_eq!(
            active.instance.cached_preview_values(false),
            [("tick".into(), "3".into())]
        );
        assert!(active.windows.step());
        assert_eq!(active.windows.manual_steps(), 1);

        let (reply, _) = host.load("clock.xr", text, BTreeMap::new(), None).unwrap();
        let simulation = reply.simulation.unwrap();
        assert!(simulation.paused);
        assert_eq!(simulation.steps, 0);
        assert!(
            host.load("clock.xr", "invalid", BTreeMap::new(), None)
                .is_err()
        );
        assert!(host.active.as_ref().unwrap().windows.paused());
        let (reply, _) = host.load("other.xr", text, BTreeMap::new(), None).unwrap();
        assert!(!reply.simulation.unwrap().paused);
    }

    #[test]
    fn paused_preview_tracks_cached_aliases_across_component_boundaries() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"
            component Rig inherits Rectangle {
                in-out property <float> phase: 0.125;
                Text { text <- Strings.format("{}", root.phase); }
            }
            component Actor inherits Rectangle {
                rig := Rig {}
                in-out property <float> phase <-> rig.phase;
            }
            export component World inherits Window {
                actor := Actor {}
                in-out property <float> phase <-> actor.phase;
                out property <float> unused <- root.phase * 2;
            }
        "#;
        host.load("alias.xr", source, BTreeMap::new(), Some("World".into()))
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let instance = &host.active.as_ref().unwrap().instance;
        assert_eq!(
            instance.cached_preview_values(true),
            [("phase".into(), "0.125".into())]
        );
        instance.set("phase", Value::Float(0.75)).unwrap();
        assert_eq!(
            instance.cached_preview_values(true),
            [("phase".into(), "0.75".into())]
        );
    }

    #[test]
    fn paused_preview_names_game_states_and_shows_affine_bases_without_payloads() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let text = r#"
            enum Phase { Idle, Ready(string) }
            struct Player { name: string }
            export component Probe inherits Window {
                out property <Phase> phase: Phase::Ready("private payload");
                out property <Player> player: Player { name: "private record" };
                out property <transform2d> hud: Transform2D.translation(8px, -2px);
                out property <transform3d> pose: Transform3D.from-basis(
                    Point3D.new(4, 5, 6), Vector3D.new(-1, 0, 0),
                    Vector3D.new(1, 2, 0), Vector3D.new(0, 0, 3));
            }
        "#;
        host.load("pose.xr", text, BTreeMap::new(), None).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let active = host.active.as_ref().unwrap();
        let values = active.instance.cached_preview_values(false);
        assert_eq!(values.len(), 3, "{values:?}");
        assert!(
            values.contains(&("phase".into(), "Phase::Ready".into())),
            "{values:?}"
        );
        assert!(values.contains(&("hud".into(), "O(8px, -2px) X(1, 0) Y(0, 1)".into())));
        assert!(values.contains(&(
            "pose".into(),
            "O(4, 5, 6) X(-1, 0, 0) Y(1, 2, 0) Z(0, 0, 3)".into()
        )));
        assert_eq!(active.instance.cached_preview_values(true), values);
    }

    #[test]
    fn inspection_reports_frame_geometry_and_omits_password_text() {
        struct Text;
        impl xrack_layout::TextMeasurer for Text {
            fn measure(&mut self, _: &str, _: f32, _: f32) -> xrack_layout::Size {
                xrack_layout::Size::new(40.0, 16.0)
            }
        }
        let mut scene = xrack_runtime::Node::new("Window", None);
        let mut field = xrack_runtime::Node::new("LineEdit", Some("secret"));
        field
            .properties
            .insert("input-type", xrack_runtime::InputType::Password.into());
        field
            .properties
            .insert("text", "sensitive".to_owned().into());
        scene.children.push(field);
        let size = xrack_layout::Size::new(200.0, 120.0);
        let layout = xrack_layout::layout(&scene, size, &mut Text);
        let inspection = inspect_nodes(&scene, &layout, Some(&[0]), &BTreeMap::new());
        assert!(!inspection.truncated);
        let field = inspection
            .elements
            .iter()
            .find(|item| item.id.as_deref() == Some("secret"))
            .unwrap();
        assert!(field.focused);
        assert!(field.bounds[2] > 0.0);
        assert!(field.label.is_none());
        assert!(contains_password(&scene));
    }

    #[test]
    fn preview_uses_compiler_catalog_for_reactive_locale_and_fallback() {
        use xrack_runtime::{Component, LocaleContext};

        let directory = std::env::var_os("TEST_TMPDIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!(
                "xrack-interpreter-localization-{}",
                std::process::id()
            ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("app.xr");
        std::fs::write(
            directory.join("catalog.toml"),
            "default = 'en-US'\n[locales]\nen-US = 'en.ftl'\nzh-CN = 'zh.ftl'",
        )
        .unwrap();
        std::fs::write(
            directory.join("en.ftl"),
            "count = Count { $n }\nsubtitle = Shared fallback",
        )
        .unwrap();
        std::fs::write(directory.join("zh.ftl"), "count = 计数 { $n }").unwrap();
        let source = r#"
            translations "catalog.toml";
            component Caption inherits Label { text <- @tr("subtitle"); }
            export component App inherits Window {
                in-out property <int> count: 4;
                title <- @tr("count", n: root.count);
                Caption {}
            }
        "#;
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let (reply, _) = host
            .load(file.to_str().unwrap(), source, BTreeMap::new(), None)
            .unwrap();
        assert!(reply.inputs.iter().any(|input| input.ends_with("zh.ftl")));
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let ui = &host.active.as_ref().unwrap().instance;
        let locale = LocaleContext::default();
        ui.set_locale_context(locale.clone());
        let scene = ui.try_render().unwrap();
        assert!(scene.text("title").unwrap().starts_with("Count"));
        locale.set_locale("zh-CN").unwrap();
        assert!(ui.scene_dirty());
        let scene = ui.try_render().unwrap();
        assert!(scene.text("title").unwrap().starts_with("计数"));
        assert_eq!(scene.children[0].text("text"), Some("Shared fallback"));
        ui.set("count", xrack_interpreter::HostValue::Int(9))
            .unwrap();
        assert!(
            ui.try_render()
                .unwrap()
                .text("title")
                .unwrap()
                .contains('9')
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn failed_reload_keeps_previous_instance_and_pending_is_explicitly_activated() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = |count| {
            format!(
                "export component App inherits Window {{ in-out property <int> count: {count}; }}"
            )
        };
        host.load("preview.xr", &source(1), BTreeMap::new(), None)
            .unwrap();
        assert!(host.active.is_none());
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let value = |host: &Host| host.active.as_ref().unwrap().instance.get("count").unwrap();
        assert_eq!(value(&host), xrack_interpreter::HostValue::Int(1));

        host.load("preview.xr", &source(2), BTreeMap::new(), None)
            .unwrap();
        assert_eq!(value(&host), xrack_interpreter::HostValue::Int(1));
        assert!(
            host.load(
                "preview.xr",
                "export component App {",
                BTreeMap::new(),
                None
            )
            .is_err()
        );
        assert!(
            host.request(Request::Activate {
                scene_selection: None
            })
            .is_err()
        );
        assert_eq!(value(&host), xrack_interpreter::HostValue::Int(1));
        host.load("preview.xr", &source(3), BTreeMap::new(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        assert_eq!(value(&host), xrack_interpreter::HostValue::Int(3));
    }

    #[test]
    fn startup_rejection_keeps_the_active_preview() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = |value, ready| {
            format!(
                "export component Stage inherits Window {{
                    out property <int> cells: 0;
                    callback initialize() -> bool => {{ root.cells = {value}; {ready} }}
                }}"
            )
        };
        let load = |host: &mut Host, value, ready| {
            host.load_with_mode(
                "stage-preview.xr",
                &source(value, ready),
                BTreeMap::new(),
                None,
                LoadMode::Startup("initialize"),
            )
        };
        load(&mut host, 48, true).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let cells = |host: &Host| host.active.as_ref().unwrap().instance.get("cells").unwrap();
        assert_eq!(cells(&host), Value::Int(48));

        assert!(load(&mut host, 0, false).is_err());
        assert!(host.pending.is_none());
        assert_eq!(cells(&host), Value::Int(48));

        load(&mut host, 35, true).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        assert_eq!(cells(&host), Value::Int(35));
    }

    #[test]
    fn inspected_schedule_follows_activated_source_only() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let source = r#"export component Main inherits Window {
            in property <length> shift: 0px;
            in property <string> caption: "ready";
            width <- 200px + root.shift;
            Rectangle { Text { text <- root.caption; } }
        }"#;
        let load = |host: &mut Host, text: &str| {
            host.load("branches.xr", text, BTreeMap::new(), None)
                .unwrap()
        };
        let activate = |host: &mut Host| {
            host.request(Request::Activate {
                scene_selection: None,
            })
            .unwrap()
        };
        load(&mut host, source);
        activate(&mut host);
        let branch = |host: &Host| {
            let active = host.active.as_ref().unwrap();
            let root = active.instance.try_render().unwrap();
            let plan = root.children[0].render_plan().unwrap();
            active.schedule[&plan.declarations().start].inputs.clone()
        };
        assert_eq!(branch(&host), ["caption"]);
        load(&mut host, &source.replace("caption", "message"));
        assert_eq!(branch(&host), ["caption"]);
        activate(&mut host);
        assert_eq!(branch(&host), ["message"]);
    }

    #[test]
    fn incremental_preview_observes_unsaved_imports_and_recovers_from_errors() {
        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let root = std::env::temp_dir().canonicalize().unwrap();
        let main = root.join("main.xr");
        let child = root.join("child.xr");
        let text = r#"import { Child } from "child.xr";
            export component Main inherits Window {
                in-out property <int> offset: 0;
                out property <int> result <- view.number + root.offset;
                view := Child {}
            }"#;
        let reload = |host: &mut Host, source: &str| {
            host.load(
                main.to_str().unwrap(),
                text,
                BTreeMap::from([(child.clone(), source.to_owned())]),
                Some("Main".into()),
            )?;
            host.request(Request::Activate {
                scene_selection: None,
            })
        };
        let active = |host: &Host| host.active.as_ref().unwrap().instance.clone();
        let version =
            r#"export component Child inherits Rectangle { out property <int> number: 1; }"#;
        reload(&mut host, version).unwrap();
        active(&host).set("offset", Value::Int(10)).unwrap();
        assert_eq!(active(&host).get("result").unwrap(), Value::Int(11));
        assert!(reload(&mut host, "export component Child {").is_err());
        assert!(host.pending.is_none());
        assert_eq!(active(&host).get("result").unwrap(), Value::Int(11));
        reload(&mut host, &version.replace(": 1;", ": 2;")).unwrap();
        assert_eq!(active(&host).get("result").unwrap(), Value::Int(12));
        reload(&mut host, version).unwrap();
        assert_eq!(active(&host).get("result").unwrap(), Value::Int(11));
    }

    #[test]
    fn preview_reload_keeps_written_state_for_the_same_file_and_component() {
        use xrack_runtime::Value;

        let mut host = Host {
            check: true,
            ..Host::default()
        };
        let before = r#"
            export component Main inherits Window {
                in-out property <float> yaw: 24;
                in-out property <int> marker: 1;
                out property <color> lamp: #ff0000;
            }
        "#;
        let after = r#"
            export component Main inherits Window {
                in-out property <float> yaw: 24;
                in-out property <string> marker: "new type";
                out property <color> lamp: #00ff00;
            }
        "#;
        let active = |host: &Host| host.active.as_ref().unwrap().instance.clone();
        host.load("puzzle.xr", before, BTreeMap::new(), None)
            .unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        active(&host).set("yaw", Value::Float(65.0)).unwrap();
        active(&host).set("marker", Value::Int(8)).unwrap();

        host.load("puzzle.xr", after, BTreeMap::new(), None)
            .unwrap();
        assert_eq!(active(&host).get("marker").unwrap(), Value::Int(8));
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        let edited = active(&host);
        assert_eq!(edited.get("yaw").unwrap(), Value::Float(65.0));
        assert_eq!(
            edited.get("marker").unwrap(),
            Value::String("new type".into())
        );
        assert_eq!(
            edited.get("lamp").unwrap(),
            Value::Color(xrack_runtime::Color(0x00ff00ff))
        );

        host.load("other.xr", after, BTreeMap::new(), None).unwrap();
        host.request(Request::Activate {
            scene_selection: None,
        })
        .unwrap();
        assert_eq!(active(&host).get("yaw").unwrap(), Value::Float(24.0));
    }
}
