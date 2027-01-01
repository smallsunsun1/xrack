use super::{
    ItemView, Node, NodeChanges, SceneFeature,
    rules::{Comparison, HeightPolicy, ItemRules, Key},
};
use crate::{ItemKind, MediaFrame, PropertyId as Id, scene::canvas::CanvasReplay};
use xrack_syntax::item_schema::PropertyEffect;

pub struct Rectangle;
pub struct Media;
pub struct Image {
    pub animated: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CanvasViewState {
    pub(crate) replay: Option<CanvasReplay>,
}
impl CanvasViewState {
    pub(super) const EMPTY: &'static Self = &Self { replay: None };
}
impl ItemView<CanvasViewState> for Rectangle {
    fn changes<const FULL: bool>(a: &CanvasViewState, b: &CanvasViewState) -> NodeChanges {
        // A replay can carry an alternate visible command subtree.
        NodeChanges::geometry(a != b)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaViewState {
    pub frame: Option<MediaFrame>,
}
impl MediaViewState {
    pub(super) const EMPTY: &'static Self = &Self { frame: None };
}
impl ItemView<MediaViewState> for Media {
    fn changes<const FULL: bool>(a: &MediaViewState, b: &MediaViewState) -> NodeChanges {
        NodeChanges {
            paint: FULL && a.frame != b.frame,
            ..Default::default()
        }
    }
}

pub enum Text {
    Plain,
    Label,
    Styled,
}
pub struct Camera2D;
pub struct Area2D;
pub struct SceneView3D;
pub struct CustomRender;
pub(super) struct Spatial;

impl Text {
    pub(super) fn fixed(c: &Comparison<'_>) -> bool {
        let plain = |n: &Node| {
            n.children.is_empty()
                && matches!(
                    n.properties.get(Id::TEXT),
                    None | Some(crate::PropertyRef::String(_))
                )
        };
        c.parent.is_none_or(ItemKind::supports_fixed_children)
            && plain(c.before)
            && plain(c.after)
            && c.fixed_pair(PropertyEffect::FixedText)
    }
}
impl ItemRules for Text {
    fn height(&self) -> HeightPolicy {
        HeightPolicy::Independent
    }
    fn features(&self, node: &Node) -> u32 {
        if node.link_document().is_some() {
            SceneFeature::TextLinks as u32
        } else {
            0
        }
    }
    fn feature_input(&self, id: Id) -> bool {
        id == Id::TEXT
    }
}

fn texture_input_features(node: &Node) -> u32 {
    if node.sampled_texture_inputs().next().is_some() {
        SceneFeature::SceneImageTexture as u32
    } else {
        0
    }
}

impl ItemRules for Image {
    fn height(&self) -> HeightPolicy {
        HeightPolicy::Independent
    }
    fn features(&self, node: &Node) -> u32 {
        texture_input_features(node)
    }
    fn feature_input(&self, id: Id) -> bool {
        id == Id::TEXTURE_INPUT
    }
    fn measure(&self, c: &Comparison<'_>, key: Key, _: PropertyEffect) -> Option<bool> {
        let image = matches!(c.before.kind, ItemKind::Image | ItemKind::AnimatedImage)
            && c.before.kind == c.after.kind;
        match key.id() {
            Some(Id::SOURCE) if image => Some(
                !c.fixed_pair(PropertyEffect::FixedImage)
                    && c.before.image_size(Id::SOURCE) != c.after.image_size(Id::SOURCE),
            ),
            Some(Id::FRAME_INDEX | Id::FLIP_X | Id::FLIP_Y)
                if c.before.kind == ItemKind::Sprite2D =>
            {
                Some(false)
            }
            Some(Id::CURRENT_FRAME) if self.animated && image => Some(false),
            Some(Id::COLORIZE) if image => Some(false),
            _ => None,
        }
    }
}

impl Node {
    /// Naming a texture-only rectangle removes it from its parent's flow.
    pub(crate) fn texture_source_affects_layout(&self) -> bool {
        self.boolean(Id::TEXTURE_ONLY, false)
    }
}

impl ItemRules for Rectangle {
    fn height(&self) -> HeightPolicy {
        HeightPolicy::Independent
    }
    fn features(&self, n: &Node) -> u32 {
        if n.scene_texture_source().is_some() {
            SceneFeature::SceneTextureSource as u32
        } else {
            0
        }
    }
    fn feature_input(&self, id: Id) -> bool {
        id == Id::TEXTURE_SOURCE
    }
    fn measure(&self, c: &Comparison<'_>, key: Key, _: PropertyEffect) -> Option<bool> {
        match key.id() {
            Some(Id::TEXTURE_SOURCE)
                if c.before.texture_source_affects_layout()
                    || c.after.texture_source_affects_layout() =>
            {
                Some(true)
            }
            Some(
                Id::DROP_SHADOW_BLUR
                | Id::DROP_SHADOW_COLOR
                | Id::DROP_SHADOW_OFFSET_X
                | Id::DROP_SHADOW_OFFSET_Y
                | Id::DROP_SHADOW_SPREAD
                | Id::INNER_SHADOW_BLUR
                | Id::INNER_SHADOW_COLOR
                | Id::INNER_SHADOW_OFFSET_X
                | Id::INNER_SHADOW_OFFSET_Y
                | Id::INNER_SHADOW_SPREAD,
            ) => Some(false),
            _ => None,
        }
    }
}

impl ItemRules for CustomRender {
    fn features(&self, node: &Node) -> u32 {
        texture_input_features(node)
    }
    fn feature_input(&self, id: Id) -> bool {
        matches!(id, Id::TEXTURE_INPUT | Id::TEXTURE_INPUTS)
    }
}

impl ItemRules for Camera2D {
    fn measure(&self, c: &Comparison<'_>, key: Key, _: PropertyEffect) -> Option<bool> {
        (c.scope.ignores_transform()
            && matches!(
                key.id(),
                Some(Id::CENTER | Id::ZOOM | Id::ROTATION | Id::LIMIT_MIN | Id::LIMIT_MAX)
            ))
        .then_some(false)
    }
}

impl ItemRules for Area2D {
    fn features(&self, _: &Node) -> u32 {
        SceneFeature::Area2D as u32
    }
}

fn model_bounds(node: &Node, property: Id) -> u32 {
    // A live geometry target can subscribe after this snapshot was cached.
    if matches!(node.properties.get(property), Some(crate::PropertyRef::SceneObjects(model))
        if !model.model_bounds_targets().is_empty())
        || (node.kind == ItemKind::Model3D && node.geometry_targets().next().is_some())
    {
        SceneFeature::ModelBoundsObservation as u32
    } else {
        0
    }
}

impl ItemRules for Spatial {
    fn features(&self, node: &Node) -> u32 {
        model_bounds(node, Id::SCENE_MODEL)
    }
    fn feature_input(&self, id: Id) -> bool {
        id == Id::SCENE_MODEL
    }
}

impl ItemRules for SceneView3D {
    fn features(&self, node: &Node) -> u32 {
        SceneFeature::SceneViewport as u32
            | Rectangle.features(node)
            | model_bounds(node, Id::MODEL)
    }
    fn feature_input(&self, id: Id) -> bool {
        id == Id::MODEL || Rectangle.feature_input(id)
    }
    fn measure(&self, c: &Comparison<'_>, key: Key, effect: PropertyEffect) -> Option<bool> {
        if key.id() == Some(Id::RENDER_MODE) && effect == PropertyEffect::WindowLayer {
            return Some(
                matches!(
                    c.parent,
                    Some(ItemKind::Window | ItemKind::ApplicationWindow)
                ) && c.before.scene_view_render_mode().window_layer()
                    != c.after.scene_view_render_mode().window_layer(),
            );
        }
        if key.id() == Some(Id::TEXTURE_SOURCE) {
            return Rectangle.measure(c, key, effect);
        }
        None
    }
}

pub struct InlineRepeat;

/// Encoding hint for this repeat snapshot. Rendering still verifies the rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepeatViewState {
    pub translation_sample: Option<std::rc::Rc<crate::TranslationSample>>,
}
impl RepeatViewState {
    pub(super) const EMPTY: &'static Self = &Self {
        translation_sample: None,
    };
}
impl ItemView<RepeatViewState> for InlineRepeat {
    fn changes<const FULL: bool>(a: &RepeatViewState, b: &RepeatViewState) -> NodeChanges {
        let paint = FULL
            && match (&a.translation_sample, &b.translation_sample) {
                (Some(x), Some(y)) => !std::rc::Rc::ptr_eq(x, y) && x != y,
                (None, None) => false,
                _ => true,
            };
        NodeChanges {
            paint,
            ..NodeChanges::default()
        }
    }
}
