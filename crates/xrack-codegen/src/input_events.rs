use super::*;

impl<'a> Generator<'a> {
    pub(super) fn typed_event(
        &self,
        element: OperationRef<'a>,
        event: &str,
        value: &TokenStream,
    ) -> Result<TokenStream, String> {
        self.typed_event_values(element, event, std::slice::from_ref(value))
    }

    pub(super) fn typed_event_values(
        &self,
        element: OperationRef<'a>,
        event: &str,
        values: &[TokenStream],
    ) -> Result<TokenStream, String> {
        self.typed_event_values_in(
            element,
            event,
            values,
            ExpressionContext::new(&quote!(self)),
        )
    }

    pub(super) fn render_pointer_hit_test(
        &self,
        handler: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        let parameters = handler.parameters()?;
        let [point] = parameters.as_slice() else {
            return Err("hit-test requires a point2d parameter".into());
        };
        let argument = parameter_ident(&point.name);
        let in_row = scope.row_index.is_some();
        let mut captures = BTreeSet::new();
        if in_row || scope.combo_option {
            let mut pending = vec![handler];
            while let Some(op) = pending.pop() {
                if op.kind() == OperationKind::Param {
                    let parameter = op.attr("value")?;
                    if parameter != point.name && (in_row || parameter == "option-data") {
                        captures.insert(parameter);
                    }
                }
                pending.extend(
                    op.regions()
                        .flat_map(|region| region.blocks().flat_map(|block| block.operations())),
                );
            }
        }
        let receiver = quote!(__xr_hit_owner);
        let context = ExpressionContext {
            repeat_parameters: in_row,
            combo_option: scope.combo_option,
            ..ExpressionContext::new(&receiver)
        };
        let body = self.statements_in(handler, context)?;
        let result = handler
            .children_of(OperationKind::Return)
            .next()
            .ok_or("hit-test requires a bool result")?;
        let accepts = self.handler_result(handler, result, context)?;
        let point_binding = if in_row || scope.combo_option && point.name == "option-data" {
            quote!(let #argument = || __xr_hit_point;)
        } else {
            quote!(let #argument = __xr_hit_point;)
        };
        let capture_values = captures.iter().map(|name| parameter_ident(name));
        let bind_captures = captures.iter().map(|name| parameter_ident(name));
        Ok(quote!({
            let __xr_hit_weak = self.as_weak();
            #(let #capture_values = #capture_values();)*
            ::xrack_runtime::PointerHitTest::new(move |__xr_hit_point| {
                let Some(__xr_hit_owner) = __xr_hit_weak.upgrade() else { return false; };
                #(let #bind_captures = || ::core::clone::Clone::clone(&#bind_captures);)*
                #point_binding
                #body
                #accepts
            })
        }))
    }

    pub(super) fn typed_event_values_in(
        &self,
        element: OperationRef<'a>,
        event: &str,
        values: &[TokenStream],
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let Some(handler) = element
            .children_of(OperationKind::Handler)
            .find(|handler| handler.attr("name") == Ok(event))
        else {
            return Ok(TokenStream::new());
        };
        let parameters = handler.parameters()?;
        if parameters.len() != values.len() {
            return Err(format!("{event} requires {} parameters", values.len()));
        }
        let names = parameters
            .iter()
            .map(|parameter| parameter_ident(&parameter.name));
        let body = self.statements_in(handler, context)?;
        let has_result = handler.children_of(OperationKind::Return).next().is_some();
        if values.is_empty() || (body.is_empty() && !has_result) {
            return Ok(body);
        }
        Ok(quote!(let (#(#names,)*) = (#(#values,)*); #body))
    }

    pub(super) fn text_link_activation(
        &self,
        element: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let projection = TableProjection {
            routed_input: true,
            ..TableProjection::new(context)
        };
        let editor = matches!(
            element.require_item_kind()?,
            ItemKind::TextArea | ItemKind::TextEdit
        );
        let live_editor = if editor {
            let value = self.control_value(element, "text", Type::String)?;
            let revision =
                self.row_binding_or(element, "document-revision", quote!(0_i64), &projection)?;
            quote!(
                if !node.matches_editor_link_source(&(#value), #revision) { return false; }
            )
        } else {
            TokenStream::new()
        };
        let text = if control_link(element, "styled-content").is_some() {
            self.control_value(element, "styled-content", Type::StyledText)?
        } else {
            self.row_binding_or(
                element,
                if editor { "styled-content" } else { "text" },
                quote!(::xrack_runtime::StyledText::default()),
                &projection,
            )?
        };
        let href = if context.repeat_parameters {
            quote!(|| __xr_href.to_owned())
        } else {
            quote!(__xr_href.to_owned())
        };
        let event = |name: &str| -> Result<TokenStream, String> {
            if !element
                .children_of(OperationKind::Handler)
                .any(|h| h.attr("name") == Ok(name))
            {
                return Ok(quote!(false));
            }
            let body =
                self.typed_event_values_in(element, name, ::std::slice::from_ref(&href), context)?;
            Ok(quote!({#body true}))
        };
        let activated = event("link-activated")?;
        let hovered = event("link-hovered")?;
        Ok(quote!((|| {
            let (index, hover) = match __xr_link_action {
                ::xrack_runtime::ControlAction::ActivateTextLink(i) => (Some(i),false),
                ::xrack_runtime::ControlAction::HoverTextLink(i) => (i,true),
                _ => return false,
            };
            #live_editor
            let Some(__xr_href) = node.prepare_text_link(index, input, || #text) else {
                return false;
            };
            if hover { #hovered } else { #activated }
        })()))
    }

    pub(super) fn focus_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            let instance = instance_field(element_key(element)?);
            out.extend(
                quote!([#(#path,)* rest @ ..] => self.__state.#instance.__focus_path(rest, event),),
            );
            return Ok(());
        }
        if matches!(
            element.require_item_kind()?,
            ItemKind::FocusScope | ItemKind::CustomItem
        ) && element.children_of(OperationKind::Handler).any(|handler| {
            handler
                .attribute("name")
                .is_some_and(xrack_runtime::is_focus_handler)
        }) {
            let mut handlers = TokenStream::new();
            for handler in xrack_runtime::FocusHandler::ALL {
                let name = handler.name();
                let variant = format_ident!("{handler:?}");
                if !element
                    .children_of(OperationKind::Handler)
                    .any(|op| op.attr("name") == Ok(name))
                {
                    handlers.extend(quote!(::xrack_runtime::FocusHandler::#variant => false,));
                    continue;
                }
                let args = if matches!(handler, xrack_runtime::FocusHandler::Within) {
                    vec![quote!(__focused), quote!(__reason)]
                } else {
                    vec![quote!(__reason)]
                };
                let body = self.typed_event_values(element, name, &args)?;
                handlers.extend(quote!(::xrack_runtime::FocusHandler::#variant => { #body true },));
            }
            out.extend(quote! {
                [#(#path),*] => event.deliver(|handler, __focused, __reason| {
                    match handler { #handlers }
                }),
            });
        }
        if has_editing_finished(element) {
            let handle = focus_handle(element_key(element)?);
            let (available, current) = if element.require_item_kind() == Ok(ItemKind::ComboBox) {
                let editable = self.binding_value_or(element, "editable", quote!(false))?;
                let (_, draft) = self.combo_state_value(element, "edit-text")?;
                (quote!(#editable), quote!((|| { #draft })()))
            } else {
                (
                    quote!(true),
                    self.control_value(element, "text", Type::String)?,
                )
            };
            let accepts = self.check_text_submission(element, quote!(&__xr_value))?;
            let handler = self.typed_event_values(
                element,
                "editing-finished",
                &[quote!(__xr_value), quote!(__xr_acceptable)],
            )?;
            out.extend(quote! {
                [#(#path),*] => {
                    if !matches!(event, ::xrack_runtime::FocusEvent::Lost(_))
                        || !self.__state.#handle.has_editor_changes()
                    {
                        return false;
                    }
                    if !(#available) {
                        self.__state.#handle.discard_editor_changes();
                        return false;
                    }
                    let __xr_value: ::std::string::String = #current;
                    if !self.__state.#handle.take_editor_changes(&__xr_value) {
                        return false;
                    }
                    let __xr_acceptable = #accepts;
                    #handler
                    true
                },
            });
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.focus_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }

    pub(super) fn key_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            let instance = instance_field(element_key(element)?);
            out.extend(quote!([#(#path,)* rest @ ..] => self.__state.#instance.__key_path(rest, phase, event),));
            return Ok(());
        }
        if matches!(
            element.require_item_kind()?,
            ItemKind::FocusScope | ItemKind::CustomItem
        ) {
            let mut phases = TokenStream::new();
            let mut handled = std::collections::BTreeSet::new();
            for handler in element.children_of(OperationKind::Handler) {
                let event = handler.attr("name")?;
                let Some(phase) = key_phase(event) else {
                    continue;
                };
                handled.insert(event);
                let params = handler.parameters()?;
                let [parameter] = params.as_slice() else {
                    return Err("key handler requires an event parameter".into());
                };
                let name = parameter_ident(&parameter.name);
                let body = self.statements(handler)?;
                let result = handler
                    .children_of(OperationKind::Return)
                    .next()
                    .ok_or("key handler requires a result")?;
                let result = self.handler_result(
                    handler,
                    result,
                    crate::ExpressionContext::new(&quote!(self)),
                )?;
                phases.extend(quote! {
                    ::xrack_runtime::KeyPhase::#phase => {
                        let #name = event.clone();
                        #body
                        #result
                    },
                });
            }
            if !phases.is_empty() {
                if handled.len() < xrack_runtime::KeyPhase::ALL.len() {
                    phases.extend(quote!(_ => ::xrack_runtime::EventResult::Reject,));
                }
                out.extend(quote! {
                    [#(#path),*] => match phase { #phases },
                });
            }
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.key_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }

    pub(super) fn pointer_input_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        wheel: &mut TokenStream,
        pointer: &mut TokenStream,
        availability: &mut TokenStream,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<(), String> {
        let conditions = self.row_conditions_met(element, projection)?;
        if element.kind() == OperationKind::Instance {
            let visible = self.row_binding_or(
                element,
                "visible",
                quote!({
                    inherits_visibility = true;
                    true
                }),
                projection,
            )?;
            availability.extend(quote! {
                [#(#path),*] => {
                    let mut inherits_visibility = false;
                    let shown = (#conditions) && (root_visibility_overridden || (#visible));
                    child_visibility_overridden = !inherits_visibility;
                    shown
                },
            });
            let instance = instance_field(element_key(element)?);
            wheel.extend(
                quote!([#(#path,)* rest @ ..] => self.__state.#instance.__wheel_path(rest, event),),
            );
            pointer.extend(
                quote!([#(#path,)* rest @ ..] => self.__state.#instance.__pointer_path(rest, event),),
            );
            return Ok(());
        }
        let kind = element.require_item_kind()?;
        let enabled = self.row_binding_or(element, "enabled", quote!(true), projection)?;
        let visible = self.row_binding_or(element, "visible", quote!(true), projection)?;
        let next = quote!(path.get(depth).and_then(|index| node.child_at(*index)));
        let closed = quote!(::xrack_runtime::SwipeSide::Closed);
        let scope = match kind {
            kind if xrack_runtime::is_window_overlay(kind) || picker_value(kind).is_some() => {
                let open = self.control_value(element, "open", Type::Bool)?;
                quote!(&& node.input_scope_available(#next, || input.can_open_drawer(node, depth == path.len()) || (#open), || false, || true, || #closed))
            }
            ItemKind::Expander => {
                let expanded = self.control_value(element, "expanded", Type::Bool)?;
                quote!(&& (depth == path.len() || (#expanded)))
            }
            ItemKind::GroupBox => {
                let checkable =
                    self.row_binding_or(element, "checkable", quote!(false), projection)?;
                let checked = self.control_value(element, "checked", Type::Bool)?;
                quote!(&& node.input_scope_available(#next, || false, || #checkable, || #checked, || #closed))
            }
            ItemKind::SwipeDelegate => {
                let side = self.control_value(element, "open-side", Type::SwipeSide)?;
                quote!(&& node.input_scope_available(#next, || false, || false, || true, || #side))
            }
            ItemKind::StackLayout => {
                let method = navigation_choice_method(element_key(element)?);
                quote!(&& (depth == path.len() || self.#method() == path.get(depth).copied()))
            }
            ItemKind::TabWidget | ItemKind::SwipeView
                if navigation_selects_by_value(element)
                    || repeated_navigation_page(element).is_some() =>
            {
                let method = navigation_choice_method(element_key(element)?);
                let page = if kind == ItemKind::TabWidget {
                    quote!(depth + 1 >= path.len())
                } else {
                    quote!(depth == path.len())
                };
                quote!(&& (#page || self.#method() == path.get(depth).copied()))
            }
            ItemKind::TabWidget => {
                let index = self.control_value(element, "current-index", Type::Int)?;
                quote!(&& (depth + 1 >= path.len() || ::core::primitive::usize::try_from(#index).ok() == path.get(depth).copied()))
            }
            ItemKind::SwipeView => {
                let index = self.control_value(element, "current-index", Type::Int)?;
                let mut pages = TokenStream::new();
                let mut count = 0;
                for (slot, page) in static_children(element) {
                    let available = self.element_allows_editing(page, projection)?;
                    pages.extend(quote!(#slot => #available,));
                    count = slot + 1;
                }
                quote! {
                    && (depth == path.len() || ::xrack_runtime::resolve_swipe_index(
                        ::core::option::Option::Some(#index),
                        (0..#count).map(|slot| match slot { #pages _ => false }),
                    ) == path.get(depth).copied())
                }
            }
            ItemKind::StackView => {
                let snapshot = stack_snapshot_method(element_key(element)?);
                quote! {
                    && (depth == path.len() || self.#snapshot().current()
                        .and_then(|route| node.stack_route_index(route)) == path.get(depth).copied())
                }
            }
            _ => TokenStream::new(),
        };
        availability.extend(quote! {
            [#(#path),*] => (!node.input_requires_enabled(depth == path.len()) || (#enabled))
                && (#conditions) && (root_visibility_overridden || (#visible)) #scope,
        });
        for handler in element.children_of(OperationKind::Handler) {
            let returns_result = match (kind, handler.attr("name")?) {
                (ItemKind::WheelHandler, "wheel")
                | (ItemKind::TouchArea | ItemKind::CustomItem, "scroll-event") => true,
                (ItemKind::TouchArea | ItemKind::CustomItem, "pointer-event") => false,
                _ => continue,
            };
            let params = handler.parameters()?;
            let [parameter] = params.as_slice() else {
                return Err("pointer input handler requires an event parameter".into());
            };
            let name = parameter_ident(&parameter.name);
            let body = self.statements(handler)?;
            if returns_result {
                let result = handler
                    .children_of(OperationKind::Return)
                    .next()
                    .ok_or("wheel handler requires a result")?;
                let result = self.handler_result(
                    handler,
                    result,
                    crate::ExpressionContext::new(&quote!(self)),
                )?;
                wheel.extend(quote! { [#(#path),*] => { let #name = *event; #body #result }, });
            } else {
                pointer.extend(quote! { [#(#path),*] => { let #name = *event; #body true }, });
            }
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.pointer_input_arms(child, path, wheel, pointer, availability, projection)?;
            path.pop();
        }
        Ok(())
    }

    pub(super) fn drag_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            let instance = instance_field(element_key(element)?);
            out.extend(
                quote!([#(#path,)* rest @ ..] => self.__state.#instance.__drag_path(rest, event),),
            );
            return Ok(());
        }
        let kind = element.require_item_kind()?;
        if xrack_runtime::is_drag_area(kind) {
            let mut handlers = TokenStream::new();
            for handler in element.children_of(OperationKind::Handler) {
                let name = handler.attr("name")?;
                let parameters = handler.parameters()?;
                let types = parameters.iter().map(|param| &param.ty).collect::<Vec<_>>();
                let (pattern, values) = match types.as_slice() {
                    [] => (quote!(None), vec![]),
                    [Type::DragAction] => (quote!(Action(__action)), vec![quote!(__action)]),
                    [Type::String, Type::DragAction] => (
                        quote!(Data(__data, __action)),
                        vec![quote!(__data.to_owned()), quote!(__action)],
                    ),
                    [Type::StringList] => (quote!(Files(__paths)), vec![quote!(__paths.to_vec())]),
                    [Type::String] => (
                        quote!(Message(__message)),
                        vec![quote!(__message.to_owned())],
                    ),
                    [Type::Length, Type::Length] => {
                        (quote!(Position(__x, __y)), vec![quote!(__x), quote!(__y)])
                    }
                    _ => return Err(format!("invalid drag handler signature: {name}")),
                };
                let body = self.typed_event_values(element, name, &values)?;
                handlers.extend(quote! {
                    (#name, ::xrack_runtime::DragArguments::#pattern) => { #body }
                });
            }
            let variant = format_ident!("{}", kind.name());
            out.extend(quote! {
                [#(#path),*] => {
                    if event.target_kind() != ::xrack_runtime::ItemKind::#variant { return false; }
                    match event.notification() {
                        #handlers
                        _ => {}
                    }
                    true
                },
            });
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.drag_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }
}
