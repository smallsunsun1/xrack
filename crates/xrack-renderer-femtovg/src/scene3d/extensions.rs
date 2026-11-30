//! Native GPU extensions attached to a SceneView3D by registry name.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    sync::{Arc, Weak as WeakWake},
};

use xrack_runtime::{ItemKind, Node, RowKey, SceneFeature, scene3d::SceneCamera};

use super::{capture_region::CaptureRegion, effect_history::Owner};
use crate::GpuPaintContext;

/// The current viewport in physical raster pixels, including any AA jitter.
#[derive(Clone, Copy)]
pub struct SceneExtensionFrame<'a> {
    pub viewport_id: Option<&'a str>,
    /// The named color capture, when drawing outside the main viewport.
    pub capture_name: Option<&'a str>,
    pub camera: SceneCamera,
    pub size: [u32; 2],
    /// Scissor X, Y, width, and height in raster pixels.
    pub scissor: [u32; 4],
    pub revision: i64,
    redraw: &'a Cell<bool>,
}

impl SceneExtensionFrame<'_> {
    /// Request another frame for this viewport after the current frame is submitted.
    pub fn request_redraw(&self) {
        self.redraw.set(true);
    }
}

#[derive(Default)]
pub(crate) struct ExtensionRedraws {
    pending: Vec<RedrawView>,
    recording: Vec<RedrawView>,
}

struct RedrawView {
    path: Vec<usize>,
    generation: u64,
    scope: [Option<RowKey>; 2],
    capture: Option<String>,
    node: Node,
}

impl RedrawView {
    fn matches_view(&self, owner: Owner<'_>) -> bool {
        self.path == owner.path
            && self.generation == owner.generation
            && self.scope == owner.scope
            && self.node.element_id() == owner.id
    }

    fn matches(&self, owner: Owner<'_>) -> bool {
        self.matches_view(owner) && self.capture.as_deref() == owner.capture
    }
}

impl ExtensionRedraws {
    pub fn active(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn requested(&self, owner: Owner<'_>) -> bool {
        self.pending.iter().any(|view| view.matches(owner))
    }

    pub fn request(&mut self, owner: Owner<'_>, node: &Node) {
        if !self.recording.iter().any(|view| view.matches(owner)) {
            self.recording.push(RedrawView {
                path: owner.path.to_vec(),
                generation: owner.generation,
                scope: owner.scope,
                capture: owner.capture.map(str::to_owned),
                node: node.clone(),
            });
        }
    }

    pub fn finish_frame(&mut self, submitted: bool) {
        if submitted {
            std::mem::swap(&mut self.pending, &mut self.recording);
        }
        self.recording.clear();
    }

    pub fn affects_layer(&self, node: &Node) -> bool {
        node.contains_scene_feature(SceneFeature::SceneViewport)
            && (node.kind == ItemKind::SceneView3D
                && self.pending.iter().any(|view| {
                    view.node.shares_storage_with(node)
                        || (view.node.element_id() == node.element_id()
                            && view.node.strings("render-extensions")
                                == node.strings("render-extensions"))
                })
                || node.children.iter().any(|child| self.affects_layer(child)))
    }
}

/// Record resource uploads, compute work, or producer passes before viewport color.
pub struct SceneExtensionPrepare<'a> {
    pub frame: SceneExtensionFrame<'a>,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
}

/// Placement of native rendering within the viewport's frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneExtensionStage {
    /// Draw inside the main pass after background composition, before built-in geometry.
    PreColor,
    /// Draw to the resolved color after built-in transparency.
    #[default]
    PostColor,
}

/// The viewport's active opaque pass. Draws may use and write the same depth
/// attachment as the built-in geometry, with the reported sample count.
pub struct SceneExtensionPreColor<'a, 'pass> {
    pub frame: SceneExtensionFrame<'a>,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub pass: &'a mut wgpu::RenderPass<'pass>,
    /// Attachment formats in location order. Screen lighting adds auxiliary targets.
    pub color_formats: &'a [wgpu::TextureFormat],
    pub depth_format: wgpu::TextureFormat,
    pub sample_count: u32,
}

/// The main viewport color target after built-in transparency and before post processing.
/// The target has one sample and holds linear premultiplied color.
pub struct SceneExtensionRender<'a> {
    pub frame: SceneExtensionFrame<'a>,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub color: &'a wgpu::TextureView,
    pub color_format: wgpu::TextureFormat,
    /// The viewport depth in its native sample count, when requested at registration.
    pub depth: Option<SceneExtensionDepth<'a>>,
}

#[derive(Clone, Copy)]
pub struct SceneExtensionDepth<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,
}

impl SceneExtensionRender<'_> {
    /// Load the viewport color and attach its depth read-only when it has one sample.
    /// The scissor is already set to the viewport's active region.
    pub fn begin_color_pass(&mut self) -> wgpu::RenderPass<'_> {
        let mut pass = crate::viewport_gpu_timing::render_pass(
            self.encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 3D render extension"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: self.depth.filter(|depth| depth.sample_count == 1).map(
                    |depth| wgpu::RenderPassDepthStencilAttachment {
                        view: depth.view,
                        depth_ops: None,
                        stencil_ops: None,
                    },
                ),
                ..Default::default()
            },
        );
        let [x, y, width, height] = self.frame.scissor;
        pass.set_scissor_rect(x, y, width, height);
        pass.untracked()
    }
}

/// Native GPU work for a viewport. A clean retained viewport skips both phases.
pub trait SceneRenderExtension: 'static {
    /// Select the stage at registration.
    fn stage(&self) -> SceneExtensionStage {
        SceneExtensionStage::PostColor
    }

    /// Request sampleable depth for a post-color extension.
    fn needs_depth(&self) -> bool {
        false
    }

    fn prepare(&self, _context: SceneExtensionPrepare<'_>) -> Result<(), String> {
        Ok(())
    }

    fn render_pre_color(&self, _context: SceneExtensionPreColor<'_, '_>) -> Result<(), String> {
        Ok(())
    }

    fn render(&self, _context: SceneExtensionRender<'_>) -> Result<(), String> {
        Ok(())
    }
}

struct Entry {
    name: String,
    stage: SceneExtensionStage,
    needs_depth: bool,
    revision: Cell<u64>,
    extension: Box<dyn SceneRenderExtension>,
}

thread_local! {
    static EXTENSIONS: RefCell<BTreeMap<String, Weak<Entry>>> = const { RefCell::new(BTreeMap::new()) };
    static REVISION: Cell<u64> = const { Cell::new(0) };
    static QUEUED_WAKE: RefCell<WeakWake<()>> = const { RefCell::new(WeakWake::new()) };
}

fn next_revision() -> u64 {
    REVISION.with(|revision| {
        let next = revision.get().wrapping_add(1).max(1);
        revision.set(next);
        next
    })
}

fn wake_host() {
    if !xrack_runtime::event_loop_is_current_thread() {
        return;
    }
    let token = QUEUED_WAKE.try_with(|queued| {
        let mut queued = queued.borrow_mut();
        if queued.strong_count() != 0 {
            return None;
        }
        let token = Arc::new(());
        *queued = Arc::downgrade(&token);
        Some(token)
    });
    if let Ok(Some(token)) = token {
        // The wake stays coalesced until the callback runs or the host drops it.
        let _ = xrack_runtime::invoke_from_event_loop(move || drop(token));
    }
}

/// Keep this handle alive on the UI thread while the extension is registered.
#[must_use]
pub struct SceneExtensionRegistration(Rc<Entry>);

impl SceneExtensionRegistration {
    /// Mark the extension's GPU output dirty and wake the running UI host.
    /// A manually driven renderer sees the new revision on its next draw.
    pub fn invalidate(&self) {
        self.0.revision.set(next_revision());
        wake_host();
    }
}

impl Drop for SceneExtensionRegistration {
    fn drop(&mut self) {
        let removed = EXTENSIONS.try_with(|extensions| {
            let mut extensions = extensions.borrow_mut();
            if extensions
                .get(&self.0.name)
                .is_some_and(|entry| entry.as_ptr() == Rc::as_ptr(&self.0))
            {
                extensions.remove(&self.0.name);
                let _ = REVISION.try_with(|revision| {
                    revision.set(revision.get().wrapping_add(1).max(1));
                });
                true
            } else {
                false
            }
        });
        if matches!(removed, Ok(true)) {
            wake_host();
        }
    }
}

/// Register GPU work that an AOT or interpreted SceneView3D can select by name.
pub fn register_scene_extension(
    name: impl Into<String>,
    extension: impl SceneRenderExtension,
) -> Result<SceneExtensionRegistration, String> {
    let name = name.into();
    if name.trim().is_empty() {
        return Err("a scene render extension needs a name".into());
    }
    let stage = extension.stage();
    let needs_depth = stage == SceneExtensionStage::PostColor && extension.needs_depth();
    let registration = EXTENSIONS.with(|extensions| {
        let mut entries = extensions.borrow_mut();
        if entries.get(&name).and_then(Weak::upgrade).is_some() {
            return Err(format!(
                "scene render extension {name:?} is already registered"
            ));
        }
        let entry = Rc::new(Entry {
            name: name.clone(),
            stage,
            needs_depth,
            revision: Cell::new(next_revision()),
            extension: Box::new(extension),
        });
        entries.insert(name, Rc::downgrade(&entry));
        Ok(SceneExtensionRegistration(entry))
    })?;
    wake_host();
    Ok(registration)
}

/// An exact key for the registrations selected by a viewport, in declaration order.
#[derive(Default, PartialEq)]
pub(crate) struct ExtensionVersions {
    inline: [u64; 4],
    rest: Box<[u64]>,
}

impl ExtensionVersions {
    fn new(mut versions: impl Iterator<Item = u64>) -> Self {
        Self {
            inline: std::array::from_fn(|_| versions.next().unwrap_or(0)),
            rest: versions.collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.inline[0] == 0
    }
}

pub(crate) struct RegistrySnapshot {
    revision: u64,
    versions: BTreeMap<String, u64>,
}

impl RegistrySnapshot {
    pub fn current() -> Self {
        Self {
            revision: REVISION.with(Cell::get),
            versions: EXTENSIONS.with(|extensions| {
                extensions
                    .borrow()
                    .iter()
                    .filter_map(|(name, entry)| {
                        Some((name.clone(), entry.upgrade()?.revision.get()))
                    })
                    .collect()
            }),
        }
    }

    pub fn is_current(&self) -> bool {
        self.revision == REVISION.with(Cell::get)
    }

    pub fn changed_names<'a>(&'a self, current: &'a Self) -> BTreeSet<&'a str> {
        self.versions
            .keys()
            .chain(current.versions.keys())
            .filter(|&name| self.versions.get(name) != current.versions.get(name))
            .map(String::as_str)
            .collect()
    }

    pub fn selected<'a>(&self, names: impl Iterator<Item = &'a str>) -> ExtensionVersions {
        ExtensionVersions::new(names.filter_map(|name| self.versions.get(name).copied()))
    }
}

pub(crate) fn uses_changed_extension(node: &Node, changes: &BTreeSet<&str>) -> bool {
    let uses = |names: &[String]| names.iter().any(|name| changes.contains(name.as_str()));
    node.contains_scene_feature(SceneFeature::SceneViewport)
        && (node.kind == ItemKind::SceneView3D
            && (!node.scene_internal_passes_disabled() && uses(node.strings("render-extensions"))
                || matches!(node.properties.get("scene-captures"), Some(xrack_runtime::Value::SceneCaptures(captures))
                    if captures.values().any(|capture| uses(&capture.render_extensions))))
            || node
                .children
                .iter()
                .any(|child| uses_changed_extension(child, changes)))
}

#[derive(Default)]
pub(super) struct ViewExtensions(Vec<Rc<Entry>>);

impl ViewExtensions {
    pub(super) fn for_names(names: &[String]) -> Self {
        if names.is_empty() {
            return Self::default();
        }
        EXTENSIONS.with(|extensions| {
            let extensions = extensions.borrow();
            let mut entries = Vec::new();
            for name in names {
                if let Some(entry) = extensions.get(name).and_then(Weak::upgrade)
                    && !entries.iter().any(|previous| Rc::ptr_eq(&entry, previous))
                {
                    entries.push(entry);
                }
            }
            Self(entries)
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn versions(&self) -> ExtensionVersions {
        ExtensionVersions::new(self.0.iter().map(|entry| entry.revision.get()))
    }

    pub(super) fn needs_depth(&self) -> bool {
        self.0.iter().any(|entry| entry.needs_depth)
    }

    pub(super) fn begin<'a>(
        &self,
        (viewport_id, capture_name, revision): (Option<&'a str>, Option<&'a str>, i64),
        (camera, size, region): (SceneCamera, [u32; 2], CaptureRegion),
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        redraw: &'a Cell<bool>,
    ) -> Option<PreparedExtensions<'a>> {
        if self.is_empty() {
            return None;
        }
        let frame = SceneExtensionFrame {
            viewport_id,
            capture_name,
            camera,
            size,
            scissor: region.pixels(size)?,
            revision,
            redraw,
        };
        crate::viewport_gpu_timing::mark_untracked_commands();
        let ready = self.0.iter().filter_map(|entry| {
            let already_requested = redraw.get();
            let result = entry.extension.prepare(SceneExtensionPrepare {
                frame, device: ctx.device, queue, encoder: &mut *ctx.encoder,
            });
            match result {
                Ok(()) => Some(entry.clone()),
                Err(error) => {
                    redraw.set(already_requested);
                    tracing::warn!(extension = %entry.name, %error, "XRack scene render extension prepare failed");
                    None
                }
            }
        }).collect();
        Some(PreparedExtensions { frame, ready })
    }
}

pub(super) struct PreparedExtensions<'a> {
    frame: SceneExtensionFrame<'a>,
    ready: Vec<Rc<Entry>>,
}

impl PreparedExtensions<'_> {
    pub(super) fn has_pre_color(&self) -> bool {
        self.ready
            .iter()
            .any(|entry| entry.stage == SceneExtensionStage::PreColor)
    }

    pub(super) fn render_pre_color(
        &self,
        pass: &mut crate::viewport_gpu_timing::RecordedRenderPass<'_>,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        color_formats: &[wgpu::TextureFormat],
        (depth_format, sample_count): (wgpu::TextureFormat, u32),
    ) {
        let [width, height] = self.frame.size;
        let [x, y, clipped_width, clipped_height] = self.frame.scissor;
        let reset_raster = |pass: &mut crate::viewport_gpu_timing::RecordedRenderPass<'_>| {
            pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, clipped_width, clipped_height);
            pass.set_blend_constant(wgpu::Color::TRANSPARENT);
        };
        for entry in self
            .ready
            .iter()
            .filter(|entry| entry.stage == SceneExtensionStage::PreColor)
        {
            reset_raster(pass);
            let already_requested = self.frame.redraw.get();
            let result = entry.extension.render_pre_color(SceneExtensionPreColor {
                frame: self.frame,
                device,
                queue,
                pass: pass.untracked_mut(),
                color_formats,
                depth_format,
                sample_count,
            });
            if let Err(error) = result {
                self.frame.redraw.set(already_requested);
                tracing::warn!(extension = %entry.name, %error, "XRack pre-color extension recording failed");
            }
        }
        reset_raster(pass);
    }

    pub(super) fn render(
        self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        (color, color_format): (&wgpu::TextureView, wgpu::TextureFormat),
        depth: &wgpu::TextureView,
    ) {
        for entry in self
            .ready
            .into_iter()
            .filter(|entry| entry.stage == SceneExtensionStage::PostColor)
        {
            let already_requested = self.frame.redraw.get();
            let result = entry.extension.render(SceneExtensionRender {
                frame: self.frame,
                device: ctx.device,
                queue,
                encoder: &mut *ctx.encoder,
                color,
                color_format,
                depth: entry.needs_depth.then(|| SceneExtensionDepth {
                    view: depth,
                    format: depth.texture().format(),
                    sample_count: depth.texture().sample_count(),
                }),
            });
            if let Err(error) = result {
                self.frame.redraw.set(already_requested);
                tracing::warn!(extension = %entry.name, %error, "XRack scene render extension recording failed");
            }
        }
    }
}
