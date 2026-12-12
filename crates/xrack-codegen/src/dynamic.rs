use super::*;

impl<'a> Generator<'a> {
    pub(super) fn dynamic_expression(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let names: Vec<_> = op.attr("value")?.split(':').collect();
        let [verb, component, members @ ..] = names.as_slice() else {
            return Err("invalid dynamic component operation".into());
        };
        let component_type = ident(component);
        let receiver = context.receiver;
        let slot = dynamic_children(owner(op));
        let dynamic_children = quote!(#receiver.__state.#slot);
        let arg = |index| self.expr_in(self.operand(op, index)?, context);
        let scene_repeater = self
            .elements
            .get(owner(op))
            .is_some_and(|element| element.item_kind() == Some(ItemKind::Repeater3D));
        let scene_loader = self
            .elements
            .get(owner(op))
            .is_some_and(|element| element.item_kind() == Some(ItemKind::Loader3D));
        let argument_count = op
            .operand_count()
            .checked_sub(usize::from(scene_loader))
            .ok_or("missing Loader3D selection")?;
        let loader = scene_loader
            .then(|| -> Result<_, String> {
                let selected = arg(argument_count)?;
                let field = loader_slot(owner(op));
                let slot = quote!(#receiver.__state.__visuals.#field);
                let repeats = self.visuals.repeats.values().filter_map(move |repeat| {
                    let (loader, index) = repeat.loader?;
                    (loader == owner(op)
                        && repeat.delegates.first().is_some_and(|(_, delegate)| {
                            delegate.attribute("component") == Some(*component)
                        }))
                    .then_some((index, repeat))
                });
                Ok((slot, selected, repeats))
            })
            .transpose()?;
        if *verb == "item"
            && let Some((slot, selected, repeats)) = loader
        {
            let Type::Record(handle) = value_type(op)? else {
                return Err("Loader3D item requires a typed handle result".into());
            };
            let handle = ident(&handle);
            let cases = repeats.map(|(index, _)| {
                let index = Literal::i64_unsuffixed(index as i64);
                quote!(#index => #slot.mounted_handle(#index),)
            });
            return Ok(quote!(#handle { id: match #selected { #(#cases)* _ => 0i64 } }));
        }
        let scene = if scene_repeater {
            self.scene_repeater(owner(op))?
                .map(|(repeat, op)| -> Result<_, String> {
                    let field = repeat_field(repeat.index());
                    let model = self.expr_in(self.operand(op, 0)?, context)?;
                    Ok((quote!(#receiver.__state.__visuals.#field), model))
                })
                .transpose()?
        } else {
            None
        };
        if *verb == "count" && scene_repeater {
            return Ok(scene.map_or_else(
                || quote!(0i64),
                |(repeater, model)| quote!(#repeater.row_count(|| #model) as i64),
            ));
        }
        if *verb == "object-at" && scene_repeater {
            let Type::Record(handle) = value_type(op)? else {
                return Err("object-at requires a typed handle result".into());
            };
            let handle = ident(&handle);
            let index = arg(0)?;
            let id = scene.map_or_else(
                || quote!({ let _ = #index; 0i64 }),
                |(repeater, model)| quote!(#repeater.scene_handle_at(|| #model, #index)),
            );
            return Ok(quote!(#handle { id: #id }));
        }
        if *verb == "mount-url" {
            let source = arg(0)?;
            let Type::Record(handle) = value_type(op)? else {
                return Err("mount requires a component handle result".into());
            };
            let handle = ident(&handle);
            return Ok(quote!(#handle {
                id: #dynamic_children.mount_url_with_system_appearance(
                    #source, &#receiver.__state.__appearance
                )
            }));
        }
        if matches!(*verb, "mount" | "mount-async") {
            let fields = members.iter().map(|name| property_field("root", name));
            let values = (0..members.len()).map(arg).collect::<Result<Vec<_>, _>>()?;
            let captures: Vec<_> = (0..values.len())
                .map(|i| format_ident!("__xr_initial_{i}"))
                .collect();
            let inputs = format_ident!("__Inputs_{}", rust_name(component));
            let globals = (!self.globals.is_empty()).then(|| quote!(__globals: __xr_globals,));
            let locale = self.with_locale.then(|| quote!(__locale: __xr_locale,));
            let appearance = self
                .with_appearance
                .then(|| quote!(__appearance: __xr_appearance,));
            let capture_appearance = self
                .with_appearance
                .then(|| quote!(let __xr_appearance = #receiver.__state.__appearance.clone();));
            let capture_globals = (!self.globals.is_empty())
                .then(|| quote!(let __xr_globals = #receiver.__state.__globals.clone();));
            let capture_locale = self
                .with_locale
                .then(|| quote!(let __xr_locale = #receiver.__state.__locale.clone();));
            let Type::Record(handle) = value_type(op)? else {
                return Err("mount requires a component handle result".into());
            };
            let handle = ident(&handle);
            let create = quote! {
                let __xr_item = #component_type::__new(#inputs {
                    #(#fields: ::core::option::Option::Some({
                        let input = ::xrack_runtime::InputProperty::default();
                        input.set_if_changed_by(#captures, |_, _| false);
                        input
                    }),)*
                    #globals #locale #appearance ..::core::default::Default::default()
                });
                let weak = __xr_item.as_weak();
            };
            let mount = if *verb == "mount-async" {
                quote!(#dynamic_children.prepare(move || {
                    #create
                    ::core::result::Result::Ok(::xrack_runtime::LoadedExternal::new(__xr_item, weak))
                }))
            } else {
                quote!({ #create #dynamic_children.mount(__xr_item, weak) })
            };
            return Ok(quote!({
                #(let #captures = #values;)*
                #capture_globals
                #capture_locale
                #capture_appearance
                #handle { id: #mount }
            }));
        }
        let handle = arg(0)?;
        let id = quote!((#handle).id);
        let item = if let Some((slot, selected, repeats)) = loader {
            let cases = repeats.map(|(index, repeat)| {
                let selection = Literal::i64_unsuffixed(index as i64);
                let storage = repeat.storage_type(&rust_name(self.component_name));
                quote! {
                    #selection if #slot.matches_handle(#selection, __xr_id) => #slot
                        .read_mounted::<#storage>(#index)
                        .and_then(|repeater| repeater.with_event_row(
                            || 1, 0, ::xrack_runtime::ListModel::row_key(&1i64, 0), false,
                            |delegates| delegates.0.as_weak().upgrade(),
                        ).flatten()),
                }
            });
            quote!({
                let __xr_id = #id;
                match #selected {
                    #(#cases)*
                    _ => ::core::option::Option::<#component_type>::None,
                }
            })
        } else if scene_repeater {
            let writes_row = if let ("set", [member]) = (*verb, members) {
                self.elements.get(owner(op)).is_some_and(|element| {
                    element
                        .children_of(OperationKind::Instance)
                        .any(|instance| {
                            instance
                                .children_of(OperationKind::InstanceLink)
                                .any(|link| {
                                    link.attribute("name") == Some(*member)
                                        && self.operand(link, 0).is_ok_and(|target| {
                                            target.kind() != OperationKind::Read
                                        })
                                })
                        })
                })
            } else {
                false
            };
            scene.map_or_else(
                || quote!({ let _ = #id; ::core::option::Option::<#component_type>::None }),
                |(repeater, model)| {
                    if writes_row {
                        let allowed = self.scene_model_write_allowed(owner(op), receiver);
                        quote!({
                            let id = #id;
                            if #allowed {
                                #repeater.with_live_scene_handle(|| #model, id, |delegates| delegates.0.as_weak().upgrade()).flatten()
                            } else {
                                ::core::option::Option::None
                            }
                        })
                    } else {
                        quote!(#repeater
                            .with_scene_handle(|| #model, #id, |delegates| delegates.0.as_weak().upgrade())
                            .flatten())
                    }
                },
            )
        } else {
            quote!(#dynamic_children.get::<#component_type>(#id))
        };
        Ok(match (*verb, members) {
            ("remove", []) => quote!(#dynamic_children.remove(#id)),
            ("move", []) => {
                let index = arg(1)?;
                quote!(#dynamic_children.move_to(#id, #index))
            }
            ("is-mounted", []) if scene_repeater || scene_loader => quote!((#item).is_some()),
            ("is-mounted", []) => quote!(#dynamic_children.contains(#id)),
            ("status", []) => quote!(#dynamic_children.status(#id).to_owned()),
            ("get", [member]) => {
                let getter = getter("root", member, &value_type(op)?);
                let fallback = arg(1)?;
                quote!((#item).map_or_else(|| #fallback, |ui| ui.#getter()))
            }
            ("set", [member]) => {
                let setter = property_method("write", "root", member);
                let value = arg(1)?;
                quote!((#item).is_some_and(|ui| {
                    ui.#setter(#value);
                    true
                }))
            }
            ("call" | "call-value", [member]) => {
                let callback = callback_method("invoke_cb", "root", member);
                let has_value = *verb == "call-value";
                let first = if has_value { 2 } else { 1 };
                let args = (first..argument_count)
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                if has_value {
                    let fallback = arg(1)?;
                    quote!((#item).map_or_else(|| #fallback, |ui| ui.#callback(#(#args),*)))
                } else {
                    quote!((#item).is_some_and(|ui| {
                        ui.#callback(#(#args),*);
                        true
                    }))
                }
            }
            _ => return Err("invalid dynamic component operation".into()),
        })
    }

    pub(super) fn text_fragment(
        &self,
        value: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        if value.kind() == OperationKind::Literal {
            let text = serde_json::from_str::<String>(value.attr("value")?)
                .map_err(|error| error.to_string())?;
            Ok(quote!(::xrack_runtime::TextFragment::Static(#text)))
        } else if value.kind() == OperationKind::Read
            && owner(value) == "root"
            && VisualCacheGroup::for_subexpression(value).is_none()
        {
            let read = property_method("get_shared", "root", value.attr("value")?);
            let receiver = context.receiver;
            Ok(quote!(::xrack_runtime::TextFragment::Shared(#receiver.#read())))
        } else {
            let part = self.expr_in(value, context)?;
            Ok(quote!(::xrack_runtime::TextFragment::Owned(#part)))
        }
    }
}
