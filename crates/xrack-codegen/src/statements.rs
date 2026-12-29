use super::*;

impl<'a> Generator<'a> {
    pub(super) fn set_property(&self, owner: &str, name: &str, value: &TokenStream) -> TokenStream {
        self.set_property_in(&quote!(self), owner, name, value)
    }

    pub(super) fn set_property_in(
        &self,
        receiver: &TokenStream,
        owner: &str,
        name: &str,
        value: &TokenStream,
    ) -> TokenStream {
        self.property_call("write", receiver, owner, name, value)
    }

    pub(super) fn property_call(
        &self,
        action: &str,
        receiver: &TokenStream,
        owner: &str,
        name: &str,
        args: &TokenStream,
    ) -> TokenStream {
        if let Some(global) = owner.strip_prefix("__global_") {
            let global = self.global_method(global);
            let method = property_method(action, "root", name);
            quote!(#receiver.#global().#method(#args);)
        } else if self.instances.contains_key(owner) {
            let instance = instance_field(owner);
            let method = property_method(action, "root", name);
            quote!(#receiver.__state.#instance.#method(#args);)
        } else {
            let method = property_method(action, owner, name);
            quote!(#receiver.#method(#args);)
        }
    }

    pub(super) fn forwarded_input(&self, endpoint: PropertyEndpoint<'a>) -> Option<TokenStream> {
        let forward = self.analysis.property_forwards.get(&[endpoint][..])?;
        Some(Self::take_forwarded_inputs(&forward.inputs))
    }

    pub(super) fn take_forwarded_inputs(names: &[&str]) -> TokenStream {
        let mut fields = names.iter().map(|name| property_field("root", name));
        #[expect(
            clippy::expect_used,
            reason = "a property forward is recorded only for a nonempty alias group"
        )]
        let first = fields.next().expect("a forward has at least one alias");
        quote!(__inputs.#first.take() #(.or_else(|| __inputs.#fields.take()))*)
    }

    pub(super) fn callback_call(
        &self,
        op: OperationRef<'a>,
        name: &str,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let args = (0..op.operand_count())
            .map(|index| {
                let operand = self.operand(op, index)?;
                Ok(to_host(
                    self.expr_in(operand, context)?,
                    &value_type(operand)?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let owner = owner(op);
        Ok(self.callable_method("invoke_cb", receiver, owner, name, &quote!(#(#args),*)))
    }

    pub(super) fn callable_method(
        &self,
        action: &str,
        receiver: &TokenStream,
        owner: &str,
        name: &str,
        args: &TokenStream,
    ) -> TokenStream {
        if let Some(global) = owner.strip_prefix("__global_") {
            let global = self.global_method(global);
            let method = callback_method(action, "root", name);
            quote!(#receiver.#global().#method(#args))
        } else if self.instances.contains_key(owner) {
            let field = instance_field(owner);
            let method = callback_method(action, "root", name);
            quote!(#receiver.__state.#field.#method(#args))
        } else {
            let method = callback_method(action, owner, name);
            quote!(#receiver.#method(#args))
        }
    }

    pub(super) fn statements(&self, handler: OperationRef<'a>) -> Result<TokenStream, String> {
        self.statements_in(handler, ExpressionContext::new(&quote!(self)))
    }

    pub(super) fn statements_in(
        &self,
        handler: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        self.handler_statements(handler, context, &TokenStream::new())
    }

    pub(super) fn has_early_return(handler: OperationRef<'a>) -> bool {
        handler.children().any(|op| match op.kind() {
            OperationKind::EarlyReturn => true,
            OperationKind::If | OperationKind::For => Self::has_early_return(op),
            _ => false,
        })
    }

    pub(super) fn handler_result(
        &self,
        handler: OperationRef<'a>,
        result: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        if Self::has_early_return(handler) {
            Ok(quote!(__xr_body_result))
        } else {
            self.expr_in(self.operand(result, 0)?, context)
        }
    }

    pub(super) fn handler_statements(
        &self,
        handler: OperationRef<'a>,
        context: ExpressionContext<'_>,
        before_result: &TokenStream,
    ) -> Result<TokenStream, String> {
        let body = self.statement_block(&mut handler.children(), context, before_result)?;
        if !Self::has_early_return(handler) {
            return Ok(body);
        }
        // A handler can be inlined into a larger dispatch method. Exit just
        // this handler, leaving the host's remaining input processing intact.
        if let Some(result) = handler.children_of(OperationKind::Return).next() {
            let tail = self.expr_in(self.operand(result, 0)?, context)?;
            let ty = ty(&value_type(self.operand(result, 0)?)?);
            Ok(quote! {
                #[allow(unreachable_code)]
                let __xr_body_result: #ty = 'xr_handler: { #body #before_result #tail };
            })
        } else {
            Ok(quote!(#[allow(unreachable_code)] 'xr_handler: { #body };))
        }
    }

    // Keep the source path and the trace boilerplate once per file in each
    // component's own output. A separately compiled AOT unit stays self-contained.
    // Every invocation still owns a distinct static and a block-scoped guard.
    pub(super) fn statement_macros(&self) -> TokenStream {
        let mut macros = TokenStream::new();
        for (file, name) in self.statement_files.borrow().iter() {
            let source = trace_file(self.trace_entry, file);
            macros.extend(quote! {
                macro_rules! #name {
                    ($line:literal, $column:literal) => {
                        #[cfg(any(test, debug_assertions))]
                        let _xr_statement = {
                            static LOCATION: ::xrack_runtime::action_trace::SourceLocation =
                                ::xrack_runtime::action_trace::SourceLocation {
                                    file: ::std::borrow::Cow::Borrowed(#source),
                                    line: $line,
                                    column: $column,
                                };
                            ::xrack_runtime::action_trace::enter_statement(&LOCATION)
                        };
                    };
                }
            });
        }
        macros
    }

    fn statement_block(
        &self,
        operations: &mut dyn Iterator<Item = OperationRef<'a>>,
        context: ExpressionContext<'_>,
        before_result: &TokenStream,
    ) -> Result<TokenStream, String> {
        let expression = |op| self.expr_in(op, context);
        let mut statements = TokenStream::new();
        for statement in operations {
            if !matches!(statement.kind(), OperationKind::Return | OperationKind::End)
                && !statement.kind().is_expression()
                && let Some((file, line, column)) = statement.source_location()
            {
                let mut files = self.statement_files.borrow_mut();
                let trace = if let Some(name) = files.get(file) {
                    name.clone()
                } else {
                    let name = format_ident!("__xr_stmt_{}", files.len());
                    files.insert(file.to_owned(), name.clone());
                    name
                };
                statements.extend(quote!(#trace!(#line, #column);));
            }
            match statement.kind() {
                OperationKind::LoopBreak => statements.extend(quote!(break;)),
                OperationKind::LoopContinue => statements.extend(quote!(continue;)),
                OperationKind::EarlyReturn => {
                    if statement.operand_count() == 0 {
                        statements.extend(quote!(break 'xr_handler;));
                    } else {
                        let value = expression(self.operand(statement, 0)?)?;
                        statements.extend(quote!(#before_result break 'xr_handler #value;));
                    }
                }
                OperationKind::StoreLocal => {
                    let target = self.operand(statement, 0)?;
                    let name = parameter_ident(target.attr("name")?);
                    let value = expression(self.operand(statement, 1)?)?;
                    let target_type = value_type(target)?;
                    let value = from_host(to_host(value, &target_type), &target_type);
                    statements.extend(quote!(#name = #value;));
                }
                OperationKind::Variable | OperationKind::Local => {
                    let name = parameter_ident(statement.attr("name")?);
                    let initial = self.operand(statement, 0)?;
                    let value = expression(initial)?;
                    let local_type = value_type(statement)?;
                    let ty = ty(&local_type);
                    let value = if statement.kind() == OperationKind::Variable {
                        from_host(to_host(value, &local_type), &local_type)
                    } else {
                        value
                    };
                    let mutable =
                        (statement.kind() == OperationKind::Variable).then(|| quote!(mut));
                    statements.extend(quote! {
                        #[allow(non_snake_case, unused_mut)]
                        let #mutable #name: #ty = #value;
                    });
                }
                OperationKind::If => {
                    let condition =
                        crate::condition_tokens(expression(self.operand(statement, 0)?)?);
                    let mut branches = statement.regions().map(|region| {
                        self.statement_block(
                            &mut region.blocks().flat_map(|block| block.operations()),
                            context,
                            before_result,
                        )
                    });
                    let yes = branches.next().ok_or("missing if body")??;
                    let no = branches.next().ok_or("missing else body")??;
                    if no.is_empty() {
                        statements.extend(quote!(if #condition { #yes }));
                    } else {
                        statements.extend(quote!(if #condition { #yes } else { #no }));
                    }
                }
                OperationKind::For => {
                    let model = self.operand(statement, 0)?;
                    let model_type = value_type(model)?;
                    let values = if statement.attribute("xr.spatial_snapshot") == Some("true") {
                        let rows =
                            self.emit_physics_function(model, context, model.attr("value")?, true)?;
                        quote!((#rows).into_iter())
                    } else {
                        let values = expression(model)?;
                        if model_type == Type::Int {
                            quote!(0..(#values))
                        } else if model_type == Type::InstanceTable3D {
                            quote!((#values).into_instances())
                        } else {
                            let model_type = ty(&model_type);
                            quote!({
                                let __xr_model: #model_type = #values;
                                __xr_model.into_snapshot().into_iter()
                            })
                        }
                    };
                    let body =
                        self.statement_block(&mut statement.children(), context, before_result)?;
                    let item = parameter_ident(statement.attr("item")?);
                    let index = statement.attr("index")?;
                    if index.is_empty() {
                        statements.extend(quote!(for #item in #values { #body }));
                    } else {
                        let index = parameter_ident(index);
                        statements.extend(quote! {
                            for (__xr_index, #item) in ::core::iter::Iterator::enumerate(#values) {
                                let #index = __xr_index as ::core::primitive::i64;
                                #body
                            }
                        });
                    }
                }
                OperationKind::Assign => {
                    let value = expression(self.operand(statement, 0)?)?;
                    statements.extend(self.set_property_in(
                        context.receiver,
                        owner(statement),
                        statement.attr("name")?,
                        &value,
                    ));
                }
                OperationKind::Evaluate => {
                    let value = expression(self.operand(statement, 0)?)?;
                    statements.extend(quote!(let _ = #value;));
                }
                OperationKind::Invoke | OperationKind::Emit => {
                    let call = self.callback_call(statement, statement.attr("name")?, context)?;
                    statements.extend(quote!(let _ = #call;));
                }
                OperationKind::Log => {
                    let level = expression(self.operand(statement, 0)?)?;
                    let message = expression(self.operand(statement, 1)?)?;
                    let component = self.component_name;
                    let file = statement.source_file().unwrap_or("<MLIR>");
                    let xrack_syntax::ast::Span { line, column, .. } = statement.span();
                    statements.extend(quote!(
                        ::xrack_runtime::log_ui(
                            #level,
                            &#message, #component, #file, #line, #column,
                        );
                    ));
                }
                OperationKind::Navigate => {
                    let method = stack_navigate_method(owner(statement));
                    let operation =
                        xrack_runtime::StackNavigationMethod::parse(statement.attr("method")?)
                            .ok_or("unknown StackView navigation method")?;
                    let variant = format_ident!("{operation:?}");
                    let values = (0..statement.operand_count())
                        .map(|index| expression(self.operand(statement, index)?))
                        .collect::<Result<Vec<_>, String>>()?;
                    let argument = match values.as_slice() {
                        [] => quote!(::xrack_runtime::StackNavigationArgument::None),
                        [path] if operation.uses_path() => {
                            quote!(::xrack_runtime::StackNavigationArgument::Path(&(#path).snapshot()))
                        }
                        [path, args] if operation.uses_path() => {
                            quote!(::xrack_runtime::StackNavigationArgument::PathWithArguments(
                                &(#path).snapshot(), &(#args).snapshot()
                            ))
                        }
                        [page] => quote!(::xrack_runtime::StackNavigationArgument::Route(&(#page))),
                        [page, arg] => {
                            quote!(::xrack_runtime::StackNavigationArgument::RouteWithArgument(
                                &(#page), &(#arg)
                            ))
                        }
                        _ => return Err("invalid StackView navigation arguments".into()),
                    };
                    statements.extend(quote! {
                        if let ::core::option::Option::Some(__xr_navigation) =
                            ::xrack_runtime::StackNavigationMethod::#variant.action(#argument)
                        {
                            let _ = self.#method(::core::option::Option::None, __xr_navigation, ::core::option::Option::None);
                        }
                    });
                }
                OperationKind::MediaCommand => {
                    let slot = media_slot(owner(statement));
                    use xrack_resources::visual::MediaEffect;
                    let command = match MediaEffect::from_operation(statement)? {
                        MediaEffect::Play => quote!(::xrack_runtime::MediaCommand::Play),
                        MediaEffect::Pause => quote!(::xrack_runtime::MediaCommand::Pause),
                        MediaEffect::Stop => quote!(::xrack_runtime::MediaCommand::Stop),
                        MediaEffect::GoLive => quote!(::xrack_runtime::MediaCommand::GoLive),
                        MediaEffect::Seek(position) => {
                            let position = position
                                .defining_operation()
                                .ok_or("missing seek operand definition")?;
                            let position = expression(position)?;
                            quote!(::xrack_runtime::MediaCommand::Seek(#position))
                        }
                    };
                    statements.extend(quote!(self.__state.#slot.command(#command);));
                }
                OperationKind::TimerCommand => {
                    let method = timer_member(statement.attr("owner")?, "command");
                    let command = xrack_runtime::TimerCommand::parse(statement.attr("command")?)
                        .ok_or("unknown timer command")?;
                    let command = format_ident!("{command:?}");
                    statements
                        .extend(quote!(self.#method(::xrack_runtime::TimerCommand::#command);));
                }
                OperationKind::ButtonClick => {
                    let handle = button_press_handle(statement.attr("owner")?);
                    let method = if statement.attribute("animated") == Some("true") {
                        quote!(try_animate_click)
                    } else {
                        quote!(try_click)
                    };
                    statements.extend(quote! {
                        let _ = self.__state.#handle.#method(
                            || self.__render_shared(),
                            |scene, path, input| ::core::result::Result::Ok::<_, ::core::convert::Infallible>(
                                self.__route_input(scene, path, input),
                            ),
                        );
                    });
                }
                OperationKind::ButtonToggle => {
                    let target = *self
                        .elements
                        .get(statement.attr("owner")?)
                        .ok_or("unknown button toggle target")?;
                    statements.extend(self.toggle_button(target)?);
                }
                OperationKind::PopupCommand => {
                    let method = popup_method(statement.attr("owner")?);
                    let open = statement.attr("open")? == "true";
                    statements.extend(quote!(let _ = self.#method(#open, None);));
                }
                OperationKind::FileDialogOpen | OperationKind::NativeDialogOpen => {
                    let open = native_dialog_member(statement.attr("owner")?, "open");
                    statements.extend(quote!(self.#open();));
                }
                OperationKind::WindowClose => {
                    statements.extend(quote!(self.__state.__window.request_close();));
                }
                OperationKind::WindowCommand => {
                    let method =
                        xrack_runtime::WindowCommandMethod::parse(statement.attr("command")?)
                            .ok_or("unknown native window command")?;
                    let variant = format_ident!("{method:?}");
                    let enabled = if method == xrack_runtime::WindowCommandMethod::SetFullScreen {
                        let enabled = expression(self.operand(statement, 0)?)?;
                        quote!(::core::option::Option::Some(#enabled))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    statements.extend(quote! {
                        self.__state.__window.request_method(
                            ::xrack_runtime::WindowCommandMethod::#variant, #enabled,
                        );
                    });
                }
                OperationKind::SceneTouch | OperationKind::SceneHitTouch => {
                    let handle = geometry_handle(statement.attr("owner")?);
                    let operands = (0..statement.operand_count())
                        .map(|index| expression(self.operand(statement, index)?))
                        .collect::<Result<Vec<_>, _>>()?;
                    let method = if statement.kind() == OperationKind::SceneHitTouch {
                        format_ident!("request_scene_hit_touch")
                    } else {
                        format_ident!("request_scene_touch")
                    };
                    statements.extend(quote!(self.__state.#handle.#method(#(#operands),*);));
                }
                OperationKind::CheckGroupCommand => {
                    let set = check_group_method(statement.attr("owner")?, "set");
                    let state = expression(self.operand(statement, 0)?)?;
                    statements.extend(quote!(self.#set(#state);));
                }
                OperationKind::FocusCommand | OperationKind::TextCommand => {
                    let (target, method) = if statement.kind() == OperationKind::FocusCommand {
                        (statement.attr("target")?, statement.attr("action")?)
                    } else {
                        (statement.attr("owner")?, statement.attr("method")?)
                    };
                    let handle = focus_handle(target);
                    let command = xrack_runtime::FocusCommandMethod::parse(method)
                        .ok_or("unknown focus command")?;
                    let variant = format_ident!("{command:?}");
                    let mut operands = (0..statement.operand_count())
                        .map(|index| expression(self.operand(statement, index)?))
                        .collect::<Result<Vec<_>, _>>()?;
                    let (action, request) = if command.edits_styled_text() {
                        let operand = operands.pop().map_or_else(||quote!(::core::option::Option::None),
                            |value|quote!(::core::option::Option::Some(::xrack_runtime::Value::from(#value))));
                        (
                            quote!(::xrack_runtime::FocusCommandMethod::#variant.rich_command(#operand)),
                            quote!(request_rich_text),
                        )
                    } else if command.edits_text() {
                        let text = if command.uses_text_operand() {
                            operands.pop().ok_or("missing text operand")?
                        } else {
                            quote!(::std::string::String::new())
                        };
                        (
                            quote!(::xrack_runtime::FocusCommandMethod::#variant.replacement(&[#(#operands),*], #text)),
                            quote!(request_text_edit),
                        )
                    } else {
                        (
                            quote!(::xrack_runtime::FocusCommandMethod::#variant.action(&[#(#operands),*])),
                            quote!(request),
                        )
                    };
                    statements.extend(quote! {
                        if let ::core::option::Option::Some(__xr_action) = #action {
                            self.__state.#handle.#request(__xr_action);
                        }
                    });
                }
                OperationKind::SwipeCancel => {
                    let handle = swipe_handle(statement.attr("owner")?);
                    statements.extend(quote!(self.__state.#handle.cancel();));
                }
                OperationKind::PositionChild => {
                    let viewport = viewport_handle(statement.attr("owner")?);
                    let target = geometry_handle(statement.attr("target")?);
                    let horizontal = expression(self.operand(statement, 0)?)?;
                    let vertical = expression(self.operand(statement, 1)?)?;
                    statements.extend(quote! {
                        self.__state.#viewport.request(::xrack_runtime::ScrollAction::ToChild {
                            target: self.__state.#target.scroll_target_id(),
                            horizontal: #horizontal,
                            vertical: #vertical,
                        });
                    });
                }
                OperationKind::ScrollCommand
                | OperationKind::CancelFlick
                | OperationKind::ReturnToBounds => {
                    let owner = statement.attr("owner")?;
                    let method = match statement.kind() {
                        OperationKind::CancelFlick => "cancel-flick",
                        OperationKind::ReturnToBounds => "return-to-bounds",
                        _ => statement.attr("method")?,
                    };
                    let method = xrack_runtime::ScrollCommandMethod::parse(method)
                        .ok_or("unknown scroll command")?;
                    if let Some(direction) = method.bar_step() {
                        let bar = *self.elements.get(owner).ok_or("unknown scroll bar")?;
                        statements.extend(self.scroll_bar_step(bar, direction)?);
                        continue;
                    }
                    let handle = viewport_handle(owner);
                    let variant = format_ident!("{method:?}");
                    let operands = (0..statement.operand_count())
                        .map(|index| expression(self.operand(statement, index)?))
                        .collect::<Result<Vec<_>, _>>()?;
                    let resolve_key = if method.uses_source_row() {
                        let source = self.view_source_model(
                            *self.elements.get(owner).ok_or("unknown source view")?,
                        )?;
                        quote!(|index| ::xrack_runtime::ListModel::key_at(&*#source, index))
                    } else {
                        quote!(|_| ::core::option::Option::None)
                    };
                    statements.extend(quote! {
                        if let ::core::option::Option::Some(__xr_action) =
                            ::xrack_runtime::ScrollCommandMethod::#variant
                                .command(&[#(::xrack_runtime::Value::from(#operands)),*])
                                .and_then(|command| command.resolve(#resolve_key))
                        {
                            self.__state.#handle.request(__xr_action);
                        }
                    });
                }
                OperationKind::SourceSelection => {
                    let owner = statement.attr("owner")?;
                    let operation = statement.attr("method")?;
                    let method = source_selection_method(owner);
                    let source = expression(self.operand(statement, 0)?)?;
                    let column = if operation == "select-source-cell" {
                        let column = expression(self.operand(statement, 1)?)?;
                        quote!(Some(#column))
                    } else {
                        quote!(None)
                    };
                    if operation == "select-keys" {
                        let select = if self.trees.contains_key(owner) {
                            tree_replace_selection_method(owner)
                        } else {
                            list_replace_selection_method(owner)
                        };
                        statements.extend(quote!(self.#select(#source);));
                    } else if operation == "select-key" {
                        if self.trees.contains_key(owner) {
                            let select = tree_selection_method(owner);
                            statements.extend(quote! {
                                self.#select(::xrack_runtime::TreeSelectionCommand::Key(#source));
                            });
                        } else {
                            let select = list_select_key_method(owner);
                            statements.extend(quote!(self.#select(#source);));
                        }
                    } else {
                        statements.extend(quote!(self.#method(#source, #column);));
                    }
                }
                OperationKind::ModelEdit => {
                    let method =
                        xrack_syntax::builtins::ModelEditKind::parse(statement.attr("method")?)
                            .ok_or("invalid model edit method")?;
                    let variant = format_ident!(
                        "{}",
                        match method {
                            xrack_syntax::builtins::ModelEditKind::Append => "Append",
                            xrack_syntax::builtins::ModelEditKind::Insert => "Insert",
                            xrack_syntax::builtins::ModelEditKind::Set => "Set",
                            xrack_syntax::builtins::ModelEditKind::Remove => "Remove",
                            xrack_syntax::builtins::ModelEditKind::Move => "Move",
                            xrack_syntax::builtins::ModelEditKind::Clear => "Clear",
                        }
                    );
                    let source = self.operand(statement, 0)?;
                    let model = if source.kind() == OperationKind::Variable {
                        let name = parameter_ident(source.attr("name")?);
                        quote!(#name.clone())
                    } else {
                        expression(source)?
                    };
                    let arguments = (1..statement.operand_count())
                        .map(|index| expression(self.operand(statement, index)?))
                        .collect::<Result<Vec<_>, _>>()?;
                    let edit = if arguments.is_empty() {
                        quote!(::xrack_runtime::ModelEdit::#variant)
                    } else {
                        quote!(::xrack_runtime::ModelEdit::#variant(#(#arguments),*))
                    };
                    statements.extend(quote! {
                        {
                            let model = #model;
                            #edit.apply(&model);
                        }
                    });
                }
                OperationKind::MoveNavigationItem => {
                    let key = statement.attr("owner")?;
                    let group = *self.elements.get(key).ok_or("unknown navigation control")?;
                    let model = self
                        .group_option_model(group, &self.visuals)?
                        .ok_or("missing navigation model for move-item")?;
                    let source = expression(self.operand(statement, 0)?)?;
                    let destination = expression(self.operand(statement, 1)?)?;
                    let commit = self.navigation_model_move(group, quote!(true))?;
                    statements.extend(quote! {
                        if let (::core::result::Result::Ok(from), ::core::result::Result::Ok(to)) =
                            (::core::primitive::usize::try_from(#source), ::core::primitive::usize::try_from(#destination))
                        {
                            let model = #model;
                            let _ = #commit;
                        }
                    });
                }
                OperationKind::MoveColumn | OperationKind::MoveRow => {
                    let owner = statement.attr("owner")?;
                    let method = if statement.kind() == OperationKind::MoveRow {
                        table_move_row_method(owner)
                    } else {
                        table_move_method(owner)
                    };
                    let from = expression(self.operand(statement, 0)?)?;
                    let to = expression(self.operand(statement, 1)?)?;
                    if statement.kind() == OperationKind::MoveRow {
                        statements.extend(quote!(self.#method(#from, #to, None);));
                    } else {
                        statements.extend(quote!(self.#method(#from, #to);));
                    }
                }
                OperationKind::TableSelectionCommand => {
                    let owner = owner(statement);
                    let tree = self.trees.contains_key(owner);
                    let list = self.elements.get(owner).is_some_and(|view| {
                        matches!(
                            view.require_item_kind(),
                            Ok(ItemKind::ListView
                                | ItemKind::GridView
                                | ItemKind::StandardListView)
                        )
                    });
                    let method = if tree {
                        tree_selection_method(owner)
                    } else if list {
                        list_selection_command_method(owner)
                    } else {
                        table_selection_method(owner)
                    };
                    let action = if tree {
                        quote!(::xrack_runtime::TreeSelectionCommand::Visual(action))
                    } else if list {
                        quote!(::xrack_runtime::ListSelectionCommand::Visual(action))
                    } else {
                        quote!(action)
                    };
                    let operation = statement.attr("method")?;
                    let selection = xrack_runtime::TableSelectionMethod::parse(operation)
                        .ok_or("unknown table selection command")?;
                    let variant = format_ident!("{selection:?}");
                    let values = (0..statement.operand_count())
                        .map(|index| expression(self.operand(statement, index)?))
                        .collect::<Result<Vec<_>, _>>()?;
                    statements.extend(quote! {
                        if let Some(action) = ::xrack_runtime::TableSelectionMethod::#variant.action(&[#(#values),*]) {
                            let _ = self.#method(#action);
                        }
                    });
                }
                OperationKind::TableHistoryCommand => {
                    let key = owner(statement);
                    let table = *self.elements.get(key).ok_or("missing history table")?;
                    if table_history_item(table)?.is_some() {
                        let method = table_history_method(key, "replay");
                        let redo = statement.attr("method")? == "redo";
                        statements.extend(quote!(let _ = self.#method(#redo);));
                    }
                }
                OperationKind::TableSortCommand => {
                    let method = table_sort_method(owner(statement));
                    match statement.attr("method")? {
                        "clear-sort" => {
                            statements.extend(quote!(let _ = self.#method(None, None);))
                        }
                        "sort-by" => {
                            let column = expression(self.operand(statement, 0)?)?;
                            let descending = expression(self.operand(statement, 1)?)?;
                            statements.extend(quote! {
                                {
                                    if let Some(sort) = ::xrack_runtime::TableSort::from_index(#column, #descending) {
                                        let _ = self.#method(Some(sort), None);
                                    }
                                }
                            });
                        }
                        _ => return Err("unknown table sort command".into()),
                    }
                }
                OperationKind::SplitRestore => {
                    let restore = split_restore_method(owner(statement));
                    let state = expression(self.operand(statement, 0)?)?;
                    statements.extend(quote!(let _ = self.#restore(&(#state));));
                }
                OperationKind::TreeCommand => {
                    let method = tree_command_method(owner(statement));
                    let key = expression(self.operand(statement, 0)?)?;
                    let command =
                        xrack_runtime::TreeCommandMethod::parse(statement.attr("method")?)
                            .ok_or("unknown tree command")?;
                    let variant = format_ident!("{command:?}");
                    let depth = if command.requires_depth() {
                        let depth = expression(self.operand(statement, 1)?)?;
                        quote!(::core::option::Option::Some(#depth))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    statements.extend(quote! {
                        if let ::core::option::Option::Some(action) =
                            ::xrack_runtime::TreeCommandMethod::#variant.action(#key, #depth)
                        {
                            self.#method(action);
                        }
                    });
                }
                OperationKind::SetRowHeight => {
                    let method = table_row_height_method(statement.attr("owner")?);
                    let row = expression(self.operand(statement, 0)?)?;
                    let height = expression(self.operand(statement, 1)?)?;
                    statements.extend(quote!(self.#method(#row, #height);));
                }
                OperationKind::SecondaryWindowCommand => {
                    let method = secondary_window_member(statement.attr("owner")?, "command");
                    let command =
                        xrack_runtime::SecondaryWindowCommand::parse(statement.attr("command")?)
                            .ok_or("unknown secondary window command")?;
                    let variant = format_ident!("{command:?}");
                    statements.extend(
                        quote!(self.#method(::xrack_runtime::SecondaryWindowCommand::#variant);),
                    );
                }
                OperationKind::Return | OperationKind::End => {}
                kind if kind.is_expression() => {}
                _ => return Err(format!("unsupported statement {}", statement.name())),
            }
        }
        Ok(statements)
    }
}
