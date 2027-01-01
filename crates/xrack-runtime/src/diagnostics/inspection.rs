use crate::{
    Node, SceneChanges, ui_trace,
    update_profile::{self, UpdateSample},
};

const MAX_ACTIONS: usize = 48;
const MAX_SAMPLES: usize = 24;
const MAX_TEXT_BYTES: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedAction {
    Click { id: String },
    Fill { id: String, text: String },
    Reload { generation: u64 },
}
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
    sync::{Arc, Mutex, mpsc::Sender},
};
use web_time::Instant;

#[doc(hidden)]
pub struct InspectionInput {
    pub action: RecordedAction,
    pub generation: u64,
    pub deadline: Instant,
    pub reply: Sender<Result<(), String>>,
}

#[derive(Clone, Copy, Debug)]
pub struct PresentedFrame {
    pub frame: u64,
    pub generation: u64,
    pub host_micros: u64,
    pub input_to_present_micros: Option<u64>,
}

/// Thread-safe sink for the platform's asynchronous drawable callback.
#[doc(hidden)]
#[derive(Clone)]
pub struct PresentationFeedback {
    frames: Arc<Mutex<VecDeque<PresentedFrame>>>,
    frame: u64,
    generation: u64,
}

impl PresentationFeedback {
    pub fn record(&self, host_micros: u64, input_to_present_micros: Option<u64>) {
        let mut frames = self
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if frames.len() == MAX_SAMPLES {
            frames.pop_front();
        }
        frames.push_back(PresentedFrame {
            frame: self.frame,
            generation: self.generation,
            host_micros,
            input_to_present_micros,
        });
    }
}

/// CPU recordings and submitted work for the observed 3D viewports of a frame.
#[derive(Clone, Debug, Default)]
pub struct ViewportStatistics {
    pub frame: u64,
    pub views: Vec<ViewportRenderStats>,
    pub truncated: bool,
    pub gpu_timing_supported: bool,
    pub gpu: Option<ViewportGpuFrame>,
    pub resources: Option<SceneResourceStats>,
    pub frame_timing: Option<crate::WindowFrameTiming>,
}

/// The resource caches shared by the viewports of one renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneResourceStats {
    pub frame: u64,
    pub graphics_backend: &'static str,
    pub mesh_buffers: u64,
    pub mesh_bytes: u64,
    pub textures: u64,
    pub texture_bytes: u64,
    pub packed_texture_bytes: u64,
    pub viewport_cache_bytes: u64,
    pub scene_draw_pipelines: u64,
    pub effect_pipelines: u64,
    pub sky_compute_pipelines: u64,
    /// Backend allocator totals for the whole device, if available.
    pub allocator: Option<DeviceAllocatorStats>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceAllocatorStats {
    pub allocations: u64,
    pub allocated_bytes: u64,
    pub reserved_bytes: u64,
}

impl SceneResourceStats {
    #[doc(hidden)]
    pub fn counts(self) -> [(&'static str, u64); 9] {
        [
            ("meshBuffers", self.mesh_buffers),
            ("meshBytes", self.mesh_bytes),
            ("textures", self.textures),
            ("textureBytes", self.texture_bytes),
            ("packedTextureBytes", self.packed_texture_bytes),
            ("viewportCacheBytes", self.viewport_cache_bytes),
            ("sceneDrawPipelines", self.scene_draw_pipelines),
            ("effectPipelines", self.effect_pipelines),
            ("skyComputePipelines", self.sky_compute_pipelines),
        ]
    }
}

/// The latest completed timestamp readback, which can precede the CPU frame.
#[derive(Clone, Debug)]
pub struct ViewportGpuFrame {
    pub frame: u64,
    pub truncated: bool,
    pub views: Vec<ViewportGpuStats>,
}

#[derive(Clone, Debug)]
pub struct ViewportGpuStats {
    pub path: Vec<usize>,
    pub id: Option<String>,
    pub gpu_nanos: u64,
    pub passes: Vec<ViewportGpuPass>,
}

#[derive(Clone, Debug)]
pub struct ViewportGpuPass {
    pub name: String,
    pub count: u32,
    pub gpu_nanos: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportRenderWork {
    Inline,
    Offscreen,
    Retained,
    DisplayOnly,
}

impl ViewportRenderWork {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::Offscreen => "offscreen",
            Self::Retained => "retained",
            Self::DisplayOnly => "display-only",
        }
    }
}

/// Candidate slots assigned to one projected emitter in the main color render.
#[derive(Clone, Debug)]
pub struct ViewportParticleEmitterStats {
    pub id: Arc<str>,
    pub limit: u32,
    pub candidates: u32,
}

/// Particle work prepared for the main color render of a viewport.
#[derive(Clone, Debug, Default)]
pub struct ViewportParticleStats {
    pub budget: u32,
    pub candidates: u32,
    pub submitted: u32,
    pub cpu_prepare_micros: u64,
    pub emitters: Vec<ViewportParticleEmitterStats>,
}

#[derive(Clone, Debug)]
pub struct ViewportRenderStats {
    pub path: Vec<usize>,
    pub id: Option<String>,
    pub work: ViewportRenderWork,
    pub output_size: [u32; 2],
    pub raster_size: Option<[u32; 2]>,
    pub samples: Option<u32>,
    pub cpu_record_micros: u64,
    pub commands: ViewportCommandStats,
    pub command_passes: Vec<ViewportPassCommandStats>,
    pub command_passes_truncated: bool,
    pub assets: ViewportAssetUse,
    pub mesh_draws: u64,
    pub mesh_vertices: u64,
    pub sprite_draws: u64,
    pub sprites: u64,
    pub particles: Option<ViewportParticleStats>,
    pub shadow_passes: u64,
    pub reflection_faces: u64,
    pub capture_passes: u64,
    pub depth_prepass_draws: u64,
    pub mesh_upload_bytes: u64,
    pub blended_resolves: u64,
    pub linked_resolves: u64,
    pub linked_working_bytes: Option<u64>,
}

/// Mesh geometry and material texture allocations bound by observed draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewportAssetUse {
    pub meshes: Vec<ViewportMeshUse>,
    pub textures: Vec<ViewportTextureUse>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewportMeshUse {
    pub label: &'static str,
    pub vertex_bytes: u64,
    pub index_bytes: u64,
    pub draws: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewportTextureUse {
    pub format: String,
    pub extent: [u32; 3],
    pub mip_levels: u32,
    pub bytes: u64,
    pub bindings: u64,
}

/// Recorded commands issued by the viewport's built-in renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewportCommandStats {
    pub complete: bool,
    pub render_passes: u64,
    pub compute_passes: u64,
    pub compute_dispatches: u64,
    pub draw_calls: u64,
    pub draw_vertex_references: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportPassKind {
    Render,
    Compute,
}

impl ViewportPassKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Render => "render",
            Self::Compute => "compute",
        }
    }
}

/// Recorded command statistics for passes with the same kind and label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewportPassCommandStats {
    pub name: String,
    pub kind: ViewportPassKind,
    pub commands: ViewportCommandStats,
}

impl ViewportPassCommandStats {
    pub fn count(&self) -> u64 {
        match self.kind {
            ViewportPassKind::Render => self.commands.render_passes,
            ViewportPassKind::Compute => self.commands.compute_passes,
        }
    }
}

impl ViewportRenderStats {
    #[doc(hidden)]
    pub fn counts(&self) -> [(&'static str, u64); 16] {
        [
            ("renderPasses", self.commands.render_passes),
            ("computePasses", self.commands.compute_passes),
            ("computeDispatches", self.commands.compute_dispatches),
            ("drawCalls", self.commands.draw_calls),
            ("drawVertexReferences", self.commands.draw_vertex_references),
            ("meshDraws", self.mesh_draws),
            ("meshVertices", self.mesh_vertices),
            ("spriteDraws", self.sprite_draws),
            ("sprites", self.sprites),
            ("shadowPasses", self.shadow_passes),
            ("reflectionFaces", self.reflection_faces),
            ("capturePasses", self.capture_passes),
            ("depthPrepassDraws", self.depth_prepass_draws),
            ("meshUploadBytes", self.mesh_upload_bytes),
            ("blendedResolves", self.blended_resolves),
            ("linkedResolves", self.linked_resolves),
        ]
    }
}

/// UI-thread state shared by a live-reload component and its native host.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct WindowInspector(pub(super) Rc<RefCell<State>>);

#[derive(Default)]
pub(super) struct State {
    pub(super) text_reads: super::text_inspection::TextInspections,
    attached: bool,
    picking: bool,
    selected: Option<String>,
    selected_spatial: Option<(String, String)>,
    revision: u64,
    pick_revision: u64,
    scene: Weak<Node>,
    targets: Vec<(String, Vec<usize>)>,
    record: bool,
    record_text: bool,
    actions: Vec<RecordedAction>,
    truncated: bool,
    profile: bool,
    control: bool,
    input: Option<InspectionInput>,
    samples: VecDeque<(u64, u64, UpdateSample)>,
    render_samples: VecDeque<RenderSample>,
    viewport_statistics: ViewportStatistics,
    presented_frames: Arc<Mutex<VecDeque<PresentedFrame>>>,
    next_frame: u64,
    diagnostics: Option<ui_trace::Buffer>,
    updated_requests: Vec<u64>,
    pub(super) generation: u64,
    next_sample: u64,
}

impl WindowInspector {
    pub fn configure_observation(
        &self,
        record: bool,
        record_text: bool,
        profile: bool,
        control: bool,
    ) {
        let mut state = self.0.borrow_mut();
        state.record = record;
        state.record_text = record && record_text;
        state.profile = profile;
        state.control = control;
    }

    pub fn observing(&self) -> bool {
        let state = self.0.borrow();
        state.record || state.profile || state.control || state.text_reads.pending()
    }

    pub fn profiling(&self) -> bool {
        self.0.borrow().profile
    }

    pub fn record_click(&self, scene: &Node, path: &[usize]) {
        if !self.0.borrow().record {
            return;
        }
        if let Some(id) = stable_id(scene, path, &["Button"]) {
            self.push_action(RecordedAction::Click { id });
        }
    }

    pub fn record_fill(&self, scene: &Node, path: &[usize]) {
        if !self.0.borrow().record_text {
            return;
        }
        let Some(node) = scene.at_path(path).filter(|node| !node.is_password()) else {
            return;
        };
        if let Some(id) = stable_id(scene, path, &["SearchField", "LineEdit", "TextEdit"])
            && let Some(text) = node.text("text")
        {
            if text.len() > MAX_TEXT_BYTES {
                self.0.borrow_mut().truncated = true;
            } else {
                self.push_action(RecordedAction::Fill {
                    id,
                    text: text.to_owned(),
                });
            }
        }
    }

    fn push_action(&self, action: RecordedAction) {
        let mut state = self.0.borrow_mut();
        if state.actions.len() < MAX_ACTIONS && !state.truncated {
            state.actions.push(action);
        } else {
            state.truncated = true;
        }
    }

    pub fn recording(&self) -> Option<(Vec<RecordedAction>, bool, bool)> {
        let state = self.0.borrow();
        state
            .record
            .then(|| (state.actions.clone(), state.truncated, state.record_text))
    }

    pub fn advance_generation(&self) {
        let mut state = self.0.borrow_mut();
        state.generation += 1;
        let generation = state.generation;
        state.viewport_statistics = ViewportStatistics::default();
        if state.record {
            drop(state);
            self.push_action(RecordedAction::Reload { generation });
        }
    }

    pub fn push_sample(&self, sample: UpdateSample) {
        let mut state = self.0.borrow_mut();
        if state.samples.len() == MAX_SAMPLES {
            state.samples.pop_front();
        }
        state.next_sample += 1;
        let id = state.next_sample;
        let generation = state.generation;
        state.samples.push_back((id, generation, sample));
    }

    pub fn presentation_feedback(&self) -> PresentationFeedback {
        let mut state = self.0.borrow_mut();
        state.next_frame += 1;
        PresentationFeedback {
            frames: state.presented_frames.clone(),
            frame: state.next_frame,
            generation: state.generation,
        }
    }

    pub fn presentations(&self) -> Vec<PresentedFrame> {
        let frames = self.0.borrow().presented_frames.clone();
        frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .copied()
            .collect()
    }

    pub fn push_render_sample(
        &self,
        update: UpdateSample,
        input_to_submit_micros: Option<u64>,
        prepared_revision: u64,
        scene: SceneChanges,
    ) {
        let mut state = self.0.borrow_mut();
        if state.render_samples.len() == MAX_SAMPLES {
            state.render_samples.pop_front();
        }
        let generation = state.generation;
        let frame = state.next_frame;
        // Bind pending updates to the actual submitted frame. A dropped
        // surface acquisition never invents a frame for an input.
        for (_, epoch, pending) in state.samples.iter_mut().rev() {
            if *epoch != generation || pending.frame.is_some() {
                break;
            }
            pending.frame = Some(frame);
        }
        state.render_samples.push_back(RenderSample {
            frame,
            generation,
            update,
            input_to_submit_micros,
            prepared_revision,
            scene,
        });
    }

    pub fn set_viewport_statistics(&self, statistics: ViewportStatistics) {
        self.0.borrow_mut().viewport_statistics = statistics;
    }

    pub fn set_viewport_gpu_frame(&self, frame: ViewportGpuFrame) {
        self.0.borrow_mut().viewport_statistics.gpu = Some(frame);
    }

    pub fn viewport_statistics(&self) -> ViewportStatistics {
        self.0.borrow().viewport_statistics.clone()
    }

    /// Late completion may arrive after reload, eviction or another submission.
    /// The callback stays on the UI thread and never owns the window.
    pub fn worker_observer(&self) -> impl FnOnce(update_profile::WorkerProfile) + 'static {
        let state = self.0.borrow();
        let key = (state.generation, state.next_frame);
        let weak = Rc::downgrade(&self.0);
        move |worker| {
            if let Some(state) = weak.upgrade()
                && let Some(render) = state
                    .borrow_mut()
                    .render_samples
                    .iter_mut()
                    .rev()
                    .find(|r| (r.generation, r.frame) == key)
            {
                render.update.worker = Some(worker);
            }
        }
    }

    pub fn render_samples(&self) -> Vec<RenderSample> {
        self.0.borrow().render_samples.iter().cloned().collect()
    }

    pub fn set_trace_buffer(&self, buffer: ui_trace::Buffer) {
        self.0.borrow_mut().diagnostics = Some(buffer);
    }

    pub fn trace_events(&self) -> Option<Vec<ui_trace::Fields>> {
        self.0
            .borrow()
            .diagnostics
            .as_ref()
            .map(ui_trace::Buffer::snapshot)
    }

    /// Associate a result write with the next batched native window update.
    pub fn trace_update_from(&self, request: u64) {
        let mut state = self.0.borrow_mut();
        if state.diagnostics.is_some()
            && state.updated_requests.len() < MAX_ACTIONS
            && !state.updated_requests.contains(&request)
        {
            state.updated_requests.push(request);
        }
    }

    pub fn measure_update(&self, update: impl FnOnce()) {
        let _ = self.measure_update_for_frame(None, update);
    }

    #[doc(hidden)]
    pub fn measure_update_for_frame(
        &self,
        frame: Option<(u64, u64)>,
        update: impl FnOnce(),
    ) -> Option<crate::frame_profile::Preparation> {
        let sample = self.measured_sample(frame, update)?;
        let preparation = crate::frame_profile::Preparation::from(&sample);
        self.push_sample(sample);
        Some(preparation)
    }

    #[doc(hidden)]
    pub fn measured_sample(
        &self,
        frame: Option<(u64, u64)>,
        update: impl FnOnce(),
    ) -> Option<UpdateSample> {
        let (generation, requests) = {
            let mut state = self.0.borrow_mut();
            (
                state.generation,
                std::mem::take(&mut state.updated_requests),
            )
        };
        let span = tracing::debug_span!(
            target: ui_trace::TARGET,
            "window_update",
            generation,
            window_id = frame.map(|(window, _)| window),
            frame = frame.map(|(_, frame)| frame),
            // Several result writes can be coalesced in one native frame.
            requests = ?requests
        );
        span.in_scope(|| update_profile::measure(update))
    }

    pub fn samples(&self) -> Option<Vec<(u64, u64, UpdateSample)>> {
        let state = self.0.borrow();
        state
            .profile
            .then(|| state.samples.iter().cloned().collect())
    }

    pub fn queue_input(&self, input: InspectionInput) {
        let mut state = self.0.borrow_mut();
        let error = if !state.control {
            "Launch the live application with XRACK_CONTROL_UI=1"
        } else if input.generation != state.generation {
            "Source generation changed; refresh the target first"
        } else if state.input.is_some() {
            "An inspection action is already queued"
        } else {
            state.input = Some(input);
            return;
        };
        let _ = input.reply.send(Err(error.into()));
    }

    pub fn take_input(&self) -> Option<InspectionInput> {
        let mut state = self.0.borrow_mut();
        let input = state.input.take()?;
        if input.generation != state.generation || input.deadline <= Instant::now() {
            let _ = input.reply.send(Err(
                "The queued action has expired or the source has changed".into(),
            ));
            return None;
        }
        Some(input)
    }

    pub fn input_path(&self, scene: &Node, id: &str) -> Option<Vec<usize>> {
        named_path(scene, id)
    }

    pub fn attach(&self, attached: bool) {
        let mut state = self.0.borrow_mut();
        state.attached = attached;
        state.picking = false;
        state.selected = None;
        state.selected_spatial = None;
        state.scene = Weak::new();
        state.targets.clear();
        state.revision += 1;
    }

    pub fn attached(&self) -> bool {
        self.0.borrow().attached
    }

    pub fn picking(&self) -> bool {
        self.0.borrow().picking
    }

    pub fn set_picking(&self, picking: bool) {
        let mut state = self.0.borrow_mut();
        if state.attached && state.picking != picking {
            state.picking = picking;
            state.revision += 1;
        }
    }

    pub fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    pub fn selection(&self) -> (Option<String>, u64) {
        let state = self.0.borrow();
        (state.selected.clone(), state.pick_revision)
    }

    pub fn select(&self, key: &str) {
        let mut state = self.0.borrow_mut();
        if state.attached
            && (state.selected.as_deref() != Some(key) || state.selected_spatial.is_some())
            && state.targets.iter().any(|(target, _)| target == key)
        {
            state.selected = Some(key.to_owned());
            state.selected_spatial = None;
            state.revision += 1;
        }
    }

    pub fn spatial_selection(&self) -> Option<(String, String)> {
        self.0.borrow().selected_spatial.clone()
    }

    pub fn spatial_selection_path(&self) -> Option<(Vec<usize>, String)> {
        let state = self.0.borrow();
        let (viewport, object) = state.selected_spatial.as_ref()?;
        let path = state
            .targets
            .iter()
            .find(|(key, _)| key == viewport)?
            .1
            .clone();
        Some((path, object.clone()))
    }

    pub fn select_spatial(&self, viewport: &str, object: &str) {
        let mut state = self.0.borrow_mut();
        if !state.attached {
            return;
        }
        let exists = state
            .targets
            .iter()
            .find(|(key, _)| key == viewport)
            .zip(state.scene.upgrade())
            .is_some_and(|((_, path), scene)| {
                scene.at_path(path).is_some_and(|node| {
                    matches!(node.properties.get("model"), Some(crate::PropertyRef::SceneObjects(model))
                        if model.named_row(object).is_some())
                })
            });
        if exists {
            state.selected = Some(viewport.to_owned());
            state.selected_spatial = Some((viewport.to_owned(), object.to_owned()));
            state.revision += 1;
        }
    }

    pub fn pick_spatial(&self, path: &[usize], object: &str) -> bool {
        let mut state = self.0.borrow_mut();
        if !state.attached {
            return false;
        }
        let Some((key, _)) = state.targets.iter().find(|(_, target)| target == path) else {
            return false;
        };
        let key = key.clone();
        state.selected = Some(key.clone());
        state.selected_spatial = Some((key, object.to_owned()));
        state.picking = false;
        state.pick_revision += 1;
        state.revision += 1;
        true
    }

    pub fn matches_scene(&self, scene: &Rc<Node>) -> bool {
        Weak::ptr_eq(&self.0.borrow().scene, &Rc::downgrade(scene))
    }

    pub fn set_targets(&self, scene: &Rc<Node>, targets: Vec<(String, Vec<usize>)>) {
        let mut state = self.0.borrow_mut();
        if state.attached {
            state.scene = Rc::downgrade(scene);
            state.targets = targets;
        }
    }

    pub fn selected_path(&self) -> Option<Vec<usize>> {
        let state = self.0.borrow();
        let selected = state.selected.as_ref()?;
        state
            .targets
            .iter()
            .find_map(|(key, path)| (key == selected).then(|| path.clone()))
    }

    pub fn pick(&self, path: Option<&[usize]>) {
        let mut state = self.0.borrow_mut();
        if !state.attached {
            return;
        }
        state.picking = false;
        state.selected_spatial = None;
        if let Some(key) = path.and_then(|path| {
            state
                .targets
                .iter()
                .filter(|(_, target)| path.starts_with(target))
                .max_by_key(|(_, target)| target.len())
                .map(|(key, _)| key.clone())
        }) {
            state.selected = Some(key);
            state.pick_revision += 1;
        }
        state.revision += 1;
    }
}

#[doc(hidden)]
#[derive(Clone)]
pub struct RenderSample {
    pub frame: u64,
    pub generation: u64,
    pub update: UpdateSample,
    pub input_to_submit_micros: Option<u64>,
    pub prepared_revision: u64,
    pub scene: SceneChanges,
}

fn stable_id(scene: &Node, path: &[usize], kinds: &[&str]) -> Option<String> {
    let node = scene.at_path(path)?;
    let id = node
        .element_id()
        .filter(|_| kinds.contains(&node.kind.name()))?;
    (named_path(scene, id).as_deref() == Some(path)).then(|| id.to_owned())
}

fn named_path(scene: &Node, id: &str) -> Option<Vec<usize>> {
    fn find(node: &Node, id: &str, path: &mut Vec<usize>, found: &mut Option<Vec<usize>>) -> bool {
        if node.element_id() == Some(id) && found.replace(path.clone()).is_some() {
            return false;
        }
        for (index, child) in node.materialized_children() {
            path.push(index);
            if !find(child, id, path, found) {
                return false;
            }
            path.pop();
        }
        true
    }
    let mut found = None;
    if !find(scene, id, &mut Vec::new(), &mut found) {
        return None;
    }
    found.filter(|path| scene.row_key_at(path).is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_tracks_scene_replacement_and_picks_the_closest_target() {
        let inspector = WindowInspector::default();
        let initial = Rc::new(Node::new("Window", None));
        inspector.attach(true);
        inspector.set_targets(
            &initial,
            vec![("root".into(), vec![]), ("list".into(), vec![0])],
        );
        inspector.select("list");
        inspector.select("unknown");
        assert_eq!(inspector.selected_path(), Some(vec![0]));
        let next = Rc::new(Node::new("Window", None));
        assert!(!inspector.matches_scene(&next));
        inspector.set_targets(
            &next,
            vec![("root".into(), vec![]), ("list".into(), vec![1])],
        );
        assert_eq!(inspector.selected_path(), Some(vec![1]));
        inspector.set_picking(true);
        inspector.pick(Some(&[1, 3, 2]));
        assert_eq!(inspector.selection(), (Some("list".into()), 1));
        assert!(!inspector.picking());
        inspector.attach(false);
        inspector.pick(Some(&[1]));
        assert!(!inspector.attached());
        assert!(inspector.selected_path().is_none());
    }
}

#[test]
fn pending_updates_join_only_the_next_submitted_frame_in_the_same_generation() {
    let inspector = WindowInspector::default();
    inspector.configure_observation(false, false, true, false);
    inspector.measure_update(|| update_profile::record("click", "decrement", None));
    inspector
        .measure_update(|| update_profile::layout(update_profile::FrameReason::CompatibleScene));
    assert!(
        inspector
            .samples()
            .unwrap()
            .iter()
            .all(|(_, _, s)| s.frame.is_none())
    );
    let _feedback = inspector.presentation_feedback();
    inspector.push_render_sample(UpdateSample::default(), None, 1, SceneChanges::default());
    let first = inspector.render_samples()[0].frame;
    let observe = inspector.worker_observer();
    assert!(
        inspector
            .samples()
            .unwrap()
            .iter()
            .all(|(_, _, s)| s.frame == Some(first))
    );
    inspector.measure_update(|| {});
    inspector.advance_generation();
    inspector.measure_update(|| {});
    let _feedback = inspector.presentation_feedback();
    inspector.push_render_sample(UpdateSample::default(), None, 2, SceneChanges::default());
    observe(update_profile::WorkerProfile {
        deferred_redraws: 3,
        ..Default::default()
    });
    let renders = inspector.render_samples();
    assert!(renders.last().unwrap().update.worker.is_none());
    if let Some(first_sample) = renders.iter().find(|s| s.frame == first) {
        assert_eq!(first_sample.update.worker.unwrap().deferred_redraws, 3);
    }
    let samples = inspector.samples().unwrap();
    assert_eq!(samples.last().unwrap().2.frame, Some(first + 1));
    assert!(
        !samples
            .iter()
            .any(|(_, epoch, s)| *epoch != samples.last().unwrap().1 && s.frame == Some(first + 1))
    );
}
