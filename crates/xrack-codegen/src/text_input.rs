use super::*;

impl<'a> Generator<'a> {
    fn text_input_constraints(
        &self,
        element: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream, TokenStream), String> {
        let mode = self.binding_value_or(
            element,
            "input-type",
            quote!(::xrack_runtime::InputType::Text),
        )?;
        let separator = self.binding_value_or(
            element,
            "decimal-separator",
            quote!(::std::string::String::new()),
        )?;
        let separator = quote!(if (#separator) == "," { ',' } else { '.' });
        let limit = self.optional_editor_binding(element, "maximum-length")?;
        Ok((mode, separator, limit))
    }

    fn optional_editor_binding(
        &self,
        element: OperationRef<'a>,
        name: &str,
    ) -> Result<TokenStream, String> {
        let binding = element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.attr("name") == Ok(name));
        match binding {
            Some(binding) => {
                let value = self.visual_value(binding, &self.visuals)?;
                Ok(quote!(::core::option::Option::Some(#value)))
            }
            None => Ok(quote!(::core::option::Option::None)),
        }
    }

    pub(super) fn text_acceptance_expression(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        self.text_validation_expression(element, false)
    }

    pub(super) fn text_validation_expression(
        &self,
        element: OperationRef<'a>,
        detailed: bool,
    ) -> Result<TokenStream, String> {
        if element.require_item_kind()? == ItemKind::ComboBox {
            let editable = self.binding_value_or(element, "editable", quote!(false))?;
            let (_, draft) = self.combo_state_value(element, "edit-text")?;
            let validation = self.text_validation_call(element, quote!(&__xr_draft), detailed)?;
            let inactive = if detailed {
                quote!(::xrack_runtime::InputValidity::Invalid)
            } else {
                quote!(false)
            };
            return Ok(quote! {
                if #editable {
                    let __xr_draft: ::std::string::String = (|| { #draft })();
                    #validation
                } else {
                    #inactive
                }
            });
        }
        let text = self.control_value(element, "text", Type::String)?;
        self.text_validation_call(element, quote!(&#text), detailed)
    }

    pub(super) fn check_text_submission(
        &self,
        element: OperationRef<'a>,
        text: TokenStream,
    ) -> Result<TokenStream, String> {
        self.text_validation_call(element, text, false)
    }

    fn text_validation_call(
        &self,
        element: OperationRef<'a>,
        text: TokenStream,
        detailed: bool,
    ) -> Result<TokenStream, String> {
        let (mode, separator, limit) = self.text_input_constraints(element)?;
        let minimum = self.binding_value_or(element, "minimum-length", quote!(0_i64))?;
        let condition = self.binding_value_or(element, "submit-when", quote!(true))?;
        let floor = self.optional_editor_binding(element, "minimum-value")?;
        let ceiling = self.optional_editor_binding(element, "maximum-value")?;
        let decimals = self.optional_editor_binding(element, "decimals")?;
        let mask =
            self.binding_value_or(element, "input-mask", quote!(::std::string::String::new()))?;
        let pattern = self.binding_value_or(
            element,
            "input-pattern",
            quote!(::std::string::String::new()),
        )?;
        let (function, rules) = if detailed {
            (
                format_ident!("text_input_validity"),
                quote!(|| #mask, || #pattern, || #condition),
            )
        } else {
            (
                format_ident!("text_submission_with_mask"),
                quote!(|| #mask, || ::xrack_runtime::input_pattern_accepts(&#pattern, __xr_text) && (#condition)),
            )
        };
        Ok(quote!({
            let __xr_text = #text;
            ::xrack_runtime::#function(
            __xr_text, #mode, || #separator, || #limit, || #minimum,
            |mode| ::xrack_runtime::NumericTextLimits {
                minimum: #floor,
                maximum: #ceiling,
                decimals: if mode == ::xrack_runtime::InputType::Decimal {
                    #decimals
                } else {
                    ::core::option::Option::None
                },
            },
            #rules,
        )
        }))
    }

    fn live_editor_guard(&self, element: OperationRef<'a>) -> Result<TokenStream, String> {
        let kind = element.require_item_kind()?;
        let (mode, separator, limit) = self.text_input_constraints(element)?;
        let mask =
            self.binding_value_or(element, "input-mask", quote!(::std::string::String::new()))?;
        let pattern = self.binding_value_or(
            element,
            "input-pattern",
            quote!(::std::string::String::new()),
        )?;
        let matches = quote! {
            #mask == node.text("input-mask").unwrap_or_default()
                && #pattern == node.text("input-pattern").unwrap_or_default()
                && node.allows_text_edit_with(&text, #mode, || #separator, || #limit)
        };
        let allowed = if kind == ItemKind::ComboBox {
            let editable = self.binding_value_or(element, "editable", quote!(false))?;
            let model_current = self.combo_model_current(element)?;
            let draft_current = self.combo_draft_current(element, &model_current)?;
            quote!(node.prepare_combo_edit(input, || #editable, || {
                (#draft_current) && (#matches)
            }))
        } else {
            let read_only = self.binding_value_or(element, "read-only", quote!(false))?;
            let current = self.control_value(element, "text", Type::String)?;
            quote!(node.prepare_text_edit(input, || !(#read_only), || #current, || #matches))
        };
        Ok(quote!(if !(#allowed) { return false; }))
    }

    pub(super) fn edit_arms(
        &self,
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        if element.kind() == OperationKind::Instance {
            return Ok(());
        }
        let track = if has_editing_finished(element) {
            let handle = focus_handle(element_key(element)?);
            quote! {
                self.__state.#handle.record_editor_edit(::xrack_runtime::text_input_value(node), &text);
            }
        } else {
            TokenStream::new()
        };
        if combo_editor(element) {
            let guard = self.live_editor_guard(element)?;
            let set = self.set_control_property(element, "edit-text", &quote!(text.clone()))?;
            let edited = self.typed_event(element, "edited", &quote!(text))?;
            out.extend(quote!([#(#path),*] => { #guard #set #track #edited true },));
        } else if element.require_item_kind() == Ok(ItemKind::ColorPickerPopup) {
            let popup = picker_field(element_key(element)?);
            let show_alpha = self.binding_value_or(element, "show-alpha", quote!(false))?;
            out.extend(quote! {
                [#(#path,)* 0, 0, 0, 1] => {
                    if !self.__state.#popup.accepts_input(node, input) { return false; }
                    let show_alpha = #show_alpha;
                    input.is_current() && self.__state.#popup.edit_hex(show_alpha, node, text)
                },
            });
        } else if element.require_item_kind() == Ok(ItemKind::SearchField) {
            let guard = self.live_editor_guard(element)?;
            let edit = search_method(element_key(element)?, "input");
            out.extend(
                quote!([#(#path),*] => { #guard self.#edit(::xrack_runtime::SearchInput::Edit(text)) },),
            );
        } else if control_link(element, "styled-content").is_some() {
            let guard = self.live_editor_guard(element)?;
            let current = self.control_value(element, "styled-content", Type::StyledText)?;
            let revision = self.binding_value_or(element, "document-revision", quote!(0_i64))?;
            let styled_edited = self.typed_event(element, "styled-edited", &quote!(__xr_value))?;
            let assign = if styled_edited.is_empty() {
                quote!(__xr_value)
            } else {
                quote!(__xr_value.clone())
            };
            let set = self.set_control_property(element, "styled-content", &assign)?;
            let edited = self.typed_event(element, "edited", &quote!(text))?;
            out.extend(quote!([#(#path),*] => {
                #guard
                let Some(__xr_value)=input.event().styled_update(node,&(#current),#revision) else {return false;};
                if !input.is_current() {return false;}
                #set
                #styled_edited
                if ::xrack_runtime::text_input_value(node) != text {
                    #track #edited
                }
                true
            },));
        } else if element.item_kind().is_some_and(is_multiline_text_input) || text_item(element) {
            let guard = self.live_editor_guard(element)?;
            let multiline = element.item_kind().is_some_and(is_multiline_text_input);
            let finish = has_editing_finished(element);
            let preserve = finish
                || multiline
                    && element
                        .children_of(OperationKind::Handler)
                        .any(|handler| handler.attr("name") == Ok("edited"));
            let value = if preserve {
                quote!(text.clone())
            } else {
                quote!(text)
            };
            let set = self.set_control(element, &value)?;
            let edited = if multiline {
                self.typed_event(element, "edited", &quote!(text))?
            } else {
                quote! { self.__dispatch_handler(path, "edited"); }
            };
            out.extend(quote!([#(#path),*] => { #guard #set #track #edited true },));
        }
        for (index, child) in static_children(element) {
            path.push(index);
            self.edit_arms(child, path, out)?;
            path.pop();
        }
        Ok(())
    }
}
