#[cfg(target_os = "android")]
pub(super) mod accessibility;
#[cfg(target_os = "android")]
pub(super) mod application;
#[cfg(target_os = "android")]
pub(super) mod autofill;
#[cfg(test)]
mod back_tests;
#[cfg(target_os = "android")]
pub(super) mod barcode;
#[cfg(target_os = "android")]
pub(super) mod credentials;
#[cfg(target_os = "android")]
pub(super) mod directory;
#[cfg(target_os = "android")]
pub(super) mod document_open;
#[cfg(target_os = "android")]
pub(super) mod downloads;
#[cfg(target_os = "android")]
pub(super) mod emoji;
#[cfg(target_os = "android")]
pub(super) mod file_drag;
#[cfg(target_os = "android")]
pub(super) mod file_drop;
#[cfg(target_os = "android")]
pub(super) mod host;
#[cfg(any(target_os = "android", test))]
pub(super) mod keyboard;
#[cfg(target_os = "android")]
pub(super) mod location;
#[cfg(target_os = "android")]
pub(super) mod motion;
#[cfg(target_os = "android")]
pub(super) mod native_dialog;
#[cfg(target_os = "android")]
pub(super) mod network;
#[cfg(target_os = "android")]
pub(super) mod notifications;
#[cfg(target_os = "android")]
pub(super) mod open_document;
#[cfg(target_os = "android")]
pub(super) mod power;
#[cfg(target_os = "android")]
pub(super) mod speech;
#[cfg(target_os = "android")]
pub(super) mod text;
#[cfg(any(target_os = "android", test))]
pub(super) mod text_traversal;
