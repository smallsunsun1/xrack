use calendar_ui::CalendarSample;
use xrack_platform_winit::{CalendarEvent, CalendarEventOutcome, Desktop, spawn_local};
use xrack_runtime::Date;

xrack_platform_winit::mobile_main!(setup);

fn draft(all_day: bool) -> Result<CalendarEvent, String> {
    let mut event = if all_day {
        let start = Date::new(2030, 6, 15).ok_or("Invalid sample date.")?;
        let end = start.add_days(1).ok_or("Invalid sample end date.")?;
        CalendarEvent::all_day("XRack field day", start, end)?
    } else {
        CalendarEvent::timed("XRack workshop", 1_907_755_200_000, 1_907_759_700_000)?
    };
    event.location = "Studio 2".into();
    event.notes = "Bring project notes.".into();
    Ok(event)
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let page = CalendarSample::new();
    let weak = page.as_weak();
    let window = desktop.open(page)?;
    let mut page = weak.upgrade().ok_or("The calendar sample window closed.")?;
    page.on_edit_event(move |all_day| {
        let Some(mut page) = weak.upgrade() else {
            return;
        };
        let draft = match draft(all_day) {
            Ok(draft) => draft,
            Err(error) => {
                page.set_status(error);
                return;
            }
        };
        page.set_editing(true);
        let weak = weak.clone();
        let window = window.clone();
        if let Err(error) = spawn_local(async move {
            let result = window.edit_calendar_event(draft).await;
            let Some(mut page) = weak.upgrade() else {
                return;
            };
            page.set_status(match result {
                Ok(CalendarEventOutcome::Opened) => "Calendar editor opened".into(),
                Ok(CalendarEventOutcome::Saved) => "Calendar event saved".into(),
                Ok(CalendarEventOutcome::Canceled) => "Calendar editor canceled".into(),
                Ok(CalendarEventOutcome::Unavailable) => "No compatible calendar app".into(),
                Err(error) => error,
            });
            page.set_editing(false);
        }) {
            page.set_status(error.to_string());
            page.set_editing(false);
        }
    });
    Ok(())
}
