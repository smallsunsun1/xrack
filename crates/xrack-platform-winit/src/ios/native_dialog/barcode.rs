use super::{ModalQueue, present_panel, presenter, until_canceled};
use crate::{
    BarcodeFormat, DecodedBarcode, PermissionStatus,
    barcode::{ScanRequest, ScanResult},
    ios::permissions,
};
use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_ui_kit::UIViewController;
use std::{cell::Cell, sync::Arc};
use tokio::sync::oneshot;
use winit::window::Window;

type Completion = dyn Fn(*const NSString, *const NSString, *const NSString);

unsafe extern "C" {
    fn xrack_ios_barcode_camera_available() -> i32;
    fn xrack_ios_barcode_scanner_create(
        completion: *const Block<Completion>,
    ) -> *mut UIViewController;
}

pub(crate) async fn scan_barcode(mut request: ScanRequest, window: Arc<Window>, queue: ModalQueue) {
    let result = scan(&mut request, &window, queue).await;
    let _ = request.reply.send(result);
}

async fn scan(request: &mut ScanRequest, window: &Window, queue: ModalQueue) -> ScanResult {
    // SAFETY: Runs on the UI thread and only queries AVFoundation device availability.
    if unsafe { xrack_ios_barcode_camera_available() } == 0 {
        return Err("No camera is available for barcode scanning.".into());
    }
    if permissions::request_camera(request.reply.closed(), queue.clone()).await?
        != PermissionStatus::Granted
    {
        return Err("Camera access is unavailable.".into());
    }
    let Some(_permit) = until_canceled(request.reply.closed(), queue.lock_owned()).await else {
        return Ok(None);
    };
    let (_, host) = presenter(window)?;
    let (send, receive) = oneshot::channel();
    let send = Cell::new(Some(send));
    let completion = RcBlock::new(
        move |format: *const NSString, text: *const NSString, error: *const NSString| {
            let Some(send) = send.take() else {
                return;
            };
            // SAFETY: The scanner provides borrowed NSStrings for the duration of this callback.
            let result = unsafe {
                if let Some(error) = error.as_ref() {
                    Err(error.to_string())
                } else if let Some(text) = text.as_ref() {
                    format
                        .as_ref()
                        .and_then(|format| BarcodeFormat::from_wire(&format.to_string()))
                        .map(|format| {
                            Some(DecodedBarcode {
                                format,
                                text: text.to_string(),
                            })
                        })
                        .ok_or_else(|| "iOS returned an unknown barcode format.".into())
                } else {
                    Ok(None)
                }
            };
            let _ = send.send(result);
        },
    );
    // SAFETY: The constructor runs on the UI thread, copies the block, and transfers ownership.
    let scanner = unsafe { Retained::from_raw(xrack_ios_barcode_scanner_create(&*completion)) }
        .ok_or("The barcode scanner could not be created.")?;
    match present_panel(
        &host,
        &scanner,
        until_canceled(request.reply.closed(), receive),
    )
    .await
    {
        Some(result) => result.map_err(|_| "The iOS barcode scanner closed.".to_owned())?,
        None => Ok(None),
    }
}
