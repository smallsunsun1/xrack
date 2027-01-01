//! Native GPU extensions attached to a SceneView3D by registry name.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    sync::{Arc, Weak as WeakWake},
};

use xrack_runtime::{
    CAPTURE_TEXTURE_PREFIX, ItemKind, Node, RowKey, SceneFeature,
    scene_effect::{CaptureDepthCompare, CaptureModels, CapturePipelineState, CaptureRead},
    scene3d::{SceneCamera, SceneGeometry, SceneModel, SceneVisibility},
};

pub use xrack_runtime::scene_effect::CaptureAttachment as SceneExtensionAttachment;
pub use xrack_runtime::scene3d::CaptureMaterial as SceneExtensionMaterial;

use super::{
    capture_region::CaptureRegion,
    color_capture::{CaptureViews, CapturedTexture, capture_view},
    composite_input::CompositeInput,
    effect_history::Owner,
    item_textures::is_published_attachment,
};
use crate::{GpuPaintContext, RenderFeature};

/// One read-only attachment required by a native extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneExtensionCaptureInput {
    /// A local capture name or a window-local `capture:viewport/name/attachment` reference.
    pub name: &'static str,
    pub attachment: SceneExtensionAttachment,
}

/// A named GPU result produced before the current extension runs.
#[derive(Clone, Copy)]
pub struct SceneExtensionCapture<'a> {
    pub view: &'a wgpu::TextureView,
    /// Changes when the capture gets a different backing texture.
    pub allocation: u64,
    /// Changes when the producer updates the attachment's contents.
    pub revision: u64,
    /// Rows of the producing camera's inverse view-projection matrix.
    pub inverse_view_projection: Option<[[f32; 4]; 4]>,
}

/// The current viewport in physical raster pixels, including any AA jitter.
#[derive(Clone, Copy)]
pub struct SceneExtensionFrame<'a> {
    pub viewport_id: Option<&'a str>,
    /// The named capture, when drawing outside the main viewport.
    pub capture_name: Option<&'a str>,
    pub camera: SceneCamera,
    pub size: [u32; 2],
    /// Scissor X, Y, width, and height in raster pixels.
    pub scissor: [u32; 4],
    pub revision: i64,
    /// The source scene shared by spatial queries and this viewport.
    pub model: Option<&'a SceneModel>,
    redraw: &'a Cell<bool>,
    inputs: &'a [RegisteredCaptureInput],
    captures: Option<&'a CaptureViews>,
}

impl SceneExtensionFrame<'_> {
    /// Request another frame for this viewport after the current frame is submitted.
    pub fn request_redraw(&self) {
        self.redraw.set(true);
    }

    /// Read a declared attachment for this recording. Missing captures and
    /// feedback edges are unavailable. The texture belongs to the renderer.
    pub fn capture(&self, input: SceneExtensionCaptureInput) -> Option<SceneExtensionCapture<'_>> {
        let capture = self.capture_texture(input)?;
        Some(SceneExtensionCapture {
            view: &capture.view,
            allocation: capture.allocation,
            revision: capture.revision,
            inverse_view_projection: capture
                .projection
                .as_ref()
                .map(|projection| projection.rows),
        })
    }

    fn capture_texture(&self, input: SceneExtensionCaptureInput) -> Option<&CapturedTexture> {
        let (_, read) = self
            .inputs
            .iter()
            .find(|(declared, _)| *declared == input)?;
        self.captures?.get(read)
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
    pub(crate) single_sample: bool,
    pub(crate) native_shadows: bool,
    pub(crate) voxel_gi: bool,
    pub(crate) world_alpha: &'a mut bool,
    pub(crate) allow_world_alpha: bool,
    pub(crate) world_regions: &'a mut Vec<crate::rdg::RecordedRegion>,
    pub(crate) world_lighting: &'a mut Vec<super::world::Participant>,
    pub(crate) world_depth: &'a mut Vec<super::world::DepthBatch>,
    pub(crate) world_casters: &'a mut Vec<super::world::ShadowBatch>,
    pub(crate) world_textures: &'a super::world::budget::Pool,
    pub(crate) targets: &'a mut crate::transient_textures::TransientTextures,
    stable_camera: SceneCamera,
    capture_models: bool,
    capture_mrt: bool,
    takeovers: &'a mut Vec<ModelTakeover>,
    mesh_draws: &'a mut Vec<RequestedMeshDraw>,
}

struct CaptureReplacement {
    color: wgpu::TextureView,
    depth: Option<wgpu::TextureView>,
}

struct ModelTakeover {
    models: CaptureModels,
    replacement: Option<CaptureReplacement>,
}

struct RequestedMeshDraw {
    models: CaptureModels,
    state: CapturePipelineState,
    material: Option<Arc<SceneExtensionMaterial>>,
}

pub(super) struct ExtensionMeshDraw {
    pub visibility: Arc<SceneVisibility>,
    pub state: CapturePipelineState,
    pub material: Option<Arc<SceneExtensionMaterial>>,
}

impl SceneExtensionPrepare<'_> {
    /// Reserve the given model IDs or stable node references for your own drawing.
    /// Successful preparation removes them from the built-in viewport passes.
    /// With `recursive`, the models' descendants are included.
    pub fn take_models(&mut self, names: Vec<String>, recursive: bool) -> Result<(), String> {
        self.request_takeover(names, recursive, None)
    }

    /// Draw the selected opaque and alpha-masked meshes in the current pass
    /// using the existing geometry, material, instance and pose data.
    /// The pass uses its own camera, raster mode and depth attachment.
    /// Pair this with `take_models` when the extension owns the replacement.
    pub fn draw_opaque_models(
        &mut self,
        names: Vec<String>,
        recursive: bool,
        state: CapturePipelineState,
    ) -> Result<(), String> {
        self.request_mesh_draw(names, recursive, state, None)
    }

    /// Draw opaque and cutout parts with a replacement material and their
    /// prepared mesh streams. Shader capture textures use declared inputs.
    pub fn draw_opaque_models_with_material(
        &mut self,
        names: Vec<String>,
        recursive: bool,
        state: CapturePipelineState,
        material: Arc<SceneExtensionMaterial>,
    ) -> Result<(), String> {
        let style = material.material();
        if style.is_blended() || style.transmission_blur().is_some() {
            return Err(
                "scene extension mesh drawing requires an opaque or cutout material".into(),
            );
        }
        if let Some(shader) = &style.shader {
            if shader.vertex_program().is_some() {
                return Err("scene extension replacement uses the prepared vertex path".into());
            }
            for read in shader.capture_sources(xrack_runtime::material_shader::MAX_TEXTURES) {
                let available = self
                    .frame
                    .captures
                    .and_then(|captures| capture_view(captures, read));
                if !available.is_some_and(|(_, attachment)| {
                    self.frame
                        .inputs
                        .iter()
                        .any(|(_, input)| input.name == read.name && input.attachment == attachment)
                }) {
                    return Err(format!(
                        "scene extension replacement capture {:?} is unavailable",
                        read.name
                    ));
                }
            }
        }
        self.request_mesh_draw(names, recursive, state, Some(material))
    }

    fn request_mesh_draw(
        &mut self,
        names: Vec<String>,
        recursive: bool,
        mut state: CapturePipelineState,
        material: Option<Arc<SceneExtensionMaterial>>,
    ) -> Result<(), String> {
        if self.frame.capture_name.is_some() && !self.capture_models {
            return Err("scene extension must enable draws_capture_models for a capture".into());
        }
        if state.stencil.is_some() || state.wireframe {
            return Err("scene extension mesh drawing uses the pass depth and raster mode".into());
        }
        if self.frame.capture_name.is_some()
            && self.capture_mrt
            && (state.depth_write == Some(false)
                || state.depth_write.is_none()
                    && material
                        .as_ref()
                        .is_some_and(|style| style.material().depth_coverage().is_none()))
        {
            return Err("scene extension MRT draws must write depth".into());
        }
        // The requested mesh may have been removed from the engine prepass.
        // Keep each material's depth-write policy and run a regular depth test.
        state.depth_compare.get_or_insert(CaptureDepthCompare::Less);
        if !names.is_empty() {
            self.mesh_draws.push(RequestedMeshDraw {
                models: CaptureModels::new(names, Vec::new(), recursive, 1.0),
                state,
                material,
            });
        }
        Ok(())
    }

    /// Replace the selected models with an already declared color capture.
    /// An optional depth attachment must use the viewport projection.
    /// The renderer composites the captures before the main geometry pass.
    pub fn replace_models_with_capture(
        &mut self,
        names: Vec<String>,
        recursive: bool,
        color: SceneExtensionCaptureInput,
        depth: Option<SceneExtensionCaptureInput>,
    ) -> Result<(), String> {
        if self.frame.capture_name.is_some() {
            return Err("scene extension texture replacement requires the main viewport".into());
        }
        let color = self
            .frame
            .capture_texture(color)
            .filter(|_| color.attachment == SceneExtensionAttachment::Color)
            .ok_or("scene extension replacement needs an available color capture")?;
        let depth = depth
            .map(|input| {
                let depth = self
                    .frame
                    .capture_texture(input)
                    .filter(|_| input.attachment == SceneExtensionAttachment::Depth)
                    .ok_or("scene extension replacement needs an available depth capture")?;
                if !depth.has_projection(self.stable_camera) {
                    return Err(
                        "scene extension replacement depth uses a different camera projection",
                    );
                }
                Ok(depth.view.clone())
            })
            .transpose()?;
        let replacement = CaptureReplacement {
            color: color.view.clone(),
            depth,
        };
        self.request_takeover(names, recursive, Some(replacement))
    }

    fn request_takeover(
        &mut self,
        names: Vec<String>,
        recursive: bool,
        replacement: Option<CaptureReplacement>,
    ) -> Result<(), String> {
        if self.frame.capture_name.is_some() && !self.capture_models {
            return Err("scene extension must enable draws_capture_models for a capture".into());
        }
        if !names.is_empty() {
            self.takeovers.push(ModelTakeover {
                models: CaptureModels::new(Vec::new(), names, recursive, 1.0),
                replacement,
            });
        }
        Ok(())
    }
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

    /// Plan named color and geometry attachments for renderer-managed model
    /// draws requested in `prepare`. Read once at registration.
    fn draws_capture_models(&self) -> bool {
        false
    }

    /// Allow one preparation for the color and geometry outputs of a named
    /// model capture. Named captures use only `prepare` for this extension;
    /// model draws must write depth and must not depend on the active outputs.
    /// When attachments are split, preparation may still run for each pass.
    fn supports_capture_mrt(&self) -> bool {
        false
    }

    /// Declare the named results required during preparation or rendering.
    /// Read once when the extension is registered.
    fn capture_inputs(&self) -> &'static [SceneExtensionCaptureInput] {
        &[]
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

/// Only built-in worlds can encode into the tracked pre-color stream.
/// A user callback receives an immediate pass under its original contract.
pub(super) struct WorldColor<'a, 'pass> {
    pub frame: SceneExtensionFrame<'a>,
    pub device: &'a wgpu::Device,
    pub pass: &'a mut crate::viewport_gpu_timing::RecordedRenderPass<'pass>,
    pub color_formats: &'a [wgpu::TextureFormat],
    pub depth_format: wgpu::TextureFormat,
    pub sample_count: u32,
}

enum Implementation {
    Native(Box<dyn SceneRenderExtension>),
    World(super::world::Extension),
    Feature(RenderFeature),
}

impl Implementation {
    fn native(&self) -> Option<&dyn SceneRenderExtension> {
        match self {
            Self::Native(n) => Some(n.as_ref()),
            Self::World(w) => Some(w),
            Self::Feature(_) => None,
        }
    }
    fn pre_color(&self, ctx: WorldColor<'_, '_>, queue: &wgpu::Queue) -> Result<(), String> {
        match self {
            Self::World(w) => w.record_color(ctx),
            Self::Native(n) => n.render_pre_color(SceneExtensionPreColor {
                frame: ctx.frame,
                device: ctx.device,
                queue,
                pass: ctx.pass.untracked_mut(),
                color_formats: ctx.color_formats,
                depth_format: ctx.depth_format,
                sample_count: ctx.sample_count,
            }),
            Self::Feature(_) => Ok(()),
        }
    }
}

struct Entry {
    name: String,
    stage: SceneExtensionStage,
    needs_depth: bool,
    capture_models: bool,
    capture_mrt: bool,
    capture_inputs: Box<[RegisteredCaptureInput]>,
    revision: Cell<u64>,
    implementation: Implementation,
}

type RegisteredCaptureInput = (SceneExtensionCaptureInput, CaptureRead);

thread_local! {
    static EXTENSIONS: RefCell<BTreeMap<String, Weak<Entry>>> = const { RefCell::new(BTreeMap::new()) };
    static REVISION: Cell<u64> = const { Cell::new(0) };
    static CAPTURE_INPUT_REVISION: Cell<u64> = const { Cell::new(0) };
    static CAPTURE_INPUT_USERS: Cell<usize> = const { Cell::new(0) };
    static QUEUED_WAKE: RefCell<WeakWake<()>> = const { RefCell::new(WeakWake::new()) };
}

pub(super) fn capture_input_revision() -> u64 {
    CAPTURE_INPUT_REVISION.with(Cell::get)
}

pub(crate) fn has_capture_inputs() -> bool {
    CAPTURE_INPUT_USERS.with(|users| users.get() > 0)
}

fn change_capture_inputs(registered: bool) {
    let _ =
        CAPTURE_INPUT_REVISION.try_with(|revision| revision.set(revision.get().wrapping_add(1)));
    let _ = CAPTURE_INPUT_USERS.try_with(|users| {
        users.set(if registered {
            users.get() + 1
        } else {
            users.get() - 1
        });
    });
}

pub(super) fn visit_capture_inputs(
    names: &[String],
    mut visit: impl FnMut(SceneExtensionCaptureInput, &CaptureRead),
) {
    if names.is_empty() {
        return;
    }
    EXTENSIONS.with(|extensions| {
        let extensions = extensions.borrow();
        for name in names {
            if let Some(entry) = extensions.get(name).and_then(Weak::upgrade) {
                for (input, read) in &entry.capture_inputs {
                    visit(*input, read);
                }
            }
        }
    });
}

pub(super) struct CaptureExtensions {
    pub color: Arc<[String]>,
    pub geometry: Arc<[String]>,
    pub model_mrt: bool,
}

pub(super) fn capture_extensions(names: &[String]) -> Option<CaptureExtensions> {
    EXTENSIONS.with(|extensions| {
        let extensions = extensions.borrow();
        let mut color = Vec::new();
        let mut geometry = Vec::new();
        let mut model_mrt = true;
        for name in names {
            if let Some(entry) = extensions.get(name).and_then(Weak::upgrade)
                && entry.implementation.native().is_some()
            {
                color.push(name.clone());
                if entry.capture_models {
                    geometry.push(name.clone());
                }
                model_mrt &= entry.capture_mrt;
            }
        }
        (!color.is_empty()).then(|| CaptureExtensions {
            color: color.into(),
            geometry: geometry.into(),
            model_mrt,
        })
    })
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
    fn retire_plans(&self) {
        if matches!(&self.0.implementation, Implementation::Feature(f) if f.image_chain().is_some())
        {
            crate::render_feature::retire_image_plans(self.0.revision.get());
        }
    }
    pub fn name(&self) -> &str {
        &self.0.name
    }
    /// Mark the extension's GPU output dirty and wake the running UI host.
    /// A manually driven renderer sees the new revision on its next draw.
    pub fn invalidate(&self) {
        self.retire_plans();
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
            self.retire_plans();
            if self.0.capture_models || !self.0.capture_inputs.is_empty() {
                change_capture_inputs(false);
            }
            wake_host();
        }
    }
}

/// Register GPU work that an AOT or interpreted SceneView3D can select by name.
pub fn register_scene_extension(
    name: impl Into<String>,
    extension: impl SceneRenderExtension,
) -> Result<SceneExtensionRegistration, String> {
    register(name.into(), Implementation::Native(Box::new(extension)))
}

/// Register a primary-view feature on the UI thread. Select it by name in
/// `SceneView3D.render-extensions`. Native groups configure the view before
/// planning. Image graphs run after native callbacks and before authored
/// scene effects. Keep the handle alive while the feature is selected.
pub fn register_render_feature(
    name: impl Into<String>,
    feature: RenderFeature,
) -> Result<SceneExtensionRegistration, String> {
    register(name.into(), Implementation::Feature(feature))
}

/// Only our built-in batch producer has known pre-color dependencies.
/// Names are user data and never grant this scheduling contract.
pub(super) fn register_world(
    name: &str,
    extension: super::world::Extension,
) -> Result<SceneExtensionRegistration, String> {
    register(name.to_owned(), Implementation::World(extension))
}

fn register(
    name: String,
    implementation: Implementation,
) -> Result<SceneExtensionRegistration, String> {
    if name.trim().is_empty() {
        return Err("a scene render extension needs a name".into());
    }
    let native = implementation.native();
    let stage = native
        .map(|extension| extension.stage())
        .unwrap_or_default();
    let needs_depth =
        stage == SceneExtensionStage::PostColor && native.is_some_and(|e| e.needs_depth());
    let capture_models = native.is_some_and(|e| e.draws_capture_models());
    let capture_mrt = capture_models && native.is_some_and(|e| e.supports_capture_mrt());
    let capture_inputs = native
        .map_or(&[][..], |e| e.capture_inputs())
        .iter()
        .map(|&input| {
            if input.name.trim().is_empty()
                || input.attachment == SceneExtensionAttachment::Stencil
                || (input.name.starts_with(CAPTURE_TEXTURE_PREFIX)
                    && !is_published_attachment(input.name, input.attachment))
            {
                return Err(format!(
                    "invalid scene render extension input {:?} ({:?})",
                    input.name, input.attachment,
                ));
            }
            Ok((
                input,
                CaptureRead {
                    name: Arc::from(input.name),
                    attachment: input.attachment,
                },
            ))
        })
        .collect::<Result<Box<[_]>, _>>()?;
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
            capture_models,
            capture_mrt,
            capture_inputs,
            revision: Cell::new(next_revision()),
            implementation,
        });
        entries.insert(name, Rc::downgrade(&entry));
        Ok(SceneExtensionRegistration(entry))
    })?;
    if registration.0.capture_models || !registration.0.capture_inputs.is_empty() {
        change_capture_inputs(true);
    }
    wake_host();
    Ok(registration)
}

/// An exact key for the registrations selected by a viewport, in declaration order.
#[derive(Default, PartialEq)]
pub(crate) struct ExtensionVersions {
    inline: [u64; 4],
    rest: Box<[u64]>,
    opaque: bool,
}

impl ExtensionVersions {
    fn new(mut versions: impl Iterator<Item = u64>) -> Self {
        Self {
            inline: std::array::from_fn(|_| versions.next().unwrap_or(0)),
            rest: versions.collect(),
            opaque: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.inline[0] == 0
    }

    pub fn permits_motion_cache(&self) -> bool {
        !self.opaque
    }
}

pub(crate) struct RegistrySnapshot {
    revision: u64,
    versions: BTreeMap<String, (u64, Option<RenderFeature>)>,
}

/// Only built-in groups preserve the renderer's opaque-background contract.
/// Arbitrary callbacks, missing registrations and WGSL can replace alpha.
pub(super) fn preserves_background(names: &[String]) -> bool {
    names.is_empty()
        || EXTENSIONS.with_borrow(|registry| {
            names.iter().all(|name| {
                registry.get(name).and_then(Weak::upgrade).is_some_and(|entry| {
            matches!(&entry.implementation, Implementation::Feature(f) if f.image_chain().is_none())
        })
            })
        })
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
                        let entry = entry.upgrade()?;
                        let feature = match &entry.implementation {
                            Implementation::Feature(f) => Some(f.clone()),
                            Implementation::Native(_) | Implementation::World(_) => None,
                        };
                        Some((name.clone(), (entry.revision.get(), feature)))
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
            .filter(|&name| {
                self.versions.get(name).map(|v| v.0) != current.versions.get(name).map(|v| v.0)
            })
            .map(String::as_str)
            .collect()
    }

    /// A managed world is dynamic, but its final display transform has
    /// immutable inputs once recording finishes. Never reuse its pixels.
    pub(crate) fn deferred_display(&self, names: &[String]) -> bool {
        self.cacheable(names)
            || self.is_current()
                && EXTENSIONS.with_borrow(|registry| {
                    names.iter().all(|name| {
                        self.versions.get(name).is_some_and(|(_, feature)| {
                            feature.as_ref().is_some_and(RenderFeature::cacheable)
                        }) || registry
                            .get(name)
                            .and_then(Weak::upgrade)
                            .is_some_and(|e| matches!(&e.implementation, Implementation::World(_)))
                    })
                })
    }

    pub(crate) fn cacheable(&self, names: &[String]) -> bool {
        names.iter().all(|name| {
            self.versions
                .get(name)
                .and_then(|v| v.1.as_ref())
                .is_some_and(RenderFeature::cacheable)
        })
    }

    pub(crate) fn ambient_occlusion(&self, node: &Node) -> bool {
        let names = node.strings("render-extensions");
        let mut enabled = node.boolean("ambient-occlusion", false);
        if !node.scene_internal_passes_disabled() {
            for (i, name) in names.iter().enumerate() {
                if !names[..i].contains(name)
                    && let Some(v) = self
                        .versions
                        .get(name)
                        .and_then(|v| v.1.as_ref())
                        .and_then(RenderFeature::ao_request)
                {
                    enabled = v;
                }
            }
        }
        enabled
    }

    pub fn selected<'a>(&self, names: impl Iterator<Item = &'a str>) -> ExtensionVersions {
        let mut opaque = false;
        let mut versions = ExtensionVersions::new(names.filter_map(|name| {
            let entry = self.versions.get(name);
            opaque |= !entry
                .and_then(|v| v.1.as_ref())
                .is_some_and(RenderFeature::cacheable);
            entry.map(|v| v.0)
        }));
        versions.opaque = opaque;
        versions
    }
}

pub(crate) fn uses_changed_extension(node: &Node, changes: &BTreeSet<&str>) -> bool {
    let uses = |names: &[String]| names.iter().any(|name| changes.contains(name.as_str()));
    node.contains_scene_feature(SceneFeature::SceneViewport)
        && (node.kind == ItemKind::SceneView3D
            && (!node.scene_internal_passes_disabled() && uses(node.strings("render-extensions"))
                || matches!(node.properties.get("scene-captures"), Some(xrack_runtime::PropertyRef::SceneCaptures(captures))
                    if captures.values().any(|capture| uses(&capture.render_extensions))))
            || node
                .children
                .iter()
                .any(|child| uses_changed_extension(child, changes)))
}

#[derive(Default)]
pub(super) struct ViewExtensions {
    native: Vec<Rc<Entry>>,
    pub features: Vec<crate::render_feature::ImageBatch>,
    pub groups: crate::render_feature::NativeGroups,
}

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
            // Only opaque callbacks can take over models. Native groups and
            // image graphs retain the ordinary visibility and cache checks.
            let mut images = Vec::new();
            let mut groups = crate::render_feature::NativeGroups::default();
            for entry in &entries {
                if let Implementation::Feature(feature) = &entry.implementation {
                    if feature.image_chain().is_some() {
                        images.push((entry.name.as_str(), entry.revision.get(), feature));
                    } else {
                        groups.select(feature);
                    }
                }
            }
            let features = crate::render_feature::image_batches(&images);
            entries.retain(|entry| entry.implementation.native().is_some());
            Self {
                native: entries,
                features,
                groups,
            }
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.native.is_empty()
    }

    pub(super) fn versions(&self) -> ExtensionVersions {
        ExtensionVersions::new(self.native.iter().map(|entry| entry.revision.get()))
    }
    pub(super) fn has_world(&self) -> bool {
        self.native
            .iter()
            .any(|entry| matches!(&entry.implementation, Implementation::World(_)))
    }

    pub(super) fn needs_depth(&self, named: bool) -> bool {
        self.native
            .iter()
            .any(|entry| entry.needs_depth && (!named || !entry.capture_mrt))
    }

    pub(super) fn capture_reads(&self) -> impl Iterator<Item = &CaptureRead> {
        self.native
            .iter()
            .flat_map(|entry| entry.capture_inputs.iter().map(|(_, read)| read))
    }

    pub(super) fn begin<'a>(
        &self,
        (viewport_id, capture_name, revision): (Option<&'a str>, Option<&'a str>, i64),
        (camera, stable_camera, size, region): (SceneCamera, SceneCamera, [u32; 2], CaptureRegion),
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        (
            redraw,
            captures,
            model,
            targets,
            world_textures,
            single_sample,
            native_shadows,
            allow_world_alpha,
        ): (
            &'a Cell<bool>,
            Option<&'a CaptureViews>,
            Option<&'a SceneModel>,
            &mut crate::transient_textures::TransientTextures,
            &super::world::budget::Pool,
            bool,
            bool,
            bool,
        ),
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
            model,
            redraw,
            inputs: &[],
            captures,
        };
        crate::viewport_gpu_timing::mark_untracked_commands();
        let mut takeovers = Vec::new();
        let mut mesh_draws = Vec::new();
        let mut world_casters = Vec::new();
        let mut world_depth = Vec::new();
        let mut world_lighting = Vec::new();
        let mut world_regions = Vec::new();
        let mut alpha = Vec::new();
        let mut ready = Vec::with_capacity(self.native.len());
        for entry in &self.native {
            let Some(extension) = entry.implementation.native() else {
                continue;
            };
            let already_requested = redraw.get();
            let pending = world_lighting.len();
            let prepared = world_regions.len();
            let depth_start = world_depth.len();
            let caster_start = world_casters.len();
            let mut world_alpha = false;
            let mut requests = Vec::new();
            let mut draws = Vec::new();
            let result = extension.prepare(SceneExtensionPrepare {
                frame: SceneExtensionFrame {
                    inputs: &entry.capture_inputs,
                    ..frame
                },
                device: ctx.device,
                queue,
                encoder: &mut *ctx.encoder,
                world_alpha: &mut world_alpha,
                allow_world_alpha,
                targets: &mut *targets,
                world_textures,
                single_sample,
                native_shadows,
                voxel_gi: self.groups.voxel_gi.unwrap_or(true),
                stable_camera,
                capture_models: entry.capture_models,
                capture_mrt: entry.capture_mrt,
                takeovers: &mut requests,
                mesh_draws: &mut draws,
                world_lighting: &mut world_lighting,
                world_regions: &mut world_regions,
                world_casters: &mut world_casters,
                world_depth: &mut world_depth,
            });
            match result {
                Ok(()) => {
                    takeovers.extend(requests);
                    mesh_draws.extend(draws);
                    if world_alpha {
                        alpha.push(entry.clone());
                    } else {
                        ready.push(entry.clone());
                    }
                }
                Err(error) => {
                    world_lighting.truncate(pending);
                    crate::rdg::event(
                        || serde_json::json!({"type":"feature_error","feature":entry.name,"phase":"prepare","reason":error}),
                    );
                    world_regions.truncate(prepared);
                    world_depth.truncate(depth_start);
                    world_casters.truncate(caster_start);
                    redraw.set(already_requested);
                    tracing::warn!(extension = %entry.name, %error, "XRack scene render extension prepare failed");
                }
            }
        }
        let receiver_depth = if world_depth.is_empty() {
            None
        } else {
            super::world::finish_depth(ctx.device, ctx.encoder, targets, world_depth, redraw)
        };
        super::world::finish_lighting(ctx.encoder, world_lighting);
        Some(PreparedExtensions {
            world_regions,
            receiver_depth,
            frame,
            ready,
            alpha,
            world_casters,
            takeovers,
            mesh_draws,
        })
    }
}

pub(super) struct PreparedExtensions<'a> {
    pub(super) world_regions: Vec<crate::rdg::RecordedRegion>,
    pub world_casters: Vec<super::world::ShadowBatch>,
    pub(super) receiver_depth: Option<super::world::ViewDepth>,
    pub(super) frame: SceneExtensionFrame<'a>,
    ready: Vec<Rc<Entry>>,
    alpha: Vec<Rc<Entry>>,
    takeovers: Vec<ModelTakeover>,
    mesh_draws: Vec<RequestedMeshDraw>,
}

impl PreparedExtensions<'_> {
    pub(super) fn managed_world(&self) -> bool {
        !self.ready.is_empty()
            && self
                .ready
                .iter()
                .all(|e| matches!(&e.implementation, Implementation::World(_)))
            && self.alpha.is_empty()
            && self.mesh_draws.is_empty()
            && self.takeovers.is_empty()
    }
    pub(super) fn has_mesh_draws(&self) -> bool {
        !self.mesh_draws.is_empty()
    }

    pub(super) fn mesh_draws(
        &self,
        scene: Option<(&SceneModel, &SceneGeometry)>,
        visible: Option<&Arc<SceneVisibility>>,
    ) -> Vec<ExtensionMeshDraw> {
        let Some((model, geometry)) = scene else {
            return Vec::new();
        };
        self.mesh_draws
            .iter()
            .filter_map(|draw| {
                let selected = geometry.model_visibility(model, &draw.models);
                let visibility = match (selected, visible) {
                    (Some(selected), Some(visible)) => {
                        SceneVisibility::intersect(&selected, visible)
                    }
                    (Some(selected), None) => selected,
                    (None, Some(visible)) => visible.clone(),
                    (None, None) => Arc::new(SceneVisibility::all(geometry.len())),
                };
                (visibility.visible_count() != 0).then_some(ExtensionMeshDraw {
                    visibility,
                    state: draw.state,
                    material: draw.material.clone(),
                })
            })
            .collect()
    }

    pub(super) fn apply_takeovers(
        &mut self,
        scene: Option<(&SceneModel, &SceneGeometry)>,
        mut visible: Option<Arc<SceneVisibility>>,
    ) -> Option<Arc<SceneVisibility>> {
        let Some((model, geometry)) = scene else {
            self.takeovers.clear();
            return visible;
        };
        self.takeovers.retain(|takeover| {
            let Some(mask) = geometry.model_visibility(model, &takeover.models) else {
                return false;
            };
            visible = Some(visible.as_ref().map_or_else(
                || mask.clone(),
                |previous| SceneVisibility::intersect(previous, &mask),
            ));
            true
        });
        visible
    }

    pub(super) fn replacements(&self) -> impl Iterator<Item = CompositeInput<'_>> {
        self.takeovers.iter().filter_map(|takeover| {
            let capture = takeover.replacement.as_ref()?;
            Some(CompositeInput::replacement(
                &capture.color,
                capture.depth.as_ref(),
            ))
        })
    }

    pub(super) fn has_pre_color(&self) -> bool {
        self.ready
            .iter()
            .any(|entry| self.draws_color(entry, SceneExtensionStage::PreColor))
    }

    fn draws_color(&self, entry: &Entry, stage: SceneExtensionStage) -> bool {
        entry.stage == stage && (self.frame.capture_name.is_none() || !entry.capture_mrt)
    }

    pub(super) fn has_world_alpha(&self) -> bool {
        !self.alpha.is_empty()
    }
    pub(super) fn render_world_alpha(
        &self,
        pass: &mut crate::viewport_gpu_timing::RecordedRenderPass<'_>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output: super::pipeline::ColorOutput<'_>,
    ) {
        for entry in &self.alpha {
            let result = entry.implementation.pre_color(
                WorldColor {
                    frame: self.frame,
                    device,
                    pass,
                    color_formats: &[
                        super::transparency::ACCUMULATION,
                        super::transparency::REVEALAGE,
                    ],
                    depth_format: output.depth_format(),
                    sample_count: output.samples(),
                },
                queue,
            );
            if let Err(error) = result {
                tracing::warn!(extension=%entry.name,%error,"GPU world transparency recording failed");
            }
        }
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
            .filter(|entry| self.draws_color(entry, SceneExtensionStage::PreColor))
        {
            reset_raster(pass);
            let already_requested = self.frame.redraw.get();
            let result = entry.implementation.pre_color(
                WorldColor {
                    frame: SceneExtensionFrame {
                        inputs: &entry.capture_inputs,
                        ..self.frame
                    },
                    device,
                    pass,
                    color_formats,
                    depth_format,
                    sample_count,
                },
                queue,
            );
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
        let named = self.frame.capture_name.is_some();
        for entry in self.ready.into_iter().filter(|entry| {
            entry.stage == SceneExtensionStage::PostColor && (!named || !entry.capture_mrt)
        }) {
            let already_requested = self.frame.redraw.get();
            let Some(extension) = entry.implementation.native() else {
                continue;
            };
            let result = extension.render(SceneExtensionRender {
                frame: SceneExtensionFrame {
                    inputs: &entry.capture_inputs,
                    ..self.frame
                },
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
                crate::rdg::event(
                    || serde_json::json!({"type":"feature_error","feature":entry.name,"phase":"color","reason":error}),
                );
                tracing::warn!(extension = %entry.name, %error, "XRack scene render extension recording failed");
            }
        }
    }
}
