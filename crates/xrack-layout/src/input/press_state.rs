use super::*;

impl Interaction {
    pub fn key_press(&mut self, key: ActivationKey) {
        self.cancel_delay();
        self.button_hold = None;
        self.key_activation_claimed = None;
        self.key_pressed = self.focused.clone().map(|t| (key, t));
        self.key_standard_button = None;
    }

    pub fn key_press_with_scene(&mut self, scene: &Node, key: ActivationKey) {
        self.key_press(key);
        if let Some(target) = self.focused.clone() {
            self.start_button_contact(scene, target, ButtonContactSource::Key(key));
        }
        self.key_standard_button = self
            .focused
            .as_ref()
            .and_then(|target| scene.at_path(&target.path))
            .and_then(Node::standard_button_kind);
    }

    pub fn key_release(&mut self, key: ActivationKey) -> Option<&'static str> {
        self.key_release_target(key).and_then(|target| target.id)
    }

    pub fn key_release_target(&mut self, key: ActivationKey) -> Option<Target> {
        if self.key_pressed.as_ref()?.0 != key {
            return None;
        }
        let (_, target) = self.key_pressed.take()?;
        self.finish_button_contact(
            ButtonContactSource::Key(key),
            self.focused.as_ref() == Some(&target),
        );
        if self.button_hold.as_ref().is_some_and(
            |repeat| matches!(repeat.source, DelaySource::Key(pressed) if pressed == key),
        ) {
            self.button_hold = None;
        }
        self.key_standard_button = None;
        let claimed = self.key_activation_claimed.take() == Some(key);
        if self
            .delay_hold
            .as_ref()
            .is_some_and(|hold| matches!(hold.source, DelaySource::Key(pressed) if pressed == key))
        {
            self.cancel_delay();
        }
        (!claimed && self.focused.as_ref() == Some(&target)).then_some(target)
    }

    pub fn key_release_with_scene(&mut self, scene: &Node, key: ActivationKey) -> Option<Target> {
        let kind = self.key_standard_button;
        let target = self.key_release_target(key)?;
        let node = target.node_in(scene)?;
        (node.standard_button_kind() == kind).then_some(target)
    }

    pub fn cancel_press(&mut self) {
        self.text_selection_scroll = None;
        self.pressed_scene_texture = None;
        self.editor_press = None;
        self.last_editor_click = None;
        self.button_press_events.extend(
            self.button_contacts
                .drain(..)
                .map(|contact| (contact, "canceled")),
        );
        for handle in self.published_button_presses.drain(..) {
            handle.publish(false);
        }
        if self.touch_table_drag_claimed() {
            self.pointer = None;
        }
        self.cancel_window_move();
        self.cancel_scroll_gesture();
        self.cancel_delay();
        self.button_hold = None;
        self.pointer_activation_claimed = false;
        self.key_activation_claimed = None;
        self.dialog_backdrop = None;
        self.pressed = None;
        self.press_origin = None;
        self.scroll_bar_press = None;
        self.pressed_radio = None;
        self.pressed_list_row = None;
        self.pressed_tree_indicator = false;
        self.pressed_table_column = None;
        self.pressed_body_column = None;
        self.pressed_control_part = None;
        self.pressed_standard_button = None;
        self.table_resize = None;
        self.table_row_resize = None;
        self.table_column_move = None;
        self.table_row_move = None;
        self.table_drag_selection = None;
        self.clear_split_drag();
        self.range_pointer = RangePointerMotion::default();
        self.slider_fraction = None;
        self.clear_range_preview();
        self.spin_pressed = None;
        self.key_pressed = None;
        self.range_keys.clear();
    }

    /// Targets whose mutable interaction can affect the window's paint.
    #[doc(hidden)]
    pub fn window_paint_targets(&self) -> impl Iterator<Item = &[usize]> {
        [
            self.hovered.as_ref(),
            self.pressed.as_ref(),
            self.focused.as_ref(),
            self.key_pressed.as_ref().map(|(_, target)| target),
            self.button_hold.as_ref().map(|hold| &hold.target),
            self.table_edit.as_ref().map(|edit| &edit.target),
        ]
        .into_iter()
        .flatten()
        .map(|target| target.path.as_slice())
    }

    pub fn is_hovered(&self, path: &[usize]) -> bool {
        self.hovered.as_ref().is_some_and(|t| t.path == path)
    }

    pub fn is_focused(&self, path: &[usize]) -> bool {
        self.focused.as_ref().is_some_and(|t| t.path == path)
    }
    /// Publish pressed state only for observed buttons which still own a live input.
    pub fn publish_button_presses(&mut self, scene: &Node, layout: &LayoutNode) {
        let mut next = Vec::new();
        if !self.menu_open() && !self.choice_open() {
            let pointer = self
                .pressed
                .as_ref()
                .filter(|target| self.hovered.as_ref() == Some(*target));
            let key = self
                .key_pressed
                .as_ref()
                .map(|(_, target)| target)
                .filter(|target| self.focused.as_ref() == Some(*target));
            let touch = self.scroll_gesture.as_ref().and_then(|gesture| {
                let point = gesture.touch_point?;
                let Some(Hit::Target(target)) = gesture.grab.first_observer() else {
                    return None;
                };
                (!gesture.motion.dragging
                    && self.target_at(scene, layout, point).as_ref() == Some(target))
                .then_some(target)
            });
            let scope = self.active_dialog(layout).unwrap_or_default();
            for target in [pointer, key, touch].into_iter().flatten() {
                if target.path.starts_with(scope)
                    && valid(target, scene, layout)
                    && let Some(handle) = target
                        .node_in(scene)
                        .and_then(|node| node.button_press_handle())
                        .as_ref()
                    && !next.contains(handle)
                {
                    next.push(handle.clone());
                }
            }
            for contact in &self.button_contacts {
                if let ButtonContactSource::Scene(finger) = contact.source
                    && self.scene_controls.iter().any(|control| {
                        control.finger == finger
                            && control.pressed
                            && control.target == contact.target
                    })
                    && contact.target.path.starts_with(scope)
                    && scene_control_live(&contact.target, scene, layout)
                    && contact
                        .target
                        .node_in(scene)
                        .and_then(|node| node.button_press_handle())
                        .as_ref()
                        == Some(&contact.handle)
                    && !next.contains(&contact.handle)
                {
                    next.push(contact.handle.clone());
                }
            }
        }
        for old in &self.published_button_presses {
            if !next.contains(old) {
                old.publish(false);
            }
        }
        for handle in &next {
            handle.publish(true);
        }
        self.published_button_presses = next;
    }

    pub(super) fn start_button_contact(
        &mut self,
        scene: &Node,
        target: Target,
        source: ButtonContactSource,
    ) {
        let Some(handle) = target
            .node_in(scene)
            .and_then(|node| node.button_press_handle())
        else {
            return;
        };
        self.finish_button_contact(source, false);
        if handle.cancel_animation() {
            self.button_press_events.push((
                ButtonContact {
                    source,
                    target: target.clone(),
                    handle: handle.clone(),
                },
                "canceled",
            ));
        }
        self.button_press_events.push((
            ButtonContact {
                source,
                target: target.clone(),
                handle: handle.clone(),
            },
            "pressed",
        ));
        self.button_contacts.push(ButtonContact {
            source,
            target,
            handle,
        });
    }

    pub(super) fn finish_button_contact(
        &mut self,
        source: ButtonContactSource,
        released: bool,
    ) -> bool {
        let Some(index) = self
            .button_contacts
            .iter()
            .position(|contact| contact.source == source)
        else {
            return false;
        };
        self.button_press_events.push((
            self.button_contacts.remove(index),
            if released { "released" } else { "canceled" },
        ));
        true
    }

    /// Publish the reactive state before delivering events to their original buttons.
    pub fn dispatch_button_press_events(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        layout: &LayoutNode,
    ) -> bool {
        self.publish_button_presses(scene, layout);
        if self.button_contacts.is_empty() && self.button_press_events.is_empty() {
            return false;
        }
        let scope = self.active_dialog(layout).unwrap_or_default().to_vec();
        let popup = self.menu_open() || self.choice_open();
        let focused = self.focused.as_ref();
        let pointer = self.pressed.as_ref();
        let key_pressed = self.key_pressed.as_ref();
        let gesture = self.scroll_gesture.is_some();
        self.button_contacts.retain(|contact| {
            let live = if matches!(contact.source, ButtonContactSource::Scene(_)) {
                scene_control_live(&contact.target, scene, layout)
            } else {
                valid(&contact.target, scene, layout)
            };
            let current = contact.target.path.starts_with(&scope)
                && !popup
                && live
                && contact
                    .target
                    .node_in(scene)
                    .and_then(|node| node.button_press_handle())
                    .as_ref()
                    == Some(&contact.handle)
                && match contact.source {
                    ButtonContactSource::Pointer => pointer == Some(&contact.target),
                    ButtonContactSource::Gesture => gesture,
                    ButtonContactSource::Scene(finger) => {
                        self.scene_controls.iter().any(|control| {
                            control.finger == finger && control.target == contact.target
                        })
                    }
                    ButtonContactSource::Key(key) => {
                        focused == Some(&contact.target)
                            && key_pressed.is_some_and(|(pressed, target)| {
                                key == *pressed && target == &contact.target
                            })
                    }
                };
            if !current {
                self.button_press_events.push((
                    ButtonContact {
                        source: contact.source,
                        target: contact.target.clone(),
                        handle: contact.handle.clone(),
                    },
                    "canceled",
                ));
            }
            current
        });
        let mut handled = false;
        for (contact, event) in std::mem::take(&mut self.button_press_events) {
            if contact
                .target
                .node_in(scene)
                .and_then(|node| node.button_press_handle())
                .as_ref()
                == Some(&contact.handle)
            {
                handled |= component.dispatch_at(scene, &contact.target.path, event);
            }
        }
        handled
    }

    pub fn is_pressed(&self, path: &[usize]) -> bool {
        self.is_scene_control_pressed(path) || self.is_physical_control_pressed(path)
    }

    pub(super) fn is_physical_control_pressed(&self, path: &[usize]) -> bool {
        (self.pressed.as_ref().is_some_and(|t| t.path == path)
            && self.is_hovered(path)
            && self.pressed_list_row == self.hovered_list_row
            && self.pressed_standard_button == self.hovered_standard_button)
            || self
                .key_pressed
                .as_ref()
                .is_some_and(|(_, t)| t.path == path)
            || self.button_hold.as_ref().is_some_and(|repeat| {
                matches!(repeat.source, DelaySource::Touch(_)) && repeat.target.path == path
            })
    }
}
