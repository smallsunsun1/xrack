use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::calendar_selection::Request;
use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2_ui_kit::UIViewController;
use std::{cell::Cell, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

unsafe extern "C" {
    fn xrack_ios_date_time_picker_create(
        mode: i32,
        initial: i32,
        minimum: i32,
        maximum: i32,
        completion: *const Block<dyn Fn(i32)>,
    ) -> *mut UIViewController;
}

pub(crate) async fn select_date_time(mut request: Request, window: Arc<Window>, queue: ModalQueue) {
    let result = pick(&mut request, &window, queue).await;
    let _ = request.reply.send(result);
}

async fn pick(
    request: &mut Request,
    window: &Window,
    queue: ModalQueue,
) -> Result<Option<i32>, String> {
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(None);
    };
    let (_, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let send = Cell::new(Some(send));
    let completion = RcBlock::new(move |selected: i32| {
        if let Some(reply) = send.take() {
            let _ = reply.send((selected >= 0).then_some(selected));
        }
    });
    let picker = request.picker;
    // SAFETY: The constructor is called on the main thread, copies the block, and transfers ownership.
    let controller = unsafe {
        Retained::from_raw(xrack_ios_date_time_picker_create(
            picker.mode,
            picker.initial,
            picker.minimum,
            picker.maximum,
            &*completion,
        ))
    }
    .ok_or("The system calendar could not represent the picker values.")?;
    match present_panel(
        &host,
        &controller,
        until_canceled(request.reply.closed(), receive),
    )
    .await
    {
        Some(result) => result.map_err(|_| "The iOS date and time picker closed.".into()),
        None => Ok(None),
    }
}
