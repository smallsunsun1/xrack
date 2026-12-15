use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn dispatch_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        local: &mut TokenStream,
        paths: &mut TokenStream,
        handlers: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            let field = instance_field(element_key(element)?);
            paths.extend(quote! {
                [#(#path,)* rest @ ..] => self.__state.#field.__dispatch_path(rest, event, input),
            });
            return Ok(());
        }
        let id = element.attr("id")?;
        let kind = element.require_item_kind()?;
        let stores_checked = has_button_check_state(element);
        let action = matches!(
            kind,
            ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
        )
        .then(|| action_ref(element))
        .flatten();
        let radio_button = kind.is_push_button() && radio_group_ref(element).is_some();
        let routes_click = stores_checked
            || action.is_some()
            || radio_button
            || matches!(kind, ItemKind::Expander | ItemKind::GroupBox)
            || is_toggle(kind);
        let mut local_handlers = TokenStream::new();
        for handler in element.children_of(OperationKind::Handler) {
            let event = handler.attr("name")?;
            if xrack_runtime::supports_untyped_dispatch(kind, event) {
                let statements = self.statements(handler)?;
                handlers.extend(quote!(([#(#path),*], #event) => { #statements true },));
                // Routed clicks already have a named arm. Keep their handler in
                // the path dispatch table for execution after the state change.
                if event != "clicked" || id.is_empty() || !routes_click {
                    local_handlers.extend(
                        quote!((#id, #event) => self.__dispatch_handler(&[#(#path),*], event),),
                    );
                }
            }
        }
        if let Some(action) = action {
            let activate = action_activate_method(action);
            let receiver = quote!(self);
            let projection = TableProjection::new(ExpressionContext::new(&receiver));
            let available = self.element_allows_editing(element, &projection)?;
            paths.extend(quote!([#(#path),*] => {
                    if event == "clicked" {
                        self.#activate(|| true, Some(input))
                    } else {
                        self.__dispatch_handler(path, event)
                    }
                },));
            if !id.is_empty() {
                local.extend(quote!((#id, "clicked") => self.#activate(|| #available, None),));
            }
        } else if radio_button {
            paths.extend(quote!([#(#path),*] => self.__dispatch_handler(path, event),));
            if !id.is_empty() {
                local.extend(quote!((#id, "clicked") => {
                    let scene = self.__render_shared();
                    let path = &[#(#path),*];
                    ::xrack_runtime::RoutedEvent::Dispatch("clicked")
                        .with_input(&scene, path, |input| self.__route_input(&scene, path, input))
                        .unwrap_or(false)
                },));
            }
        } else if stores_checked {
            let click = self.activate_checkable_button(
                element,
                &self.visuals,
                &quote!(Some(input)),
                &quote!(true),
            )?;
            paths.extend(quote!([#(#path),*] => {
                if event == "clicked" { #click } else { self.__dispatch_handler(path, event) }
            },));
            if !id.is_empty() {
                let receiver = quote!(self);
                let projection = TableProjection::new(ExpressionContext::new(&receiver));
                let available = self.element_allows_editing(element, &projection)?;
                let click = self.activate_checkable_button(
                    element,
                    &self.visuals,
                    &quote!(None),
                    &available,
                )?;
                local.extend(quote!((#id, "clicked") => #click,));
            }
        } else if element.require_item_kind() == Ok(ItemKind::Expander) {
            let routed_click =
                self.expander_change(element, &quote!(Some(input)), &quote!(None))?;
            paths.extend(quote!([#(#path),*] => event == "clicked" && #routed_click,));
            if !id.is_empty() {
                let receiver = quote!(self);
                let projection = TableProjection::new(ExpressionContext::new(&receiver));
                let available = self.element_allows_editing(element, &projection)?;
                let click = self.expander_change(element, &quote!(None), &quote!(None))?;
                local.extend(quote!((#id, "clicked") => (#available) && #click,));
            }
        } else if element.require_item_kind() == Ok(ItemKind::GroupBox) {
            let routed_click =
                self.group_box_toggle(element, &self.visuals, &quote!(Some(input)))?;
            paths.extend(quote!([#(#path),*] => event == "clicked" && #routed_click,));
            if !id.is_empty() {
                let click = self.group_box_toggle(element, &self.visuals, &quote!(None))?;
                local.extend(quote!((#id, "clicked") => #click,));
            }
        } else if element.item_kind().is_some_and(is_toggle) {
            let group_guard = if let Some(key) = check_group_ref(element) {
                let group = *self.elements.get(key).ok_or("unknown check ButtonGroup")?;
                let receiver = quote!(self);
                let projection = TableProjection::new(ExpressionContext::new(&receiver));
                let enabled = self.row_binding_or(group, "enabled", quote!(true), &projection)?;
                quote!(if !input.available(|| #enabled) { return false; })
            } else {
                TokenStream::new()
            };
            let projection = check_state_binding(element);
            let (current, tristate, value) = if check_state_control(element) {
                let current = self.toggle_check_state(element)?;
                let tristate = element
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.property_id() == Some(Prop::TRISTATE))
                    .map(|binding| self.visual_value(binding, &self.visuals))
                    .transpose()?
                    .unwrap_or_else(|| quote!(false));
                (current, tristate, quote!(__xr_state))
            } else {
                (
                    self.toggle_check_state(element)?,
                    quote!(false),
                    quote!(__xr_state == ::xrack_runtime::CheckState::Checked),
                )
            };
            let update = if projection.is_some() {
                TokenStream::new()
            } else {
                self.set_control(element, &value)?
            };
            let changed = self.typed_event(element, "check-state-changed", &quote!(__xr_state))?;
            let click = |input| {
                quote!({
                    let Some(__xr_state) = ::xrack_runtime::CheckState::prepare_toggle(
                        #input, || #current, || #tristate,
                    ) else { return false; };
                    #update
                    self.__dispatch_handler(&[#(#path),*], "toggled");
                    #changed
                    true
                })
            };
            let routed_click = click(quote!(Some(input)));
            paths.extend(quote! {
                [#(#path),*] => {
                    if event == "clicked" { #group_guard #routed_click } else { self.__dispatch_handler(path, event) }
                },
            });
            if !id.is_empty() {
                let click = click(quote!(None));
                local.extend(quote!((#id, "clicked") => #click,));
            }
        } else if matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
            && has_editing_finished(element)
        {
            let handle = focus_handle(element_key(element)?);
            let current = self.control_value(element, "text", Type::String)?;
            let accepts = self.check_text_submission(element, quote!(&__xr_value))?;
            let finished = self.typed_event_values(
                element,
                "editing-finished",
                &[quote!(__xr_value), quote!(true)],
            )?;
            paths.extend(quote! {
                [#(#path),*] => {
                    if event != "accepted" { return self.__dispatch_handler(path, event); }
                    let __xr_value = #current;
                    if !input.available(|| #accepts) { return false; }
                    let __xr_finished = self.__state.#handle.take_editor_changes(&__xr_value);
                    let __xr_handled = self.__dispatch_handler(path, event);
                    if __xr_finished { #finished }
                    __xr_handled || __xr_finished
                },
            });
        } else if !local_handlers.is_empty() {
            let submission = if matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
                && element
                    .children_of(OperationKind::Handler)
                    .any(|handler| handler.attr("name") == Ok("accepted"))
            {
                let accepts = self.text_acceptance_expression(element)?;
                quote! {
                    if event == "accepted" && !input.available(|| #accepts) { return false; }
                }
            } else {
                TokenStream::new()
            };
            paths.extend(
                quote!([#(#path),*] => { #submission self.__dispatch_handler(path, event) },),
            );
        }
        local.extend(local_handlers);
        for (index, child) in static_children(element) {
            path.push(index);
            self.dispatch_arms(child, path, local, paths, handlers)?;
            path.pop();
        }
        Ok(())
    }

    pub(super) fn search_methods(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let key = element_key(element)?;
        let input = search_method(key, "input");
        let control = search_method(key, "control");
        let text = quote!(__xr_text.to_owned());
        let set = self.set_control(element, &text)?;
        let edited = self.typed_event(element, "edited", &text)?;
        let accepted = self.typed_event(element, "accepted", &text)?;
        let selected = self.typed_event(element, "selected", &text)?;
        let search = self.typed_event(element, "search-triggered", &text)?;
        let live = self.binding_value_or(element, "live", quote!(false))?;
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let available = self.element_allows_routed_input(element, is_root, &projection)?;
        let read_only = self.binding_value_or(element, "read-only", quote!(false))?;
        let current = self.control_value(element, "text", Type::String)?;
        let binding = |name| {
            element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.attr("name") == Ok(name))
        };
        let result_query = match binding("suggestions-for") {
            Some(binding) => {
                let value = self.visual_value(binding, &self.visuals)?;
                quote!(::core::option::Option::Some(#value))
            }
            None => quote!(::core::option::Option::None),
        };
        let suggestion = match binding("suggestions") {
            Some(binding) => {
                let model = self.visual_value(binding, &self.visuals)?;
                quote!((#model).row(index))
            }
            None => quote!(::core::option::Option::None),
        };
        Ok(quote! {
            fn #input(&self, input: ::xrack_runtime::SearchInput) -> ::core::primitive::bool {
                input.apply(|| #live, |update| match update {
                    ::xrack_runtime::SearchUpdate::SetText(__xr_text) => { #set }
                    ::xrack_runtime::SearchUpdate::Edited(__xr_text) => { #edited }
                    ::xrack_runtime::SearchUpdate::Accepted(__xr_text) => { #accepted }
                    ::xrack_runtime::SearchUpdate::Selected(__xr_text) => { #selected }
                    ::xrack_runtime::SearchUpdate::Triggered(__xr_text) => { #search }
                })
            }
            fn #control(&self, node: &::xrack_runtime::Node, action: ::xrack_runtime::ControlAction, input: ::xrack_runtime::InputRoute<'_>) -> ::core::primitive::bool {
                let ::core::option::Option::Some(prepared) = ::xrack_runtime::SearchInput::from_control(
                    node, action, || #available, || !(#read_only), || #current, || #result_query, |index| #suggestion,
                ) else { return false; };
                input.is_current() && self.#input(prepared)
            }
        })
    }
}
