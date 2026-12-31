//! Native desktop host. The event loop sleeps until input, resize, or OS redraw.

mod accessibility;
mod accessibility_text;
#[cfg(any(target_os = "android", test))]
mod android;
mod application;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod barcode;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod calendar_event;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod calendar_selection;
mod clipboard;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod contact_selection;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod credentials;
mod desktop;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod device_authentication;
#[cfg(target_os = "macos")]
mod file_drop;
#[cfg(test)]
mod frame;
mod frame_profiler;
mod game_pacing;
pub mod host;
#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
mod window_pipeline;
#[cfg(target_os = "windows")]
mod window_warmup;
pub use game_pacing::GameWindowOptions;
#[cfg(target_os = "windows")]
pub use window_warmup::WindowWarmup;
pub use xrack_renderer_wgpu::{GpuMemoryHint, RenderQuality};
#[cfg(any(target_os = "android", target_os = "ios"))]
mod haptics;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(any(target_os = "linux", test))]
mod linux_gamepad;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod local_notification;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod location;
#[cfg(target_os = "macos")]
mod macos_appearance;
#[cfg(target_os = "macos")]
mod macos_gamepad;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod share_inbox;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod speech;
#[cfg(any(target_os = "windows", test))]
mod windows_gamepad;
#[cfg(target_os = "ios")]
use ios::file_drop;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod file_drag;
use xrack_runtime::ItemKind;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod app_shortcuts;
mod application_state_store;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod downloads;
mod keyboard;
mod local_task;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod media_selection;
#[cfg(target_os = "macos")]
mod metal_presentation;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod mobile_accessibility;
mod mobile_entry;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod mobile_frame_rate;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use mobile_frame_rate::monitor::SubmissionPacing;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod mobile_navigation;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile_orientation;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile_system_bars;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile_view;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod motion;
mod native_dialog;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod network;
#[cfg(any(target_os = "ios", test))]
mod notification_delivery;
pub mod oauth;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod open_documents;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod permission;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod photo_capture;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod photo_library;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod power;
mod queue;
mod scale_rotate;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod screen_awake;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod session_state;
mod system_tray;
#[cfg(target_os = "linux")]
mod system_tray_linux;
#[cfg(target_os = "macos")]
mod system_tray_macos;
#[cfg(target_os = "windows")]
mod system_tray_windows;
#[cfg(test)]
mod tests;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod text_indices;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod video_capture;
mod web_view;
#[cfg(any(not(target_os = "android"), test))]
mod window_chrome;
mod window_owner;
mod window_presentation;

use accessibility::{Projection, Route};
use accesskit::{Action as AccessibleAction, ActionData, ActionRequest, TreeId};
#[cfg(target_os = "android")]
pub use android::accessibility::embedded_action_request as android_embedded_action_request;
#[cfg(target_os = "android")]
#[doc(hidden)]
pub use android::autofill::fields_to_java as android_autofill_fields;
#[cfg(target_os = "android")]
pub use android::directory::{AndroidDirectory, AndroidDocument};
#[cfg(target_os = "android")]
use android::host::{ActiveEventLoop, AndroidEvent, DeviceId, Touch, Window};
#[cfg(target_os = "android")]
pub use android::open_document::MobileDocument;
#[cfg(target_os = "android")]
#[doc(hidden)]
pub use android::text::sampled_font_scale as android_sampled_font_scale;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use app_shortcuts::AppShortcut;
pub use application_state_store::{
    ApplicationStateStore, ApplicationStateWriter, StateWriteConflict, StateWriteOutcome,
};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use barcode::{BarcodeFormat, DecodedBarcode};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use calendar_event::{CalendarEvent, CalendarEventOutcome};
use clipboard::{ClipboardPort, ClipboardValue, Reply as ClipboardReply};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use contact_selection::{ContactField, SelectedContact};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use credentials::MobileCredentialStore;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use desktop::ScreenAwakeGuard;
pub use desktop::{
    Desktop, DesktopTray, DesktopWindow, run_desktop, run_desktop_with_frame_profile,
};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use device_authentication::DeviceAuthentication;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use downloads::{DownloadState, DownloadStatus, MobileDownloads};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use file_drag::{FileDrag, FileDragOptions, FileDragStatus};
pub use frame_profiler::{FrameProfileOptions, PresentationProfile};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use haptics::HapticFeedback;
#[cfg(target_os = "ios")]
pub use haptics::embedded_ios_haptic_feedback;
#[cfg(target_os = "ios")]
#[doc(hidden)]
pub use ios::file_drag::NativeFileDrag as EmbeddedIosFileDrag;
#[cfg(target_os = "ios")]
#[doc(hidden)]
pub use ios::screen_privacy::IosScreenPrivacy;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use local_notification::{
    LocalNotification, LocalNotificationAction, MobileNotificationSettings,
    NotificationAuthorization, NotificationPreference, ReminderChannel,
};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use location::{LocationAuthorization, LocationFix, LocationUpdates};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use media_selection::{PhotoSelection, VideoSelection};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use mobile_orientation::ScreenOrientation;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use mobile_system_bars::{MobileSystemBars, SystemBarContent};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use mobile_view::{MobileEmbeddedView, MobileSurfaceTarget};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use motion::{MotionSample, MotionSensor, MotionUpdates};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use network::{NetworkAvailability, NetworkStatus, NetworkWatch};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use open_documents::OpenedDocuments;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use permission::{
    MobilePermission, MobileSettingsUpdates, PermissionStatus, PermissionUpdates,
};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use photo_capture::CapturedPhoto;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use power::{PowerStatus, PowerWatch, ThermalState};
#[cfg(target_os = "ios")]
pub use share_inbox::{ReceivedShare as IosReceivedShare, ShareInbox as IosShareInbox};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use share_inbox::{ReceivedShare, ShareInbox};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use speech::{SpeechOptions, SpeechOutcome};
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use video_capture::CapturedVideo;
#[cfg(target_os = "ios")]
pub use web_view::EmbeddedAppleWebView;
pub use web_view::{WebView, WebViewOptions, WebViewStatus};
#[cfg(target_os = "android")]
pub use web_view::{android_web_message_script, android_web_origin};
#[doc(hidden)]
pub use xrack_layout::FontScale as EmbeddedFontScale;
pub use xrack_layout::Point as EmbeddedPoint;
pub use xrack_layout::Rect as EmbeddedRect;
pub use xrack_renderer_wgpu::GameGpuBudget;
#[cfg(any(target_os = "android", target_os = "ios"))]
#[doc(hidden)]
pub use xrack_renderer_wgpu::measure_embedded_frame;
pub use xrack_renderer_wgpu::{
    EmbeddedAccessAction, EmbeddedAppearance, EmbeddedEditor, EmbeddedEditorAction,
    EmbeddedKeyboard, EmbeddedPointer, EmbeddedPresent, EmbeddedTextCommand, EmbeddedTextEdit,
    EmbeddedTextMenu, EmbeddedTouchPhase, EmbeddedView, measure_embedded_component,
};
pub use xrack_runtime::ApplicationState;

/// Create a readback-capable view without creating a native window or event loop.
pub fn offscreen_view(
    component: impl xrack_runtime::Component + 'static,
    pixels: [u32; 2],
    scale: f32,
) -> Result<EmbeddedView, String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let renderer = pollster::block_on(xrack_renderer_wgpu::Renderer::new(instance, None))?;
    EmbeddedView::new(component, renderer, pixels, scale)
}

/// Projects an embedded view into AccessKit updates for the host's own adapter.
#[derive(Default)]
pub struct EmbeddedAccessibility(accessibility::Projection);

impl EmbeddedAccessibility {
    pub fn update(&mut self, view: &EmbeddedView) -> Option<accesskit::TreeUpdate> {
        let (frame, input, renderer) = view.frame_context()?;
        self.0.update(
            frame.scene(),
            frame.layout(),
            input,
            view.scale().into(),
            Some(&renderer.text),
        )
    }

    pub fn reset(&mut self) {
        self.0.clear();
    }
}
use desktop::{DesktopGraphics, HostedWindow, WindowEvents};
#[cfg(test)]
use frame::FrameCache;
#[cfg(target_os = "ios")]
#[doc(hidden)]
pub use ios::application::preferred_locales as ios_preferred_locales;
#[cfg(target_os = "ios")]
pub use ios::directory::IosDirectory;
#[cfg(target_os = "ios")]
#[doc(hidden)]
pub use ios::document_open::copy_native as copy_ios_opened_documents;
#[cfg(target_os = "ios")]
pub use ios::open_document::MobileDocument;
use keyboard::KeyEvent;
use local_task::LocalExecutor;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use local_task::active::ForegroundTask;
pub use local_task::{LocalTask, SpawnLocalError, TaskCancelled, spawn_local};
#[cfg(target_os = "ios")]
pub use media_selection::PhotoSelection as IosPhotoSelection;
#[cfg(target_os = "ios")]
pub use native_dialog::IosPhotoThumbnail;
#[cfg(not(target_os = "android"))]
use std::cell::Cell;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
#[cfg(not(target_os = "android"))]
use window_chrome::WindowChrome;
#[cfg(any(not(target_os = "android"), test))]
use window_chrome::resize_direction;
use window_owner::WindowOwner;
use window_presentation::WindowPresentation;
#[cfg(not(target_os = "android"))]
use winit::dpi::{LogicalPosition, LogicalSize};
#[cfg(any(not(target_os = "android"), test))]
use winit::window::CursorIcon;
use winit::{
    dpi::PhysicalPosition,
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{Theme as NativeTheme, WindowId},
};
#[cfg(not(target_os = "android"))]
use winit::{
    event::{DeviceId, Touch},
    event_loop::ActiveEventLoop,
    window::{ImePurpose, Window},
};
#[cfg(target_os = "android")]
use xrack_layout::Rect;
use xrack_layout::{
    ActivationKey, ButtonClick, ChoiceKey, ControlInput, DragUpdate, EditAction, EditSource,
    FocusObservers, HoverObservers, Interaction, LayoutNode, MenuKey, MenuShortcut, NavigationKey,
    Point, PointerDelivery, PointerSequence, PreparedFrame, RangeInput, ScrollBarUpdate,
    ScrollGestureKind, ShortcutKey, ShortcutModifiers, ShortcutOutcome, Size, SplitResize,
    StackTransitions, TableEditCommit, TableEditTarget, TablePasteDestination, Target,
    TextAreaMotion, TouchTooltip, TumblerScroll, WheelAdjustment,
};
#[cfg(any(not(target_os = "android"), test))]
use xrack_layout::{ComboGeometry, SpinGeometry};
use xrack_layout::{TextMeasurer, WindowSession};
use xrack_renderer_wgpu::{PointerCaret, Renderer, TouchSelectionDrag};
#[cfg(any(not(target_os = "android"), test))]
use xrack_runtime::CursorShape;
#[cfg(any(target_os = "android", target_os = "ios"))]
use xrack_runtime::decimal_separator;
use xrack_runtime::{
    ColorScheme, Component, ControlAction, DragAction, EventResult, FocusRequests,
    ImagePlaybackQueue, KeyPhase, NativeDialogQueue, NativeDialogResult, Node, Orientation,
    PointerButton, PointerEvent, PointerEventKind, PointerHandle, RangeAction, ReturnKey, RowKey,
    RowSelection, SceneTransition, ScrollRequests, SecondaryWindowRegistration, SpinAction,
    TablePaste, TextCommand, combo_editable, is_calendar_control, is_multiline_text_input,
    is_spin_box, spin_editable,
};
pub use xrack_runtime::{EventLoopError, invoke_from_event_loop};
#[cfg(target_os = "android")]
pub use {
    android_activity::AndroidApp,
    desktop::{run_android, run_android_with_frame_profile},
};

#[cfg(any(
    all(feature = "media", not(any(target_os = "android", target_os = "ios"))),
    all(
        feature = "mobile_video",
        any(target_os = "android", target_os = "ios")
    ),
))]
pub use xrack_media::install as install_media;
#[cfg(feature = "media")]
pub use xrack_media::voice;

/// Provide the Android application context for audio focus and platform TLS.
#[cfg(target_os = "android")]
#[doc(hidden)]
pub fn register_android_media_host(
    _env: &mut jni::Env<'_>,
    _context: &jni::objects::JObject<'_>,
) -> jni::errors::Result<()> {
    #[cfg(feature = "mobile_video")]
    xrack_media::set_android_tls_vm(_env.get_java_vm()?);
    #[cfg(feature = "media")]
    xrack_media::register_android_focus(_env, _context)?;
    Ok(())
}

fn install_media_backend() {
    #[cfg(any(
        all(feature = "media", not(any(target_os = "android", target_os = "ios"))),
        all(
            feature = "mobile_video",
            any(target_os = "android", target_os = "ios")
        ),
    ))]
    install_media();
    #[cfg(all(
        feature = "mobile_audio",
        not(feature = "mobile_video"),
        any(target_os = "android", target_os = "ios"),
    ))]
    xrack_media::install_sound_effects();
}

#[cfg(target_os = "ios")]
type WindowAccessibility = ios::Accessibility;
#[cfg(target_os = "android")]
type WindowAccessibility = android::accessibility::Accessibility;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
type WindowAccessibility = accesskit_winit::Adapter;

#[derive(PartialEq, Eq)]
enum CaretFollow {
    None,
    Editor,
    Viewports,
}

struct WindowState {
    host: host::WindowHost,
    // Drain before the surface, renderer and native window are released.
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    pipeline: window_pipeline::WindowPipeline,
    game_pacer: Option<game_pacing::Pacer>,
    #[cfg(target_os = "macos")]
    ui_acquire: Option<metal_presentation::UiAcquire>,
    #[cfg(target_os = "macos")]
    ui_overlap: game_pacing::Overlap,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    animation_rate: mobile_frame_rate::MobileFrameRate,
    surface: Arc<wgpu::Surface<'static>>,
    renderer: Renderer,
    config: wgpu::SurfaceConfiguration,
    accessibility: WindowAccessibility,
    projection: Projection,
    accessibility_active: bool,
    #[cfg(not(target_os = "android"))]
    ime_purpose: ImePurpose,
    #[cfg(not(target_os = "android"))]
    ime_backend: application::ImeBackend,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    file_drop: Option<file_drop::FileDropBridge>,
    #[cfg(target_os = "macos")]
    resize_drag: Option<window_chrome::ResizeDrag>,
    owner: WindowOwner,
    window: Arc<Window>,
    #[cfg(target_os = "android")]
    android_app: AndroidApp,
    #[cfg(target_os = "android")]
    android_text: Option<android::text::TextInput>,
    #[cfg(target_os = "android")]
    android_fallback_ime: bool,
    #[cfg(target_os = "android")]
    android_file_drop: Option<android::file_drop::Bridge>,
    #[cfg(target_os = "android")]
    android_spin_step_focus: Option<Target>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    mobile_presented_frame: Option<(u64, std::rc::Weak<Node>)>,
    #[cfg(target_os = "android")]
    android_insets: android::text::WindowInsets,
    #[cfg(not(target_os = "android"))]
    applied_cursor: Cell<Option<CursorIcon>>,
    presentation: WindowPresentation,
    inspection_revision: Option<u64>,
    #[cfg(any(target_os = "ios", target_os = "android"))]
    system_layout_direction: xrack_runtime::LayoutDirection,
    #[cfg(target_os = "ios")]
    ios_modal_queue: native_dialog::ModalQueue,
    #[cfg(target_os = "ios")]
    ios_frame_clock: Option<ios::frame_clock::FrameClock>,
    #[cfg(target_os = "ios")]
    ios_text: Option<ios::text::TextInput>,
    #[cfg(target_os = "ios")]
    ios_screen_privacy: Option<IosScreenPrivacy>,
    #[cfg(target_os = "ios")]
    ios_edit_menu: Option<ios::edit_menu::EditMenu>,
    #[cfg(target_os = "ios")]
    ios_keyboard_occlusion: ios::KeyboardOcclusion,
    #[cfg(target_os = "ios")]
    ios_keyboard_deadline: Option<Instant>,
    #[cfg(target_os = "ios")]
    ios_keyboard: Option<ios::keyboard::KeyboardInput>,
    #[cfg(target_os = "ios")]
    ios_pointer: Option<ios::pointer::PointerInput>,
    #[cfg(target_os = "ios")]
    _ios_accessibility_observer: Option<ios::AccessibilityObserver>,
    #[cfg(target_os = "macos")]
    _mac_display_observer: Option<macos_appearance::Observer>,
    #[cfg(target_os = "ios")]
    _ios_scene_binding: Option<ios::scene::SceneBinding>,
    #[cfg(target_os = "ios")]
    ios_content_geometry_observer: Option<ios::ContentGeometryObserver>,
    #[cfg(target_os = "ios")]
    _ios_scroll_to_top: Option<ios::ScrollToTop>,
    #[cfg(target_os = "ios")]
    ios_edge_back: Option<ios::back::EdgeBack>,
    #[cfg(target_os = "ios")]
    ios_spin_step_focus: Option<Target>,
    #[cfg(target_os = "ios")]
    ios_keyboard_dismissed_focus: Option<Target>,
    #[cfg(target_os = "ios")]
    ios_scroll_announcement: Option<ios::ScrollAnnouncement>,
}

fn activation_key_value(key: &Key) -> Option<ActivationKey> {
    match key {
        Key::Named(NamedKey::Enter) => Some(ActivationKey::Enter),
        Key::Named(NamedKey::Space) => Some(ActivationKey::Space),
        Key::Character(text) if text == " " => Some(ActivationKey::Space),
        _ => None,
    }
}

#[cfg(any(not(target_os = "android"), test))]
fn native_cursor_shape(shape: CursorShape) -> Option<CursorIcon> {
    Some(match shape {
        CursorShape::Auto => return None,
        CursorShape::Default => CursorIcon::Default,
        CursorShape::Pointer => CursorIcon::Pointer,
        CursorShape::Text => CursorIcon::Text,
        CursorShape::Crosshair => CursorIcon::Crosshair,
        CursorShape::Move => CursorIcon::Move,
        CursorShape::Grab => CursorIcon::Grab,
        CursorShape::Grabbing => CursorIcon::Grabbing,
        CursorShape::NotAllowed => CursorIcon::NotAllowed,
        CursorShape::Wait => CursorIcon::Wait,
        CursorShape::Help => CursorIcon::Help,
        CursorShape::ResizeHorizontal => CursorIcon::ColResize,
        CursorShape::ResizeVertical => CursorIcon::RowResize,
        CursorShape::ZoomIn => CursorIcon::ZoomIn,
        CursorShape::ZoomOut => CursorIcon::ZoomOut,
    })
}

fn navigation_key_value(key: &Key) -> Option<NavigationKey> {
    Some(match key {
        Key::Named(NamedKey::ArrowLeft) => NavigationKey::Left,
        Key::Named(NamedKey::ArrowRight) => NavigationKey::Right,
        Key::Named(NamedKey::ArrowUp) => NavigationKey::Up,
        Key::Named(NamedKey::ArrowDown) => NavigationKey::Down,
        Key::Named(NamedKey::Home) => NavigationKey::Home,
        Key::Named(NamedKey::End) => NavigationKey::End,
        Key::Named(NamedKey::PageUp) => NavigationKey::PageUp,
        Key::Named(NamedKey::PageDown) => NavigationKey::PageDown,
        _ => return None,
    })
}

fn color_scheme(theme: Option<NativeTheme>) -> ColorScheme {
    match theme {
        Some(NativeTheme::Light) => ColorScheme::Light,
        Some(NativeTheme::Dark) => ColorScheme::Dark,
        None => ColorScheme::System,
    }
}

#[cfg(target_os = "android")]
fn android_color_scheme(app: &AndroidApp) -> Option<ColorScheme> {
    use jni::{jni_sig, jni_str};

    const UI_MODE_NIGHT_MASK: i32 = 0x30;
    const UI_MODE_NIGHT_NO: i32 = 0x10;
    const UI_MODE_NIGHT_YES: i32 = 0x20;

    // Use the Activity's resource configuration. The NDK asset configuration can
    // remain unchanged on a live night-mode switch.
    let mode = android::directory::with_activity(app, |env, activity| {
        let resources = env
            .call_method(
                activity,
                jni_str!("getResources"),
                jni_sig!("()Landroid/content/res/Resources;"),
                &[],
            )?
            .l()?;
        let configuration = env
            .call_method(
                resources,
                jni_str!("getConfiguration"),
                jni_sig!("()Landroid/content/res/Configuration;"),
                &[],
            )?
            .l()?;
        env.get_field(configuration, jni_str!("uiMode"), jni_sig!("I"))?
            .i()
    })
    .ok()?;
    match mode & UI_MODE_NIGHT_MASK {
        UI_MODE_NIGHT_NO => Some(ColorScheme::Light),
        UI_MODE_NIGHT_YES => Some(ColorScheme::Dark),
        _ => None,
    }
}

fn drawable_size(window: &Window) -> winit::dpi::PhysicalSize<u32> {
    #[cfg(target_os = "ios")]
    return window.outer_size();
    #[cfg(not(target_os = "ios"))]
    return window.inner_size();
}

fn request_resize_redraw(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(view) = window_owner::native_window(window)
        .ok()
        .and_then(|window| window.contentView())
    {
        // AppKit coalesces this with its own resize invalidation. Winit's
        // separate redraw queue can otherwise render the same size again.
        view.setNeedsDisplay(true);
        return;
    }
    window.request_redraw();
}

#[cfg(target_os = "android")]
fn android_window_geometry(
    window: &Window,
    geometry: android::text::WindowInsets,
) -> xrack_runtime::WindowGeometry {
    let content = window.content_rect();
    let size = drawable_size(window);
    let insets = if let Some(bars) = geometry.bars {
        bars.map(f64::from)
    } else if content.right > content.left && content.bottom > content.top {
        [
            f64::from(content.left),
            f64::from(content.top),
            f64::from(size.width) - f64::from(content.right),
            f64::from(size.height) - f64::from(content.bottom),
        ]
    } else {
        [0.0; 4]
    };
    let logical = |pixels: f64| (pixels.max(0.0) / window.scale_factor()) as f32;
    let viewport = Size::new(
        logical(f64::from(size.width)),
        logical(f64::from(size.height)),
    );
    let keyboard = geometry.ime_top.map(|top| {
        Rect::new(
            0.0,
            logical(f64::from(top)),
            viewport.width,
            logical(f64::from(size.height.saturating_sub(top))),
        )
    });
    xrack_layout::resolve_window_geometry(viewport, insets.map(logical), keyboard).0
}

impl WindowState {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    fn content_insets(&self) -> [f64; 4] {
        #[cfg(target_os = "ios")]
        return self.ios_content_geometry().0.content_insets;
        #[cfg(target_os = "android")]
        return android_window_geometry(&self.window, self.android_insets).content_insets;
    }

    #[cfg(target_os = "ios")]
    fn ios_content_geometry(&self) -> (xrack_runtime::WindowGeometry, ios::KeyboardOcclusion) {
        let animated_keyboard = self
            .ios_content_geometry_observer
            .as_ref()
            .filter(|_| {
                self.ios_keyboard_deadline
                    .is_some_and(|deadline| Instant::now() < deadline)
            })
            .map(ios::ContentGeometryObserver::keyboard_frame);
        let (mut geometry, keyboard) =
            ios::content_geometry(&self.window, self.ios_text.as_ref(), animated_keyboard);
        let viewport = self.viewport();
        geometry.size = [f64::from(viewport.width), f64::from(viewport.height)];
        (geometry, keyboard)
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn apply_screen_orientation(&self, orientation: ScreenOrientation) {
        #[cfg(target_os = "android")]
        if let Err(error) = mobile_orientation::apply_android(&self.android_app, orientation) {
            eprintln!("XRack Android screen orientation: {error}");
        }
        #[cfg(target_os = "ios")]
        mobile_orientation::apply_ios(&self.window, orientation);
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn apply_mobile_system_bars(&self, options: MobileSystemBars) {
        #[cfg(target_os = "android")]
        if let Err(error) = mobile_system_bars::apply_android(&self.android_app, options) {
            eprintln!("XRack Android system bars: {error}");
        }
        #[cfg(target_os = "ios")]
        mobile_system_bars::apply_ios(&self.window, options);
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn apply_screen_privacy(&mut self, enabled: bool) {
        #[cfg(target_os = "android")]
        if let Err(error) = android::directory::with_activity(&self.android_app, |env, activity| {
            env.call_method(
                activity,
                jni::jni_str!("setXrackScreenPrivacy"),
                jni::jni_sig!("(Z)V"),
                &[jni::objects::JValue::Bool(enabled)],
            )?;
            Ok(())
        }) {
            eprintln!("XRack Android screen privacy: {error}");
        }
        #[cfg(target_os = "ios")]
        if enabled {
            if self.ios_screen_privacy.is_none()
                && let Some(view) = ios::view(&self.window)
                && let Some(mtm) = objc2_foundation::MainThreadMarker::new()
            {
                self.ios_screen_privacy = Some(IosScreenPrivacy::new(view, mtm));
            }
        } else {
            self.ios_screen_privacy = None;
        }
    }

    fn new(
        window: Arc<Window>,
        (host, accessibility): (host::WindowHost, WindowAccessibility),
        graphics: &mut DesktopGraphics,
        initial_scene: &Node,
        owner: Option<&Window>,
        game_window: Option<GameWindowOptions>,
        #[cfg(target_os = "macos")] presentation: PresentationProfile,
        #[cfg(target_os = "android")] android_app: AndroidApp,
    ) -> Result<Self, String> {
        let surface = graphics
            .instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let renderer = graphics.renderer(&surface, initial_scene)?;
        // Desktop windows own their presentation fence. Offscreen consumers,
        // mobile hosts and paced games keep their explicit scheduling policy.
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        let renderer = {
            let mut renderer = renderer;
            #[cfg(target_os = "macos")]
            let game_worker = game_window.is_some_and(GameWindowOptions::overlaps_submission)
                && renderer.adapter.get_info().backend == wgpu::Backend::Metal;
            #[cfg(not(target_os = "macos"))]
            let game_worker = game_window.is_some_and(GameWindowOptions::overlaps_submission)
                && std::env::var_os("XRACK_GAME_PREPARE_AHEAD").is_none_or(|v| v != "0");
            if (game_window.is_none() || game_worker)
                && std::env::var_os("XRACK_RENDER_THREAD").is_none()
                && matches!(
                    renderer.adapter.get_info().backend,
                    wgpu::Backend::Metal | wgpu::Backend::Vulkan | wgpu::Backend::Dx12
                )
                && let Err(error) = renderer.set_render_thread(true)
            {
                eprintln!(
                    "XRack could not start its render thread. Using inline rendering. {error}"
                );
            }
            renderer
        };
        #[cfg(target_os = "macos")]
        if presentation != PresentationProfile::Disabled {
            let adapter = renderer.adapter.get_info();
            if adapter.backend == wgpu::Backend::Metal {
                xrack_runtime::ui_trace::native_presentation_adapter(&adapter.name);
            }
        }
        #[cfg(target_os = "ios")]
        let appearance = ios::system_appearance(&window);
        #[cfg(target_os = "android")]
        let renderer = {
            let mut renderer = renderer;
            android::emoji::install(&android_app, &mut renderer.text);
            renderer
        };
        let size = drawable_size(&window);
        let mut config = surface
            .get_default_config(&renderer.adapter, size.width.max(1), size.height.max(1))
            .ok_or("no supported surface configuration")?;
        let caps = surface.get_capabilities(&renderer.adapter);
        // The painter produces display-encoded colors; prefer a non-sRGB attachment,
        // matching the upstream WGPU integration, to avoid a second conversion.
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        #[cfg(target_os = "macos")]
        if presentation == PresentationProfile::PresentedAndGpu
            && renderer.adapter.get_info().backend == wgpu::Backend::Metal
            && caps.usages.contains(wgpu::TextureUsages::COPY_SRC)
        {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        // Keep ordinary windows framebuffer-only. The renderer can keep
        // inline pixels without a readback when the surface supports copies.
        let copy = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        if caps.usages.contains(copy)
            && initial_scene.children.iter().any(|view| {
                view.scene_view_render_mode() != xrack_runtime::SceneViewRenderMode::Offscreen
                    && !view.properties.contains_key("cache-rendering")
                    && view.int("render-fps").unwrap_or(0) <= 0
            })
        {
            config.usage |= copy;
        }
        if let Some(options) = game_window {
            config.desired_maximum_frame_latency = options.max_frames_in_flight.into();
            // Require an explicitly configured compatible sRGB view. Native
            // Metal drawables are acquired separately and have no such view.
            if matches!(
                renderer.adapter.get_info().backend,
                wgpu::Backend::Dx12 | wgpu::Backend::Vulkan
            ) && renderer
                .adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS)
                && caps.formats.contains(&wgpu::TextureFormat::Rgba8Unorm)
                && std::env::var_os("XRACK_WINDOW_RESOLVE").is_none_or(|v| v != "0")
            {
                config.format = wgpu::TextureFormat::Rgba8Unorm;
                config.view_formats = vec![wgpu::TextureFormat::Rgba8UnormSrgb];
            }
        }
        #[cfg(target_os = "macos")]
        if renderer.adapter.get_info().backend == wgpu::Backend::Metal {
            config.desired_maximum_frame_latency = metal_presentation::frame_latency(
                game_window.map(|options| options.max_frames_in_flight.into()),
                std::env::var("XRACK_METAL_FRAME_LATENCY").ok().as_deref(),
            );
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&renderer.device, &config);
        let owner = WindowOwner::new(&window, owner)?;
        Ok(Self {
            host,
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            pipeline: Default::default(),
            game_pacer: game_window.map(game_pacing::Pacer::new),
            #[cfg(target_os = "macos")]
            ui_acquire: None,
            #[cfg(target_os = "macos")]
            ui_overlap: game_pacing::Overlap::desktop(),
            surface: Arc::new(surface),
            renderer,
            config,
            accessibility,
            projection: Projection::default(),
            accessibility_active: false,
            #[cfg(not(target_os = "android"))]
            ime_purpose: ImePurpose::Normal,
            #[cfg(not(target_os = "android"))]
            ime_backend: application::ImeBackend::new(&window),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            file_drop: None,
            #[cfg(target_os = "macos")]
            resize_drag: None,
            owner,
            window,
            #[cfg(target_os = "android")]
            android_app,
            #[cfg(target_os = "android")]
            android_text: None,
            #[cfg(target_os = "android")]
            android_fallback_ime: false,
            #[cfg(target_os = "android")]
            android_file_drop: None,
            #[cfg(not(target_os = "android"))]
            applied_cursor: Cell::new(None),
            presentation: WindowPresentation::default(),
            inspection_revision: None,
            #[cfg(target_os = "ios")]
            system_layout_direction: appearance.layout_direction,
            #[cfg(target_os = "android")]
            system_layout_direction: xrack_runtime::LayoutDirection::LeftToRight,
            #[cfg(target_os = "ios")]
            ios_modal_queue: native_dialog::ModalQueue::default(),
            #[cfg(target_os = "ios")]
            ios_frame_clock: None,
            #[cfg(target_os = "ios")]
            ios_text: None,
            #[cfg(target_os = "ios")]
            ios_screen_privacy: None,
            #[cfg(target_os = "ios")]
            ios_edit_menu: None,
            #[cfg(target_os = "ios")]
            ios_keyboard_occlusion: ios::KeyboardOcclusion::None,
            #[cfg(target_os = "ios")]
            ios_keyboard_deadline: None,
            #[cfg(target_os = "ios")]
            ios_keyboard: None,
            #[cfg(target_os = "ios")]
            ios_pointer: None,
            #[cfg(target_os = "ios")]
            _ios_accessibility_observer: None,
            #[cfg(target_os = "macos")]
            _mac_display_observer: None,
            #[cfg(target_os = "ios")]
            _ios_scene_binding: None,
            #[cfg(target_os = "ios")]
            ios_content_geometry_observer: None,
            #[cfg(target_os = "ios")]
            _ios_scroll_to_top: None,
            #[cfg(target_os = "ios")]
            ios_edge_back: None,
            #[cfg(target_os = "ios")]
            ios_spin_step_focus: None,
            #[cfg(target_os = "ios")]
            ios_keyboard_dismissed_focus: None,
            #[cfg(target_os = "ios")]
            ios_scroll_announcement: None,
            #[cfg(target_os = "android")]
            android_spin_step_focus: None,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            mobile_presented_frame: None,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            animation_rate: mobile_frame_rate::MobileFrameRate::default(),
            #[cfg(target_os = "android")]
            android_insets: android::text::WindowInsets::default(),
        })
    }

    fn request_animation_frame(&self, wake: &mut Option<Instant>) {
        if let Some(at) = self
            .game_pacer
            .as_ref()
            .and_then(|p| p.deadline(Instant::now()))
        {
            *wake = Some(wake.map_or(at, |earlier| earlier.min(at)));
            return;
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if self.animation_rate.defer(Instant::now()) {
            return;
        }
        self.request_display_frame(wake);
    }

    fn request_display_frame(&self, wake: &mut Option<Instant>) {
        #[cfg(target_os = "android")]
        let scheduled = self.window.request_display_frame();
        #[cfg(target_os = "ios")]
        let scheduled = self.ios_frame_clock.as_ref().is_some_and(|clock| {
            clock.request();
            true
        });
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if !scheduled {
            let fallback = Instant::now() + Duration::from_millis(16);
            *wake = Some(wake.map_or(fallback, |earlier| earlier.min(fallback)));
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let _ = wake;
            self.window.request_redraw();
        }
    }

    fn set_visible(&self, visible: bool) {
        if visible {
            self.owner.attach();
        } else {
            self.owner.detach();
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.animation_rate.pause();
            #[cfg(target_os = "ios")]
            if let Some(clock) = &self.ios_frame_clock {
                clock.pause();
            }
        }
        #[cfg(not(target_os = "android"))]
        self.window.set_visible(visible);
    }

    fn begin_client_resize(&mut self, edge: xrack_layout::WindowResizeEdge) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.resize_drag = window_chrome::ResizeDrag::start(&self.window, edge);
            self.resize_drag.is_some()
        }
        #[cfg(not(any(target_os = "macos", target_os = "android")))]
        {
            self.window
                .drag_resize_window(resize_direction(edge))
                .is_ok()
        }
        #[cfg(target_os = "android")]
        {
            let _ = edge;
            false
        }
    }

    #[cfg(target_os = "macos")]
    fn update_client_resize(&mut self, allowed: bool) -> bool {
        if !allowed {
            self.finish_client_resize();
        }
        if let Some(drag) = &self.resize_drag {
            drag.update();
            true
        } else {
            false
        }
    }

    fn finish_client_resize(&mut self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.resize_drag.take().is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn is_native_full_screen(&self) -> bool {
        #[cfg(target_os = "android")]
        return false;
        #[cfg(not(target_os = "android"))]
        self.window.fullscreen().is_some()
    }

    fn sample_window_status(&mut self) -> xrack_runtime::WindowStatus {
        #[cfg(target_os = "macos")]
        if self.resize_drag.is_some() {
            return self.presentation.observed();
        }
        self.presentation.sample(&self.window)
    }
    fn viewport(&self) -> Size {
        let size = drawable_size(&self.window).to_logical::<f32>(self.window.scale_factor());
        Size::new(size.width, size.height)
    }
    fn configure_surface(&mut self, size: winit::dpi::PhysicalSize<u32>) -> Result<(), String> {
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let limit = self.renderer.device.limits().max_texture_dimension_2d;
        if size.width > limit
            || size.height > limit
            || size.width as u64 * size.height as u64 > 64_000_000
        {
            return Err("window is larger than the supported render extent".into());
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
        self.pipeline.drain()?;
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.renderer.device, &self.config);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.mobile_presented_frame = None;
        }
        Ok(())
    }
}

pub(crate) enum UserEvent {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    WindowSubmitted(std::sync::Arc<window_pipeline::SubmissionSignal>),
    #[cfg(target_os = "macos")]
    FrameRetired,
    #[cfg(target_os = "macos")]
    MacDisplayOptionsChanged,
    #[cfg(target_os = "macos")]
    DrawableReady(std::sync::Arc<metal_presentation::DrawableSignal>),
    PollTasks,
    WebView(web_view::Command),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    FileDrag(file_drag::Command),
    Clipboard(ClipboardReply),
    #[cfg(target_os = "ios")]
    IosReadClipboard(u64),
    #[cfg(target_os = "ios")]
    IosText(ios::text::NativeEdit),
    #[cfg(target_os = "ios")]
    IosTextMenu(u64, Option<usize>),
    #[cfg(target_os = "ios")]
    IosControlKey(KeyEvent, ModifiersState, Option<ios::keyboard::ModifierKey>),
    #[cfg(target_os = "ios")]
    IosKeyCancelled,
    #[cfg(target_os = "ios")]
    IosPointer(ios::pointer::PointerInputEvent),
    #[cfg(target_os = "ios")]
    IosContentGeometryChanged,
    #[cfg(target_os = "ios")]
    IosKeyboardTransition(Option<Duration>),
    #[cfg(target_os = "ios")]
    IosAccessibilityPreferencesChanged,
    #[cfg(target_os = "ios")]
    IosAppearanceChanged,
    #[cfg(target_os = "ios")]
    IosSceneActive(bool),
    #[cfg(target_os = "ios")]
    IosDisplayFrame,
    #[cfg(target_os = "ios")]
    RenderOnDisplayLink(bool),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    SetAnimationFrameRate(u16),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ObserveSubmissions(Option<mobile_frame_rate::monitor::Monitor>),
    #[cfg(target_os = "ios")]
    IosScrollToTop,
    #[cfg(target_os = "ios")]
    IosBackRequested(AccessibilityEscape),
    #[cfg(target_os = "ios")]
    IosBackGesture(ios::back::Gesture),
    #[cfg(target_os = "ios")]
    IosTransfer(native_dialog::TransferRequest),
    #[cfg(target_os = "ios")]
    IosSelectDirectory(native_dialog::DirectoryRequest),
    #[cfg(target_os = "ios")]
    IosOpenDocument(native_dialog::OpenDocumentRequest),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    SelectMedia(media_selection::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    SelectContact(contact_selection::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ScanBarcode(barcode::ScanRequest),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    SelectDateTime(calendar_selection::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    PrintPdf(native_dialog::PrintPdfRequest),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    PreviewFile(native_dialog::PreviewFileRequest),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    EditCalendarEvent(calendar_event::Request),
    #[cfg(target_os = "ios")]
    IosSelectColor(native_dialog::ColorRequest),
    #[cfg(target_os = "android")]
    AndroidSystem(native_dialog::AndroidSystemRequest),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    MobilePermission(permission::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ObservePermission(permission::Observation),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    LocationAuthorization(permission::SettingResult<LocationAuthorization>),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    NotificationSettings(permission::SettingResult<MobileNotificationSettings>),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    RefreshPermissions,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    AuthenticateDevice(device_authentication::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    CurrentLocation(location::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    WatchLocation(location::WatchRequest),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    MobileNavigation(mobile_navigation::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    HapticFeedback(HapticFeedback),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ScreenOrientation(ScreenOrientation),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    MobileSystemBars(MobileSystemBars),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ScreenPrivacy(bool),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    CapturePhoto(photo_capture::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    RecordVideo(video_capture::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    SaveToPhotoLibrary(photo_library::Request),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    LocalNotification(local_notification::Request),
    #[cfg(target_os = "android")]
    AndroidText(android::text::Edit),
    #[cfg(target_os = "android")]
    AndroidAutofill {
        token: i64,
        changes: Vec<(i32, String)>,
    },
    #[cfg(target_os = "android")]
    AndroidGeometry {
        token: i64,
        insets: android::text::WindowInsets,
    },
    #[cfg(target_os = "android")]
    AndroidAppearance {
        token: i64,
        appearance: EmbeddedAppearance,
        font_scale: Option<xrack_layout::FontScale>,
    },
    #[cfg(target_os = "android")]
    AndroidBack {
        token: i64,
        phase: i32,
        progress: f32,
    },
    #[cfg(target_os = "android")]
    AndroidFileDrop(i64, android::file_drop::Event),
    NativeDialogFinished {
        id: u64,
        result: NativeDialogResult,
    },
    #[cfg(target_os = "ios")]
    IosFoldersImported {
        id: u64,
        folders: native_dialog::ImportedFolders,
    },
    #[cfg(target_os = "android")]
    AndroidDocumentsImported {
        id: u64,
        files: native_dialog::ImportedFiles,
    },
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    NativeFileDrag {
        window: WindowId,
        input: xrack_layout::FileDragInput,
    },
    #[cfg(target_os = "ios")]
    IosFilesCopied {
        window: WindowId,
        input: xrack_layout::FileDragInput,
        directory: Arc<tempfile::TempDir>,
    },
    #[cfg(target_os = "ios")]
    IosTextDropStarted {
        window: WindowId,
        sequence: u64,
        point: Point,
        target: Target,
    },
    #[cfg(target_os = "ios")]
    IosTextDropLoaded {
        window: WindowId,
        sequence: u64,
        text: Option<String>,
    },
    #[cfg(target_os = "ios")]
    IosTextDragStarted(WindowId),
    #[cfg(target_os = "ios")]
    IosSelectedTextHeld {
        window: WindowId,
        target: Target,
        context: xrack_layout::TextEditContext,
        point: Point,
    },
    #[cfg(not(target_os = "android"))]
    Accessibility(accesskit_winit::Event),
    #[cfg(target_os = "android")]
    AndroidAccessibility(i64, accesskit_winit::Event),
    #[cfg(target_os = "android")]
    AndroidAccessibilitySelection(android::accessibility::SelectionRequest),
}

#[cfg(any(target_os = "ios", target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AccessibilityEscape {
    NativeTextMenu(u64),
    Menu {
        session: u64,
        path: Vec<usize>,
    },
    Choice {
        target: Target,
        session: u64,
    },
    CellEdit(Target),
    Control {
        target: Target,
        action: ControlAction,
    },
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
enum AndroidBackTarget {
    Escape(AccessibilityEscape),
    Tooltip,
    Blocked,
}

#[cfg(target_os = "android")]
struct AndroidBackGesture {
    target: AndroidBackTarget,
    contact: Option<(u64, f32)>,
    system_progress: bool,
}

#[cfg(any(target_os = "ios", test))]
#[derive(Debug, PartialEq, Eq)]
enum EditMenuEscapeKey {
    Continue,
    Consume,
    Dismiss(u64),
}

#[cfg(any(target_os = "ios", test))]
fn edit_menu_escape_key(
    event: &KeyEvent,
    is_synthetic: bool,
    held: &mut bool,
    session: Option<u64>,
) -> EditMenuEscapeKey {
    if event.logical_key != Key::Named(NamedKey::Escape) {
        return EditMenuEscapeKey::Continue;
    }
    if event.state == ElementState::Released {
        return if std::mem::take(held) {
            EditMenuEscapeKey::Consume
        } else {
            EditMenuEscapeKey::Continue
        };
    }
    if *held {
        return EditMenuEscapeKey::Consume;
    }
    if !is_synthetic && let Some(session) = session {
        // UIKit can report repeated presses without setting the repeat flag.
        *held = true;
        if event.repeat {
            EditMenuEscapeKey::Consume
        } else {
            EditMenuEscapeKey::Dismiss(session)
        }
    } else {
        EditMenuEscapeKey::Continue
    }
}

enum ClipboardShortcut {
    Copy,
    Cut,
    Paste,
}

enum ClipboardContext {
    NativeEditor {
        context: xrack_layout::CustomEditContext,
        cut: bool,
    },
    Cut(xrack_layout::TextEditContext),
    Paste(xrack_layout::TextEditContext),
    Table {
        destination: TablePasteDestination,
        apply: TablePaste,
    },
}

struct PendingClipboard {
    id: u64,
    context: ClipboardContext,
    deferred_text: Option<String>,
}

impl PendingClipboard {
    fn new(id: u64, context: ClipboardContext) -> Self {
        Self {
            id,
            context,
            deferred_text: None,
        }
    }

    #[cfg(target_os = "ios")]
    fn reads_text(&self) -> bool {
        matches!(
            self.context,
            ClipboardContext::Paste(_)
                | ClipboardContext::NativeEditor { cut: false, .. }
                | ClipboardContext::Table { .. }
        )
    }
}

#[derive(Clone, Copy)]
enum TouchRoute {
    Direct,
    Split,
}

#[derive(Clone, Copy)]
enum ScrollContact {
    Touch(DeviceId, u64, TouchRoute),
    MousePan(Point),
    MouseControl(Point),
    MouseViewport(Point),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PointerContact {
    Mouse(PointerButton),
    Touch(DeviceId, u64),
}

impl PointerContact {
    fn for_mouse(button: MouseButton) -> Option<Self> {
        Some(Self::Mouse(match button {
            MouseButton::Left => PointerButton::Primary,
            MouseButton::Right => PointerButton::Secondary,
            MouseButton::Middle => PointerButton::Middle,
            _ => return None,
        }))
    }

    fn for_scroll(contact: ScrollContact) -> Self {
        match contact {
            ScrollContact::Touch(device, id, _) => Self::Touch(device, id),
            ScrollContact::MousePan(_) => Self::Mouse(PointerButton::Middle),
            ScrollContact::MouseControl(_) | ScrollContact::MouseViewport(_) => {
                Self::Mouse(PointerButton::Primary)
            }
        }
    }

    fn payload(self) -> (PointerButton, bool) {
        match self {
            Self::Mouse(button) => (button, false),
            Self::Touch(..) => (PointerButton::Primary, true),
        }
    }
}

struct CapturedPointer {
    contact: PointerContact,
    sequence: PointerSequence,
}

enum TouchHoldKind {
    Editor(Target),
    SelectingText {
        target: Target,
        value: String,
    },
    ContextMenu(Target),
    Tooltip(TouchTooltip),
    #[cfg(target_os = "android")]
    FileDrag(u64),
}

const TOUCH_HOLD_SLOP: f32 = 8.0;

struct TouchHold {
    contact: PointerContact,
    origin: Point,
    deadline: Option<Instant>,
    kind: TouchHoldKind,
}

struct SelectionHandleDrag {
    contact: PointerContact,
    selection: TouchSelectionDrag,
}

struct PointerClick {
    touch_device: Option<DeviceId>,
    point: Point,
    time: Instant,
}

impl PointerClick {
    fn follows(&self, previous: &Self) -> bool {
        self.touch_device == previous.touch_device
            && xrack_layout::pointer_click_follows(
                (previous.point, previous.time),
                (self.point, self.time),
            )
    }
}

/// Native window content size in logical pixels and physical pixels per logical pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportMetrics {
    pub logical_size: Size,
    pub scale_factor: f64,
}

type ViewportHandler<C> = Box<dyn FnMut(&mut C, ViewportMetrics)>;
type SystemColorSchemeHandler<C> = Box<dyn FnMut(&mut C, ColorScheme)>;

enum WindowFrame {
    Unprepared(Rc<Node>),
    Prepared(PreparedFrame),
}

impl WindowFrame {
    fn scene(&self) -> &Rc<Node> {
        match self {
            Self::Unprepared(scene) => scene,
            Self::Prepared(frame) => frame.scene(),
        }
    }

    fn prepared(&self) -> Option<&PreparedFrame> {
        match self {
            Self::Unprepared(_) => None,
            Self::Prepared(frame) => Some(frame),
        }
    }

    fn layout(&self) -> Option<&Rc<LayoutNode>> {
        self.prepared().map(PreparedFrame::layout)
    }

    fn accessibility_target(
        &self,
        input: &Interaction,
        target: &Target,
    ) -> Option<(&LayoutNode, &Node)> {
        let layout = self.layout()?.as_ref();
        let scene = self.scene();
        let node = scene.at_path(&target.path)?;
        (input
            .accessibility_target(scene, layout, &target.path)
            .as_ref()
            == Some(target)
            && (!input.menu_open() || node.kind == ItemKind::Menu))
            .then_some((layout, node))
    }

    fn replace(&mut self, frame: PreparedFrame) -> Rc<Node> {
        match std::mem::replace(self, Self::Prepared(frame)) {
            Self::Unprepared(scene) => scene,
            Self::Prepared(frame) => frame.into_parts().0,
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
enum FrameCallbacks {
    Pending,
    Sampled(bool),
}

struct Application<C> {
    component: C,
    viewport_handler: Option<ViewportHandler<C>>,
    system_color_scheme_handler: Option<SystemColorSchemeHandler<C>>,
    system_color_scheme: Option<ColorScheme>,
    system_appearance: xrack_runtime::SystemAppearanceContext,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    screen_orientation: ScreenOrientation,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    mobile_system_bars: Option<MobileSystemBars>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    screen_privacy: bool,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    permission_ready: tokio::sync::watch::Sender<bool>,
    base_scene: Rc<Node>,
    frame: WindowFrame,
    transition: SceneTransition,
    reduce_motion: bool,
    transition_epoch: Instant,
    animation_wake: Option<Instant>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    animation_frame_rate: u16,
    #[cfg(target_os = "ios")]
    render_on_display_link: bool,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    submission_monitor: Option<mobile_frame_rate::monitor::Monitor>,
    session: WindowSession,
    button_animations: xrack_runtime::ButtonAnimations,
    image_playback: ImagePlaybackQueue,
    media: xrack_runtime::MediaQueue,
    native_dialogs: NativeDialogQueue,
    // Android can recreate the rendering surface while its system picker is in front.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    imported_folders: Vec<tempfile::TempDir>,
    stack_transitions: StackTransitions,
    #[cfg(target_os = "android")]
    android_back_gesture: Option<AndroidBackGesture>,
    input: Interaction,
    scale_rotate: scale_rotate::Gestures,
    focus_requests: FocusRequests,
    loader_events_scene: std::rc::Weak<Node>,
    loader_frame_scene: std::rc::Weak<Node>,
    loader_redraw: bool,
    focus_observers: FocusObservers,
    hover_observers: HoverObservers,
    hover_pointer: Option<PhysicalPosition<f64>>,
    pointer_capture: Option<CapturedPointer>,
    touch_hold: Option<TouchHold>,
    #[cfg(target_os = "android")]
    input_batch_started_at: Option<Instant>,
    profile_input_at: Option<Instant>,
    game_window: Option<GameWindowOptions>,
    first_submission: Option<Box<dyn FnOnce()>>,
    game_budget: Option<GameGpuBudget>,
    game_budget_frames: u32,
    render_quality: Option<RenderQuality>,
    frame_profiler: Option<Box<frame_profiler::WindowProfiler>>,
    #[cfg(target_os = "macos")]
    frame_presentation: PresentationProfile,
    #[cfg(target_os = "macos")]
    timer_presentation: metal_presentation::TimerPresentation,
    selection_handle_drag: Option<SelectionHandleDrag>,
    additional_touch_captures: Vec<CapturedPointer>,
    next_touch_finger_id: i64,
    scene_touches: xrack_layout::SceneTouches,
    last_pointer_click: Option<(PointerHandle, Option<RowKey>, PointerClick)>,
    last_button_click: Option<ButtonClick<Option<DeviceId>>>,
    scroll_requests: ScrollRequests,
    focus_active: bool,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    gamepad_occluded: bool,
    #[cfg(target_os = "ios")]
    ios_application_active: bool,
    #[cfg(target_os = "ios")]
    ios_frame_callbacks: Option<FrameCallbacks>,
    #[cfg(target_os = "ios")]
    ios_pressed_button: Option<ios::pointer::ButtonPress>,
    #[cfg(target_os = "ios")]
    ios_held_modifiers: ios::keyboard::HeldModifiers,
    #[cfg(target_os = "ios")]
    ios_edit_menu_escape_pressed: bool,
    scroll_contact: Option<ScrollContact>,
    modifiers: ModifiersState,
    #[cfg(target_os = "android")]
    android_keyboard: android::keyboard::Keyboard,
    #[cfg(target_os = "android")]
    android_dropped_files: Vec<android::file_drop::Copies>,
    ime_owner: Option<application::ImeOwner>,
    ime_marked: bool,
    inspection_press: bool,
    web_views: web_view::NativeViews,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    file_drags: file_drag::FileDrags,
    state: Option<WindowState>,
    error: Option<String>,
    tasks: Rc<LocalExecutor>,
    clipboard: Option<Rc<RefCell<ClipboardPort>>>,
    pending_clipboard: Option<PendingClipboard>,
    #[cfg(target_os = "ios")]
    pending_text_drop: Option<(u64, xrack_layout::TextDrop)>,
    events: Option<WindowEvents>,
}

impl<C: Component> Application<C> {
    fn configure_frame_profile(&mut self, options: FrameProfileOptions) {
        #[cfg(target_os = "macos")]
        {
            self.frame_presentation = options.presentation;
        }
        self.frame_profiler = frame_profiler::WindowProfiler::new(options).map(Box::new);
    }

    fn new(mut component: C, tasks: Rc<LocalExecutor>) -> Self {
        xrack_scene_import::install_mesh_importer();
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            component.publish_application_state(ApplicationState::Active, false);
        }
        let system_appearance = xrack_runtime::SystemAppearanceContext::default();
        component.set_system_appearance_context(system_appearance.clone());
        let scene = component.render_shared();
        let mut input = Interaction::default();
        input.set_display_synchronized_scroll(cfg!(any(target_os = "ios", target_os = "android")));
        Self {
            component,
            viewport_handler: None,
            system_color_scheme_handler: None,
            system_color_scheme: None,
            system_appearance,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            screen_orientation: ScreenOrientation::System,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            mobile_system_bars: None,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            screen_privacy: false,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            permission_ready: tokio::sync::watch::channel(false).0,
            base_scene: scene.clone(),
            frame: WindowFrame::Unprepared(scene),
            transition: SceneTransition::default(),
            reduce_motion: false,
            transition_epoch: Instant::now(),
            animation_wake: None,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            animation_frame_rate: 0,
            #[cfg(target_os = "ios")]
            render_on_display_link: false,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            submission_monitor: None,
            session: WindowSession::default(),
            button_animations: xrack_runtime::ButtonAnimations::default(),
            image_playback: ImagePlaybackQueue::default(),
            media: xrack_runtime::MediaQueue::default(),
            native_dialogs: NativeDialogQueue::default(),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            imported_folders: Vec::new(),
            stack_transitions: StackTransitions::default(),
            #[cfg(target_os = "android")]
            android_back_gesture: None,
            input,
            scale_rotate: scale_rotate::Gestures::default(),
            focus_requests: FocusRequests::default(),
            loader_events_scene: std::rc::Weak::new(),
            loader_frame_scene: std::rc::Weak::new(),
            loader_redraw: false,
            focus_observers: FocusObservers::default(),
            hover_observers: HoverObservers::default(),
            hover_pointer: None,
            pointer_capture: None,
            touch_hold: None,
            #[cfg(target_os = "android")]
            input_batch_started_at: None,
            profile_input_at: None,
            game_window: None,
            first_submission: None,
            game_budget: None,
            game_budget_frames: 0,
            render_quality: None,
            frame_profiler: None,
            #[cfg(target_os = "macos")]
            frame_presentation: PresentationProfile::Disabled,
            #[cfg(target_os = "macos")]
            timer_presentation: metal_presentation::TimerPresentation::default(),
            selection_handle_drag: None,
            additional_touch_captures: Vec::new(),
            next_touch_finger_id: 1,
            scene_touches: xrack_layout::SceneTouches::default(),
            last_pointer_click: None,
            last_button_click: None,
            scroll_requests: ScrollRequests::default(),
            focus_active: false,
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            gamepad_occluded: false,
            #[cfg(target_os = "ios")]
            ios_application_active: true,
            #[cfg(target_os = "ios")]
            ios_frame_callbacks: None,
            #[cfg(target_os = "ios")]
            ios_pressed_button: None,
            #[cfg(target_os = "ios")]
            ios_held_modifiers: ios::keyboard::HeldModifiers::default(),
            #[cfg(target_os = "ios")]
            ios_edit_menu_escape_pressed: false,
            scroll_contact: None,
            modifiers: ModifiersState::default(),
            #[cfg(target_os = "android")]
            android_keyboard: android::keyboard::Keyboard::default(),
            #[cfg(target_os = "android")]
            android_dropped_files: Vec::new(),
            ime_owner: None,
            ime_marked: false,
            inspection_press: false,
            web_views: web_view::NativeViews::default(),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            file_drags: file_drag::FileDrags::default(),
            state: None,
            error: None,
            tasks,
            clipboard: None,
            pending_clipboard: None,
            #[cfg(target_os = "ios")]
            pending_text_drop: None,
            events: None,
        }
    }

    fn close_async(&self) {
        self.tasks.close();
    }

    fn fail(&mut self, error: String) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }
}

/// Open a native window and run a generated component on the main thread.
pub fn run<C: Component + 'static>(component: C) -> Result<(), String> {
    run_with_frame_profile(component, FrameProfileOptions::default())
}

/// Report the first successful draw handed to a native surface. This
/// marks submission rather than a display-compositor presentation receipt.
pub fn run_with_first_submission<C: Component + 'static>(
    component: C,
    notify: impl FnOnce() + 'static,
) -> Result<(), String> {
    desktop::run_paced_window(
        component,
        None,
        None,
        FrameProfileOptions::default(),
        None,
        None,
        Some(Box::new(notify)),
    )
}

/// Run a game with bounded presentation latency. The optional animation
/// limit is independent of fixed-step simulation. Input still wakes the host.
pub fn run_game_window<C: Component + 'static>(
    component: C,
    options: GameWindowOptions,
    profile: FrameProfileOptions,
) -> Result<(), String> {
    run_game_window_with_quality(component, options, profile, None)
}

/// Run a game with an optional 3D quality override for this window.
/// With no override, the renderer reads its normal environment settings.
pub fn run_game_window_with_quality<C: Component + 'static>(
    component: C,
    options: GameWindowOptions,
    profile: FrameProfileOptions,
    quality: Option<RenderQuality>,
) -> Result<(), String> {
    desktop::run_paced_window(
        component,
        None,
        None,
        profile,
        Some(options.validate()?),
        quality,
        None,
    )
}

/// Run a native window with explicit profiling settings.
pub fn run_with_frame_profile<C: Component + 'static>(
    component: C,
    options: FrameProfileOptions,
) -> Result<(), String> {
    desktop::run_window(component, None, None, options)
}

/// Run one window and report its logical content size before the initial layout
/// and after a native resize or scale change. On iOS this also reports available
/// space when a docked keyboard appears or disappears.
pub fn run_with_viewport<C: Component + 'static>(
    component: C,
    mut handler: impl FnMut(&mut C, Size) + 'static,
) -> Result<(), String> {
    run_with_viewport_metrics(component, move |component, metrics| {
        handler(component, metrics.logical_size)
    })
}

/// Run a window and report its logical size and scale before layout and on native changes.
pub fn run_with_viewport_metrics<C: Component + 'static>(
    component: C,
    handler: impl FnMut(&mut C, ViewportMetrics) + 'static,
) -> Result<(), String> {
    run_with_viewport_metrics_and_frame_profile(component, handler, FrameProfileOptions::default())
}

/// Report viewport metrics while running a window with explicit profiling settings.
pub fn run_with_viewport_metrics_and_frame_profile<C: Component + 'static>(
    component: C,
    handler: impl FnMut(&mut C, ViewportMetrics) + 'static,
    options: FrameProfileOptions,
) -> Result<(), String> {
    desktop::run_window(component, Some(Box::new(handler)), None, options)
}

/// Run a window and report the system color scheme before initial layout and whenever it changes.
/// `System` indicates that the host does not report a specific scheme.
pub fn run_with_system_color_scheme<C: Component + 'static>(
    component: C,
    handler: impl FnMut(&mut C, ColorScheme) + 'static,
) -> Result<(), String> {
    desktop::run_window(
        component,
        None,
        Some(Box::new(handler)),
        FrameProfileOptions::default(),
    )
}

/// Run one window with both logical viewport and system appearance notifications.
pub fn run_with_viewport_and_system_color_scheme<C: Component + 'static>(
    component: C,
    mut viewport_handler: impl FnMut(&mut C, Size) + 'static,
    color_scheme_handler: impl FnMut(&mut C, ColorScheme) + 'static,
) -> Result<(), String> {
    desktop::run_window(
        component,
        Some(Box::new(move |component, metrics| {
            viewport_handler(component, metrics.logical_size)
        })),
        Some(Box::new(color_scheme_handler)),
        FrameProfileOptions::default(),
    )
}
