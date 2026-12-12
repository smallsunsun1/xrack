use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::native_dialog::{ExportSnapshot, PreviewFileRequest};
use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2_foundation::{NSString, NSURL};
use objc2_ui_kit::UIViewController;
use std::{cell::Cell, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

unsafe extern "C" {
    fn xrack_ios_document_preview_create(
        file: &NSURL,
        dismissed: &Block<dyn Fn()>,
    ) -> *mut UIViewController;
}

pub(crate) async fn preview_file(
    mut request: PreviewFileRequest,
    window: Arc<Window>,
    queue: ModalQueue,
) {
    let result = open(&mut request, &window, queue).await;
    let _ = request.reply.send(result);
}

async fn open(
    request: &mut PreviewFileRequest,
    window: &Window,
    queue: ModalQueue,
) -> Result<bool, String> {
    let name = request
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("The document must have a file name.")?;
    let Some(snapshot) = until_canceled(
        request.reply.closed(),
        ExportSnapshot::new(&request.path, name, None),
    )
    .await
    else {
        return Ok(false);
    };
    let snapshot = snapshot?;
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(false);
    };
    let (_, host) = presenter(window)?;
    let path = snapshot
        .path()
        .to_str()
        .ok_or("The copied document path is not valid UTF-8.")?;
    let (send, receive) = oneshot::channel();
    let send = Cell::new(Some(send));
    let dismissed = RcBlock::new(move || {
        if let Some(send) = send.take() {
            let _ = send.send(());
        }
    });
    // SAFETY: The URL refers to the retained snapshot. Quick Look uses the
    // copied block on the main thread and transfers ownership of the controller.
    let controller = unsafe {
        let file = NSURL::fileURLWithPath(&NSString::from_str(path));
        Retained::from_raw(xrack_ios_document_preview_create(&file, &dismissed))
    };
    let Some(controller) = controller else {
        return Ok(false);
    };
    let result = present_panel(
        &host,
        &controller,
        until_canceled(request.reply.closed(), receive),
    )
    .await;
    match result {
        Some(result) => result
            .map(|()| true)
            .map_err(|_| "The preview controller closed.".into()),
        None => Ok(false),
    }
}
