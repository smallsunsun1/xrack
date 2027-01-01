//! Opt-in, device-handle-based frame reconstruction. The trace includes
//! imports, attachment writes, load/store intent, declared samples and
//! explicit geometry ranges. It never guesses bindings of opaque callbacks.
use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy)]
pub(crate) struct Recorded {
    scope: usize,
    task: usize,
}

#[derive(Hash, PartialEq, Eq)]
enum Image {
    Whole(wgpu::Texture),
    View(wgpu::TextureView),
}

#[derive(Default)]
pub(super) struct Trace {
    id: usize,
    clock: Option<std::time::Instant>,
    graph: FrameGraph,
    batches: Vec<Batch>,
    images: HashMap<Image, Resource>,
    buffers: HashMap<wgpu::Buffer, Resource>,
    inputs: Vec<Use>,
    ranges: HashMap<wgpu::TextureView, (Use, u32)>,
    pending_buffers: Vec<Use>,
    groups: HashMap<wgpu::BindGroup, Vec<Use>>,
    pub events: Vec<serde_json::Value>,
    pub receipts: Vec<QueueTiming>,
    pub workers: Vec<WindowReceipt>,
    pub issues: Vec<String>,
}

/// One receipt belongs to one window handoff. The UI never waits for it
/// and the result owns only diagnostics, never GPU resources.
#[derive(Clone)]
pub(crate) struct WindowReceipt(
    std::sync::Arc<std::sync::OnceLock<WorkerReport>>,
    std::time::Instant,
);
pub(super) struct WorkerReport {
    pub events: Vec<serde_json::Value>,
    pub receipts: Vec<QueueTiming>,
    pub issues: Vec<String>,
    pub graphs: Vec<(String, Plan)>,
}
#[cfg(not(target_family = "wasm"))]
pub(crate) fn window_receipt() -> Option<WindowReceipt> {
    TRACE.with_borrow_mut(|v| {
        let t = v.as_mut()?;
        let receipt = WindowReceipt(Default::default(), t.clock?);
        t.workers.push(receipt.clone());
        Some(receipt)
    })
}
impl WindowReceipt {
    pub(super) fn get(&self) -> Option<&WorkerReport> {
        self.0.get()
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn record<T>(self, work: impl FnOnce() -> T) -> T {
        let (value, mut report) = super::capture_at(self.1, work);
        for event in &mut report.events {
            event["thread"] = serde_json::json!("window");
        }
        for (name, _) in &mut report.graphs {
            *name = format!("worker/{name}");
        }
        let _ = self.0.set(WorkerReport {
            events: report.events,
            receipts: report.receipts,
            issues: report.issues,
            graphs: report.graphs,
        });
        value
    }
}
thread_local! {
    static TRACE:RefCell<Option<Trace>>=const{RefCell::new(None)};
}

pub(super) struct Guard(Option<Trace>);
impl Drop for Guard {
    fn drop(&mut self) {
        TRACE.set(self.0.take());
    }
}
#[cfg(not(target_family = "wasm"))]
pub(in crate::rdg) fn offset(start: std::time::Instant) -> Option<u64> {
    TRACE.with_borrow(|t| {
        let duration = start.checked_duration_since(t.as_ref()?.clock?)?;
        u64::try_from(duration.as_nanos()).ok()
    })
}
pub(super) fn enter(origin: std::time::Instant) -> Guard {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    Guard(TRACE.replace(Some(Trace {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        clock: Some(origin),
        ..Default::default()
    })))
}
pub(super) fn finish() -> Trace {
    let mut trace = TRACE.take().unwrap_or_default();
    if !trace.inputs.is_empty() || !trace.pending_buffers.is_empty() {
        trace
            .issues
            .push("declared frame inputs without a consuming pass".into());
    }
    if !trace.batches.is_empty() {
        match trace.combined() {
            Ok(plan) => observe("frame submissions", &plan),
            Err(error) => trace.issues.push(error),
        }
    }
    if !trace.graph.tasks.is_empty() {
        match trace.graph.compile(false) {
            Ok(plan) => observe("frame attachments", &plan),
            Err(e) => trace.issues.push(e),
        }
    }
    trace
}

/// Cursor into the observed renderer commands. There is no wall-clock
/// correspondence between a queue batch and its individual logical tasks.
pub(in crate::rdg) struct Submission {
    scope: usize,
    start: usize,
    prior: usize,
}
struct Batch {
    range: Range<usize>,
    tasks: Vec<Task>,
}

pub(in crate::rdg) fn begin_submission() -> Option<Submission> {
    TRACE.with_borrow(|t| {
        t.as_ref().map(|t| Submission {
            scope: t.id,
            start: t.graph.tasks.len(),
            prior: t.batches.len(),
        })
    })
}

impl Submission {
    pub(in crate::rdg) fn finish(self, arena: &Arena, plan: &Plan) {
        TRACE.with_borrow_mut(|trace| {
            let Some(t) = trace.as_mut().filter(|t| t.id == self.scope) else {
                return;
            };
            if self.prior != t.batches.len() || self.start > t.graph.tasks.len() {
                t.issues.push("overlapping graph submission capture".into());
                return;
            }
            match t.remap(arena, plan) {
                Ok(tasks) => t.batches.push(Batch {
                    range: self.start..t.graph.tasks.len(),
                    tasks,
                }),
                Err(e) => t.issues.push(e),
            }
        });
    }
}

impl Trace {
    fn tracked_image(&mut self, t: &wgpu::Texture, kind: Kind) -> Resource {
        let n = self.images.len();
        *self
            .images
            .entry(Image::Whole(t.clone()))
            .or_insert_with(|| {
                self.graph.resource(
                    format!("image {n} {}x{} {:?}", t.width(), t.height(), t.format()),
                    kind,
                    true,
                )
            })
    }

    fn remap(&mut self, arena: &Arena, plan: &Plan) -> Result<Vec<Task>, String> {
        let mut ids = BTreeMap::new();
        let batch = self.batches.len() + 1;
        for life in plan.resources.iter().flatten() {
            // Imports and leased outputs are the only identities that can
            // cross the execution boundary. Private slots remain local even
            // if the backing allocation happens to be reused in a later graph.
            let outer = if (life.imported || life.exported) && life.kind != Kind::Token {
                match life.kind {
                    Kind::Buffer { .. } => self.buffer_id(arena.buffer(life.id)?),
                    _ => self.tracked_image(arena.texture(life.id)?, life.kind),
                }
            } else {
                self.graph
                    .resource(format!("batch {batch}/{}", life.name), life.kind, true)
            };
            ids.insert(life.id, outer);
        }
        let map = |r: &Resource| ids.get(r).copied().ok_or("unknown submitted resource");
        let mut positions = BTreeMap::new();
        let mut tasks = Vec::with_capacity(plan.passes.len());
        for p in &plan.passes {
            let uses = p
                .uses
                .iter()
                .map(|u| Ok(map(&u.resource)?.at(u.range.clone(), u.access)))
                .collect::<Result<Vec<_>, &str>>()?;
            let dependencies = p
                .dependencies
                .iter()
                .map(|index| {
                    positions
                        .get(index)
                        .copied()
                        .ok_or("invalid submitted dependency")
                })
                .collect::<Result<Vec<_>, _>>()?;
            let discard = p.discard.iter().map(map).collect::<Result<Vec<_>, _>>()?;
            let resolves = p
                .resolves
                .iter()
                .map(|(a, b)| Ok((map(a)?, map(b)?)))
                .collect::<Result<Vec<_>, &str>>()?;
            positions.insert(p.index, tasks.len());
            tasks.push(Task {
                kind: crate::rdg::PassKind::Custom,
                name: format!("batch {batch}/{}", p.name),
                program: None,
                async_eligible: p.on_compute,
                recorded: p.recorded,
                pipe: p.pipe,
                uses,
                keep: true,
                discard,
                resolves,
                dependencies,
            });
        }
        Ok(tasks)
    }

    fn combined(&self) -> Result<Plan, String> {
        let mut frame = FrameGraph {
            resources: self.graph.resources.clone(),
            tasks: Vec::new(),
        };
        let mut cursor = 0;
        // Replace the observed subset inside each batch with the exact
        // scheduled commands. Keep the physical timing graph unchanged.
        for batch in &self.batches {
            let gap = self
                .graph
                .tasks
                .get(cursor..batch.range.start)
                .ok_or("inconsistent capture cursor")?;
            Self::append_primary(&mut frame, gap)?;
            let offset = frame.tasks.len();
            for mut task in batch.tasks.iter().cloned() {
                for dep in &mut task.dependencies {
                    *dep += offset;
                }
                frame.tasks.push(task);
            }
            cursor = batch.range.end;
        }
        Self::append_primary(&mut frame, &self.graph.tasks[cursor..])?;
        frame.compile(true)
    }

    fn append_primary(frame: &mut FrameGraph, commands: &[Task]) -> Result<(), String> {
        for mut p in commands.iter().cloned() {
            if !p.dependencies.is_empty() {
                return Err("unexpected explicit edge on observed command".into());
            }
            p.async_eligible = false;
            p.recorded = true;
            frame.tasks.push(p);
        }
        Ok(())
    }
}

pub(in crate::rdg) fn queue(receipt: &QueueTiming) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.receipts.push(receipt.clone())
        }
    });
}
pub(crate) fn event(value: impl FnOnce() -> serde_json::Value) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            t.events.push(value())
        }
    });
}
impl Trace {
    fn buffer_id(&mut self, b: &wgpu::Buffer) -> Resource {
        let n = self.buffers.len();
        *self.buffers.entry(b.clone()).or_insert_with(|| {
            self.graph.resource(
                format!("buffer {n}"),
                Kind::Buffer { bytes: b.size() },
                true,
            )
        })
    }
    fn sampled(&mut self) -> Vec<Use> {
        std::mem::take(&mut self.inputs)
    }
    fn view_use(&mut self, v: &wgpu::TextureView, access: Access) -> Use {
        if let Some((u, _)) = self.ranges.get(v) {
            u.resource.at(u.range.clone(), access)
        } else {
            self.image(v).all(access)
        }
    }
    fn view_uses(
        &mut self,
        v: &wgpu::TextureView,
        access: Access,
    ) -> impl Iterator<Item = Use> + use<> {
        let first = self.view_use(v, access);
        let rows = self.ranges.get(v).map_or(1, |(_, n)| *n);
        let step = u64::from(v.texture().mip_level_count());
        (0..rows).map(move |i| {
            let delta = u64::from(i) * step;
            first
                .resource
                .at(first.range.start + delta..first.range.end + delta, access)
        })
    }
    fn image(&mut self, view: &wgpu::TextureView) -> Resource {
        let t = view.texture();
        let key = if t.mip_level_count() == 1 && t.depth_or_array_layers() == 1 {
            Image::Whole(t.clone())
        } else {
            // wgpu views need not cover identical layers. Keep distinct
            // handles separate when the view range isn't part of the API.
            Image::View(view.clone())
        };
        let n = self.images.len();
        *self.images.entry(key).or_insert_with(|| {
            self.graph.resource(
                format!("image {n} {}x{} {:?}", t.width(), t.height(), t.format()),
                if t.sample_count() == 1 && t.usage().contains(wgpu::TextureUsages::STORAGE_BINDING)
                {
                    Kind::Image {
                        size: [t.width(), t.height()],
                        format: t.format(),
                        mips: 1,
                        layers: 1,
                    }
                } else {
                    Kind::Attachment {
                        size: [t.width(), t.height()],
                        format: t.format(),
                        samples: t.sample_count(),
                    }
                },
                true,
            )
        })
    }

    fn add(&mut self, label: Option<&str>, pipe: Pipe, uses: Vec<Use>) -> Recorded {
        let task = self.graph.pass(
            label
                .filter(|l| !l.trim().is_empty())
                .unwrap_or("unlabelled"),
            pipe,
            uses,
            true,
        );
        Recorded {
            scope: self.id,
            task,
        }
    }
}

/// The owner of an array view supplies its layer range. Never infer a
/// subresource range from the parent when the descriptor is unknown.
pub(crate) fn array_view(view: &wgpu::TextureView, layers: Range<u32>) {
    let mips = u64::from(view.texture().mip_level_count());
    view_range(
        view,
        u64::from(layers.start) * mips..u64::from(layers.end) * mips,
    );
}

/// Register a known view in layer-major order, with mips varying fastest.
pub(crate) fn view_range(view: &wgpu::TextureView, range: Range<u64>) {
    view_rows(view, range, 1)
}
pub(in crate::rdg) fn view_rows(view: &wgpu::TextureView, range: Range<u64>, rows: u32) {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return };
        let t = view.texture();
        let units = u64::from(t.mip_level_count()) * u64::from(t.depth_or_array_layers());
        if rows == 0
            || range.start >= range.end
            || range.end > units
            || u64::from(rows - 1) * u64::from(t.mip_level_count()) > units - range.end
        {
            trace.issues.push("invalid registered image range".into());
            return;
        }
        if units == 1 {
            return;
        }
        let n = trace.images.len();
        let id = *trace
            .images
            .entry(Image::Whole(t.clone()))
            .or_insert_with(|| {
                trace.graph.resource(
                    format!(
                        "array {n} {}x{}×{} ({} mips) {:?}",
                        t.width(),
                        t.height(),
                        t.depth_or_array_layers(),
                        t.mip_level_count(),
                        t.format()
                    ),
                    Kind::Image {
                        size: [t.width(), t.height()],
                        mips: t.mip_level_count(),
                        layers: t.depth_or_array_layers(),
                        format: t.format(),
                    },
                    true,
                )
            });
        trace
            .ranges
            .insert(view.clone(), (id.at(range, Access::Sample), rows));
    })
}

pub(crate) fn uniform_group(group: &wgpu::BindGroup, inputs: &[wgpu::BindGroupEntry<'_>]) {
    TRACE.with_borrow_mut(|trace| {
        let Some(t) = trace else { return };
        let mut uses = vec![];
        for entry in inputs {
            if let wgpu::BindingResource::Buffer(b) = &entry.resource {
                let end = b
                    .size
                    .map_or_else(|| b.buffer.size(), |s| b.offset.saturating_add(s.get()));
                uses.push(t.buffer_id(b.buffer).at(b.offset..end, Access::Uniform));
            }
        }
        t.groups.insert(group.clone(), uses);
    });
}

pub(crate) fn image_group<'a>(
    group: &wgpu::BindGroup,
    inputs: impl IntoIterator<Item = &'a wgpu::TextureView>,
) {
    sampled_group(group, inputs, [])
}

pub(crate) fn sampled_group<'a>(
    group: &wgpu::BindGroup,
    images: impl IntoIterator<Item = &'a wgpu::TextureView>,
    buffers: impl IntoIterator<Item = (&'a wgpu::Buffer, Access)>,
) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            let mut uses: Vec<_> = images
                .into_iter()
                .flat_map(|v| t.view_uses(v, Access::Sample))
                .collect();
            uses.extend(buffers.into_iter().map(|(b, a)| t.buffer_id(b).all(a)));
            t.groups.insert(group.clone(), uses);
        }
    });
}

pub(crate) fn compute_buffers<'a>(inputs: impl IntoIterator<Item = (&'a wgpu::Buffer, Access)>) {
    compute_ranges(
        inputs
            .into_iter()
            .map(|(b, access)| (b, 0..b.size(), access)),
    )
}

pub(crate) fn compute_ranges<'a>(
    inputs: impl IntoIterator<Item = (&'a wgpu::Buffer, Range<u64>, Access)>,
) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            for (b, range, a) in inputs {
                let u = t.buffer_id(b).at(range, a);
                if !t.pending_buffers.contains(&u) {
                    t.pending_buffers.push(u);
                }
            }
        }
    });
}

pub(crate) fn sample_images<'a>(inputs: impl IntoIterator<Item = &'a wgpu::TextureView>) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            for view in inputs {
                for u in t.view_uses(view, Access::Sample) {
                    if !t.inputs.contains(&u) {
                        t.inputs.push(u);
                    }
                }
            }
        }
    });
}

pub(super) fn storage_result(view: &wgpu::TextureView) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            for u in t.view_uses(view, Access::StorageWrite) {
                if !t.inputs.contains(&u) {
                    t.inputs.push(u);
                }
            }
        }
    });
}

pub(crate) fn raster(desc: &wgpu::RenderPassDescriptor<'_>) -> Option<Recorded> {
    TRACE.with_borrow_mut(|t| {
        let t = t.as_mut()?;
        let mut uses = t.sampled();
        let mut discard = Vec::new();
        let mut resolves = Vec::new();
        for color in desc.color_attachments.iter().flatten() {
            let load = matches!(color.ops.load, wgpu::LoadOp::Load);
            let usage = t.view_use(
                color.view,
                if load {
                    Access::ColorLoad
                } else {
                    Access::Color
                },
            );
            let r = usage.resource;
            uses.push(usage);
            if let Some(dst) = color.resolve_target {
                resolves.push((r, t.image(dst)));
            }
            if color.ops.store == wgpu::StoreOp::Discard {
                discard.push(r);
            }
        }
        if let Some(depth) = &desc.depth_stencil_attachment {
            let load = depth
                .depth_ops
                .as_ref()
                .is_some_and(|o| matches!(o.load, wgpu::LoadOp::Load))
                || depth
                    .stencil_ops
                    .as_ref()
                    .is_some_and(|o| matches!(o.load, wgpu::LoadOp::Load));
            let read_only = depth.depth_ops.is_none() && depth.stencil_ops.is_none();
            let access = if read_only {
                Access::DepthRead
            } else if load {
                Access::DepthLoad
            } else {
                Access::DepthWrite
            };
            let u = t.view_use(depth.view, access);
            let r = u.resource;
            uses.push(u);
            if !read_only
                && depth
                    .depth_ops
                    .as_ref()
                    .is_none_or(|o| o.store == wgpu::StoreOp::Discard)
                && depth
                    .stencil_ops
                    .as_ref()
                    .is_none_or(|o| o.store == wgpu::StoreOp::Discard)
            {
                discard.push(r);
            }
        }
        let id = t.add(desc.label, Pipe::Graphics, uses);
        for (a, b) in resolves {
            if let Err(e) = t.graph.resolve_color(id.task, a, b) {
                t.issues.push(e);
            }
        }
        for r in discard {
            if let Err(e) = t.graph.discard_after(id.task, r) {
                t.issues.push(e);
            }
        }
        Some(id)
    })
}
pub(crate) fn compute(label: Option<&str>) -> Option<Recorded> {
    TRACE.with_borrow_mut(|t| {
        let t = t.as_mut()?;
        let mut uses = t.sampled();
        uses.append(&mut t.pending_buffers);
        Some(t.add(label, Pipe::Compute, uses))
    })
}
impl Recorded {
    pub(crate) fn bind(self, group: &wgpu::BindGroup) {
        TRACE.with_borrow_mut(|t| {
            let Some(t) = t.as_mut().filter(|t| t.id == self.scope) else {
                return;
            };
            if let Some(ids) = t.groups.get(group) {
                let task = &mut t.graph.tasks[self.task];
                for usage in ids {
                    if !task.uses.contains(usage) {
                        task.uses.push(usage.clone());
                    }
                }
            }
        });
    }
    pub(crate) fn buffer(self, b: &wgpu::Buffer, offset: u64, bytes: u64, access: Access) {
        TRACE.with_borrow_mut(|t| {
            let Some(t) = t.as_mut().filter(|t| t.id == self.scope) else {
                return;
            };
            if bytes == 0 {
                return;
            }
            let id = t.buffer_id(b);
            let uses = &mut t.graph.tasks[self.task].uses;
            let range = offset..offset.saturating_add(bytes);
            if uses
                .last()
                .is_none_or(|u| u.resource != id || u.range != range || u.access != access)
            {
                uses.push(id.at(range, access));
            }
        });
    }
}
