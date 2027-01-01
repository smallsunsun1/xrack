//! Compare actual snapshot inputs, respecting the shared compiler proofs.
use crate::items::LayoutComparison;
use crate::{ItemKind, Node, PropertyId as Id, PropertyKey};
use xrack_syntax::item_schema::PropertyEffect;

type Key<'a> = PropertyKey<'a>;

/// What the renderer will handle separately when reusing paint work.
/// Item variants compare only this node. Layer variants also compare every
/// descendant with no exceptions for their position, opacity or canvas data.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintComparison {
    /// Canvas revisions are compared separately by the window damage tracker.
    Item,
    PositionResolved,
    BackgroundResolved,
    PositionAndBackgroundResolved,
    /// Only the root opacity is applied during composition.
    OpacityLayer,
    /// The compositor verifies relative geometry and applies opacity and position.
    CompositedLayer,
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
        self.compare_inputs::<true>(other, LayoutComparison::Intrinsic, parent)
    }

    fn same_own_layout_inputs(
        &self,
        other: &Self,
        scope: LayoutComparison,
        parent: Option<ItemKind>,
    ) -> bool {
        !self.compare_inputs::<false>(other, scope, parent).measure
    }

    // The layout-only specialization can exit at the first miss, and avoids
    // comparing potentially large models if their contents cannot affect size.
    fn compare_inputs<const FULL: bool>(
        &self,
        other: &Self,
        scope: LayoutComparison,
        parent: Option<ItemKind>,
    ) -> NodeChanges {
        let mut result = self.metadata.changes::<FULL>(&other.metadata);
        result.merge(self.common.changes::<FULL>(&other.common));
        result.measure |= !self.same_structure(other);
        if !FULL && result.measure {
            return result;
        }
        let comparison = crate::items::Comparison::new(self, other, parent, scope);
        if FULL {
            result.merge(comparison.input_changes());
        }
        self.properties
            .compare_pairs(&other.properties, |key, before, after| {
                if let (Some(a), Some(b)) = (before, after) {
                    if FULL
                        || matches!(
                            a,
                            crate::PropertyRef::Length(_)
                                | crate::PropertyRef::Percent(_)
                                | crate::PropertyRef::Float(_)
                                | crate::PropertyRef::Int(_)
                                | crate::PropertyRef::Bool(_)
                                | crate::PropertyRef::Color(_)
                        )
                    {
                        if a == b {
                            return true;
                        }
                    } else {
                        let effect = key.id().map(|id| id.effect(self.kind)).unwrap_or_default();
                        if !comparison.measures(key, effect) || a == b {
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
                result.measure |= comparison.measures(key, effect);
                FULL || !result.measure
            });
        result
    }
}

impl Node {
    /// Compare frame inputs, allowing paint-only values to differ.
    #[doc(hidden)]
    #[inline]
    pub fn same_frame_inputs(&self, other: &Self) -> bool {
        self.shares_storage_with(other)
            || self.compare_distinct_layout_inputs(other, LayoutComparison::Frame, None)
    }

    /// Compare a subtree after its parent has resolved the root's position.
    /// Child positions and all layout-affecting inputs remain significant.
    #[doc(hidden)]
    pub fn same_local_layout_inputs(&self, other: &Self) -> bool {
        self.shares_storage_with(other)
            || self.compare_distinct_layout_inputs(other, LayoutComparison::Local, None)
    }

    #[doc(hidden)]
    pub fn same_local_layout_inputs_at_node(&self, other: &Self) -> bool {
        self.shares_storage_with(other)
            || self.same_own_layout_inputs(other, LayoutComparison::Local, None)
    }

    #[doc(hidden)]
    pub fn same_measurement_inputs_at_node(&self, other: &Self) -> bool {
        self.shares_storage_with(other)
            || self.same_own_layout_inputs(other, LayoutComparison::Measurement, None)
    }

    #[doc(hidden)]
    pub fn same_measurement_inputs_as_child(&self, other: &Self, parent: &Self) -> bool {
        self.shares_storage_with(other)
            || self.same_own_layout_inputs(other, LayoutComparison::Measurement, Some(parent.kind))
    }

    fn compare_distinct_layout_inputs(
        &self,
        other: &Self,
        scope: LayoutComparison,
        parent: Option<ItemKind>,
    ) -> bool {
        if !self.same_own_layout_inputs(other, scope, parent)
            || self.children.len() != other.children.len()
        {
            return false;
        }
        if self.children.is_empty() {
            return true;
        }
        self.children
            .iter()
            .zip(&other.children)
            .all(|(child, other)| {
                child.shares_storage_with(other)
                    || child.compare_distinct_layout_inputs(
                        other,
                        LayoutComparison::Frame,
                        Some(self.kind),
                    )
            })
    }

    /// Compare inputs for one reuse decision, with the exact exceptions
    /// declared by the caller. All variants check the same identity and proofs.
    #[doc(hidden)]
    pub fn same_paint_inputs(&self, other: &Self, scope: PaintComparison) -> bool {
        use PaintComparison::*;
        if self.shares_storage_with(other) {
            return true;
        }
        match scope {
            Item => {
                let canvas = self.properties.has_named("__canvas-version")
                    && other.properties.has_named("__canvas-version");
                self.same_own_paint_where(other, |key| {
                    !canvas
                        || key.id().is_some()
                        || !matches!(key.name(), "__canvas-model" | "__canvas-version")
                })
            }
            PositionResolved => {
                self.same_own_paint_where(other, |key| !matches!(key.id(), Some(Id::X | Id::Y)))
            }
            BackgroundResolved => {
                self.same_own_paint_where(other, |key| key.id() != Some(Id::BACKGROUND))
            }
            PositionAndBackgroundResolved => self.same_own_paint_where(other, |key| {
                !matches!(key.id(), Some(Id::X | Id::Y | Id::BACKGROUND))
            }),
            OpacityLayer | CompositedLayer => {
                self.same_own_paint_where(other, |key| {
                    key.id() != Some(Id::OPACITY)
                        && !(scope == CompositedLayer && matches!(key.id(), Some(Id::X | Id::Y)))
                }) && self.same_child_paint(other)
            }
        }
    }

    pub(crate) fn same_own_paint_where(
        &self,
        other: &Self,
        keep: impl Fn(PropertyKey<'_>) -> bool,
    ) -> bool {
        use xrack_syntax::item_schema::PropertyEffect;
        if self.shares_storage_with(other) {
            return true;
        }
        if !self.same_structure(other)
            || self.common != other.common
            || !self.metadata.same_paint(&other.metadata)
        {
            return false;
        }
        let accessible = self
            .shared_update_plan(other)
            .permits(PropertyEffect::Accessibility);
        self.properties
            .compare_pairs(&other.properties, |key, a, b| {
                !keep(key)
                    || a == b
                    || (accessible
                        && key.id().is_some_and(|id| {
                            id.effect(self.kind) == PropertyEffect::Accessibility
                        }))
            })
    }

    fn same_child_paint(&self, other: &Self) -> bool {
        // Only the layer root gets the position/opacity exception. Descendant
        // canvas revisions, media frames and transforms remain significant.
        self.children.len() == other.children.len()
            && self.children.iter().zip(&other.children).all(|(a, b)| {
                a.shares_storage_with(b)
                    || (a.same_own_paint_where(b, |_| true) && a.same_child_paint(b))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, ItemKind, Length, Percent, SceneFeature, SceneIndex, UpdatePlan};

    #[test]
    fn warmed_link_features_follow_property_writes_and_removal() {
        let link = || {
            crate::PropertyValue::from(
                crate::StyledText::from_markdown("[XRack](https://example.org)").unwrap(),
            )
        };
        let linked = |node: &Node| node.contains_scene_feature(SceneFeature::TextLinks);
        let mut label = Node::new("StyledText", None);
        assert!(!linked(&label));
        let empty = label.clone();
        label.write_input("text", link());
        assert!(linked(&label));
        let snapshot = label.clone();
        label.remove_input("text");
        assert!(!linked(&label));
        assert!(!linked(&empty) && linked(&snapshot));

        for kind in [ItemKind::TextEdit, ItemKind::TextArea] {
            let mut node = Node::new(kind, None);
            assert!(!linked(&node));
            node.write_inputs([
                ("text", "XRack".to_owned().into()),
                ("styled-content", link()),
            ]);
            assert!(linked(&node));
            node.write_input("text", "edited".to_owned());
            assert!(!linked(&node));
            node.write_input("text", "XRack".to_owned());
            assert!(linked(&node));
            node.remove_input("styled-content");
            assert!(!linked(&node));
        }
    }

    #[test]
    fn focus_binding_edits_preserve_layout_and_skip_identical_targets() {
        let mut node = Node::new("TextInput", Some("editor"));
        let a = crate::FocusHandle::default();
        let b = crate::FocusHandle::default();
        node.set_focus_handle(&a);
        let old = node.clone();
        node.set_focus_handle(&a);
        assert!(old.shares_storage_with(&node));
        node.set_focus_handle(&b);
        let delta = old.changes_to(&node);
        assert!(delta.input && !delta.measure, "{delta:?}");
        assert!(old.same_local_layout_inputs(&node));
        assert_ne!(old.focus_target_id(), node.focus_target_id());
    }

    #[test]
    fn unchanged_pose_batch_retains_identity_until_a_real_edit() {
        let mut model = Node::new(ItemKind::Model3D, None);
        let pose = |x| crate::PropertyValue::from(crate::Point3D::new(x, 1., 2.));
        let props = || {
            [
                ("position", pose(0.)),
                ("animation", crate::PropertyValue::from("Stand")),
                (
                    "scale",
                    crate::PropertyValue::from(crate::Vector3D::new(1., 1., 1.)),
                ),
                (
                    "orientation",
                    crate::PropertyValue::from(crate::Quaternion3D::IDENTITY),
                ),
            ]
        };
        model.write_inputs(props());
        let snapshot = model.clone();
        let id = model.snapshot_identity();
        model.write_inputs(props());
        model.write_input("position", pose(0.));
        assert!(id.matches(&model));
        model.write_inputs([
            ("position", pose(0.)),
            ("position", pose(3.)),
            ("position", pose(-0.)),
        ]);
        assert!(!id.matches(&model) && id.matches(&snapshot));
        let Some(crate::PropertyRef::Point3D(pt)) = model.properties.get("position") else {
            panic!()
        };
        assert_eq!(pt.x.to_bits(), (-0f64).to_bits());
        let id = model.snapshot_identity();
        model.write_inputs([("position", pose(0.))]);
        assert!(!id.matches(&model));
    }

    #[test]
    fn property_edits_preserve_independent_caches_and_snapshot_plans() {
        let mut node = Node::new(ItemKind::GridLayout, None);
        node.set_static_grid(&[]);
        node.set_natural_paint_order();
        node.write_inputs([
            (Id::Z, crate::PropertyValue::Float(2.)),
            (Id::VISIBLE, crate::PropertyValue::Bool(true)),
        ]);
        assert_eq!(node.z(), 2.);
        assert!(node.is_visible() && node.can_skip_clipped_layout_group());
        assert!(!node.contains_scene_feature(SceneFeature::ScenePreload));
        let _ = node.intrinsic_height_independent();
        let old = node.clone();
        node.write_input(Id::BACKGROUND, Color(0x123456ff));
        assert!(node.0.snapshot.cache.scene_features.get().is_some());
        assert!(
            node.0
                .snapshot
                .cache
                .height_independent_metrics
                .get()
                .is_some()
        );
        assert!(node.0.snapshot.cache.clipped_layout_group.get().is_some());
        assert_eq!(node.opacity(), 1.);
        assert!(node.is_visible());
        assert_eq!(node.z(), 2.);
        assert!(node.has_natural_paint_order() && node.static_grid().is_some());
        node.write_input(Id::OPACITY, 0.5);
        assert_eq!(node.opacity(), 0.5);
        assert!(node.0.snapshot.cache.clipped_layout_group.get().is_none());
        assert!(!node.can_skip_clipped_layout_group());
        node.remove_input(Id::OPACITY);
        assert!(node.can_skip_clipped_layout_group());
        node.write_input(Id::CACHE_RENDERING_HINT, true);
        assert!(!node.can_skip_clipped_layout_group());
        node.write_inputs([(Id::VISIBLE, false.into()), (Id::Z, 4.0.into())]);
        assert!(!node.is_visible());
        assert_eq!(node.z(), 4.);
        assert!(old.is_visible() && old.can_skip_clipped_layout_group());
        assert_eq!(old.z(), 2.);
        assert!(!old.properties.contains_key(Id::BACKGROUND));
        node.push_child(Node::new(ItemKind::Text, None));
        assert!(node.static_grid().is_none() && !node.has_natural_paint_order());
    }

    #[test]
    fn features_and_height_dependencies_survive_insertion_removal_and_replacement() {
        let mut node = Node::new(ItemKind::Rectangle, None);
        assert!(node.intrinsic_height_independent());
        assert!(!node.contains_scene_feature(SceneFeature::SceneTextureSource));
        node.write_input("texture-source", "surface");
        assert!(node.contains_scene_feature(SceneFeature::SceneTextureSource));
        node.remove_input("texture-source");
        assert!(!node.contains_scene_feature(SceneFeature::SceneTextureSource));
        node.write_input(Id::HEIGHT, Percent(0.5));
        assert!(!node.intrinsic_height_independent());
        node.write_input(Id::HEIGHT, Length(22.));
        assert!(node.intrinsic_height_independent());
        node.write_input("extra", Percent(0.5));
        assert!(!node.intrinsic_height_independent());
        node.remove_input("extra");
        assert!(node.intrinsic_height_independent());
        let snapshot = node.clone();
        assert_eq!(
            node.replace_input(Id::HEIGHT, Length(22.)),
            Some(Length(22.).into())
        );
        node.remove_input("missing");
        node.write_inputs(std::iter::empty::<(Id, crate::PropertyValue)>());
        assert!(node.shares_storage_with(&snapshot));
    }

    #[test]
    fn ordered_changes_keep_accessibility_distinct_and_match_scene_counts() {
        let mut node = Node::new(ItemKind::Rectangle, None);
        node.mark_paint_only("accessible-name");
        node.mark_paint_only_background();
        node.write_input("accessible-name", "first");
        let old = node.clone();
        node.write_input("accessible-name", "second");
        let delta = old.changes_to(&node);
        assert_eq!(
            delta,
            NodeChanges {
                accessibility: true,
                ..Default::default()
            }
        );
        assert!(old.same_frame_inputs(&node));
        assert!(old.same_paint_inputs(&node, PaintComparison::Item));
        assert!(old.same_paint_inputs(&node, PaintComparison::CompositedLayer));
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
        node.remove_input("accessible-name");
        node.write_inputs([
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
        before.write_input("render-scale", 1.0);
        let mut after = before.clone();
        after.write_input("render-scale", 0.5);
        assert!(!before.same_frame_inputs(&after));
        after.mark_paint_only("render-scale");
        assert!(!before.same_frame_inputs(&after));
        before.mark_paint_only("render-scale");
        assert!(before.same_frame_inputs(&after));
        after.write_input("undocumented-property", true);
        after.mark_paint_only("undocumented-property");
        assert!(!before.same_frame_inputs(&after));
        let mut text = Node::new(ItemKind::Text, None);
        text.mark_paint_only("text");
        let mut changed = text.clone();
        changed.write_input(Id::TEXT, "wrap");
        assert!(!text.same_frame_inputs(&changed));
        for item in [&mut text, &mut changed] {
            item.write_inputs([
                (Id::WIDTH, Length(60.).into()),
                (Id::HEIGHT, Length(20.).into()),
            ]);
        }
        assert!(text.same_frame_inputs(&changed));
        let mut source = Node::new(ItemKind::Rectangle, None);
        source.write_input(Id::TEXTURE_ONLY, true);
        source.mark_paint_only(Id::TEXTURE_SOURCE);
        let mut edit = source.clone();
        edit.write_input(Id::TEXTURE_SOURCE, "surface");
        assert!(!source.same_frame_inputs(&edit));
    }
    #[test]
    fn host_overrides_and_reparenting_cannot_expand_a_plan() {
        assert_eq!(size_of::<UpdatePlan>(), 1);
        let mut a = Node::new(ItemKind::Text, None);
        a.apply_update_plan(UpdatePlan::NONE.with(PropertyEffect::FixedText));
        a.write_inputs([
            (
                Id::TEXT,
                crate::PropertyValue::String(std::rc::Rc::new("before".into())),
            ),
            (Id::WIDTH, Length(80.).into()),
            (Id::HEIGHT, Length(24.).into()),
        ]);
        let mut b = a.clone();
        b.write_input(Id::TEXT, "after");
        assert!(!a.changes_as_child(&b, Some(ItemKind::Window)).measure);
        assert!(a.changes_as_child(&b, Some(ItemKind::ComboBox)).measure);
        assert!(a.same_measurement_inputs_as_child(&b, &Node::new(ItemKind::Row, None)));
        assert!(!a.same_measurement_inputs_as_child(&b, &Node::new(ItemKind::ComboBox, None)));
        b.remove_input(Id::HEIGHT);
        assert!(a.changes_to(&b).measure);

        let mut a = Node::new(ItemKind::SceneView3D, None);
        a.apply_update_plan(UpdatePlan::NONE.with(PropertyEffect::WindowLayer));
        a.write_input(Id::RENDER_MODE, "offscreen");
        let mut b = a.clone();
        b.write_input(Id::RENDER_MODE, "inline");
        assert!(!a.changes_as_child(&b, Some(ItemKind::Window)).measure);
        b.write_input(Id::RENDER_MODE, "overlay");
        assert!(a.changes_as_child(&b, Some(ItemKind::Window)).measure);
        let mut window = Node::new(ItemKind::Window, None);
        window.push_child(a);
        let mut changed = window.clone();
        changed.children_mut()[0] = b;
        assert!(!window.same_frame_inputs(&changed));
    }
}
