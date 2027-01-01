use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn input_selectors(
        &self,
        projection: &TableProjection<'_, 'a>,
    ) -> Result<TokenStream, String> {
        let mut selectors = TokenStream::new();
        for (&owner, &selector) in projection.selectors.borrow().iter() {
            let name = state_selector_name(owner);
            let cache = format_ident!("{name}_cache");
            let value = self.state_choice(selector, |condition| {
                self.expr_in(condition, projection.expression)
            })?;
            selectors.extend(quote! {
                let #cache = ::std::cell::OnceCell::new();
                let #name = || *#cache.get_or_init(|| #value);
            });
        }
        Ok(selectors)
    }

    pub(super) fn control_value(
        &self,
        element: OperationRef<'a>,
        name: &str,
        ty: Type,
    ) -> Result<TokenStream, String> {
        self.control_value_in(element, name, ty, &self.visuals)
    }

    pub(super) fn control_value_in(
        &self,
        element: OperationRef<'a>,
        name: &str,
        ty: Type,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        let expr = |op| {
            if scope.row_index.is_some() {
                self.visual_expr(op, scope)
            } else {
                self.expr(op)
            }
        };
        if let Some(link) = control_link(element, name) {
            return expr(self.operand(link, 0)?);
        }
        if name == "text" && control_link(element, "styled-content").is_some() {
            let document =
                self.control_value_in(element, "styled-content", Type::StyledText, scope)?;
            return Ok(quote!((#document).text().to_owned()));
        }
        let binding = |property| {
            element
                .children_of(OperationKind::Bind)
                .find(|binding| binding.attr("name") == Ok(property))
        };
        let initial = if let Some(binding) = binding(name) {
            if binding.attribute("initial") == Some("true") {
                self.visual_value(binding, scope)?
            } else {
                expr(self.operand(binding, 0)?)?
            }
        } else {
            let kind = element.require_item_kind()?;
            let default = control_default(kind, name, &ty)
                .ok_or_else(|| format!("unsupported control default {kind}.{name}"))?;
            let fallback = |value| match value {
                ControlLiteral::TypeDefault => Ok(quote!(::core::default::Default::default())),
                ControlLiteral::Literal(value) => literal(value, ty.clone()),
            };
            match default {
                ControlDefault::Value(value) => fallback(value)?,
                ControlDefault::Binding(property, value) => match binding(property) {
                    Some(binding) => self.visual_value(binding, scope)?,
                    None => fallback(value)?,
                },
                ControlDefault::Control(property) => {
                    self.control_value_in(element, property, ty, scope)?
                }
            }
        };
        let key = element_key(element)?;
        let field = control_field(key, name);
        let storage = if scope.row_checks.contains_key(key) {
            scope.receiver()
        } else {
            quote!(self.__state)
        };
        Ok(quote!(#storage.#field.get(|| #initial)))
    }

    pub(super) fn set_control(
        &self,
        element: OperationRef<'a>,
        value: &TokenStream,
    ) -> Result<TokenStream, String> {
        let (property, _) = controlled_property(element).ok_or("missing controlled property")?;
        self.set_control_property(element, property, value)
    }

    pub(super) fn set_control_property(
        &self,
        element: OperationRef<'a>,
        property: &str,
        value: &TokenStream,
    ) -> Result<TokenStream, String> {
        if let Some(link) = control_link(element, property) {
            let read = self.operand(link, 0)?;
            if read.kind() == OperationKind::CheckGroupRead {
                let set = check_group_method(owner(read), "set");
                Ok(quote!(self.#set(#value);))
            } else {
                Ok(self.assign_property(owner(read), read.attr("value")?, value))
            }
        } else if has_read_only_binding(element, property) {
            Ok(quote!(let _ = #value;))
        } else {
            let field = control_field(element_key(element)?, property);
            let ty = if viewport_bindings(element).any(|name| name == property) {
                Some(Type::Length)
            } else {
                controlled_properties(element)
                    .find_map(|(name, ty)| (name == property).then_some(ty))
            };
            Ok(write_cached_property(&field, value, ty.as_ref()))
        }
    }

    pub(super) fn scroll_bar_step(
        &self,
        bar: OperationRef<'a>,
        direction: xrack_runtime::ScrollBarStep,
    ) -> Result<TokenStream, String> {
        let direction = format_ident!("{direction:?}");
        if let Some(target) = bar.children_of(OperationKind::ScrollTarget).next() {
            let viewport = viewport_handle(target.attr("target")?);
            let axis = self.binding_value_or(
                bar,
                "orientation",
                quote!(::xrack_runtime::Orientation::Vertical),
            )?;
            let step = bar
                .children_of(OperationKind::Bind)
                .find(|binding| binding.property_id() == Some(Prop::STEP_SIZE))
                .map(|binding| self.visual_value(binding, &self.visuals))
                .transpose()?
                .map_or_else(
                    || quote!(::core::option::Option::None),
                    |step| quote!(::core::option::Option::Some(#step)),
                );
            return Ok(quote! {
                self.__state.#viewport.request(::xrack_runtime::ScrollAction::StepBar {
                    axis: #axis, step_size: #step, direction: ::xrack_runtime::ScrollBarStep::#direction,
                });
            });
        }
        let position = self.control_value(bar, "position", Type::Float)?;
        let size = self.binding_value_or(
            bar,
            "size",
            quote!(::xrack_runtime::ScrollBarRange::DEFAULT_SIZE),
        )?;
        let step = self.binding_value_or(
            bar,
            "step-size",
            quote!(::xrack_runtime::ScrollBarRange::DEFAULT_STEP),
        )?;
        let write = self.set_control_property(bar, "position", &quote!(__xr_value))?;
        Ok(quote! {
            if let ::core::option::Option::Some(__xr_value) =
                ::xrack_runtime::ScrollBarRange::new(#position, #size, #step)
                    .apply(::xrack_runtime::ScrollBarStep::#direction.action())
            {
                #write
            }
        })
    }

    pub(super) fn binding_value_or(
        &self,
        element: OperationRef<'a>,
        name: &str,
        fallback: TokenStream,
    ) -> Result<TokenStream, String> {
        Ok(element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.attr("name") == Ok(name))
            .map(|binding| self.visual_value(binding, &self.visuals))
            .transpose()?
            .unwrap_or(fallback))
    }

    pub(super) fn time_picker_options(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let use_24_hours = self.binding_value_or(element, "use-24-hour-format", quote!(true))?;
        let show_seconds = self.binding_value_or(element, "show-seconds", quote!(false))?;
        let minimum =
            self.binding_value_or(element, "minimum-time", quote!(::xrack_runtime::Time::MIN))?;
        let maximum =
            self.binding_value_or(element, "maximum-time", quote!(::xrack_runtime::Time::MAX))?;
        Ok(
            quote!(::xrack_runtime::TimePickerOptions::new(#use_24_hours, #show_seconds).with_bounds(#minimum, #maximum)),
        )
    }

    pub(super) fn disabled_calendar_weekdays(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::DISABLED_WEEKDAYS))
            .map(|binding| {
                let model = self.visual_value(binding, &self.visuals)?;
                Ok(quote!(::xrack_runtime::calendar_weekday_mask(&#model)))
            })
            .unwrap_or_else(|| Ok(quote!(0_u8)))
    }

    pub(super) fn disabled_calendar_dates(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        element
            .children_of(OperationKind::Bind)
            .find(|binding| binding.property_id() == Some(Prop::DISABLED_DATES))
            .map(|binding| {
                let model = self.visual_value(binding, &self.visuals)?;
                Ok(quote!((#model).into_snapshot()))
            })
            .unwrap_or_else(|| Ok(quote!(::std::vec::Vec::new())))
    }

    pub(super) fn date_picker_bounds(
        &self,
        element: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let minimum =
            self.binding_value_or(element, "minimum-date", quote!(::xrack_runtime::Date::MIN))?;
        let maximum =
            self.binding_value_or(element, "maximum-date", quote!(::xrack_runtime::Date::MAX))?;
        let weekdays = self.disabled_calendar_weekdays(element)?;
        let dates = self.disabled_calendar_dates(element)?;
        Ok(
            quote!(::xrack_runtime::DateBounds::new(#minimum, #maximum).with_disabled_weekdays(#weekdays).with_disabled_dates(#dates)),
        )
    }
}
