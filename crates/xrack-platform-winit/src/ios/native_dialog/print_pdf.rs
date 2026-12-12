use super::{ModalQueue, presenter, until_canceled};
use crate::native_dialog::{ExportSnapshot, PrintPdfRequest};
use block2::{Block, RcBlock};
use objc2_foundation::{NSString, NSURL};
use objc2_ui_kit::UIView;
use std::{cell::Cell, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

type Reply = dyn Fn(i32, *const NSString);

unsafe extern "C" {
    fn xrack_ios_print_pdf(
        anchor: &UIView,
        file: &NSURL,
        title: &NSString,
        reply: &Block<Reply>,
    ) -> u64;
    fn xrack_ios_cancel_pdf_print(token: u64);
}

struct PrintPanel(u64);

impl Drop for PrintPanel {
    fn drop(&mut self) {
        // SAFETY: The task and resulting print session are confined to UIKit's main thread.
        unsafe { xrack_ios_cancel_pdf_print(self.0) };
    }
}

pub(crate) async fn print_pdf(
    mut request: PrintPdfRequest,
    window: Arc<Window>,
    queue: ModalQueue,
) {
    let result = present_pdf(&mut request, &window, queue).await;
    let _ = request.reply.send(result);
}

async fn present_pdf(
    request: &mut PrintPdfRequest,
    window: &Window,
    queue: ModalQueue,
) -> Result<bool, String> {
    let Some(snapshot) = until_canceled(
        request.reply.closed(),
        ExportSnapshot::new(&request.path, "document.pdf", None),
    )
    .await
    else {
        return Ok(false);
    };
    let snapshot = snapshot.map_err(|error| format!("Could not prepare the PDF: {error}"))?;
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(false);
    };
    let (_, host) = presenter(window)?;
    let anchor = host.view().ok_or("The print panel has no anchor view.")?;
    let path = snapshot
        .path()
        .to_str()
        .ok_or("The copied PDF path is not valid UTF-8.")?;
    let (send, receive) = oneshot::channel();
    let send = Cell::new(Some(send));
    let completion = RcBlock::new(move |accepted: i32, error: *const NSString| {
        if let Some(send) = send.take() {
            // SAFETY: UIKit retains the error text for the duration of the native callback.
            let error = unsafe { error.as_ref() };
            let _ =
                send.send(error.map_or_else(|| Ok(accepted != 0), |error| Err(error.to_string())));
        }
    });
    // SAFETY: The file URL references the snapshot for the lifetime of the print panel.
    // The native presenter retains the callback and invokes it on the main thread.
    let panel = unsafe {
        let file = NSURL::fileURLWithPath(&NSString::from_str(path));
        PrintPanel(xrack_ios_print_pdf(
            &anchor,
            &file,
            &NSString::from_str(&request.title),
            &completion,
        ))
    };
    let result = until_canceled(request.reply.closed(), receive).await;
    drop(panel);
    match result {
        Some(result) => result.map_err(|_| "The iOS print panel stopped.".to_owned())?,
        None => Ok(false),
    }
}
