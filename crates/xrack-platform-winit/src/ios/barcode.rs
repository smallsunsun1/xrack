use crate::{BarcodeFormat, DecodedBarcode, ios::native_dialog::bounded_photo};
use objc2::{
    class, msg_send, msg_send_id,
    rc::{Allocated, Retained, autoreleasepool},
    runtime::{AnyObject, NSObject},
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString};
use std::path::Path;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {
    static VNBarcodeSymbologyAztec: &'static NSString;
    static VNBarcodeSymbologyCode128: &'static NSString;
    static VNBarcodeSymbologyCode39: &'static NSString;
    static VNBarcodeSymbologyCode93: &'static NSString;
    static VNBarcodeSymbologyDataMatrix: &'static NSString;
    static VNBarcodeSymbologyEAN13: &'static NSString;
    static VNBarcodeSymbologyEAN8: &'static NSString;
    static VNBarcodeSymbologyPDF417: &'static NSString;
    static VNBarcodeSymbologyQR: &'static NSString;
    static VNBarcodeSymbologyUPCE: &'static NSString;
}

pub(crate) fn read(path: &Path) -> Result<Vec<DecodedBarcode>, String> {
    autoreleasepool(|_| {
        let image = bounded_photo(path, 2048)?;
        // SAFETY: Vision owns the request objects on this worker. ImageIO keeps the
        // transformed CGImage live through the synchronous recognition request.
        unsafe {
            let formats = [
                (VNBarcodeSymbologyAztec, BarcodeFormat::Aztec),
                (VNBarcodeSymbologyCode128, BarcodeFormat::Code128),
                (VNBarcodeSymbologyCode39, BarcodeFormat::Code39),
                (VNBarcodeSymbologyCode93, BarcodeFormat::Code93),
                (VNBarcodeSymbologyDataMatrix, BarcodeFormat::DataMatrix),
                (VNBarcodeSymbologyEAN13, BarcodeFormat::Ean13),
                (VNBarcodeSymbologyEAN8, BarcodeFormat::Ean8),
                (VNBarcodeSymbologyPDF417, BarcodeFormat::Pdf417),
                (VNBarcodeSymbologyQR, BarcodeFormat::Qr),
                (VNBarcodeSymbologyUPCE, BarcodeFormat::UpcE),
            ];
            let symbologies = NSArray::from_vec(
                formats
                    .iter()
                    .map(|(symbol, _)| NSString::from_str(&symbol.to_string()))
                    .collect(),
            );
            let request: Retained<AnyObject> = msg_send_id![class!(VNDetectBarcodesRequest), new];
            #[cfg(target_abi = "sim")]
            configure_simulator_request(&request)?;
            let _: () = msg_send![&*request, setSymbologies: &*symbologies];
            let allocated: Allocated<NSObject> = msg_send_id![class!(VNImageRequestHandler), alloc];
            let options = NSDictionary::<NSString, AnyObject>::new();
            let handler: Retained<NSObject> =
                msg_send_id![allocated, initWithCGImage: image.as_ptr(), options: &*options];
            let requests = NSArray::from_vec(vec![request.clone()]);
            let processed: Result<(), Retained<NSError>> =
                msg_send![&*handler, performRequests: &*requests, error: _];
            processed.map_err(|error| error.localizedDescription().to_string())?;
            let results: Option<Retained<NSArray<AnyObject>>> = msg_send_id![&*request, results];
            let Some(results) = results else {
                return Ok(Vec::new());
            };
            Ok(results
                .iter()
                .filter_map(|result| {
                    let symbol: Retained<NSString> = msg_send_id![result, symbology];
                    let format = formats
                        .iter()
                        .find(|(native, _)| symbol.isEqualToString(native))
                        .map(|(_, format)| *format)?;
                    let text: Option<Retained<NSString>> = msg_send_id![result, payloadStringValue];
                    Some(DecodedBarcode {
                        format,
                        text: text?.to_string(),
                    })
                })
                .collect())
        }
    })
}

#[cfg(target_abi = "sim")]
fn configure_simulator_request(request: &AnyObject) -> Result<(), String> {
    use objc2::runtime::Bool;

    // SAFETY: The request is a live Vision barcode request owned by this worker.
    unsafe {
        // The simulator's newer detector revisions rely on an unavailable inference backend.
        let _: () = msg_send![request, setRevision: 2usize];
        let devices: Result<
            Retained<NSDictionary<NSString, NSArray<AnyObject>>>,
            Retained<NSError>,
        > = msg_send_id![request, supportedComputeStageDevicesAndReturnError: _];
        let devices = devices.map_err(|error| error.localizedDescription().to_string())?;
        for stage in devices.keys_vec() {
            if let Some(stages) = devices.objectForKey(stage)
                && let Some(cpu) = stages.iter().find(|device| {
                    let cpu: Bool = msg_send![*device, isKindOfClass: class!(MLCPUComputeDevice)];
                    cpu.as_bool()
                })
            {
                let _: () = msg_send![request, setComputeDevice: cpu, forComputeStage: stage];
            }
        }
    }
    Ok(())
}
