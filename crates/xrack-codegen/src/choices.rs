use super::*;

impl<'a> Generator<'a> {
    pub(super) fn combo_actions(
        &self,
        element: OperationRef<'a>,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let record = self.record_combos.get(element_key(element)?);
        let ty = match record {
            Some(combo) => self.record_field_type(combo.record.clone(), &combo.value)?,
            None => Type::String,
        };
        let variant = combo_value_variant(&ty)?;
        let by_value =
            controlled_property(element).is_some_and(|(name, _)| name == "current-value");
        let chosen = if by_value {
            quote!(__xr_value.clone())
        } else {
            quote!(selection.index as ::core::primitive::i64)
        };
        let set = self.set_control(element, &chosen)?;
        let selected = self.typed_event(element, "selected", &quote!(__xr_label.to_owned()))?;
        let records = record.is_some();
        let mut updates = TokenStream::new();
        if records {
            let value_selected =
                self.typed_event(element, "value-selected", &quote!(__xr_value.clone()))?;
            if !value_selected.is_empty() {
                updates.extend(quote! {
                    ::xrack_runtime::ComboUpdate::ValueSelected(::xrack_runtime::Value::#variant(__xr_value)) => { #value_selected },
                });
            }
        }
        let (finish_state, finish) = if has_editing_finished(element) {
            let handle = focus_handle(element_key(element)?);
            let accepts = self.check_text_submission(element, quote!(__xr_text))?;
            let (_, live_draft) = self.combo_state_value(element, "edit-text")?;
            let handler = self.typed_event_values(
                element,
                "editing-finished",
                &[quote!(__xr_text), quote!(__xr_acceptable)],
            )?;
            updates.extend(quote! {
                ::xrack_runtime::ComboUpdate::FinishEdit { text: __xr_text, accepted } => {
                    if __xr_edit_before.as_deref().is_some_and(|before| {
                        self.__state.#handle.take_editor_changes(before)
                    }) {
                        __xr_finished = Some((__xr_text.to_owned(), accepted || #accepts));
                    }
                },
            });
            (
                quote! {
                    let __xr_edit_before: Option<::std::string::String> =
                        self.__state.#handle.has_editor_changes().then(|| { #live_draft });
                    if !input.is_current() { return false; }
                    let mut __xr_finished = ::core::option::Option::None;
                },
                quote! {
                    if applied && let Some((__xr_text, __xr_acceptable)) = __xr_finished {
                        #handler
                    }
                },
            )
        } else {
            (TokenStream::new(), TokenStream::new())
        };
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let available = self.element_allows_routed_input(element, is_root, &projection)?;
        let editable = self.binding_value_or(element, "editable", quote!(false))?;
        let mut adoption = TokenStream::new();
        let editor = if combo_editor(element) {
            let text = quote!(__xr_text.to_owned());
            let accepted = self.typed_event(element, "accepted", &text)?;
            let accepted = if accepted.is_empty() || by_value && !records {
                accepted
            } else {
                adoption = quote!(let __xr_can_adopt = choice.accepts_unmatched_text(););
                let draft = self.combo_explicit_draft(element)?;
                let (property, ty) =
                    controlled_property(element).ok_or("missing ComboBox selection")?;
                let current = self.control_value(element, property, ty)?;
                let live_model = self.combo_state_model(element, record)?;
                quote! {
                    if __xr_can_adopt {
                        let selection = ::xrack_runtime::resolve_combo_after_accept(
                            __xr_text,
                            || ((#draft).as_deref() == Some(__xr_text)).then(|| ::xrack_runtime::Value::from(#current)),
                            || { #accepted },
                            || (#available) && (#editable),
                            || #live_model,
                        );
                        if let Some(selection) = selection
                            && let ::xrack_runtime::Value::#variant(__xr_value) = &selection.value
                        {
                            #set
                        }
                    } else {
                        #accepted
                    }
                }
            };
            let set_text = self.set_control_property(element, "edit-text", &text)?;
            updates.extend(quote! {
                ::xrack_runtime::ComboUpdate::SetEditText(__xr_text) => { #set_text },
                ::xrack_runtime::ComboUpdate::Accepted(__xr_text) => { #accepted },
            });
            if !by_value {
                let clear = self.set_control(element, &quote!(-1_i64))?;
                updates.extend(quote!(::xrack_runtime::ComboUpdate::ClearIndex => { #clear },));
            } else if !records {
                let free_text = self.set_control(element, &text)?;
                updates.extend(
                    quote!(::xrack_runtime::ComboUpdate::SetFreeText(__xr_text) => { #free_text },),
                );
            }
            if default_combo_edit_text(element) {
                let field = control_field(element_key(element)?, "edit-text");
                updates.extend(quote!(::xrack_runtime::ComboUpdate::ResetEditText => self.__state.#field.reset(),));
                quote!(Default)
            } else {
                quote!(Explicit)
            }
        } else {
            quote!(None)
        };
        let model_current = self.combo_model_current(element)?;
        // Model identity was already checked before resolving a submission.
        let draft_current = if combo_editor(element) {
            let current = self.combo_draft_current(element, &quote!(true))?;
            let accepts = self
                .check_text_submission(element, quote!(::xrack_runtime::text_input_value(node)))?;
            quote!((#current) && (#accepts))
        } else {
            quote!(false)
        };
        Ok(quote! {
            let ::core::option::Option::Some(choice) = ::xrack_runtime::prepare_combo_input_with_live_draft(
                node, action, || #available, || #editable, || #model_current, || #draft_current,
            ) else { return false; };
            if !input.is_current() { return false; }
            #finish_state
            #adoption
            let applied = choice.apply(::xrack_runtime::ComboEditor::#editor, #by_value, #records, |update| {
                match update {
                    ::xrack_runtime::ComboUpdate::Select(selection) => {
                        let ::xrack_runtime::Value::#variant(__xr_value) = &selection.value else { return false; };
                        #set
                    }
                    ::xrack_runtime::ComboUpdate::Selected(__xr_label) => { #selected }
                    #updates
                    _ => {}
                }
                true
            });
            #finish
            applied
        })
    }

    pub(super) fn combo_model_current(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let Some(binding) = model_binding(element) else {
            return Ok(quote!(true));
        };
        let model = self.visual_value(binding, &self.visuals)?;
        Ok(quote!(::xrack_runtime::combo_model_is_current(node, &#model)))
    }

    fn combo_explicit_draft(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let draft = if default_combo_edit_text(element) {
            let field = control_field(element_key(element)?, "edit-text");
            quote!(self.__state.#field.explicit_value())
        } else {
            let text = self.control_value(element, "edit-text", Type::String)?;
            quote!(::core::option::Option::Some(#text))
        };
        Ok(draft)
    }

    pub(super) fn combo_draft_current(
        &self,
        element: OperationRef<'a>,
        model_current: &TokenStream,
    ) -> Result<TokenStream, String> {
        let draft = self.combo_explicit_draft(element)?;
        let (name, ty) = controlled_property(element).ok_or("missing ComboBox selection")?;
        let selection = self.control_value(element, name, ty)?;
        Ok(quote!(node.combo_draft_is_current(#draft, || {
            (#model_current) && node.combo_selection_is_current(
                #name, &::xrack_runtime::Value::from(#selection),
            )
        })))
    }

    pub(super) fn navigation_model_move(
        &self,
        group: OperationRef<'a>,
        valid: TokenStream,
    ) -> Result<TokenStream, String> {
        let event = xrack_syntax::builtins::item_navigation_move_event(group.require_item_kind()?)
            .ok_or("missing navigation move event")?;
        let event =
            self.typed_event_values(group, event, &[quote!(from as i64), quote!(to as i64)])?;
        let (current, update) = if controlled_property(group)
            .is_some_and(|(name, _)| name == "current-index")
        {
            let current = self.control_value(group, "current-index", Type::Int)?;
            let set = self.set_control(group, &quote!(__xr_next))?;
            (
                quote! {
                    let __xr_previous = #current;
                    let __xr_next = ::xrack_runtime::moved_navigation_index(from, to, __xr_previous);
                },
                quote! { if __xr_next != __xr_previous { #set } },
            )
        } else {
            (TokenStream::new(), TokenStream::new())
        };
        Ok(quote! {{
            if from == to || from.max(to) >= ::xrack_runtime::ListModel::row_count(&*model) {
                false
            } else {
                #current
                if (#valid) && model.move_row(from, to) {
                    #update
                    #event
                    true
                } else {
                    false
                }
            }
        }})
    }

    pub(super) fn tab_move_arm(&self, bar: OperationRef<'a>) -> Result<TokenStream, String> {
        let model = self
            .group_option_model(bar, &self.visuals)?
            .ok_or("missing reorderable tab model")?;
        let read = self.group_option_reader(bar, GroupOptionRead::Select(false))?;
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let enabled = self.row_binding_or(bar, "reorderable", quote!(false), &projection)?;
        let commit = self.navigation_model_move(
            bar,
            quote!(input.is_current() && movement.matches_model(&*model)),
        )?;
        Ok(quote! {
            if let ::xrack_runtime::ControlAction::MoveTab(movement) = action {
                let model = #model;
                if !::xrack_runtime::prepare_tab_move(node, movement, input, &model, || #enabled, #read)
                {
                    return false;
                }
                let (from, to) = (movement.from, movement.to);
                return #commit;
            }
        })
    }
}
