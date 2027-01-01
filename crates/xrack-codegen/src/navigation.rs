use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn group_option_model(
        &self,
        element: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<Option<TokenStream>, String> {
        let Some(template) = scene_children(element).next() else {
            return Ok(None);
        };
        self.group_template_model(template, scope)
    }

    pub(super) fn group_template_model(
        &self,
        template: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<Option<TokenStream>, String> {
        let Some(model) = template.children_of(OperationKind::Repeat).next() else {
            return Ok(None);
        };
        if self.empty_repeat(template) || self.static_subtree(template) {
            return Ok(None);
        }
        let repeat = &scope.repeats[element_key(template)?];
        let field = repeat_field(repeat.index());
        let receiver = scope.receiver();
        let source = self.visual_expr(self.operand(model, 0)?, scope)?;
        Ok(Some(quote!(#receiver.#field.resolve_model(|| #source))))
    }

    fn live_group_option(
        &self,
        option: OperationRef<'a>,
        scope: &VisualScope<'_>,
        available: TokenStream,
        read: GroupOptionRead,
    ) -> Result<TokenStream, String> {
        let label = match read {
            GroupOptionRead::Select(true) => self.live_radio_value(option, scope)?,
            GroupOptionRead::Select(false) => quote!(::std::string::String::new()),
            GroupOptionRead::Close => {
                let receiver = quote!(self);
                let projection = TableProjection::for_input(&receiver);
                let closable = self.row_input_flag(
                    option,
                    "closable",
                    quote!(__xr_tabs_closable()),
                    scope,
                    &projection,
                    false,
                )?;
                let value = option
                    .children()
                    .find(|binding| {
                        binding.kind() == OperationKind::Bind
                            && binding.property_id() == Some(Prop::VALUE)
                    })
                    .map(|binding| self.visual_value(binding, scope))
                    .transpose()?
                    .unwrap_or_else(|| quote!(::std::string::String::new()));
                return Ok(quote! { ((#available) && (#closable)).then(|| #value) });
            }
        };
        Ok(quote! {
            (#available).then(|| if read_label { #label } else { ::std::string::String::new() })
        })
    }

    pub(super) fn live_radio_value(
        &self,
        option: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        Ok(["value", "text"]
            .into_iter()
            .find_map(|name| {
                option
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.attr("name") == Ok(name))
            })
            .map(|binding| self.visual_value(binding, scope))
            .transpose()?
            .unwrap_or_else(|| quote!(::std::string::String::new())))
    }

    pub(super) fn radio_choice(&self, group: OperationRef<'a>) -> Result<TokenStream, String> {
        let (property, ty) = controlled_property(group).ok_or("missing radio selection")?;
        let current = self.control_value(group, property, ty)?;
        let selection = if property == "current-value" {
            quote!(Value)
        } else {
            quote!(Index)
        };
        let mut blocks = TokenStream::new();
        let receiver = quote!(self);
        for (declaration, option) in scene_children(group).enumerate() {
            if self.empty_repeat(option) {
                continue;
            }
            let repeat = option.children_of(OperationKind::Repeat).next();
            let projection = TableProjection::new(ExpressionContext {
                repeat_parameters: repeat.is_some(),
                ..ExpressionContext::new(&receiver)
            });
            let available = self.element_allows_editing(option, &projection)?;
            let property = if option
                .children_of(OperationKind::Bind)
                .any(|binding| binding.property_id() == Some(Prop::VALUE))
            {
                "value"
            } else {
                "text"
            };
            let label = self.row_binding_or(
                option,
                property,
                quote!(::std::string::String::new()),
                &projection,
            )?;
            let selectors = self.input_selectors(&projection)?;
            let (init, count, parameters) = if let Some(repeat) = repeat {
                self.sampled_group_options(option, repeat)?
            } else {
                (TokenStream::new(), quote!(1usize), TokenStream::new())
            };
            blocks.extend(quote! {
                if matches!(&selection, ::xrack_runtime::ButtonGroupSelection::Index(index) if *index < 0) {
                    return ::core::option::Option::None;
                }
                {
                    #init
                    if let ::core::option::Option::Some(row) = selection.select_radio_option(
                        #count, |__xr_index, read_label| {
                            #parameters
                            #selectors
                            (#available).then(|| {
                                if read_label { #label } else { ::std::string::String::new() }
                            })
                        },
                    ) {
                        return ::core::option::Option::Some((#declaration, row));
                    }
                }
            });
        }
        Ok(quote! {
            let mut selection = ::xrack_runtime::ButtonGroupSelection::#selection(#current);
            #blocks
            ::core::option::Option::None
        })
    }

    fn sampled_group_options(
        &self,
        option: OperationRef<'a>,
        repeat: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream, TokenStream), String> {
        let model = match self.group_template_model(option, &self.visuals)? {
            Some(model) => model,
            None => {
                let value = self.expr(self.operand(repeat, 0)?)?;
                quote!(::std::rc::Rc::new(#value))
            }
        };
        let repeat = RepeatRef::from_operation(repeat)?;
        let item = parameter_ident(repeat.item);
        let index = repeat.index.map(|name| {
            let index = parameter_ident(name);
            quote!(let #index = || __xr_index as i64;)
        });
        Ok((
            quote!(let model = #model;),
            quote!(::xrack_runtime::ListModel::row_count(&*model).min(4096)),
            quote! {
                let #item = || ::xrack_runtime::ListModel::item(&*model, __xr_index);
                #index
            },
        ))
    }

    pub(super) fn navigation_choice(&self, group: OperationRef<'a>) -> Result<TokenStream, String> {
        let by_value = navigation_selects_by_value(group);
        let layout = group.require_item_kind() == Ok(ItemKind::StackLayout);
        let exact_index = layout || group.require_item_kind() == Ok(ItemKind::TabWidget);
        let (property, ty) = controlled_property(group).ok_or("missing navigation selection")?;
        let current = self.control_value(group, property, ty)?;
        let receiver = quote!(self);
        let resolve = |options: TokenStream| {
            if by_value {
                quote!(::xrack_runtime::resolve_navigation_value(&requested, #options))
            } else {
                quote!(::xrack_runtime::resolve_swipe_index(::core::option::Option::Some(requested), #options))
            }
        };
        if let Some(option) = scene_children(group).next()
            && let Some(repeat) = option.children_of(OperationKind::Repeat).next()
        {
            if self.empty_repeat(option) {
                return Ok(quote!(::core::option::Option::None));
            }
            let (init, count, parameters) = self.sampled_group_options(option, repeat)?;
            let projection = TableProjection::new(ExpressionContext {
                repeat_parameters: true,
                ..ExpressionContext::new(&receiver)
            });
            let available = if layout {
                quote!(true)
            } else {
                self.element_allows_editing(option, &projection)?
            };
            let selectors = self.input_selectors(&projection)?;
            let option = if by_value {
                let label = self.row_binding_or(
                    option,
                    "value",
                    quote!(::std::string::String::new()),
                    &projection,
                )?;
                quote!((#available).then(|| #label))
            } else {
                available
            };
            if exact_index && !by_value {
                return Ok(quote! {
                    let requested = #current;
                    #init
                    let __xr_index = ::core::primitive::usize::try_from(requested).ok()?;
                    if __xr_index >= #count { return ::core::option::Option::None; }
                    #parameters
                    #selectors
                    (#option).then_some(__xr_index)
                });
            }
            let options = resolve(quote!((0..#count).map(|__xr_index| {
                #parameters
                #selectors
                #option
            })));
            return Ok(quote! {
                let requested = #current;
                #init
                #options
            });
        }
        let projection = TableProjection::new(ExpressionContext::new(&receiver));
        let options = scene_children(group)
            .map(|option| {
                let available = if layout {
                    quote!(true)
                } else {
                    self.element_allows_editing(option, &projection)?
                };
                if by_value {
                    let label = self.live_radio_value(option, &self.visuals)?;
                    Ok(quote!((#available).then(|| #label)))
                } else {
                    Ok(available)
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        let slots = 0..options.len();
        let count = options.len();
        let missing = if by_value {
            quote!(::core::option::Option::None)
        } else {
            quote!(false)
        };
        let eligible = quote!(|slot| match slot { #(#slots => #options,)* _ => #missing });
        if exact_index && !by_value {
            return Ok(
                quote!(::core::primitive::usize::try_from(#current).ok().filter(|index| (#eligible)(*index))),
            );
        }
        let visible = if group.require_item_kind() == Ok(ItemKind::SwipeView) {
            self.row_binding_or(group, "visible", quote!(true), &projection)?
        } else {
            quote!(true)
        };
        let selected = resolve(quote!((0..#count).map(#eligible)));
        Ok(quote! {
            if !(#visible) { return ::core::option::Option::None; }
            let requested = #current;
            #selected
        })
    }

    pub(super) fn virtual_radio_choice(
        &self,
        view: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let index = self.list_selection_index(view)?;
        let current = quote!(::core::primitive::usize::try_from(#index).ok());
        if has_list_visibility(view) {
            let visible = visible_list_model(element_key(view)?);
            Ok(quote!((#current).and_then(|index| self.#visible().positions().source_index(index))))
        } else {
            Ok(current)
        }
    }

    pub(super) fn group_option_reader(
        &self,
        element: OperationRef<'a>,
        read: GroupOptionRead,
    ) -> Result<TokenStream, String> {
        if let Some(template) = scene_children(element).next()
            && let Some(model) = template.children_of(OperationKind::Repeat).next()
        {
            if self.empty_repeat(template) || self.static_subtree(template) {
                if matches!(read, GroupOptionRead::Close) {
                    return Ok(quote! {
                        |_, slot, _| ::xrack_runtime::group_item(node, slot)
                            .filter(|item| if item.properties.contains_key("closable") {
                                item.boolean("closable", false)
                            } else {
                                __xr_tabs_closable()
                            })
                            .map(|item| item.text("value").unwrap_or("").to_owned())
                    });
                }
                return Ok(quote! {
                    |_, slot, read_label| ::xrack_runtime::group_item(node, slot).map(|item| {
                        if read_label { ::xrack_runtime::radio_value(item).to_owned() } else { ::std::string::String::new() }
                    })
                });
            }
            if repeated_navigation_page(element).is_some() {
                let describe = self.sample_repeated_navigation_option(template, model, read)?;
                return Ok(quote!(|model, slot, read_label| {
                    let model = &**model;
                    let __xr_index = slot;
                    #describe
                }));
            }
            let option = self.repeated_group_option(template, model, read, &quote!(slot))?;
            return Ok(quote!(|model, slot, read_label| #option));
        }

        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        let mut options = TokenStream::new();
        for (slot, child) in static_children(element) {
            let available = self.element_allows_editing(child, &projection)?;
            let option = self.live_group_option(child, &self.visuals, available, read)?;
            options.extend(quote!(#slot => #option,));
        }
        Ok(quote!(|_, slot, read_label| match slot { #options _ => ::core::option::Option::None }))
    }

    fn repeated_group_option(
        &self,
        template: OperationRef<'a>,
        repeat_op: OperationRef<'a>,
        read: GroupOptionRead,
        row: &TokenStream,
    ) -> Result<TokenStream, String> {
        let repeat = &self.visuals.repeats[element_key(template)?];
        let field = repeat_field(repeat.index());
        let row_state = row_local(repeat.index());
        let parameters = RepeatRef::from_operation(repeat_op)?;
        let item = parameter_ident(parameters.item);
        let bind_index = parameters.index.map(|index| {
            let index = parameter_ident(index);
            quote!(let #index = __xr_row_index;)
        });
        let available = self.item_delegate_available(template, &repeat.row)?;
        let option = self.live_group_option(template, &repeat.row, available, read)?;
        Ok(quote! {{
            let key = node.child_at(slot)?.row_key?;
            self.__state.__visuals.#field.with_resolved_row_state(
                model, #row, key,
                |#item, __xr_row_index, #row_state| {
                    let __xr_index = #row;
                    #bind_index
                    #option
                },
            ).flatten()
        }})
    }

    pub(super) fn radio_group_options(
        &self,
        element: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream), String> {
        let mut sampling = TokenStream::new();
        let mut options = TokenStream::new();
        let mut models = Vec::new();
        let receiver = quote!(self);
        let projection = TableProjection::for_input(&receiver);
        for (declaration, child) in scene_children(element).enumerate() {
            let option = if let Some(repeat) = child.children_of(OperationKind::Repeat).next() {
                let Some(source) = self.group_template_model(child, &self.visuals)? else {
                    continue;
                };
                let sample = format_ident!("__xr_radio_model_{declaration}");
                let model = Literal::usize_unsuffixed(models.len());
                models.push(sample.clone());
                let read = quote!({
                    let model = #source;
                    if !node.radio_option_model_is_current(#declaration, &*model) {
                        return ::core::option::Option::None;
                    }
                    ::core::option::Option::Some(model)
                });
                if declaration == 0 {
                    sampling.extend(quote!(let #sample = #read;));
                } else {
                    sampling.extend(quote! {
                        let #sample = if #declaration <= __xr_declaration #read
                            else { ::core::option::Option::None };
                    });
                }
                let repeated = self.repeated_group_option(
                    child,
                    repeat,
                    GroupOptionRead::Select(true),
                    &quote!(sample.1),
                )?;
                quote!({
                    let model = sample.2.#model.as_ref()?;
                    #repeated
                })
            } else {
                let available = self.element_allows_editing(child, &projection)?;
                self.live_group_option(
                    child,
                    &self.visuals,
                    available,
                    GroupOptionRead::Select(true),
                )?
            };
            options.extend(quote!(#declaration => #option,));
        }
        Ok((
            quote!({
                let (__xr_declaration, __xr_row) = node.radio_option_location(index)?;
                #sampling
                ::core::option::Option::Some((__xr_declaration, __xr_row, (#(#models,)*)))
            }),
            quote!(|sample, slot, read_label| match sample.0 {
                #options
                _ => ::core::option::Option::None,
            }),
        ))
    }

    fn sample_repeated_navigation_option(
        &self,
        page: OperationRef<'a>,
        repeat: OperationRef<'a>,
        read: GroupOptionRead,
    ) -> Result<TokenStream, String> {
        let (_, _, parameters) = self.sampled_group_options(page, repeat)?;
        let component = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&component)
        });
        let available = self.element_allows_editing(page, &projection)?;
        let (available, read_value) = if matches!(read, GroupOptionRead::Close) {
            let closable =
                self.row_binding_or(page, "closable", quote!(__xr_tabs_closable()), &projection)?;
            (quote!((#available) && (#closable)), quote!(true))
        } else {
            (available, quote!(read_label))
        };
        let value = self.row_binding_or(
            page,
            "value",
            quote!(::std::string::String::new()),
            &projection,
        )?;
        let selectors = self.input_selectors(&projection)?;
        Ok(quote! {
            #parameters
            #selectors
            (#available).then(|| if #read_value { #value } else { ::std::string::String::new() })
        })
    }

    fn describe_repeated_navigation_page(
        &self,
        page: OperationRef<'a>,
        repeat: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let (_, _, parameters) = self.sampled_group_options(page, repeat)?;
        let component = quote!(self);
        let projection = TableProjection::new(ExpressionContext {
            repeat_parameters: true,
            ..ExpressionContext::new(&component)
        });
        let visible = self.row_binding_or(page, "visible", quote!(true), &projection)?;
        let enabled = self.row_binding_or(page, "enabled", quote!(true), &projection)?;
        let kind = page.require_item_kind()?;
        let mut properties = TokenStream::new();
        for property in [
            "title",
            "value",
            "accessible-name",
            "accessible-description",
        ] {
            let optional = |value| quote!(::core::option::Option::Some(#value));
            let base = page
                .children_of(OperationKind::Bind)
                .find(|binding| binding.attribute("name") == Some(property))
                .map(|binding| {
                    self.table_projection_value(binding, &projection)
                        .map(optional)
                })
                .transpose()?
                .unwrap_or_else(|| quote!(::core::option::Option::<::std::string::String>::None));
            let value = self.row_state_value_mapped(page, property, base, &projection, optional)?;
            let key = crate::render::property_key(property);
            properties.extend(quote! {
                if let ::core::option::Option::Some(value) = #value {
                    __xr_page.write_input(#key,value);
                }
            });
        }
        if kind == ItemKind::StackItem {
            for property in [
                "width",
                "height",
                "min-width",
                "min-height",
                "preferred-width",
                "preferred-height",
                "max-width",
                "max-height",
            ] {
                let optional = |value| quote!(::core::option::Option::Some(::xrack_runtime::PropertyValue::from(#value)));
                let base = page
                    .children_of(OperationKind::Bind)
                    .find(|binding| binding.attr("name") == Ok(property))
                    .map(|binding| {
                        self.table_projection_value(binding, &projection)
                            .map(optional)
                    })
                    .transpose()?
                    .unwrap_or_else(|| {
                        quote!(::core::option::Option::<::xrack_runtime::PropertyValue>::None)
                    });
                let value =
                    self.row_state_value_mapped(page, property, base, &projection, optional)?;
                let key = crate::render::property_key(property);
                properties.extend(quote! {
                    if let ::core::option::Option::Some(value) = #value {
                        __xr_page.write_input(#key,value);
                    }
                });
            }
        }
        if kind == ItemKind::Tab {
            let optional = |value| quote!(::core::option::Option::Some(#value));
            let base = page
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::CLOSABLE))
                .map(|binding| {
                    self.table_projection_value(binding, &projection)
                        .map(optional)
                })
                .transpose()?
                .unwrap_or_else(|| quote!(::core::option::Option::<::core::primitive::bool>::None));
            let closable =
                self.row_state_value_mapped(page, "closable", base, &projection, optional)?;
            properties.extend(quote! {
                if let ::core::option::Option::Some(flag) = #closable {
                    __xr_page.write_input(::xrack_runtime::PropertyId::CLOSABLE, flag);
                }
            });
        }
        let selectors = self.input_selectors(&projection)?;
        let variant = format_ident!("{}", kind.name());
        Ok(quote! {
            #parameters
            #selectors
            let mut __xr_page = ::xrack_runtime::Node::new(
                ::xrack_runtime::ItemKind::#variant,
                ::core::option::Option::None,
            );
            __xr_page.write_input(::xrack_runtime::PropertyId::VISIBLE, #visible);
            __xr_page.write_input(::xrack_runtime::PropertyId::ENABLED, #enabled);
            #properties
            __xr_page
        })
    }

    pub(super) fn append_repeated_navigation_pages(
        &self,
        page: OperationRef<'a>,
        repeat_op: OperationRef<'a>,
        scope: &VisualScope<'_>,
        name: &Ident,
        out: &mut TokenStream,
        next: &mut usize,
    ) -> Result<(), String> {
        let repeat = &scope.repeats[element_key(page)?];
        let field = repeat_field(repeat.index());
        let receiver = scope.receiver();
        let model = self
            .group_template_model(page, scope)?
            .ok_or("missing navigation page model")?;
        let factory = self.repeat_delegate_factory(repeat, repeat_op, None)?;
        let draw = self.repeat_row(page, repeat, repeat_op, next)?;
        let describe = self.describe_repeated_navigation_page(page, repeat_op)?;
        out.extend(quote! {
            #name.append_navigation_pages_with_preview(
                || #model,
                |model, __xr_index| {
                    let model = &**model;
                    #describe
                },
                |model, active| #receiver.#field.render_resolved_indices(&**model, active.into_iter().flatten(), None, #factory, #draw),
            );
        });
        Ok(())
    }
}
