use super::*;

impl<'a> Generator<'a> {
    pub(super) fn text_submission_action(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let accepts = self.text_acceptance_expression(element)?;
        Ok(quote! {
            action == ::xrack_runtime::ControlAction::ValidateTextSubmission
                && input.available(|| #accepts)
        })
    }

    pub(super) fn expander_action(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let change =
            self.expander_change(element, &quote!(Some(input)), &quote!(Some(expanded)))?;
        Ok(quote!({
            let ::xrack_runtime::ControlAction::Expander(expanded) = action else { return false; };
            #change
        }))
    }

    pub(super) fn text_link_action(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let receiver = quote!(self);
        let activate = self.text_link_activation(element, ExpressionContext::new(&receiver))?;
        Ok(quote!({
            let ::xrack_runtime::ControlAction::ActivateTextLink(index) = action else { return false; };
            #activate
        }))
    }

    pub(super) fn linked_action(
        &self,
        element: OperationRef<'a>,
        behavior: Behavior,
    ) -> Result<TokenStream, String> {
        let activate =
            action_activate_method(action_ref(element).ok_or("missing action reference")?);
        let expected = match behavior {
            Behavior::MenuItem => quote!(ActivateMenuItem),
            Behavior::Shortcut => quote!(ActivateShortcut),
            _ => quote!(ActivateAction),
        };
        Ok(quote! {
            action == ::xrack_runtime::ControlAction::#expected
                && self.#activate(|| true, Some(input))
        })
    }

    pub(super) fn shortcut_action(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let activated = self.typed_event_values(element, "activated", &[])?;
        let ambiguous = self.typed_event_values(element, "activated-ambiguously", &[])?;
        Ok(quote!({
            match action {
                ::xrack_runtime::ControlAction::ActivateShortcut => { #activated }
                ::xrack_runtime::ControlAction::AmbiguousShortcut => { #ambiguous }
                _ => return false,
            }
            true
        }))
    }

    pub(super) fn menu_item_action(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let checked = self.control_value(element, "checked", Type::Bool)?;
        let toggle = self.set_control(element, &quote!(__xr_next))?;
        let available = self.control_available(element, is_root)?;
        let checkable = self.binding_value_or(element, "checkable", quote!(false))?;
        let activated = element
            .children_of(OperationKind::Handler)
            .find(|handler| handler.attr("name") == Ok("activated"))
            .map(|handler| self.statements(handler))
            .transpose()?
            .unwrap_or_default();
        Ok(quote!({
            if action != ::xrack_runtime::ControlAction::ActivateMenuItem { return false; }
            let ::core::option::Option::Some(next) = ::xrack_runtime::prepare_action_activation(
                || #available, || #checkable, || #checked,
            ) else { return false; };
            if !input.is_current() { return false; }
            if let ::core::option::Option::Some(__xr_next) = next { #toggle }
            #activated
            true
        }))
    }

    pub(super) fn delay_button_action(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let current = self.control_value(element, "checked", Type::Bool)?;
        let set = self.set_control(element, &quote!(__xr_checked))?;
        let activated = self.typed_event_values(element, "activated", &[])?;
        let available = self.control_available(element, is_root)?;
        let delay = element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::DELAY))
            .map(|binding| {
                let value = self.visual_value(binding, &self.visuals)?;
                Ok::<_, String>(quote!(::core::option::Option::Some(#value)))
            })
            .transpose()?
            .unwrap_or_else(|| quote!(::core::option::Option::None));
        Ok(quote!({
            let ::xrack_runtime::ControlAction::DelayButton(__xr_checked) = action else { return false; };
            if !::xrack_runtime::delay_button_transition_is_current(
                node, __xr_checked, || #available, || #delay, || #current,
            ) {
                return false;
            }
            if !input.is_current() { return false; }
            #set
            if __xr_checked { #activated }
            true
        }))
    }
}
