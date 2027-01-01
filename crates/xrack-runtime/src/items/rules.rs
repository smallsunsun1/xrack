//! Property comparisons rely on the intersection of the two compiler plans.
//! A family can refine that decision using the actual nodes and their parent.
use super::graphics::{Area2D, Camera2D, CustomRender, Rectangle, SceneView3D, Spatial, Text};
use super::{ComboBox, Image, Native, PageLayout, PageView, Progress, Slider, TextInput};
use crate::{ItemKind, Node, NodeChanges, PropertyId as Id, PropertyKey, UpdatePlan};
use xrack_syntax::{item_schema::PropertyEffect, property::LayoutClass};

pub(super) type Key<'a> = PropertyKey<'a>;

#[derive(Clone, Copy)]
pub(super) enum HeightPolicy {
    Independent,
    Children,
    Constrained,
}

pub(super) trait ItemRules {
    fn height(&self) -> HeightPolicy {
        HeightPolicy::Constrained
    }
    fn clipped_group(&self) -> bool {
        false
    }
    fn measure(&self, _: &Comparison<'_>, _: Key, _: PropertyEffect) -> Option<bool> {
        None
    }
    /// Extra effects of prepared, control-specific fields. Geometry and
    /// paint are still checked against the regular property declarations.
    fn input_changes(&self, _: &Comparison<'_>) -> NodeChanges {
        NodeChanges::default()
    }

    fn features(&self, _: &Node) -> u32 {
        0
    }
    fn feature_input(&self, _: Id) -> bool {
        false
    }
}

// Stateless items inherit the schema. There is no runtime dependency on the
// layout crate or mutable callback registry.
struct Basic(HeightPolicy, bool);
impl ItemRules for Basic {
    fn height(&self) -> HeightPolicy {
        self.0
    }
    fn clipped_group(&self) -> bool {
        self.1
    }
}
fn rules(kind: ItemKind) -> &'static dyn ItemRules {
    match kind {
        ItemKind::Image | ItemKind::Sprite2D => &Image { animated: false },
        ItemKind::AnimatedImage => &Image { animated: true },
        ItemKind::CustomRender => &CustomRender,
        ItemKind::CustomItem => &Native,
        ItemKind::Camera2D => &Camera2D,
        ItemKind::Rectangle => &Rectangle,
        ItemKind::SceneView3D => &SceneView3D,
        ItemKind::Node3D | ItemKind::Model3D => &Spatial,
        ItemKind::Area2D => &Area2D,
        ItemKind::Text => &Text::Plain,
        ItemKind::Label => &Text::Label,
        ItemKind::StyledText => &Text::Styled,
        ItemKind::TextArea | ItemKind::TextEdit | ItemKind::TextInput | ItemKind::LineEdit => {
            &TextInput
        }
        ItemKind::ComboBox => &ComboBox,
        ItemKind::Slider => &Slider { interval: false },
        ItemKind::ProgressIndicator => &Progress,
        ItemKind::StackView => &PageView(PageLayout::Stack),
        ItemKind::SwipeView => &PageView(PageLayout::Swipe),
        ItemKind::Path | ItemKind::TouchArea | ItemKind::Empty => {
            &Basic(HeightPolicy::Independent, false)
        }
        ItemKind::HorizontalLayout | ItemKind::VerticalLayout => {
            &Basic(HeightPolicy::Children, true)
        }
        ItemKind::GridLayout => &Basic(HeightPolicy::Constrained, true),
        ItemKind::Button | ItemKind::ButtonContent | ItemKind::Pane => {
            &Basic(HeightPolicy::Children, false)
        }
        _ => &Basic(HeightPolicy::Constrained, false),
    }
}

/// Which geometry the caller has already resolved.
#[derive(Clone, Copy)]
pub(crate) enum LayoutComparison {
    /// Reuse the complete placed frame.
    Frame,
    /// The root position is supplied independently.
    Local,
    /// Transforms can be projected, but the parent may measure x and y.
    Measurement,
    /// Record both position and transform as separate changes.
    Intrinsic,
}

impl LayoutComparison {
    pub(super) fn ignores_transform(self) -> bool {
        matches!(self, Self::Measurement | Self::Intrinsic)
    }

    fn ignores_position(self) -> bool {
        matches!(self, Self::Local | Self::Intrinsic)
    }
}

pub(crate) struct Comparison<'a> {
    pub(super) before: &'a Node,
    pub(super) after: &'a Node,
    pub(super) parent: Option<ItemKind>,
    pub(super) scope: LayoutComparison,
    pub(super) custom_paint: bool,
    plan: UpdatePlan,
}

impl<'a> Comparison<'a> {
    pub(crate) fn new(
        before: &'a Node,
        after: &'a Node,
        parent: Option<ItemKind>,
        scope: LayoutComparison,
    ) -> Self {
        Self {
            before,
            after,
            parent,
            scope,
            plan: before.shared_update_plan(after),
            custom_paint: before.kind == ItemKind::CustomItem
                && before.kind == after.kind
                && Native::paint_only(before, after),
        }
    }

    pub(super) fn fixed_pair(&self, effect: PropertyEffect) -> bool {
        let absolute = |n: &Node| n.length(Id::WIDTH).is_some() && n.length(Id::HEIGHT).is_some();
        if self.plan.permits(effect) && absolute(self.before) && absolute(self.after) {
            return true;
        }
        let fixed = |n: &Node| {
            n.relative_length(Id::WIDTH, 0.).is_some()
                && n.relative_length(Id::HEIGHT, 0.).is_some()
        };
        (effect == PropertyEffect::FixedImage || self.parent.is_some())
            && fixed(self.before)
            && fixed(self.after)
    }

    pub(crate) fn input_changes(&self) -> NodeChanges {
        rules(self.before.kind).input_changes(self)
    }

    pub(crate) fn measures(&self, key: Key, effect: PropertyEffect) -> bool {
        match key.id() {
            Some(Id::X | Id::Y) if self.scope.ignores_position() => return false,
            Some(id)
                if self.scope.ignores_transform()
                    && id.layout_class() == Some(LayoutClass::Transform) =>
            {
                return false;
            }
            _ => {}
        }
        if key.id() == Some(Id::TEXT) {
            return effect != PropertyEffect::FixedText || !Text::fixed(self);
        }
        if let Some(measure) = rules(self.before.kind).measure(self, key, effect) {
            return measure;
        }
        if matches!(
            effect,
            PropertyEffect::Paint | PropertyEffect::Accessibility
        ) && self.plan.permits(effect)
        {
            return false;
        }
        !matches!(
            key.id(),
            Some(Id::OPACITY | Id::SELECTION_COLOR | Id::SELECTED_TEXT_COLOR)
        )
    }
}

pub(crate) fn features(node: &Node) -> u32 {
    rules(node.kind).features(node) | node.item_view_state().features()
}

pub(crate) fn affects_features(kind: ItemKind, id: Id) -> bool {
    rules(kind).feature_input(id)
}

pub(crate) fn independent_height(node: &Node) -> bool {
    let height = rules(node.kind).height();
    if matches!(height, HeightPolicy::Independent)
        || node.length(Id::WIDTH).is_some() && node.length(Id::HEIGHT).is_some()
    {
        return true;
    }
    matches!(height, HeightPolicy::Children)
        && node.children.iter().all(Node::intrinsic_height_independent)
}

pub(crate) fn can_skip_clipped_group(node: &Node) -> bool {
    rules(node.kind).clipped_group()
        && node.opacity() == 1.
        && !node.boolean(Id::CACHE_RENDERING_HINT, false)
}
