//! Offscreen captures of window-local 2D sources used by materials and effects.
mod lighting;
mod native;
mod outputs;

pub(crate) use native::registry_revision as native_texture_revision;
pub use native::{
    SceneTextureContext, SceneTextureDescriptor, SceneTextureFormat, SceneTextureProvider,
    SceneTextureRegistration, register_scene_texture,
};

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Weak},
};
use xrack_runtime::ItemKind;

use xrack_layout::{Interaction, LayoutNode, Target};
use xrack_runtime::{
    CAPTURE_TEXTURE_PREFIX, NATIVE_TEXTURE_PREFIX, Node, SceneFeature, SharedNodeIdentity,
    material_shader::{capture_augment_has_output, is_capture_output_identifier},
    scene_effect::{
        CaptureAttachment, CaptureOutput as OutputSelector, CaptureRead, CaptureRenderables,
        CaptureRequest, Captures,
    },
    scene3d::{Mesh3D, MeshData, MeshMaterial},
};

use crate::{
    PaintContext, PaintFrame, Palette, Renderer,
    primitive::{SceneOutput, scene_view_content},
};

use super::{
    COLOR_FORMAT,
    color_capture::{CaptureAllocation, CaptureViews, CapturedTexture, capture_postorder},
    effect_history::Owner,
    extensions,
    retained_view::{ViewOutput, ViewSize, viewport_bytes, viewport_format},
    supersampling::{mip_count, mip_extent, mip_views},
};

const MAX_SOURCES: usize = 8;
const MAX_EDGE: f32 = 2048.0;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub(super) type ItemTextureViews = BTreeMap<String, ItemTextureView>;

/// GPU allocation and content versions of the selected window-local inputs.
/// The publication budget bounds the number of allocated inputs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ItemTextureVersions([[u64; 2]; MAX_SOURCES + lighting::SLOTS]);

impl ItemTextureVersions {
    pub(super) fn select(items: &ItemTextureViews, mut selected: impl FnMut(&str) -> bool) -> Self {
        let mut versions = items
            .iter()
            .filter(|(name, _)| selected(name))
            .map(|(_, item)| [item.allocation, item.revision]);
        Self(std::array::from_fn(|_| versions.next().unwrap_or_default()))
    }
}

#[derive(Default)]
pub(super) struct ViewportTextureNames {
    entries: VecDeque<(SharedNodeIdentity, BTreeSet<String>)>,
    capture_input_revision: u64,
}

impl ViewportTextureNames {
    pub fn versions(
        &mut self,
        node: &Node,
        device: &wgpu::Device,
        items: &ItemTextureViews,
    ) -> ItemTextureVersions {
        if items.is_empty() {
            return ItemTextureVersions::default();
        }
        // An instance stream can pick different particle meshes after projection.
        if has_particle_instances(node) {
            return ItemTextureVersions::select(items, |_| true);
        }
        let revision = extensions::capture_input_revision();
        if self.capture_input_revision != revision {
            self.entries.clear();
            self.capture_input_revision = revision;
        }
        let position = self
            .entries
            .iter()
            .position(|(entry, _)| entry.matches(node));
        let entry = position
            .and_then(|position| self.entries.remove(position))
            .unwrap_or_else(|| {
                let slots = super::material::augment_texture_slots(
                    device,
                    super::material::BASE_MATERIAL_TEXTURES,
                );
                let names = item_references(node, slots)
                    .names
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                (node.snapshot_identity(), names)
            });
        let versions = ItemTextureVersions::select(items, |name| entry.1.contains(name));
        self.entries.truncate(31);
        self.entries.push_front(entry);
        versions
    }
}

pub(super) fn has_particle_instances(node: &Node) -> bool {
    matches!(node.properties.get("particle-instance-models"), Some(xrack_runtime::PropertyRef::SceneParticleInstanceModels(models))
        if !models.is_empty())
        && super::particles::has_active_emitters(node)
}

fn model_mesh_data(node: &Node) -> impl Iterator<Item = &MeshData> {
    let objects = match node.properties.get("model") {
        Some(xrack_runtime::PropertyRef::SceneObjects(model))
            if !model.known_primitive_stream() =>
        {
            Some(model.material_input_objects())
        }
        _ => None,
    };
    let particles = match node.properties.get("particle-emitters") {
        Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters))
            if super::particles::particle_budget(node) > 0 =>
        {
            Some(emitters.iter())
        }
        _ => None,
    };
    objects
        .into_iter()
        .flatten()
        .map(|object| &object.mesh)
        .chain(
            particles
                .into_iter()
                .flatten()
                .filter(|emitter| emitter.has_output())
                .filter_map(|emitter| emitter.model.as_ref())
                .flat_map(|model| model.meshes.iter()),
        )
        .filter_map(|mesh| match mesh {
            Mesh3D::Imported(mesh) => Some(mesh.as_ref()),
            _ => None,
        })
}

pub(super) fn model_item_sources(node: &Node) -> impl Iterator<Item = &str> {
    model_mesh_data(node).flat_map(|mesh| mesh.item_sources().iter().map(String::as_str))
}

fn model_capture_requests(node: &Node) -> impl Iterator<Item = &CaptureRequest> {
    model_mesh_data(node).flat_map(|mesh| mesh.capture_sources())
}

fn effect_capture_requests(node: &Node) -> impl Iterator<Item = &CaptureRequest> {
    let effects = match node.properties.get("scene-effects") {
        Some(xrack_runtime::PropertyRef::SceneEffects(effects)) => Some(effects),
        _ => None,
    };
    effects
        .into_iter()
        .flat_map(|effects| effects.capture_sources())
}

pub(super) fn viewport_capture_requests(node: &Node) -> impl Iterator<Item = &CaptureRequest> {
    effect_capture_requests(node).chain(
        (!node.scene_internal_passes_disabled())
            .then(|| model_capture_requests(node))
            .into_iter()
            .flatten(),
    )
}

pub(super) fn material_item_sources(material: &MeshMaterial) -> impl Iterator<Item = &str> {
    material.base_item.iter().map(|item| item.source()).chain(
        material
            .shader
            .iter()
            .flat_map(|shader| shader.item_sources()),
    )
}

/// Versions read by alpha-tested depths in the selected draw set.
pub(super) fn depth_item_versions<'a>(
    items: &ItemTextureViews,
    meshes: impl Iterator<Item = &'a Mesh3D>,
    renderables: CaptureRenderables,
) -> ItemTextureVersions {
    if items.is_empty() {
        return ItemTextureVersions::default();
    }
    let names: BTreeSet<_> = meshes
        .filter(|mesh| mesh.uses_base_items())
        .flat_map(|mesh| mesh.sections().filter_map(|(_, material)| material))
        .filter_map(|material| {
            let item = material.base_item.as_ref()?;
            (renderables.includes(material.is_blended())
                && material
                    .depth_coverage()
                    .is_some_and(|coverage| coverage.samples_alpha()))
            .then(|| item.source())
        })
        .collect();
    ItemTextureVersions::select(items, |name| names.contains(name))
}

#[derive(Clone)]
pub(super) struct ItemTextureView {
    pub view: wgpu::TextureView,
    pub color_texture: wgpu::Texture,
    pub linear_premultiplied: bool,
    pub base_view: Option<wgpu::TextureView>,
    pub allocation: u64,
    pub revision: u64,
    readers: Weak<()>,
    pub capture: Option<(CaptureAttachment, CapturedTexture)>,
}

pub(super) fn sampled_item<'a>(
    items: &'a ItemTextureViews,
    name: &str,
) -> Option<&'a ItemTextureView> {
    items.get(name).filter(|item| {
        item.capture
            .as_ref()
            .is_none_or(|(attachment, _)| *attachment != CaptureAttachment::Stencil)
    })
}

pub(crate) struct FrozenItemTextures {
    pub(super) views: Arc<ItemTextureViews>,
    _readers: Vec<Arc<()>>,
    _captures: Vec<Arc<CaptureAllocation>>,
}

impl FrozenItemTextures {
    pub(super) fn new(views: &ItemTextureViews) -> Self {
        Self::from_views(views.clone())
    }

    fn from_views(views: ItemTextureViews) -> Self {
        Self {
            _readers: views
                .values()
                .filter_map(|view| view.readers.upgrade())
                .collect(),
            _captures: views
                .values()
                .filter_map(|view| view.capture.as_ref()?.1.pin())
                .collect(),
            views: Arc::new(views),
        }
    }
}

struct ItemImage {
    view: wgpu::TextureView,
    allocation: u64,
    readers: Arc<()>,
}

impl ItemImage {
    fn new(texture: &wgpu::Texture, next_allocation: &mut u64) -> Self {
        *next_allocation = next_allocation.wrapping_add(1).max(1);
        Self {
            view: texture.create_view(&Default::default()),
            allocation: *next_allocation,
            readers: Arc::new(()),
        }
    }

    fn is_pinned(&self) -> bool {
        Arc::strong_count(&self.readers) > 1
    }
}

struct MipChain {
    size: [u32; 2],
    format: wgpu::TextureFormat,
    levels: Vec<wgpu::TextureView>,
    image: ItemImage,
}

impl MipChain {
    fn new(
        device: &wgpu::Device,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        next_allocation: &mut u64,
    ) -> Self {
        let mip_level_count = mip_count(size);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack 3D material item mipmaps"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let levels = mip_views(&texture);
        Self {
            size,
            format,
            levels,
            image: ItemImage::new(&texture, next_allocation),
        }
    }

    fn refresh(&self, renderer: &mut Renderer, source: &wgpu::TextureView) {
        let encoder = renderer.custom_encoder.get_or_insert_with(|| {
            renderer
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack 3D material item mipmaps"),
                })
        });
        let filter = renderer.scene3d.postprocess.area_filter(&renderer.device);
        if self.format == COLOR_FORMAT {
            filter.decode_item(&renderer.device, encoder, (source, &self.levels[0]));
        } else {
            filter.resolve(
                &renderer.device,
                encoder,
                (source, &self.levels[0]),
                self.size,
                self.format,
            );
        }
        filter.resolve_mips(
            &renderer.device,
            encoder,
            &self.levels,
            self.size,
            self.format,
        );
        renderer.scene3d.stats.item_texture_mip_passes += self.levels.len() as u64;
    }
}

fn chain_bytes(size: [u32; 2], format: wgpu::TextureFormat) -> u64 {
    (0..mip_count(size) as usize)
        .map(|level| crate::transient_textures::render_bytes(mip_extent(size, level), format))
        .sum()
}

#[derive(Default)]
pub(crate) struct ItemTextures {
    lighting_bytes: u64,
    current: BTreeMap<String, Capture>,
    viewports: BTreeMap<String, ViewportCapture>,
    native: BTreeMap<String, native::NativeTexture>,
    captures: BTreeMap<String, outputs::PublishedCapture>,
    capture_changes: BTreeSet<String>,
    source_changes: BTreeSet<String>,
    full_invalidation: bool,
    reset: bool,
    revision: u64,
    next_allocation: u64,
}

struct ViewportCapture {
    path: Vec<usize>,
    output: ViewOutput,
    allocation: u64,
    view: wgpu::TextureView,
    mipmaps: Option<MipChain>,
}

impl ViewportCapture {
    fn material_view(&self) -> ItemTextureView {
        let (view, allocation, readers) = self.mipmaps.as_ref().map_or_else(
            || {
                (
                    self.view.clone(),
                    self.allocation,
                    self.output.readers.clone(),
                )
            },
            |mipmaps| {
                (
                    mipmaps.image.view.clone(),
                    mipmaps.image.allocation,
                    Arc::downgrade(&mipmaps.image.readers),
                )
            },
        );
        ItemTextureView {
            view,
            color_texture: self.output.texture.clone(),
            allocation,
            readers,
            linear_premultiplied: self.mipmaps.is_some()
                || self.output.texture.format() != wgpu::TextureFormat::Rgba8Unorm,
            base_view: self
                .mipmaps
                .as_ref()
                .and_then(|chain| chain.levels.first().cloned()),
            revision: self.output.revision,
            capture: None,
        }
    }
}

struct Capture {
    source: Node,
    layout: LayoutNode,
    scale: f32,
    palette: Palette,
    feedback: Feedback,
    texture: wgpu::Texture,
    image: ItemImage,
    mipmaps: Option<MipChain>,
    revision: u64,
    item_versions: ItemTextureVersions,
}

impl Capture {
    fn material_view(&self) -> ItemTextureView {
        let image = self
            .mipmaps
            .as_ref()
            .map_or(&self.image, |mipmaps| &mipmaps.image);
        ItemTextureView {
            view: image.view.clone(),
            color_texture: self.texture.clone(),
            linear_premultiplied: self.mipmaps.is_some(),
            base_view: self
                .mipmaps
                .as_ref()
                .and_then(|chain| chain.levels.first().cloned()),
            allocation: image.allocation,
            revision: self.revision,
            readers: Arc::downgrade(&image.readers),
            capture: None,
        }
    }
}

#[derive(PartialEq)]
pub(super) struct Feedback {
    hovered: Option<Target>,
    pressed: Option<Target>,
    focused: Option<Target>,
    range: Option<f64>,
    scene_controls: Vec<SceneFeedback>,
}

#[derive(PartialEq)]
struct SceneFeedback {
    path: Vec<usize>,
    pressed: bool,
    thumb: Option<usize>,
    preview: Option<f64>,
}

impl Feedback {
    pub(super) fn within(input: &Interaction, path: &[usize]) -> Self {
        let below = |target: &Option<Target>| {
            target
                .as_ref()
                .filter(|target| target.path.starts_with(path))
                .cloned()
        };
        Self {
            hovered: below(&input.hovered),
            pressed: below(&input.pressed),
            focused: below(&input.focused),
            range: input
                .slider_preview_position()
                .and_then(|(target, value)| target.starts_with(path).then_some(value)),
            scene_controls: input
                .scene_controls_below(path)
                .map(|(target, pressed, thumb, preview)| SceneFeedback {
                    path: target.to_vec(),
                    pressed,
                    thumb,
                    preview,
                })
                .collect(),
        }
    }
}

struct Source<'a> {
    node: &'a Node,
    layout: &'a LayoutNode,
    path: Vec<usize>,
}

impl ItemTextures {
    pub(crate) fn for_device(device: wgpu::DeviceType) -> Self {
        Self {
            lighting_bytes: lighting::allowance(device),
            ..Default::default()
        }
    }

    pub(crate) fn published_2d_bytes(&self) -> u64 {
        // One capture per producer, even when several lights share it.
        // Native providers and 3D viewport aliases have separate owners.
        self.current
            .values()
            .map(|capture| {
                let base = super::resource_statistics::texture_bytes(&capture.texture);
                let mip = capture
                    .mipmaps
                    .as_ref()
                    .map_or(0, |chain| chain_bytes(chain.size, chain.format));
                base + mip
            })
            .sum()
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.current.is_empty()
            && self.viewports.is_empty()
            && self.native.is_empty()
            && self.captures.is_empty()
            && !self.reset
    }

    pub(crate) fn clear(&mut self) {
        self.reset |= !self.is_idle();
        self.current.clear();
        self.viewports.clear();
        self.native.clear();
        self.captures.clear();
        self.capture_changes.clear();
        self.source_changes.clear();
        self.full_invalidation = true;
    }

    pub(crate) fn affects_images(&self, node: &Node) -> bool {
        if !node.contains_scene_feature(SceneFeature::SceneImageTexture) {
            return false;
        }
        // A viewport may also sample indirectly through a programmable
        // material or an extension, which cannot be inferred from Image nodes.
        self.full_invalidation
            || node.contains_scene_feature(SceneFeature::SceneViewport)
            || node.sampled_texture_inputs().any(|name| {
                self.source_changes.contains(name) || self.capture_changes.contains(name)
            })
            || node.children.iter().any(|child| self.affects_images(child))
    }

    pub(crate) fn capture_changes(&self) -> &BTreeSet<String> {
        &self.capture_changes
    }

    pub(crate) fn has_item_capture(&self, node: &Node) -> bool {
        node.scene_texture_source()
            .is_some_and(|name| self.current.contains_key(name))
    }

    pub(crate) fn viewport_output(&self, node: &Node, path: &[usize]) -> Option<wgpu::Texture> {
        let output = self.viewports.get(node.scene_texture_source()?)?;
        (output.path == path).then(|| output.output.texture.clone())
    }

    fn view(&self, name: &str) -> Option<ItemTextureView> {
        self.current
            .get(name)
            .map(Capture::material_view)
            .or_else(|| self.viewports.get(name).map(ViewportCapture::material_view))
            .or_else(|| {
                self.native
                    .get(name)
                    .map(native::NativeTexture::material_view)
            })
            .or_else(|| {
                self.captures
                    .get(name)
                    .map(outputs::PublishedCapture::material_view)
            })
    }

    fn views(&self) -> ItemTextureViews {
        self.current
            .iter()
            .map(|(name, capture)| (name.clone(), capture.material_view()))
            .chain(
                self.viewports
                    .iter()
                    .map(|(name, capture)| (name.clone(), capture.material_view())),
            )
            .chain(
                self.native
                    .iter()
                    .map(|(name, texture)| (name.clone(), texture.material_view())),
            )
            .chain(
                self.captures
                    .iter()
                    .map(|(name, texture)| (name.clone(), texture.material_view())),
            )
            .collect()
    }
}

fn item_references(node: &Node, augment_slots: usize) -> TextureReferences<'_> {
    let mut references = TextureReferences::default();
    references.names.extend(
        super::composite_input::viewport_sources(node)
            .filter(|(name, attachment)| is_published_attachment(name, *attachment))
            .map(|(name, _)| name),
    );
    if let Some(xrack_runtime::PropertyRef::SceneEffects(effects)) =
        node.properties.get("scene-effects")
    {
        references.sampled(effects.item_sources());
    }
    for read in effect_capture_requests(node) {
        references.capture_request(read, false);
    }
    for read in model_capture_requests(node) {
        references.capture_request(read, true);
    }
    let mut roots = Vec::new();
    if !node.scene_internal_passes_disabled() {
        extension_item_dependencies(
            node.strings("render-extensions"),
            &mut references,
            &mut roots,
        );
    }
    if let Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) =
        node.properties.get("scene-captures")
    {
        if !roots.is_empty()
            || captures.values().any(|capture| {
                capture.effects.is_some()
                    || capture.override_material.is_some()
                    || !capture.render_extensions.is_empty()
                    || capture
                        .subpasses
                        .iter()
                        .any(|pass| pass.material_override(None).is_some())
                    || capture
                        .inputs
                        .iter()
                        .any(|read| is_published_attachment(&read.name, read.attachment))
            })
            || captures
                .values()
                .flat_map(|capture| {
                    active_capture_augments(capture, true)
                        .chain(active_capture_augments(capture, false))
                })
                .any(|augment| {
                    augment.item_sources(augment_slots).next().is_some()
                        || augment
                            .capture_sources(augment_slots)
                            .any(is_published_request)
                })
        {
            roots.extend(super::composite_input::capture_reads(node).iter().cloned());
            if let Some(xrack_runtime::PropertyRef::SceneEffects(effects)) =
                node.properties.get("scene-effects")
            {
                roots.extend(
                    effects
                        .capture_sources()
                        .filter_map(|read| read.resolve_sampled(captures)),
                );
            }
            roots.extend(model_mesh_data(node).flat_map(|mesh| {
                mesh.capture_sources()
                    .iter()
                    .filter_map(|read| read.resolve_sampled(captures))
            }));
            if has_particle_instances(node) {
                // Instance streams resolve their material meshes when sampled.
                roots.extend(captures.keys().map(|name| CaptureRead {
                    name: Arc::from(name.as_str()),
                    attachment: CaptureAttachment::Color,
                }));
            }
            references.extend(capture_item_dependencies(node, roots, augment_slots));
        }
    }
    references.sampled(model_item_sources(node));
    references
}

pub(crate) fn visit_extension_capture_sources(node: &Node, mut visit: impl FnMut(&str)) {
    if (node.scene_internal_passes_disabled() || node.strings("render-extensions").is_empty())
        && !matches!(node.properties.get("scene-captures"), Some(xrack_runtime::PropertyRef::SceneCaptures(captures))
            if captures.values().any(|capture| !capture.render_extensions.is_empty()))
    {
        return;
    }
    for name in item_references(node, xrack_runtime::material_shader::MAX_TEXTURES).names {
        if name.starts_with(CAPTURE_TEXTURE_PREFIX) {
            visit(name);
        }
    }
}

#[derive(Default)]
struct TextureReferences<'a> {
    lighting: lighting::Inputs<'a>,
    names: BTreeSet<&'a str>,
    displays: BTreeSet<&'a str>,
    sampled_captures: BTreeSet<&'a str>,
    stencil_inputs: BTreeSet<&'a str>,
}

impl<'a> TextureReferences<'a> {
    fn display(&mut self, node: &'a Node) {
        for name in node.sampled_texture_inputs() {
            self.names.insert(name);
            if name.starts_with(NATIVE_TEXTURE_PREFIX) || name.starts_with(CAPTURE_TEXTURE_PREFIX) {
                self.displays.insert(name);
            }
        }
    }

    fn sampled(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names {
            self.names.insert(name);
            if name.starts_with(CAPTURE_TEXTURE_PREFIX) {
                self.sampled_captures.insert(name);
            }
        }
    }

    fn capture_request(&mut self, request: &'a CaptureRequest, filtered: bool) -> bool {
        if !is_published_request(request) {
            return false;
        }
        let name = request.name.as_ref();
        if filtered {
            self.sampled([name]);
        } else {
            self.names.insert(name);
        }
        if request.output == OutputSelector::Builtin(CaptureAttachment::Stencil) {
            self.stencil_inputs.insert(name);
        }
        true
    }

    fn extend(&mut self, other: Self) {
        self.lighting.merge(other.lighting);
        self.names.extend(other.names);
        self.displays.extend(other.displays);
        self.sampled_captures.extend(other.sampled_captures);
        self.stencil_inputs.extend(other.stencil_inputs);
    }

    fn dependencies(&mut self, other: Self, pending: &mut Vec<&'a str>) -> BTreeSet<&'a str> {
        self.lighting.merge(other.lighting);
        self.displays.extend(other.displays);
        self.sampled_captures.extend(other.sampled_captures);
        for name in other.stencil_inputs {
            if self.stencil_inputs.insert(name) && self.names.contains(name) {
                pending.push(name);
            }
        }
        for &name in &other.names {
            if self.names.insert(name) {
                pending.push(name);
            }
        }
        other.names
    }
}

fn collect_visible_references<'a>(
    node: &'a Node,
    layout: &'a LayoutNode,
    references: &mut TextureReferences<'a>,
    augment_slots: usize,
) {
    if !layout.visible
        || node.scene_texture_only()
        || !(node.contains_scene_feature(SceneFeature::SceneViewport)
            || node.contains_scene_feature(SceneFeature::SceneImageTexture))
    {
        return;
    }
    references.display(node);
    if node.kind == ItemKind::CustomRender {
        references
            .lighting
            .observe(node, layout.world_transform().max_scale());
    }
    if node.kind == ItemKind::SceneView3D {
        references.extend(item_references(node, augment_slots));
    }
    for (_, child, placed) in layout.children_in_paint_order(node) {
        collect_visible_references(child, placed, references, augment_slots);
    }
}

fn collect_canvas_references<'a>(node: &'a Node, references: &mut TextureReferences<'a>) {
    if !node.contains_scene_feature(SceneFeature::SceneImageTexture) {
        return;
    }
    references.display(node);
    let start = xrack_runtime::canvas_drawing_start(node).unwrap_or_default();
    for child in &node.children[start..] {
        collect_canvas_references(child, references);
    }
}

fn collect_pending_canvas_drawings(
    node: &Node,
    layout: &LayoutNode,
    parent_visible: bool,
    drawings: &mut Vec<Node>,
) {
    if !node.contains_scene_feature(SceneFeature::WindowEffects) {
        return;
    }
    let visible = parent_visible && layout.visible && !node.scene_texture_only();
    if let Some(registrations) = node.window_registrations()
        && let Some(canvas) = &registrations.canvas
    {
        if canvas.pending_request().is_some() {
            drawings.extend(canvas.drawing().cloned());
            drawings.extend(canvas.sources().iter().cloned());
        }
        if !visible
            && canvas.pending_paint()
            && node.contains_scene_feature(SceneFeature::SceneImageTexture)
        {
            drawings.push(node.clone());
        }
    }
    for (_, child, placed) in layout.children_in_paint_order(node) {
        collect_pending_canvas_drawings(child, placed, visible, drawings);
    }
}

fn source_references<'a>(
    node: &'a Node,
    layout: &'a LayoutNode,
    augment_slots: usize,
) -> TextureReferences<'a> {
    if node.kind == ItemKind::SceneView3D {
        return item_references(node, augment_slots);
    }
    let mut references = TextureReferences::default();
    // A material plate with no consumers inside its subtree has no
    // dependencies to sort. Avoid obtaining each row's paint order.
    if !node.contains_scene_feature(SceneFeature::SceneViewport)
        && !node.contains_scene_feature(SceneFeature::SceneImageTexture)
    {
        return references;
    }
    let drawing_start = xrack_runtime::canvas_drawing_start(node).unwrap_or_default();
    for (index, child, placed) in layout.children_in_paint_order(node) {
        if index >= drawing_start {
            collect_visible_references(child, placed, &mut references, augment_slots);
        }
    }
    references
}

struct TextureSchedule<'a> {
    lighting: lighting::Inputs<'a>,
    sources: Vec<ScheduledSource<'a>>,
    native: Vec<(&'a str, bool)>,
}

struct ScheduledSource<'a> {
    name: &'a str,
    source: Source<'a>,
    color: bool,
    aliases: Vec<CaptureOutput<'a>>,
    dependencies: BTreeSet<&'a str>,
}

struct CaptureOutput<'a> {
    reference: &'a str,
    read: CaptureRead,
    display: bool,
    sampled: bool,
}

#[derive(Default)]
struct OutputRequests<'a> {
    color: bool,
    captures: Vec<(&'a str, CaptureRead)>,
    dependencies: BTreeSet<&'a str>,
}

fn capture_reference(reference: &str) -> Option<(&str, CaptureRequest)> {
    let (source, capture, label) = capture_parts(reference)?;
    let output = match published_builtin(label) {
        Some(attachment) => OutputSelector::Builtin(attachment),
        None if is_capture_output_identifier(label) => OutputSelector::Named(label.into()),
        None => return None,
    };
    Some((
        source,
        CaptureRequest {
            name: Arc::from(capture),
            output,
        },
    ))
}

fn capture_parts(reference: &str) -> Option<(&str, &str, &str)> {
    let (path, attachment) = reference
        .strip_prefix(CAPTURE_TEXTURE_PREFIX)?
        .rsplit_once('/')?;
    let (source, capture) = path.rsplit_once('/')?;
    if source.is_empty() || capture.is_empty() || attachment.is_empty() {
        return None;
    }
    Some((source, capture, attachment))
}

fn published_builtin(label: &str) -> Option<CaptureAttachment> {
    if label == "stencil" {
        Some(CaptureAttachment::Stencil)
    } else {
        CaptureAttachment::from_texture_name(label)
    }
}

pub(super) fn is_published_attachment(name: &str, attachment: CaptureAttachment) -> bool {
    capture_parts(name).is_some_and(|(_, _, label)| match published_builtin(label) {
        Some(builtin) => builtin == attachment,
        None => is_capture_output_identifier(label),
    })
}

pub(super) fn is_published_request(read: &CaptureRequest) -> bool {
    capture_parts(&read.name).is_some_and(|(_, _, label)| match &read.output {
        OutputSelector::Builtin(attachment) => published_builtin(label) == Some(*attachment),
        OutputSelector::Named(name) => {
            name.as_ref() == label
                && published_builtin(label).is_none()
                && is_capture_output_identifier(label)
        }
    })
}

pub(super) fn published_capture<'a>(
    items: &'a ItemTextureViews,
    read: &CaptureRead,
) -> Option<&'a CapturedTexture> {
    if !is_published_attachment(&read.name, read.attachment) {
        return None;
    }
    let (_, _, label) = capture_parts(&read.name)?;
    let (attachment, capture) = items.get(read.name.as_ref())?.capture.as_ref()?;
    (*attachment == read.attachment
        && (published_builtin(label).is_some() || capture.output_name.as_deref() == Some(label)))
    .then_some(capture)
}

pub(super) fn published_capture_request<'a>(
    items: &'a ItemTextureViews,
    request: &CaptureRequest,
) -> Option<(CaptureRead, &'a CapturedTexture)> {
    if !is_published_request(request) {
        return None;
    }
    let attachment = items.get(request.name.as_ref())?.capture.as_ref()?.0;
    if attachment == CaptureAttachment::Stencil
        && matches!(request.output, OutputSelector::Named(_))
    {
        return None;
    }
    let read = CaptureRead {
        name: request.name.clone(),
        attachment,
    };
    let view = published_capture(items, &read)?;
    Some((read, view))
}

fn extension_item_dependencies(
    names: &[String],
    references: &mut TextureReferences<'_>,
    pending: &mut Vec<CaptureRead>,
) {
    extensions::visit_capture_inputs(names, |input, read| {
        if is_published_attachment(input.name, input.attachment) {
            references.names.insert(input.name);
        } else {
            pending.push(read.clone());
        }
    });
}

fn capture_item_dependencies<'a>(
    node: &'a Node,
    mut pending: Vec<CaptureRead>,
    augment_slots: usize,
) -> TextureReferences<'a> {
    let Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) =
        node.properties.get("scene-captures")
    else {
        return TextureReferences::default();
    };
    let mut references = TextureReferences::default();
    let mut seen = BTreeSet::new();
    while let Some(read) = pending.pop() {
        let Some(capture) = captures.get(read.name.as_ref()) else {
            continue;
        };
        if !seen.insert(read.clone()) {
            continue;
        }
        if read.attachment == CaptureAttachment::Color {
            if let Some(effects) = &capture.effects {
                references.sampled(effects.item_sources());
                add_capture_dependencies(
                    &mut references,
                    &mut pending,
                    captures,
                    effects.capture_sources(),
                    false,
                );
            }
            extension_item_dependencies(&capture.render_extensions, &mut references, &mut pending);
        }
        for input in capture.inputs.iter() {
            if is_published_attachment(&input.name, input.attachment) {
                references.names.insert(input.name.as_ref());
                if input.attachment == CaptureAttachment::Stencil {
                    references.stencil_inputs.insert(input.name.as_ref());
                }
            } else if let Some(input) = input.resolve_input(captures) {
                pending.push(input);
            }
        }
        for style in capture.override_material.iter().chain(
            capture
                .subpasses
                .iter()
                .filter_map(|pass| pass.material_override(None)),
        ) {
            let material = style.material();
            references.sampled(material_item_sources(material));
            if let Some(shader) = &material.shader {
                add_capture_dependencies(
                    &mut references,
                    &mut pending,
                    captures,
                    shader.capture_sources(xrack_runtime::material_shader::MAX_TEXTURES),
                    true,
                );
            }
        }
        if read.attachment == CaptureAttachment::Color
            || read.attachment.material_data_slot().is_some()
        {
            for augment in
                active_capture_augments(capture, read.attachment == CaptureAttachment::Color)
            {
                references.sampled(augment.item_sources(augment_slots));
                add_capture_dependencies(
                    &mut references,
                    &mut pending,
                    captures,
                    augment.capture_sources(augment_slots),
                    true,
                );
            }
        }
    }
    references
}

fn add_capture_dependencies<'a>(
    references: &mut TextureReferences<'a>,
    pending: &mut Vec<CaptureRead>,
    captures: &Captures,
    requests: impl Iterator<Item = &'a CaptureRequest>,
    filtered: bool,
) {
    for request in requests {
        if !references.capture_request(request, filtered)
            && let Some(read) = request.resolve_sampled(captures)
        {
            pending.push(read);
        }
    }
}

fn active_capture_augments(
    capture: &xrack_runtime::scene_effect::Capture,
    color: bool,
) -> impl Iterator<Item = &xrack_runtime::scene_effect::CaptureAugment> {
    let stages = capture.subpasses.iter().filter(move |pass| {
        if color {
            pass.renderables.includes_3d()
        } else {
            pass.writes_geometry()
        }
    });
    let base_draws = if color {
        capture.renderables.includes_3d()
    } else {
        capture.renderables.includes(false)
            && (capture.subpasses.is_empty() || capture.pipeline_state.depth_write != Some(false))
    };
    let parent = capture.augment.as_ref().filter(|_| {
        base_draws
            || !capture.render_extensions.is_empty()
            || stages.clone().any(|pass| pass.inherits_augment())
    });
    let primary = capture.color_attachments.name(CaptureAttachment::Color);
    stages
        .filter_map(|pass| pass.local_augment())
        .chain(parent)
        .filter(move |augment| {
            !color || primary.is_some_and(|name| capture_augment_has_output(&augment.source, name))
        })
}

fn prepare_order<'a>(
    mut sources: BTreeMap<&'a str, Option<Source<'a>>>,
    mut wanted: TextureReferences<'a>,
    augment_slots: usize,
) -> TextureSchedule<'a> {
    let mut requests = BTreeMap::<&str, OutputRequests<'a>>::new();
    let mut producers = BTreeMap::new();
    let mut pending: Vec<_> = wanted.names.iter().copied().collect();
    while let Some(reference) = pending.pop() {
        if producers.contains_key(reference) {
            continue;
        }
        let (name, capture) = if sources.contains_key(reference) {
            (reference, None)
        } else if let Some((name, request)) = capture_reference(reference) {
            (name, Some(request))
        } else {
            continue;
        };
        let Some(source) = sources.get(name).and_then(Option::as_ref) else {
            continue;
        };
        let capture = if let Some(request) = capture {
            if source.node.kind != ItemKind::SceneView3D {
                continue;
            }
            let Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) =
                source.node.properties.get("scene-captures")
            else {
                continue;
            };
            let Some(read) = request.resolve(captures) else {
                continue;
            };
            if read.attachment == CaptureAttachment::Stencil
                && !wanted.stencil_inputs.contains(reference)
            {
                continue;
            }
            Some(read)
        } else {
            None
        };
        producers.insert(reference, name);
        let request = requests.entry(name).or_insert_with(|| {
            let dependencies = source_references(source.node, source.layout, augment_slots);
            OutputRequests {
                dependencies: wanted.dependencies(dependencies, &mut pending),
                ..Default::default()
            }
        });
        if let Some(read) = capture {
            let dependencies =
                capture_item_dependencies(source.node, vec![read.clone()], augment_slots);
            request
                .dependencies
                .extend(wanted.dependencies(dependencies, &mut pending));
            request.captures.push((reference, read));
        } else {
            request.color = true;
        }
    }
    let native = wanted
        .names
        .iter()
        .copied()
        .filter(|name| name.starts_with(NATIVE_TEXTURE_PREFIX) && !sources.contains_key(name))
        .map(|name| (name, wanted.displays.contains(name)))
        .collect();
    let indices: BTreeMap<_, _> = requests
        .keys()
        .enumerate()
        .map(|(index, name)| (*name, index))
        .collect();
    let dependencies: Vec<Vec<_>> = requests
        .values()
        .map(|request| {
            request
                .dependencies
                .iter()
                .filter_map(|name| indices.get(producers.get(name)?).copied())
                .collect()
        })
        .collect();
    let mut ordered: Vec<_> = requests
        .into_iter()
        .map(|(name, mut request)| {
            let source = sources.remove(name).flatten()?;
            request.captures.sort_unstable_by_key(|(alias, _)| *alias);
            Some(ScheduledSource {
                name,
                color: request.color || !source.node.scene_texture_only(),
                source,
                aliases: request
                    .captures
                    .into_iter()
                    .map(|(reference, read)| {
                        let sampleable = read.attachment != CaptureAttachment::Stencil;
                        CaptureOutput {
                            reference,
                            read,
                            display: sampleable && wanted.displays.contains(reference),
                            sampled: sampleable && wanted.sampled_captures.contains(reference),
                        }
                    })
                    .collect(),
                dependencies: request.dependencies,
            })
        })
        .collect();
    let ordered = capture_postorder(ordered.len(), |source, index| {
        dependencies[source].get(index).copied()
    })
    .into_iter()
    .filter_map(|index| ordered[index].take())
    .collect();
    TextureSchedule {
        lighting: wanted.lighting,
        sources: ordered,
        native,
    }
}

pub(super) fn visit<'a>(
    node: &'a Node,
    layout: &'a LayoutNode,
    path: &mut Vec<usize>,
    feature: SceneFeature,
    apply: &mut impl FnMut(&'a Node, &'a LayoutNode, &[usize]),
) {
    if !layout.visible || !node.contains_scene_feature(feature) {
        return;
    }
    apply(node, layout, path);
    for (index, child, placed) in layout.children_in_paint_order(node) {
        path.push(index);
        visit(child, placed, path, feature, apply);
        path.pop();
    }
}

impl Renderer {
    /// Prepare offscreen textures and report changes to ordinary or native sources.
    /// Named attachment changes are recorded individually for window damage.
    pub(crate) fn prepare_scene_item_textures(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<bool, String> {
        self.prepare_item_textures(root, layout, frame, None)
    }

    pub(crate) fn prepare_sync_canvas_textures(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        drawing: &Node,
        overrides: &[Node],
    ) -> Result<bool, String> {
        self.prepare_item_textures(root, layout, frame, Some((drawing, overrides)))
    }

    fn prepare_item_textures<'a>(
        &mut self,
        root: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        requested: Option<(&'a Node, &'a [Node])>,
    ) -> Result<bool, String> {
        // Isolated Canvas snapshots sample the producers of the full scene.
        // Their temporary root deliberately has no producer nodes of its own.
        if self.canvas_tiles.synchronous {
            return Ok(false);
        }
        let mut cache = std::mem::take(&mut self.scene_item_textures);
        let inline = self.inline_target.take();
        let result =
            self.capture_scene_item_textures(root, layout, frame, &mut cache, None, requested);
        self.inline_target = inline;
        self.scene_item_textures = cache;
        // A requested capture prepares only the texture subset used by its drawing.
        self.canvas_texture_scene = (result.is_ok() && requested.is_none())
            .then(|| (root.snapshot_identity(), frame.scale));
        result
    }

    fn capture_scene_item_textures<'a>(
        &mut self,
        root: &'a Node,
        layout: &'a LayoutNode,
        frame: PaintFrame<'_>,
        cache: &mut ItemTextures,
        fallback: Option<&ItemTextureViews>,
        requested: Option<(&'a Node, &'a [Node])>,
    ) -> Result<bool, String> {
        use SceneFeature::SceneTextureSource;

        let augment_slots = super::material::augment_texture_slots(
            &self.device,
            super::material::BASE_MATERIAL_TEXTURES,
        );
        let mut wanted = TextureReferences::default();
        let mut pending_drawings = Vec::new();
        if let Some((drawing, overrides)) = requested {
            collect_canvas_references(drawing, &mut wanted);
            for source in overrides {
                collect_canvas_references(source, &mut wanted);
            }
            for name in overrides.iter().filter_map(Node::scene_texture_source) {
                wanted.names.remove(name);
                wanted.displays.remove(name);
            }
        } else if root.contains_scene_feature(SceneTextureSource) || native::has_providers() {
            collect_visible_references(root, layout, &mut wanted, augment_slots);
            collect_pending_canvas_drawings(root, layout, true, &mut pending_drawings);
            for drawing in &pending_drawings {
                collect_canvas_references(drawing, &mut wanted);
            }
        }
        let mut sources = BTreeMap::new();
        if !wanted.names.is_empty() {
            visit(
                root,
                layout,
                &mut Vec::new(),
                SceneTextureSource,
                &mut |node, layout, path| {
                    if let Some(name) = node.scene_texture_source() {
                        let source = Source {
                            node,
                            layout,
                            path: path.to_vec(),
                        };
                        sources
                            .entry(name)
                            .and_modify(|value| *value = None)
                            .or_insert(Some(source));
                    }
                },
            );
        }
        let schedule = prepare_order(sources, wanted, augment_slots);
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if self.backend == wgpu::Backend::Gl
            && (!schedule.native.is_empty()
                || schedule.sources.iter().any(|item| {
                    let node = item.source.node;
                    xrack_runtime::canvas_drawing_start(node).is_none()
                        && node.contains_scene_feature(SceneFeature::SceneViewport)
                }))
        {
            return Err("Canvas WebGL readback cannot sample native or 3D GPU textures".into());
        }
        let mut previous = std::mem::take(&mut cache.current);
        let changed = std::mem::take(&mut cache.reset);
        let result = self.update_scene_item_textures(
            root,
            frame,
            cache,
            &mut previous,
            schedule,
            changed,
            fallback,
        );
        if result.is_err() {
            cache.reset = true;
        }
        result
    }

    fn update_scene_item_textures(
        &mut self,
        root: &Node,
        frame: PaintFrame<'_>,
        cache: &mut ItemTextures,
        previous: &mut BTreeMap<String, Capture>,
        TextureSchedule {
            sources,
            native,
            lighting,
        }: TextureSchedule<'_>,
        reset: bool,
        fallback: Option<&ItemTextureViews>,
    ) -> Result<bool, String> {
        cache.source_changes.clear();
        let mut budget = MAX_BYTES;
        let mut previous_viewports = std::mem::take(&mut cache.viewports);
        let mut previous_captures = std::mem::take(&mut cache.captures);
        cache.capture_changes.clear();
        let mut staged_views = false;
        let source_frame = PaintFrame {
            damage: None,
            transitions: None,
            cleared_background: None,
            indicator_phase: None,
            prepared_layout: None,
            ..frame
        };
        // Reserve each ordinary capture first. An optional mip chain must
        // not evict a different named panel.
        let mut accepted = Vec::new();
        let mut admitted = 0;
        let layer_maps = lighting.plan(
            &sources,
            frame.scale,
            self.device.limits().max_texture_dimension_2d,
            cache.lighting_bytes,
        );
        for mut scheduled in sources {
            if let Some(map) = layer_maps.get(scheduled.name).copied() {
                accepted.push((scheduled, map.size, COLOR_FORMAT, Some(map)));
                continue;
            }
            if admitted == MAX_SOURCES {
                continue;
            }
            let source = &scheduled.source;
            let size = if source.node.kind == ItemKind::SceneView3D {
                let (_, content, _) = scene_view_content(source.node, source.layout.bounds);
                let scale = source.layout.world_transform().max_scale() * frame.scale;
                if content.width <= 0.0
                    || content.height <= 0.0
                    || !scale.is_finite()
                    || scale <= 0.0
                {
                    continue;
                }
                super::texture_extent(
                    source.node,
                    [content.width, content.height].map(|edge| (edge * scale).ceil() as u32),
                    self.device.limits().max_texture_dimension_2d,
                )
            } else {
                if xrack_runtime::canvas_drawing_start(source.node).is_none()
                    && source
                        .node
                        .contains_scene_feature(SceneFeature::SceneViewport)
                {
                    continue;
                }
                let bounds =
                    xrack_layout::canvas_viewport_bounds(source.node, source.layout.bounds)
                        .unwrap_or(source.layout.bounds);
                [bounds.width, bounds.height].map(|edge| ((edge * frame.scale).ceil() + 1.0) as u32)
            };
            if !size
                .iter()
                .all(|&edge| (2..=MAX_EDGE as u32).contains(&edge))
            {
                continue;
            }
            let (format, bytes) = if source.node.kind == ItemKind::SceneView3D {
                let format = viewport_format(&self.device, source.node);
                (format, viewport_bytes(size, format))
            } else {
                (COLOR_FORMAT, crate::transient_textures::bytes(size))
            };
            let color_bytes = if scheduled.color { bytes } else { 0 };
            if color_bytes <= budget {
                let color_slots = usize::from(scheduled.color);
                scheduled
                    .aliases
                    .truncate(MAX_SOURCES - admitted - color_slots);
                admitted += color_slots + scheduled.aliases.len();
                if scheduled.color || !scheduled.aliases.is_empty() {
                    accepted.push((scheduled, size, format, None));
                    budget -= color_bytes;
                }
            }
        }
        let mut previous_native = std::mem::take(&mut cache.native);
        for (name, display) in native {
            if fallback.is_some_and(|views| views.contains_key(name)) {
                continue;
            }
            if cache.native.len() + admitted == MAX_SOURCES {
                break;
            }
            let Some(producer) = native::producer(name) else {
                continue;
            };
            let previous = previous_native.remove(name);
            let had_previous = previous.is_some();
            let Some((plan, bytes)) =
                producer.plan(&self.device, previous.as_ref(), display, budget)
            else {
                if had_previous {
                    cache.source_changes.insert(name.to_owned());
                }
                continue;
            };
            if let Some((texture, updated)) = native::NativeTexture::update(
                self,
                &producer,
                plan,
                previous,
                &mut cache.next_allocation,
            ) {
                budget -= bytes;
                cache.native.insert(name.to_owned(), texture);
                if updated {
                    cache.source_changes.insert(name.to_owned());
                }
            } else {
                if had_previous {
                    cache.source_changes.insert(name.to_owned());
                }
            }
        }
        cache.source_changes.extend(previous_native.into_keys());
        for (
            ScheduledSource {
                name,
                source:
                    Source {
                        node,
                        layout,
                        mut path,
                    },
                color,
                aliases,
                dependencies: references,
            },
            size,
            format,
            layer_map,
        ) in accepted
        {
            let mut wants_mips = false;
            if color && node.boolean("texture-mipmaps", false) {
                let bytes = chain_bytes(size, format);
                wants_mips = bytes <= budget;
                if wants_mips {
                    budget -= bytes;
                }
            }
            let mut item_versions = ItemTextureVersions::default();
            if node.kind == ItemKind::SceneView3D || !references.is_empty() {
                // Publish only producers already recorded in this frame. A
                // back edge, including a self reference, sees a missing input.
                staged_views = true;
                let dependencies: ItemTextureViews = references
                    .into_iter()
                    .filter_map(|name| {
                        let view = cache.view(name).or_else(|| fallback?.get(name).cloned())?;
                        Some((name.to_owned(), view))
                    })
                    .collect();
                item_versions = ItemTextureVersions::select(&dependencies, |_| true);
                self.scene3d.set_item_textures(dependencies);
            }
            if node.kind == ItemKind::SceneView3D {
                let old = previous_viewports.remove(name);
                let reads = aliases.iter().map(|output| output.read.clone()).collect();
                let mut published = CaptureViews::new();
                let output = self.capture_viewport_output(
                    root,
                    node,
                    layout,
                    &path,
                    (size, format),
                    frame,
                    SceneOutput::Export {
                        color,
                        reads: &reads,
                        captures: &mut published,
                    },
                )?;
                for CaptureOutput {
                    reference,
                    read,
                    display,
                    sampled,
                } in aliases
                {
                    let previous = previous_captures.remove(reference);
                    let had_previous = previous.is_some();
                    let prepared = published.get(&read).cloned().and_then(|raw| {
                        outputs::PublishedCapture::prepare(
                            self,
                            raw,
                            read.attachment,
                            (display, sampled, budget),
                            previous,
                            &mut cache.next_allocation,
                        )
                    });
                    let updated = if let Some((capture, updated, bytes)) = prepared {
                        budget -= bytes;
                        cache.captures.insert(reference.to_owned(), capture);
                        updated
                    } else {
                        had_previous
                    };
                    if updated {
                        cache.capture_changes.insert(reference.to_owned());
                    }
                }
                let Some(output) = output else {
                    if old.is_some() {
                        cache.source_changes.insert(name.to_owned());
                    }
                    continue;
                };
                self.scene_texture_sizes.record(
                    node,
                    [output.texture.width(), output.texture.height()],
                    true,
                );
                let mut capture = match old {
                    Some(old)
                        if old.output.revision == output.revision
                            && old.output.texture == output.texture
                            && old.mipmaps.is_some() == wants_mips =>
                    {
                        self.scene3d.stats.item_texture_reuses += 1;
                        old
                    }
                    old => {
                        cache.source_changes.insert(name.to_owned());
                        self.scene3d.stats.item_texture_captures += 1;
                        let (existing_view, old_mipmaps) = old.map_or((None, None), |old| {
                            (
                                (old.output.texture == output.texture)
                                    .then_some((old.allocation, old.view)),
                                old.mipmaps,
                            )
                        });
                        let (allocation, view) = existing_view.unwrap_or_else(|| {
                            cache.next_allocation = cache.next_allocation.wrapping_add(1).max(1);
                            (
                                cache.next_allocation,
                                output.texture.create_view(&Default::default()),
                            )
                        });
                        let mipmaps = wants_mips.then(|| {
                            let chain = old_mipmaps
                                .filter(|chain| {
                                    chain.size == size
                                        && chain.format == format
                                        && !chain.image.is_pinned()
                                })
                                .unwrap_or_else(|| {
                                    self.scene3d.stats.item_texture_mip_allocations += 1;
                                    MipChain::new(
                                        &self.device,
                                        size,
                                        format,
                                        &mut cache.next_allocation,
                                    )
                                });
                            chain.refresh(self, &view);
                            chain
                        });
                        ViewportCapture {
                            path: Vec::new(),
                            output,
                            allocation,
                            view,
                            mipmaps,
                        }
                    }
                };
                capture.path = path;
                cache.viewports.insert(name.to_owned(), capture);
                continue;
            }
            let source_scale = layer_map.map_or(frame.scale, |map| map.scale);
            let feedback = Feedback::within(frame.input, &path);
            let drawing = crate::items::canvas::canvas_drawing_only(node);
            let node = drawing.as_ref();
            let capture = match previous.remove(name) {
                Some(old)
                    if old.scale == source_scale
                        && old.palette == frame.theme
                        && old.feedback == feedback
                        && old.item_versions == item_versions
                        && old.mipmaps.is_some() == wants_mips
                        && (old.source.shares_storage_with(node) || old.source == *node)
                        && old.layout == *layout =>
                {
                    self.scene3d.stats.item_texture_reuses += 1;
                    old
                }
                old => {
                    let local_canvas = (xrack_runtime::canvas_drawing_start(node).is_some()
                        && !node.scene_texture_only())
                    .then(|| self.layout_canvas_texture(node, layout));
                    let (drawing, placed) = local_canvas
                        .as_ref()
                        .map_or((node, layout), |(node, layout)| (node, layout));
                    let Some(texture) = self.capture_admitted_item(
                        xrack_layout::canvas_viewport_bounds(drawing, placed.bounds)
                            .unwrap_or(placed.bounds),
                        source_scale,
                        layer_map.map(lighting::Map::bytes),
                        old.as_ref()
                            .filter(|capture| !capture.image.is_pinned())
                            .map(|capture| &capture.texture),
                        |renderer| {
                            renderer.paint_subtree(
                                drawing,
                                placed,
                                &mut path,
                                PaintFrame {
                                    scale: source_scale,
                                    ..source_frame
                                },
                                false,
                            )
                        },
                    )?
                    else {
                        if old.is_some() {
                            cache.source_changes.insert(name.to_owned());
                        }
                        continue;
                    };
                    cache.source_changes.insert(name.to_owned());
                    let (image, old_mipmaps) = old.map_or((None, None), |entry| {
                        (
                            (entry.texture == texture).then_some(entry.image),
                            entry.mipmaps,
                        )
                    });
                    let image = image.unwrap_or_else(|| {
                        self.scene3d.stats.item_texture_allocations += 1;
                        ItemImage::new(&texture, &mut cache.next_allocation)
                    });
                    let mipmaps = wants_mips.then(|| {
                        let size = [texture.width(), texture.height()];
                        let chain = old_mipmaps
                            .filter(|chain| {
                                chain.size == size
                                    && chain.format == format
                                    && !chain.image.is_pinned()
                            })
                            .unwrap_or_else(|| {
                                self.scene3d.stats.item_texture_mip_allocations += 1;
                                MipChain::new(
                                    &self.device,
                                    size,
                                    format,
                                    &mut cache.next_allocation,
                                )
                            });
                        chain.refresh(self, &image.view);
                        chain
                    });
                    self.scene3d.stats.item_texture_captures += 1;
                    if layer_map.is_some() {
                        self.scene3d.stats.lit_layer_texels +=
                            u64::from(texture.width()) * u64::from(texture.height());
                    }
                    Capture {
                        source: node.clone(),
                        layout: layout.clone(),
                        scale: source_scale,
                        palette: frame.theme,
                        feedback,
                        texture,
                        image,
                        mipmaps,
                        revision: cache.revision.wrapping_add(1).max(1),
                        item_versions,
                    }
                }
            };
            cache.current.insert(name.to_owned(), capture);
        }
        cache.capture_changes.extend(previous_captures.into_keys());
        let published_changed = !cache.capture_changes.is_empty();
        if published_changed {
            self.retained_layers
                .invalidate_feature_layers(&mut self.canvas, SceneFeature::SceneViewport);
        }
        cache.source_changes.extend(previous.keys().cloned());
        cache.source_changes.extend(previous_viewports.into_keys());
        let changed = reset || !cache.source_changes.is_empty();
        cache.full_invalidation = reset;
        if changed || published_changed {
            cache.revision = cache.revision.wrapping_add(1).max(1);
        }
        if changed || published_changed || staged_views {
            self.scene3d.set_item_textures(cache.views());
        }
        Ok(changed)
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn canvas_viewport_sources(&self, drawing: &Node) -> Option<Vec<Node>> {
        fn detach(node: &Node) -> Node {
            Node::builder(node.kind, None)
                .inputs_from(node)
                .children(node.children.iter().map(detach))
                .build()
        }
        let mut references = TextureReferences::default();
        collect_canvas_references(drawing, &mut references);
        let mut pending = references
            .names
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        let mut sources = Vec::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            // Native textures, scene viewports and their custom renderers are
            // allocated on the original GPU device and cannot be transferred.
            let capture = self.scene_item_textures.current.get(&name)?;
            let source = &capture.source;
            if source.contains_scene_feature(SceneFeature::SceneViewport)
                || source.contains_scene_feature(SceneFeature::CustomItem)
            {
                return None;
            }
            let mut refs = TextureReferences::default();
            collect_canvas_references(source, &mut refs);
            pending.extend(refs.names.into_iter().map(str::to_owned));
            let mut frozen = detach(source);
            let bounds = xrack_layout::canvas_viewport_bounds(source, capture.layout.bounds)
                .unwrap_or(capture.layout.bounds);
            for (key, value) in [
                ("x", 0.0),
                ("y", 0.0),
                ("width", bounds.width),
                ("height", bounds.height),
            ] {
                frozen.write_input(key, xrack_runtime::Length(f64::from(value)));
            }
            frozen.write_input(
                "layout-direction",
                capture
                    .layout
                    .layout_direction_override()
                    .unwrap_or_default(),
            );
            frozen.write_input("texture-only", true);
            sources.push(frozen);
        }
        Some(sources)
    }

    /// Pin the exact source versions sampled by the first tile until the
    /// remaining tiles finish. Later frame producers can write new allocations.
    pub(crate) fn freeze_canvas_item_textures(&self, window: &Node) -> FrozenItemTextures {
        let mut references = TextureReferences::default();
        collect_canvas_references(window, &mut references);
        let views = self
            .scene3d
            .item_textures
            .iter()
            .filter(|(name, _)| references.names.contains(name.as_str()))
            .map(|(name, view)| (name.clone(), view.clone()))
            .collect();
        FrozenItemTextures::from_views(views)
    }

    pub(crate) fn with_frozen_canvas_textures<T>(
        &mut self,
        sources: &FrozenItemTextures,
        render: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let previous = std::mem::replace(&mut self.scene3d.item_textures, sources.views.clone());
        let result = render(self);
        self.scene3d.item_textures = previous;
        result
    }

    pub(crate) fn with_canvas_snapshot_sources<T>(
        &mut self,
        window: &Node,
        sources: &[Node],
        source_scale: f32,
        render: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        if sources.is_empty() {
            return render(self);
        }
        let mut names = BTreeSet::new();
        for source in sources {
            let name = source
                .scene_texture_source()
                .ok_or("Canvas snapshot source has no output texture")?;
            if !names.insert(name) {
                return Err(format!("duplicate Canvas snapshot source `{name}`"));
            }
        }
        let previous = self.scene3d.item_textures.clone();
        let mut textures = (*previous).clone();
        textures.retain(|name, _| !names.contains(name.as_str()));
        let mut root = window.clone();
        root.extend_children(sources.iter().cloned());
        let extent = |property| {
            root.children
                .iter()
                .filter_map(|child| child.length(property))
                .fold(root.length(property).unwrap_or(1.0), f32::max)
        };
        let viewport = xrack_layout::Size::new(extent("width"), extent("height"));
        for (name, value) in [("width", viewport.width), ("height", viewport.height)] {
            root.write_input(name, xrack_runtime::Length(f64::from(value)));
        }
        let input = Interaction::default();
        self.text.set_window(window);
        let layout = self.layout_with_input(&root, viewport, &input);
        let frame = PaintFrame {
            input: &input,
            scale: source_scale,
            theme: self.palette(window),
            transitions: None,
            indicator_phase: None,
            cleared_background: None,
            damage: None,
            prepared_layout: None,
        };
        let mut cache = ItemTextures::default();
        let result = self.capture_scene_item_textures(
            &root,
            &layout,
            frame,
            &mut cache,
            Some(&textures),
            None,
        );
        let rendered = result.and_then(|_| {
            let mut wanted = TextureReferences::default();
            collect_canvas_references(window, &mut wanted);
            let captured = cache.views();
            if let Some(name) = wanted
                .names
                .into_iter()
                .find(|name| names.contains(name) && !captured.contains_key(*name))
            {
                return Err(format!("could not render Canvas snapshot source `{name}`"));
            }
            textures.extend(captured);
            self.scene3d.set_item_textures(textures);
            render(self)
        });
        self.scene3d.item_textures = previous;
        rendered
    }

    fn capture_viewport_output(
        &mut self,
        root: &Node,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        (pixels, format): ([u32; 2], wgpu::TextureFormat),
        frame: PaintFrame<'_>,
        output_mode: SceneOutput<'_>,
    ) -> Result<Option<ViewOutput>, String> {
        let scale = frame.scale;
        let mut scope = [None, None];
        let mut ancestor = root;
        for &slot in path {
            let Some(child) = ancestor.child_at(slot) else {
                return Ok(None);
            };
            ancestor = child;
            scope[0] = child.routing_row_key().or(scope[0]);
            scope[1] = child.dynamic_mount_key().or(scope[1]);
        }
        let (camera, content, scissor) = scene_view_content(node, layout.bounds);
        let logical = [content.width, content.height];
        self.render_scene_output(
            node,
            PaintContext {
                bounds: content,
                scale,
                data: "",
                revision: 0,
            },
            camera,
            Owner {
                path,
                generation: self.scene_generation,
                scope,
                id: node.element_id(),
                capture: None,
                logical_size: logical,
                revision: node.int("scene-effect-history-revision").unwrap_or(0),
            },
            ViewSize {
                pixels,
                logical,
                scissor,
                format,
            },
            scale * layout.world_transform().max_scale(),
            (layout, frame),
            output_mode,
        )
    }
}

#[test]
fn retained_images_follow_only_changed_producers() {
    let mut textures = ItemTextures::default();
    let mut panel = Node::new("Rectangle", None);
    let mut image = Node::new("Image", None);
    image.write_input("texture-input", String::from("minimap"));
    panel.push_child(image);
    textures.source_changes.insert("inventory".into());
    assert!(!textures.affects_images(&panel));
    textures.source_changes.insert("minimap".into());
    assert!(textures.affects_images(&panel));
    textures.source_changes.clear();
    textures.capture_changes.insert("minimap".into());
    assert!(textures.affects_images(&panel));
    textures.clear();
    assert!(textures.affects_images(&panel));
}
