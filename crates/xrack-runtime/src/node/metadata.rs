//! Cold state is allocated only on the first write to each group. Reading
//! a missing group borrows a constant, including during thread teardown.
use super::*;

pub(crate) trait EmptyGroup: 'static {
    const EMPTY: &'static Self;
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Group<T>(Option<Rc<T>>);

impl<T: EmptyGroup> std::ops::Deref for Group<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_deref().unwrap_or(T::EMPTY)
    }
}

impl<T> Group<T> {
    pub(crate) fn shared_with(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl<T: Clone + Default> Group<T> {
    pub(super) fn make_mut(&mut self) -> &mut T {
        Rc::make_mut(self.0.get_or_insert_with(Rc::default))
    }
}

impl<T: EmptyGroup + PartialEq> PartialEq for Group<T> {
    fn eq(&self, other: &Self) -> bool {
        self.shared_with(other) || **self == **other
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NodeMetadata {
    pub(crate) item: ItemViewState,
    pub(super) input: Group<NodeBindings>,
    pub(crate) services: Group<NodeServices>,
    pub(crate) spatial: Group<NodeSpatial>,
}

/// Common typography and motion declarations, independent of the item family.
/// Both font sources are already handles. They need no wrapper allocation.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeViewState {
    pub fonts: Option<&'static EmbeddedFonts>,
    pub loaded_fonts: Option<LoadedFonts>,
    motion: Group<animation::Motion>,
}

impl NodeViewState {
    #[cfg(test)]
    pub(crate) fn shared_with(&self, other: &Self) -> bool {
        self.fonts == other.fonts
            && self.loaded_fonts == other.loaded_fonts
            && self.motion.shared_with(&other.motion)
    }

    pub fn animations(&self) -> &[(&'static str, Animation)] {
        self.motion.animations()
    }

    pub fn animation(&self, property: &str) -> Option<&Animation> {
        self.motion.animation(property)
    }

    pub fn animates_placement(&self) -> bool {
        self.animation("x").is_some() || self.animation("y").is_some()
    }

    pub fn state_timings(&self) -> &BTreeMap<&'static str, StateTiming> {
        &self.motion.state_timings
    }

    pub(super) fn changes<const FULL: bool>(&self, other: &Self) -> NodeChanges {
        let fonts = self.fonts != other.fonts || self.loaded_fonts != other.loaded_fonts;
        if self.motion.shared_with(&other.motion) {
            return NodeChanges::geometry(fonts);
        }
        // Row placement depends on animated axes, not timing values.
        let placement = ["x", "y"]
            .into_iter()
            .any(|axis| self.animation(axis).is_some() != other.animation(axis).is_some());
        NodeChanges {
            measure: fonts || placement,
            paint: FULL && (fonts || self.motion != other.motion),
            ..Default::default()
        }
    }
}

impl EmptyGroup for animation::Motion {
    const EMPTY: &'static Self = &animation::Motion::EMPTY;
}

/// Live endpoints and delegates used while preparing a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NodeServices {
    // A layout proxy can temporarily host any item, including a table.
    pub(crate) layout_origin: Option<Rc<scene::layout_proxy::Origin>>,
    pub(crate) mounted_item: Option<MountedItem>,
    pub(crate) viewport: Option<ViewportTarget>,
    pub(crate) attached_viewport: Option<ViewportTarget>,
    pub(super) window_registrations: Option<WindowRegistrationSource>,
    pub(crate) media_key: Option<std::num::NonZeroUsize>,
    // Unmounted scenes supply these delegates directly. Keeping the small
    // set inline avoids a second allocation when constructing a virtual list.
    pub(super) inline_layout: property::ItemLayoutServices,
    pub(crate) geometry_target: Option<GeometryTarget>,
    pub(crate) instance_geometry_target: Option<GeometryTarget>,
    pub(crate) loader_mount: Option<loader::LoaderMountTarget>,
    pub(crate) loader_frame: Option<LoaderFrame>,
    pub(crate) observations: Option<Rc<Vec<component::observation::Observation>>>,
    pub(crate) scene_delegate_commits: Option<Rc<Vec<SceneDelegateCommit>>>,
    pub(crate) scene_loader_frames: Option<Rc<Vec<LoaderFrame>>>,
    pub(crate) external_component: Option<ExternalComponent>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ServiceUse {
    Layout,
    Paint,
    All,
}

impl NodeServices {
    // Keep this exhaustive. A new endpoint must declare whether preparation
    // consumes it, drawing reads it, or the host only dispatches through it.
    #[inline]
    fn changes(&self, other: &Self, usage: ServiceUse) -> NodeChanges {
        let Self {
            layout_origin,
            mounted_item,
            viewport,
            attached_viewport,
            inline_layout,
            geometry_target,
            instance_geometry_target,
            loader_mount,
            external_component,
            media_key,
            window_registrations,
            loader_frame,
            observations,
            scene_delegate_commits,
            scene_loader_frames,
        } = self;
        // Preparation may materialize content or bind the new geometry target.
        let prepare = layout_origin != &other.layout_origin
            || mounted_item != &other.mounted_item
            || viewport != &other.viewport
            || attached_viewport != &other.attached_viewport
            || inline_layout != &other.inline_layout
            || geometry_target != &other.geometry_target
            || instance_geometry_target != &other.instance_geometry_target
            || loader_mount != &other.loader_mount
            || external_component != &other.external_component;
        let mut changes = NodeChanges::geometry(prepare);
        if usage == ServiceUse::Layout {
            return changes;
        }
        // Timers, dialogs and playback schedules are collected on the current
        // scene even on a layout hit. Canvas requests also supply drawing data.
        let window = window_registrations != &other.window_registrations;
        changes.paint |= media_key != &other.media_key
            || (window
                && (window_registrations
                    .as_ref()
                    .is_some_and(|source| source.canvas)
                    || other
                        .window_registrations
                        .as_ref()
                        .is_some_and(|source| source.canvas)));
        if usage == ServiceUse::All {
            changes.input = prepare
                || window
                || loader_frame != &other.loader_frame
                || observations != &other.observations
                || scene_delegate_commits != &other.scene_delegate_commits
                || scene_loader_frames != &other.scene_loader_frames;
        }
        changes
    }
}

impl EmptyGroup for NodeServices {
    const EMPTY: &'static Self = &Self {
        layout_origin: None,
        mounted_item: None,
        viewport: None,
        attached_viewport: None,
        window_registrations: None,
        media_key: None,
        inline_layout: property::ItemLayoutServices {
            list_rows: None,
            list_sections: None,
            choice_options: None,
        },
        geometry_target: None,
        instance_geometry_target: None,
        loader_mount: None,
        loader_frame: None,
        observations: None,
        scene_delegate_commits: None,
        scene_loader_frames: None,
        external_component: None,
    };
}

/// 3D data and projection targets, independent of widget state.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NodeSpatial {
    pub(crate) spatial_physics: Option<Rc<scene3d::SpatialPhysicsPlan>>,
    pub(crate) spatial_pose_targets: Option<Rc<[scene3d::SpatialPoseTarget]>>,
    pub(crate) spatial_frame_projection: Option<Rc<scene3d::SpatialFrameProjection>>,
    pub(crate) mounted_physics_source: Option<Arc<scene3d::SceneModel>>,
}

impl EmptyGroup for NodeSpatial {
    const EMPTY: &'static Self = &Self {
        spatial_physics: None,
        spatial_pose_targets: None,
        spatial_frame_projection: None,
        mounted_physics_source: None,
    };
}

impl Node {
    pub(crate) fn services_mut(&mut self) -> &mut NodeServices {
        let storage = self.storage_mut();
        storage.snapshot.cache.invalidate_features();
        storage.data.metadata.services.make_mut()
    }

    pub(crate) fn spatial_mut(&mut self) -> &mut NodeSpatial {
        let storage = self.storage_mut();
        storage.snapshot.cache.invalidate_features();
        storage.data.metadata.spatial.make_mut()
    }

    pub(super) fn bindings_mut(&mut self) -> &mut NodeBindings {
        self.storage_mut().data.metadata.input.make_mut()
    }

    pub(crate) fn edit_item_view(&mut self, affects_features: bool) -> &mut ItemViewState {
        let storage = self.storage_mut();
        if affects_features {
            storage.snapshot.cache.invalidate_features();
        }
        &mut storage.data.metadata.item
    }

    pub(crate) fn view_mut(&mut self) -> &mut NodeViewState {
        &mut self.storage_mut().data.common
    }

    pub(crate) fn motion_mut(&mut self) -> &mut animation::Motion {
        self.view_mut().motion.make_mut()
    }
}

impl NodeMetadata {
    // Keep this exhaustive. An item decides whether a changed snapshot
    // affects measurement, pixels, input, or accessibility.
    pub(super) fn changes<const FULL: bool>(&self, other: &Self) -> NodeChanges {
        let Self {
            item,
            services,
            input,
            spatial,
        } = self;
        let mut changes = NodeChanges::geometry(spatial != &other.spatial);
        if !services.shared_with(&other.services) {
            let usage = if FULL {
                ServiceUse::All
            } else {
                ServiceUse::Layout
            };
            changes.merge(services.changes(&other.services, usage));
        }
        if !item.shared_with(&other.item) {
            changes.merge(item.changes::<FULL>(&other.item));
        }
        if !input.shared_with(&other.input) {
            changes.measure |= !input.same_layout(&other.input);
            if FULL {
                changes.input |= input != &other.input;
                changes.paint |= !input.same_paint(&other.input);
                changes.accessibility |= input.accessible_label != other.input.accessible_label
                    || input.focus_target != other.input.focus_target;
            }
        }
        changes
    }

    pub(crate) fn same_paint(&self, other: &Self) -> bool {
        (self.services.shared_with(&other.services)
            || !self
                .services
                .changes(&other.services, ServiceUse::Paint)
                .paint)
            && self.spatial == other.spatial
            && (self.input.shared_with(&other.input) || self.input.same_paint(&other.input))
            && (self.item.shared_with(&other.item) || !self.item.changes::<true>(&other.item).paint)
    }
}

impl Node {
    #[doc(hidden)]
    pub fn key_handlers(&self) -> u8 {
        self.metadata.input.key_handlers
    }

    #[doc(hidden)]
    pub fn set_key_handlers(&mut self, value: u8) {
        if value != self.key_handlers() {
            self.bindings_mut().key_handlers = value;
        }
    }

    #[doc(hidden)]
    pub fn add_key_handlers(&mut self, mask: u8) {
        self.set_key_handlers(self.key_handlers() | mask);
    }

    #[doc(hidden)]
    pub fn scroll_event_handler(&self) -> bool {
        self.metadata.input.scroll_event_handler
    }

    #[doc(hidden)]
    pub fn set_scroll_event_handler(&mut self, enabled: bool) {
        if enabled != self.scroll_event_handler() {
            self.bindings_mut().scroll_event_handler = enabled;
        }
    }

    #[doc(hidden)]
    pub fn press_and_hold_handler(&self) -> bool {
        self.metadata.input.press_and_hold_handler
    }

    #[doc(hidden)]
    pub fn set_press_and_hold_handler(&mut self, enabled: bool) {
        if enabled != self.press_and_hold_handler() {
            self.bindings_mut().press_and_hold_handler = enabled;
        }
    }
}
