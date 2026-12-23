use super::*;

impl Instance {
    pub(super) fn register_window_content(
        &self,
        element: &Element,
        node: &mut Node,
        pending: &mut DeferredBindings,
    ) -> Result<()> {
        let canvas_notifications = element.handlers.contains_key("canvas-frame-result");
        let has_window_registrations = canvas_notifications
            || element.media_source_file.is_some()
            || matches!(element.visual, Visual::Builtin(ItemKind::AnimatedImage))
            || !element.sound_effects.is_empty()
            || !element.timers.is_empty()
            || !element.objects.is_empty()
            || !element.native_dialogs.is_empty();
        let mut registrations = xrack_runtime::WindowRegistrations::default();
        if canvas_notifications {
            self.register_canvas(element, node, &mut registrations, pending)?;
        }
        self.register_media(element, node, &mut registrations)?;
        if !node.expander_collapsed() {
            self.register_effects(element, node, &mut registrations)?;
        }
        if has_window_registrations {
            node.set_window_registrations(registrations);
        }
        Ok(())
    }

    fn register_canvas(
        &self,
        element: &Element,
        node: &Node,
        registrations: &mut xrack_runtime::WindowRegistrations,
        pending: &mut DeferredBindings,
    ) -> Result<()> {
        let canvas_image_requests = pending.canvas_image_requests.take();
        let canvas_request_commands = pending.canvas_request_commands.take();
        let canvas_request_sources = pending.canvas_request_sources.take();
        let state = Rc::downgrade(&self.0);
        let key = element.key.clone();
        registrations.canvas = xrack_runtime::CanvasFrameRegistration::new(node, move |result| {
            let Some(state) = state.upgrade() else {
                return false;
            };
            let owner = Instance(state, None);
            let Some(handler) = owner
                .definition()
                .root
                .find_key(&key)
                .and_then(|element| element.handlers.get("canvas-frame-result"))
            else {
                return false;
            };
            let args = [
                result.id.into(),
                result.pixels.into(),
                result.data_url.into(),
                result.width.into(),
                result.error.into(),
                result.image.into(),
            ];
            owner.handle_result(owner.execute(handler, &args).map(|_| true))
        });
        if let Some(canvas) = &mut registrations.canvas
            && let Some(requests) = canvas_image_requests
        {
            for row in requests.model().snapshot() {
                let (
                    Some(Value::Int(id)),
                    Some(Value::String(source)),
                    Some(Value::Int(width)),
                    Some(Value::Int(height)),
                ) = (
                    row.field("id"),
                    row.field("source"),
                    row.field("width"),
                    row.field("height"),
                )
                else {
                    return Err(evaluation("invalid Canvas image request"));
                };
                canvas.add_image_request(xrack_runtime::CanvasImageRequest {
                    id: *id,
                    source: source.clone(),
                    size: [*width, *height],
                });
            }
        }
        if xrack_runtime::CanvasFrameRegistration::needs_drawing(node)
            && let Some(canvas) = &mut registrations.canvas
            && let Some(commands) = canvas_request_commands
        {
            canvas.set_drawing(node, commands.model(), read_canvas_command);
        }
        if xrack_runtime::CanvasFrameRegistration::needs_drawing(node)
            && let Some(canvas) = &mut registrations.canvas
            && let Some(sources) = canvas_request_sources
        {
            for row in sources.model().snapshot() {
                let source = read_canvas_source(&row)
                    .ok_or_else(|| evaluation("invalid Canvas snapshot source"))?;
                canvas.add_source(source, read_canvas_command);
            }
        }
        Ok(())
    }

    fn register_media(
        &self,
        element: &Element,
        node: &mut Node,
        registrations: &mut xrack_runtime::WindowRegistrations,
    ) -> Result<()> {
        if let Some(file) = &element.media_source_file {
            registrations.media = Some(self.media_slot(&element.key).populate(node, file));
        }
        if matches!(element.visual, Visual::Builtin(ItemKind::AnimatedImage)) {
            let state = Rc::downgrade(&self.0);
            let key = element.key.clone();
            registrations.image_playback =
                Some(self.playback_slot(&key).populate(node, move || {
                    let Some(state) = state.upgrade() else {
                        return false;
                    };
                    let owner = Instance(state, None);
                    let Some(element) = owner.definition().root.find_key(&key) else {
                        return false;
                    };
                    element.handlers.get("finished").is_some_and(|handler| {
                        !handler.body.is_empty()
                            && owner.handle_result(owner.execute(handler, &[]).map(|_| true))
                    })
                }));
        }
        for &(name, ref spec) in &element.animations {
            if let Some(animation) = self.animation(spec)? {
                node.set_animation(name, animation);
            }
        }
        Ok(())
    }

    fn register_effects(
        &self,
        element: &Element,
        node: &mut Node,
        registrations: &mut xrack_runtime::WindowRegistrations,
    ) -> Result<()> {
        for effect in &element.sound_effects {
            let source = match self.binding_value(effect, "source")? {
                Some(Value::String(value)) => value,
                _ => String::new(),
            };
            let volume = match self.binding_value(effect, "volume")? {
                Some(Value::Float(value)) => value,
                _ => 1.0,
            };
            let muted = self.binding_value(effect, "muted")? == Some(Value::Bool(true));
            let loops = match self.binding_value(effect, "loops")? {
                Some(Value::Int(value)) => value,
                _ => 1,
            };
            let cutoff = match self.binding_value(effect, "low-pass-cutoff")? {
                Some(Value::Float(value)) => value,
                _ => 0.0,
            };
            let spatial = if self.binding_value(effect, "spatial")? == Some(Value::Bool(true)) {
                let mut settings = xrack_runtime::SoundSpatial::default();
                for (name, _) in xrack_syntax::builtins::SOUND_SPATIAL_FIELDS {
                    if let Some(value) = self.binding_value(effect, name)? {
                        settings.set_binding(name, value);
                    }
                }
                Some(settings.stereo_gains())
            } else {
                None
            };
            let file = effect.media_source_file.as_deref().unwrap_or_default();
            registrations.sound_effects.push(
                self.media_slot(&effect.key)
                    .sound_effect(file, &source, volume, muted)
                    .with_sound_loops(loops)
                    .with_sound_spatial(spatial)
                    .with_sound_low_pass(cutoff),
            );
        }
        self.register_timers(element, node, &mut registrations.timers)?;
        for dialog in &element.native_dialogs {
            registrations
                .native_dialogs
                .extend(self.native_dialog_registration(dialog)?);
        }
        Ok(())
    }
}
