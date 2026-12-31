//! Cargo-facing API for XRack applications.
pub mod ui;
pub use xrack_assets as assets;
#[cfg(feature = "interpreter")]
pub use xrack_interpreter as interpreter;
pub use xrack_layout as layout;
#[cfg(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-formats"
))]
pub use xrack_pdf as pdf;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod web;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use xrack_platform_winit as platform;
#[cfg(target_os = "android")]
pub use xrack_platform_winit::{AndroidDirectory, AndroidDocument};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use xrack_platform_winit::{
    AppShortcut, ApplicationState, BarcodeFormat, CalendarEvent, CalendarEventOutcome,
    CapturedPhoto, CapturedVideo, ContactField, DecodedBarcode, DeviceAuthentication,
    DownloadState, DownloadStatus, ForegroundTask, HapticFeedback, LocalNotification,
    LocalNotificationAction, LocationAuthorization, LocationFix, LocationUpdates,
    MobileCredentialStore, MobileDownloads, MobileNotificationSettings, MobilePermission,
    MobileSettingsUpdates, MobileSystemBars, MotionSample, MotionSensor, MotionUpdates,
    NetworkAvailability, NetworkStatus, NetworkWatch, NotificationAuthorization,
    NotificationPreference, OpenedDocuments, PermissionStatus, PermissionUpdates, PhotoSelection,
    PowerStatus, PowerWatch, ReceivedShare, ReminderChannel, ScreenAwakeGuard, ScreenOrientation,
    SelectedContact, ShareInbox, SpeechOptions, SpeechOutcome, SystemBarContent, ThermalState,
    VideoSelection,
};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use xrack_platform_winit::{
    ApplicationStateStore, ApplicationStateWriter, Desktop, DesktopTray, DesktopWindow,
    FrameProfileOptions, GpuMemoryHint, LocalTask, PresentationProfile, SpawnLocalError,
    StateWriteConflict, StateWriteOutcome, TaskCancelled, spawn_local,
};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use xrack_platform_winit::{
    EmbeddedAccessibility, EmbeddedPointer, EmbeddedView, offscreen_view,
};
#[cfg(target_os = "ios")]
pub use xrack_platform_winit::{
    IosDirectory, IosPhotoSelection, IosPhotoThumbnail, IosReceivedShare, IosShareInbox,
};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use xrack_platform_winit::{WebView, WebViewOptions, WebViewStatus};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(not(feature = "interpreter"))]
pub use xrack_platform_winit::{
    run, run_desktop, run_desktop_with_frame_profile, run_with_frame_profile,
};

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(feature = "interpreter")]
pub fn run<C: xrack_runtime::Component + 'static>(component: C) -> Result<(), String> {
    xrack_interpreter::install_external_loader();
    xrack_platform_winit::run(component)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(feature = "interpreter")]
pub fn run_desktop(setup: impl FnOnce(&Desktop) -> Result<(), String>) -> Result<(), String> {
    xrack_interpreter::install_external_loader();
    xrack_platform_winit::run_desktop(setup)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(feature = "interpreter")]
pub fn run_with_frame_profile<C: xrack_runtime::Component + 'static>(
    component: C,
    options: FrameProfileOptions,
) -> Result<(), String> {
    xrack_interpreter::install_external_loader();
    xrack_platform_winit::run_with_frame_profile(component, options)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(feature = "interpreter")]
pub fn run_desktop_with_frame_profile(
    options: FrameProfileOptions,
    setup: impl FnOnce(&Desktop) -> Result<(), String>,
) -> Result<(), String> {
    xrack_interpreter::install_external_loader();
    xrack_platform_winit::run_desktop_with_frame_profile(options, setup)
}

#[cfg(feature = "ecs")]
pub use xrack_ecs as ecs;
#[cfg(feature = "game")]
pub use xrack_game as game;
#[cfg(feature = "game")]
pub mod effects;
#[cfg(all(feature = "game", not(target_family = "wasm")))]
pub mod engine;
#[cfg(feature = "game")]
pub mod game_files;
#[cfg(all(feature = "game", not(target_family = "wasm")))]
pub mod streaming;
#[cfg(feature = "derive")]
pub use xrack_macros::{XRackEnum, XRackItem, XRackMaterial, XRackValue};
pub use xrack_renderer_wgpu as renderer;
pub use xrack_runtime as runtime;
pub use xrack_runtime::*;

#[doc(hidden)]
pub mod __live {
    #[cfg(feature = "live-reload")]
    pub use xrack_interpreter::live::*;
}

/// Enable media sessions on the current thread for a custom host.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(all(feature = "media", not(any(target_os = "android", target_os = "ios"))))]
pub use xrack_platform_winit::install_media;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg(feature = "media")]
pub use xrack_platform_winit::voice;

/// Include the UI generated by `xrack_build::compile` from the application's build script.
#[macro_export]
macro_rules! include_modules {
    () => {
        #[allow(unused_imports)]
        use $crate::__live as __xrack_live;
        #[allow(unused_imports)]
        use $crate::assets as __xrack_assets;
        #[doc(hidden)]
        use $crate::runtime as __xrack_runtime;
        include!(concat!(env!("OUT_DIR"), "/xrack_ui.rs"));
    };
    ($group:literal) => {
        #[doc(hidden)]
        use $crate::runtime as __xrack_runtime;
        include!(concat!(env!("OUT_DIR"), "/xrack_group_", $group, ".rs"));
    };
}

/// Register the direct Cargo dependencies that exported native controls.
/// Retain the returned guards on the UI thread for the lifetime of the app.
#[macro_export]
macro_rules! register_packages {
    () => {
        include!(concat!(env!("OUT_DIR"), "/xrack_packages.rs"))
    };
}

/// Include typed Rust accessors generated by xrack_build::item_api.
#[macro_export]
macro_rules! include_item_api {
    () => {
        #[doc(hidden)]
        use $crate::runtime as __xrack_runtime;
        include!(env!("XRACK_ITEM_API"));
    };
}

/// Include the SDK module selected by xrack_build::widgets in build.rs.
/// Place it in its own module to keep SDK names separate from app types.
#[macro_export]
macro_rules! include_widgets {
    () => {
        include!(concat!(env!("OUT_DIR"), "/xrack_widgets.rs"));
    };
}

/// Include a complete AOT UI and its wasm-bindgen API from `xrack_build::compile_web`.
#[macro_export]
macro_rules! include_web_modules {
    () => {
        $crate::include_modules!();
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        include!(concat!(env!("OUT_DIR"), "/xrack_web.rs"));
    };
    ($group:literal) => {
        $crate::include_modules!($group);
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        include!(concat!(env!("OUT_DIR"), "/xrack_web_", $group, ".rs"));
    };
}
