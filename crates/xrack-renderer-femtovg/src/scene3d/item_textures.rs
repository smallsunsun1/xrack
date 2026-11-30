//! Offscreen captures of window-local 2D sources used by materials and effects.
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
    CAPTURE_TEXTURE_PREFIX, NATIVE_TEXTURE_PREFIX, Node, SceneFeature, SharedNodeIdentity, Value,
    scene_effect::{CaptureAttachment, CaptureRead, CaptureRenderables},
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
pub(crate) struct ItemTextureVersions([[u64; 2]; MAX_SOURCES]);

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
    matches!(node.properties.get("particle-instance-models"), Some(Value::SceneParticleInstanceModels(models))
        if !models.is_empty())
        && super::particles::has_active_emitters(node)
}

fn model_mesh_data(node: &Node) -> impl Iterator<Item = &MeshData> {
    let objects = match node.properties.get("model") {
        Some(Value::SceneObjects(model)) => Some(model.iter()),
        _ => None,
    };
    let particles = match node.properties.get("particle-emitters") {
        Some(Value::SceneParticleEmitters(emitters))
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

pub(super) struct FrozenItemTextures {
    pub views: Arc<ItemTextureViews>,
    _readers: Vec<Arc<()>>,
    _captures: Vec<Arc<CaptureAllocation>>,
}

impl FrozenItemTextures {
    pub fn new(views: &ItemTextureViews) -> Self {
        Self {
            views: Arc::new(views.clone()),
            _readers: views
                .values()
                .filter_map(|view| view.readers.upgrade())
                .collect(),
            _captures: views
                .values()
                .filter_map(|view| view.capture.as_ref()?.1.pin())
                .collect(),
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
    current: BTreeMap<String, Capture>,
    viewports: BTreeMap<String, ViewportCapture>,
    native: BTreeMap<String, native::NativeTexture>,
    captures: BTreeMap<String, outputs::PublishedCapture>,
    capture_changes: BTreeSet<String>,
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
struct Feedback {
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
    fn within(input: &Interaction, path: &[usize]) -> Self {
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
    }

    pub(crate) fn capture_changes(&self) -> &BTreeSet<String> {
        &self.capture_changes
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
    if let Some(Value::SceneEffects(effects)) = node.properties.get("scene-effects") {
        references.sampled(effects.item_sources());
    }
    let mut roots = Vec::new();
    if !node.scene_internal_passes_disabled() {
        extension_item_dependencies(
            node.strings("render-extensions"),
            &mut references,
            &mut roots,
        );
    }
    if let Some(Value::SceneCaptures(captures)) = node.properties.get("scene-captures") {
        if !roots.is_empty()
            || captures.values().any(|capture| {
                capture.effects.is_some()
                    || capture.override_material.is_some()
                    || !capture.render_extensions.is_empty()
                    || capture
                        .subpasses
                        .iter()
                        .any(|pass| pass.override_material.is_some())
                    || capture
                        .inputs
                        .iter()
                        .any(|read| is_published_attachment(&read.name, read.attachment))
            })
            || captures
                .values()
                .filter_map(|capture| capture.augment.as_ref())
                .any(|augment| {
                    augment
                        .item_sources(augment.textures.len())
                        .next()
                        .is_some()
                })
        {
            roots.extend(super::composite_input::capture_reads(node).iter().cloned());
            if let Some(Value::SceneEffects(effects)) = node.properties.get("scene-effects") {
                roots.extend(effects.capture_sources().cloned());
            }
            roots.extend(
                model_mesh_data(node).flat_map(|mesh| mesh.capture_sources().iter().cloned()),
            );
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
        && !matches!(node.properties.get("scene-captures"), Some(Value::SceneCaptures(captures))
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
    names: BTreeSet<&'a str>,
    displays: BTreeSet<&'a str>,
    sampled_captures: BTreeSet<&'a str>,
    stencil_inputs: BTreeSet<&'a str>,
}

impl<'a> TextureReferences<'a> {
    fn sampled(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names {
            self.names.insert(name);
            if name.starts_with(CAPTURE_TEXTURE_PREFIX) {
                self.sampled_captures.insert(name);
            }
        }
    }

    fn extend(&mut self, other: Self) {
        self.names.extend(other.names);
        self.displays.extend(other.displays);
        self.sampled_captures.extend(other.sampled_captures);
        self.stencil_inputs.extend(other.stencil_inputs);
    }

    fn dependencies(&mut self, other: Self, pending: &mut Vec<&'a str>) -> BTreeSet<&'a str> {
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
    if let Some(name) = node.image_texture_input() {
        references.names.insert(name);
        if name.starts_with(NATIVE_TEXTURE_PREFIX) || name.starts_with(CAPTURE_TEXTURE_PREFIX) {
            references.displays.insert(name);
        }
    }
    if node.kind == ItemKind::SceneView3D {
        references.extend(item_references(node, augment_slots));
    }
    for (_, child, placed) in layout.children_in_paint_order(node) {
        collect_visible_references(child, placed, references, augment_slots);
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
    for (_, child, placed) in layout.children_in_paint_order(node) {
        collect_visible_references(child, placed, &mut references, augment_slots);
    }
    references
}

struct TextureSchedule<'a> {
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

fn capture_reference(reference: &str) -> Option<(&str, CaptureRead)> {
    let (source, capture, attachment) = capture_parts(reference)?;
    Some((
        source,
        CaptureRead {
            name: Arc::from(capture),
            attachment,
        },
    ))
}

fn capture_parts(reference: &str) -> Option<(&str, &str, CaptureAttachment)> {
    let (path, attachment) = reference
        .strip_prefix(CAPTURE_TEXTURE_PREFIX)?
        .rsplit_once('/')?;
    let (source, capture) = path.rsplit_once('/')?;
    if source.is_empty() || capture.is_empty() {
        return None;
    }
    Some((
        source,
        capture,
        if attachment == "stencil" {
            CaptureAttachment::Stencil
        } else {
            CaptureAttachment::from_texture_name(attachment)?
        },
    ))
}

pub(super) fn is_published_attachment(name: &str, attachment: CaptureAttachment) -> bool {
    capture_parts(name).is_some_and(|(_, _, actual)| actual == attachment)
}

pub(super) fn published_capture<'a>(
    items: &'a ItemTextureViews,
    read: &CaptureRead,
) -> Option<&'a CapturedTexture> {
    if !is_published_attachment(&read.name, read.attachment) {
        return None;
    }
    let (attachment, capture) = items.get(read.name.as_ref())?.capture.as_ref()?;
    (*attachment == read.attachment).then_some(capture)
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
    let Some(Value::SceneCaptures(captures)) = node.properties.get("scene-captures") else {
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
                pending.extend(effects.capture_sources().cloned());
            }
            extension_item_dependencies(&capture.render_extensions, &mut references, &mut pending);
        }
        for input in capture.inputs.iter() {
            if is_published_attachment(&input.name, input.attachment) {
                references.names.insert(input.name.as_ref());
                if input.attachment == CaptureAttachment::Stencil {
                    references.stencil_inputs.insert(input.name.as_ref());
                }
            } else {
                pending.push(input.clone());
            }
        }
        for style in capture.override_material.iter().chain(
            capture
                .subpasses
                .iter()
                .filter_map(|pass| pass.override_material.as_ref()),
        ) {
            let material = style.material();
            references.sampled(material_item_sources(material));
            if let Some(shader) = &material.shader {
                pending.extend(
                    shader
                        .capture_sources(xrack_runtime::material_shader::MAX_TEXTURES)
                        .cloned(),
                );
            }
        }
        if read.attachment.material_data_slot().is_some()
            && let Some(augment) = &capture.augment
        {
            references.sampled(augment.item_sources(augment_slots));
            pending.extend(augment.capture_sources(augment_slots).cloned());
        }
    }
    references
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
        } else if let Some((name, read)) = capture_reference(reference) {
            if read.attachment == CaptureAttachment::Stencil
                && !wanted.stencil_inputs.contains(reference)
            {
                continue;
            }
            (name, Some(read))
        } else {
            continue;
        };
        let Some(source) = sources.get(name).and_then(Option::as_ref) else {
            continue;
        };
        if capture.is_some() && source.node.kind != ItemKind::SceneView3D {
            continue;
        }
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
        let mut cache = std::mem::take(&mut self.scene_item_textures);
        let inline = self.inline_target.take();
        let result = self.capture_scene_item_textures(root, layout, frame, &mut cache);
        self.inline_target = inline;
        self.scene_item_textures = cache;
        result
    }

    fn capture_scene_item_textures(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        cache: &mut ItemTextures,
    ) -> Result<bool, String> {
        use SceneFeature::SceneTextureSource;

        let augment_slots = super::material::augment_texture_slots(
            &self.device,
            super::material::BASE_MATERIAL_TEXTURES,
        );
        let mut wanted = TextureReferences::default();
        if root.contains_scene_feature(SceneTextureSource) || native::has_providers() {
            collect_visible_references(root, layout, &mut wanted, augment_slots);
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
        let mut previous = std::mem::take(&mut cache.current);
        let changed = std::mem::take(&mut cache.reset);
        let result = self.update_scene_item_textures(
            root,
            frame,
            cache,
            &mut previous,
            prepare_order(sources, wanted, augment_slots),
            changed,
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
        TextureSchedule { sources, native }: TextureSchedule<'_>,
        mut changed: bool,
    ) -> Result<bool, String> {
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
        for mut scheduled in sources {
            if admitted == MAX_SOURCES {
                break;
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
                if source
                    .node
                    .contains_scene_feature(SceneFeature::SceneViewport)
                {
                    continue;
                }
                [source.layout.bounds.width, source.layout.bounds.height]
                    .map(|edge| ((edge * frame.scale).ceil() + 1.0) as u32)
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
                    accepted.push((scheduled, size, format));
                    budget -= color_bytes;
                }
            }
        }
        let mut previous_native = std::mem::take(&mut cache.native);
        for (name, display) in native {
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
                changed |= had_previous;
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
                changed |= updated;
            } else {
                changed |= had_previous;
            }
        }
        changed |= !previous_native.is_empty();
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
                    .filter_map(|name| Some((name.to_owned(), cache.view(name)?)))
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
                    frame.scale,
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
                    let prepared = published.remove(&read).and_then(|raw| {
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
                    changed |= old.is_some();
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
                        changed = true;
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
            let feedback = Feedback::within(frame.input, &path);
            let capture = match previous.remove(name) {
                Some(old)
                    if old.scale == frame.scale
                        && old.palette == frame.theme
                        && old.feedback == feedback
                        && old.item_versions == item_versions
                        && old.mipmaps.is_some() == wants_mips
                        && old.source == *node
                        && old.layout == *layout =>
                {
                    self.scene3d.stats.item_texture_reuses += 1;
                    old
                }
                old => {
                    let Some(texture) = self.capture_scene_item(
                        layout.bounds,
                        frame.scale,
                        old.as_ref()
                            .filter(|capture| !capture.image.is_pinned())
                            .map(|capture| &capture.texture),
                        |renderer| {
                            renderer.paint_subtree(node, layout, &mut path, source_frame, false)
                        },
                    )?
                    else {
                        changed |= old.is_some();
                        continue;
                    };
                    changed = true;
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
                    Capture {
                        source: node.clone(),
                        layout: layout.clone(),
                        scale: frame.scale,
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
        changed |= !previous.is_empty() || !previous_viewports.is_empty();
        if changed || published_changed {
            cache.revision = cache.revision.wrapping_add(1).max(1);
        }
        if changed || published_changed || staged_views {
            self.scene3d.set_item_textures(cache.views());
        }
        Ok(changed)
    }

    fn capture_viewport_output(
        &mut self,
        root: &Node,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        (pixels, format): ([u32; 2], wgpu::TextureFormat),
        scale: f32,
        output_mode: SceneOutput<'_>,
    ) -> Result<Option<ViewOutput>, String> {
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
            output_mode,
        )
    }
}
