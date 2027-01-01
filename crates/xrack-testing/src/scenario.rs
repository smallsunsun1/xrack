use crate::{
    ActivationKey, ApplicationState, EditAction, FixedText, Point, PointerStep, Rect, Size,
    UiDriver, mobile,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use xrack_runtime::{Component, GamepadEvent, KeyEvent, Value, Vector3D};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub version: u32,
    pub source: String,
    pub component: String,
    #[serde(default = "default_viewport")]
    pub viewport: [f32; 2],
    #[serde(default)]
    pub truncated: bool,
    pub steps: Vec<Step>,
}

pub fn default_viewport() -> [f32; 2] {
    [640.0, 480.0]
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Enter,
    Space,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "ApplicationState", rename_all = "snake_case")]
enum StateName {
    Active,
    Inactive,
    Background,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    SetViewport {
        width: f32,
        height: f32,
        #[serde(default)]
        safe_area: [f32; 4],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keyboard: Option<[f32; 4]>,
    },
    ShowKeyboard {
        bounds: [f32; 4],
    },
    HideKeyboard {},
    SubmitEditor {
        accepted: bool,
    },
    SetApplicationState {
        #[serde(with = "StateName")]
        state: ApplicationState,
    },
    SystemBack {
        handled: bool,
    },
    ExpectInView {
        id: String,
        #[serde(default)]
        min_width: f32,
        #[serde(default)]
        min_height: f32,
    },
    Click {
        id: String,
    },
    Fill {
        id: String,
        text: String,
    },
    Tab {
        #[serde(default)]
        backward: bool,
    },
    Activate {
        key: Key,
    },
    KeyEvent {
        key: String,
        pressed: bool,
    },
    PointerEvent(PointerStep),
    Gamepad {
        device: i64,
        connected: bool,
        #[serde(default)]
        left_stick: [f64; 2],
        #[serde(default)]
        right_stick: [f64; 2],
        #[serde(default)]
        buttons: i64,
        #[serde(default)]
        left_trigger: f64,
        #[serde(default)]
        right_trigger: f64,
    },
    Scroll {
        id: String,
        dx: f32,
        dy: f32,
    },
    AdvanceTime {
        milliseconds: u64,
    },
    AdvanceFrames {
        frames: u32,
        milliseconds: u64,
    },
    AdvanceTicks {
        ticks: u32,
    },
    Checkpoint {
        name: String,
    },
    RestoreCheckpoint {
        name: String,
    },
    ExpectCheckpoint {
        name: String,
    },
    ExpectProperty {
        name: String,
        value: Json,
    },
    ExpectNode {
        id: String,
        name: String,
        value: Json,
    },
    ExpectFocus {
        id: Option<String>,
    },
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub component: String,
    pub backend: &'static str,
    pub completed_steps: usize,
    pub failure: Option<Failure>,
}

#[derive(Debug, Serialize)]
pub struct Failure {
    pub step: usize,
    pub action: Step,
    pub message: String,
    pub focused: Option<String>,
    pub expected: Option<Json>,
    pub actual: Option<Json>,
    pub reproduction: Json,
    pub source: Option<Json>,
    pub snapshot: Json,
    pub timeline: Vec<Json>,
}

impl Failure {
    /// Bazel collects these files even if the generated Rust test fails.
    pub fn export(&self) -> Result<String, String> {
        let root = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let folder = root.join(format!(
            "xrack-failure-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&folder).map_err(|e| e.to_string())?;
        let path = folder.join("replay.xrtest");
        for (file, data) in [
            (path.clone(), self.reproduction.clone()),
            (
                folder.join("failure.json"),
                serde_json::to_value(self).map_err(|e| e.to_string())?,
            ),
        ] {
            std::fs::write(
                file,
                serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(path.display().to_string())
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(s) = &self.source {
            write!(
                f,
                "{}:{}:{}: ",
                s["file"].as_str().unwrap_or_default(),
                s["line"],
                s["column"]
            )?;
        }
        write!(f, "step {}: {}", self.step, self.message)?;
        if let (Some(expected), Some(actual)) = (&self.expected, &self.actual) {
            write!(f, " (expected {expected}, actual {actual})")?;
        }
        write!(f, " [focus: {}]", self.focused.as_deref().unwrap_or("none"))
    }
}

pub fn value_json(value: &Value) -> Option<Json> {
    property_json(value.property_ref())
}

fn property_json(value: xrack_runtime::PropertyRef<'_>) -> Option<Json> {
    use xrack_runtime::PropertyRef;
    match value {
        PropertyRef::Bool(value) => Some(Json::from(value)),
        PropertyRef::Int(value) => Some(Json::from(value)),
        PropertyRef::Float(value) => serde_json::Number::from_f64(value).map(Json::Number),
        PropertyRef::Length(value) => serde_json::Number::from_f64(value.0).map(Json::Number),
        PropertyRef::String(value) => Some(Json::from(value.as_str())),
        PropertyRef::IntList(values) => Some(Json::Array(
            values.iter().copied().map(Json::from).collect(),
        )),
        PropertyRef::StringList(values) => Some(Json::Array(
            values.iter().map(|s| Json::from(s.as_str())).collect(),
        )),
        _ => None,
    }
}

fn rectangle([x, y, width, height]: [f32; 4]) -> Rect {
    Rect::new(x, y, width, height)
}

impl Scenario {
    pub fn parse(data: &str) -> Result<Self, String> {
        serde_json::from_str(data).map_err(|error| error.to_string())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "unsupported UI test scenario version {}",
                self.version
            ));
        }
        if self.truncated {
            return Err("the recording was truncated".into());
        }
        if self.source.trim().is_empty() || self.component.trim().is_empty() {
            return Err("a scenario requires a source file and component name".into());
        }
        if self.viewport.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err("viewport dimensions must be finite and positive".into());
        }
        if self.steps.is_empty() {
            return Err("scenario has no steps".into());
        }
        let mut checkpoints = BTreeSet::new();
        for (index, step) in self.steps.iter().enumerate() {
            let number = index + 1;
            match step {
                Step::SetViewport {
                    width,
                    height,
                    safe_area,
                    keyboard,
                } => {
                    mobile::validate_geometry(
                        Size::new(*width, *height),
                        *safe_area,
                        keyboard.map(rectangle),
                    )
                    .map_err(|message| format!("step {number}: {message}"))?;
                }
                Step::ShowKeyboard { bounds } => {
                    mobile::validate_geometry(
                        Size::new(self.viewport[0], self.viewport[1]),
                        [0.0; 4],
                        Some(rectangle(*bounds)),
                    )
                    .map_err(|message| format!("step {number}: {message}"))?;
                }
                Step::ExpectInView {
                    id,
                    min_width,
                    min_height,
                } => {
                    if id.trim().is_empty()
                        || [*min_width, *min_height]
                            .into_iter()
                            .any(|v| !v.is_finite() || v < 0.0)
                    {
                        return Err(format!(
                            "step {number}: expect_in_view needs an id and nonnegative minimum dimensions"
                        ));
                    }
                }
                Step::AdvanceTicks { ticks: 0 } => {
                    return Err(format!(
                        "step {number}: advance_ticks requires a positive tick count"
                    ));
                }
                Step::Checkpoint { name } => {
                    if name.trim().is_empty() {
                        return Err(format!("step {number}: checkpoint needs a name"));
                    }
                    if !checkpoints.insert(name) {
                        return Err(format!("step {number}: duplicate checkpoint {name:?}"));
                    }
                }
                Step::RestoreCheckpoint { name } | Step::ExpectCheckpoint { name }
                    if !checkpoints.contains(name) =>
                {
                    return Err(format!("step {number}: unknown checkpoint {name:?}"));
                }
                _ => {}
            }
            if let Step::AdvanceFrames { frames: 0, .. } = step {
                return Err("advance_frames requires a positive frame count".into());
            }
            if let Step::Scroll { dx, dy, .. } = step
                && (!dx.is_finite() || !dy.is_finite())
            {
                return Err("scroll deltas must be finite".into());
            }
            if let Step::KeyEvent { key, .. } = step
                && key.trim().is_empty()
                && key != " "
            {
                return Err("key_event requires a key name".into());
            }
            if let Step::PointerEvent(pointer) = step {
                pointer.validate()?;
            }
            if let Step::Gamepad {
                device,
                left_stick,
                right_stick,
                buttons,
                left_trigger,
                right_trigger,
                ..
            } = step
            {
                if *device < 0 || *buttons < 0 {
                    return Err("gamepad device and button mask must be non-negative".into());
                }
                if left_stick
                    .iter()
                    .chain(right_stick)
                    .any(|axis| !(-1.0..=1.0).contains(axis))
                    || [*left_trigger, *right_trigger]
                        .iter()
                        .any(|trigger| !(0.0..=1.0).contains(trigger))
                {
                    return Err("gamepad sticks must be in [-1, 1] and triggers in [0, 1]".into());
                }
            }
        }
        Ok(())
    }

    pub fn run<C: Component>(
        &self,
        component: C,
        backend: &'static str,
        read: impl Fn(&C, &str) -> Result<Json, String>,
        take_error: impl Fn(&C) -> Option<String>,
    ) -> Result<Report, String> {
        self.run_with_saves(
            component,
            backend,
            read,
            take_error,
            |_| Err("checkpoint requires an export-save handler".into()),
            |_| Err("restore_checkpoint requires an import-save handler".into()),
        )
    }

    /// Run with the game's by-value save hooks. Restore must construct a new
    /// component and import before it is mounted. Focus, held contacts and
    /// non-game timers belong to the discarded instance.
    pub fn run_with_saves<C: Component>(
        &self,
        component: C,
        backend: &'static str,
        read: impl Fn(&C, &str) -> Result<Json, String>,
        take_error: impl Fn(&C) -> Option<String>,
        export: impl Fn(&mut C) -> Result<Vec<String>, String>,
        restore: impl Fn(&[String]) -> Result<C, String>,
    ) -> Result<Report, String> {
        self.observe(
            component,
            backend,
            read,
            take_error,
            (export, restore),
            |_, _| {},
        )
    }

    /// Observe the committed scene at step zero and after each attempted step.
    pub fn observe<C: Component>(
        &self,
        component: C,
        backend: &'static str,
        read: impl Fn(&C, &str) -> Result<Json, String>,
        take_error: impl Fn(&C) -> Option<String>,
        (export, restore): (
            impl Fn(&mut C) -> Result<Vec<String>, String>,
            impl Fn(&[String]) -> Result<C, String>,
        ),
        mut observe: impl FnMut(usize, &UiDriver<C>),
    ) -> Result<Report, String> {
        self.validate()?;
        let mut last_use = BTreeMap::new();
        for (index, step) in self.steps.iter().enumerate() {
            if let Step::RestoreCheckpoint { name } | Step::ExpectCheckpoint { name } = step {
                last_use.insert(name.as_str(), index);
            }
        }
        let mut saves = BTreeMap::new();
        let mut report = Report {
            component: self.component.clone(),
            backend,
            completed_steps: 0,
            failure: None,
        };
        let viewport = Size::new(self.viewport[0], self.viewport[1]);
        let mut ui = UiDriver::headless(component, viewport);
        if let Some(error) = take_error(ui.component()) {
            return Err(format!("failed to prepare the initial frame: {error}"));
        }
        observe(0, &ui);
        let mut timeline = std::collections::VecDeque::new();
        for (index, action) in self.steps.iter().enumerate() {
            let mut result = Ok(());
            let sample = xrack_runtime::update_profile::measure(|| {
                result = apply(&mut ui, action, &read, &mut saves, &export, &restore);
            });
            observe(index + 1, &ui);
            if let Some(s) = sample {
                if timeline.len() == 32 {
                    timeline.pop_front();
                }
                timeline.push_back(serde_json::json!({
                    "step": index+1,"layoutRuns":s.layout_runs,"layoutReuses":s.layout_reuses,
                    "cpuMicros":s.cpu_micros,"truncated":s.causes_truncated,
                    "events":s.causes.iter().map(|e|serde_json::json!({
                        "kind":e.kind,"target":e.target,"source":e.source,"before":e.before,
                        "after":e.after,"nanos":e.nanos,"bytes":e.bytes
                    })).collect::<Vec<_>>()
                }));
            }
            if let Step::Checkpoint { name }
            | Step::RestoreCheckpoint { name }
            | Step::ExpectCheckpoint { name } = action
                && last_use
                    .get(name.as_str())
                    .is_none_or(|last| *last == index)
            {
                saves.remove(name.as_str());
            }
            let result = match take_error(ui.component()) {
                Some(error) => Err(error.into()),
                None => result,
            };
            if let Err(failure) = result {
                let target = self.steps[..=index]
                    .iter()
                    .rev()
                    .find_map(|step| match step {
                        Step::ExpectNode { id, .. }
                        | Step::Click { id }
                        | Step::Fill { id, .. }
                        | Step::Scroll { id, .. } => Some(id.as_str()),
                        _ => None,
                    });
                let node = target
                    .and_then(|id| ui.find_path(id).ok())
                    .and_then(|path| ui.scene().at_path(&path));
                let source=node.and_then(|node|node.action_source()).map(|s|{
                    let source=s.source();
                    let at=source.handler.as_ref().unwrap_or(&source.element);
                    serde_json::json!({"component":source.component,"file":at.file,"line":at.line,"column":at.column,
                        "elementLine":source.element.line,"element":target})
                });
                let mut replay = self.clone();
                replay.steps.truncate(index + 1);
                if let Ok(source) = std::path::Path::new(&replay.source).canonicalize()
                    && let Some(path) = source.to_str()
                {
                    replay.source = path.to_owned();
                }
                let snapshot = node.map(|node| {
                    node.properties
                        .iter()
                        .take(64)
                        .filter_map(|(key, value)| match value {
                            xrack_runtime::PropertyRef::Bool(_)
                            | xrack_runtime::PropertyRef::Int(_)
                            | xrack_runtime::PropertyRef::Float(_)
                            | xrack_runtime::PropertyRef::Length(_) => {
                                Some((key, property_json(value)?))
                            }
                            _ => None,
                        })
                        .collect::<BTreeMap<_, _>>()
                });
                report.failure = Some(Failure {
                    reproduction: serde_json::to_value(replay).map_err(|e| e.to_string())?,
                    source,
                    snapshot: serde_json::json!({"target":target,"properties":snapshot,"asserted":failure.actual}),
                    timeline: timeline.into_iter().collect(),
                    step: index + 1,
                    action: action.clone(),
                    message: failure.message,
                    expected: failure.expected,
                    actual: failure.actual,
                    focused: ui
                        .input()
                        .focused
                        .as_ref()
                        .map(|target| target.element_id().unwrap_or("<unnamed>").to_owned()),
                });
                break;
            }
            report.completed_steps += 1;
        }
        Ok(report)
    }
}

struct FailedStep {
    message: String,
    expected: Option<Json>,
    actual: Option<Json>,
}

impl From<String> for FailedStep {
    fn from(message: String) -> Self {
        Self {
            message,
            expected: None,
            actual: None,
        }
    }
}

fn compare(message: String, expected: &Json, actual: Json) -> Result<(), FailedStep> {
    let same_number = expected
        .as_number()
        .zip(actual.as_number())
        .is_some_and(|(expected, actual)| actual.is_f64() && expected.as_f64() == actual.as_f64());
    if *expected == actual || same_number {
        Ok(())
    } else {
        Err(FailedStep {
            message,
            expected: Some(expected.clone()),
            actual: Some(actual),
        })
    }
}

fn apply<C: Component>(
    ui: &mut UiDriver<C>,
    action: &Step,
    read: &impl Fn(&C, &str) -> Result<Json, String>,
    saves: &mut BTreeMap<String, Vec<String>>,
    export: &impl Fn(&mut C) -> Result<Vec<String>, String>,
    restore: &impl Fn(&[String]) -> Result<C, String>,
) -> Result<(), FailedStep> {
    let target_error = |error: crate::TargetError| error.to_string();
    if ui
        .application_state
        .is_some_and(|s| s != ApplicationState::Active)
        && matches!(
            action,
            Step::Click { .. }
                | Step::Fill { .. }
                | Step::Tab { .. }
                | Step::Activate { .. }
                | Step::SubmitEditor { .. }
                | Step::KeyEvent { .. }
                | Step::PointerEvent(_)
                | Step::Scroll { .. }
                | Step::Gamepad { .. }
        )
    {
        return Err(
            "cannot deliver user input while the application is inactive"
                .to_owned()
                .into(),
        );
    }
    match action {
        Step::SetViewport {
            width,
            height,
            safe_area,
            keyboard,
        } => {
            ui.set_window_geometry(
                Size::new(*width, *height),
                *safe_area,
                keyboard.map(rectangle),
            )?;
        }
        Step::ShowKeyboard { bounds } => ui.set_keyboard(Some(rectangle(*bounds)))?,
        Step::HideKeyboard {} => ui.set_keyboard(None)?,
        Step::SubmitEditor { accepted } => compare(
            "editor submission accepted".into(),
            &Json::Bool(*accepted),
            Json::Bool(ui.submit_editor()),
        )?,
        Step::SetApplicationState { state } => ui.set_application_state(*state),
        Step::SystemBack { handled } => compare(
            "system Back handled".into(),
            &Json::Bool(*handled),
            Json::Bool(ui.system_back()),
        )?,
        Step::ExpectInView {
            id,
            min_width,
            min_height,
        } => {
            let target = ui.find_path(id).map_err(target_error)?;
            let item = ui
                .prepared_frame()
                .item_at(&target)
                .ok_or_else(|| format!("{id} has no prepared layout"))?
                .layout;
            let bounds = item.window_bounds(item.bounds);
            let geometry = ui.window_geometry();
            let [left, top, _, _] = geometry.content_insets;
            let [width, height] = geometry.content_size();
            let content = Rect::new(left as f32, top as f32, width as f32, height as f32);
            let visible = item.visible_window_bounds(item.bounds).intersect(content);
            let covered = ui.input.floating_keyboard().is_some_and(|keyboard| {
                let cover = keyboard.intersect(bounds);
                cover.width > 0.0 && cover.height > 0.0
            });
            const EPSILON: f32 = 0.01;
            if !item.visible
                || covered
                || visible.width <= 0.0
                || visible.height <= 0.0
                || visible.width + EPSILON < bounds.width.max(*min_width)
                || visible.height + EPSILON < bounds.height.max(*min_height)
            {
                let edges = |r: Rect| [r.x, r.y, r.width, r.height];
                return Err(FailedStep {
                    message: format!("{id} is hidden, clipped, keyboard-covered or too small"),
                    expected: Some(
                        serde_json::json!({"fully_visible":true,"min_width":min_width,"min_height":min_height}),
                    ),
                    actual: Some(serde_json::json!({
                        "visible": item.visible, "bounds":edges(bounds), "clipped_bounds":edges(visible),
                        "content":edges(content), "keyboard":geometry.keyboard,
                    })),
                });
            }
        }
        Step::Click { id } => ui.try_click(id).map_err(target_error)?,
        Step::Fill { id, text } => {
            ui.try_click(id).map_err(target_error)?;
            let target = ui.find_path(id).map_err(target_error)?;
            if !ui
                .input()
                .focused
                .as_ref()
                .is_some_and(|focus| focus.path == target)
            {
                return Err(format!("{id} did not receive keyboard focus").into());
            }
            if !ui.edit_focused(EditAction::ReplaceAll(text)) {
                return Err(format!("{id} did not accept text input").into());
            }
        }
        Step::Tab { backward } => ui.tab_with_direction(*backward),
        Step::Activate { key } => {
            let key = match key {
                Key::Enter => ActivationKey::Enter,
                Key::Space => ActivationKey::Space,
            };
            if !ui.activate(key) {
                return Err("the focused control did not activate".to_owned().into());
            }
        }
        Step::KeyEvent { key, pressed } => {
            ui.dispatch_focus_key(
                &KeyEvent {
                    key: key.clone(),
                    ..KeyEvent::default()
                },
                *pressed,
            );
        }
        Step::PointerEvent(pointer) => ui.dispatch_pointer_event(*pointer)?,
        Step::Gamepad {
            device,
            connected,
            left_stick,
            right_stick,
            buttons,
            left_trigger,
            right_trigger,
        } => {
            let event = if *connected {
                GamepadEvent {
                    device: *device,
                    connected: true,
                    left_stick: Vector3D::new(left_stick[0], left_stick[1], 0.0),
                    right_stick: Vector3D::new(right_stick[0], right_stick[1], 0.0),
                    buttons: *buttons,
                    left_trigger: *left_trigger,
                    right_trigger: *right_trigger,
                }
            } else {
                GamepadEvent::disconnected(*device)
            };
            ui.update(|component| component.gamepad_changed(event));
        }
        Step::Scroll { id, dx, dy } => {
            let target = ui.find_path(id).map_err(target_error)?;
            let point = ui.hit_point(&target).map_err(target_error)?;
            if !ui.scroll_at(point, Point { x: *dx, y: *dy }) {
                return Err(format!("scroll did not move {id}").into());
            }
        }
        Step::AdvanceTime { milliseconds } => ui.advance_time(Duration::from_millis(*milliseconds)),
        Step::AdvanceFrames {
            frames,
            milliseconds,
        } => {
            let elapsed = Duration::from_millis(*milliseconds);
            if elapsed
                .checked_mul(*frames)
                .and_then(|total| ui.now.checked_add(total))
                .is_none()
            {
                return Err("frame sequence exceeds the test clock range"
                    .to_owned()
                    .into());
            }
            for _ in 0..*frames {
                ui.advance_frame(elapsed);
            }
        }
        Step::AdvanceTicks { ticks } => {
            for completed in 0..*ticks {
                if !ui.advance_tick() {
                    return Err(
                        format!("no active GameClock after {completed} of {ticks} ticks").into(),
                    );
                }
            }
        }
        Step::Checkpoint { name } => {
            let tokens = export(&mut ui.component)?;
            if tokens.is_empty() {
                return Err(
                    format!("checkpoint {name:?}: export-save returned an empty save").into(),
                );
            }
            saves.insert(name.clone(), tokens);
        }
        Step::RestoreCheckpoint { name } => {
            let tokens = saves
                .get(name)
                .ok_or_else(|| format!("unknown checkpoint {name:?}"))?;
            let component =
                restore(tokens).map_err(|message| format!("checkpoint {name:?}: {message}"))?;
            *ui = UiDriver::with_window(
                component,
                FixedText,
                ui.window_geometry(),
                ui.input.floating_keyboard(),
                ui.application_state,
            );
        }
        Step::ExpectCheckpoint { name } => {
            let expected = saves
                .get(name)
                .ok_or_else(|| format!("unknown checkpoint {name:?}"))?;
            let actual = export(&mut ui.component)?;
            if expected != &actual {
                let difference = expected
                    .iter()
                    .zip(&actual)
                    .position(|(a, b)| a != b)
                    .unwrap_or_else(|| expected.len().min(actual.len()));
                // A save can contain application secrets. Report only the
                // location and lengths, never the contents of either save.
                return Err(format!(
                    "checkpoint {name:?} differs at token {} (expected {} tokens, got {})",
                    difference + 1,
                    expected.len(),
                    actual.len()
                )
                .into());
            }
        }
        Step::ExpectProperty { name, value } => {
            compare(
                format!("property {name}"),
                value,
                read(ui.component(), name)?,
            )?;
        }
        Step::ExpectNode { id, name, value } => {
            let target = ui.find_path(id).map_err(target_error)?;
            let item = ui
                .prepared_frame()
                .item_at(&target)
                .ok_or_else(|| format!("{id} has no prepared layout"))?;
            let actual = match name.as_str() {
                "visible" => Some(Json::Bool(item.layout.visible)),
                "enabled" => Some(Json::Bool(item.layout.enabled)),
                "text" if item.node.is_password() => None,
                _ => item
                    .node
                    .properties
                    .get(name.as_str())
                    .and_then(property_json),
            }
            .ok_or_else(|| format!("{id}.{name} is missing or not available for assertions"))?;
            compare(format!("node {id}.{name}"), value, actual)?;
        }
        Step::ExpectFocus { id } => {
            let actual = ui
                .input()
                .focused
                .as_ref()
                .map(|target| target.element_id().unwrap_or("<unnamed>"));
            compare(
                "keyboard focus".into(),
                &Json::from(id.as_deref()),
                Json::from(actual),
            )?;
        }
    }
    Ok(())
}
