use super::*;

impl<C: Component> Application<C> {
    pub(super) fn dispatch_scale_rotate(&mut self, scene: &Node, event: scale_rotate::Delivery) {
        event.apply(&mut self.component, scene);
    }

    fn apply_scale_rotate(&mut self, event: scale_rotate::Delivery) {
        let scene = self.frame.scene().clone();
        self.apply_scale_rotate_in(&scene, event);
    }

    fn apply_scale_rotate_in(&mut self, scene: &Node, event: scale_rotate::Delivery) {
        if event.event == "started" {
            let mut cancels_scroll = true;
            let handoff = self.scale_rotate.exclusive_handoff();
            if let scale_rotate::GrabHandoff::Contacts(pair) = handoff {
                let contacts = pair
                    .map(|scale_rotate::ContactId(device, id)| PointerContact::Touch(device, id));
                for contact in contacts {
                    self.cancel_pointer_contact(contact);
                }
                cancels_scroll = self.scroll_contact.is_some_and(|scroll| {
                    matches!(PointerContact::for_scroll(scroll), PointerContact::Touch(device, id)
                        if handoff.includes(scale_rotate::ContactId(device, id)))
                });
            } else {
                self.cancel_all_pointers();
            }
            if cancels_scroll {
                self.input.finish_touch_range();
                if matches!(
                    self.scroll_contact,
                    Some(ScrollContact::Touch(_, _, TouchRoute::Split))
                ) {
                    self.input.finish_split_resize();
                    self.input.pointer_leave();
                }
                self.scroll_contact = None;
                self.pending_clipboard = None;
                self.input.cancel_press();
            }
        }
        self.dispatch_scale_rotate(scene, event);
        self.refresh_after_update(false);
    }

    pub(super) fn apply_scale_rotate_batch(&mut self, events: [Option<scale_rotate::Delivery>; 2]) {
        if events.iter().all(Option::is_none) {
            return;
        }
        let starting = events[0]
            .as_ref()
            .is_some_and(|event| event.event == "started");
        let scene = self.frame.scene().clone();
        for event in events.into_iter().flatten() {
            if !starting || event.event != "updated" || self.scale_rotate.is_active() {
                self.apply_scale_rotate_in(&scene, event);
            }
        }
    }

    pub(super) fn cancel_scale_rotate(&mut self) {
        if let Some(event) = self.scale_rotate.reset() {
            self.apply_scale_rotate(event);
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    pub(crate) fn update_trackpad_gesture(
        &mut self,
        device: DeviceId,
        phase: TouchPhase,
        delta: scale_rotate::TrackpadDelta,
    ) {
        let Some(layout) = self.frame.layout() else {
            return;
        };
        if self.scroll_contact.is_some() && !self.scale_rotate.is_active() {
            return;
        }
        let deliveries = self.scale_rotate.trackpad(
            &scale_rotate::Context {
                scene: self.frame.scene(),
                layout,
                input: &self.input,
            },
            device,
            scale_rotate::phase(phase),
            delta,
        );
        self.apply_scale_rotate_batch(deliveries);
    }

    pub(super) fn tick_button_holds(&mut self, now: Instant) {
        let pending = self.input.delay_deadline().is_some();
        if let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.advance_delay(self.frame.scene(), layout, now))
        {
            self.apply_control(action);
        } else if pending
            && self.input.delay_deadline().is_none()
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
        if let Some((target, event)) = self.frame.layout().and_then(|layout| {
            self.input
                .advance_button_hold(self.frame.scene(), layout, now)
        }) {
            self.last_button_click = None;
            match event {
                xrack_layout::ButtonHoldEvent::Repeat => {
                    self.activate(Some(target), xrack_runtime::action_trace::Origin::Repeat);
                }
                xrack_layout::ButtonHoldEvent::PressAndHold => {
                    if self
                        .component
                        .dispatch_at(self.frame.scene(), &target.path, event.handler())
                    {
                        self.refresh_scene();
                    }
                }
            }
        }
    }
}
