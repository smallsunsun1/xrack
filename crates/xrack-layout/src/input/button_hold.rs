use super::*;

impl Interaction {
    pub(super) fn begin_delay(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        source: DelaySource,
        now: Instant,
    ) -> bool {
        let scope = self.active_dialog(layout).unwrap_or_default();
        let Some(node) = scene.at_path(&target.path).filter(|node| {
            matches!(item_paint(node), ItemPaint::Button(ButtonStyle::Delay))
                && !node.boolean("checked", false)
                && target.path.starts_with(scope)
                && valid(&target, scene, layout)
        }) else {
            return false;
        };
        if self.menu_open() || self.choice_open() {
            return false;
        }
        self.delay_hold = Some(DelayHold::new(
            target,
            source,
            scope.to_vec(),
            Duration::from_millis(delay_millis(node)),
            now,
        ));
        true
    }

    pub fn begin_pointer_delay(&mut self, scene: &Node, layout: &LayoutNode, now: Instant) {
        if let Some(target) = self.pressed.clone() {
            self.pointer_activation_claimed =
                self.begin_delay(scene, layout, target, DelaySource::Pointer, now);
        }
    }

    pub fn begin_key_delay(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: ActivationKey,
        now: Instant,
    ) {
        if let Some((pressed, target)) = self.key_pressed.clone()
            && pressed == key
            && self.begin_delay(scene, layout, target, DelaySource::Key(key), now)
        {
            self.key_activation_claimed = Some(key);
        }
    }

    pub(super) fn begin_button_hold(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        source: DelaySource,
        now: Instant,
    ) -> bool {
        let scope = self.active_dialog(layout).unwrap_or_default();
        if !target.path.starts_with(scope)
            || !valid(&target, scene, layout)
            || self.menu_open()
            || self.choice_open()
        {
            return false;
        }
        let Some(timing) = target.node_in(scene).and_then(ButtonHoldTiming::from_node) else {
            return false;
        };
        self.button_hold = Some(ButtonHold::new(
            target,
            source,
            scope.to_vec(),
            timing,
            match source {
                DelaySource::Pointer => self.pointer,
                DelaySource::Touch(point) => Some(point),
                _ => None,
            },
            now,
        ));
        true
    }

    pub fn begin_pointer_button_hold(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> bool {
        self.pressed.clone().is_some_and(|target| {
            self.begin_button_hold(scene, layout, target, DelaySource::Pointer, now)
        })
    }

    pub fn begin_key_button_hold(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: ActivationKey,
        now: Instant,
    ) {
        if let Some((pressed, target)) = self.key_pressed.clone()
            && pressed == key
        {
            self.begin_button_hold(scene, layout, target, DelaySource::Key(key), now);
        }
    }

    pub fn button_hold_deadline(&self) -> Option<Instant> {
        self.button_hold.as_ref().and_then(|hold| hold.deadline)
    }

    pub fn advance_button_hold(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> Option<(Target, ButtonHoldEvent)> {
        let mut repeat = self.button_hold.take()?;
        let pointer_matches =
            |point| self.target_at(scene, layout, point).as_ref() == Some(&repeat.target);
        let pressed = match repeat.source {
            DelaySource::Pointer => {
                self.pressed.as_ref() == Some(&repeat.target)
                    && self.pointer.is_some_and(pointer_matches)
            }
            DelaySource::Key(key) => {
                self.focused.as_ref() == Some(&repeat.target)
                    && self
                        .key_pressed
                        .as_ref()
                        .is_some_and(|(held, target)| *held == key && target == &repeat.target)
            }
            DelaySource::Touch(point) => {
                self.scroll_gesture
                    .as_ref()
                    .is_some_and(|gesture| !gesture.motion.dragging)
                    && pointer_matches(point)
            }
            DelaySource::Accessibility => false,
        };
        if !pressed
            || self.menu_open()
            || self.choice_open()
            || self.active_dialog(layout).unwrap_or_default() != repeat.scope
            || !valid(&repeat.target, scene, layout)
            || repeat
                .target
                .node_in(scene)
                .and_then(ButtonHoldTiming::from_node)
                != Some(repeat.timing)
        {
            return None;
        }
        let event = repeat.sample(now);
        if event.is_some() {
            match repeat.source {
                DelaySource::Pointer => self.pointer_activation_claimed = true,
                DelaySource::Key(key) => self.key_activation_claimed = Some(key),
                DelaySource::Touch(_) => {
                    if let Some(gesture) = &mut self.scroll_gesture {
                        gesture.delay_touch = true;
                    }
                    if repeat.target.focusable
                        && repeat
                            .target
                            .node_in(scene)
                            .is_some_and(|node| node.boolean("focus-on-click", true))
                    {
                        self.set_focus_with_reason(
                            Some(repeat.target.clone()),
                            xrack_runtime::FocusReason::PointerClick,
                        );
                    }
                }
                DelaySource::Accessibility => {}
            }
        }
        let delivery = event.map(|event| (repeat.target.clone(), event));
        self.button_hold = Some(repeat);
        delivery
    }

    pub(super) fn cancel_touch_button_hold(&mut self) {
        if self
            .button_hold
            .as_ref()
            .is_some_and(|repeat| matches!(repeat.source, DelaySource::Touch(_)))
        {
            self.button_hold = None;
        }
    }

    fn delay_current(&self, hold: &DelayHold, scene: &Node, layout: &LayoutNode) -> bool {
        if self.focused.as_ref() != Some(&hold.target)
            || self.menu_open()
            || self.choice_open()
            || self.active_dialog(layout).unwrap_or_default() != hold.scope
            || !valid(&hold.target, scene, layout)
            || !scene.at_path(&hold.target.path).is_some_and(|node| {
                matches!(item_paint(node), ItemPaint::Button(ButtonStyle::Delay))
                    && !node.boolean("checked", false)
                    && Duration::from_millis(delay_millis(node)) == hold.duration
            })
        {
            return false;
        }
        match hold.source {
            DelaySource::Pointer => {
                self.pressed.as_ref() == Some(&hold.target)
                    && self.pointer.is_some_and(|point| {
                        self.target_at(scene, layout, point).as_ref() == Some(&hold.target)
                    })
            }
            DelaySource::Key(key) => self
                .key_pressed
                .as_ref()
                .is_some_and(|(current, target)| *current == key && target == &hold.target),
            DelaySource::Touch(point) => {
                self.target_at(scene, layout, point).as_ref() == Some(&hold.target)
            }
            DelaySource::Accessibility => true,
        }
    }

    pub fn advance_delay(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        now: Instant,
    ) -> Option<ControlInput> {
        let mut hold = self.delay_hold.take()?;
        if !self.delay_current(&hold, scene, layout) {
            return None;
        }
        if hold.sample(now) && !matches!(hold.source, DelaySource::Accessibility) {
            return Some(ControlInput {
                path: hold.target.path,
                action: ControlAction::DelayButton(true),
            });
        }
        self.delay_hold = Some(hold);
        None
    }

    pub fn accessibility_delay_click(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        now: Instant,
    ) -> Option<ControlInput> {
        let node = scene
            .at_path(&target.path)
            .filter(|node| matches!(item_paint(node), ItemPaint::Button(ButtonStyle::Delay)))?;
        if !valid(&target, scene, layout)
            || self.menu_open()
            || self.choice_open()
            || !target
                .path
                .starts_with(self.active_dialog(layout).unwrap_or_default())
        {
            return None;
        }
        self.accessibility_focus(target.clone());
        if node.boolean("checked", false) {
            self.cancel_delay();
            return Some(ControlInput {
                path: target.path,
                action: ControlAction::DelayButton(false),
            });
        }
        if let Some(hold) = self.delay_hold.take()
            && matches!(hold.source, DelaySource::Accessibility)
            && hold.target == target
            && self.delay_current(&hold, scene, layout)
        {
            return (now >= hold.deadline()).then_some(ControlInput {
                path: target.path,
                action: ControlAction::DelayButton(true),
            });
        }
        self.begin_delay(scene, layout, target, DelaySource::Accessibility, now);
        None
    }

    pub fn cancel_delay(&mut self) -> bool {
        self.delay_hold.take().is_some()
    }

    pub(super) fn cancel_touch_delay(&mut self) {
        if self
            .delay_hold
            .as_ref()
            .is_some_and(|hold| matches!(hold.source, DelaySource::Touch(_)))
        {
            self.cancel_delay();
        }
    }

    pub fn delay_deadline(&self) -> Option<Instant> {
        self.delay_hold
            .as_ref()
            .filter(|hold| hold.pending())
            .map(DelayHold::deadline)
    }

    pub fn delay_progress(&self, path: &[usize]) -> Option<(f32, bool)> {
        let hold = self
            .delay_hold
            .as_ref()
            .filter(|hold| hold.target.path == path)?;
        Some((hold.fraction, hold.pending()))
    }

    pub fn delay_accessibility(&self) -> Option<(&Target, bool)> {
        let hold = self
            .delay_hold
            .as_ref()
            .filter(|hold| matches!(hold.source, DelaySource::Accessibility))?;
        Some((&hold.target, !hold.pending()))
    }

    pub fn editor_value<'a>(&'a self, node: &'a Node) -> Cow<'a, str> {
        if is_spin_box(node.kind) {
            match &self.spin_draft {
                Some(draft) => Cow::Borrowed(&draft.text),
                None => Cow::Owned(spin_text(node)),
            }
        } else if matches!(node.kind, ItemKind::TableCell | ItemKind::TreeCell)
            && let Some(edit) = &self.table_edit
        {
            Cow::Borrowed(&edit.draft)
        } else {
            Cow::Borrowed(text_input_value(node))
        }
    }

    pub fn table_cell_editing(&self, path: &[usize]) -> bool {
        self.table_edit
            .as_ref()
            .is_some_and(|edit| edit.target.path == path)
    }
}
