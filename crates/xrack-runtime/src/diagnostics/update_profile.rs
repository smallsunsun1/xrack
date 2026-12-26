//! Counters for an opt-in native UI update on the current thread.
use std::cell::RefCell;
use web_time::Instant;

const MAX_VIEWS: usize = 24;
const MAX_BINDINGS: usize = 48;

/// Work performed by the layout cache to prepare a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramePreparation {
    Reused,
    Reprojected,
    LaidOut,
}

/// One decisive reason per prepared frame. Layout owns the decision;
/// runtime tracing only records it when profiling is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameReason {
    Unchanged,
    CompatibleScene,
    Position,
    Reprojection,
    Initial,
    Viewport,
    Interaction,
    HostGeometry,
    Typography,
    Dependency,
    DerivedScene,
    SceneGeometry,
}

impl FrameReason {
    pub fn preparation(self) -> FramePreparation {
        match self {
            Self::Unchanged | Self::CompatibleScene => FramePreparation::Reused,
            Self::Position | Self::Reprojection => FramePreparation::Reprojected,
            Self::Initial
            | Self::Viewport
            | Self::Interaction
            | Self::HostGeometry
            | Self::Typography
            | Self::Dependency
            | Self::DerivedScene
            | Self::SceneGeometry => FramePreparation::LaidOut,
        }
    }
}

/// CPU timestamps for a completed worker handoff, not GPU display time.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorkerProfile {
    pub queue_us: u64,
    pub encode_submit_us: u64,
    pub present_call_us: u64,
    pub overlap_us: u64,
    pub deferred_redraws: u64,
    pub pressure_us: u64,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateSample {
    pub worker: Option<WorkerProfile>,
    pub frame: Option<u64>,
    pub causes: Vec<Cause>,
    pub causes_truncated: bool,
    pub scene_compared: usize,
    pub scene_reused: usize,
    pub scene_reconciled: usize,
    pub property_evaluations: usize,
    pub property_cache_hits: usize,
    pub layout_runs: usize,
    /// Total of direct reuse and reprojection, for compatibility.
    pub layout_reuses: usize,
    pub layout_direct_reuses: usize,
    pub layout_reprojections: usize,
    pub layout_reasons: Vec<(FrameReason, usize)>,
    pub materialized_rows: usize,
    pub model_rows_scanned: usize,
    pub model_rows_cloned: usize,
    pub scene_projections_built: usize,
    pub scene_projection_cache_hits: usize,
    pub scene_lod_groups_evaluated: usize,
    pub scene_lod_view_cache_hits: usize,
    pub draw_primitives: usize,
    pub quad_batches: usize,
    pub glyph_batches: usize,
    pub vertex_bytes: usize,
    pub gpu_submissions: usize,
    pub window_image_transfers: usize,
    pub window_geometry_builds: usize,
    pub texture_upload_bytes: usize,
    pub geometry_upload_bytes: usize,
    pub geometry_reuses: usize,
    pub cpu_micros: u64,
    pub view_rows: Vec<(String, usize)>,
    pub visual_binding_reads: Vec<(String, &'static str, usize)>,
    pub visual_binding_reads_truncated: bool,
}

thread_local! {
    static CURRENT: RefCell<Option<UpdateSample>> = const { RefCell::new(None) };
}

pub fn measure(update: impl FnOnce()) -> Option<UpdateSample> {
    CURRENT.with(|current| {
        if current.borrow().is_some() {
            update();
            return None;
        }
        struct Clear<'a>(&'a RefCell<Option<UpdateSample>>);
        impl Drop for Clear<'_> {
            fn drop(&mut self) {
                self.0.replace(None);
            }
        }
        let _clear = Clear(current);
        current.replace(Some(UpdateSample::default()));
        let start = Instant::now();
        update();
        let mut sample = current.take()?;
        sample.cpu_micros = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        tracing::debug!(
            target: crate::ui_trace::TARGET,
            event = "ui_update",
            evaluations = sample.property_evaluations as u64,
            cache_hits = sample.property_cache_hits as u64,
            layout_runs = sample.layout_runs as u64,
            layout_reuses = sample.layout_reuses as u64,
            layout_direct_reuses = sample.layout_direct_reuses as u64,
            layout_reprojections = sample.layout_reprojections as u64,
            layout_reasons = ?sample.layout_reasons,
            materialized_rows = sample.materialized_rows as u64,
            scene_projections_built = sample.scene_projections_built as u64,
            scene_projection_cache_hits = sample.scene_projection_cache_hits as u64,
            scene_lod_groups_evaluated = sample.scene_lod_groups_evaluated as u64,
            scene_lod_view_cache_hits = sample.scene_lod_view_cache_hits as u64,
            cpu_micros = sample.cpu_micros,
        );
        Some(sample)
    })
}

#[inline]
fn count(update: impl FnOnce(&mut UpdateSample)) {
    CURRENT.with(|current| {
        if let Some(sample) = current.borrow_mut().as_mut() {
            update(sample);
        }
    });
}

pub(crate) fn sync_scene(compared: usize, reused: usize, full: bool) {
    count(|sample| {
        sample.scene_compared += compared;
        sample.scene_reused += reused;
        sample.scene_reconciled += usize::from(full);
    });
}

pub(crate) fn property(evaluated: bool) {
    count(|sample| {
        if evaluated {
            sample.property_evaluations += 1;
        } else {
            sample.property_cache_hits += 1;
        }
    });
}

pub fn layout(reason: FrameReason) {
    count(|sample| {
        match reason.preparation() {
            FramePreparation::Reused => {
                sample.layout_reuses += 1;
                sample.layout_direct_reuses += 1;
            }
            FramePreparation::Reprojected => {
                sample.layout_reuses += 1;
                sample.layout_reprojections += 1;
            }
            FramePreparation::LaidOut => sample.layout_runs += 1,
        }
        if let Some((_, count)) = sample
            .layout_reasons
            .iter_mut()
            .find(|(seen, _)| *seen == reason)
        {
            *count += 1;
        } else {
            sample.layout_reasons.push((reason, 1));
        }
    });
}

pub fn rows(view: Option<&str>, counted: usize) {
    count(|sample| {
        sample.materialized_rows += counted;
        if let Some(view) = view {
            if let Some((_, rows)) = sample.view_rows.iter_mut().find(|(name, _)| name == view) {
                *rows += counted;
            } else if sample.view_rows.len() < MAX_VIEWS {
                sample.view_rows.push((view.to_owned(), counted));
            }
        }
    });
}

pub fn visual_binding(element: &str, property: &'static str) {
    if element.is_empty() {
        return;
    }
    count(|sample| {
        let entries = &mut sample.visual_binding_reads;
        if let Some((_, _, reads)) = entries
            .iter_mut()
            .find(|(id, name, _)| id == element && *name == property)
        {
            *reads += 1;
        } else if entries.len() < MAX_BINDINGS {
            entries.push((element.to_owned(), property, 1));
        } else {
            sample.visual_binding_reads_truncated = true;
        }
    });
}

#[doc(hidden)]
pub fn model_work(scanned: usize, cloned: usize) {
    count(|sample| {
        sample.model_rows_scanned += scanned;
        sample.model_rows_cloned += cloned;
    });
}

pub(crate) fn scene_projection(reused: bool) {
    count(|sample| {
        if reused {
            sample.scene_projection_cache_hits += 1;
        } else {
            sample.scene_projections_built += 1;
        }
    });
}

pub(crate) fn scene_lod_groups_evaluated(groups: usize) {
    count(|sample| sample.scene_lod_groups_evaluated += groups);
}

pub(crate) fn scene_lod_view_reused() {
    count(|sample| sample.scene_lod_view_cache_hits += 1);
}

#[doc(hidden)]
pub fn draw_primitive() {
    count(|sample| sample.draw_primitives += 1);
}

#[doc(hidden)]
pub fn submit_gpu() {
    count(|sample| sample.gpu_submissions += 1);
}

#[doc(hidden)]
pub fn build_window_geometry() {
    count(|sample| sample.window_geometry_builds += 1);
}

#[doc(hidden)]
pub fn transfer_window_image() {
    count(|sample| sample.window_image_transfers += 1);
}

#[doc(hidden)]
pub fn texture_upload(bytes: usize) {
    scoped_bytes(bytes);
    count(|sample| sample.texture_upload_bytes += bytes);
}

#[doc(hidden)]
pub fn quad_batch(quads: usize) {
    // Six XYUV vertices per quad in the painter's triangle command.
    quad_batch_upload(quads * 6 * 4 * std::mem::size_of::<f32>());
}

#[doc(hidden)]
pub fn quad_batch_upload(bytes: usize) {
    scoped_bytes(bytes);
    count(|sample| {
        sample.quad_batches += 1;
        sample.vertex_bytes += bytes;
    });
}

#[doc(hidden)]
pub fn glyph_batch() {
    count(|sample| sample.glyph_batches += 1);
}

#[doc(hidden)]
pub fn geometry_upload(bytes: usize) {
    scoped_bytes(bytes);
    count(|sample| sample.geometry_upload_bytes += bytes);
}

#[doc(hidden)]
pub fn reused_geometry() {
    count(|sample| sample.geometry_reuses += 1);
}

/// Observations in execution order. No value getter is invoked for diagnostics.
#[derive(Clone, Debug)]
pub struct Cause {
    pub kind: &'static str,
    pub target: String,
    pub source: Option<String>,
    pub before: Option<String>,
    pub after: Option<String>,
    pub nanos: Option<u64>,
    pub bytes: Option<usize>,
}

impl UpdateSample {
    fn event(&mut self, kind: &'static str, target: &str) -> Option<&mut Cause> {
        if self.causes.len() >= 256 {
            self.causes_truncated = true;
            return None;
        }
        self.causes.push(Cause {
            kind,
            target: target.to_owned(),
            source: None,
            before: None,
            after: None,
            nanos: None,
            bytes: None,
        });
        self.causes.last_mut()
    }
}

pub fn record(kind: &'static str, target: &str, source: Option<&str>) {
    count(|s| {
        if let Some(event) = s.event(kind, target) {
            event.source = source.map(str::to_owned);
        }
    });
}

pub(crate) fn change(target: &str, values: impl FnOnce() -> (Option<String>, Option<String>)) {
    count(|s| {
        if let Some(event) = s.event("write", target) {
            (event.before, event.after) = values();
        }
    });
}

// Scoped work can include descendant calls. Only attribute direct uploads to
// the innermost scope. Batched work outside any scope remains frame-wide.
thread_local! {
    static OWNER: std::cell::Cell<Option<usize>> = const {std::cell::Cell::new(None)};
}
#[must_use]
pub struct Work(Option<(usize, Option<usize>, Instant)>);
pub fn work(kind: &'static str, id: &str, field: Option<&str>) -> Work {
    let mut result = Work(None);
    count(|s| {
        let index = s.causes.len();
        if let Some(event) = s.event(kind, id) {
            if let Some(field) = field {
                event.target.push('.');
                event.target.push_str(field);
            }
            result.0 = Some((index, OWNER.replace(Some(index)), Instant::now()));
        }
    });
    result
}
impl Drop for Work {
    fn drop(&mut self) {
        if let Some((index, prev, start)) = self.0 {
            OWNER.set(prev);
            count(|s| {
                if let Some(e) = s.causes.get_mut(index) {
                    e.nanos = Some(start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64);
                }
            });
        }
    }
}

pub(crate) fn read(name: &str, kind: &'static str) {
    count(|s| {
        let owner = OWNER
            .get()
            .and_then(|i| s.causes.get(i))
            .map(|e| e.target.clone());
        if let Some(event) = s.event(kind, name) {
            event.source = owner;
        }
    });
}

pub fn upload(kind: &'static str, target: &str, bytes: usize) {
    if bytes == 0 {
        return;
    }
    count(|s| {
        if let Some(e) = s.event(kind, target) {
            e.bytes = Some(bytes);
        }
    });
}

fn scoped_bytes(bytes: usize) {
    if let Some(index) = OWNER.get() {
        count(|s| {
            if let Some(event) = s.causes.get_mut(index) {
                event.bytes = Some(event.bytes.unwrap_or_default().saturating_add(bytes));
            }
        });
    }
}

#[test]
fn labels_follow_real_invalidations_without_reading_unused_bindings() {
    let health = crate::Property::<i64>::default().traced("root.health", |n| Some(n.to_string()));
    let text = crate::Property::<String>::default().traced("healthText.text", |_| None);
    let read = || text.get(|| health.get(|| 100).to_string());
    assert_eq!(read(), "100");
    let sample = measure(|| {
        health.set_if_changed(90);
        health.set_if_changed(90);
        let _work = work("binding", "healthText", Some("text"));
        assert_eq!(read(), "90");
        assert_eq!(read(), "90");
        geometry_upload(24);
    })
    .unwrap();
    let writes: Vec<_> = sample.causes.iter().filter(|c| c.kind == "write").collect();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].before.as_deref(), writes[0].after.as_deref()),
        (Some("100"), Some("90"))
    );
    assert!(sample.causes.iter().any(|c| c.kind == "invalidate"
        && c.source.as_deref() == Some("root.health")
        && c.target == "healthText.text"));
    assert!(
        sample
            .causes
            .iter()
            .any(|c| c.kind == "binding" && c.bytes == Some(24))
    );
    assert!(
        sample
            .causes
            .iter()
            .any(|c| c.kind == "hit" && c.source.as_deref() == Some("healthText.text"))
    );
}

pub(super) fn statement(at: &crate::action_trace::SourceLocation) {
    count(|s| {
        if let Some(event) = s.event("statement", &at.file) {
            event.source = Some(format!("{}:{}", at.line, at.column));
        }
    });
}

#[test]
fn stored_inputs_report_the_executed_branch_and_nested_statement_scope() {
    use crate::action_trace::{SourceLocation, current_statement, enter_statement};
    static OUTER: SourceLocation = SourceLocation {
        file: std::borrow::Cow::Borrowed("test.xr"),
        line: 4,
        column: 1,
    };
    static INNER: SourceLocation = SourceLocation {
        file: std::borrow::Cow::Borrowed("test.xr"),
        line: 9,
        column: 1,
    };
    let health = crate::Property::default().traced("root.health", |v: &i64| Some(v.to_string()));
    health.set(90);
    let s = measure(|| {
        let _outer = enter_statement(&OUTER);
        {
            let _inner = enter_statement(&INNER);
            assert_eq!(current_statement(), Some(&INNER));
        }
        assert_eq!(current_statement(), Some(&OUTER));
        let _scope = work("binding", "healthText", Some("text"));
        assert_eq!(health.get_once(|| panic!()), 90);
    })
    .unwrap();
    assert!(current_statement().is_none());
    assert!(s.causes.iter().any(|e| e.target == "root.health"
        && e.kind == "read"
        && e.source.as_deref() == Some("healthText.text")));
}
