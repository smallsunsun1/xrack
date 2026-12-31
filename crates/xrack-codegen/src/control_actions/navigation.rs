use super::*;

impl<'a> Generator<'a> {
    pub(super) fn swipe_delegate_action(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let current = self.control_value(element, "open-side", Type::SwipeSide)?;
        let set = self.set_control(element, &quote!(__xr_side))?;
        let changed = self.typed_event(element, "changed", &quote!(__xr_side))?;
        let full_swiped = self.typed_event(element, "full-swiped", &quote!(__xr_side))?;
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let mut panels = TokenStream::new();
        let mut full_panels = TokenStream::new();
        for panel in scene_children(element) {
            let kind = panel.require_item_kind()?;
            if matches!(kind, ItemKind::SwipeLeft | ItemKind::SwipeRight) {
                let visible = self.row_binding_or(panel, "visible", quote!(true), &projection)?;
                let enabled = self.row_binding_or(panel, "enabled", quote!(true), &projection)?;
                let flag = if kind == ItemKind::SwipeLeft {
                    "full-swipe-left"
                } else {
                    "full-swipe-right"
                };
                let full = self.row_binding_or(element, flag, quote!(false), &projection)?;
                let variant = format_ident!("{}", kind.name());
                panels.extend(quote!(::xrack_runtime::ItemKind::#variant => #visible,));
                full_panels.extend(quote!(::xrack_runtime::ItemKind::#variant => (#visible) && (#enabled) && (#full),));
            }
        }
        Ok(quote!({
            if let ::xrack_runtime::ControlAction::FullSwipe { side: __xr_side, from } = action {
                if node.swipe_side() != from || !node.allows_full_swipe(__xr_side)
                    || !input.available(|| #current == from && __xr_side.panel().is_some_and(|panel| match panel { #full_panels _ => false }))
                {
                    return false;
                }
                #full_swiped
                return true;
            }
            let ::xrack_runtime::ControlAction::SwipeDelegate(__xr_side) = action else { return false; };
            if !::xrack_runtime::prepare_swipe_side(
                node, __xr_side, input, || #current,
                |panel| match panel { #panels _ => false },
            ) {
                return false;
            }
            #set
            #changed
            true
        }))
    }

    pub(super) fn stack_back_action(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let method = stack_navigate_method(element_key(element)?);
        Ok(quote!({
            let ::xrack_runtime::ControlAction::StackBack { revision } = action else { return false; };
            if !node.stack_view().snapshot.as_ref().is_some_and(|stack| stack.revision() == revision) {
                return false;
            }
            self.#method(Some(revision), ::xrack_runtime::StackNavigation::Pop, Some(input))
        }))
    }
}
