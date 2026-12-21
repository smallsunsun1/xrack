use xrack_runtime::Date;

/// Fields for a new event that the user can edit in the system calendar.
#[derive(Clone, Debug)]
pub struct CalendarEvent {
    pub title: String,
    pub location: String,
    pub notes: String,
    timing: Timing,
}

#[derive(Clone, Debug)]
enum Timing {
    Timed { start: i64, end: i64 },
    AllDay { start: Date, end_exclusive: Date },
}

impl CalendarEvent {
    /// Create a timed event from Unix timestamps in milliseconds.
    pub fn timed(title: impl Into<String>, start: i64, end: i64) -> Result<Self, String> {
        if end <= start {
            return Err("The calendar event must end after it begins.".into());
        }
        Self::new(title.into(), Timing::Timed { start, end })
    }

    /// Create an all-day event from Gregorian dates. The end date is excluded.
    pub fn all_day(
        title: impl Into<String>,
        start: Date,
        end_exclusive: Date,
    ) -> Result<Self, String> {
        if !start.valid() || !end_exclusive.valid() || end_exclusive <= start {
            return Err(
                "An all-day event requires valid dates and an exclusive end after its start."
                    .into(),
            );
        }
        Self::new(
            title.into(),
            Timing::AllDay {
                start,
                end_exclusive,
            },
        )
    }

    fn new(title: String, timing: Timing) -> Result<Self, String> {
        let event = Self {
            title,
            location: String::new(),
            notes: String::new(),
            timing,
        };
        event.validate_title()?;
        Ok(event)
    }

    pub(crate) fn validate_title(&self) -> Result<(), String> {
        if self.title.trim().is_empty() {
            return Err("The calendar event needs a title.".into());
        }
        Ok(())
    }

    /// Use instants for timed events and YYYYMMDD for floating calendar days.
    pub(crate) fn native_timing(&self) -> (i64, i64, bool) {
        match self.timing {
            Timing::Timed { start, end } => (start, end, false),
            Timing::AllDay {
                start,
                end_exclusive,
            } => {
                let encode = |date: Date| date.year * 10000 + date.month * 100 + date.day;
                (encode(start), encode(end_exclusive), true)
            }
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarEventOutcome {
    /// Android accepted the request to open a calendar app.
    Opened,
    /// The iOS event editor reported a save.
    Saved,
    /// The iOS event editor canceled the draft.
    Canceled,
    /// The device has no compatible calendar editor.
    Unavailable,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) struct Request {
    pub draft: CalendarEvent,
    pub reply: tokio::sync::oneshot::Sender<Result<CalendarEventOutcome, String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_event_timing_preserves_instants_and_civil_days() {
        let timed = CalendarEvent::timed("Visit", -3_600_000, 0).expect("valid timed draft");
        assert!(timed.location.is_empty() && timed.notes.is_empty());
        assert_eq!(timed.native_timing(), (-3_600_000, 0, false));
        assert!(CalendarEvent::timed("Visit", 1, 1).is_err());
        assert!(CalendarEvent::timed("  ", 0, 1).is_err());

        let start = Date::new(2028, 2, 29).expect("leap day");
        let end = Date::new(2028, 3, 1).expect("next day");
        let event = CalendarEvent::all_day("Workshop", start, end).expect("valid all-day draft");
        assert_eq!(event.native_timing(), (20280229, 20280301, true));
        assert!(CalendarEvent::all_day("Workshop", end, start).is_err());
        assert!(
            CalendarEvent::all_day(
                "Workshop",
                Date {
                    year: 2027,
                    ..start
                },
                end
            )
            .is_err()
        );
    }
}
