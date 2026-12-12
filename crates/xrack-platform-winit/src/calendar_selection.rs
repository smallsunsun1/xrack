use std::ops::RangeInclusive;
use xrack_runtime::{Date, Time};

#[derive(Clone, Copy)]
pub(crate) struct Picker {
    pub(crate) mode: i32,
    pub(crate) initial: i32,
    pub(crate) minimum: i32,
    pub(crate) maximum: i32,
}

impl Picker {
    pub(crate) fn date(initial: Date, range: RangeInclusive<Date>) -> Result<Self, String> {
        let date = |date: Date| {
            date.valid()
                .then(|| (date.year * 10_000 + date.month * 100 + date.day) as i32)
                .ok_or_else(|| "Provide a valid Gregorian date.".to_owned())
        };
        Self::new(
            0,
            date(initial)?,
            date(*range.start())?,
            date(*range.end())?,
        )
    }

    pub(crate) fn time(initial: Time, range: RangeInclusive<Time>) -> Result<Self, String> {
        let time = |time: Time| {
            (time.normalized() == time)
                .then(|| (time.hour * 3600 + time.minute * 60 + time.second) as i32)
                .ok_or_else(|| "Provide a valid time of day.".to_owned())
        };
        Self::new(
            1,
            time(initial)?,
            time(*range.start())?,
            time(*range.end())?,
        )
    }

    fn new(mode: i32, initial: i32, minimum: i32, maximum: i32) -> Result<Self, String> {
        if !(minimum..=maximum).contains(&initial) {
            return Err("The initial value must be within the picker range.".into());
        }
        Ok(Self {
            mode,
            initial,
            minimum,
            maximum,
        })
    }

    pub(crate) fn selected_date(self, value: i32) -> Result<Date, String> {
        let value = i64::from(self.validate_selection(value)?);
        Date::new(value / 10_000, value / 100 % 100, value % 100)
            .ok_or_else(|| "The system picker returned an invalid date.".into())
    }

    pub(crate) fn selected_time(self, value: i32) -> Result<Time, String> {
        let value = i64::from(self.validate_selection(value)?);
        Time::new(value / 3600, value / 60 % 60, value % 60)
            .ok_or_else(|| "The system picker returned an invalid time.".into())
    }

    fn validate_selection(self, value: i32) -> Result<i32, String> {
        if !(self.minimum..=self.maximum).contains(&value)
            || (self.mode == 1 && value % 60 != self.initial % 60)
        {
            return Err("The system picker returned a value outside its options.".into());
        }
        Ok(value)
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) struct Request {
    pub(crate) picker: Picker,
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<Option<i32>, String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_date_uses_gregorian_fields_and_checks_returned_bounds() {
        let leap_day = Date::new(2028, 2, 29).unwrap();
        let start = Date::new(2028, 2, 1).unwrap();
        let end = Date::new(2028, 3, 31).unwrap();
        let picker = Picker::date(leap_day, start..=end).unwrap();
        assert_eq!(picker.initial, 20280229);
        assert_eq!(picker.selected_date(20280229), Ok(leap_day));
        assert!(picker.selected_date(20280230).is_err());
        assert!(picker.selected_date(20280401).is_err());
        assert!(Picker::date(leap_day, end..=start).is_err());
    }

    #[test]
    fn native_time_retains_seconds_and_checks_returned_bounds() {
        let initial = Time::new(14, 37, 28).unwrap();
        let minimum = Time::new(14, 0, 45).unwrap();
        let maximum = Time::new(15, 0, 10).unwrap();
        let picker = Picker::time(initial, minimum..=maximum).unwrap();
        assert_eq!(picker.initial, 14 * 3600 + 37 * 60 + 28);
        assert_eq!(
            picker.selected_time(14 * 3600 + 38 * 60 + 28),
            Ok(Time::new(14, 38, 28).unwrap())
        );
        assert!(picker.selected_time(14 * 3600 + 28).is_err());
        assert!(picker.selected_time(15 * 3600 + 28).is_err());
        assert!(picker.selected_time(14 * 3600 + 38 * 60).is_err());
    }
}
