use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn scene_loader_registrations(
        &self,
        methods: &mut TokenStream,
    ) -> Result<(TokenStream, TokenStream), String> {
        let mut prepare = TokenStream::new();
        let mut attach = TokenStream::new();
        for (index, (&owner, &element)) in self.elements.iter().enumerate() {
            if element.item_kind() != Some(ItemKind::Loader3D) {
                continue;
            }
            let registration = format_ident!("__xr_loader3d_registration_{index}");
            if let Some(source) = element
                .children_of(OperationKind::Bind)
                .find(|bind| bind.property_id() == Some(Prop::SOURCE_URL))
            {
                let source = self.visual_value(source, &self.visuals)?;
                let slot = external_loader_slot(owner);
                prepare.extend(quote! {
                    self.__state.__visuals.#slot.inherit_system_appearance(&self.__state.__appearance);
                    let #registration = self.__state.__visuals.#slot.prepare_scene(&(#source));
                });
            } else {
                let slot = loader_slot(owner);
                prepare.extend(quote! {
                    let mut #registration = ::xrack_runtime::SceneLoaderRegistration::default();
                });
                for (candidate, template) in
                    element.children_of(OperationKind::Instance).enumerate()
                {
                    if self.empty_repeat(template) {
                        continue;
                    }
                    let model = template
                        .children_of(OperationKind::Repeat)
                        .next()
                        .ok_or("missing Loader3D candidate selection")?;
                    let repeat = self
                        .visuals
                        .repeats
                        .get(element_key(template)?)
                        .ok_or("missing Loader3D candidate storage")?;
                    let mode = self.expr(self.operand(model, 0)?)?;
                    let factory = self.repeat_delegate_factory(repeat, model, None)?;
                    let storage = repeat.storage_type(&rust_name(self.component_name));
                    prepare.extend(quote! {
                        {
                            let __xr_mode = #mode;
                            let __xr_slot = &self.__state.__visuals.#slot;
                            if __xr_mode > 0 {
                                #registration = __xr_slot.prepare_scene::<#storage>(
                                    #candidate,
                                    __xr_mode == 2,
                                    |repeater| repeater.prepare_first(&1i64, #factory),
                                    |repeater| repeater.with_event_row(
                                        || 1i64,
                                        0,
                                        ::xrack_runtime::ListModel::row_key(&1i64, 0),
                                        false,
                                        |delegates| delegates.0.__state.__binding_lifetime.loader_mount().clone(),
                                    ),
                                );
                            } else {
                                __xr_slot.clear(#candidate);
                            }
                        }
                    });
                }
            }
            if let Some(handler) = element
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attribute("name") == Some("unloaded"))
            {
                let slot = loader_slot(owner);
                let method = format_ident!("__xr_loader3d_unloaded_{index}");
                let body = self.statements(handler)?;
                methods.extend(quote!(fn #method(&self) { #body }));
                attach.extend(quote! {
                    let __xr_weak = self.as_weak();
                    #registration.watch_unload(&mut __xr_root, &self.__state.__visuals.#slot.lifecycle, move || {
                        if let Some(__xr_owner) = __xr_weak.upgrade() {
                            __xr_owner.#method();
                        }
                    });
                });
            }
            let loaded = if let Some(handler) = element
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attribute("name") == Some("loaded"))
            {
                let method = format_ident!("__xr_loader3d_loaded_{index}");
                let body = self.statements(handler)?;
                methods.extend(quote!(fn #method(&self) { #body }));
                quote!({
                    let __xr_weak = self.as_weak();
                    Some(move || {
                        if let Some(__xr_owner) = __xr_weak.upgrade() {
                            __xr_owner.#method();
                        }
                    })
                })
            } else {
                quote!(::core::option::Option::<fn()>::None)
            };
            attach.extend(quote!(#registration.attach(&mut __xr_root, #loaded);));
        }
        Ok((prepare, attach))
    }

    pub(super) fn append_area_2d_methods(&self, methods: &mut TokenStream) -> Result<(), String> {
        for (&owner, &element) in &self.elements {
            if element.item_kind() != Some(ItemKind::Area2D) {
                continue;
            }
            let mut arms = TokenStream::new();
            for handler in element.children_of(OperationKind::Handler) {
                let event = handler.attr("name")?;
                if xrack_syntax::builtins::area_2d_event(ItemKind::Area2D, event) {
                    let mut values = vec![quote!(__xr_tag.to_owned()), quote!(__xr_handle)];
                    if event == "area-crossed" && handler.parameters()?.len() == 3 {
                        values.push(quote!(__xr_fraction));
                    }
                    let body = self.typed_event_values(element, event, &values)?;
                    arms.extend(quote!(#event => { #body },));
                }
            }
            if !arms.is_empty() {
                let method = area_2d_method(owner);
                methods.extend(quote! {
                    fn #method(&self, signal: ::xrack_runtime::Area2DSignal, __xr_tag: &str, __xr_handle: i64, __xr_fraction: f64) {
                        match signal.name() { #arms _ => {} }
                    }
                });
            }
        }
        Ok(())
    }

    pub(super) fn append_scene_delegate_commits(
        &self,
        node: &Ident,
        out: &mut TokenStream,
        methods: &mut TokenStream,
    ) -> Result<(), String> {
        for (&owner, &element) in &self.elements {
            if element.item_kind() != Some(ItemKind::Repeater3D) {
                continue;
            }
            let mut listener = TokenStream::new();
            for handler in element.children_of(OperationKind::Handler) {
                let name = handler.attr("name")?;
                if ItemKind::Repeater3D.declaration().event(name).is_none() {
                    continue;
                }
                let parameters = handler.parameters()?;
                let [index, item] = parameters.as_slice() else {
                    return Err("expected a scene delegate event signature".into());
                };
                let Type::Record(handle) = &item.ty else {
                    return Err("expected a typed scene delegate handle".into());
                };
                let handle = ident(handle);
                let index = parameter_ident(&index.name);
                let item = parameter_ident(&item.name);
                let body = self.statements(handler)?;
                let added = name == "object-added";
                listener.extend(quote! {
                    if __xr_event.added == #added {
                        let #index = __xr_event.index;
                        let #item = #handle { id: __xr_event.handle };
                        #body
                    }
                });
            }
            if listener.is_empty() {
                continue;
            }
            let Some((repeater, _)) = self.scene_repeater(owner)? else {
                continue;
            };
            let field = repeat_field(repeater.index());
            let method = format_ident!("__xr_scene_delegate_{}", repeater.index());
            methods.extend(quote! {
                fn #method(&self, __xr_event: ::xrack_runtime::SceneDelegateEvent) {
                    #listener
                }
            });
            out.extend(quote! {
                let mut #node = #node;
                let __xr_weak = self.as_weak();
                if let Some(__xr_commit) = self.__state.__visuals.#field.scene_delegate_commit(move |__xr_event| {
                    if let Some(__xr_scene_owner) = __xr_weak.upgrade() {
                        __xr_scene_owner.#method(__xr_event);
                    }
                }) {
                    #node.push_scene_delegate_commit(__xr_commit);
                }
            });
        }
        Ok(())
    }

    pub(super) fn scene_repeater(
        &self,
        owner: &str,
    ) -> Result<Option<(&RepeatScope<'a>, OperationRef<'a>)>, String> {
        let repeater = *self.elements.get(owner).ok_or("missing Repeater3D")?;
        let template = repeater
            .children_of(OperationKind::Instance)
            .next()
            .ok_or("missing Repeater3D delegate")?;
        if self.empty_repeat(template) {
            return Ok(None);
        }
        let model = template
            .children_of(OperationKind::Repeat)
            .next()
            .ok_or("missing Repeater3D model")?;
        let repeat = self
            .visuals
            .repeats
            .get(element_key(template)?)
            .ok_or("missing Repeater3D storage")?;
        Ok(Some((repeat, model)))
    }

    pub(super) fn scene_model_write_allowed(
        &self,
        owner: &str,
        receiver: &TokenStream,
    ) -> TokenStream {
        use xrack_syntax::builtins::{SCENE_REPEATER_MODEL_ACCESS, SCENE_REPEATER_READ_WRITE};
        if self.elements.get(owner).is_some_and(|element| {
            element
                .children_of(OperationKind::Property)
                .any(|property| property.attribute("name") == Some(SCENE_REPEATER_MODEL_ACCESS))
        }) {
            let access = getter(owner, SCENE_REPEATER_MODEL_ACCESS, &Type::String);
            quote!(#receiver.#access() == #SCENE_REPEATER_READ_WRITE)
        } else {
            quote!(true)
        }
    }
}
