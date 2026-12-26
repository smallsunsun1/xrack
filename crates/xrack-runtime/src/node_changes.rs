//! Property writes detach a shared snapshot once. No mutable property map is
//! handed out by this API, so unrelated node and child caches remain valid.
use super::{ItemKind, Node, NodeStorage, PropertyId as Id, PropertyKey, Value};
use std::rc::Rc;
use xrack_syntax::item_schema::{PropertyEffect, UpdatePlan};

type Key = PropertyKey<'static>;

impl NodeStorage {
    // Preserve copy-on-write identity only for self-contained values.
    // Models, resources and user handles must replace their backing storage.
    fn unchanged_value(&self, key: Key, value: &Value) -> bool {
        let Some(old) = self.data.properties.get(key) else {
            return false;
        };
        let bits = |xyz: [f64; 3]| xyz.map(f64::to_bits);
        match (old, value) {
            (Value::Point3D(a), Value::Point3D(b)) => {
                bits([a.x, a.y, a.z]) == bits([b.x, b.y, b.z])
            }
            (Value::Vector3D(a), Value::Vector3D(b)) => {
                bits([a.x, a.y, a.z]) == bits([b.x, b.y, b.z])
            }
            (Value::Quaternion3D(a), Value::Quaternion3D(b)) => {
                a.components().map(f64::to_bits) == b.components().map(f64::to_bits)
            }
            (
                _,
                Value::Int(_)
                | Value::Bool(_)
                | Value::Float(_)
                | Value::Length(_)
                | Value::Percent(_)
                | Value::Color(_)
                | Value::String(_),
            ) => old.same_property_value(value),
            _ => false,
        }
    }

    // Dependencies of the lazy fields on NodeStorage. Structural edits through
    // DerefMut retain the conservative invalidation path, including child plans.
    #[inline]
    fn invalidate_property(&mut self, key: Key, percent_changed: bool) {
        let id = key.id();
        match id {
            Some(Id::Z) => {
                self.stacking_order.take();
            }
            Some(Id::VISIBLE | Id::OPEN) => {
                self.visibility.take();
            }
            Some(Id::OPACITY) => {
                self.opacity.take();
                self.clipped_layout_group.take();
            }
            Some(Id::CACHE_RENDERING_HINT) => {
                self.clipped_layout_group.take();
            }
            Some(
                Id::MODEL
                | Id::SCENE_MODEL
                | Id::TEXTURE_SOURCE
                | Id::TEXTURE_INPUT
                | Id::TEXTURE_INPUTS
                | Id::PRELOAD_MODEL
                | Id::PRELOAD_MESHES
                | Id::PRELOAD_TEXTURES,
            ) => {
                self.scene_features.take();
            }
            None if key.name() == "__font-picker-field" => {
                self.scene_features.take();
            }
            _ => {}
        }
        if percent_changed || matches!(id, Some(Id::WIDTH | Id::HEIGHT)) {
            self.height_independent_metrics.take();
        }
    }

    #[inline]
    fn write_property(&mut self, key: Key, value: Value) -> Option<Value> {
        let relative = matches!(value, Value::Percent(_));
        let previous = self.data.properties.insert(key, value);
        self.invalidate_property(key, relative != matches!(previous, Some(Value::Percent(_))));
        previous
    }
}

impl Node {
    /// Changes only the named property. The child's placement in its parent
    /// cannot invalidate the compiled layout or paint order of its own children.
    #[inline]
    pub fn set_property(&mut self, key: impl Into<Key>, value: Value) -> Option<Value> {
        let key = key.into();
        if (Rc::strong_count(&self.0) > 1 || Rc::weak_count(&self.0) != 0)
            && self.0.unchanged_value(key, &value)
        {
            return Some(value);
        }
        Rc::make_mut(&mut self.0).write_property(key, value)
    }

    /// Apply writes in source order with at most one copy-on-write detachment.
    pub fn set_properties<K: Into<Key>>(&mut self, values: impl IntoIterator<Item = (K, Value)>) {
        let mut values = values.into_iter();
        let shared = Rc::strong_count(&self.0) > 1 || Rc::weak_count(&self.0) != 0;
        // Scan only the unchanged prefix. After the first real edit keep
        // source order, including repeated writes to the same key.
        for (key, value) in values.by_ref() {
            let key = key.into();
            if shared && self.0.unchanged_value(key, &value) {
                continue;
            }
            let storage = Rc::make_mut(&mut self.0);
            storage.write_property(key, value);
            for (key, value) in values {
                storage.write_property(key.into(), value);
            }
            break;
        }
    }

    pub fn remove_property(&mut self, key: impl Into<Key>) -> Option<Value> {
        let key = key.into();
        if !self.properties.contains_key(key) {
            return None;
        }
        let storage = Rc::make_mut(&mut self.0);
        let removed = storage.data.properties.remove(key)?;
        storage.invalidate_property(key, matches!(removed, Value::Percent(_)));
        Some(removed)
    }

    /// Apply a precomputed plan once, including when literals were folded.
    /// Generated code and the interpreter use the same encoding.
    #[doc(hidden)]
    #[inline]
    pub fn apply_update_plan(&mut self, plan: UpdatePlan) {
        let next = self.update_plan.union(plan);
        if next != self.update_plan {
            Rc::make_mut(&mut self.0).data.update_plan = next;
        }
    }

    #[inline]
    pub(super) fn shared_update_plan(&self, other: &Self) -> UpdatePlan {
        if self.kind != other.kind {
            return UpdatePlan::NONE;
        }
        self.update_plan.shared(other.update_plan)
    }

    /// For manually constructed nodes, grant only the property's declared rule.
    #[doc(hidden)]
    pub fn mark_paint_only(&mut self, key: impl Into<Key>) {
        if let Some(id) = key.into().id() {
            self.apply_update_plan(UpdatePlan::NONE.with(id.effect(self.kind)));
        }
    }

    #[doc(hidden)]
    pub fn mark_paint_only_background(&mut self) {
        self.mark_paint_only(Id::BACKGROUND);
    }
}

/// Changes at a single node. Descendants have their own identities and are
/// reconciled separately. Position and transform changes do not imply a new
/// intrinsic measurement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeChanges {
    pub measure: bool,
    pub transform: bool,
    pub clip: bool,
    pub input: bool,
    pub paint: bool,
    pub accessibility: bool,
}

impl NodeChanges {
    fn record(&mut self, key: Key, effect: PropertyEffect) {
        use xrack_syntax::property::LayoutClass;
        if effect == PropertyEffect::Accessibility {
            self.accessibility = true;
        } else {
            self.paint = true;
        }
        match key.id() {
            Some(Id::X | Id::Y) => self.transform = true,
            Some(id) if id.layout_class() == Some(LayoutClass::Transform) => self.transform = true,
            Some(
                Id::CLIP
                | Id::BORDER_WIDTH
                | Id::BORDER_RADIUS
                | Id::BORDER_TOP_LEFT_RADIUS
                | Id::BORDER_TOP_RIGHT_RADIUS
                | Id::BORDER_BOTTOM_LEFT_RADIUS
                | Id::BORDER_BOTTOM_RIGHT_RADIUS,
            ) => self.clip = true,
            Some(Id::ENABLED | Id::VISIBLE | Id::Z | Id::FOCUSABLE) => self.input = true,
            None if key.name() == "hit-test" => self.input = true,
            _ => {}
        }
    }
}

impl Node {
    /// Compare the node's own inputs in one ordered pass, without assuming
    /// any particular parent layout.
    pub fn changes_to(&self, other: &Self) -> NodeChanges {
        self.changes_as_child(other, None)
    }

    pub(crate) fn changes_as_child(&self, other: &Self, parent: Option<ItemKind>) -> NodeChanges {
        if self.shares_storage_with(other) {
            return NodeChanges::default();
        }
        self.compare_inputs::<true>(other, true, true, parent)
    }

    pub(super) fn same_own_layout_inputs(
        &self,
        other: &Self,
        local: bool,
        ignore_transform: bool,
        parent: Option<ItemKind>,
    ) -> bool {
        !self
            .compare_inputs::<false>(other, local, ignore_transform, parent)
            .measure
    }

    // The layout-only specialization can exit at the first miss, and avoids
    // comparing potentially large models if their contents cannot affect size.
    fn compare_inputs<const FULL: bool>(
        &self,
        other: &Self,
        local: bool,
        ignore_transform: bool,
        parent: Option<ItemKind>,
    ) -> NodeChanges {
        use super::CustomItemUpdate;
        use xrack_syntax::property::LayoutClass;
        let mut result = NodeChanges {
            measure: !self.same_structure_and_state(other),
            ..Default::default()
        };
        if FULL {
            result.paint = self.media_frame != other.media_frame;
            result.input = self.key_handlers != other.key_handlers;
        } else if result.measure {
            return result;
        }
        let plan = self.shared_update_plan(other);
        let ignore_frame =
            self.kind == ItemKind::AnimatedImage && other.kind == ItemKind::AnimatedImage;
        let is_image = matches!(self.kind, ItemKind::Image | ItemKind::AnimatedImage)
            && self.kind == other.kind;
        // A generated child can be reparented or have its dimensions overridden
        // by a host. Never apply a proof against a known incompatible parent.
        let fixed_box = |node: &Self| {
            node.relative_length(Id::WIDTH, 0.0).is_some()
                && node.relative_length(Id::HEIGHT, 0.0).is_some()
        };
        let absolute_box =
            |node: &Self| node.length(Id::WIDTH).is_some() && node.length(Id::HEIGHT).is_some();
        let fixed_pair = |effect| {
            if plan.permits(effect) && absolute_box(self) && absolute_box(other) {
                return true;
            }
            // Dynamic fallback also supports percentages when the parent and
            // both dimensions are accounted for by the enclosing comparison.
            (effect == PropertyEffect::FixedImage || parent.is_some())
                && fixed_box(self)
                && fixed_box(other)
        };
        let ignore_text = || {
            let plain = |node: &Self| {
                node.children.is_empty()
                    && matches!(node.properties.get(Id::TEXT), None | Some(Value::String(_)))
            };
            parent.is_none_or(ItemKind::supports_fixed_children)
                && plain(self)
                && plain(other)
                && fixed_pair(PropertyEffect::FixedText)
        };
        let custom_paint_only = self.kind == ItemKind::CustomItem
            && other.kind == self.kind
            && self.text(Id::IMPLEMENTATION) == other.text(Id::IMPLEMENTATION)
            && (self.widget_inputs() != other.widget_inputs()
                || [Id::DATA, Id::REVISION]
                    .into_iter()
                    .any(|name| self.properties.get(name) != other.properties.get(name)))
            && self.custom_item().is_some_and(|item| {
                item.update_effects(self.custom_item_data(), other.custom_item_data())
                    == CustomItemUpdate::Paint
            });

        let relevant = |key: Key, effect: PropertyEffect| match key.id() {
            Some(Id::DATA | Id::REVISION) if custom_paint_only => false,
            None if custom_paint_only && key.name() == crate::scene::widget::INPUTS => false,
            None if self.kind == ItemKind::CustomItem
                && key.name() == "__custom-paint-revision" =>
            {
                false
            }
            _ if ignore_transform
                && self.kind == ItemKind::Camera2D
                && matches!(
                    key.name(),
                    "center" | "zoom" | "rotation" | "limit-min" | "limit-max"
                ) =>
            {
                false
            }
            Some(Id::X | Id::Y) if local => false,
            Some(id) if ignore_transform && id.layout_class() == Some(LayoutClass::Transform) => {
                false
            }
            Some(Id::SOURCE) if is_image => {
                !fixed_pair(PropertyEffect::FixedImage)
                    && self.image_size(Id::SOURCE) != other.image_size(Id::SOURCE)
            }
            Some(Id::FRAME_INDEX | Id::FLIP_X | Id::FLIP_Y) if self.kind == ItemKind::Sprite2D => {
                false
            }
            Some(Id::TEXT) => effect != PropertyEffect::FixedText || !ignore_text(),
            Some(Id::VALUE | Id::PROGRESS)
                if self.children.is_empty()
                    && other.children.is_empty()
                    && matches!(
                        (self.kind, key.id()),
                        (ItemKind::Slider, Some(Id::VALUE))
                            | (ItemKind::ProgressIndicator, Some(Id::PROGRESS))
                    ) =>
            {
                false
            }
            // A mode change can move the viewport across the window's stacking
            // bands. This also applies to native or dynamically overridden nodes.
            Some(Id::RENDER_MODE) if effect == PropertyEffect::WindowLayer => {
                matches!(parent, Some(ItemKind::Window | ItemKind::ApplicationWindow))
                    && self.scene_view_render_mode().window_layer()
                        != other.scene_view_render_mode().window_layer()
            }
            Some(Id::TEXTURE_SOURCE)
                if self.boolean(Id::TEXTURE_ONLY, false)
                    || other.boolean(Id::TEXTURE_ONLY, false) =>
            {
                true
            }
            _ if matches!(
                effect,
                PropertyEffect::Paint | PropertyEffect::Accessibility
            ) && plan.permits(effect) =>
            {
                false
            }
            Some(Id::OPACITY | Id::SELECTION_COLOR | Id::SELECTED_TEXT_COLOR) => false,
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
            ) => self.kind != ItemKind::Rectangle,
            Some(Id::CURRENT_FRAME) => !ignore_frame,
            Some(Id::COLORIZE) => !is_image,
            _ => true,
        };
        self.properties
            .all_pairs(&other.properties, |key, before, after| {
                if let (Some(a), Some(b)) = (before, after) {
                    if FULL
                        || matches!(
                            a,
                            Value::Length(_)
                                | Value::Percent(_)
                                | Value::Float(_)
                                | Value::Int(_)
                                | Value::Bool(_)
                                | Value::Color(_)
                        )
                    {
                        if a == b {
                            return true;
                        }
                    } else {
                        let effect = key.id().map(|id| id.effect(self.kind)).unwrap_or_default();
                        if !relevant(key, effect) || a == b {
                            return true;
                        }
                        result.measure = true;
                        return false;
                    }
                }
                let effect = key.id().map(|id| id.effect(self.kind)).unwrap_or_default();
                if FULL {
                    result.record(key, effect);
                }
                result.measure |= relevant(key, effect);
                FULL || !result.measure
            });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, ItemKind, Length, Percent, SceneFeature, SceneIndex};

    #[test]
    fn unchanged_pose_batch_retains_identity_until_a_real_edit() {
        let mut model = Node::new(ItemKind::Model3D, None);
        let pose = |x| Value::Point3D(crate::Point3D::new(x, 1., 2.));
        let props = || {
            [
                ("position", pose(0.)),
                ("animation", Value::String("Stand".into())),
                ("scale", Value::Vector3D(crate::Vector3D::new(1., 1., 1.))),
                (
                    "orientation",
                    Value::Quaternion3D(crate::Quaternion3D::IDENTITY),
                ),
            ]
        };
        model.set_properties(props());
        let snapshot = model.clone();
        let id = model.snapshot_identity();
        model.set_properties(props());
        model.set_property("position", pose(0.));
        assert!(id.matches(&model));
        model.set_properties([
            ("position", pose(0.)),
            ("position", pose(3.)),
            ("position", pose(-0.)),
        ]);
        assert!(!id.matches(&model) && id.matches(&snapshot));
        let Some(Value::Point3D(pt)) = model.properties.get("position") else {
            panic!()
        };
        assert_eq!(pt.x.to_bits(), (-0f64).to_bits());
        let id = model.snapshot_identity();
        model.set_properties([("position", pose(0.))]);
        assert!(!id.matches(&model));
    }

    #[test]
    fn property_edits_preserve_independent_caches_and_snapshot_plans() {
        let mut node = Node::new(ItemKind::GridLayout, None);
        node.set_static_grid(&[]);
        node.set_natural_paint_order();
        node.set_properties([(Id::Z, Value::Float(2.)), (Id::VISIBLE, Value::Bool(true))]);
        assert_eq!(node.z(), 2.);
        assert!(node.is_visible() && node.can_skip_clipped_layout_group());
        assert!(!node.contains_scene_feature(SceneFeature::ScenePreload));
        let _ = node.intrinsic_height_independent();
        let old = node.clone();
        node.set_property(Id::BACKGROUND, Color(0x123456ff).into());
        assert!(node.0.scene_features.get().is_some());
        assert!(node.0.height_independent_metrics.get().is_some());
        assert!(node.0.clipped_layout_group.get().is_some());
        assert!(node.0.opacity.get().is_some());
        assert!(node.0.visibility.get().is_some());
        assert_eq!(node.0.stacking_order.get(), Some(&2.));
        assert!(node.has_natural_paint_order() && node.static_grid().is_some());
        node.set_property(Id::OPACITY, 0.5.into());
        assert!(node.0.opacity.get().is_none() && node.0.clipped_layout_group.get().is_none());
        assert!(!node.can_skip_clipped_layout_group());
        node.remove_property(Id::OPACITY);
        assert!(node.can_skip_clipped_layout_group());
        node.set_property(Id::CACHE_RENDERING_HINT, true.into());
        assert!(!node.can_skip_clipped_layout_group());
        node.set_properties([(Id::VISIBLE, false.into()), (Id::Z, 4.0.into())]);
        assert!(!node.is_visible());
        assert_eq!(node.z(), 4.);
        assert!(old.is_visible() && old.can_skip_clipped_layout_group());
        assert_eq!(old.z(), 2.);
        assert!(!old.properties.contains_key(Id::BACKGROUND));
        node.children.push(Node::new(ItemKind::Text, None));
        assert!(node.static_grid().is_none() && !node.has_natural_paint_order());
    }

    #[test]
    fn features_and_height_dependencies_survive_insertion_removal_and_replacement() {
        let mut node = Node::new(ItemKind::Rectangle, None);
        assert!(node.intrinsic_height_independent());
        assert!(!node.contains_scene_feature(SceneFeature::SceneTextureSource));
        node.set_property("texture-source", Value::String("surface".into()));
        assert!(node.contains_scene_feature(SceneFeature::SceneTextureSource));
        node.remove_property("texture-source");
        assert!(!node.contains_scene_feature(SceneFeature::SceneTextureSource));
        node.set_property(Id::HEIGHT, Percent(0.5).into());
        assert!(!node.intrinsic_height_independent());
        node.set_property(Id::HEIGHT, Length(22.).into());
        assert!(node.intrinsic_height_independent());
        node.set_property("extra", Percent(0.5).into());
        assert!(!node.intrinsic_height_independent());
        node.remove_property("extra");
        assert!(node.intrinsic_height_independent());
        let snapshot = node.clone();
        assert_eq!(
            node.set_property(Id::HEIGHT, Length(22.).into()),
            Some(Length(22.).into())
        );
        node.remove_property("missing");
        node.set_properties(std::iter::empty::<(Id, Value)>());
        assert!(node.shares_storage_with(&snapshot));
    }

    #[test]
    fn ordered_changes_keep_accessibility_distinct_and_match_scene_counts() {
        let mut node = Node::new(ItemKind::Rectangle, None);
        node.mark_paint_only("accessible-name");
        node.mark_paint_only_background();
        node.set_property("accessible-name", Value::String("first".into()));
        let old = node.clone();
        node.set_property("accessible-name", Value::String("second".into()));
        let delta = old.changes_to(&node);
        assert_eq!(
            delta,
            NodeChanges {
                accessibility: true,
                ..Default::default()
            }
        );
        assert!(old.same_frame_inputs(&node));
        assert!(old.same_own_paint_inputs(&node));
        assert!(old.same_paint_except_layer_composition(&node));
        let mut index = SceneIndex::default();
        // Keep the mount generation stable across updates. A different
        // generation replaces the identity instead of diffing its fields.
        index.synchronize(&old, 0);
        let changes = index.synchronize(&node, 0);
        assert_eq!(
            (changes.measure, changes.paint, changes.accessibility),
            (0, 0, 1)
        );
        let prior = node.clone();
        node.remove_property("accessible-name");
        node.set_properties([
            (Id::TRANSFORM_ROTATION, 45.0.into()),
            (Id::VISIBLE, false.into()),
            (Id::BORDER_RADIUS, Length(4.).into()),
            (Id::BACKGROUND, Color(0xff0000ff).into()),
        ]);
        let delta = prior.changes_to(&node);
        assert!(
            delta.accessibility
                && delta.measure
                && delta.clip
                && delta.paint
                && delta.transform
                && delta.input
        );
        let changes = index.synchronize(&node, 0);
        assert_eq!(
            (
                changes.measure,
                changes.transform,
                changes.clip,
                changes.paint,
                changes.input,
                changes.accessibility
            ),
            (1, 1, 1, 1, 1, 1)
        );
        assert_eq!(prior.changes_to(&prior), NodeChanges::default());
        let remount = index.synchronize(&node, 1);
        assert_eq!(
            (remount.inserted, remount.removed, remount.accessibility),
            (1, 1, 0)
        );
    }

    #[test]
    fn declared_effects_require_matching_proofs_and_keep_conditional_checks() {
        let mut before = Node::new(ItemKind::SceneView3D, None);
        before.set_property("render-scale", 1.0.into());
        let mut after = before.clone();
        after.set_property("render-scale", 0.5.into());
        assert!(!before.same_frame_inputs(&after));
        after.mark_paint_only("render-scale");
        assert!(!before.same_frame_inputs(&after));
        before.mark_paint_only("render-scale");
        assert!(before.same_frame_inputs(&after));
        after.set_property("undocumented-property", true.into());
        after.mark_paint_only("undocumented-property");
        assert!(!before.same_frame_inputs(&after));
        let mut text = Node::new(ItemKind::Text, None);
        text.mark_paint_only("text");
        let mut changed = text.clone();
        changed.set_property(Id::TEXT, Value::String("wrap".into()));
        assert!(!text.same_frame_inputs(&changed));
        for item in [&mut text, &mut changed] {
            item.set_properties([
                (Id::WIDTH, Length(60.).into()),
                (Id::HEIGHT, Length(20.).into()),
            ]);
        }
        assert!(text.same_frame_inputs(&changed));
        let mut source = Node::new(ItemKind::Rectangle, None);
        source.set_property(Id::TEXTURE_ONLY, true.into());
        source.mark_paint_only(Id::TEXTURE_SOURCE);
        let mut edit = source.clone();
        edit.set_property(Id::TEXTURE_SOURCE, Value::String("surface".into()));
        assert!(!source.same_frame_inputs(&edit));
    }
    #[test]
    fn host_overrides_and_reparenting_cannot_expand_a_plan() {
        assert_eq!(size_of::<UpdatePlan>(), 1);
        let mut a = Node::new(ItemKind::Text, None);
        a.apply_update_plan(UpdatePlan::NONE.with(PropertyEffect::FixedText));
        a.set_properties([
            (Id::TEXT, Value::String("before".into())),
            (Id::WIDTH, Length(80.).into()),
            (Id::HEIGHT, Length(24.).into()),
        ]);
        let mut b = a.clone();
        b.set_property(Id::TEXT, Value::String("after".into()));
        assert!(!a.changes_as_child(&b, Some(ItemKind::Window)).measure);
        assert!(a.changes_as_child(&b, Some(ItemKind::ComboBox)).measure);
        assert!(a.same_measurement_inputs_as_child(&b, &Node::new(ItemKind::Row, None)));
        assert!(!a.same_measurement_inputs_as_child(&b, &Node::new(ItemKind::ComboBox, None)));
        b.remove_property(Id::HEIGHT);
        assert!(a.changes_to(&b).measure);

        let mut a = Node::new(ItemKind::SceneView3D, None);
        a.apply_update_plan(UpdatePlan::NONE.with(PropertyEffect::WindowLayer));
        a.set_property(Id::RENDER_MODE, Value::String("offscreen".into()));
        let mut b = a.clone();
        b.set_property(Id::RENDER_MODE, Value::String("inline".into()));
        assert!(!a.changes_as_child(&b, Some(ItemKind::Window)).measure);
        b.set_property(Id::RENDER_MODE, Value::String("overlay".into()));
        assert!(a.changes_as_child(&b, Some(ItemKind::Window)).measure);
        let mut window = Node::new(ItemKind::Window, None);
        window.children.push(a);
        let mut changed = window.clone();
        changed.children[0] = b;
        assert!(!window.same_frame_inputs(&changed));
    }
}
