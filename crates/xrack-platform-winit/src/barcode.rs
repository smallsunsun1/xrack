//! Decode codes from a selected or captured mobile image.

use std::path::PathBuf;

/// Barcode symbologies shared by the mobile image decoders.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum BarcodeFormat {
    Aztec,
    Code128,
    Code39,
    Code93,
    DataMatrix,
    Ean13,
    Ean8,
    Pdf417,
    Qr,
    UpcE,
}

impl BarcodeFormat {
    /// A stable format name for display or serialization.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Aztec => "aztec",
            Self::Code128 => "code128",
            Self::Code39 => "code39",
            Self::Code93 => "code93",
            Self::DataMatrix => "data-matrix",
            Self::Ean13 => "ean13",
            Self::Ean8 => "ean8",
            Self::Pdf417 => "pdf417",
            Self::Qr => "qr",
            Self::UpcE => "upce",
        }
    }

    pub(crate) fn from_wire(value: &str) -> Option<Self> {
        Some(match value {
            "aztec" => Self::Aztec,
            "code128" => Self::Code128,
            "code39" => Self::Code39,
            "code93" => Self::Code93,
            "data-matrix" => Self::DataMatrix,
            "ean13" => Self::Ean13,
            "ean8" => Self::Ean8,
            "pdf417" => Self::Pdf417,
            "qr" => Self::Qr,
            "upce" => Self::UpcE,
            _ => return None,
        })
    }
}

/// The text and format of a code recognized in the input image.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DecodedBarcode {
    pub format: BarcodeFormat,
    pub text: String,
}

pub(crate) type ScanResult = Result<Option<DecodedBarcode>, String>;

pub(crate) struct ScanRequest {
    pub(crate) reply: tokio::sync::oneshot::Sender<ScanResult>,
}

pub(crate) async fn decode(
    path: PathBuf,
    #[cfg(target_os = "android")] app: android_activity::AndroidApp,
) -> Result<Vec<DecodedBarcode>, String> {
    let (reply, result) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("xrack-barcode-reader".into())
        .spawn(move || {
            if reply.is_closed() {
                return;
            }
            #[cfg(target_os = "android")]
            let decoded = crate::android::barcode::read(&app, &path);
            #[cfg(target_os = "ios")]
            let decoded = crate::ios::barcode::read(&path);
            let _ = reply.send(decoded.map(|mut codes| {
                codes.sort_unstable();
                codes.dedup();
                codes
            }));
        })
        .map_err(|error| error.to_string())?;
    result
        .await
        .map_err(|_| "The barcode reader closed.".to_owned())?
}
