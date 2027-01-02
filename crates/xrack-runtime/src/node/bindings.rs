//! References to mounted items and owner-provided services. Retaining a
//! scene must not extend the lifetime of a component or its registrations.
use super::*;

/// Registrations projected by a component for scheduling by a window.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowRegistrations {
    pub timers: Vec<TimerRegistration>,
    pub canvas: Option<CanvasFrameRegistration>,
    pub image_playback: Option<Rc<ImagePlaybackRegistration>>,
    pub media: Option<MediaRegistration>,
    pub sound_effects: Vec<MediaRegistration>,
    pub native_dialogs: Vec<NativeDialogRegistration>,
}

impl WindowRegistrations {
    fn is_empty(&self) -> bool {
        self.timers.is_empty()
            && self.canvas.is_none()
            && self.image_playback.is_none()
            && self.media.is_none()
            && self.sound_effects.is_empty()
            && self.native_dialogs.is_empty()
    }
}

#[derive(Clone, Debug)]
pub(super) struct WindowRegistrationSource {
    current: std::rc::Weak<WindowRegistrations>,
    // Remember the role even when changing the registration retires the
    // previous weak target before the snapshots are compared.
    pub(super) canvas: bool,
}

impl PartialEq for WindowRegistrationSource {
    fn eq(&self, other: &Self) -> bool {
        self.current.ptr_eq(&other.current)
    }
}

// Authored items borrow bindings from their mounted instance. A synthesized
// item can carry an explicitly supplied binding for its local behavior.
#[derive(Clone, Debug)]
enum ItemBinding<T> {
    Mounted(std::rc::Weak<T>),
    Inline(Rc<T>),
}

impl<T: PartialEq> PartialEq for ItemBinding<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Mounted(left), Self::Mounted(right)) => left.ptr_eq(right),
            (Self::Inline(left), Self::Inline(right)) => left == right,
            _ => false,
        }
    }
}

impl<T: Clone> ItemBinding<T> {
    fn get(&self) -> Option<T> {
        match self {
            Self::Mounted(value) => value.upgrade().map(|value| value.as_ref().clone()),
            Self::Inline(value) => Some(value.as_ref().clone()),
        }
    }
}

// Every endpoint can change dispatch. Some also supply visual state or
// participate in frame preparation, and some enable a scene-wide pass.
enum BindingUse {
    Input,
    Paint,
    Prepare,
}

macro_rules! item_bindings {
    ($($field:ident, $setter:ident: $ty:ty, $usage:ident $(=> $feature:ident)?;)*) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub(super) struct NodeBindings {
            pub(super) scroll_event_handler: bool,
            pub(super) press_and_hold_handler: bool,
            pub(super) key_handlers: u8,
            pub(super) focus_target: Option<FocusTarget>,
            pub(super) initial_focus_target: Option<FocusTarget>,
            pub(super) accessible_label: Option<GeometryTarget>,
            pointer_hit_test: Option<PointerHitTest>,
            $($field: Option<ItemBinding<$ty>>,)*
        }

        impl super::metadata::EmptyGroup for NodeBindings {
            const EMPTY: &'static Self = &Self{
                scroll_event_handler: false,
                press_and_hold_handler: false,
                key_handlers: 0,
                focus_target: None,
                initial_focus_target: None,
                accessible_label: None,
                pointer_hit_test: None,
                $($field: None,)*
            };
        }

        impl NodeBindings {
            pub(super) fn feature_bits(&self) -> u32 {
                let mut bits = 0;
                $($(if self.$field.is_some() {
                    bits |= SceneFeature::$feature as u32;
                })?)*
                bits
            }

            pub(super) fn same_layout(&self, other: &Self) -> bool {
                true $(&& (!matches!(BindingUse::$usage, BindingUse::Prepare)
                    || self.$field == other.$field))*
            }

            pub(super) fn same_paint(&self, other: &Self) -> bool {
                self.press_and_hold_handler == other.press_and_hold_handler
                $(&& (matches!(BindingUse::$usage, BindingUse::Input)
                    || self.$field == other.$field))*
            }
        }

        #[derive(Default)]
        pub(crate) struct ItemInputBindings {
            $($field: Option<Rc<$ty>>,)*
        }

        impl Node {
            $(
                #[doc(hidden)]
                pub fn $field(&self) -> Option<$ty> {
                    self.metadata.input.$field.as_ref()?.get()
                }

                #[doc(hidden)]
                pub fn $setter(&mut self, value: Option<$ty>) {
                    let binding = match self.mounted_item() {
                        Some(item) => item.owner().and_then(|owner| {
                            if owner.input.get().is_none() && value.is_none() {
                                return None;
                            }
                            let mut inputs = owner.input.get_or_init(Box::default).borrow_mut();
                            let slot = &mut inputs.$field;
                            if slot.as_deref() != value.as_ref() {
                                *slot = value.map(Rc::new);
                            }
                            slot.as_ref().map(|value| ItemBinding::Mounted(Rc::downgrade(value)))
                        }),
                        None => value.map(|value| ItemBinding::Inline(Rc::new(value))),
                    };
                    if binding != self.metadata.input.$field {
                        let storage = self.storage_mut();
                        let features = 0u32 $(| SceneFeature::$feature as u32)?;
                        if features != 0 && binding.is_some() != storage.data.metadata.input.$field.is_some() {
                            storage.snapshot.cache.invalidate_features();
                        }
                        storage.data.metadata.input.make_mut().$field = binding;
                    }
                }
            )*
        }
    }
}

item_bindings! {
    button_press_handle, set_button_press_handle: ButtonPressHandle, Paint => WindowEffects;
    range_position_handle, set_range_position_handle: RangePositionHandle, Prepare => GeometryObservation;
    combo_popup_handle, set_combo_popup_handle: ComboPopupHandle, Paint;
    widget_route, set_widget_route: WidgetRoute, Input;
    scale_rotate_handle, set_scale_rotate_handle: ScaleRotateHandle, Input => ScaleRotateGesture;
    swipe_handle, set_swipe_handle: SwipeHandle, Input;
    hover_handle, set_hover_handle: HoverHandle, Input;
    pointer_handle, set_pointer_handle: PointerHandle, Input;
    table_selection_drag, set_table_selection_drag: TableSelectionDragHandle, Paint;
    split_resize_handle, set_split_resize_handle: SplitResizeHandle, Paint;
    tumbler_items, set_tumbler_source: TumblerItems, Prepare;
    row_locator, set_row_locator: ListRowLocator, Prepare;
    list_text_search, set_list_text_search: ListTextSearch, Input;
    swipe_preview_handle, set_swipe_preview_handle: SwipePreviewHandle, Prepare;
}

impl ItemInputBindings {
    pub(crate) fn widget_route(&self) -> Option<WidgetRoute> {
        self.widget_route.as_deref().cloned()
    }
}

impl Node {
    #[doc(hidden)]
    pub fn push_scene_delegate_commit(&mut self, commit: SceneDelegateCommit) {
        Rc::make_mut(
            self.services_mut()
                .scene_delegate_commits
                .get_or_insert_with(Rc::default),
        )
        .push(commit);
    }

    pub(crate) fn scene_delegate_commits(&self) -> &[SceneDelegateCommit] {
        self.metadata
            .services
            .scene_delegate_commits
            .as_deref()
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn push_scene_loader_frame(&mut self, frame: LoaderFrame) {
        Rc::make_mut(
            self.services_mut()
                .scene_loader_frames
                .get_or_insert_with(Rc::default),
        )
        .push(frame);
    }

    pub(crate) fn scene_loader_frames(&self) -> &[LoaderFrame] {
        self.metadata
            .services
            .scene_loader_frames
            .as_deref()
            .map_or(&[], Vec::as_slice)
    }

    #[doc(hidden)]
    pub(crate) fn set_external_component(&mut self, component: ExternalComponent) {
        self.services_mut().external_component = Some(component);
    }

    #[doc(hidden)]
    pub fn set_loader_frame(&mut self, frame: LoaderFrame) {
        if self.metadata.services.loader_frame.as_ref() != Some(&frame) {
            self.services_mut().loader_frame = Some(frame);
        }
    }

    #[doc(hidden)]
    pub fn set_loader_mount(&mut self, mount: LoaderMount) {
        let next = mount.downgrade();
        if self.metadata.services.loader_mount.as_ref() != Some(&next) {
            self.services_mut().loader_mount = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn loader_mount(&self) -> Option<LoaderMount> {
        self.metadata.services.loader_mount.as_ref()?.resolve()
    }

    #[doc(hidden)]
    pub fn set_item_mount(&mut self, owner: &ItemMounts, slot: &str) {
        if self.metadata.services.mounted_item.is_none() {
            self.services_mut().mounted_item = Some(owner.item(slot));
        }
    }

    #[doc(hidden)]
    pub fn mounted_item(&self) -> Option<&MountedItem> {
        self.metadata.services.mounted_item.as_ref()
    }

    #[doc(hidden)]
    pub fn set_action_source(&mut self, source: action_trace::ActionSourceRef) {
        self.storage_mut().snapshot.action_source = Some(source);
    }

    #[doc(hidden)]
    pub fn action_source(&self) -> Option<&action_trace::ActionSourceRef> {
        self.0.snapshot.action_source.as_ref()
    }

    // A retired mount never falls back to a borrowed renderer from another
    // owner. Return a clone so no RefCell borrow survives into user code.
    fn layout_renderer<T: Clone>(
        &self,
        select: fn(&property::ItemLayoutServices) -> &Option<T>,
    ) -> Option<T> {
        match self.mounted_item() {
            Some(item) => select(&item.owner()?.services.get()?.borrow()).clone(),
            None => select(&self.metadata.services.inline_layout).clone(),
        }
    }

    fn update_layout_service(&mut self, write: impl FnOnce(&mut property::ItemLayoutServices)) {
        if let Some(item) = self.mounted_item() {
            if let Some(owner) = item.owner() {
                write(&mut owner.services.get_or_init(Box::default).borrow_mut());
            }
        } else {
            write(&mut self.services_mut().inline_layout);
        }
    }

    #[doc(hidden)]
    pub fn set_list_row_renderer(&mut self, renderer: ListRowRenderer) {
        self.update_layout_service(|services| services.list_rows = Some(renderer));
    }

    #[doc(hidden)]
    pub fn list_row_renderer(&self) -> Option<ListRowRenderer> {
        self.layout_renderer(|services| &services.list_rows)
    }

    #[doc(hidden)]
    pub fn set_list_section_renderer(&mut self, renderer: ListSectionRenderer) {
        self.update_layout_service(|services| services.list_sections = Some(renderer));
    }

    #[doc(hidden)]
    pub fn list_section_renderer(&self) -> Option<ListSectionRenderer> {
        self.layout_renderer(|services| &services.list_sections)
    }

    #[doc(hidden)]
    pub fn set_combo_option_renderer(&mut self, renderer: ComboOptionRenderer) {
        self.update_layout_service(|services| services.choice_options = Some(renderer));
    }

    #[doc(hidden)]
    pub fn combo_option_renderer(&self) -> Option<ComboOptionRenderer> {
        self.layout_renderer(|services| &services.choice_options)
    }

    /// Static projections are shared between unrelated owners.
    #[doc(hidden)]
    pub fn clear_item_mounts(&mut self) {
        if self.contains_scene_feature(SceneFeature::MountedItem) {
            let storage = self.storage_mut();
            storage.snapshot.cache.invalidate_features();
            let data = &mut storage.data;
            if data.metadata.services.mounted_item.is_some() {
                data.metadata.services.make_mut().mounted_item = None;
            }
            super::ChildSlots(&mut data.children).visit_feature_mut(
                SceneFeature::MountedItem,
                |_, child| {
                    child.clear_item_mounts();
                },
            );
        }
    }

    pub(crate) fn set_media_key(&mut self, key: usize) {
        // MediaSlot keys start at one and cannot wrap.
        let next = std::num::NonZeroUsize::new(key);
        if self.metadata.services.media_key != next {
            self.services_mut().media_key = next;
        }
    }

    #[doc(hidden)]
    pub fn media_key(&self) -> Option<usize> {
        self.metadata
            .services
            .media_key
            .map(std::num::NonZeroUsize::get)
    }

    #[doc(hidden)]
    pub fn set_window_registrations(&mut self, registrations: WindowRegistrations) {
        let Some(owner) = self.mounted_item().and_then(MountedItem::owner) else {
            return;
        };
        let source = if registrations.is_empty() {
            if let Some(slot) = owner.window.get() {
                slot.borrow_mut().take();
            }
            None
        } else {
            let slot = owner.window.get_or_init(Box::default);
            let mut current = slot.borrow_mut();
            if current.as_deref() != Some(&registrations) {
                if let (Some(next), Some(before)) = (
                    &registrations.canvas,
                    current.as_ref().and_then(|prev| prev.canvas.as_ref()),
                ) {
                    next.retain_progress(before);
                }
                *current = Some(Rc::new(registrations));
            }
            current.as_ref().map(|value| WindowRegistrationSource {
                current: Rc::downgrade(value),
                canvas: value.canvas.is_some(),
            })
        };
        if source != self.metadata.services.window_registrations {
            self.services_mut().window_registrations = source;
        }
    }

    #[doc(hidden)]
    pub fn window_registrations(&self) -> Option<Rc<WindowRegistrations>> {
        let source = self.metadata.services.window_registrations.as_ref()?;
        let owner = self.mounted_item()?.owner()?;
        let current = owner.window.get()?.borrow();
        let current = current.as_ref()?;
        (source.current.as_ptr() == Rc::as_ptr(current)).then(|| current.clone())
    }

    #[doc(hidden)]
    pub fn timers(&self) -> Vec<TimerRegistration> {
        self.window_registrations()
            .map_or_else(Vec::new, |source| source.timers.clone())
    }

    #[doc(hidden)]
    pub fn native_dialogs(&self) -> Vec<NativeDialogRegistration> {
        self.window_registrations()
            .map_or_else(Vec::new, |source| source.native_dialogs.clone())
    }

    #[doc(hidden)]
    pub fn image_playback(&self) -> Option<Rc<ImagePlaybackRegistration>> {
        self.window_registrations()?.image_playback.clone()
    }

    #[doc(hidden)]
    pub fn set_viewport_handle(&mut self, handle: &ViewportHandle) {
        let next = handle.downgrade();
        if self.metadata.services.viewport.as_ref() != Some(&next) {
            self.services_mut().viewport = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn set_scroll_target(&mut self, handle: &ViewportHandle) {
        let next = handle.downgrade();
        if self.metadata.services.attached_viewport.as_ref() != Some(&next) {
            self.services_mut().attached_viewport = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn viewport_target(&self) -> Option<&ViewportTarget> {
        self.metadata
            .services
            .viewport
            .as_ref()
            .filter(|_| self.mounted_item().is_none_or(MountedItem::is_live))
    }

    #[doc(hidden)]
    pub fn viewport_handle(&self) -> Option<ViewportHandle> {
        self.viewport_target()?.resolve()
    }

    #[doc(hidden)]
    pub fn scroll_target(&self) -> Option<ViewportHandle> {
        self.metadata.services.attached_viewport.as_ref()?.resolve()
    }

    #[doc(hidden)]
    pub fn set_focus_handle(&mut self, handle: &FocusHandle) {
        let next = handle.target();
        if self.metadata.input.focus_target.as_ref() != Some(&next) {
            self.bindings_mut().focus_target = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn focus_target(&self) -> Option<&FocusTarget> {
        self.metadata.input.focus_target.as_ref()
    }

    #[doc(hidden)]
    pub fn focus_target_id(&self) -> Option<FocusTargetId> {
        self.focus_target()?.identity()
    }

    #[doc(hidden)]
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.focus_target()?.resolve()
    }

    #[doc(hidden)]
    pub fn set_initial_focus(&mut self, handle: &FocusHandle) {
        let next = handle.target();
        if self.metadata.input.initial_focus_target.as_ref() != Some(&next) {
            self.bindings_mut().initial_focus_target = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn initial_focus_handle(&self) -> Option<FocusHandle> {
        self.metadata.input.initial_focus_target.as_ref()?.resolve()
    }

    #[doc(hidden)]
    pub fn set_accessible_label(&mut self, handle: &GeometryHandle) {
        let next = handle.target();
        if self.metadata.input.accessible_label.as_ref() != Some(&next) {
            self.bindings_mut().accessible_label = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn accessible_label(&self) -> Option<&GeometryTarget> {
        self.metadata.input.accessible_label.as_ref()
    }

    #[doc(hidden)]
    pub fn set_geometry_handle(&mut self, handle: &GeometryHandle) {
        let next = handle.target();
        if self.metadata.services.geometry_target.as_ref() != Some(&next) {
            self.services_mut().geometry_target = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn set_instance_geometry_handle(&mut self, handle: &GeometryHandle) {
        let next = handle.target();
        if self.metadata.services.instance_geometry_target.as_ref() != Some(&next) {
            self.services_mut().instance_geometry_target = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn geometry_target(&self) -> Option<&GeometryTarget> {
        self.metadata.services.geometry_target.as_ref()
    }

    #[doc(hidden)]
    pub fn geometry_handle(&self) -> Option<GeometryHandle> {
        self.geometry_target()?.resolve()
    }

    #[doc(hidden)]
    pub fn geometry_targets(&self) -> impl Iterator<Item = &GeometryTarget> {
        self.metadata
            .services
            .geometry_target
            .iter()
            .chain(self.metadata.services.instance_geometry_target.iter())
    }

    #[doc(hidden)]
    pub fn set_pointer_hit_test(&mut self, test: PointerHitTest) {
        let next = test;
        if self.metadata.input.pointer_hit_test.as_ref() != Some(&next) {
            self.bindings_mut().pointer_hit_test = Some(next);
        }
    }

    #[doc(hidden)]
    pub fn accepts_pointer_point(&self, point: Point2D) -> bool {
        self.metadata
            .input
            .pointer_hit_test
            .as_ref()
            .is_none_or(|test| test.accepts(point))
    }
}
