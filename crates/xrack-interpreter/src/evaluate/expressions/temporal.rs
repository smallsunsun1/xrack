use super::*;

impl Instance {
    pub(super) fn eval_date_parse_iso(
        &self,
        text: &Expr,
        fallback: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let Value::String(text) = self.evaluate(text, args)? else {
            return Err(evaluation("date parsing requires a string"));
        };
        xrack_runtime::Date::parse_iso(&text).map_or_else(
            || self.evaluate(fallback, args),
            |date| Ok(Value::Date(date)),
        )
    }

    pub(super) fn eval_date_is_selectable(&self, inputs: &[Expr], args: &[Value]) -> Result<Value> {
        let inputs = self
            .arguments(inputs, args)?
            .into_iter()
            .map(model_value)
            .collect::<Vec<_>>();
        let [
            Value::Date(date),
            Value::Date(minimum),
            Value::Date(maximum),
            Value::IntModel(weekdays),
            Value::DateModel(dates),
        ] = inputs.as_slice()
        else {
            return Err(evaluation(
                "date constraints require dates and weekday and date models",
            ));
        };
        Ok(Value::Bool(
            date.is_selectable(*minimum, *maximum, weekdays, dates),
        ))
    }

    pub(super) fn eval_date_shift(
        &self,
        date: &Expr,
        offset: &Expr,
        fallback: &Expr,
        days: bool,
        args: &[Value],
    ) -> Result<Value> {
        let date = self.date_argument(date, args)?;
        let offset = self.int_argument(offset, args)?;
        let shifted = if days {
            date.add_days(offset)
        } else {
            date.add_months_clamped(offset)
        };
        match shifted {
            Some(date) => Ok(Value::Date(date)),
            None => self.evaluate(fallback, args),
        }
    }

    pub(super) fn eval_time_parse_iso(
        &self,
        text: &Expr,
        fallback: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let Value::String(text) = self.evaluate(text, args)? else {
            return Err(evaluation("time parsing requires a string"));
        };
        xrack_runtime::Time::parse_iso(&text).map_or_else(
            || self.evaluate(fallback, args),
            |time| Ok(Value::Time(time)),
        )
    }

    pub(super) fn eval_time_format_iso(
        &self,
        time: &Expr,
        show_seconds: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let (Value::Time(time), Value::Bool(show_seconds)) = (
            self.evaluate(time, args)?,
            self.evaluate(show_seconds, args)?,
        ) else {
            return Err(evaluation("time formatting requires a Time and a boolean"));
        };
        Ok(Value::String(time.format_iso(show_seconds)))
    }

    pub(super) fn eval_time_in_range(
        &self,
        time: &Expr,
        minimum: &Expr,
        maximum: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let (Value::Time(time), Value::Time(minimum), Value::Time(maximum)) = (
            self.evaluate(time, args)?,
            self.evaluate(minimum, args)?,
            self.evaluate(maximum, args)?,
        ) else {
            return Err(evaluation("time bounds require Time values"));
        };
        Ok(Value::Bool(time.in_range(minimum, maximum)))
    }

    pub(super) fn eval_make_time(
        &self,
        hour: &Expr,
        minute: &Expr,
        second: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        Ok(Value::Time(
            xrack_runtime::Time {
                hour: self.int_argument(hour, args)?,
                minute: self.int_argument(minute, args)?,
                second: self.int_argument(second, args)?,
            }
            .normalized(),
        ))
    }
}
