use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::{CalendarEventOutcome, calendar_event::Request};
use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_ui_kit::UIViewController;
use std::{cell::Cell, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

unsafe extern "C" {
    fn xrack_ios_calendar_editor_create(
        title: &NSString,
        location: &NSString,
        notes: &NSString,
        start: i64,
        end: i64,
        all_day: i32,
        reply: &Block<dyn Fn(i32)>,
    ) -> *mut UIViewController;
}

pub(crate) async fn edit_calendar_event(
    mut request: Request,
    window: Arc<Window>,
    queue: ModalQueue,
) {
    let result = open(&mut request, &window, queue).await;
    let _ = request.reply.send(result);
}

async fn open(
    request: &mut Request,
    window: &Window,
    queue: ModalQueue,
) -> Result<CalendarEventOutcome, String> {
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(CalendarEventOutcome::Canceled);
    };
    let (_, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let send = Cell::new(Some(send));
    let finished = RcBlock::new(move |saved| {
        if let Some(send) = send.take() {
            let outcome = if saved == 0 {
                CalendarEventOutcome::Canceled
            } else {
                CalendarEventOutcome::Saved
            };
            let _ = send.send(outcome);
        }
    });
    let (start, end, all_day) = request.draft.native_timing();
    // SAFETY: The constructor runs on the UIKit thread, retains its draft and
    // callback, and transfers ownership of the controller to the caller.
    let editor = unsafe {
        Retained::from_raw(xrack_ios_calendar_editor_create(
            &NSString::from_str(&request.draft.title),
            &NSString::from_str(&request.draft.location),
            &NSString::from_str(&request.draft.notes),
            start,
            end,
            i32::from(all_day),
            &finished,
        ))
    }
    .ok_or("The event dates could not be represented by the system calendar.")?;
    match present_panel(
        &host,
        &editor,
        until_canceled(request.reply.closed(), receive),
    )
    .await
    {
        Some(result) => result.map_err(|_| "The calendar editor closed.".into()),
        None => Ok(CalendarEventOutcome::Canceled),
    }
}
