use super::*;

impl<'a> Generator<'a> {
    pub(super) fn spin_action(
        &self,
        element: OperationRef<'a>,
        behavior: Behavior,
        is_root: bool,
    ) -> Result<TokenStream, String> {
        let (apply, ty) = if behavior == Behavior::DoubleSpinBox {
            (
                quote!(::xrack_runtime::decimal_spin_value_after),
                Type::Float,
            )
        } else {
            (quote!(::xrack_runtime::spin_value_after), Type::Int)
        };
        let current = self.control_value(element, "value", ty)?;
        let set = self.set_control(element, &quote!(__xr_value))?;
        let edited = self.typed_event(element, "edited", &quote!(__xr_value))?;
        let available = self.control_available(element, is_root)?;
        let settings = self.control_view_settings(
            element,
            &self.visuals,
            xrack_runtime::SPIN_VIEW_PROPERTIES,
        )?;
        Ok(quote!({
            let ::xrack_runtime::ControlAction::Spin(action) = action else { return false; };
            let Some(__xr_value) = #apply(node, action) else { return false; };
            if !::xrack_runtime::spin_view_is_current(
                node, action,
                || #available,
                || ::xrack_runtime::Value::from(#current),
                |name| match name { #(#settings)* _ => ::core::option::Option::None },
            ) {
                return false;
            }
            if !input.is_current() { return false; }
            #set
            #edited
            true
        }))
    }

    pub(super) fn calendar_action(
        &self,
        element: OperationRef<'a>,
        kind: ItemKind,
    ) -> Result<TokenStream, String> {
        let set_date = self.set_control_property(element, "date", &quote!(__xr_date))?;
        let set_month = self.set_control_property(element, "display-month", &quote!(__xr_month))?;
        let date_changed = self.typed_event(element, "changed", &quote!(__xr_date))?;
        let month_changed = self.typed_event(element, "month-changed", &quote!(__xr_month))?;
        let activated = if kind == ItemKind::MonthGrid {
            self.typed_event(element, "activated", &quote!(__xr_activated))?
        } else {
            TokenStream::new()
        };
        let minimum = self.binding_value_or(element, "minimum-date", quote!(fallback))?;
        let maximum = self.binding_value_or(element, "maximum-date", quote!(fallback))?;
        let date = self.control_value(element, "date", Type::Date)?;
        let month = self.control_value(element, "display-month", Type::Date)?;
        let week_start = self.binding_value_or(element, "week-start", quote!(1))?;
        let weekdays = self.disabled_calendar_weekdays(element)?;
        let dates = self.disabled_calendar_dates(element)?;
        let fixed_month = self.binding_value_or(element, "fixed-month", quote!(false))?;
        Ok(quote!({
            use ::xrack_runtime::CalendarUpdate;
            let ::xrack_runtime::ControlAction::Calendar(action) = action else { return false; };
            if !::xrack_runtime::calendar_input_is_current(node, input, |name, fallback| match name {
                "minimum-date" => #minimum,
                "maximum-date" => #maximum,
                "date" => #date,
                "display-month" => #month,
                _ => fallback,
            }, || #week_start, || #weekdays, || #dates, || #fixed_month) || !input.is_current() {
                return false;
            }
            ::xrack_runtime::apply_calendar_action(node, action, |update| match update {
                CalendarUpdate::SetDate(__xr_date) => { #set_date }
                CalendarUpdate::SetMonth(__xr_month) => { #set_month }
                CalendarUpdate::DateChanged(__xr_date) => { #date_changed }
                CalendarUpdate::MonthChanged(__xr_month) => { #month_changed }
                CalendarUpdate::Activated(__xr_activated) => { #activated }
            })
        }))
    }

    pub(super) fn time_picker_arms(
        &self,
        element: OperationRef<'a>,
        path: &[usize],
    ) -> Result<TokenStream, String> {
        let current = self.control_value(element, "time", Type::Time)?;
        let options = self.time_picker_options(element)?;
        let set = self.set_control(element, &quote!(__xr_time))?;
        let changed = self.typed_event(element, "changed", &quote!(__xr_time))?;
        Ok(quote! {
            [#(#path,)* slot] => {
                let Some(__xr_time) = ::xrack_runtime::TimePickerOptions::select_input(
                    node, *slot, action, input, || #options, || #current,
                ) else { return false; };
                #set
                #changed
                true
            },
        })
    }
}
