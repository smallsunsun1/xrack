use super::*;

impl<'a> Generator<'a> {
    pub(super) fn emit_window_registrations(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            key,
            name,
            kind,
            scope,
            ..
        } = site;
        let registrations = format_ident!("{name}_window_registrations");
        let canvas_notifications = element
            .children_of(OperationKind::Handler)
            .any(|handler| handler.attribute("name") == Some("canvas-frame-result"));
        let has_window_registrations = matches!(
            element.item_kind(),
            Some(ItemKind::MediaPlayer | ItemKind::AnimatedImage)
        ) || canvas_notifications
            || element_children(element).any(|child| child.attribute("xr.object") == Some("true"))
            || element_children(element).any(|child| {
                matches!(
                    child.item_kind(),
                    Some(
                        ItemKind::Timer
                            | ItemKind::FrameAnimation
                            | ItemKind::GameClock
                            | ItemKind::SoundEffect
                            | ItemKind::FileDialog
                            | ItemKind::MessageDialog
                    )
                )
            });
        if has_window_registrations {
            out.extend(
                quote!(let mut #registrations = ::xrack_runtime::WindowRegistrations::default();),
            );
        }
        if canvas_notifications {
            self.emit_canvas_registration(site, out, &registrations)?;
        }
        if element.item_kind() == Some(ItemKind::MediaPlayer) {
            let slot = media_slot(key);
            let source =
                xrack_resources::visual::runtime_asset_source_file(element, self.entry_file);
            let source = source.as_ref();
            out.extend(quote!(#registrations.media = Some(self.__state.#slot.populate(&mut #name, #source));));
        }
        if element.item_kind() == Some(ItemKind::AnimatedImage) {
            let slot = playback_slot(key);
            let finished = format_ident!("{}_finished", slot);
            out.extend(quote! {
                let weak = self.as_weak();
                #registrations.image_playback = Some(
                    self.__state.#slot.populate(&mut #name, move || weak.upgrade().is_some_and(|ui| ui.#finished()))
                );
            });
        }
        for animation in element.children_of(OperationKind::Animate) {
            let key = animation.attr("name")?;
            let timing = self.animation_timing(animation, scope)?;
            out.extend(quote! {
                if let Some(timing) = #timing {
                    #name.set_animation(#key, timing);
                }
            });
        }
        let mut effects = TokenStream::new();
        self.emit_child_registrations(site, &mut effects, &registrations)?;
        if kind == Some(ItemKind::Expander) {
            out.extend(quote! { if !#name.expander_collapsed() { #effects } });
        } else {
            out.extend(effects);
        }
        if has_window_registrations {
            out.extend(quote!(#name.set_window_registrations(#registrations);));
        }
        Ok(())
    }

    fn emit_canvas_registration(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        registrations: &Ident,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            name,
            scope,
            ..
        } = site;
        let handler = self.typed_event_values_in(
            element,
            "canvas-frame-result",
            &[
                quote!(result.id),
                quote!(result.pixels),
                quote!(result.data_url),
                quote!(result.width),
                quote!(result.error),
                quote!(result.image),
            ],
            ExpressionContext::new(&quote!(ui)),
        )?;
        out.extend(quote! {
            let canvas_owner = self.as_weak();
            #registrations.canvas = ::xrack_runtime::CanvasFrameRegistration::new(&#name, move |result| {
                canvas_owner.upgrade().is_some_and(|ui| { #handler true })
            });
        });
        if let Some(binding) = element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::CANVAS_IMAGE_REQUESTS))
        {
            let requests = self.visual_value(binding, scope)?;
            out.extend(quote! {
                if let Some(canvas) = &mut #registrations.canvas {
                    for request in (#requests).snapshot() {
                        canvas.add_image_request(::xrack_runtime::CanvasImageRequest {
                            id: request.id, source: request.source, size: [request.width, request.height],
                        });
                    }
                }
            });
        }
        if let Some(binding) = element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::CANVAS_REQUEST_COMMANDS))
        {
            let commands = self.visual_value(binding, scope)?;
            let read = self.canvas_command_reader(binding)?;
            out.extend(quote! {
                if ::xrack_runtime::CanvasFrameRegistration::needs_drawing(&#name)
                    && let Some(canvas) = &mut #registrations.canvas
                {
                    canvas.set_drawing(&#name, &(#commands), #read);
                }
            });
        }
        if let Some(binding) = element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::CANVAS_REQUEST_SOURCES))
        {
            let Some(Type::RecordList(sources)) = operand_type(binding) else {
                return Err("invalid Canvas snapshot sources".into());
            };
            let (convert, read) = self.canvas_snapshot_readers(sources)?;
            let sources = self.visual_value(binding, scope)?;
            out.extend(quote! {
                if ::xrack_runtime::CanvasFrameRegistration::needs_drawing(&#name)
                    && let Some(canvas) = &mut #registrations.canvas
                {
                    for source in (#sources).snapshot() {
                        canvas.add_source((#convert)(source), #read);
                    }
                }
            });
        }
        Ok(())
    }

    fn emit_child_registrations(
        &self,
        site: ElementSite<'a, '_>,
        effects: &mut TokenStream,
        registrations: &Ident,
    ) -> Result<(), String> {
        let ElementSite { element, name, .. } = site;
        for object in
            element_children(element).filter(|child| child.attribute("xr.object") == Some("true"))
        {
            let field = crate::instance_field(element_key(object)?);
            effects.extend(quote! {
                self.__state.#field.__object_timers(&mut #registrations.timers);
                self.__state.#field.__observe_component(&mut #name);
            });
        }
        for timer in element_children(element).filter(|child| {
            matches!(
                child.require_item_kind(),
                Ok(ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock)
            )
        }) {
            let register = timer_member(element_key(timer)?, "register");
            effects.extend(quote! { #registrations.timers.extend(self.#register()); });
        }
        self.emit_sound_registrations(site, effects, registrations)?;
        for dialog in element_children(element).filter(|child| native_dialog(*child)) {
            let register = native_dialog_member(element_key(dialog)?, "register");
            effects.extend(quote!(#registrations.native_dialogs.extend(self.#register());));
        }
        Ok(())
    }

    fn emit_sound_registrations(
        &self,
        site: ElementSite<'a, '_>,
        effects: &mut TokenStream,
        registrations: &Ident,
    ) -> Result<(), String> {
        let ElementSite { element, .. } = site;
        for effect in element_children(element)
            .filter(|child| child.require_item_kind() == Ok(ItemKind::SoundEffect))
        {
            let slot = media_slot(element_key(effect)?);
            let file = xrack_resources::visual::runtime_asset_source_file(effect, self.entry_file);
            let file = file.as_ref();
            let source =
                self.binding_value_or(effect, "source", quote!(::std::string::String::new()))?;
            let volume = self.binding_value_or(effect, "volume", quote!(1.0_f64))?;
            let muted = self.binding_value_or(effect, "muted", quote!(false))?;
            let cutoff = effect
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::LOW_PASS_CUTOFF))
                .map(|binding| {
                    let value = self.visual_value(binding, &self.visuals)?;
                    Ok::<_, String>(quote!(.with_sound_low_pass(#value)))
                })
                .transpose()?;
            let loops = effect
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::LOOPS))
                .map(|binding| {
                    let value = self.visual_value(binding, &self.visuals)?;
                    Ok::<_, String>(quote!(.with_sound_loops(#value)))
                })
                .transpose()?;
            let spatial = effect
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::SPATIAL))
                .map(|binding| {
                    let enabled = self.visual_value(binding, &self.visuals)?;
                    let mut fields = Vec::new();
                    for (name, _) in xrack_syntax::builtins::SOUND_SPATIAL_FIELDS {
                        if let Some(binding) = effect
                            .children_of(OperationKind::Bind)
                            .find(|binding| binding.attribute("name") == Some(*name))
                        {
                            let field = ident(name);
                            let value = self.visual_value(binding, &self.visuals)?;
                            let value = match *name {
                                "distance-model" => {
                                    quote!(::xrack_runtime::SoundDistanceModel::named(&(#value)))
                                }
                                "spatial-mode" => {
                                    quote!(::xrack_runtime::SoundSpatialMode::named(&(#value)))
                                }
                                _ => value,
                            };
                            fields.push(quote!(#field: #value,));
                        }
                    }
                    Ok::<_, String>(quote!(.with_sound_spatial((#enabled).then(|| {
                        ::xrack_runtime::SoundSpatial {
                            #(#fields)*
                            ..::core::default::Default::default()
                        }.stereo_gains()
                    }))))
                })
                .transpose()?;
            effects.extend(quote! {
                #registrations.sound_effects.push(
                    self.__state.#slot.sound_effect(#file, &#source, #volume, #muted)#loops #spatial #cutoff
                );
            });
        }
        Ok(())
    }
}
