use super::*;

impl<'a> Generator<'a> {
    pub(super) fn instance_inputs(
        &self,
        instance: OperationRef<'a>,
        repeat: Option<OperationRef<'a>>,
        table: Option<OperationRef<'a>>,
    ) -> Result<TokenStream, String> {
        let mut inputs = BTreeMap::new();
        let receiver = quote!(__ui);
        let expression_context = ExpressionContext {
            repeat_parameters: repeat.is_some(),
            row_context: repeat.is_some(),
            ..ExpressionContext::new(&receiver)
        };
        let (context, parameters) = if let Some(repeat) = repeat {
            let repeat = RepeatRef::from_operation(repeat)?;
            let item = parameter_ident(repeat.item);
            let mut parameters = quote!(let #item = || __context.item(););
            if let Some(index) = repeat.index {
                let index = parameter_ident(index);
                parameters.extend(quote!(let #index = || __context.index();));
            }
            (quote!(let __context = __context.clone();), parameters)
        } else {
            (TokenStream::new(), TokenStream::new())
        };
        let key = element_key(instance)?;
        let instance_bindings = self.analysis.instances.get(key);
        let scene_owner = repeat.and_then(|_| {
            self.elements.iter().find_map(|(&owner, &element)| {
                (element.item_kind() == Some(ItemKind::Repeater3D)
                    && element
                        .children_of(OperationKind::Instance)
                        .any(|child| element_key(child).ok() == Some(key)))
                .then_some(owner)
            })
        });
        for input in instance_bindings
            .into_iter()
            .flat_map(|bindings| &bindings.inputs)
        {
            let binding = input.operation;
            let name = binding.attr("name")?;
            let value = if binding.kind() == OperationKind::Bind {
                let expression = self.expr_in(self.operand(binding, 0)?, expression_context)?;
                let factory = if binding.attribute("initial") == Some("true") {
                    format_ident!("initial_optional")
                } else {
                    format_ident!("bound_optional")
                };
                quote! {
                    ::core::option::Option::Some({
                        let __weak = __parent.clone();
                        #context
                        ::xrack_runtime::InputProperty::#factory(move || {
                            let __ui = Self { __state: __weak.upgrade()? };
                            __ui.__state.__binding_lifetime.track();
                            #parameters
                            ::core::option::Option::Some(#expression)
                        }).protect_binding()
                    })
                }
            } else {
                let link = self.instance_link_input(
                    self.operand(binding, 0)?,
                    repeat,
                    table,
                    scene_owner,
                )?;
                quote!(::core::option::Option::Some(#link))
            };
            inputs.insert(input.endpoint.clone(), (name, value));
        }
        if repeat.is_none() {
            let key = element_key(instance)?;
            for (path, forward) in &self.analysis.property_forwards {
                if path.len() <= 1 || forward.target.0 != key {
                    continue;
                }
                let forwarded = Self::take_forwarded_inputs(&forward.inputs);
                let endpoint = &path[1..];
                let input = match inputs.remove(endpoint) {
                    Some((_, existing)) => quote!(#forwarded.or_else(|| #existing)),
                    None => forwarded,
                };
                inputs.insert(endpoint.to_vec(), (forward.target.1, input));
            }
        }
        for input in instance_bindings
            .into_iter()
            .flat_map(|bindings| &bindings.state_inputs)
        {
            let name = input.name;
            let endpoint = &input.endpoint;
            let cases = &input.cases;
            let selector = self.operand(cases[0], 0)?;
            let owner = selector.attr("owner")?;
            let selected = if self.analysis.persistent_state_selectors.contains_key(owner) {
                let method = state_selector_name(owner);
                quote!(__ui.#method())
            } else {
                self.state_choice(selector, |condition| {
                    self.expr_in(condition, expression_context)
                })?
            };
            let mut choices = TokenStream::new();
            for &case in cases {
                let case = StateCaseRef::from_operation(case)?;
                let index = case.index;
                let value = case
                    .value
                    .defining_operation()
                    .ok_or("state value has no definition")?;
                let value = self.expr_in(value, expression_context)?;
                choices.extend(quote!(#index => ::core::option::Option::Some(#value),));
            }
            let base = inputs.remove(endpoint).map_or_else(
                || quote!(::core::default::Default::default()),
                |(_, base)| quote!((#base).unwrap_or_default()),
            );
            inputs.insert(
                endpoint.clone(),
                (
                    name,
                    quote! {
                        ::core::option::Option::Some({
                            let __base: ::xrack_runtime::InputProperty<_> = #base;
                            let __weak = __parent.clone();
                            #context
                            __base.with_state(move || {
                                let __ui = Self { __state: __weak.upgrade()? };
                                __ui.__state.__binding_lifetime.track();
                                #parameters
                                match #selected { #choices _ => ::core::option::Option::None }
                            }).protect_binding()
                        })
                    },
                ),
            );
        }
        let mut inputs: TokenStream = inputs
            .into_values()
            .map(|(name, value)| {
                let field = property_field("root", name);
                quote!(#field: #value,)
            })
            .collect();
        inputs.extend(self.instance_callback_inputs(instance, repeat)?);
        Ok(inputs)
    }

    pub(super) fn callback_returns(&self, op: OperationRef<'a>) -> Result<TokenStream, String> {
        op.children_of(OperationKind::Return)
            .next()
            .map(|result| {
                let ty = host_ty(&value_type(self.operand(result, 0)?)?);
                Ok(quote!(-> #ty))
            })
            .transpose()
            .map(|tokens| tokens.unwrap_or_default())
    }

    pub(super) fn callback_fallback(&self, op: OperationRef<'a>) -> Result<TokenStream, String> {
        op.children_of(OperationKind::Return)
            .next()
            .map(|result| {
                let value = self.operand(result, 0)?;
                Ok(to_host(
                    self.handler_result(op, result, ExpressionContext::new(&quote!(self)))?,
                    &value_type(value)?,
                ))
            })
            .transpose()
            .map(|tokens| tokens.unwrap_or_default())
    }

    // Use the exact position in the instance's callback list, since MLIR
    // locations can be shared by several slots or stripped altogether.
    fn handler_method(owner: &str, op: OperationRef<'a>, ordinal: usize) -> Result<Ident, String> {
        let name = op.attr("name")?;
        if op.attribute("xr.signal") == Some("true") {
            return Ok(callback_method(&format!("signal_{ordinal}"), owner, name));
        }
        Ok(callback_method("callback_body", owner, name))
    }

    fn callback_handler_value(
        &self,
        owner: &str,
        op: OperationRef<'a>,
        repeat: Option<OperationRef<'a>>,
        ordinal: usize,
    ) -> Result<TokenStream, String> {
        let init_handle = self
            .globals
            .iter()
            .any(|op| op.attribute("sym_name") == Some(self.component_name))
            .then(|| quote!(__global_context: None,));
        let method = Self::handler_method(owner, op, ordinal)?;
        let handler = if op.attribute("xr.signal") == Some("true") {
            quote!(__handler)
        } else {
            quote!(::core::option::Option::Some(__handler))
        };
        let params = op.parameters()?;
        let args: Vec<_> = params.iter().map(|p| parameter_ident(&p.name)).collect();
        let types = params.iter().map(|p| host_ty(&p.ty));
        let returns = self.callback_returns(op)?;
        let (capture, context) = if repeat.is_some() {
            (
                quote!(let __context = __context.clone();),
                quote!(&__context,),
            )
        } else {
            (TokenStream::new(), TokenStream::new())
        };
        Ok(quote!({
            let __weak = __parent.clone();
            #capture
            let __handler: ::std::rc::Rc<dyn ::core::ops::Fn(#(#types),*) #returns> =
                ::std::rc::Rc::new(move |#(#args),*| {
                    if let ::core::option::Option::Some(__state) = __weak.upgrade() {
                        __state.__binding_lifetime.track();
                        Self { __state, #init_handle }.#method(#context #(#args),*)
                    } else {
                        ::core::default::Default::default()
                    }
                });
            #handler
        }))
    }

    pub(super) fn callback_body(
        &self,
        owner: &str,
        op: OperationRef<'a>,
        repeat: Option<OperationRef<'a>>,
        ordinal: usize,
    ) -> Result<TokenStream, String> {
        let method = Self::handler_method(owner, op, ordinal)?;
        let params = op.parameters()?;
        let args = params.iter().map(|p| parameter_ident(&p.name));
        let types = params.iter().map(|p| host_ty(&p.ty));
        let returns = self.callback_returns(op)?;
        let body = self.statements(op)?;
        let fallback = self.callback_fallback(op)?;
        let mut bindings = TokenStream::new();
        let mut context = TokenStream::new();
        if let Some(repeat) = repeat {
            let model = value_type(self.operand(repeat, 0)?)?;
            let item_ty = ty(&model
                .repeat_item()
                .ok_or("invalid repeated callback model")?);
            context.extend(quote!(, __context: &::xrack_runtime::RowContext<#item_ty>));
            for (name, access) in [("item", quote!(item)), ("index", quote!(index))] {
                let binding = repeat.attr(name)?;
                if !binding.is_empty() && !params.iter().any(|p| p.name == binding) {
                    let binding = parameter_ident(binding);
                    bindings.extend(quote!(let #binding = __context.#access();));
                }
            }
        }
        Ok(quote! {
            fn #method(&self #context #(, #args: #types)*) #returns {
                #bindings
                #body
                #fallback
            }
        })
    }

    pub(super) fn forwarded_callback(
        &self,
        forward: &CallbackForward<'a>,
    ) -> Result<Option<TokenStream>, String> {
        let mut inputs: Vec<_> = forward
            .inputs
            .iter()
            .map(|name| {
                let field = callback_input_field(name);
                quote!(__inputs.#field.take())
            })
            .collect();
        if let Some(((owner, _), callback)) = forward.implementation {
            inputs.push(self.callback_handler_value(owner, callback, None, 0)?);
        }
        let Some((first, rest)) = inputs.split_first() else {
            return Ok(None);
        };
        Ok(Some(quote!(#first #(.or_else(|| #rest))*)))
    }

    fn instance_callback_inputs(
        &self,
        instance: OperationRef<'a>,
        repeat: Option<OperationRef<'a>>,
    ) -> Result<TokenStream, String> {
        let owner = element_key(instance)?;
        let mut handlers = BTreeMap::new();
        let mut signals = BTreeMap::<_, Vec<TokenStream>>::new();
        let instance_bindings = self.analysis.instances.get(owner);
        for (ordinal, handler) in instance_bindings
            .into_iter()
            .flat_map(|bindings| &bindings.callbacks)
            .enumerate()
        {
            let callback = handler.operation;
            let name = callback.attr("name")?;
            let slot = self.callback_handler_value(owner, callback, repeat, ordinal)?;
            if callback.attribute("xr.signal") == Some("true") {
                signals.entry(name).or_default().push(slot);
            } else {
                handlers.insert(handler.endpoint.clone(), (name, slot));
            }
        }
        if repeat.is_none() {
            for (path, forward) in &self.analysis.callback_forwards {
                if path.len() <= 1 || forward.target.0 != owner {
                    continue;
                }
                let Some(input) = self.forwarded_callback(forward)? else {
                    continue;
                };
                let endpoint = &path[1..];
                let input = match handlers.remove(endpoint) {
                    Some((_, previous)) => quote!(#input.or_else(|| #previous)),
                    None => input,
                };
                handlers.insert(endpoint.to_vec(), (forward.target.1, input));
            }
        }
        let subscriptions = signals.into_iter().map(|(name, slots)| {
            let field = callback_input_field(name);
            quote!(#field: ::std::vec![#(#slots),*],)
        });
        Ok(handlers
            .into_values()
            .map(|(name, input)| {
                let field = callback_input_field(name);
                quote!(#field: #input,)
            })
            .chain(subscriptions)
            .collect())
    }

    fn instance_link_input(
        &self,
        target: OperationRef<'a>,
        repeat: Option<OperationRef<'a>>,
        table: Option<OperationRef<'a>>,
        scene_owner: Option<&str>,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(__ui);
        let context = ExpressionContext::new(&receiver);
        let (capture, read, write) = if target.kind() == OperationKind::Read {
            let read = self.expr_in(target, context)?;
            let write = self.set_property_in(
                &receiver,
                owner(target),
                target.attr("value")?,
                &quote!(__value),
            );
            (
                TokenStream::new(),
                quote!(::core::option::Option::Some(#read)),
                write,
            )
        } else {
            let repeat = repeat.ok_or("model row link requires a repeated component")?;
            let model = self.expr_in(self.operand(repeat, 0)?, context)?;
            let capture =
                quote!(let __read_row = __context.clone(); let __write_row = __context.clone(););
            let mut field_path = self.record_path(target)?;
            let (project, update) = if !field_path.is_empty() {
                let field = field_access(field_path.iter().copied());
                (
                    quote!(|row| row #field.clone()),
                    quote!(|row| {
                        let mut row = row.clone();
                        row #field = __value;
                        row
                    }),
                )
            } else {
                (quote!(|row| row.clone()), quote!(|_| __value))
            };
            let write = if let Some(table) = table {
                let rows = self.editable_table_rows_model(
                    table,
                    &receiver,
                    element_key(table)? == self.root_key,
                )?;
                let (prepare, commit) = if table_history_item(table)?.is_some() {
                    let key = element_key(table)?;
                    let history = table_history_field(key);
                    let enabled = table_history_method(key, "enabled");
                    let mut fields = BTreeMap::new();
                    self.record_paste_leaves(&mut field_path, &value_type(target)?, &mut fields);
                    let patch = Self::table_edit_capture(fields);
                    (
                        quote!(__ui.#enabled()),
                        quote!(__write_row.update_in_with_history(
                            target.rows.source(), &__ui.__state.#history, record_history, #update, #patch,
                        );),
                    )
                } else {
                    (
                        quote!(false),
                        quote!(__write_row.update_in(target.rows.source(), #update);),
                    )
                };
                quote! {
                    let target = __write_row.try_table_edit_target_for_field(
                        || ::core::result::Result::<_, ::core::convert::Infallible>::Ok(#rows),
                        |target| ::core::result::Result::Ok(__write_row.read_from(target.rows.source(), #project)),
                        || ::core::result::Result::Ok(::core::option::Option::Some(#prepare)),
                    ).unwrap_or_else(|error| match error {});
                    if let ::core::option::Option::Some((target, record_history)) = target {
                        #commit
                    }
                }
            } else {
                quote!(__write_row.update_in(&#model, #update);)
            };
            if let Some(owner) = scene_owner {
                let allowed = self.scene_model_write_allowed(owner, &receiver);
                (
                    capture,
                    quote!(__read_row.read_scene_row(|| #model, #project)),
                    quote!(if #allowed { #write }),
                )
            } else {
                (
                    capture,
                    quote!(__read_row.read_from(&#model, #project)),
                    write,
                )
            }
        };
        Ok(quote!({
            let __read_parent = __parent.clone();
            let __write_parent = __parent.clone();
            #capture
            ::xrack_runtime::InputProperty::linked(
                move || {
                    let __ui = Self { __state: __read_parent.upgrade()? };
                    __ui.__state.__binding_lifetime.track();
                    #read
                },
                move |__value| {
                    if let ::core::option::Option::Some(__state) = __write_parent.upgrade() {
                        let __ui = Self { __state };
                        #write
                    }
                },
            )
        }))
    }
}
