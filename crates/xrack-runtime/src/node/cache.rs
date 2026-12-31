//! Dependencies of derived values within one snapshot. These are separate
//! from NodeChanges, which compares two snapshots for frame consumers.
use super::*;
use crate::PropertyId as Id;
use std::cell::OnceCell;

type Key = PropertyKey<'static>;

#[derive(Clone, Debug, Default)]
pub(super) struct NodeCache {
    pub(super) scene_features: OnceCell<u32>,
    pub(super) stacking_order: OnceCell<f64>,
    pub(super) visibility: OnceCell<bool>,
    pub(super) opacity: OnceCell<f32>,
    pub(super) clipped_layout_group: OnceCell<bool>,
    pub(super) height_independent_metrics: OnceCell<bool>,
    pub(super) spatial_leaf: scene3d::SpatialLeafCache,
}

impl NodeCache {
    pub(super) fn invalidate_features(&mut self) {
        self.scene_features.take();
    }

    pub(super) fn invalidate_children(&mut self) {
        self.invalidate_features();
        self.height_independent_metrics.take();
        self.spatial_leaf = Default::default();
    }

    pub(super) fn summary(&self) -> (Option<u32>, Option<bool>) {
        (
            self.scene_features.get().copied(),
            self.height_independent_metrics.get().copied(),
        )
    }

    // Preserve aggregates only when we know the edited child's contribution
    // survived. Do not walk either subtree just to compare cached values.
    pub(super) fn child_edited(&mut self, before: (Option<u32>, Option<bool>), after: &Self) {
        let (features, height) = after.summary();
        if before.0.is_none() || before.0 != features {
            self.invalidate_features();
        }
        if before.1.is_none() || before.1 != height {
            self.height_independent_metrics.take();
        }
        self.spatial_leaf = Default::default();
    }

    #[inline]
    pub(super) fn invalidate_property(&mut self, kind: ItemKind, key: Key, percent_changed: bool) {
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
            Some(Id::PRELOAD_MODEL | Id::PRELOAD_MESHES | Id::PRELOAD_TEXTURES) => {
                self.invalidate_features()
            }
            Some(id)
                if self.scene_features.get().is_some()
                    && crate::items::affects_features(kind, id) =>
            {
                self.invalidate_features()
            }
            _ => {}
        }
        if percent_changed || matches!(id, Some(Id::WIDTH | Id::HEIGHT | Id::CANVAS_LAYOUT)) {
            self.height_independent_metrics.take();
        }
    }
}

impl Node {
    /// Whether the intrinsic metrics of this snapshot are independent of its
    /// enclosing height. Layout can use a previously measured height for
    /// these nodes when the width constraints match.
    #[doc(hidden)]
    pub fn intrinsic_height_independent(&self) -> bool {
        *self
            .0
            .snapshot
            .cache
            .height_independent_metrics
            .get_or_init(|| {
                if self.properties.iter().any(|(&name, value)| {
                    matches!(value, Value::Percent(_))
                        && !matches!(
                            name,
                            "width" | "min-width" | "preferred-width" | "max-width" | "x"
                        )
                }) {
                    return false;
                }
                crate::items::independent_height(self)
            })
    }

    #[doc(hidden)]
    pub fn contains_scene_feature(&self, feature: SceneFeature) -> bool {
        self.scene_features() & feature as u32 != 0
    }

    /// Dynamic branches can be cheap to visit directly. Avoid
    /// scanning them twice when an existing traversal is already descending.
    #[doc(hidden)]
    pub fn shared_subtree_excludes(&self, feature: SceneFeature) -> bool {
        self.has_shared_storage() && !self.contains_scene_feature(feature)
    }

    fn scene_features(&self) -> u32 {
        // A clone retains the same snapshot even for non-frozen nodes.
        // Edits clear these bits along the affected path.
        *self
            .0
            .snapshot
            .cache
            .scene_features
            .get_or_init(|| self.collect_scene_features())
    }

    #[doc(hidden)]
    pub fn preload_requests(&self) -> ScenePreloadRequests<'_> {
        let model = match self.properties.get(PropertyId::PRELOAD_MODEL) {
            Some(Value::SceneObjects(model)) => Some(model),
            _ => None,
        };
        let textures = match self.properties.get(PropertyId::PRELOAD_TEXTURES) {
            Some(Value::ScenePreloadTextures(textures)) => Some(textures),
            _ => None,
        };
        let meshes = match self.properties.get(PropertyId::PRELOAD_MESHES) {
            Some(Value::ScenePreloadMeshes(meshes)) => Some(meshes),
            _ => None,
        };
        ScenePreloadRequests {
            model,
            meshes,
            textures,
        }
    }

    fn collect_scene_features(&self) -> u32 {
        use SceneFeature::*;

        let mut features = self.metadata.input.feature_bits() | crate::items::features(self);
        if self.metadata.services.observations.is_some() {
            features |= ComponentObserver as u32;
        }
        if self.metadata.services.mounted_item.is_some() {
            features |= MountedItem as u32;
        }
        if self.metadata.spatial.spatial_physics.is_some()
            || self.metadata.spatial.mounted_physics_source.is_some()
        {
            features |= SpatialPhysics as u32;
        }
        if self.properties.contains_key(PropertyId::PRELOAD_MODEL)
            || self.properties.contains_key(PropertyId::PRELOAD_MESHES)
            || self.properties.contains_key(PropertyId::PRELOAD_TEXTURES)
        {
            features |= ScenePreload as u32;
        }
        if is_window_overlay(self.kind) {
            features |= WindowOverlay as u32;
        }
        if self.metadata.services.attached_viewport.is_some() {
            features |= AttachedScrollBar as u32 | ScrollEndpoint as u32;
        }
        if self.metadata.services.viewport.is_some() {
            features |= ScrollEndpoint as u32;
        }
        if self.metadata.services.window_registrations.is_some() {
            features |= WindowEffects as u32;
        }
        if self
            .metadata
            .services
            .window_registrations
            .as_ref()
            .and_then(|source| source.0.upgrade())
            .is_some_and(|registrations| registrations.canvas.is_some())
        {
            features |= CanvasFrame as u32;
        }
        if self.metadata.services.viewport.is_some()
            || self.metadata.services.geometry_target.is_some()
            || self.metadata.services.instance_geometry_target.is_some()
        {
            features |= GeometryObservation as u32;
        }
        self.children.iter().fold(features, |features, child| {
            features | child.scene_features()
        })
    }

    /// Visual opacity has no effect on layout, focus or hit testing.
    pub fn opacity(&self) -> f32 {
        *self.0.snapshot.cache.opacity.get_or_init(|| {
            self.number(PropertyId::OPACITY)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0) as f32
        })
    }

    /// A layout group without a retained layer that needs tracking offscreen.
    #[doc(hidden)]
    pub fn can_skip_clipped_layout_group(&self) -> bool {
        *self
            .0
            .snapshot
            .cache
            .clipped_layout_group
            .get_or_init(|| crate::items::can_skip_clipped_group(self))
    }

    /// Finite stacking order within an ordinary sibling list.
    pub fn z(&self) -> f64 {
        *self.0.snapshot.cache.stacking_order.get_or_init(|| {
            self.number(PropertyId::Z)
                .filter(|&z| z != 0.0)
                .unwrap_or_default()
        })
    }

    pub fn is_visible(&self) -> bool {
        *self.0.snapshot.cache.visibility.get_or_init(|| {
            self.boolean(PropertyId::VISIBLE, true)
                && (!is_window_overlay(self.kind) || self.boolean(PropertyId::OPEN, false))
        })
    }
}
