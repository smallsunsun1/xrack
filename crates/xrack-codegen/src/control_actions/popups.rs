use super::*;

impl<'a> Generator<'a> {
    pub(super) fn dialog_action(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let open = self.control_value(element, "open", Type::Bool)?;
        let close = self.set_control(element, &quote!(false))?;
        let mut handlers = TokenStream::new();
        use xrack_runtime::DialogEvent;
        for (event, variant) in [
            (DialogEvent::Accepted, quote!(Accepted)),
            (DialogEvent::Rejected, quote!(Rejected)),
            (DialogEvent::Applied, quote!(Applied)),
            (DialogEvent::Reset, quote!(Reset)),
            (DialogEvent::HelpRequested, quote!(HelpRequested)),
            (DialogEvent::Discarded, quote!(Discarded)),
        ] {
            let body = self.typed_event_values(element, event.handler(), &[])?;
            handlers.extend(quote!(::xrack_runtime::DialogEvent::#variant => { #body },));
        }
        Ok(quote!(::xrack_runtime::DialogEvent::deliver(
            action, input, || #open, || { #close }, |event| match event { #handlers },
        )))
    }

    pub(super) fn drawer_action(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let open = self.control_value(element, "open", Type::Bool)?;
        let set = self.set_control(element, &quote!(__xr_open))?;
        let opened = self.typed_event_values(element, "opened", &[])?;
        let closed = self.typed_event_values(element, "closed", &[])?;
        Ok(quote!({
            let ::xrack_runtime::ControlAction::Drawer(open) = action else { return false; };
            ::xrack_runtime::set_overlay_open(
                open, Some(input), || #open, |__xr_open| { #set },
                |__xr_open| { if __xr_open { #opened } else { #closed } },
            )
        }))
    }

    pub(super) fn popup_action(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let method = popup_method(element_key(element)?);
        Ok(quote!({
            let ::xrack_runtime::ControlAction::Popup(open) = action else { return false; };
            self.#method(open, Some(input))
        }))
    }

    pub(super) fn picker_arms(
        &self,
        element: OperationRef<'a>,
        kind: ItemKind,
        path: &[usize],
    ) -> Result<TokenStream, String> {
        let behavior = kind.behavior();
        let mut out = TokenStream::new();
        let popup = picker_field(element_key(element)?);
        let close = self.set_control_property(element, "open", &quote!(false))?;
        let (property, _) = picker_value(kind).ok_or("missing picker value")?;
        let assignment = if behavior == Behavior::FontPickerPopup {
            quote!(__xr_value.clone())
        } else {
            quote!(__xr_value)
        };
        let set = self.set_control_property(element, property, &assignment)?;
        let accepted = self.typed_event(element, "accepted", &quote!(__xr_value))?;
        let canceled = self.typed_event_values(element, "canceled", &[])?;
        let finish = match behavior {
            Behavior::TimePickerPopup => {
                let options = self.time_picker_options(element)?;
                out.extend(quote! {
                    [#(#path,)* 0, slot] => {
                        self.__state.#popup.edit_input(node, *slot, action, input, || #options)
                    },
                });
                quote!(self.__state.#popup.finish_input(node, role, input, || #options))
            }
            Behavior::DatePickerPopup => {
                let bounds = self.date_picker_bounds(element)?;
                out.extend(quote! {
                    [#(#path,)* 0] => {
                        if !self.__state.#popup.accepts_input(node, input) { return false; }
                        let bounds = #bounds;
                        input.is_current() && self.__state.#popup.edit(bounds, node, action)
                    },
                });
                quote!(self.__state.#popup.finish_input(node, role, input, || #bounds))
            }
            Behavior::FontPickerPopup => {
                out.extend(quote! {
                    [#(#path,)* 0, 0, ..] => input.is_current() && self.__state.#popup.edit(node, action),
                });
                quote!(self.__state.#popup.finish_with_role(node, role))
            }
            _ => {
                let show_alpha = self.binding_value_or(element, "show-alpha", quote!(false))?;
                out.extend(quote! {
                    [#(#path,)* 0, 0, ..] => {
                        let ::xrack_runtime::ControlAction::Spin(action) = action else { return false; };
                        if !self.__state.#popup.accepts_input(node, input) { return false; }
                        let show_alpha = #show_alpha;
                        input.is_current() && self.__state.#popup.spin(show_alpha, node, action)
                    },
                });
                quote!(self.__state.#popup.finish_input(node, role, input, || #show_alpha))
            }
        };
        out.extend(quote! {
            [#(#path),*] => {
                let ::xrack_runtime::ControlAction::Dialog(role) = action else { return false; };
                let Some(__xr_value) = (#finish) else { return false; };
                #close
                match role {
                    ::xrack_runtime::DialogRole::Accept => { #set #accepted }
                    ::xrack_runtime::DialogRole::Reject => { #canceled }
                }
                true
            },
        });
        Ok(out)
    }
}
