//! Native desktop host. The event loop sleeps until input, resize, or OS redraw.
mod accessibility;
mod accessibility_text;
#[cfg(any(target_os = "android", test))]
mod android;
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
mod frame;
mod frame_profiler;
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
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile_accessibility;
mod mobile_entry;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod mobile_frame_rate;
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
pub use application_state_store::ApplicationStateStore;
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
    TextAreaMotion, TouchTooltip, TumblerScroll, ViewportObservers, WheelAdjustment, WindowEffects,
};
#[cfg(any(not(target_os = "android"), test))]
use xrack_layout::{ComboGeometry, SpinGeometry};
use xrack_renderer_wgpu::{PointerCaret, Renderer, TouchSelectionDrag};
#[cfg(any(not(target_os = "android"), test))]
use xrack_runtime::CursorShape;
use xrack_runtime::{
    ColorScheme, Component, ControlAction, DragAction, EventResult, FocusRequests,
    ImagePlaybackQueue, KeyPhase, NativeDialogQueue, NativeDialogResult, Node, Orientation,
    PointerButton, PointerEvent, PointerEventKind, PointerHandle, RangeAction, ReturnKey, RowKey,
    RowSelection, SceneTransition, ScrollRequests, SecondaryWindowRegistration, SpinAction,
    SpinDecimal, TablePaste, TextCommand, TimerQueue, combo_editable, decimal_separator,
    is_calendar_control, is_multiline_text_input, is_spin_box, spin_editable,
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
    {
        xrack_media::set_android_tls_vm(_env.get_java_vm()?);
        xrack_media::register_android_focus(_env, _context)?;
    }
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
    #[cfg(any(target_os = "android", target_os = "ios"))]
    animation_rate: mobile_frame_rate::MobileFrameRate,
    surface: wgpu::Surface<'static>,
    renderer: Renderer,
    config: wgpu::SurfaceConfiguration,
    accessibility: WindowAccessibility,
    projection: Projection,
    accessibility_active: bool,
    #[cfg(not(target_os = "android"))]
    ime_purpose: ImePurpose,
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
    android_file_drop: Option<android::file_drop::Bridge>,
    #[cfg(target_os = "android")]
    android_spin_step_focus: Option<Target>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    mobile_presented_frame: Option<(u64, std::rc::Weak<Node>)>,
    #[cfg(target_os = "android")]
    android_insets: android::text::WindowInsets,
    #[cfg(not(target_os = "android"))]
    applied_cursor: Cell<Option<CursorIcon>>,
    frame: FrameCache,
    presentation: WindowPresentation,
    inspection_revision: Option<u64>,
    #[cfg(any(target_os = "ios", target_os = "android"))]
    safe_area: [f64; 4],
    window_geometry: xrack_runtime::WindowGeometry,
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

#[cfg(any(target_os = "ios", target_os = "android"))]
fn inset_content(mut scene: Rc<Node>, insets: [f64; 4]) -> Rc<Node> {
    if insets != [0.0; 4] {
        xrack_layout::set_window_safe_area(Rc::make_mut(&mut scene), insets);
    }
    scene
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
        accessibility: WindowAccessibility,
        graphics: &mut DesktopGraphics,
        initial_scene: &Node,
        owner: Option<&Window>,
        #[cfg(target_os = "macos")] presentation: PresentationProfile,
        #[cfg(target_os = "android")] android_app: AndroidApp,
    ) -> Result<Self, String> {
        let surface = graphics
            .instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let renderer = graphics.renderer(&surface, initial_scene)?;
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
        #[cfg(target_os = "macos")]
        if renderer.adapter.get_info().backend == wgpu::Backend::Metal
            && let Some(latency) = metal_presentation::configured_frame_latency()
        {
            config.desired_maximum_frame_latency = latency;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&renderer.device, &config);
        let owner = WindowOwner::new(&window, owner)?;
        Ok(Self {
            surface,
            renderer,
            config,
            accessibility,
            projection: Projection::default(),
            accessibility_active: false,
            #[cfg(not(target_os = "android"))]
            ime_purpose: ImePurpose::Normal,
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
            android_file_drop: None,
            #[cfg(not(target_os = "android"))]
            applied_cursor: Cell::new(None),
            frame: FrameCache::default(),
            presentation: WindowPresentation::default(),
            inspection_revision: None,
            #[cfg(any(target_os = "ios", target_os = "android"))]
            safe_area: [0.0; 4],
            window_geometry: xrack_runtime::WindowGeometry::default(),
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
    #[cfg(any(target_os = "android", target_os = "ios"))]
    SetAnimationFrameRate(u16),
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
    Choice(Target),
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
            ClipboardContext::Paste(_) | ClipboardContext::Table { .. }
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
    timers: TimerQueue,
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
    viewport_observers: ViewportObservers,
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
    list_ime_focus: Option<xrack_layout::Target>,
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
            timers: TimerQueue::default(),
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
            viewport_observers: ViewportObservers::default(),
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
            list_ime_focus: None,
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

    fn process_user_event(&mut self, event: UserEvent) {
        let processed = match event {
            UserEvent::PollTasks => self.tasks.poll_ready(),
            UserEvent::WebView(command) => {
                let window = self.state.as_ref().map(|state| state.window.as_ref());
                self.web_views.command(window, command);
                if let Some(window) = window {
                    if let Some(layout) = self.frame.layout() {
                        self.web_views.sync(
                            self.frame.scene(),
                            layout,
                            &self.input,
                            window.scale_factor(),
                        );
                    }
                    window.request_redraw();
                }
                false
            }
            UserEvent::Clipboard(reply) => {
                self.finish_clipboard(reply);
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::FileDrag(command) => {
                self.file_drags.command(command);
                if let Some(state) = &self.state {
                    if let Some(layout) = self.frame.layout() {
                        self.file_drags.sync(
                            &state.window,
                            self.frame.scene(),
                            layout,
                            &self.input,
                        );
                    }
                    state.window.request_redraw();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosReadClipboard(id) => {
                self.read_ios_clipboard(id);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosText(edit) => {
                self.commit_ios_text(edit);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextMenu(session, item) => {
                let menu = self
                    .state
                    .as_ref()
                    .and_then(|state| state.ios_edit_menu.as_ref())
                    .and_then(|menu| menu.take(session));
                if let Some(menu) = menu {
                    if let (Some(layout), Some(item)) = (self.frame.layout(), item)
                        && self.ios_application_active
                        && let Some(action) = self.input.native_text_menu_input(
                            menu,
                            self.frame.scene(),
                            layout,
                            item,
                        )
                    {
                        self.apply_control(action);
                    } else {
                        self.update_accessibility();
                    }
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosControlKey(event, modifiers, modifier_key) => {
                self.modifiers = modifiers;
                if let Some(key) = modifier_key {
                    self.ios_held_modifiers.update(key, event.state);
                    let flag = key.flag();
                    self.modifiers
                        .set(flag, self.ios_held_modifiers.flags().contains(flag));
                }
                self.keyboard_input(&event, false);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosKeyCancelled => {
                self.modifiers = ModifiersState::empty();
                self.ios_held_modifiers = Default::default();
                self.ios_edit_menu_escape_pressed = false;
                self.input.cancel_press();
                self.update_editor();
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosPointer(event) => {
                self.ios_pointer_event(event);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosContentGeometryChanged => {
                self.publish_viewport();
                self.relayout();
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosKeyboardTransition(duration) => {
                if self.ios_application_active
                    && let Some(state) = &mut self.state
                {
                    state.ios_keyboard_deadline = duration
                        .filter(|duration| !duration.is_zero())
                        .and_then(|duration| Instant::now().checked_add(duration));
                    if state.ios_keyboard_deadline.is_some() {
                        state.request_display_frame(&mut self.animation_wake);
                    }
                    self.publish_viewport();
                    self.relayout();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosAccessibilityPreferencesChanged => {
                if self.sync_ios_accessibility_preferences() {
                    self.relayout();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosAppearanceChanged => {
                self.sync_ios_appearance();
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSceneActive(active) => {
                self.set_ios_application_active(active);
                if active
                    && self.screen_orientation != ScreenOrientation::System
                    && let Some(state) = &self.state
                {
                    state.apply_screen_orientation(self.screen_orientation);
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SetAnimationFrameRate(rate) => {
                self.animation_frame_rate = rate;
                if let Some(state) = &mut self.state
                    && state.animation_rate.set(rate)
                {
                    state.request_animation_frame(&mut self.animation_wake);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosDisplayFrame => {
                if self.ios_application_active {
                    self.advance_ios_keyboard_geometry();
                }
                if self.ios_application_active && self.ios_frame_callbacks.is_none() {
                    self.ios_frame_callbacks = self.mobile_display_frame();
                    if self.ios_frame_callbacks.is_some()
                        && let Some(state) = &self.state
                    {
                        state.window.request_redraw();
                    }
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosScrollToTop => {
                if self.ios_application_active
                    && let Some(layout) = self.frame.layout()
                    && self.input.scroll_to_top(self.frame.scene(), layout)
                {
                    self.relayout_with_caret(false);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosBackRequested(request) => {
                if self.ios_application_active {
                    self.perform_accessibility_escape(request);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosBackGesture(gesture) => {
                let changed = match gesture {
                    ios::back::Gesture::Move {
                        request,
                        displacement,
                    } if self.ios_application_active
                        && self.accessibility_escape().as_ref() == Some(&request) =>
                    {
                        match request {
                            AccessibilityEscape::Control {
                                target,
                                action: ControlAction::StackBack { .. },
                            } => self.input.follow_system_back(&target.path, displacement),
                            _ => false,
                        }
                    }
                    ios::back::Gesture::Move { .. } => self.input.set_system_back_offset(None),
                    ios::back::Gesture::End(request) => {
                        let changed = self.input.set_system_back_offset(None);
                        if self.ios_application_active
                            && let Some(request) = request
                        {
                            self.perform_accessibility_escape(request);
                        }
                        changed
                    }
                };
                if changed && let Some(state) = &self.state {
                    state.window.request_redraw();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTransfer(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectDirectory(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosOpenDocument(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectContact(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::select_contact(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::select_contact(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScanBarcode(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::scan_barcode(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::scan_barcode(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::PrintPdf(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::print_pdf(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::print_pdf(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::PreviewFile(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::preview_file(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::preview_file(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::EditCalendarEvent(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::edit_calendar_event(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::edit_calendar_event(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectDateTime(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::select_date_time(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::select_date_time(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectMedia(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::select_media(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::select_media(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectColor(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(
                        request.present(state.window.clone(), state.ios_modal_queue.clone()),
                    );
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            UserEvent::NativeDialogFinished { id, result } => {
                self.native_dialogs.complete(id, result)
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosFoldersImported { id, folders } => {
                if self.state.is_some() {
                    let live = self.native_dialogs.is_active_request_live(id);
                    let completed = self
                        .native_dialogs
                        .complete(id, NativeDialogResult::Files(folders.paths));
                    if live && completed {
                        self.imported_folders.push(folders.directory);
                    }
                    completed
                } else {
                    self.native_dialogs
                        .complete(id, NativeDialogResult::Abandoned)
                }
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidDocumentsImported { id, mut files } => {
                let live = self.native_dialogs.is_active_request_live(id);
                let result = NativeDialogResult::Files(std::mem::take(&mut files.paths));
                let completed = self.native_dialogs.complete(id, result);
                if live
                    && completed
                    && let Some(directory) = files.retain()
                {
                    self.imported_folders.push(directory);
                }
                completed
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidSystem(request) => {
                if let Some(state) = &self.state {
                    let _ = self.tasks.spawn(request.present(state.android_app.clone()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobilePermission(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::permission(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::permissions::present(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ObservePermission(request) => {
                if let Some(events) = self.events.clone() {
                    let _ = self.tasks.spawn(permission::observe(
                        request,
                        events,
                        self.permission_ready.subscribe(),
                    ));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::LocationAuthorization(reply) => {
                let result = self
                    .state
                    .as_ref()
                    .ok_or_else(|| "the window is unavailable".into())
                    .and_then(|_state| {
                        #[cfg(target_os = "android")]
                        return android::location::authorization(&_state.android_app);
                        #[cfg(target_os = "ios")]
                        return ios::location::authorization();
                    });
                let _ = reply.send(result);
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::NotificationSettings(reply) => {
                if let Some(_state) = &self.state {
                    #[cfg(target_os = "android")]
                    let _ = reply.send(android::notifications::settings(&_state.android_app));
                    #[cfg(target_os = "ios")]
                    let _ = self.tasks.spawn(async move {
                        let _ = reply.send(ios::notifications::settings().await);
                    });
                } else {
                    let _ = reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::RefreshPermissions => {
                let ready = *self.permission_ready.borrow();
                if ready {
                    self.permission_ready.send_replace(true);
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::AuthenticateDevice(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::authenticate_device(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task =
                        ios::device_authentication::present(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::CurrentLocation(request) => {
                if let Some(_state) = &self.state {
                    #[cfg(target_os = "android")]
                    let fix = android::location::current(_state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let fix = ios::location::current();
                    let _ = self.tasks.spawn(request.run(fix));
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::WatchLocation(request) => {
                if let Some(_state) = &self.state {
                    let updates = request.updates.clone();
                    #[cfg(target_os = "android")]
                    let source = android::location::watch(
                        _state.android_app.clone(),
                        request.distance,
                        updates,
                    );
                    #[cfg(target_os = "ios")]
                    let source = ios::location::watch(request.distance, updates);
                    let _ = self.tasks.spawn(request.run(source));
                } else {
                    let _ = request
                        .updates
                        .send(Some(Err("the window is unavailable".into())));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobileNavigation(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::mobile_navigation(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task =
                        ios::application::open_external(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::HapticFeedback(feedback) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    haptics::android(&state.android_app, feedback);
                    #[cfg(target_os = "ios")]
                    if let Some(view) = ios::view(&state.window) {
                        haptics::ios(view, feedback);
                    }
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScreenOrientation(orientation) => {
                self.screen_orientation = orientation;
                if let Some(state) = &self.state {
                    state.apply_screen_orientation(orientation);
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobileSystemBars(options) => {
                if self.mobile_system_bars.replace(options) != Some(options)
                    && let Some(state) = &self.state
                {
                    state.apply_mobile_system_bars(options);
                    #[cfg(target_os = "ios")]
                    {
                        self.publish_viewport();
                        self.relayout();
                    }
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScreenPrivacy(enabled) => {
                if self.screen_privacy != enabled {
                    self.screen_privacy = enabled;
                    if let Some(state) = &mut self.state {
                        state.apply_screen_privacy(enabled);
                    }
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::CapturePhoto(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::capture_photo(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::capture_photo(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::RecordVideo(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task =
                        android::native_dialog::record_video(request, state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::native_dialog::record_video(
                        request,
                        state.window.clone(),
                        state.ios_modal_queue.clone(),
                    );
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SaveToPhotoLibrary(request) => {
                if let Some(state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::native_dialog::save_to_photo_library(
                        request,
                        state.android_app.clone(),
                    );
                    #[cfg(target_os = "ios")]
                    let task = ios::photo_library::save(request, state.ios_modal_queue.clone());
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::LocalNotification(request) => {
                if let Some(_state) = &self.state {
                    #[cfg(target_os = "android")]
                    let task = android::notifications::present(request, _state.android_app.clone());
                    #[cfg(target_os = "ios")]
                    let task = ios::notifications::present(request);
                    let _ = self.tasks.spawn(task);
                } else {
                    let _ = request.reply.send(Err("the window is unavailable".into()));
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidText(edit) => {
                self.commit_android_text(edit);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAutofill { token, changes } => {
                self.commit_android_autofill(token, changes);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidGeometry { token, insets } => {
                if let Some(state) = self.state.as_mut()
                    && state
                        .android_text
                        .as_ref()
                        .is_some_and(|input| input.owns_token(token))
                    && state.android_insets != insets
                {
                    state.android_insets = insets;
                    self.publish_viewport();
                    self.relayout();
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAppearance {
                token,
                appearance,
                font_scale,
            } => {
                if self.state.as_ref().is_some_and(|state| {
                    state
                        .android_text
                        .as_ref()
                        .is_some_and(|input| input.owns_token(token))
                }) {
                    self.update_android_appearance(appearance, font_scale);
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidBack { token, phase } => {
                let current = self.state.as_ref().is_some_and(|state| {
                    state
                        .android_text
                        .as_ref()
                        .is_some_and(|input| input.owns_token(token))
                });
                if !current {
                    return;
                }
                match phase {
                    0 => {
                        self.clear_android_back_gesture();
                        self.android_back_gesture =
                            self.android_back_target().map(|target| AndroidBackGesture {
                                target,
                                contact: None,
                            });
                        if self.android_back_gesture.is_some() {
                            self.cancel_drag();
                            self.cancel_direct_scroll();
                            self.cancel_scale_rotate();
                            self.cancel_all_pointers();
                        }
                    }
                    1 => {
                        self.clear_android_back_gesture();
                    }
                    2 => {
                        if let Some(gesture) = self.clear_android_back_gesture()
                            && self.android_back_target().as_ref() == Some(&gesture.target)
                        {
                            self.perform_android_back(gesture.target);
                        }
                    }
                    3 => {
                        if let Some(target) = self.android_back_target() {
                            self.perform_android_back(target);
                        } else if let Some(input) = self
                            .state
                            .as_ref()
                            .and_then(|state| state.android_text.as_ref())
                            && let Err(error) = input.finish_system_back()
                        {
                            eprintln!("XRack Android back: {error}");
                        }
                    }
                    _ => {}
                }
                false
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            UserEvent::NativeFileDrag { window, input } => {
                self.update_native_file_drag(window, input);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidFileDrop(token, event) => {
                self.android_file_drop(token, event);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosFilesCopied {
                window,
                input,
                directory,
            } => {
                if self.update_native_file_drag(window, input)
                    && let Some(bridge) = self
                        .state
                        .as_mut()
                        .and_then(|state| state.file_drop.as_mut())
                {
                    bridge.keep(directory);
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDropStarted {
                window,
                sequence,
                point,
                target,
            } => {
                self.start_ios_text_drop(window, sequence, point, target);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDropLoaded {
                window,
                sequence,
                text,
            } => {
                self.finish_ios_text_drop(window, sequence, text);
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDragStarted(window) => {
                if let Some(state) = self
                    .state
                    .as_ref()
                    .filter(|state| state.window.id() == window)
                {
                    if let Some(menu) = &state.ios_edit_menu {
                        menu.dismiss();
                    }
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                }
                false
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectedTextHeld {
                window,
                target,
                context,
                point,
            } => {
                if self.ios_application_active
                    && self.state.as_ref().is_some_and(|state| {
                        state.window.id() == window && state.window.has_focus()
                    })
                    && context.is_current(&self.input, self.frame.scene())
                {
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                    self.input.set_touch_selection_handles(true);
                    self.open_touch_selection_menu(target, point);
                    self.update_editor();
                }
                false
            }
            #[cfg(not(target_os = "android"))]
            UserEvent::Accessibility(event) => {
                self.accessibility_event(event);
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAccessibility(token, event) => {
                if self
                    .state
                    .as_ref()
                    .is_some_and(|state| state.accessibility.owns_token(token))
                {
                    self.accessibility_event(event);
                }
                false
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAccessibilitySelection(request) => {
                self.apply_android_accessibility_selection(request);
                false
            }
        };
        if processed {
            self.refresh_after_update(false);
        }
    }

    fn update_accessibility(&mut self) {
        #[cfg(target_os = "ios")]
        let escape = self.accessibility_escape();
        #[cfg(target_os = "android")]
        let back_mode = match self.android_back_target() {
            Some(AndroidBackTarget::Escape(AccessibilityEscape::Control {
                action: ControlAction::StackBack { .. },
                ..
            })) => 2,
            Some(_) => 1,
            None => 0,
        };
        let (Some(state), Some(frame)) = (&mut self.state, self.frame.prepared()) else {
            return;
        };
        let (scene, layout) = frame.parts();
        #[cfg(target_os = "android")]
        if let Some(input) = &mut state.android_text
            && let Err(error) = input.update_system_back(back_mode)
        {
            eprintln!("XRack Android back mode: {error}");
        }
        let scale_factor = state.window.scale_factor();
        #[cfg(target_os = "ios")]
        if let Some(back) = &state.ios_edge_back {
            let request = escape.clone().filter(|request| {
                self.ios_application_active
                    && (!matches!(
                        request,
                        AccessibilityEscape::Control {
                            action: ControlAction::StackBack { .. },
                            ..
                        }
                    ) || !layout.has_leading_edge_drawer(scene))
            });
            back.prepare(layout.layout_direction, request);
        }
        #[cfg(target_os = "ios")]
        state.accessibility.prepare(scale_factor, escape);
        if state.accessibility_active
            && let Some(update) = state.projection.update(
                scene,
                layout,
                &self.input,
                scale_factor,
                Some(&state.renderer.text),
            )
        {
            #[cfg(target_os = "android")]
            state
                .accessibility
                .update_if_active(&state.projection, update);
            #[cfg(not(target_os = "android"))]
            state.accessibility.update_if_active(|| update);
        }
    }

    #[cfg(target_os = "android")]
    fn apply_android_accessibility_selection(
        &mut self,
        request: android::accessibility::SelectionRequest,
    ) {
        let Some(state) = self.state.as_ref().filter(|state| {
            state.accessibility_active && state.accessibility.owns_token(request.token)
        }) else {
            return;
        };
        let action = AccessibleAction::SetTextSelection;
        if let Some(route) = state.projection.route_for_action(request.node, action)
            && let Some(selection) = state.projection.text_selection_from_utf16(
                request.node,
                &request.value,
                request.anchor,
                request.focus,
            )
        {
            let target = match &route {
                Route::Element { target, .. } => target.clone(),
                _ => return,
            };
            if self.input.focused.as_ref() == Some(&target)
                && let Some(node) = target.node_in(self.frame.scene())
                && accessibility_text::accessible_text_value(node, &self.input, &target.path)
                    == request.value
                && let Some(editor) = self.input.editor.as_mut()
                && editor.has_committed_suggestion(&request.value)
            {
                // Replace the unchanged suggestion and select in one update.
                editor.set_preedit(String::new(), None);
            }
            self.accessibility_action(
                route,
                ActionRequest {
                    action,
                    target_tree: TreeId::ROOT,
                    target_node: request.node,
                    data: Some(ActionData::SetTextSelection(selection)),
                },
            );
            if let Some(traversal) = request.traversal
                && self.input.focused.as_ref() == Some(&target)
                && self.android_editor_selection(&target, &request.value)
                    == Some(traversal.selection)
            {
                self.update_accessibility();
                if let Some(state) = self
                    .state
                    .as_ref()
                    .filter(|state| state.accessibility.owns_token(request.token))
                {
                    state
                        .accessibility
                        .publish_traversal(request.node, &traversal);
                }
            }
        }
    }

    #[cfg(target_os = "android")]
    fn android_editor_selection(&self, target: &Target, value: &str) -> Option<[usize; 2]> {
        let node = target.node_in(self.frame.scene())?;
        if accessibility_text::accessible_text_value(node, &self.input, &target.path) != value {
            return None;
        }
        let editor = self.input.displayed_editor(node, &target.path)?;
        let (anchor, focus) = accessibility_text::selection_positions(editor, value);
        Some([
            value.get(..anchor)?.encode_utf16().count(),
            value.get(..focus.offset)?.encode_utf16().count(),
        ])
    }

    fn accessibility_event(&mut self, event: accesskit_winit::Event) {
        use accesskit_winit::WindowEvent as AccessEvent;
        let Some(state) = self
            .state
            .as_mut()
            .filter(|state| state.window.id() == event.window_id)
        else {
            return;
        };
        match event.window_event {
            AccessEvent::InitialTreeRequested => {
                state.accessibility_active = true;
                state.projection.clear();
                self.update_accessibility();
            }
            AccessEvent::AccessibilityDeactivated => {
                state.accessibility_active = false;
                #[cfg(target_os = "ios")]
                {
                    state.accessibility.clear_actions();
                    state.ios_scroll_announcement = None;
                }
                state.projection.clear();
            }
            AccessEvent::ActionRequested(request) if request.target_tree == TreeId::ROOT => {
                #[cfg(target_os = "ios")]
                if request.action == AccessibleAction::CustomAction
                    && matches!(
                        request.data,
                        Some(ActionData::CustomAction(
                            accessibility::REFRESH_VIEWPORT_ACTION
                        ))
                    )
                {
                    let viewport = state.projection.refresh_owner(request.target_node).cloned();
                    if let Some(viewport) = viewport
                        && let Some(layout) = self.frame.layout()
                        && self.input.request_viewport_refresh(
                            self.frame.scene(),
                            layout,
                            &viewport,
                        )
                    {
                        self.refresh_editor(false);
                        self.refresh_after_update_with_caret(false, false);
                    }
                    return;
                }
                if let Some(route) = state
                    .projection
                    .route_for_action(request.target_node, request.action)
                {
                    self.accessibility_action(route, request);
                }
            }
            AccessEvent::ActionRequested(_) => {}
        }
    }

    fn accessibility_action(&mut self, route: Route, request: ActionRequest) {
        let Some(layout) = self.frame.layout() else {
            return;
        };
        let target = match &route {
            Route::Element { target, .. }
            | Route::SplitHandle { target, .. }
            | Route::Choice { target, .. }
            | Route::ControlPart { target, .. }
            | Route::TableColumnHeader { target, .. }
            | Route::TableRowHeader(target) => target,
            Route::TabClose(target) => {
                if request.action == AccessibleAction::Click
                    && let Some(action) =
                        self.input
                            .tab_close_action(self.frame.scene(), layout, target)
                {
                    if cfg!(target_os = "ios")
                        && self
                            .frame
                            .scene()
                            .at_path(&action.path)
                            .and_then(xrack_runtime::group_index)
                            == target.path.last().copied()
                        && self
                            .input
                            .focused
                            .as_ref()
                            .is_none_or(|focus| !focus.path.starts_with(&target.path))
                        && let Some(header) = self.input.accessibility_target(
                            self.frame.scene(),
                            layout,
                            &target.path,
                        )
                    {
                        self.input.accessibility_focus(header);
                    }
                    self.apply_control(action);
                }
                return;
            }
            Route::TextLink(target) => {
                let Some(action) =
                    self.input
                        .text_link_activation(self.frame.scene(), layout, target)
                else {
                    return;
                };
                match request.action {
                    AccessibleAction::Focus => {
                        self.input
                            .focus_target(self.frame.scene(), layout, target.clone());
                        self.update_editor();
                    }
                    AccessibleAction::Click => {
                        self.input
                            .focus_target(self.frame.scene(), layout, target.clone());
                        self.apply_control(action);
                    }
                    _ => {}
                }
                return;
            }
            Route::MenuEntry { trigger, entry } => {
                let activate = match request.action {
                    AccessibleAction::Focus => false,
                    AccessibleAction::Click => true,
                    AccessibleAction::Expand if entry.kind == ItemKind::Menu => true,
                    _ => return,
                };
                if let Some(action) = self.input.accessibility_menu_entry(
                    self.frame.scene(),
                    layout,
                    trigger,
                    entry,
                    activate,
                ) {
                    self.apply_control(action);
                } else {
                    self.update_editor();
                }
                return;
            }
            Route::MenuPanel {
                trigger,
                path,
                session,
            } => {
                if request.action == AccessibleAction::Collapse {
                    self.input.accessibility_close_menu(
                        self.frame.scene(),
                        layout,
                        trigger,
                        path,
                        *session,
                    );
                    self.update_editor();
                    return;
                }
                #[cfg(target_os = "ios")]
                if matches!(
                    request.action,
                    AccessibleAction::ScrollUp | AccessibleAction::ScrollDown
                ) && self.input.accessibility_menu_page(
                    self.frame.scene(),
                    layout,
                    trigger,
                    path,
                    *session,
                    request.action == AccessibleAction::ScrollUp,
                ) {
                    self.update_editor();
                    if let Some(layout) = self.frame.layout()
                        && let Some(panel) = self
                            .input
                            .menu_panels(self.frame.scene(), layout)
                            .into_iter()
                            .find(|panel| panel.session() == *session && panel.path() == path)
                    {
                        let range = panel.visible_range();
                        ios::announce_accessibility_scroll(&format!(
                            "Menu rows {} to {} of {}",
                            range.start + 1,
                            range.end,
                            panel.row_count(),
                        ));
                    }
                }
                return;
            }
        };
        let Some((layout, node)) = self.frame.accessibility_target(&self.input, target) else {
            return;
        };
        #[cfg(any(target_os = "android", target_os = "ios", test))]
        let (layout, node) = if request.action == AccessibleAction::Click
            && target.focusable
            && node.boolean("focus-on-click", true)
            && self
                .input
                .focused
                .as_ref()
                .is_some_and(|focused| focused != target)
            && self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
            && matches!(
                &route,
                Route::Element { kind, standard_kind, .. }
                    if *kind == node.kind
                        && *standard_kind == node.standard_button_kind()
                        && accessibility::supports_click(node)
            ) {
            if !layout
                .at_path(&target.path)
                .is_some_and(|item| item.enabled)
            {
                return;
            }
            self.commit_text_preedit();
            // The edited callback may have replaced or disabled the clicked control.
            let Some((layout, node)) = self.frame.accessibility_target(&self.input, target) else {
                return;
            };
            if !layout
                .at_path(&target.path)
                .is_some_and(|item| item.enabled)
            {
                return;
            }
            (layout, node)
        } else {
            (layout, node)
        };
        match route {
            Route::SplitHandle {
                target,
                trailing_pane,
                orientation,
            } => {
                let Some(range) = layout.split_handle_range(&target.path).filter(|range| {
                    range.trailing_pane == trailing_pane && range.orientation == orientation
                }) else {
                    return;
                };
                let value = match (request.action, request.data) {
                    (AccessibleAction::Focus, _) => {
                        self.input.focus_target(self.frame.scene(), layout, target);
                        self.update_editor();
                        return;
                    }
                    (AccessibleAction::Increment, _) => {
                        Some(range.value + xrack_layout::SplitHandleRange::STEP)
                    }
                    (AccessibleAction::Decrement, _) => {
                        Some(range.value - xrack_layout::SplitHandleRange::STEP)
                    }
                    (AccessibleAction::SetValue, Some(ActionData::NumericValue(value))) => {
                        Some(value)
                    }
                    (AccessibleAction::SetValue, Some(ActionData::Value(value))) => {
                        value.parse().ok()
                    }
                    _ => None,
                };
                if let Some(resize) = value.and_then(|value| {
                    self.input
                        .split_set_value(self.frame.scene(), layout, &target, value)
                }) {
                    self.apply_split_resize(resize);
                }
            }
            Route::TableRowHeader(target) => {
                let action = match (request.action, request.data) {
                    (AccessibleAction::Click, _) => self.input.table_row_header_selection(
                        self.frame.scene(),
                        layout,
                        &target,
                        RowSelection::Replace,
                    ),
                    (AccessibleAction::CustomAction, Some(ActionData::CustomAction(id))) => {
                        if let Some((_, increase, _)) = accessibility::TABLE_ROW_RESIZE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                        {
                            if let Some(action) = self.input.table_row_header_resize(
                                self.frame.scene(),
                                layout,
                                &target,
                                *increase,
                            ) {
                                self.apply_accessible_layout_change(action, |_, _, _, _| false);
                            }
                            return;
                        }
                        accessibility::TABLE_ROW_MOVE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                            .and_then(|(_, direction, _)| {
                                self.input.table_row_header_move(
                                    self.frame.scene(),
                                    layout,
                                    &target,
                                    *direction,
                                )
                            })
                    }
                    _ => None,
                };
                if let Some(action) = action
                    && let Some(table) =
                        self.input
                            .accessibility_target(self.frame.scene(), layout, &action.path)
                {
                    self.input.accessibility_focus(table);
                    self.apply_control(action);
                }
            }
            Route::TableColumnHeader { target, column } => match (request.action, request.data) {
                (AccessibleAction::Click, _)
                    if node
                        .table_header
                        .as_ref()
                        .and_then(|header| header.next_sort(column))
                        .is_some()
                        && layout.at_path(&target.path).is_some_and(|item| {
                            item.table.as_ref().is_some_and(|table| {
                                table
                                    .header_cell_bounds(column, item.clip_rect(table.header))
                                    .is_some()
                            })
                        }) =>
                {
                    self.input.accessibility_focus(target.clone());
                    self.apply_control(ControlInput {
                        path: target.path,
                        action: ControlAction::SortColumn(column),
                    });
                }
                (AccessibleAction::CustomAction, Some(ActionData::CustomAction(id))) => {
                    let action = accessibility::TABLE_COLUMN_MOVE_ACTIONS
                        .iter()
                        .find(|action| action.0 == id)
                        .and_then(|(_, direction, _)| {
                            self.input.table_column_header_move(
                                self.frame.scene(),
                                layout,
                                &target,
                                column,
                                *direction,
                            )
                        })
                        .or_else(|| {
                            let (_, increase, _) = accessibility::TABLE_COLUMN_RESIZE_ACTIONS
                                .iter()
                                .find(|action| action.0 == id)?;
                            self.input.table_column_header_resize(
                                self.frame.scene(),
                                layout,
                                &target,
                                column,
                                *increase,
                            )
                        });
                    if let Some(action) = action {
                        self.apply_accessible_layout_change(
                            action,
                            |input, scene, layout, path| {
                                target.node_in(scene).zip(layout.at_path(path)).is_some_and(
                                    |(_, item)| input.reveal_table_column(path, item, column),
                                )
                            },
                        );
                    }
                }
                _ => {}
            },
            Route::ControlPart { target, action } => {
                if request.action == AccessibleAction::Click
                    && let Some(item) = layout.at_path(&target.path)
                    && match action {
                        ControlAction::Calendar(action) if is_calendar_control(node.kind) => {
                            xrack_layout::CalendarGeometry::for_layout(node, item)
                                .action_bounds(action)
                        }
                        ControlAction::PickTumbler { .. }
                            if matches!(node.kind, ItemKind::Tumbler | ItemKind::PathView) =>
                        {
                            item.tumbler.as_ref().and_then(|wheel| {
                                wheel
                                    .rows
                                    .iter()
                                    .find(|entry| entry.action() == action)
                                    .map(|entry| entry.bounds.intersect(item.bounds))
                            })
                        }
                        ControlAction::SubmitSearch | ControlAction::ClearSearch
                            if node.kind == ItemKind::SearchField =>
                        {
                            xrack_layout::SearchGeometry::for_layout(item)
                                .actions(node)
                                .find_map(|(rect, candidate)| (candidate == action).then_some(rect))
                        }
                        ControlAction::SwipeDelegate(_) if node.kind == ItemKind::SwipeDelegate => {
                            item.swipe_delegate
                                .as_deref()
                                .and_then(xrack_layout::SwipeDelegateGeometry::toggle)
                                .and_then(|(rect, candidate)| (candidate == action).then_some(rect))
                        }
                        _ => None,
                    }
                    .is_some_and(|rect| {
                        let rect = rect.intersect(item.clip);
                        rect.width > 0.0 && rect.height > 0.0
                    })
                {
                    self.input.accessibility_focus(target.clone());
                    self.apply_control(ControlInput {
                        path: target.path,
                        action,
                    });
                }
            }
            Route::Choice {
                target,
                session,
                index,
                value,
                record,
            } => {
                if self.input.choice_is_open_for(&target.path)
                    && let Some(menu) = self.input.choice_menu(self.frame.scene(), layout)
                    && menu.session() == session
                    && let Some(offset) = index.checked_sub(menu.first)
                    && menu.rows.get(offset) == Some(&value)
                    && xrack_runtime::choice_identity(node, index)
                        .is_some_and(|current| current.record == record)
                {
                    match request.action {
                        AccessibleAction::Click if menu.row_enabled(offset) => {
                            self.input.dismiss_choice();
                            if node.kind != ItemKind::SearchField {
                                self.input.editor = None;
                            }
                            self.apply_control(ControlInput {
                                path: target.path,
                                action: ControlAction::Select(index),
                            });
                        }
                        #[cfg(target_os = "ios")]
                        AccessibleAction::ScrollUp | AccessibleAction::ScrollDown => {
                            if self.input.choice_page(
                                self.frame.scene(),
                                layout,
                                request.action == AccessibleAction::ScrollUp,
                            ) {
                                self.update_editor();
                                if let Some(layout) = self.frame.layout()
                                    && let Some(menu) =
                                        self.input.choice_menu(self.frame.scene(), layout)
                                    && menu.session() == session
                                {
                                    ios::announce_accessibility_scroll(&format!(
                                        "Options {} to {} of {}",
                                        menu.first + 1,
                                        menu.first + menu.rows.len(),
                                        menu.row_count(),
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Route::Element {
                target,
                kind,
                standard_kind,
            } if kind == node.kind && standard_kind == node.standard_button_kind() => match request
                .action
            {
                AccessibleAction::Focus => {
                    self.input.focus_target(self.frame.scene(), layout, target);
                    self.update_editor();
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::CustomAction if kind == ItemKind::SwipeDelegate => {
                    if let Some(ActionData::CustomAction(id)) = request.data
                        && let Some((_, side, _)) = accessibility::SWIPE_DELEGATE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                        && let Some(action) = self.input.swipe_delegate_accessibility_side(
                            self.frame.scene(),
                            layout,
                            &target,
                            *side,
                        )
                    {
                        self.input.accessibility_focus(target);
                        self.apply_control(action);
                    }
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::CustomAction
                    if matches!(kind, ItemKind::Tab | ItemKind::TabButton) =>
                {
                    if let Some(row) = target.row_key
                        && let Some(ActionData::CustomAction(id)) = request.data
                        && let Some((_, direction, _)) = accessibility::TAB_MOVE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                        && let Some(action) = self
                            .input
                            .tab_move_target(self.frame.scene(), layout, &target, *direction)
                            .flatten()
                    {
                        self.apply_accessible_layout_change(
                            action,
                            |input, scene, layout, path| {
                                let Some((bar, item)) =
                                    scene.interactive_at_path(path).zip(layout.at_path(path))
                                else {
                                    return false;
                                };
                                bar.children
                                    .iter()
                                    .position(|tab| tab.row_key == Some(row))
                                    .is_some_and(|index| input.reveal_tab(bar, item, path, index))
                            },
                        );
                    }
                }
                #[cfg(target_os = "android")]
                AccessibleAction::CustomAction => {
                    if self.input.focused.as_ref() == Some(&target)
                        && let Some(ActionData::CustomAction(id)) = request.data
                        && let Some(shortcut) = android::accessibility::clipboard_shortcut(id)
                    {
                        self.finish_committed_suggestion();
                        self.request_clipboard(shortcut);
                    }
                }
                AccessibleAction::Expand | AccessibleAction::Collapse
                    if kind == ItemKind::Expander =>
                {
                    let expanded = request.action == AccessibleAction::Expand;
                    let path = target.path.clone();
                    self.input.accessibility_focus(target);
                    self.apply_control(ControlInput {
                        path,
                        action: ControlAction::Expander(expanded),
                    });
                }
                AccessibleAction::Expand | AccessibleAction::Collapse
                    if kind == ItemKind::ListRow =>
                {
                    if let Some(action) = self.input.tree_row_expansion(
                        self.frame.scene(),
                        layout,
                        &target,
                        request.action == AccessibleAction::Expand,
                    ) {
                        self.input.accessibility_focus(target);
                        self.apply_control(action);
                    }
                }
                AccessibleAction::Expand | AccessibleAction::Collapse
                    if kind == ItemKind::SwipeDelegate =>
                {
                    let expand = request.action == AccessibleAction::Expand;
                    if let Some(action) = self.input.swipe_delegate_accessibility(
                        self.frame.scene(),
                        layout,
                        &target,
                        expand,
                    ) {
                        self.input.accessibility_focus(target);
                        self.apply_control(action);
                    }
                }
                AccessibleAction::Click if kind == ItemKind::DelayButton => {
                    if let Some(action) = self.input.accessibility_delay_click(
                        self.frame.scene(),
                        layout,
                        target,
                        Instant::now(),
                    ) {
                        self.apply_control(action);
                    } else {
                        self.update_editor();
                    }
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::CustomAction => {
                    let Some(ActionData::CustomAction(id)) = request.data else {
                        return;
                    };
                    if let Some((_, command, _)) = accessibility::IOS_TEXT_ACTIONS
                        .iter()
                        .find(|action| action.0 == id)
                    {
                        if self.ios_application_active
                            && self.input.focused.as_ref() == Some(&target)
                            && accessibility_text::IosTextActions::focused(
                                self.frame.scene(),
                                &self.input,
                            )
                            .is_some_and(|actions| actions.allows(*command))
                        {
                            if self.run_text_command(*command) {
                                self.refresh_scene();
                            } else {
                                self.update_editor();
                            }
                        }
                    } else if xrack_runtime::editable_table_cell(node) {
                        let editing = self.input.table_cell_editing(&target.path);
                        match id {
                            accessibility::EDIT_CELL_ACTION => {
                                if self.input.begin_accessible_table_edit(
                                    self.frame.scene(),
                                    layout,
                                    target,
                                ) {
                                    self.update_editor();
                                }
                            }
                            accessibility::SAVE_CELL_ACTION if editing => {
                                self.commit_table_edit();
                            }
                            accessibility::CANCEL_CELL_ACTION if editing => {
                                self.cancel_table_edit()
                            }
                            _ => {}
                        }
                    }
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::Click if accessibility::supports_ios_edit_activation(node) => {
                    if self.input.focused.as_ref() != Some(&target) {
                        self.commit_spin();
                    }
                    let Some(layout) = self.frame.layout() else {
                        return;
                    };
                    if !target
                        .node_in(self.frame.scene())
                        .is_some_and(accessibility::supports_ios_edit_activation)
                    {
                        return;
                    }
                    self.input
                        .focus_target(self.frame.scene(), layout, target.clone());
                    if self.input.focused.as_ref() == Some(&target)
                        && let Some(state) = &mut self.state
                    {
                        state.ios_keyboard_dismissed_focus = None;
                        state.ios_spin_step_focus = None;
                    }
                    self.update_editor();
                }
                AccessibleAction::Click if accessibility::supports_click(node) => {
                    if node.boolean("focus-on-click", true) {
                        let focus = target
                            .path
                            .split_last()
                            .filter(|(_, parent)| {
                                kind == ItemKind::ListRow
                                    && self
                                        .frame
                                        .scene()
                                        .at_path(parent)
                                        .is_some_and(|node| node.kind == ItemKind::GridView)
                            })
                            .and_then(|(_, parent)| {
                                self.input
                                    .accessibility_target(self.frame.scene(), layout, parent)
                            })
                            .unwrap_or_else(|| target.clone());
                        self.input.accessibility_focus(focus);
                    }
                    if kind == ItemKind::ComboBox {
                        if self.input.choice_is_open_for(&target.path) {
                            self.input.dismiss_choice();
                        } else {
                            self.input.open_choice(self.frame.scene(), layout, target);
                        }
                        self.update_editor();
                    } else {
                        self.activate(
                            Some(target),
                            xrack_runtime::action_trace::Origin::Accessibility,
                        );
                    }
                }
                AccessibleAction::SetValue if accessibility::supports_text_value(node) => {
                    if let Some(ActionData::Value(value)) = request.data {
                        if node.table_cell_editor.is_some()
                            && !self.input.table_cell_editing(&target.path)
                        {
                            let original = node.text("text").unwrap_or_default();
                            if self.component.commit_table_cell(
                                self.frame.scene(),
                                &target.path,
                                original,
                                value.into(),
                            ) {
                                self.refresh_scene();
                            }
                        } else {
                            self.input.accessibility_focus(target);
                            self.edit_text_from(EditAction::ReplaceAll(&value), EditSource::Atomic);
                        }
                    }
                }
                AccessibleAction::SetTextSelection
                    if target.focusable
                        && (accessibility_text::supports_ranges(node)
                            || self.input.table_cell_editing(&target.path))
                        && self
                            .input
                            .editor
                            .as_ref()
                            .is_none_or(|edit| edit.preedit.is_empty()) =>
                {
                    let value =
                        accessibility_text::accessible_text_value(node, &self.input, &target.path)
                            .into_owned();
                    if let Some(ActionData::SetTextSelection(selection)) = request.data
                        && let Some((anchor, focus)) = self.state.as_ref().and_then(|state| {
                            state
                                .projection
                                .text_selection(request.target_node, selection, &value)
                        })
                    {
                        self.pending_clipboard = None;
                        self.input.accessibility_focus(target);
                        self.input.break_text_edit_group();
                        self.input
                            .editor
                            .get_or_insert_with(|| xrack_layout::TextEdit::at_end(&value))
                            .set_selection(&value, anchor, focus);
                        self.update_editor();
                    }
                }
                AccessibleAction::SetValue
                    if node.kind == ItemKind::DoubleSpinBox && spin_editable(node) =>
                {
                    let value = match request.data {
                        Some(ActionData::NumericValue(value)) => SpinDecimal::new(value),
                        Some(ActionData::Value(text)) => {
                            SpinDecimal::parse(&text, decimal_separator(node))
                        }
                        _ => None,
                    };
                    if let Some(value) = value {
                        self.input.accessibility_focus(target.clone());
                        self.apply_control(ControlInput {
                            path: target.path,
                            action: ControlAction::Spin(SpinAction::CommitDecimal(value)),
                        });
                    }
                }
                AccessibleAction::ShowContextMenu
                    if target.focusable
                        && self.input.supports_context_menu(
                            self.frame.scene(),
                            layout,
                            &target,
                        ) =>
                {
                    self.input.accessibility_focus(target);
                    self.input
                        .open_context_menu(self.frame.scene(), layout, true);
                    self.pending_clipboard = None;
                    self.update_editor();
                }
                AccessibleAction::SetValue
                    if matches!(
                        kind,
                        ItemKind::Slider | ItemKind::Dial | ItemKind::RangeThumb
                    ) =>
                {
                    let value = match request.data {
                        Some(ActionData::NumericValue(value)) => Some(value),
                        Some(ActionData::Value(text)) => text.parse::<f64>().ok(),
                        _ => None,
                    };
                    if let Some(value) = value.filter(|value| value.is_finite()) {
                        self.adjust_range(RangeInput {
                            path: target.path,
                            action: RangeAction::SetValue(value),
                        });
                    }
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if matches!(
                        kind,
                        ItemKind::Slider | ItemKind::Dial | ItemKind::RangeThumb
                    ) =>
                {
                    self.adjust_range(RangeInput {
                        path: target.path,
                        action: if request.action == AccessibleAction::Increment {
                            RangeAction::Increase
                        } else {
                            RangeAction::Decrease
                        },
                    });
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if matches!(kind, ItemKind::Tumbler | ItemKind::PathView) =>
                {
                    let wheel = xrack_runtime::Tumbler::from_node(node);
                    let delta = if request.action == AccessibleAction::Increment {
                        1
                    } else {
                        -1
                    };
                    if let Some(action) = wheel.step(delta).and_then(|index| wheel.select(index)) {
                        self.apply_control(ControlInput {
                            path: target.path,
                            action,
                        });
                    }
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if kind == ItemKind::PageIndicator =>
                {
                    if let Some(index) = xrack_runtime::page_indicator_step(
                        node,
                        request.action == AccessibleAction::Increment,
                    ) {
                        self.apply_control(ControlInput {
                            path: target.path,
                            action: ControlAction::Select(index),
                        });
                    }
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if is_spin_box(kind) && !node.text_read_only() =>
                {
                    self.apply_control(ControlInput {
                        path: target.path,
                        action: ControlAction::Spin(
                            if request.action == AccessibleAction::Increment {
                                SpinAction::Increase
                            } else {
                                SpinAction::Decrease
                            },
                        ),
                    });
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::ScrollUp
                | AccessibleAction::ScrollDown
                | AccessibleAction::ScrollLeft
                | AccessibleAction::ScrollRight
                    if kind == ItemKind::SwipeView =>
                {
                    if let Some(index) = layout.at_path(&target.path).and_then(|item| {
                        accessibility::swipe_scroll_selection(request.action, node, item)
                    }) {
                        let announcement =
                            ios::ScrollAnnouncement::page(target.clone(), node, index);
                        self.apply_control(ControlInput {
                            path: target.path,
                            action: ControlAction::Select(index),
                        });
                        if let Some(state) = &mut self.state {
                            state.ios_scroll_announcement = announcement;
                        }
                    }
                }
                AccessibleAction::ScrollUp
                | AccessibleAction::ScrollDown
                | AccessibleAction::ScrollLeft
                | AccessibleAction::ScrollRight
                | AccessibleAction::SetScrollOffset
                | AccessibleAction::SetValue
                | AccessibleAction::Increment
                | AccessibleAction::Decrement => {
                    if kind == ItemKind::ScrollBar && node.scroll_target().is_none() {
                        if let Some(action) = accessibility::requested_standalone_scroll(
                            request.action,
                            request.data.as_ref(),
                            node,
                        ) {
                            self.adjust_range(RangeInput {
                                path: target.path,
                                action,
                            });
                        }
                        return;
                    }
                    let Some(item) = layout.at_path(&target.path) else {
                        return;
                    };
                    let scale = self
                        .state
                        .as_ref()
                        .map_or(1.0, |state| state.window.scale_factor());
                    let offsets = accessibility::requested_scroll(
                        request.action,
                        request.data.as_ref(),
                        node,
                        item,
                        scale,
                    );
                    let mut moved = false;
                    for (axis, offset) in [Orientation::Horizontal, Orientation::Vertical]
                        .into_iter()
                        .zip(offsets)
                    {
                        if let Some(offset) = offset {
                            moved |= self.input.accessibility_scroll_to(
                                layout,
                                &target.path,
                                axis,
                                offset,
                            );
                        }
                    }
                    if moved {
                        #[cfg(target_os = "ios")]
                        if let Some(announcement) =
                            ios::ScrollAnnouncement::viewport(&target, item, request.action)
                            && let Some(state) = &mut self.state
                        {
                            state.ios_scroll_announcement = Some(announcement);
                            state.projection.follow_ios_list_scroll(
                                request.target_node,
                                request.action,
                                item,
                            );
                        }
                        self.relayout_with_caret(false);
                    }
                }
                _ => {}
            },
            _ => {}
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
    fn prepare_frame(&mut self, elapsed: Duration) -> bool {
        if self.frame_profiler.is_none() {
            return self.prepare_frame_inner(elapsed);
        }
        let mut prepared = false;
        let sample = xrack_runtime::update_profile::measure(|| {
            prepared = self.prepare_frame_inner(elapsed);
        });
        if let Some((profiler, sample)) = self.frame_profiler.as_mut().zip(sample) {
            profiler.preparation.add((&sample).into());
        }
        prepared
    }

    fn prepare_frame_inner(&mut self, elapsed: Duration) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        let viewport = state.viewport();
        #[cfg(target_os = "ios")]
        let (geometry, occlusion) = state.ios_content_geometry();
        #[cfg(target_os = "android")]
        let geometry = android_window_geometry(&state.window, state.android_insets);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let geometry = xrack_runtime::WindowGeometry {
            size: [f64::from(viewport.width), f64::from(viewport.height)],
            ..Default::default()
        };
        if state.window_geometry != geometry {
            self.component.publish_window_geometry(geometry);
            self.sync_base_scene();
        }
        let Some(state) = &mut self.state else {
            return false;
        };
        state.window_geometry = geometry;
        #[cfg(target_os = "ios")]
        {
            state.ios_keyboard_occlusion = occlusion;
        }
        #[cfg(target_os = "ios")]
        let previous_insets = state.safe_area;
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let insets = {
            let insets = geometry.content_insets;
            if insets != state.safe_area {
                state.safe_area = insets;
                state.frame = FrameCache::default();
            }
            insets
        };
        let base = self.transition.sample_shared(&self.base_scene, elapsed);
        if self.frame.layout().is_none() {
            state
                .renderer
                .prepare_window_text_pipelines(&base, state.config.format);
        }
        #[cfg(target_os = "ios")]
        let resized_base = self.frame.layout().and_then(|layout| {
            (previous_insets != insets
                || viewport != Size::new(layout.bounds.width, layout.bounds.height))
            .then(|| base.clone())
        });
        #[cfg(target_os = "ios")]
        let floating_keyboard = state.ios_keyboard_occlusion.floating();
        #[cfg(target_os = "ios")]
        self.input.set_floating_keyboard(floating_keyboard);
        #[cfg(target_os = "ios")]
        let floating_base = (floating_keyboard.is_some()
            || self.input.keyboard_avoidance().is_some())
        .then(|| base.clone());
        let elastic_input = self
            .input
            .has_overscroll()
            .then(|| (base.clone(), self.input.overscroll_frame()));
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let direction = state.system_layout_direction;
        let prepare_base = |base| {
            #[cfg(any(target_os = "ios", target_os = "android"))]
            let base = inset_content(base, insets);
            #[cfg(any(target_os = "ios", target_os = "android"))]
            let base = xrack_layout::apply_system_layout_direction(base, direction);
            base
        };
        let mut frame =
            state
                .frame
                .prepare_reusing(base, viewport, &self.input, |base, previous| {
                    state.renderer.prepare_scene_recycling(
                        &self.component,
                        prepare_base(base),
                        viewport,
                        &self.input,
                        previous,
                    )
                });
        let (mut scene, mut layout) = frame.parts();
        #[cfg(target_os = "ios")]
        if let Some(base) = floating_base {
            let caret = floating_keyboard.and_then(|_| {
                state
                    .renderer
                    .text
                    .visible_multiline_caret_rect(&self.input, scene, layout)
            });
            if self
                .input
                .avoid_floating_keyboard(scene, layout, floating_keyboard, caret)
            {
                frame =
                    state
                        .frame
                        .prepare_reusing(base, viewport, &self.input, |base, previous| {
                            state.renderer.prepare_scene_recycling(
                                &self.component,
                                prepare_base(base),
                                viewport,
                                &self.input,
                                previous,
                            )
                        });
                (scene, layout) = frame.parts();
            }
        }
        if self
            .frame
            .layout()
            .is_some_and(|previous| Rc::ptr_eq(previous, layout))
        {
            let cancelled = self.scale_rotate.reconcile(&scale_rotate::Context {
                scene,
                layout,
                input: &self.input,
            });
            let previous = self.frame.replace(frame);
            let swiped = self.flush_swipe_events(Some(&previous));
            if let Some(event) = cancelled {
                self.dispatch_scale_rotate(&previous, event);
                return true;
            }
            return swiped;
        }
        // A docked keyboard can clip the editor's old location completely.
        // Reveal it in the new viewport before focus reconciliation.
        #[cfg(target_os = "ios")]
        if let Some(base) = resized_base
            && self.input.reveal_focused_editor(scene, layout)
        {
            frame = state
                .frame
                .prepare_reusing(base, viewport, &self.input, |base, previous| {
                    state.renderer.prepare_scene_recycling(
                        &self.component,
                        prepare_base(base),
                        viewport,
                        &self.input,
                        previous,
                    )
                });
            (scene, layout) = frame.parts();
        }
        #[cfg(target_os = "ios")]
        let native_editor = self
            .input
            .focused
            .as_ref()
            .filter(|target| {
                self.ios_application_active
                    && state.ios_keyboard_dismissed_focus.as_ref() != Some(*target)
                    && state
                        .ios_text
                        .as_ref()
                        .is_some_and(|native| native.retains_focus(target))
            })
            .cloned();
        #[cfg(not(target_os = "ios"))]
        let native_editor = None;
        self.update_page_transitions(scene, layout, Instant::now());
        self.input.reconcile_frame(&frame, native_editor.as_ref());
        if let Some((base, offsets)) = elastic_input
            && offsets != self.input.overscroll_frame()
        {
            let Some(state) = self.state.as_mut() else {
                return false;
            };
            frame = state
                .frame
                .prepare_reusing(base, viewport, &self.input, |base, previous| {
                    state.renderer.prepare_scene_recycling(
                        &self.component,
                        prepare_base(base),
                        viewport,
                        &self.input,
                        previous,
                    )
                });
            (scene, layout) = frame.parts();
            self.input.reconcile_frame(&frame, native_editor.as_ref());
        }
        let requested = self.requested_drag_action();
        let drag = self.input.reconcile_drag(scene, layout, requested);
        let files = self.input.reconcile_file_drag(scene, layout);
        let cancelled_gesture = self
            .scale_rotate
            .reconcile(&scale_rotate::Context {
                scene,
                layout,
                input: &self.input,
            })
            .map(|event| (self.frame.scene().clone(), event));
        if self.scroll_requests.is_empty() {
            self.viewport_observers.sync_frame(&frame);
        }
        if let Some(state) = &self.state {
            self.web_views
                .sync(scene, layout, &self.input, state.window.scale_factor());
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.file_drags
                .sync(&state.window, scene, layout, &self.input);
        }
        #[cfg(target_os = "android")]
        let first_frame = self.frame.prepared().is_none();
        let previous = self.frame.replace(frame);
        self.flush_swipe_events(Some(&previous));
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.install_file_drop();
        #[cfg(target_os = "android")]
        self.sync_android_file_drop(first_frame || !Rc::ptr_eq(&previous, self.frame.scene()));
        self.dispatch_drag(drag);
        self.dispatch_drag(files);
        if let Some((previous, event)) = cancelled_gesture {
            self.dispatch_scale_rotate(&previous, event);
        }
        self.sync_window_effects(Instant::now());
        true
    }

    fn update_page_transitions(&mut self, scene: &Node, layout: &LayoutNode, now: Instant) {
        if !self.reduce_motion
            && let Some(previous) = self.frame.layout()
        {
            self.stack_transitions.update_with_input(
                (self.frame.scene(), previous),
                (scene, layout),
                now,
                Some(&self.input),
            );
            self.input.sync_stack_transitions(&self.stack_transitions);
        }
    }

    #[cfg(target_os = "ios")]
    fn sync_ios_appearance(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let appearance = ios::system_appearance(&state.window);
        let direction_changed = state.system_layout_direction != appearance.layout_direction;
        state.system_layout_direction = appearance.layout_direction;
        let layout_changed = direction_changed && self.base_scene.layout_direction().is_none();
        if layout_changed {
            state.frame = FrameCache::default();
        }
        self.update_system_appearance(appearance.scheme, Some(appearance.increased_contrast));
        if layout_changed && self.frame.layout().is_some() {
            self.relayout();
        }
    }

    #[cfg(target_os = "android")]
    fn update_android_appearance(
        &mut self,
        appearance: EmbeddedAppearance,
        font_scale: Option<xrack_layout::FontScale>,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let direction_changed = state.system_layout_direction != appearance.layout_direction;
        state.system_layout_direction = appearance.layout_direction;
        let scale_changed = match font_scale {
            Some(scale) => state.renderer.set_font_scale(scale),
            None => state.renderer.set_text_scale(appearance.text_scale),
        };
        let weight_changed = state.renderer.set_system_bold_text(appearance.bold_text);
        let layout_changed = scale_changed
            || weight_changed
            || direction_changed && self.base_scene.layout_direction().is_none();
        if layout_changed {
            state.frame = FrameCache::default();
        }
        let motion_changed = self.set_reduce_motion(appearance.reduce_motion);
        self.update_system_appearance(appearance.color_scheme, Some(appearance.increased_contrast));
        if layout_changed || motion_changed {
            self.relayout();
        }
    }

    fn update_system_appearance(&mut self, scheme: ColorScheme, increased_contrast: Option<bool>) {
        let Some(state) = &mut self.state else {
            return;
        };
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let direction = state.system_layout_direction;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let direction = xrack_runtime::LayoutDirection::LeftToRight;
        self.system_appearance
            .update_traits(scheme, direction, increased_contrast);
        let scheme_changed = state.renderer.set_system_color_scheme(scheme);
        let contrast_changed = increased_contrast
            .is_some_and(|increased| state.renderer.set_system_increased_contrast(increased));
        if contrast_changed
            || scheme_changed && self.base_scene.color_scheme() == Some(ColorScheme::System)
        {
            state.window.request_redraw();
        }
        let host_updated = self.publish_system_color_scheme(scheme);
        if (host_updated || self.component.scene_dirty()) && self.frame.layout().is_some() {
            self.refresh_after_update(false);
        }
    }

    fn publish_system_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        if self.system_color_scheme.replace(scheme) == Some(scheme) {
            return false;
        }
        let Some(handler) = &mut self.system_color_scheme_handler else {
            return false;
        };
        handler(&mut self.component, scheme);
        true
    }

    #[cfg(target_os = "ios")]
    fn sync_ios_accessibility_preferences(&mut self) -> bool {
        let reduced = self.set_reduce_motion(ios::reduce_motion());
        let text_changed = self.state.as_mut().is_some_and(|state| {
            let labels_changed = state
                .renderer
                .set_system_switch_labels(ios::switch_labels());
            let shapes_changed = state
                .renderer
                .set_system_button_shapes(ios::button_shapes());
            let differentiation_changed = state
                .renderer
                .set_system_differentiate_without_color(ios::differentiate_without_color());
            if labels_changed || shapes_changed || differentiation_changed {
                state.window.request_redraw();
            }
            let scale_changed = state.renderer.set_text_scale(ios::text_scale());
            let weight_changed = state.renderer.set_system_bold_text(ios::bold_text());
            if scale_changed || weight_changed {
                state.frame = FrameCache::default();
                true
            } else {
                false
            }
        });
        reduced || text_changed
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    fn set_reduce_motion(&mut self, reduced: bool) -> bool {
        if self.reduce_motion == reduced {
            return false;
        }
        self.reduce_motion = reduced;
        self.system_appearance.set_reduce_motion(reduced);
        self.input.set_reduce_motion(reduced);
        if reduced {
            self.input.set_system_back_offset(None);
            self.transition = SceneTransition::default();
            self.animation_wake = None;
            self.stack_transitions = StackTransitions::default();
            if self.input.sync_stack_transitions(&self.stack_transitions)
                && let Some(layout) = self.frame.layout()
            {
                self.input.reconcile(self.frame.scene(), layout);
            }
        }
        true
    }

    fn relayout(&mut self) {
        self.relayout_with_caret(true);
    }

    fn relayout_with_caret(&mut self, follow_caret: bool) {
        self.prepare_frame(self.transition_epoch.elapsed());
        self.layout_changed(follow_caret);
    }

    fn layout_changed(&mut self, follow_caret: bool) {
        self.refresh_editor(follow_caret);
    }

    fn update_pointer_cursor(&self) {
        #[cfg(not(target_os = "android"))]
        {
            let Some(state) = &self.state else {
                return;
            };
            #[cfg(target_os = "ios")]
            let cursor = if self.hover_pointer.is_some() {
                self.pointer_cursor()
            } else {
                CursorIcon::Default
            };
            #[cfg(not(target_os = "ios"))]
            let cursor = self.pointer_cursor();
            if state.applied_cursor.get() != Some(cursor) {
                #[cfg(target_os = "ios")]
                if let Some(pointer) = &state.ios_pointer {
                    pointer.set_cursor(cursor);
                }
                #[cfg(not(target_os = "ios"))]
                state.window.set_cursor(cursor);
                state.applied_cursor.set(Some(cursor));
            }
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    fn pointer_cursor(&self) -> CursorIcon {
        if let Some(action) = self.input.drag_action() {
            match action {
                DragAction::None => CursorIcon::NoDrop,
                DragAction::Copy => CursorIcon::Copy,
                DragAction::Move => CursorIcon::Move,
                DragAction::Link => CursorIcon::Alias,
            }
        } else if let Some(orientation) = self.input.split_orientation(self.frame.scene()) {
            match orientation {
                Orientation::Horizontal => CursorIcon::ColResize,
                Orientation::Vertical => CursorIcon::RowResize,
            }
        } else if self.input.table_row_resize_cursor() {
            CursorIcon::RowResize
        } else if self.input.table_resize_cursor() {
            CursorIcon::ColResize
        } else if let Some(edge) = self.window_resize_cursor() {
            resize_direction(edge).into()
        } else if self.input.menu_open() || self.input.choice_open() {
            CursorIcon::Default
        } else {
            let hit = self.input.hovered.as_ref().and_then(|target| {
                if self
                    .frame
                    .layout()
                    .is_some_and(|layout| !self.input.allows_popup(layout, &target.path))
                {
                    return None;
                }
                let node = self.frame.scene().interactive_at_path(&target.path)?;
                (self.frame.scene().row_key_at(&target.path) == target.row_key)
                    .then_some((target, node))
            });
            if self.hover_pointer.is_some() {
                let direct = hit
                    .filter(|(_, node)| node.kind != ItemKind::TouchArea)
                    .and_then(|(_, node)| native_cursor_shape(node.cursor_shape()));
                if let Some(cursor) =
                    direct.or_else(|| native_cursor_shape(self.hover_observers.cursor_shape()))
                {
                    return cursor;
                }
            }
            match hit {
                Some((_, node)) if node.kind == ItemKind::ColorPlane => CursorIcon::Crosshair,
                Some((target, node)) if self.pointer_over_text(target, node) => CursorIcon::Text,
                Some(_) => CursorIcon::Pointer,
                None => CursorIcon::Default,
            }
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    fn pointer_over_text(&self, target: &Target, node: &Node) -> bool {
        if !(self.input.is_text_editor(node, target) || spin_editable(node)) {
            return false;
        }
        if !matches!(
            node.kind,
            ItemKind::ComboBox
                | ItemKind::SearchField
                | ItemKind::SpinBox
                | ItemKind::DoubleSpinBox
        ) {
            return true;
        }
        let Some((item, point)) = self
            .frame
            .layout()
            .and_then(|layout| layout.at_path(&target.path))
            .zip(self.input.pointer_position())
        else {
            return false;
        };
        let entry = match node.kind {
            ItemKind::ComboBox => {
                ComboGeometry::for_control(node, item.bounds, item.layout_direction).entry
            }
            ItemKind::SearchField => xrack_layout::SearchGeometry::for_layout(item).entry,
            _ => SpinGeometry::for_layout(item, node).text,
        };
        item.map_from_window(point)
            .is_some_and(|point| entry.contains(point))
    }

    fn window_resize_cursor(&self) -> Option<xrack_layout::WindowResizeEdge> {
        let state = self.state.as_ref()?;
        #[cfg(target_os = "macos")]
        if let Some(drag) = &state.resize_drag {
            return Some(drag.edge());
        }
        if state.presentation.observed().maximized
            || state.presentation.observed().full_screen
            || state.is_native_full_screen()
            || state.presentation.is_switching_full_screen()
        {
            return None;
        }
        self.input
            .window_resize_edge(self.frame.scene(), self.frame.layout()?)
    }

    fn dismiss_tooltip(&mut self) -> bool {
        let visible = self.input.dismiss_tooltip();
        if visible && let Some(state) = &self.state {
            state.window.request_redraw();
        }
        visible
    }
    fn activate(&mut self, target: Option<Target>, origin: xrack_runtime::action_trace::Origin) {
        self.activate_with_double_click(target, None, origin);
    }

    fn activate_with_double_click(
        &mut self,
        mut target: Option<Target>,
        double_click: Option<PointerHandle>,
        origin: xrack_runtime::action_trace::Origin,
    ) {
        let touch = origin == xrack_runtime::action_trace::Origin::Touch;
        if self.flush_button_press_events() {
            self.refresh_scene();
            target = target.filter(|target| {
                self.frame.layout().is_some_and(|layout| {
                    self.input
                        .accessibility_target(self.frame.scene(), layout, &target.path)
                        .as_ref()
                        == Some(target)
                })
            });
        }
        if let (Some(delegate_target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(selection) =
                self.input
                    .list_item_delegate_selection(self.frame.scene(), layout, delegate_target)
        {
            let row = delegate_target.row_key;
            let view = selection.path.clone();
            let operation = self.row_selection(false);
            let selection = selection.with_row_selection(self.frame.scene(), operation);
            let selection_only = operation != RowSelection::Replace
                && matches!(selection.action, ControlAction::TableSelection(_));
            self.apply_control(selection);
            if selection_only {
                return;
            }
            let resolved = row.zip(self.frame.layout()).and_then(|(row, layout)| {
                self.input
                    .resolve_item_delegate(self.frame.scene(), layout, &view, row)
            });
            if resolved.is_none() {
                return;
            }
            // Selecting a partially visible row can move it to a different slot.
            target = resolved;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(selection) = self.input.table_delegate_selection(
                self.frame.scene(),
                layout,
                target,
                self.row_selection(false),
            )
        {
            self.apply_control(selection);
            // A selection handler can sort, replace, or remove the clicked row.
            if self.frame.scene().row_key_at(&target.path) != target.row_key {
                return;
            }
        }
        if let Some(target) = target
            .as_ref()
            .filter(|target| target.text_link_index().is_some())
        {
            if let Some(action) = self.frame.layout().and_then(|layout| {
                self.input
                    .text_link_activation(self.frame.scene(), layout, target)
            }) {
                self.apply_control(action);
            }
            return;
        }
        if let Some(target) = &target
            && let Some(node) = self.frame.scene().interactive_at_path(&target.path)
            && node.kind == ItemKind::DelayButton
        {
            if node.boolean("checked", false) {
                self.apply_control(ControlInput {
                    path: target.path.clone(),
                    action: ControlAction::DelayButton(false),
                });
            }
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && self.input.open_menu_bar_with_touch(
                self.frame.scene(),
                layout,
                target.clone(),
                touch,
            )
        {
            self.pending_clipboard = None;
            self.update_editor();
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self
                .input
                .calendar_activate(self.frame.scene(), layout, target)
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self.input.dialog_button(self.frame.scene(), layout, target)
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self
                .input
                .tree_pointer_action(self.frame.scene(), layout, target)
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self.input.select_group_option_with_selection(
                self.frame.scene(),
                layout,
                target,
                self.row_selection(false),
            )
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && self
                .input
                .open_choice_at_pointer(self.frame.scene(), layout, target.clone())
        {
            self.update_editor();
            return;
        }
        let mut dispatched = false;
        if let Some(target) = target {
            let node = self.frame_profiler.as_ref().and_then(|profiler| {
                let node = match self.frame.prepared() {
                    Some(frame) => frame.resolve_target(&target).map(|item| item.node),
                    None => target.node_in(self.frame.scene()),
                }?;
                Some((
                    profiler.actions.clone(),
                    node.clone(),
                    self.component.source_generation(),
                ))
            });
            let input_at = match origin {
                xrack_runtime::action_trace::Origin::Mouse
                | xrack_runtime::action_trace::Origin::Touch
                | xrack_runtime::action_trace::Origin::Keyboard => self.profile_input_at,
                _ => None,
            };
            let mut dispatch = || match self.frame.prepared() {
                Some(frame) => frame.dispatch(
                    &mut self.component,
                    &target,
                    xrack_runtime::RoutedEvent::Dispatch("clicked"),
                ),
                None => self
                    .component
                    .dispatch_at(self.frame.scene(), &target.path, "clicked"),
            };
            let clicked = if let Some((recorder, node, generation)) = node {
                recorder.dispatch_click(
                    &node,
                    target.row_key,
                    xrack_runtime::action_trace::Activation { origin, input_at },
                    generation,
                    dispatch,
                )
            } else {
                dispatch()
            };
            if clicked {
                self.refresh_scene();
                dispatched = true;
            }
            if let Some(handle) = double_click
                && target.node_in(self.frame.scene()).is_some()
                && self
                    .frame
                    .scene()
                    .interactive_at_path(&target.path)
                    .is_some_and(|node| node.pointer_handle().as_ref() == Some(&handle))
                && self
                    .component
                    .dispatch_at(self.frame.scene(), &target.path, "double-clicked")
            {
                self.refresh_scene();
                dispatched = true;
            }
        }
        if !dispatched && let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn dialog_key(&mut self, event: &KeyEvent) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        if event.logical_key != Key::Named(NamedKey::Escape)
            || self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return false;
        }
        if event.state == ElementState::Pressed
            && !event.repeat
            && let Some(action) = self.input.dismiss_focused_swipe(self.frame.scene(), layout)
        {
            self.apply_control(action);
            return true;
        }
        let action = self.input.dialog_escape(self.frame.scene(), layout);
        if layout.dialog_paths().is_empty() && action.is_none() {
            return false;
        }
        if event.state == ElementState::Pressed
            && !event.repeat
            && let Some(action) = action
        {
            self.apply_control(action);
        }
        true
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    fn accessibility_escape(&self) -> Option<AccessibilityEscape> {
        #[cfg(target_os = "ios")]
        let native_menu = self.ios_edit_menu_session();
        #[cfg(not(target_os = "ios"))]
        let native_menu = None;
        self.accessibility_escape_with_native_menu(native_menu)
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    fn accessibility_escape_with_native_menu(
        &self,
        native_menu: Option<u64>,
    ) -> Option<AccessibilityEscape> {
        let layout = self.frame.layout().map(Rc::as_ref)?;
        if let Some(session) = native_menu {
            return Some(AccessibilityEscape::NativeTextMenu(session));
        }
        if self.input.menu_open() {
            let panels = self.input.menu_panels(self.frame.scene(), layout);
            let panel = panels.last()?;
            return Some(AccessibilityEscape::Menu {
                session: panel.session(),
                path: panel.path().to_vec(),
            });
        }
        if self.input.choice_open() {
            return self
                .input
                .focused
                .as_ref()
                .filter(|target| self.input.choice_is_open_for(&target.path))
                .cloned()
                .map(AccessibilityEscape::Choice);
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return None;
        }
        if let Some(target) = self.input.focused.as_ref()
            && self.input.table_cell_editing(&target.path)
        {
            return Some(AccessibilityEscape::CellEdit(target.clone()));
        }
        let next = self
            .input
            .dialog_escape(self.frame.scene(), layout)
            .or_else(|| {
                if layout
                    .overlay_paths()
                    .iter()
                    .any(|path| self.input.allows_popup(layout, path))
                {
                    return None;
                }
                self.input.stack_back_in_window(self.frame.scene(), layout)
            })?;
        self.escape_control(next)
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    fn escape_control(&self, next: ControlInput) -> Option<AccessibilityEscape> {
        let node = self.frame.scene().at_path(&next.path)?;
        let row = self.frame.scene().row_key_at(&next.path);
        Some(AccessibilityEscape::Control {
            target: Target::from_node(next.path, node, false, row),
            action: next.action,
        })
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    fn perform_accessibility_escape(&mut self, request: AccessibilityEscape) {
        if self.accessibility_escape().as_ref() != Some(&request) {
            return;
        }
        let key = KeyEvent {
            logical_key: Key::Named(NamedKey::Escape),
            unmodified_key: Key::Named(NamedKey::Escape),
            text: None,
            state: ElementState::Pressed,
            repeat: false,
        };
        match request {
            AccessibilityEscape::NativeTextMenu(_session) => {
                #[cfg(target_os = "ios")]
                self.dismiss_ios_edit_menu(_session);
            }
            AccessibilityEscape::Menu { .. } => {
                self.menu_key(&key);
            }
            AccessibilityEscape::Choice(_) => {
                self.choice_key(&key);
            }
            AccessibilityEscape::CellEdit(_) => self.cancel_table_edit(),
            AccessibilityEscape::Control { target, action } => {
                self.apply_control(ControlInput {
                    path: target.path,
                    action,
                });
            }
        }
    }

    #[cfg(target_os = "ios")]
    fn ios_edit_menu_session(&self) -> Option<u64> {
        self.state.as_ref()?.ios_edit_menu.as_ref()?.session()
    }

    #[cfg(target_os = "ios")]
    fn dismiss_ios_edit_menu(&mut self, session: u64) {
        if let Some(menu) = self
            .state
            .as_ref()
            .and_then(|state| state.ios_edit_menu.as_ref())
            && menu.session() == Some(session)
        {
            menu.dismiss();
            self.update_accessibility();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn sync_permission_readiness(&self) {
        let ready = self.state.is_some() && self.focus_active;
        #[cfg(target_os = "ios")]
        let ready = ready && self.ios_application_active;
        self.permission_ready.send_if_modified(|previous| {
            if *previous == ready {
                return false;
            }
            *previous = ready;
            true
        });
    }

    fn refresh_scene(&mut self) {
        self.refresh_after_update(true);
    }

    fn refresh_dependencies(&mut self) {
        if let Some(state) = &self.state
            && self
                .frame
                .layout()
                .is_some_and(|layout| self.input.choice_artwork_dirty(self.frame.scene(), layout))
        {
            state.window.request_redraw();
        }
        if self.component.scene_dirty()
            || self.input.has_pending_swipe_events()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty()
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.frame.is_dirty())
        {
            self.refresh_after_update(false);
        }
    }

    fn refresh_after_update(&mut self, redraw_input: bool) {
        self.refresh_after_update_with_caret(redraw_input, true);
    }

    fn refresh_after_update_with_caret(&mut self, redraw_input: bool, follow_caret: bool) {
        self.prepare_after_update(redraw_input, follow_caret, Window::request_redraw);
    }

    fn prepare_after_update(
        &mut self,
        redraw_input: bool,
        follow_caret: bool,
        request_redraw: fn(&Window),
    ) -> bool {
        let needs_update = redraw_input
            || self.component.scene_dirty()
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.frame.is_dirty())
            || self.input.has_pending_swipe_events()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty();
        let inspector = self
            .component
            .window_inspector(&self.base_scene)
            .filter(|inspector| needs_update && inspector.profiling());
        let frame = self
            .frame_profiler
            .as_ref()
            .map(|profile| profile.next_frame());
        let mut redraw = false;
        let mut update = || {
            redraw = self.refresh_after_update_inner(redraw_input, follow_caret, request_redraw);
        };
        let preparation = if let Some(inspector) = inspector {
            inspector.measure_update_for_frame(frame, update)
        } else if let Some((window_id, frame)) = frame.filter(|_| needs_update) {
            xrack_runtime::frame_profile::measure_preparation(window_id, frame, update)
        } else {
            update();
            None
        };
        if let Some((profiler, preparation)) = self.frame_profiler.as_mut().zip(preparation) {
            profiler.preparation.add(preparation);
        }
        redraw
    }

    fn refresh_after_update_inner(
        &mut self,
        redraw_input: bool,
        follow_caret: bool,
        request_redraw: fn(&Window),
    ) -> bool {
        self.flush_swipe_events(None);
        let scene_changed = self.sync_base_scene();
        let redraw = self.prepare_frame(self.transition_epoch.elapsed())
            || scene_changed
            || redraw_input
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty();
        if redraw {
            // Reactive layout updates, including scroll position observers, can run
            // after manual scrolling. Only an input update should reveal the caret
            // through the surrounding viewports again.
            let reveal = match (follow_caret, redraw_input) {
                (false, _) => CaretFollow::None,
                (true, false) => CaretFollow::Editor,
                (true, true) => CaretFollow::Viewports,
            };
            self.refresh_editor_with_caret(reveal, request_redraw);
        }
        redraw
    }

    fn publish_viewport(&mut self) {
        let Some((handler, state)) = self.viewport_handler.as_mut().zip(self.state.as_ref()) else {
            return;
        };
        let size = state.viewport();
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let size = {
            let [left, top, right, bottom] = state.content_insets();
            Size::new(
                size.width - (left + right) as f32,
                size.height - (top + bottom) as f32,
            )
        };
        if size.width <= 0.0 || size.height <= 0.0 {
            return;
        }
        handler(
            &mut self.component,
            ViewportMetrics {
                logical_size: size,
                scale_factor: state.window.scale_factor(),
            },
        );
        self.sync_base_scene();
    }

    #[cfg(target_os = "ios")]
    fn advance_ios_keyboard_geometry(&mut self) {
        let Some(state) = &mut self.state else {
            return;
        };
        let Some(deadline) = state.ios_keyboard_deadline else {
            return;
        };
        if Instant::now() < deadline {
            state.request_display_frame(&mut self.animation_wake);
        } else {
            state.ios_keyboard_deadline = None;
        }
        let (geometry, occlusion) = state.ios_content_geometry();
        if geometry != state.window_geometry || occlusion != state.ios_keyboard_occlusion {
            self.publish_viewport();
            self.relayout();
        }
    }

    fn sync_base_scene(&mut self) -> bool {
        let target = self.component.render_shared();
        if Rc::ptr_eq(&self.base_scene, &target) {
            return false;
        }
        #[cfg(not(target_os = "android"))]
        let previous_width = self.base_scene.length("width");
        #[cfg(not(target_os = "android"))]
        let previous_height = self.base_scene.length("height");
        let was_visible = self.base_scene.boolean("visible", true);
        #[cfg(not(target_os = "android"))]
        let previous_chrome = WindowChrome::read(&self.base_scene);
        if !self.reduce_motion {
            self.transition
                .retarget(&self.base_scene, &target, self.transition_epoch.elapsed());
        }
        self.animation_wake = None;
        self.base_scene = target;
        if let Some(state) = &mut self.state {
            #[cfg(not(target_os = "android"))]
            state
                .window
                .set_title(self.base_scene.text("title").unwrap_or("XRack"));
            let visible = self.base_scene.boolean("visible", true);
            if visible != was_visible {
                state.set_visible(visible);
            }
            #[cfg(not(target_os = "android"))]
            {
                let chrome = WindowChrome::read(&self.base_scene);
                let width = self.base_scene.length("width");
                let height = self.base_scene.length("height");
                let size_changed = width != previous_width || height != previous_height;
                if chrome != previous_chrome || size_changed || !visible {
                    state.finish_client_resize();
                    self.input.cancel_window_move();
                }
                chrome.apply(previous_chrome, &state.window);
                let mut size = state
                    .window
                    .inner_size()
                    .to_logical::<f64>(state.window.scale_factor());
                if size_changed {
                    if width != previous_width
                        && let Some(width) = width.filter(|width| width.is_finite())
                    {
                        size.width = f64::from(width);
                    }
                    if height != previous_height
                        && let Some(height) = height.filter(|height| height.is_finite())
                    {
                        size.height = f64::from(height);
                    }
                    let _ = state.window.request_inner_size(chrome.constrain(size));
                }
            }
        }
        true
    }

    fn apply_window_presentation(&mut self, now: Instant) -> Option<Instant> {
        let state = self.state.as_mut()?;
        let commands = self.component.take_window_commands();
        #[cfg(target_os = "macos")]
        if commands.is_empty() && state.resize_drag.is_some() {
            return None;
        }
        if !commands.is_empty() {
            state.finish_client_resize();
            self.input.cancel_window_move();
        }
        let status = state.presentation.apply(&state.window, commands, now);
        self.component.publish_window_status(status);
        state.presentation.deadline(now)
    }

    fn update_editor(&mut self) {
        self.refresh_editor(true);
    }

    fn publish_focus(&mut self) {
        self.flush_button_press_events();
        let Some(frame) = self.frame.prepared() else {
            self.input.sync_editor(self.frame.scene());
            return;
        };
        self.focus_observers.publish_frame(
            &mut self.input,
            &mut self.component,
            frame,
            self.focus_active,
        );
        if (self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty())
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    fn publish_hover(&mut self) {
        let Some(layout) = self.frame.layout() else {
            return;
        };
        let pointer = self
            .hover_pointer
            .zip(self.state.as_ref())
            .map(|(position, state)| {
                let point = position.to_logical::<f32>(state.window.scale_factor());
                Point {
                    x: point.x,
                    y: point.y,
                }
            });
        self.viewport_observers.sync_scroll_activity(
            self.frame.scene(),
            layout,
            &self.input,
            Instant::now(),
        );
        let events = self
            .hover_observers
            .sync(&self.input, self.frame.scene(), layout, pointer);
        self.update_pointer_cursor();
        for event in events {
            event.apply(&mut self.component, self.frame.scene());
        }
        if (self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty())
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    fn refresh_editor(&mut self, follow_caret: bool) {
        let reveal = if follow_caret {
            CaretFollow::Viewports
        } else {
            CaretFollow::None
        };
        self.refresh_editor_with_caret(reveal, Window::request_redraw);
    }

    fn refresh_editor_with_caret(&mut self, reveal: CaretFollow, request_redraw: fn(&Window)) {
        self.flush_swipe_events(None);
        if self.frame.layout().is_some()
            && self.loader_events_scene.as_ptr() != Rc::as_ptr(self.frame.scene())
        {
            let _focus = self.focus_requests.enter();
            let _scroll = self.scroll_requests.enter();
            if xrack_runtime::dispatch_loader_events(&mut self.component, self.frame.scene()) {
                self.loader_events_scene = Rc::downgrade(self.frame.scene());
            }
        }
        // Capture the result of input before applying queued programmatic moves.
        let scrolled = self.frame.layout().map_or_else(Vec::new, |layout| {
            self.input.take_scroll_events(self.frame.scene(), layout)
        });
        let scroll = self.scroll_requests.drain();
        if !scroll.is_empty()
            && let Some(layout) = self.frame.layout()
        {
            if self.input.apply_scroll_requests_with_text(
                self.frame.scene(),
                layout,
                scroll,
                |node, item| {
                    self.state
                        .as_ref()?
                        .renderer
                        .text
                        .measure_styled_text(node, item)
                },
            ) {
                self.prepare_frame(self.transition_epoch.elapsed());
            } else {
                if let Some(frame) = self.frame.prepared() {
                    self.viewport_observers.sync_frame(frame);
                } else {
                    self.viewport_observers.sync(self.frame.scene(), layout);
                }
            }
        }
        let edited_focused = self.apply_focus_and_text_requests();
        if let Some(layout) = self.frame.layout() {
            self.input.remember_focus_scope(self.frame.scene(), layout);
        }
        #[cfg(target_os = "ios")]
        if let Some(target) = &self.input.focused
            && let Some(node) = target.node_in(self.frame.scene())
            && let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.ios_text.as_mut())
            && native.discard_stale_edits(target, &self.input.editor_value(node))
        {
            self.pending_clipboard = None;
            if let Some(editor) = &mut self.input.editor {
                editor.set_preedit(String::new(), None);
            }
        }
        #[cfg(target_os = "ios")]
        if ((reveal == CaretFollow::Viewports || edited_focused)
            && self.reveal_ios_keyboard_caret())
            || self.state.as_ref().is_some_and(|state| {
                matches!(
                    state.ios_keyboard_occlusion,
                    ios::KeyboardOcclusion::Floating(_)
                )
            })
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        self.publish_focus();
        self.publish_hover();
        self.reconcile_pointer();
        for event in scrolled {
            event.apply(&mut self.component, self.frame.scene());
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.sync_file_drop();
        self.input.sync_editor(self.frame.scene());
        if let Some(layout) = self.frame.layout() {
            self.input.reconcile_text_menu(self.frame.scene(), layout);
        }
        let Some(state) = &mut self.state else {
            return;
        };
        let focused = self.input.focused.clone();
        let field = focused.as_ref().and_then(|target| {
            self.frame
                .scene()
                .at_path(&target.path)
                .filter(|node| self.input.is_text_editor(node, target) || spin_editable(node))
        });
        #[cfg(not(target_os = "android"))]
        {
            let purpose = if field.is_some_and(Node::is_password) {
                ImePurpose::Password
            } else {
                ImePurpose::Normal
            };
            if state.ime_purpose != purpose {
                state.window.set_ime_purpose(purpose);
                state.ime_purpose = purpose;
            }
        }
        let list_caret = self.frame.layout().and_then(|layout| {
            self.input
                .list_typeahead_ime_area(self.frame.scene(), layout)
        });
        let ime_allowed = (field.is_some_and(|node| !node.text_read_only())
            || list_caret.is_some())
            && state.window.has_focus()
            && !self.input.menu_open()
            && self.selection_handle_drag.is_none();
        #[cfg(target_os = "android")]
        let ime_allowed = {
            if state.android_spin_step_focus != focused {
                state.android_spin_step_focus = None;
            }
            ime_allowed && state.android_spin_step_focus.is_none()
        };
        #[cfg(target_os = "ios")]
        let ime_allowed = {
            if state.ios_spin_step_focus != focused {
                state.ios_spin_step_focus = None;
            }
            if state.ios_keyboard_dismissed_focus != focused {
                state.ios_keyboard_dismissed_focus = None;
            }
            ime_allowed
                && self.ios_application_active
                && state.ios_spin_step_focus.is_none()
                && state.ios_keyboard_dismissed_focus.is_none()
        };
        #[cfg(target_os = "ios")]
        if ime_allowed && state.ios_text.is_none() {
            state.ios_text = self
                .events
                .as_ref()
                .and_then(|events| ios::text::TextInput::new(&state.window, events));
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let native_active = false;
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let requested_return_key = field.map_or(ReturnKey::Auto, Node::return_key);
        #[cfg(target_os = "ios")]
        let keyboard = {
            let show_navigation = field.is_some_and(Node::keyboard_navigation);
            let neighbors = if show_navigation || requested_return_key == ReturnKey::Next {
                self.frame.layout().map_or([false, false], |layout| {
                    self.input
                        .adjacent_text_fields(self.frame.scene(), layout)
                        .map(|target| target.is_some())
                })
            } else {
                [false, false]
            };
            let return_key = if requested_return_key == ReturnKey::Next && !neighbors[1] {
                ReturnKey::Done
            } else {
                requested_return_key
            };
            ios::text::EditorKeyboard {
                return_key,
                fields: show_navigation.then_some(neighbors),
            }
        };
        #[cfg(target_os = "android")]
        let return_key = match requested_return_key {
            ReturnKey::Next
                if self.frame.layout().is_none_or(|layout| {
                    self.input
                        .next_text_field(self.frame.scene(), layout)
                        .is_none()
                }) =>
            {
                ReturnKey::Done
            }
            hint => hint,
        };
        #[cfg(target_os = "android")]
        let native_active = if ime_allowed
            && let Some((target, node)) = focused.as_ref().zip(field)
            && let Some(editor) = self.input.editor.as_ref()
            && let Some(native) = state.android_text.as_mut()
        {
            let value = self.input.editor_value(node);
            native.focus(
                target,
                node,
                return_key,
                &value,
                editor.anchor(&value)..editor.caret(&value),
                !editor.preedit.is_empty(),
            )
        } else {
            if let Some(native) = state.android_text.as_mut() {
                native.clear_focus();
            }
            if let Some(editor) = self.input.editor.as_mut() {
                editor.set_preedit(String::new(), None);
            }
            false
        };
        #[cfg(target_os = "android")]
        if state.window.has_focus()
            && let Some(native) = &mut state.android_text
            && let Some(layout) = self.frame.layout()
        {
            native.sync_autofill(&self.input, self.frame.scene(), layout);
        }
        #[cfg(target_os = "ios")]
        let native_active = if ime_allowed
            && let Some((target, node)) = focused.as_ref().zip(field)
            && (is_multiline_text_input(node.kind)
                || combo_editable(node)
                || spin_editable(node)
                || matches!(
                    node.kind,
                    ItemKind::TextInput | ItemKind::LineEdit | ItemKind::SearchField
                )
                || self.input.table_cell_editing(&target.path))
            && let Some(editor) = self.input.editor.as_ref()
        {
            if let Some(native) = &mut state.ios_text {
                let value = self.input.editor_value(node);
                let selection = editor.selection(&value);
                let commands = self.input.text_command_availability(
                    self.frame.scene(),
                    target,
                    node,
                    &value,
                    !selection.is_empty(),
                );
                native.focus(target, node, keyboard, &value, selection, commands)
            } else {
                false
            }
        } else {
            if let Some(native) = &mut state.ios_text {
                native.clear_focus();
            }
            false
        };
        if !native_active {
            state.window.set_ime_allowed(ime_allowed);
        }
        #[cfg(target_os = "ios")]
        if let Some(keyboard) = &state.ios_keyboard {
            keyboard.focus(self.focus_active && self.ios_application_active && !ime_allowed);
        }
        if let Some(layout) = self.frame.layout()
            && let Some(caret) = state
                .renderer
                .text
                .editor_ime_area(
                    &mut self.input,
                    self.frame.scene(),
                    layout,
                    reveal != CaretFollow::None || edited_focused,
                )
                .or(list_caret)
        {
            #[cfg(not(target_os = "android"))]
            state.window.set_ime_cursor_area(
                LogicalPosition::new(caret.x, caret.y),
                LogicalSize::new(caret.width, caret.height),
            );
            #[cfg(target_os = "android")]
            let _ = caret;
        }
        #[cfg(target_os = "ios")]
        if let Some(menu) = &state.ios_edit_menu {
            menu.sync_anchor(|menu| {
                let layout = self.frame.layout()?;
                if !self.ios_application_active
                    || !state.window.has_focus()
                    || self.selection_handle_drag.is_some()
                    || !self
                        .input
                        .native_text_menu_is_current(menu, self.frame.scene(), layout)
                {
                    return None;
                }
                state.renderer.text.editor_menu_anchor(
                    self.frame.scene(),
                    layout,
                    &mut self.input,
                    state.ios_keyboard_occlusion.floating(),
                )
            });
        }
        request_redraw(&state.window);
        #[cfg(target_os = "ios")]
        self.sync_ios_text_drag();
    }

    #[cfg(target_os = "ios")]
    fn reveal_ios_keyboard_caret(&mut self) -> bool {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return false;
        };
        if matches!(state.ios_keyboard_occlusion, ios::KeyboardOcclusion::None)
            || state.ios_keyboard_dismissed_focus.is_some()
            || !self.ios_application_active
            || !state.window.has_focus()
            || !self
                .input
                .focused
                .as_ref()
                .and_then(|target| target.node_in(self.frame.scene()))
                .is_some_and(|node| is_multiline_text_input(node.kind) && !node.text_read_only())
        {
            return false;
        }
        self.input.sync_editor(self.frame.scene());
        let caret = state.renderer.text.editor_caret_rect(
            &mut self.input,
            self.frame.scene(),
            layout,
            true,
        );
        // Floating keyboards move the viewport's contents temporarily in
        // prepare_frame. Only a docked keyboard changes normal scroll offsets.
        matches!(state.ios_keyboard_occlusion, ios::KeyboardOcclusion::Docked)
            && caret.is_some_and(|caret| {
                self.input
                    .reveal_focused_editor_caret(self.frame.scene(), layout, caret)
            })
    }

    fn apply_focus_and_text_requests(&mut self) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(layout) = self.frame.layout()
            && self.scene_touches.reconcile(
                &mut self.input,
                &mut self.component,
                self.frame.scene(),
                layout,
            )
        {
            self.refresh_scene_touch_frame();
        }
        let mut edited_focused = false;
        for request in self.focus_requests.drain_commands() {
            use xrack_layout::FrameRequestOutcome;
            let Some(frame) = self.frame.prepared() else {
                break;
            };
            let focused = self.input.focused.clone();
            let was_editing = focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path));
            let (command, scrolled) = match frame.apply_input_request(
                &mut self.component,
                &mut self.input,
                &mut self.scene_touches,
                request,
            ) {
                FrameRequestOutcome::Skipped => continue,
                FrameRequestOutcome::Focus { command, scrolled } => (command, scrolled),
                FrameRequestOutcome::SceneTouch => {
                    self.refresh_scene_touch_frame();
                    continue;
                }
                FrameRequestOutcome::TextEdited { focused } => {
                    edited_focused |= focused;
                    if self.sync_base_scene() {
                        self.prepare_frame(self.transition_epoch.elapsed());
                    }
                    continue;
                }
            };
            if scrolled {
                self.sync_base_scene();
                self.prepare_frame(self.transition_epoch.elapsed());
            }
            let editing = self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path));
            if self.input.focused != focused || was_editing != editing {
                self.pending_clipboard = None;
            }
            if command.is_some_and(|command| self.run_text_command(command))
                && self.sync_base_scene()
            {
                // Later requests from this callback see the committed value and layout.
                self.prepare_frame(self.transition_epoch.elapsed());
            }
        }
        edited_focused
    }

    fn refresh_scene_touch_frame(&mut self) {
        if self.sync_base_scene()
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.frame.slider_preview_changed(&self.input))
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn run_text_command(&mut self, command: TextCommand) -> bool {
        self.pending_clipboard = None;
        match command {
            TextCommand::SelectAll
            | TextCommand::SelectWord
            | TextCommand::ClearSelection
            | TextCommand::SetSelection { .. } => {
                self.input.apply_text_selection(self.frame.scene(), command);
            }
            TextCommand::Undo | TextCommand::Redo => {
                return self.replay_text_edit(command == TextCommand::Redo);
            }
            TextCommand::Cut => self.request_clipboard(ClipboardShortcut::Cut),
            TextCommand::Copy => self.request_clipboard(ClipboardShortcut::Copy),
            TextCommand::Paste => self.request_clipboard(ClipboardShortcut::Paste),
        }
        false
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
    fn update_native_file_drag(
        &mut self,
        window: WindowId,
        input: xrack_layout::FileDragInput,
    ) -> bool {
        let Some(layout) = self.frame.layout().filter(|_| {
            self.state
                .as_ref()
                .is_some_and(|state| state.window.id() == window)
        }) else {
            return false;
        };
        let update = self
            .input
            .file_drag_event(self.frame.scene(), layout, input);
        let dropped = update
            .events
            .iter()
            .any(|event| matches!(event.event, xrack_runtime::DragEvent::FilesDropped(_)));
        if !update.events.is_empty() {
            self.dispatch_drag(update);
            self.refresh_scene();
        }
        dropped
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn install_file_drop(&mut self) {
        let Some(state) = self
            .state
            .as_mut()
            .filter(|state| state.file_drop.is_none())
        else {
            return;
        };
        fn accepts_drop(node: &Node) -> bool {
            node.kind == ItemKind::DropArea && node.boolean("accept-files", false)
                || cfg!(target_os = "ios")
                    && (xrack_runtime::is_text_input(node.kind) || combo_editable(node))
                || node.children.iter().any(accepts_drop)
        }
        if accepts_drop(self.frame.scene()) {
            let Some(events) = self.events.clone() else {
                return;
            };
            match file_drop::FileDropBridge::new(&state.window, events) {
                Ok(bridge) => state.file_drop = Some(bridge),
                Err(error) => self.fail(error),
            }
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn sync_file_drop(&mut self) {
        if let Some(bridge) = self
            .state
            .as_ref()
            .and_then(|state| state.file_drop.as_ref())
            && let Some(frame) = self.frame.prepared()
        {
            let scope = self.input.file_drop_scope(frame.layout());
            #[cfg(target_os = "ios")]
            self.pending_text_drop.take_if(|(_, drop)| {
                drop.destination(&self.input, frame.scene(), frame.layout(), &scope)
                    .is_none()
            });
            bridge.sync(frame, scope);
        }
    }

    fn place_text_caret(
        &mut self,
        point: Point,
        selecting: bool,
        mouse_press: Option<Instant>,
        dragging: bool,
    ) {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return;
        };
        let Some(pointer) =
            PointerCaret::from_pressed(&self.input, self.frame.scene(), layout, point, selecting)
        else {
            return;
        };
        let pointer = if dragging {
            pointer.during_drag()
        } else if let Some(now) = mouse_press {
            pointer.mouse_press(&mut self.input, now)
        } else {
            pointer
        };
        if pointer.place(
            &state.renderer.text,
            &mut self.input,
            self.frame.scene(),
            layout,
        ) {
            self.pending_clipboard = None;
        }
    }

    fn move_text_caret(&mut self, motion: TextAreaMotion, selecting: bool) -> bool {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return false;
        };
        if !state.renderer.text.move_editor_caret(
            &mut self.input,
            self.frame.scene(),
            layout,
            motion,
            selecting,
        ) {
            return false;
        }
        self.pending_clipboard = None;
        self.update_editor();
        true
    }

    fn scroll_text_area(&mut self, delta: Point) -> Point {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return delta;
        };
        state
            .renderer
            .text
            .scroll_editor_area(&mut self.input, self.frame.scene(), layout, delta)
    }

    #[cfg(target_os = "android")]
    fn commit_android_autofill(&mut self, token: i64, changes: Vec<(i32, String)>) {
        let _canvas = self.canvas_callback_scope();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let mut changed = false;
        for (id, value) in changes {
            self.refresh_dependencies();
            let Some(layout) = self.frame.layout() else {
                break;
            };
            let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.android_text.as_mut())
                .filter(|native| native.owns_token(token))
            else {
                break;
            };
            let scene = self.frame.scene();
            if let Some(target) = native.autofill_target(id, &self.input, scene, layout)
                && self
                    .input
                    .autofill_text(&mut self.component, scene, layout, &target, &value)
            {
                self.pending_clipboard = None;
                changed = true;
            }
        }
        if changed {
            self.refresh_scene();
        }
    }

    #[cfg(target_os = "android")]
    fn commit_android_text(&mut self, edit: android::text::Edit) {
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        if self
            .frame
            .scene()
            .at_path(&target.path)
            .is_none_or(|node| node.text_read_only())
        {
            return;
        }
        let accepted = self
            .state
            .as_mut()
            .and_then(|state| state.android_text.as_mut())
            .is_some_and(|native| native.accept(&target, &edit));
        if !accepted {
            return;
        }
        self.apply_android_text(&target, edit);
        if let Some(native) = self
            .state
            .as_mut()
            .and_then(|state| state.android_text.as_mut())
        {
            native.finish_event();
        }
        self.update_editor();
    }

    #[cfg(target_os = "android")]
    fn apply_android_text(&mut self, target: &Target, mut edit: android::text::Edit) {
        if edit.kind == 2 {
            self.submit_editor_action(target);
            return;
        }
        let Some(node) = self.frame.scene().at_path(&target.path) else {
            return;
        };
        if node.kind == ItemKind::DoubleSpinBox
            || node.input_type() == xrack_runtime::InputType::Decimal
        {
            edit.value = edit
                .value
                .replace(['.', ','], &decimal_separator(node).to_string());
        }
        let changed = self.input.editor_value(node) != edit.value;
        if let Some(editor) = self.input.editor.as_mut() {
            editor.set_preedit(String::new(), None);
        }
        if changed {
            self.edit_text_from(EditAction::ReplaceAll(&edit.value), EditSource::Ime);
        }
        if self.input.focused.as_ref() != Some(target) {
            return;
        }
        let Some(value) = self
            .frame
            .scene()
            .at_path(&target.path)
            .map(|node| self.input.editor_value(node).into_owned())
            .filter(|value| *value == edit.value)
        else {
            return;
        };
        if edit.kind == 1 {
            edit.align_preedit();
        }
        if let Some(editor) = self.input.editor.as_mut() {
            let selection = if edit.kind == 1 {
                edit.anchor
            } else {
                edit.selection.clone()
            };
            editor.set_selection(
                &value,
                selection.start,
                xrack_layout::TextPosition {
                    offset: selection.end,
                    trailing: false,
                },
            );
            if edit.kind == 1 {
                editor.set_preedit(
                    edit.preedit,
                    Some((edit.selection.start, edit.selection.end)),
                );
            }
        }
    }

    #[cfg(target_os = "ios")]
    fn commit_ios_text(&mut self, edit: ios::text::NativeEdit) {
        // Apply pending model and focus changes before accepting a UIKit snapshot.
        self.refresh_dependencies();
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        let Some(editor) = self
            .state
            .as_mut()
            .and_then(|state| state.ios_text.as_mut())
        else {
            return;
        };
        if !editor.accept(&target, &edit) {
            return;
        }
        let committed = match edit.input {
            ios::text::NativeInput::Command(command) => {
                if self.ios_application_active {
                    if self.run_text_command(command) {
                        self.refresh_scene();
                    } else {
                        self.update_editor();
                    }
                }
                return;
            }
            ios::text::NativeInput::Submit => {
                self.submit_editor_action(&target);
                return;
            }
            ios::text::NativeInput::NavigateField { reverse } => {
                self.submit_editor_action_with_navigation(&target, Some(reverse));
                return;
            }
            ios::text::NativeInput::Preedit {
                value,
                marked,
                selection,
            } => {
                self.pending_clipboard = None;
                if let Some(node) = self.frame.scene().at_path(&target.path) {
                    let committed = self.input.editor_value(node).into_owned();
                    if let Some(editor) = &mut self.input.editor {
                        editor.set_native_preedit(&committed, &value, marked, selection);
                        self.update_editor();
                    }
                }
                return;
            }
            ios::text::NativeInput::Commit { value, selection } => Some((value, selection)),
            ios::text::NativeInput::Dismissed { committed } => {
                if self.ios_application_active
                    && let Some(state) = &mut self.state
                    && state.window.has_focus()
                {
                    state.ios_keyboard_dismissed_focus = Some(target.clone());
                    if let Some(menu) = &state.ios_edit_menu {
                        menu.dismiss();
                    }
                }
                self.pending_clipboard = None;
                committed
            }
        };
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
        }
        let Some((mut value, selection)) = committed else {
            self.update_editor();
            return;
        };
        let Some(node) = self.frame.scene().at_path(&target.path) else {
            return;
        };
        if node.kind == ItemKind::DoubleSpinBox
            || node.input_type() == xrack_runtime::InputType::Decimal
        {
            value = value.replace(['.', ','], &decimal_separator(node).to_string());
        }
        let changes_text = self.input.editor_value(node) != value;
        if changes_text {
            self.edit_text_from(EditAction::ReplaceAll(&value), EditSource::Ime);
        }
        if self.input.focused.as_ref() == Some(&target)
            && let Some(displayed) = self
                .frame
                .scene()
                .at_path(&target.path)
                .map(|node| self.input.editor_value(node).into_owned())
                .filter(|displayed| *displayed == value)
            && let Some(editor) = self.input.editor.as_mut()
        {
            if editor.selection(&displayed) != selection {
                editor.set_selection(
                    &displayed,
                    selection.start,
                    xrack_layout::TextPosition {
                        offset: selection.end,
                        trailing: false,
                    },
                );
                if !changes_text {
                    self.pending_clipboard = None;
                    self.input.break_text_edit_group();
                }
            }
            self.update_editor();
        }
    }

    fn submit_editor_action(&mut self, target: &Target) {
        self.submit_editor_action_with_navigation(target, None);
    }

    fn submit_editor_action_with_navigation(&mut self, target: &Target, navigation: Option<bool>) {
        let Some(node) = target
            .node_in(self.frame.scene())
            .filter(|_| self.input.focused.as_ref() == Some(target))
        else {
            return;
        };
        if node.text_read_only()
            || self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return;
        }
        if self.input.table_cell_editing(&target.path) {
            if navigation.is_none() {
                self.commit_table_edit();
            }
            return;
        }
        let search = node.kind == ItemKind::SearchField
            || node.input_type() == xrack_runtime::InputType::Search;
        let return_key = node.return_key();
        if let Some(reverse) = navigation {
            if !node.keyboard_navigation()
                || self.frame.layout().is_none_or(|layout| {
                    let [previous, next] =
                        self.input.adjacent_text_fields(self.frame.scene(), layout);
                    (if reverse { previous } else { next }).is_none()
                })
            {
                return;
            }
        }
        let dismiss_after_submit = spin_editable(node)
            || search
            || matches!(
                node.input_type(),
                xrack_runtime::InputType::Number
                    | xrack_runtime::InputType::Decimal
                    | xrack_runtime::InputType::Tel
            );
        if matches!(
            node.kind,
            ItemKind::TextInput | ItemKind::LineEdit | ItemKind::TextEdit | ItemKind::TextArea
        ) && !self.component.control_at(
            self.frame.scene(),
            &target.path,
            ControlAction::ValidateTextSubmission,
        ) {
            return;
        }
        let submitted = if spin_editable(node) {
            self.commit_spin();
            true
        } else if node.kind == ItemKind::SearchField || combo_editable(node) {
            let Some(action) = self.frame.layout().and_then(|layout| {
                self.input
                    .choice_key(self.frame.scene(), layout, ChoiceKey::Accept)
            }) else {
                return;
            };
            if action.action == ControlAction::AcceptComboText && !node.accepts_text_submission() {
                return;
            }
            self.apply_control(action);
            true
        } else {
            self.submit_text(
                target,
                navigation.is_none() && return_key == ReturnKey::Auto,
            )
        };
        if !submitted || self.input.focused.as_ref() != Some(target) {
            return;
        }
        if let Some(reverse) =
            navigation.or_else(|| (return_key == ReturnKey::Next).then_some(false))
            && let Some(revealed) = self.frame.layout().and_then(|layout| {
                self.input
                    .focus_adjacent_text_field(self.frame.scene(), layout, reverse)
            })
        {
            if revealed {
                self.relayout();
            } else {
                self.update_editor();
            }
            return;
        }
        if navigation.is_none() && (dismiss_after_submit || return_key != ReturnKey::Auto) {
            self.input.clear_focus();
            self.update_editor();
        }
    }

    fn editor_return(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed || event.logical_key != Key::Named(NamedKey::Enter)
        {
            return false;
        }
        let Some(target) = self.input.focused.clone() else {
            return false;
        };
        let Some(node) = target.node_in(self.frame.scene()) else {
            return false;
        };
        #[cfg(target_os = "ios")]
        let native = !is_multiline_text_input(node.kind)
            && self
                .state
                .as_ref()
                .and_then(|state| state.ios_text.as_ref())
                .is_some_and(|input| input.editing(&target));
        #[cfg(not(target_os = "ios"))]
        let native = false;
        if !native && node.return_key() == ReturnKey::Auto {
            return false;
        }
        // UIKit's responder forwards hardware Return as a key event. Use the
        // same field validation and dismissal as its native keyboard action.
        if !event.repeat {
            self.submit_editor_action(&target);
        }
        true
    }

    fn submit_text(&mut self, target: &Target, accept_dialog: bool) -> bool {
        if !self
            .frame
            .scene()
            .at_path(&target.path)
            .is_some_and(Node::accepts_text_submission)
        {
            return false;
        }
        if self
            .component
            .dispatch_at(self.frame.scene(), &target.path, "accepted")
        {
            self.refresh_scene();
        } else if accept_dialog
            && let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.dialog_accept(self.frame.scene(), layout))
        {
            self.apply_control(action);
        }
        true
    }

    fn edit_text(&mut self, action: EditAction<'_>) {
        self.edit_text_from(action, EditSource::Keyboard);
    }

    fn edit_text_from(&mut self, action: EditAction<'_>, source: EditSource) {
        self.pending_clipboard = None;
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        let Some(node) = self
            .frame
            .scene()
            .at_path(&target.path)
            .filter(|node| self.input.is_text_editor(node, &target) || spin_editable(node))
        else {
            return;
        };
        if is_spin_box(node.kind) {
            self.input
                .edit_spin_from(node, action, source, Instant::now());
            self.update_editor();
            return;
        }
        if combo_editable(node) {
            self.input.dismiss_choice();
        }
        // UIKit sends the full draft and selection together. Reveal the caret after
        // commit_ios_text restores that selection, not at the end of the replacement.
        let follow_caret = !(cfg!(target_os = "ios")
            && source == EditSource::Ime
            && is_multiline_text_input(node.kind)
            && matches!(action, EditAction::ReplaceAll(_)));
        if self.input.edit_text(
            &mut self.component,
            self.frame.scene(),
            action,
            source,
            Instant::now(),
        ) {
            self.refresh_after_update_with_caret(true, follow_caret);
            if let Some(inspector) = self.component.window_inspector(&self.base_scene)
                && self.input.focused.as_ref() == Some(&target)
            {
                inspector.record_fill(self.frame.scene(), &target.path);
            }
        } else {
            self.refresh_editor(follow_caret);
        }
    }

    fn request_clipboard(&mut self, shortcut: ClipboardShortcut) {
        self.pending_clipboard = None;
        self.input.break_text_edit_group();
        let Some((operation, context)) =
            clipboard::edit_request(&self.input, self.frame.scene(), &shortcut)
        else {
            return;
        };
        let (Some(clipboard), Some(events)) = (&self.clipboard, &self.events) else {
            return;
        };
        match clipboard.borrow_mut().request(events, operation) {
            Ok(id) if !matches!(shortcut, ClipboardShortcut::Copy) => {
                let context = if matches!(shortcut, ClipboardShortcut::Paste) {
                    ClipboardContext::Paste(context)
                } else {
                    ClipboardContext::Cut(context)
                };
                self.pending_clipboard = Some(PendingClipboard::new(id, context));
            }
            Ok(_) => {}
            Err(error) => eprintln!("XRack clipboard: {error}"),
        }
    }

    fn clipboard_reply_ready(&self) -> bool {
        #[cfg(target_os = "ios")]
        return self.ios_application_active && self.focus_active;
        #[cfg(not(target_os = "ios"))]
        true
    }

    fn finish_clipboard(&mut self, reply: ClipboardReply) {
        self.accept_clipboard_reply(reply, self.clipboard_reply_ready());
    }

    fn accept_clipboard_reply(&mut self, reply: ClipboardReply, ready: bool) {
        let Some(request) = self
            .pending_clipboard
            .as_mut()
            .filter(|request| request.id == reply.id)
        else {
            if let Err(error) = reply.result {
                eprintln!("XRack clipboard: {error}");
            }
            return;
        };
        let result = match reply.result {
            Ok(ClipboardValue::Text(text)) if !ready && !text.is_empty() => {
                request.deferred_text = Some(text);
                return;
            }
            Ok(result) => result,
            Err(error) => {
                self.pending_clipboard = None;
                eprintln!("XRack clipboard: {error}");
                return;
            }
        };
        let Some(request) = self.pending_clipboard.take() else {
            return;
        };
        if self.component.scene_dirty() {
            self.refresh_scene();
        }
        match (request.context, result) {
            (ClipboardContext::Paste(context), ClipboardValue::Text(text))
                if !text.is_empty() && context.is_current(&self.input, self.frame.scene()) =>
            {
                self.edit_text_from(EditAction::Insert(&text), EditSource::Atomic);
            }
            (ClipboardContext::Cut(context), ClipboardValue::Written)
                if context.is_current(&self.input, self.frame.scene()) =>
            {
                self.edit_text_from(EditAction::Delete, EditSource::Atomic);
            }
            (ClipboardContext::Table { destination, apply }, ClipboardValue::Text(text))
                if !text.is_empty()
                    && self.frame.layout().is_some_and(|layout| {
                        self.input
                            .table_paste_target(self.frame.scene(), layout)
                            .as_ref()
                            == Some(&destination)
                    }) =>
            {
                if apply(&text) {
                    self.refresh_scene();
                }
            }
            _ => {}
        }
    }

    #[cfg(target_os = "ios")]
    fn read_ios_clipboard(&mut self, id: u64) {
        if !self
            .pending_clipboard
            .as_ref()
            .is_some_and(|request| request.id == id)
        {
            return;
        }
        if !self.clipboard_reply_ready() {
            self.pending_clipboard = None;
            return;
        }
        let result = clipboard::perform_ios(clipboard::Operation::Read);
        if let Some(events) = &self.events {
            events.post(UserEvent::Clipboard(ClipboardReply { id, result }));
        }
    }

    fn finish_deferred_paste(&mut self) {
        if !self.clipboard_reply_ready() {
            return;
        }
        if let Some(request) = &mut self.pending_clipboard
            && let Some(text) = request.deferred_text.take()
        {
            let reply = ClipboardReply {
                id: request.id,
                result: Ok(ClipboardValue::Text(text)),
            };
            self.finish_clipboard(reply);
        }
    }

    fn table_clipboard_key(&mut self, event: &KeyEvent) -> bool {
        if !(self.modifiers.control_key() || self.modifiers.super_key()) || self.modifiers.alt_key()
        {
            return false;
        }
        let Key::Character(key) = &event.logical_key else {
            return false;
        };
        let pressed = event.state == ElementState::Pressed && !event.repeat;
        let shift = self.modifiers.shift_key();
        let undo_key = key.eq_ignore_ascii_case("z");
        let redo_key = !shift && key.eq_ignore_ascii_case("y");
        if undo_key || redo_key {
            return self.table_history_key(pressed, shift || redo_key);
        }
        if shift {
            return false;
        }
        if key.eq_ignore_ascii_case("v") {
            return self.table_paste_key(pressed);
        }
        if !key.eq_ignore_ascii_case("c") {
            return false;
        }
        let Some((path, columns)) = self
            .frame
            .layout()
            .and_then(|layout| self.input.table_copy_target(self.frame.scene(), layout))
        else {
            return false;
        };
        if pressed {
            self.pending_clipboard = None;
            if let (Some(clipboard), Some(events)) = (&self.clipboard, &self.events)
                && let Some(text) =
                    self.component
                        .copy_table_at(self.frame.scene(), &path, &columns)
                && let Err(error) = clipboard
                    .borrow_mut()
                    .request(events, clipboard::Operation::Write(text))
            {
                eprintln!("XRack clipboard: {error}");
            }
        }
        true
    }

    fn table_history_key(&mut self, pressed: bool, redo: bool) -> bool {
        let Some(path) = self.frame.layout().and_then(|layout| {
            self.input
                .table_edit_history_target(self.frame.scene(), layout)
        }) else {
            return false;
        };
        if pressed {
            self.pending_clipboard = None;
            if self
                .component
                .replay_table_edit_at(self.frame.scene(), path, redo)
                || self.component.scene_dirty()
            {
                self.refresh_scene();
            }
        }
        true
    }

    fn table_paste_key(&mut self, pressed: bool) -> bool {
        let Some(destination) = self
            .frame
            .layout()
            .and_then(|layout| self.input.table_paste_target(self.frame.scene(), layout))
        else {
            return false;
        };
        if pressed {
            self.pending_clipboard = None;
            if let (Some(clipboard), Some(events)) = (&self.clipboard, &self.events)
                && let Some(apply) = self.component.prepare_table_paste(
                    self.frame.scene(),
                    &destination.path,
                    destination.row,
                    destination.columns.clone(),
                )
            {
                match clipboard
                    .borrow_mut()
                    .request(events, clipboard::Operation::Read)
                {
                    Ok(id) => {
                        self.pending_clipboard = Some(PendingClipboard::new(
                            id,
                            ClipboardContext::Table { destination, apply },
                        ));
                    }
                    Err(error) => eprintln!("XRack clipboard: {error}"),
                }
            }
        }
        true
    }

    fn text_shortcut(&mut self, key: &str, shift: bool, repeat: bool) -> bool {
        let clipboard = if key.eq_ignore_ascii_case("c") {
            Some(ClipboardShortcut::Copy)
        } else if key.eq_ignore_ascii_case("x") {
            Some(ClipboardShortcut::Cut)
        } else if key.eq_ignore_ascii_case("v") {
            Some(ClipboardShortcut::Paste)
        } else {
            None
        };
        if let Some(shortcut) = clipboard {
            if !repeat {
                self.request_clipboard(shortcut);
            }
            return true;
        }
        if key.eq_ignore_ascii_case("z") || key.eq_ignore_ascii_case("y") {
            let redo = shift || key.eq_ignore_ascii_case("y");
            if self.replay_text_edit(redo) {
                self.refresh_scene();
            }
            return true;
        }
        false
    }

    fn replay_text_edit(&mut self, redo: bool) -> bool {
        self.pending_clipboard = None;
        self.input
            .replay_text_edit(&mut self.component, self.frame.scene(), redo)
    }

    #[cfg(any(target_os = "android", target_os = "ios", test))]
    fn commit_text_preedit(&mut self) {
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        let Some(node) = self.frame.scene().at_path(&target.path) else {
            return;
        };
        let Some(editor) = self
            .input
            .editor
            .as_ref()
            .filter(|editor| !editor.preedit.is_empty())
        else {
            return;
        };
        let value = self.input.editor_value(node);
        let selection = editor.selection(&value);
        let position = selection.start + editor.preedit_cursor.unwrap_or(editor.preedit.len());
        let preedit = editor.preedit.clone();
        let changes_value = value[selection] != preedit;
        if let Some(editor) = self.input.editor.as_mut() {
            editor.set_preedit(String::new(), None);
        }
        if changes_value {
            self.edit_text_from(EditAction::Insert(&preedit), EditSource::Ime);
        }
        if self.input.focused.as_ref() == Some(&target)
            && let Some(value) = self
                .frame
                .scene()
                .at_path(&target.path)
                .map(|node| self.input.editor_value(node).into_owned())
            && let Some(editor) = self.input.editor.as_mut()
        {
            editor.place_caret(
                &value,
                xrack_layout::TextPosition {
                    offset: position.min(value.len()),
                    trailing: false,
                },
                false,
            );
            self.update_editor();
        }
    }

    #[cfg(any(target_os = "android", test))]
    fn finish_committed_suggestion(&mut self) -> bool {
        let same_text = self
            .input
            .focused
            .as_ref()
            .and_then(|target| {
                let node = self.frame.scene().at_path(&target.path)?;
                let editor = self.input.editor.as_ref()?;
                let value = self.input.editor_value(node);
                Some(editor.has_committed_suggestion(&value))
            })
            .unwrap_or(false);
        if same_text {
            self.commit_text_preedit();
        }
        same_text
    }

    fn text_key(&mut self, event: &KeyEvent) -> bool {
        // NativeActivity also delivers keys left unconsumed by the input method.
        // Finish its suggestion region before applying those editing keys.
        #[cfg(target_os = "android")]
        if event.state == ElementState::Pressed
            && matches!(
                event.logical_key,
                Key::Character(_)
                    | Key::Named(
                        NamedKey::Space
                            | NamedKey::Enter
                            | NamedKey::Backspace
                            | NamedKey::Delete
                            | NamedKey::ArrowLeft
                            | NamedKey::ArrowRight
                            | NamedKey::ArrowUp
                            | NamedKey::ArrowDown
                            | NamedKey::Home
                            | NamedKey::End
                            | NamedKey::PageUp
                            | NamedKey::PageDown
                    )
            )
        {
            let focused = self.input.focused.clone();
            self.commit_text_preedit();
            if self.input.focused != focused {
                return true;
            }
        }
        let Some(target) = self.input.focused.clone() else {
            return false;
        };
        let Some(node) = self
            .frame
            .scene()
            .at_path(&target.path)
            .filter(|node| self.input.is_text_editor(node, &target) || spin_editable(node))
        else {
            return false;
        };
        if target.text_link_index().is_some()
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Enter | NamedKey::Space)
            )
        {
            return false;
        }
        let spin = is_spin_box(node.kind);
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|edit| !edit.preedit.is_empty())
        {
            return true;
        }
        if event.state != ElementState::Pressed {
            return false;
        }
        if combo_editable(node)
            && (match event.logical_key {
                Key::Named(NamedKey::ArrowLeft) => Some(NavigationKey::Left),
                Key::Named(NamedKey::ArrowRight) => Some(NavigationKey::Right),
                _ => None,
            })
            .is_some_and(|key| self.input.combo_completion_accepts(key))
            && self.modifiers.is_empty()
            && !event.repeat
            && self.input.accept_combo_completion(
                &mut self.component,
                self.frame.scene(),
                Instant::now(),
            )
        {
            self.pending_clipboard = None;
            self.refresh_scene();
            return true;
        }
        let shift = self.modifiers.shift_key();
        let shortcut = (self.modifiers.control_key() || self.modifiers.super_key())
            && !self.modifiers.alt_key();
        let multiline = is_multiline_text_input(node.kind);
        if shortcut
            && let Key::Character(key) = &event.logical_key
            && self.text_shortcut(key, shift, event.repeat)
        {
            return true;
        }
        let word_key = match event.logical_key {
            Key::Named(NamedKey::ArrowLeft) => Some("ArrowLeft"),
            Key::Named(NamedKey::ArrowRight) => Some("ArrowRight"),
            Key::Named(NamedKey::Backspace) => Some("Backspace"),
            Key::Named(NamedKey::Delete) => Some("Delete"),
            _ => None,
        };
        if let Some(action) = word_key.and_then(|key| {
            EditAction::word_shortcut(
                key,
                self.input_modifiers(),
                cfg!(any(target_os = "macos", target_os = "ios")),
            )
        }) {
            if let Some((motion, selecting)) = TextAreaMotion::from_word_action(action)
                && self.move_text_caret(motion, selecting)
            {
                return true;
            }
            self.edit_text(action);
            return true;
        }
        if let Some(motion) = navigation_key_value(&event.logical_key)
            .and_then(|key| TextAreaMotion::from_navigation(key, shortcut))
            && self.move_text_caret(motion, shift)
        {
            return true;
        }
        let action = match &event.logical_key {
            Key::Named(NamedKey::Backspace) => Some(EditAction::Backspace),
            Key::Named(NamedKey::Delete) => Some(EditAction::Delete),
            Key::Named(NamedKey::ArrowLeft) => Some(EditAction::Left(shift)),
            Key::Named(NamedKey::ArrowRight) => Some(EditAction::Right(shift)),
            Key::Named(NamedKey::Home) => Some(EditAction::Home(shift)),
            Key::Named(NamedKey::End) => Some(EditAction::End(shift)),
            Key::Character(key) if shortcut && key.eq_ignore_ascii_case("a") => {
                Some(EditAction::SelectAll)
            }
            Key::Named(NamedKey::Escape) if spin => {
                self.input.discard_spin_draft();
                self.update_editor();
                return true;
            }
            Key::Named(NamedKey::Enter) if spin => {
                self.commit_spin();
                self.update_editor();
                return true;
            }
            Key::Named(NamedKey::Enter) if multiline => Some(EditAction::Insert("\n")),
            Key::Named(NamedKey::Enter) => {
                if !event.repeat {
                    self.submit_text(&target, true);
                }
                return true;
            }
            _ if !shortcut
                && !matches!(event.logical_key, Key::Named(key) if key != NamedKey::Space) =>
            {
                event.text.as_deref().map(EditAction::Insert)
            }
            _ => None,
        };
        if let Some(action) = action {
            self.edit_text(action);
            true
        } else {
            false
        }
    }
    fn apply_control(&mut self, mut input: ControlInput) {
        if input.action == ControlAction::Dialog(xrack_runtime::DialogRole::Accept)
            && let Some(session) = self
                .frame
                .scene()
                .at_path(&input.path)
                .and_then(Node::picker_session_id)
            && let Some(wheel) = self.frame.layout().and_then(|layout| {
                self.input
                    .settle_time_picker_wheel(self.frame.scene(), layout, &input.path)
            })
        {
            self.apply_control(wheel);
            // The wheel writes a new draft. Confirm against that draft's scene
            // without letting the old activation reach a replacement dialog.
            if self
                .frame
                .scene()
                .at_path(&input.path)
                .and_then(Node::picker_session_id)
                != Some(session)
            {
                return;
            }
        }
        if let ControlAction::Spin(action) = input.action {
            let Some(action) =
                self.input
                    .resolve_spin_action(self.frame.scene(), &input.path, action)
            else {
                return;
            };
            input.action = ControlAction::Spin(action);
            if self.input.focused.as_ref().is_some_and(|target| {
                target.path == input.path && target.node_in(self.frame.scene()).is_some()
            }) {
                self.input.discard_spin_draft();
            }
        }
        let search = self
            .frame
            .scene()
            .at_path(&input.path)
            .is_some_and(|node| node.kind == ItemKind::SearchField);
        let changed = match input.action {
            ControlAction::TextCommand(command) => {
                self.input.focused.as_ref().is_some_and(|target| {
                    target.path == input.path
                        && target.row_key == self.frame.scene().row_key_at(&target.path)
                }) && self.run_text_command(command)
            }
            ControlAction::Select(index) if search => {
                self.pending_clipboard = None;
                self.input.select_search_suggestion(
                    &mut self.component,
                    self.frame.scene(),
                    index,
                    Instant::now(),
                )
            }
            ControlAction::ClearSearch if search => {
                self.pending_clipboard = None;
                self.input.clear_search(
                    &mut self.component,
                    self.frame.scene(),
                    &input.path,
                    Instant::now(),
                )
            }
            action => self
                .component
                .control_at(self.frame.scene(), &input.path, action),
        };
        if changed || self.component.scene_dirty() {
            self.refresh_scene();
        } else if self
            .frame
            .scene()
            .at_path(&input.path)
            .is_some_and(|node| node.list.is_some() || node.kind == ItemKind::TabBar)
        {
            self.relayout();
        } else {
            self.update_editor();
        }
    }

    fn apply_accessible_layout_change(
        &mut self,
        input: ControlInput,
        reveal: impl FnOnce(&mut Interaction, &Node, &LayoutNode, &[usize]) -> bool,
    ) {
        if !self
            .component
            .control_at(self.frame.scene(), &input.path, input.action)
        {
            self.refresh_after_update_with_caret(false, false);
            return;
        }
        self.sync_base_scene();
        self.prepare_frame(self.transition_epoch.elapsed());
        // Reveal the affected control before UIKit receives the new accessibility tree.
        if let Some(layout) = self.frame.layout()
            && reveal(&mut self.input, self.frame.scene(), layout, &input.path)
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        self.layout_changed(false);
    }

    fn commit_spin(&mut self) {
        if let Some(input) = self.input.commit_spin_draft() {
            self.apply_control(input);
        }
    }

    fn apply_split_resize(&mut self, input: SplitResize) {
        let changed = if let Some(sizes) = &input.sizes {
            self.component
                .resize_split_sizes_at(self.frame.scene(), &input.path, sizes)
        } else {
            self.component
                .resize_split_at(self.frame.scene(), &input.path, &input.weights)
        };
        if changed {
            self.refresh_scene();
        }
    }

    fn input_modifiers(&self) -> xrack_runtime::KeyModifiers {
        let control = self.modifiers.control_key();
        let meta = self.modifiers.super_key();
        xrack_runtime::KeyModifiers {
            control,
            shift: self.modifiers.shift_key(),
            alt: self.modifiers.alt_key(),
            meta,
            primary: if cfg!(any(target_os = "macos", target_os = "ios")) {
                meta
            } else {
                control
            },
        }
    }

    fn deliver_pointer(&mut self, delivery: PointerDelivery) {
        delivery.apply(&mut self.component, self.frame.scene());
        if (self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty())
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    fn start_pointer(&mut self, contact: PointerContact, point: Point, now: Instant) {
        if self.input.direct_pointer_claimed() || self.input.drag_position().is_some() {
            return;
        }
        if self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
        {
            return;
        }
        let Some((mut sequence, delivery)) = self.new_pointer_sequence(contact, point, now) else {
            return;
        };
        if contact == PointerContact::Mouse(PointerButton::Primary)
            && !self.input.owns_pointer_press(sequence.target())
        {
            return;
        }
        if self.pointer_capture.is_some() {
            self.cancel_pointer();
        }
        if matches!(contact, PointerContact::Touch(..)) {
            if self
                .additional_touch_captures
                .iter()
                .any(|capture| capture.sequence.target() == sequence.target())
            {
                sequence.disable_press_and_hold();
                self.input.cancel_pointer_activation(sequence.target());
            }
            self.advance_touch_finger_id();
        }
        self.pointer_capture = Some(CapturedPointer { contact, sequence });
        self.deliver_pointer(delivery);
        self.refresh_dependencies();
    }

    fn new_pointer_sequence(
        &self,
        contact: PointerContact,
        point: Point,
        now: Instant,
    ) -> Option<(PointerSequence, PointerDelivery)> {
        let (button, is_touch) = contact.payload();
        let event = PointerEvent {
            button,
            is_touch,
            touch_finger_id: if is_touch {
                (self.next_touch_finger_id > 0).then_some(self.next_touch_finger_id)?
            } else {
                0
            },
            modifiers: self.input_modifiers(),
            ..Default::default()
        };
        self.input.begin_pointer_sequence(
            self.frame.scene(),
            self.frame.layout()?,
            point,
            event,
            now,
        )
    }

    fn advance_touch_finger_id(&mut self) {
        self.next_touch_finger_id = self
            .next_touch_finger_id
            .checked_add(1)
            .filter(|id| *id < xrack_runtime::FIRST_SCENE_TOUCH_FINGER_ID)
            .unwrap_or_default();
    }

    fn accepts_additional_touch(&self, target: &Target) -> bool {
        self.frame
            .scene()
            .at_path(&target.path)
            .is_some_and(|node| node.boolean("multi-touch", false))
    }

    fn start_additional_touch(&mut self, contact: PointerContact, point: Point, now: Instant) {
        if self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
            || self
                .additional_touch_captures
                .iter()
                .any(|capture| capture.contact == contact)
        {
            return;
        }
        let Some((mut sequence, delivery)) = self.new_pointer_sequence(contact, point, now) else {
            return;
        };
        if !self.accepts_additional_touch(sequence.target()) {
            return;
        }
        if let Some(primary) = &mut self.pointer_capture
            && matches!(primary.contact, PointerContact::Touch(..))
            && primary.sequence.target() == sequence.target()
        {
            primary.sequence.disable_press_and_hold();
            self.input
                .cancel_pointer_activation(primary.sequence.target());
        }
        sequence.disable_press_and_hold();
        self.advance_touch_finger_id();
        self.additional_touch_captures
            .push(CapturedPointer { contact, sequence });
        self.deliver_pointer(delivery);
        self.refresh_dependencies();
    }

    fn advance_pointer(&mut self, contact: PointerContact, point: Point, kind: PointerEventKind) {
        let additional = self
            .additional_touch_captures
            .iter()
            .position(|capture| capture.contact == contact);
        let mut capture = if let Some(index) = additional {
            self.additional_touch_captures.remove(index)
        } else if let Some(capture) = self
            .pointer_capture
            .take_if(|capture| capture.contact == contact)
        {
            capture
        } else {
            return;
        };
        let modifiers = self.input_modifiers();
        let delivery = if kind == PointerEventKind::Cancel
            || additional.is_some() && !self.accepts_additional_touch(capture.sequence.target())
        {
            None
        } else {
            self.frame.layout().and_then(|layout| {
                capture.sequence.sample(
                    &self.input,
                    self.frame.scene(),
                    layout,
                    point,
                    kind,
                    modifiers,
                )
            })
        };
        if let Some(delivery) = delivery {
            if kind == PointerEventKind::Move {
                if let Some(index) = additional {
                    self.additional_touch_captures.insert(index, capture);
                } else {
                    self.pointer_capture = Some(capture);
                }
            } else if capture.sequence.press_and_hold_triggered() {
                self.last_pointer_click = None;
                self.last_button_click = None;
                self.input
                    .cancel_pointer_activation(capture.sequence.target());
            }
            self.deliver_pointer(delivery);
        } else if additional.is_some() {
            self.deliver_pointer_cancel(capture.sequence);
        } else {
            self.cancel_captured_pointer(capture);
        }
        self.refresh_dependencies();
    }

    fn cancel_pointer(&mut self) {
        self.last_pointer_click = None;
        self.last_button_click = None;
        if let Some(capture) = self.pointer_capture.take() {
            self.cancel_captured_pointer(capture);
        }
    }

    fn cancel_all_pointers(&mut self) {
        self.touch_hold = None;
        self.selection_handle_drag = None;
        self.input.finish_touch_selection_scroll();
        self.input.set_touch_selection_handles(false);
        self.cancel_pointer();
        for capture in std::mem::take(&mut self.additional_touch_captures) {
            self.deliver_pointer_cancel(capture.sequence);
        }
    }

    fn cancel_pointer_contact(&mut self, contact: PointerContact) {
        if self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
        {
            self.cancel_pointer();
        } else if let Some(index) = self
            .additional_touch_captures
            .iter()
            .position(|capture| capture.contact == contact)
        {
            let capture = self.additional_touch_captures.remove(index);
            self.deliver_pointer_cancel(capture.sequence);
        }
    }

    fn cancel_captured_pointer(&mut self, capture: CapturedPointer) {
        self.last_pointer_click = None;
        self.last_button_click = None;
        if capture.contact.payload().0 == PointerButton::Primary {
            self.input
                .cancel_pointer_activation(capture.sequence.target());
        }
        self.deliver_pointer_cancel(capture.sequence);
    }

    fn deliver_pointer_cancel(&mut self, sequence: PointerSequence) {
        let event = sequence.cancel(self.input_modifiers());
        self.deliver_pointer(event);
    }

    fn reconcile_pointer(&mut self) {
        if self.pointer_capture.as_ref().is_some_and(|capture| {
            self.input.direct_pointer_claimed()
                || capture.contact == PointerContact::Mouse(PointerButton::Primary)
                    && !self.input.owns_pointer_press(capture.sequence.target())
                || self.frame.layout().is_none_or(|layout| {
                    !capture
                        .sequence
                        .is_live(&self.input, self.frame.scene(), layout)
                })
        }) {
            self.cancel_pointer();
        } else if let (Some(capture), Some(layout)) =
            (&mut self.pointer_capture, self.frame.layout())
        {
            capture.sequence.constrain_press_and_hold(
                &self.input,
                self.frame.scene(),
                layout,
                None,
            );
        }
        let mut index = 0;
        while index < self.additional_touch_captures.len() {
            let sequence = &self.additional_touch_captures[index].sequence;
            if self.frame.layout().is_some_and(|layout| {
                sequence.is_live(&self.input, self.frame.scene(), layout)
                    && self.accepts_additional_touch(sequence.target())
            }) {
                index += 1;
            } else {
                let capture = self.additional_touch_captures.remove(index);
                self.deliver_pointer_cancel(capture.sequence);
            }
        }
    }

    fn tick_pointer_hold(&mut self, now: Instant) {
        if let (Some(capture), Some(layout)) = (&mut self.pointer_capture, self.frame.layout())
            && capture.sequence.advance_press_and_hold(
                &self.input,
                self.frame.scene(),
                layout,
                &mut self.component,
                now,
            )
        {
            self.last_pointer_click = None;
            self.last_button_click = None;
            self.refresh_dependencies();
        }
    }

    fn move_mouse_pointer(&mut self, point: Point) {
        let Some(contact @ PointerContact::Mouse(_)) =
            self.pointer_capture.as_ref().map(|capture| capture.contact)
        else {
            return;
        };
        let claimed = self.input.direct_pointer_claimed()
            || self.input.drag_position().is_some()
            || self.input.table_drag_selection_claimed()
            || self.input.table_row_move_claimed();
        let kind = if claimed {
            PointerEventKind::Cancel
        } else {
            PointerEventKind::Move
        };
        self.advance_pointer(contact, point, kind);
    }

    fn release_pointer(&mut self, contact: PointerContact, point: Point, now: Instant) {
        if !self
            .pointer_capture
            .as_ref()
            .is_some_and(|capture| capture.contact == contact)
        {
            return;
        }
        if self.scroll_contact.map(PointerContact::for_scroll) == Some(contact) {
            self.move_direct_scroll(point, now);
        }
        let kind = if self.input.direct_pointer_claimed() {
            PointerEventKind::Cancel
        } else {
            if let (Some(capture), Some(layout)) = (&mut self.pointer_capture, self.frame.layout())
            {
                capture.sequence.constrain_press_and_hold(
                    &self.input,
                    self.frame.scene(),
                    layout,
                    Some(point),
                );
            }
            self.tick_pointer_hold(now);
            PointerEventKind::Up
        };
        self.advance_pointer(contact, point, kind);
    }

    fn wheel_event(&self, delta: Point, lines: Option<Point>) -> xrack_runtime::WheelEvent {
        xrack_runtime::WheelEvent {
            delta_x: xrack_runtime::Length(f64::from(delta.x)),
            delta_y: xrack_runtime::Length(f64::from(delta.y)),
            lines_x: lines.map_or(0.0, |lines| f64::from(lines.x)),
            lines_y: lines.map_or(0.0, |lines| f64::from(lines.y)),
            is_line: lines.is_some(),
            modifiers: self.input_modifiers(),
            ..Default::default()
        }
    }

    fn dispatch_wheel(&mut self, event: xrack_runtime::WheelEvent) -> bool {
        let Some(route) = self
            .frame
            .layout()
            .and_then(|layout| self.input.wheel_route(self.frame.scene(), layout, event))
        else {
            return false;
        };
        let result = route.dispatch(&mut self.component, self.frame.scene());
        self.refresh_dependencies();
        result == EventResult::Accept
    }

    fn adjust_wheel(&mut self, event: xrack_runtime::WheelEvent, now: Instant) -> bool {
        let Some(adjustment) = self.frame.layout().and_then(|layout| {
            self.input
                .wheel_adjustment(self.frame.scene(), layout, event, now)
        }) else {
            return false;
        };
        let changed = match adjustment {
            WheelAdjustment::Pending => return true,
            WheelAdjustment::Range(input) => {
                self.component
                    .adjust_range_at(self.frame.scene(), &input.path, input.action)
            }
            WheelAdjustment::Spin(input) => {
                let changed =
                    self.component
                        .control_at(self.frame.scene(), &input.path, input.action);
                if changed
                    && self
                        .input
                        .focused
                        .as_ref()
                        .is_some_and(|focus| focus.path == input.path)
                {
                    self.input.discard_spin_draft();
                }
                changed
            }
        };
        if changed {
            self.refresh_scene();
        }
        changed
    }

    fn commit_table_edit(&mut self) -> TableEditCommit {
        self.pending_clipboard = None;
        let result = self
            .input
            .finish_table_edit(&mut self.component, self.frame.scene());
        if result == TableEditCommit::Changed {
            self.refresh_scene();
        } else {
            self.update_editor();
        }
        result
    }

    fn cancel_table_edit(&mut self) {
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return;
        }
        if self.input.cancel_table_edit() {
            self.pending_clipboard = None;
            self.update_editor();
        }
    }

    fn continue_table_edit(&mut self, origin: &TableEditTarget, backward: bool) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        let Some(target) = self.input.next_table_edit_target(
            &self.component,
            self.frame.scene(),
            layout,
            origin,
            backward,
        ) else {
            return false;
        };
        if self
            .input
            .apply_scroll_requests(self.frame.scene(), layout, [target.scroll_request()])
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        let opened = self.frame.layout().is_some_and(|layout| {
            self.input
                .begin_table_edit_target(self.frame.scene(), layout, &target)
        });
        if opened {
            self.update_editor();
        }
        opened
    }

    fn table_edit_key(&mut self, event: &KeyEvent) -> bool {
        let active = self
            .input
            .focused
            .as_ref()
            .is_some_and(|target| self.input.table_cell_editing(&target.path));
        if active
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Escape | NamedKey::Enter)
            )
        {
            if event.state == ElementState::Pressed
                && !event.repeat
                && self
                    .input
                    .editor
                    .as_ref()
                    .is_none_or(|editor| editor.preedit.is_empty())
            {
                if event.logical_key == Key::Named(NamedKey::Enter) {
                    self.commit_table_edit();
                } else {
                    self.cancel_table_edit();
                }
            }
            return true;
        }
        if active || event.state != ElementState::Pressed || event.repeat {
            return false;
        }
        let edit_key = match event.logical_key {
            Key::Named(NamedKey::F2) => true,
            Key::Named(NamedKey::Enter) => self
                .input
                .focused
                .as_ref()
                .and_then(|target| self.frame.scene().at_path(&target.path))
                .is_some_and(|node| matches!(node.kind, ItemKind::TableView | ItemKind::TableCell)),
            _ => false,
        };
        let shortcut = (self.modifiers.control_key() || self.modifiers.super_key())
            && !self.modifiers.alt_key();
        let typed = event.text.as_deref().filter(|text| {
            !shortcut
                && matches!(
                    event.logical_key,
                    Key::Character(_) | Key::Named(NamedKey::Space)
                )
                && !text.is_empty()
                && text.chars().all(|ch| !ch.is_control())
        });
        let started = self.frame.layout().is_some_and(|layout| {
            if edit_key {
                self.input.begin_table_edit(self.frame.scene(), layout)
            } else {
                typed.is_some() && self.input.begin_table_typing(self.frame.scene(), layout)
            }
        });
        if started {
            self.pending_clipboard = None;
            if let Some(text) = typed {
                self.edit_text(EditAction::Insert(text));
            } else {
                self.update_editor();
            }
            return true;
        }
        false
    }

    fn spin_key(&mut self, event: &KeyEvent) -> bool {
        let Some(target) = self.input.focused.as_ref() else {
            return false;
        };
        let Some(node) = self
            .frame
            .scene()
            .interactive_at_path(&target.path)
            .filter(|node| is_spin_box(node.kind))
        else {
            return false;
        };
        let action = match event.logical_key {
            Key::Named(NamedKey::ArrowUp) => SpinAction::Increase,
            Key::Named(NamedKey::ArrowDown) => SpinAction::Decrease,
            Key::Named(NamedKey::Home) if !spin_editable(node) => SpinAction::Minimum,
            Key::Named(NamedKey::End) if !spin_editable(node) => SpinAction::Maximum,
            _ => return false,
        };
        if event.state == ElementState::Pressed
            && !node.text_read_only()
            && !self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            self.apply_control(ControlInput {
                path: target.path.clone(),
                action: ControlAction::Spin(action),
            });
        }
        true
    }

    fn context_menu_key(&mut self, event: &KeyEvent) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        if event.state == ElementState::Pressed
            && !event.repeat
            && (event.logical_key == Key::Named(NamedKey::ContextMenu)
                || event.logical_key == Key::Named(NamedKey::F10)
                    && self.modifiers == ModifiersState::SHIFT)
            && self
                .input
                .open_context_menu(self.frame.scene(), layout, true)
        {
            self.pending_clipboard = None;
            self.update_editor();
            return true;
        }
        false
    }

    fn shortcut_key(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed || self.frame.layout().is_none() {
            return false;
        }
        let key = event.unmodified_key.clone();
        let key = match key {
            Key::Character(text) => {
                let mut chars = text.chars();
                let Some(ch) = chars.next().filter(|_| chars.next().is_none()) else {
                    self.input.cancel_shortcut_sequence();
                    return false;
                };
                ShortcutKey::Character(ch.to_ascii_uppercase())
            }
            Key::Named(NamedKey::F1) => ShortcutKey::Function(1),
            Key::Named(NamedKey::F2) => ShortcutKey::Function(2),
            Key::Named(NamedKey::F3) => ShortcutKey::Function(3),
            Key::Named(NamedKey::F4) => ShortcutKey::Function(4),
            Key::Named(NamedKey::F5) => ShortcutKey::Function(5),
            Key::Named(NamedKey::F6) => ShortcutKey::Function(6),
            Key::Named(NamedKey::F7) => ShortcutKey::Function(7),
            Key::Named(NamedKey::F8) => ShortcutKey::Function(8),
            Key::Named(NamedKey::F9) => ShortcutKey::Function(9),
            Key::Named(NamedKey::F10) => ShortcutKey::Function(10),
            Key::Named(NamedKey::F11) => ShortcutKey::Function(11),
            Key::Named(NamedKey::F12) => ShortcutKey::Function(12),
            Key::Named(NamedKey::Escape) => ShortcutKey::Escape,
            Key::Named(NamedKey::Tab) => ShortcutKey::Tab,
            Key::Named(
                NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Shift
                | NamedKey::Super
                | NamedKey::Meta
                | NamedKey::Hyper,
            ) => return false,
            _ => {
                self.input.cancel_shortcut_sequence();
                return false;
            }
        };
        let modifiers = ShortcutModifiers {
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            shift: self.modifiers.shift_key(),
            super_key: self.modifiers.super_key(),
        };
        if self.input.editor.is_some() && !self.input.menu_open() {
            let editing_shortcut = (modifiers.ctrl || modifiers.super_key)
                && !modifiers.alt
                && matches!(
                    key,
                    ShortcutKey::Character('A' | 'C' | 'V' | 'X' | 'Y' | 'Z')
                );
            // Some layouts report AltGr as Ctrl+Alt while producing ordinary text.
            let text_entry = modifiers.ctrl
                && modifiers.alt
                && event
                    .text
                    .as_ref()
                    .is_some_and(|text| text.chars().any(|ch| !ch.is_control()));
            if editing_shortcut || text_entry {
                self.input.cancel_shortcut_sequence();
                return false;
            }
        }
        let Some(key) = MenuShortcut::new(key, modifiers) else {
            self.input.cancel_shortcut_sequence();
            return false;
        };
        self.route_shortcut(key, event.repeat)
    }

    fn route_shortcut(&mut self, key: MenuShortcut, repeat: bool) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        match self
            .input
            .shortcut_press(self.frame.scene(), layout, key, repeat, Instant::now())
        {
            ShortcutOutcome::Unmatched => false,
            ShortcutOutcome::Consumed => true,
            ShortcutOutcome::Activate(action) => {
                self.pending_clipboard = None;
                self.input.close_menu(self.frame.scene(), layout);
                self.apply_control(action);
                true
            }
            ShortcutOutcome::Ambiguous(actions) => {
                let mut handled = false;
                for action in actions {
                    handled |=
                        self.component
                            .control_at(self.frame.scene(), &action.path, action.action);
                }
                if handled {
                    self.refresh_scene();
                }
                true
            }
        }
    }

    fn menu_key(&mut self, event: &KeyEvent) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        let open = self.input.menu_open();
        if event.state != ElementState::Pressed {
            return open;
        }
        let key = match event.logical_key {
            Key::Named(NamedKey::ArrowUp) => MenuKey::Up,
            Key::Named(NamedKey::ArrowDown) => MenuKey::Down,
            Key::Named(NamedKey::ArrowLeft) => MenuKey::Left,
            Key::Named(NamedKey::ArrowRight) => MenuKey::Right,
            Key::Named(NamedKey::Home) => MenuKey::Home,
            Key::Named(NamedKey::End) => MenuKey::End,
            Key::Named(NamedKey::Enter | NamedKey::Space) => MenuKey::Accept,
            Key::Named(NamedKey::Escape) => MenuKey::Escape,
            _ => return open,
        };
        let header = self
            .input
            .focused
            .as_ref()
            .and_then(|target| self.frame.scene().at_path(&target.path))
            .is_some_and(|node| node.kind == ItemKind::Menu);
        if !open && (!header || matches!(key, MenuKey::Escape | MenuKey::Home | MenuKey::End)) {
            return false;
        }
        self.pending_clipboard = None;
        if let Some(action) = self.input.menu_key(self.frame.scene(), layout, key) {
            self.apply_control(action);
        } else {
            self.update_editor();
        }
        true
    }

    fn list_typeahead_key(&mut self, event: &KeyEvent) -> bool {
        if event.state == ElementState::Pressed
            && !event.repeat
            && !(self.modifiers.control_key()
                || self.modifiers.super_key()
                || self.modifiers.alt_key())
            && let Key::Character(text) = &event.logical_key
        {
            return self.list_typeahead_text(event.text.as_deref().unwrap_or(text));
        }
        false
    }

    fn list_typeahead_text(&mut self, text: &str) -> bool {
        let Some(action) = self.frame.layout().and_then(|layout| {
            self.input
                .list_typeahead(self.frame.scene(), layout, text, Instant::now())
        }) else {
            return false;
        };
        self.apply_control(action);
        true
    }

    fn choice_key(&mut self, event: &KeyEvent) -> bool {
        let open = self.input.choice_open();
        let focused = self
            .input
            .focused
            .as_ref()
            .and_then(|target| self.frame.scene().at_path(&target.path));
        let search = focused.is_some_and(|node| node.kind == ItemKind::SearchField);
        let editing = search || focused.is_some_and(combo_editable);
        if event.state != ElementState::Pressed {
            return open;
        }
        if !editing
            && focused.is_some_and(|node| node.kind == ItemKind::ComboBox)
            && !(self.modifiers.control_key()
                || self.modifiers.super_key()
                || self.modifiers.alt_key())
            && let Key::Character(text) = &event.logical_key
            && let Some(layout) = self.frame.layout()
        {
            if let Some(action) =
                self.input
                    .choice_typeahead(self.frame.scene(), layout, text, Instant::now())
            {
                self.apply_control(action);
            } else if open {
                self.update_editor();
            }
            return true;
        }
        if editing
            && self
                .input
                .editor
                .as_ref()
                .is_some_and(|edit| !edit.preedit.is_empty())
        {
            return false;
        }
        if !open
            && event.logical_key == Key::Named(NamedKey::Escape)
            && self.input.dismiss_combo_completion(self.frame.scene())
        {
            self.update_editor();
            return true;
        }
        if search
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Home | NamedKey::End)
            )
            && (self.modifiers.shift_key()
                || self.modifiers.control_key()
                || self.modifiers.super_key()
                || self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.choice_menu(self.frame.scene(), layout))
                    .is_none_or(|menu| menu.highlighted.is_none()))
        {
            return false;
        }
        let key = match event.logical_key {
            Key::Named(NamedKey::F4) if !event.repeat => ChoiceKey::Open,
            Key::Named(NamedKey::ArrowDown) if self.modifiers.alt_key() => {
                if event.repeat {
                    return open;
                }
                ChoiceKey::Open
            }
            Key::Named(NamedKey::ArrowUp) => ChoiceKey::Up,
            Key::Named(NamedKey::ArrowDown) => ChoiceKey::Down,
            Key::Named(NamedKey::Home) => ChoiceKey::Home,
            Key::Named(NamedKey::End) => ChoiceKey::End,
            Key::Named(NamedKey::PageUp) => ChoiceKey::PageUp,
            Key::Named(NamedKey::PageDown) => ChoiceKey::PageDown,
            Key::Named(NamedKey::Enter) => ChoiceKey::Accept,
            Key::Named(NamedKey::Space) if !editing => ChoiceKey::Accept,
            Key::Named(NamedKey::Escape) => ChoiceKey::Escape,
            _ if open
                && editing
                && (event.text.is_some()
                    || matches!(
                        event.logical_key,
                        Key::Named(
                            NamedKey::Backspace
                                | NamedKey::Delete
                                | NamedKey::ArrowLeft
                                | NamedKey::ArrowRight
                        )
                    )) =>
            {
                if !search {
                    self.input.dismiss_choice();
                    self.update_editor();
                }
                return false;
            }
            _ => return open && !search,
        };
        if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.choice_key(self.frame.scene(), layout, key))
        {
            if !event.repeat
                || !matches!(
                    input.action,
                    ControlAction::AcceptComboText | ControlAction::SubmitSearch
                )
            {
                self.apply_control(input);
            }
            true
        } else if open || self.input.choice_open() {
            self.update_editor();
            true
        } else {
            false
        }
    }

    fn adjust_range(&mut self, input: RangeInput) {
        if self
            .component
            .adjust_range_at(self.frame.scene(), &input.path, input.action)
        {
            self.refresh_scene();
        } else if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn apply_scroll_bar(&mut self, update: ScrollBarUpdate, refresh_focus: bool) {
        match update {
            ScrollBarUpdate::ViewportMoved => self.relayout_with_caret(false),
            ScrollBarUpdate::Range(input) => self.adjust_range(input),
            ScrollBarUpdate::Unchanged if refresh_focus => self.refresh_editor(false),
            ScrollBarUpdate::Unchanged => {}
        }
    }

    fn keyboard_input(&mut self, event: &KeyEvent, is_synthetic: bool) {
        #[cfg(target_os = "ios")]
        {
            let session = self.ios_edit_menu_session();
            match edit_menu_escape_key(
                event,
                is_synthetic,
                &mut self.ios_edit_menu_escape_pressed,
                session,
            ) {
                EditMenuEscapeKey::Continue => {}
                EditMenuEscapeKey::Consume => return,
                EditMenuEscapeKey::Dismiss(session) => {
                    self.dismiss_ios_edit_menu(session);
                    return;
                }
            }
        }
        if event.state == ElementState::Pressed {
            self.input.clear_editor_click();
        }
        let route = (!is_synthetic)
            .then(|| {
                self.input
                    .key_route(self.frame.scene(), self.frame.layout().map(Rc::as_ref)?)
            })
            .flatten();
        let Some(route) = route else {
            self.default_key_input(event, is_synthetic);
            return;
        };
        let (capture, bubble) = if event.state == ElementState::Pressed {
            (KeyPhase::CapturePressed, KeyPhase::Pressed)
        } else {
            (KeyPhase::CaptureReleased, KeyPhase::Released)
        };
        let key = xrack_runtime::KeyEvent {
            key: match &event.logical_key {
                Key::Character(text) => text.to_string(),
                Key::Named(key) => format!("{key:?}"),
                Key::Dead(_) => "Dead".into(),
                Key::Unidentified(_) => "Unidentified".into(),
            },
            text: event.text.as_deref().unwrap_or_default().to_owned(),
            repeat: event.repeat,
            modifiers: self.input_modifiers(),
        };
        if let Some(result) = self.frame.layout().and_then(|layout| {
            route.dispatch(
                &mut self.component,
                self.frame.scene(),
                layout,
                capture,
                &key,
            )
        }) {
            if result == EventResult::Accept {
                self.input.cancel_shortcut_sequence();
                if event.state == ElementState::Released {
                    if let Some(key) = activation_key_value(&event.logical_key) {
                        self.input.key_release_target(key);
                    }
                    if let Some(key) = navigation_key_value(&event.logical_key) {
                        self.input.discard_range_key(key);
                    }
                }
                self.refresh_scene();
                return;
            }
            self.refresh_after_update(false);
        }
        if self.input.focused.as_ref() != Some(route.focused())
            || self.default_key_input(event, is_synthetic)
            || self.input.focused.as_ref() != Some(route.focused())
        {
            return;
        }
        if self
            .frame
            .layout()
            .and_then(|layout| {
                route.dispatch(
                    &mut self.component,
                    self.frame.scene(),
                    layout,
                    bubble,
                    &key,
                )
            })
            .is_some()
        {
            self.refresh_after_update(false);
        }
    }

    fn default_key_input(&mut self, event: &KeyEvent, is_synthetic: bool) -> bool {
        #[cfg(target_os = "android")]
        if self.android_back_key(event) {
            return true;
        }
        if !is_synthetic
            && event.logical_key == Key::Named(NamedKey::Tab)
            && self
                .modifiers
                .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER)
            && self.shortcut_key(event)
        {
            return true;
        }
        if event.state == ElementState::Pressed
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Tab | NamedKey::Escape)
            )
        {
            self.input.cancel_shortcut_sequence();
            self.input.reset_list_typeahead();
        }
        if event.state == ElementState::Pressed && event.logical_key == Key::Named(NamedKey::Escape)
        {
            if self.cancel_drag() {
                return true;
            }
            if self.input.button_hold_deadline().is_some() {
                self.input.cancel_press();
                self.update_editor();
                return true;
            }
            if self.input.cancel_slider_preview()
                || self.input.has_switch_preview()
                || self.input.tab_move_active()
                || self.input.cancel_table_drag_selection()
                || self.input.cancel_table_row_move()
                || self.input.cancel_delay()
            {
                self.cancel_direct_scroll();
                self.update_editor();
                return true;
            }
        }
        // Android can deliver the preceding shortcut's key-up after a new touch
        // has started. Only key presses interrupt the pointer's scroll/tap route.
        if event.state == ElementState::Pressed {
            self.cancel_direct_scroll_with_key(Some(&event.logical_key));
        }
        if event.state == ElementState::Pressed && event.logical_key != Key::Named(NamedKey::Tab) {
            let dismissed = self.dismiss_tooltip();
            if dismissed && event.logical_key == Key::Named(NamedKey::Escape) {
                return true;
            }
        }
        if event.logical_key == Key::Named(NamedKey::Tab)
            && event.state == ElementState::Pressed
            && !event.repeat
        {
            self.pending_clipboard = None;
            self.commit_spin();
            if self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path))
            {
                let origin = self.input.tab_edit_origin(self.frame.scene());
                if self
                    .input
                    .editor
                    .as_ref()
                    .is_none_or(|editor| editor.preedit.is_empty())
                {
                    let result = self.commit_table_edit();
                    if result == TableEditCommit::Kept {
                        return true;
                    }
                    if matches!(
                        result,
                        TableEditCommit::Changed | TableEditCommit::Unchanged
                    ) && let Some(origin) = origin
                        && self.continue_table_edit(&origin, self.modifiers.shift_key())
                    {
                        return true;
                    }
                } else if origin.is_some() {
                    return true;
                } else {
                    self.input.cancel_table_edit();
                }
            }
            self.input.dismiss_choice();
            self.input.dismiss_menu();
            if self.frame.layout().is_some_and(|layout| {
                self.input
                    .focus_next(self.frame.scene(), layout, self.modifiers.shift_key())
            }) {
                self.relayout();
            } else {
                self.update_editor();
            }
            return true;
        }
        if self.context_menu_key(event)
            || !is_synthetic && self.shortcut_key(event)
            || self.menu_key(event)
        {
            return true;
        }
        if !is_synthetic && self.editor_return(event) {
            return true;
        }
        if self.choice_key(event)
            || self.tab_close_key(event)
            || !is_synthetic && self.list_typeahead_key(event)
            || self.table_edit_key(event)
            || self.selection_key(event)
            || self.tree_toggle_key(event)
            || self.dialog_key(event)
            || self.spin_key(event)
            || self.text_key(event)
            || self.table_clipboard_key(event)
            || self.navigation_key(event)
        {
            return true;
        }
        let Some(key) = activation_key_value(&event.logical_key).filter(|_| !event.repeat) else {
            return false;
        };
        if !self.input.focused.as_ref().is_some_and(|target| {
            self.frame
                .scene()
                .at_path(&target.path)
                .is_some_and(|node| {
                    node.kind != ItemKind::FocusScope
                        && !self.input.is_text_editor(node, target)
                        && !spin_editable(node)
                })
        }) {
            return false;
        }
        if event.state == ElementState::Pressed {
            self.input.key_press_with_scene(self.frame.scene(), key);
            if let Some(layout) = self.frame.layout() {
                let now = Instant::now();
                self.input
                    .begin_key_delay(self.frame.scene(), layout, key, now);
                self.input
                    .begin_key_button_hold(self.frame.scene(), layout, key, now);
            }
            self.flush_button_press_events();
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        } else {
            let target = self.input.key_release_with_scene(self.frame.scene(), key);
            let target = target.map(|target| {
                self.frame
                    .layout()
                    .and_then(|layout| {
                        self.input
                            .current_item_delegate(self.frame.scene(), layout, &target)
                    })
                    .unwrap_or(target)
            });
            if target.is_some() {
                self.last_button_click = None;
            }
            self.activate(target, xrack_runtime::action_trace::Origin::Keyboard);
        }
        true
    }

    fn tab_close_key(&mut self, event: &KeyEvent) -> bool {
        let modifiers = self.input_modifiers();
        if event.state != ElementState::Pressed
            || event.repeat
            || event.logical_key != Key::Named(NamedKey::Delete)
            || modifiers.shift
            || modifiers.control
            || modifiers.alt
            || modifiers.meta
        {
            return false;
        }
        let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.focused_tab_close(self.frame.scene(), layout))
        else {
            return false;
        };
        self.apply_control(action);
        true
    }

    #[cfg(any(target_os = "android", test))]
    fn android_back_key(&mut self, event: &KeyEvent) -> bool {
        if event.logical_key != Key::Named(NamedKey::BrowserBack) {
            return false;
        }
        // One physical Back gesture dismisses at most one layer. Its key-up
        // and repeated key-down events must not reach the layer underneath.
        if event.state != ElementState::Pressed || event.repeat {
            return true;
        }
        let Some(target) = self.android_back_target() else {
            return false;
        };
        self.perform_android_back(target);
        true
    }

    #[cfg(any(target_os = "android", test))]
    fn android_back_target(&self) -> Option<AndroidBackTarget> {
        let (scene, layout) = self.frame.prepared()?.parts();
        if self.input.menu_open() || self.input.choice_open() {
            return Some(
                self.accessibility_escape()
                    .map_or(AndroidBackTarget::Blocked, AndroidBackTarget::Escape),
            );
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return Some(AndroidBackTarget::Blocked);
        }
        if self.input.tooltip_popup(scene, layout).is_some() {
            return Some(AndroidBackTarget::Tooltip);
        }
        if let Some(escape) = self
            .input
            .dismiss_focused_swipe(scene, layout)
            .and_then(|action| self.escape_control(action))
            .or_else(|| self.accessibility_escape())
        {
            return Some(AndroidBackTarget::Escape(escape));
        }
        (!layout.dialog_paths().is_empty()
            || layout
                .overlay_paths()
                .iter()
                .any(|path| self.input.allows_popup(layout, path))
            || self.input.window_stack_back(scene, layout)
                == xrack_layout::WindowStackBack::Ambiguous)
            .then_some(AndroidBackTarget::Blocked)
    }

    #[cfg(any(target_os = "android", test))]
    fn perform_android_back(&mut self, target: AndroidBackTarget) {
        match target {
            AndroidBackTarget::Escape(AccessibilityEscape::Control { target, action }) => {
                self.apply_control(ControlInput {
                    path: target.path,
                    action,
                });
            }
            AndroidBackTarget::Escape(request) => self.perform_accessibility_escape(request),
            AndroidBackTarget::Tooltip => {
                self.dismiss_tooltip();
            }
            AndroidBackTarget::Blocked => {}
        }
    }

    #[cfg(target_os = "android")]
    fn clear_android_back_gesture(&mut self) -> Option<AndroidBackGesture> {
        if self.input.set_system_back_offset(None)
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
        self.android_back_gesture.take()
    }

    #[cfg(target_os = "android")]
    fn android_back_motion(&mut self, phase: TouchPhase, id: u64, x: f32) -> bool {
        let Some(gesture) = &mut self.android_back_gesture else {
            return false;
        };
        // NativeActivity hands app-side gesture movement to its native input queue.
        // Paint the live stack with that movement while the system owns commit/cancel.
        if phase == TouchPhase::Moved
            && !self.reduce_motion
            && let AndroidBackTarget::Escape(AccessibilityEscape::Control {
                target,
                action: ControlAction::StackBack { .. },
            }) = &gesture.target
        {
            let (contact, start) = *gesture.contact.get_or_insert((id, x));
            if contact == id {
                let offset = ((x - start) * 0.18).clamp(-28.0, 28.0);
                if self
                    .input
                    .set_system_back_offset(Some((target.path.clone(), offset)))
                    && let Some(state) = &self.state
                {
                    state.window.request_redraw();
                }
            }
        }
        true
    }

    fn navigation_key(&mut self, event: &KeyEvent) -> bool {
        if event.logical_key == Key::Named(NamedKey::BrowserBack)
            || self.modifiers.alt_key() && event.logical_key == Key::Named(NamedKey::ArrowLeft)
        {
            return event.state == ElementState::Pressed && !event.repeat && self.back_in_stack();
        }
        let Some(key) = navigation_key_value(&event.logical_key) else {
            return false;
        };
        let modifiers = self.input_modifiers();
        if event.state == ElementState::Pressed
            && modifiers.primary
            && modifiers.shift
            && !modifiers.alt
            && let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.tab_move_key(self.frame.scene(), layout, key))
        {
            if let Some(action) = action {
                self.apply_control(action);
            }
            return true;
        }
        if event.state == ElementState::Pressed
            && self.modifiers.alt_key()
            && !self.modifiers.shift_key()
            && !self.modifiers.control_key()
            && !self.modifiers.super_key()
            && let Some(action) = self.frame.layout().and_then(|layout| {
                self.input
                    .table_row_move_key(self.frame.scene(), layout, key)
            })
        {
            self.apply_control(action);
            return true;
        }
        if event.state == ElementState::Pressed
            && let Some(update) = self
                .frame
                .layout()
                .and_then(|layout| self.input.scroll_bar_key(self.frame.scene(), layout, key))
        {
            self.apply_scroll_bar(update, false);
            return true;
        }
        if event.state == ElementState::Pressed
            && let Some(input) = self
                .frame
                .layout()
                .and_then(|layout| self.input.split_key(self.frame.scene(), layout, key))
        {
            self.apply_split_resize(input);
            return true;
        }
        if let Some(input) = self.frame.layout().and_then(|layout| {
            self.input.slider_key(
                self.frame.scene(),
                layout,
                key,
                event.state == ElementState::Pressed,
            )
        }) {
            self.adjust_range(input);
            return true;
        }
        if event.state == ElementState::Pressed
            && self.frame.layout().is_some_and(|layout| {
                self.input
                    .calendar_page_key(self.frame.scene(), layout, key)
            })
        {
            self.relayout();
            return true;
        }
        let operation = self.row_selection(true);
        if event.state == ElementState::Pressed
            && let Some(input) = self.frame.layout().and_then(|layout| {
                self.input
                    .tree_key_with_selection(self.frame.scene(), layout, key, operation)
                    .or_else(|| {
                        self.input.list_key_with_selection(
                            self.frame.scene(),
                            layout,
                            key,
                            operation,
                        )
                    })
                    .or_else(|| self.input.group_key(self.frame.scene(), layout, key))
                    .or_else(|| {
                        self.input
                            .page_indicator_key(self.frame.scene(), layout, key)
                    })
                    .or_else(|| self.input.calendar_key(self.frame.scene(), layout, key))
                    .or_else(|| self.input.tumbler_key(self.frame.scene(), layout, key))
                    .or_else(|| {
                        self.input
                            .swipe_delegate_key(self.frame.scene(), layout, key)
                    })
                    .or_else(|| self.input.swipe_key(self.frame.scene(), layout, key))
            })
        {
            self.apply_control(input);
            return true;
        }
        false
    }

    fn back_in_stack(&mut self) -> bool {
        let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.stack_back(self.frame.scene(), layout))
        else {
            return false;
        };
        self.apply_control(action);
        true
    }

    fn tree_toggle_key(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed
            || event.repeat
            || !matches!(
                event.logical_key,
                Key::Named(NamedKey::Enter | NamedKey::Space)
            )
        {
            return false;
        }
        let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.tree_toggle(self.frame.scene(), layout))
        else {
            return false;
        };
        self.apply_control(action);
        true
    }

    fn row_selection(&self, keyboard: bool) -> RowSelection {
        RowSelection::from_modifiers(self.input_modifiers(), keyboard)
    }

    fn selection_key(&mut self, event: &KeyEvent) -> bool {
        let key = match &event.logical_key {
            Key::Named(NamedKey::Space) => " ",
            Key::Named(NamedKey::Escape) => "Escape",
            Key::Character(key) => key.as_str(),
            _ => return false,
        };
        let input = self.frame.layout().and_then(|layout| {
            self.input
                .selection_key_action(self.frame.scene(), layout, key, self.input_modifiers())
        });
        let Some(input) = input else {
            return false;
        };
        if event.state == ElementState::Pressed && !event.repeat {
            self.apply_control(input);
        }
        true
    }

    fn window_chrome_press(&mut self) -> bool {
        let edge = self.window_resize_cursor();
        let (Some(layout), Some(state)) = (self.frame.layout(), &mut self.state) else {
            return false;
        };
        if state.presentation.observed().full_screen
            || state.is_native_full_screen()
            || state.presentation.is_switching_full_screen()
        {
            return false;
        }
        if edge.is_some_and(|edge| state.begin_client_resize(edge)) {
            self.input.cancel_press();
        } else if !self.input.arm_window_move(self.frame.scene(), layout) {
            return false;
        }
        self.pending_clipboard = None;
        self.input.cancel_shortcut_sequence();
        self.dismiss_tooltip();
        true
    }

    fn left_pointer(&mut self, state: ElementState, click: Option<PointerClick>) {
        self.left_pointer_with_mode(state, click, false);
    }

    fn left_pointer_with_mode(
        &mut self,
        state: ElementState,
        click: Option<PointerClick>,
        replay: bool,
    ) {
        let previous_button = if state == ElementState::Released {
            self.last_button_click.take()
        } else {
            None
        };
        let previous_click = if state == ElementState::Released {
            self.last_pointer_click.take()
        } else {
            None
        };
        if state == ElementState::Released && self.input.table_row_move_claimed() {
            let action = self
                .frame
                .layout()
                .and_then(|layout| self.input.finish_table_row_move(self.frame.scene(), layout));
            if let Some(action) = action {
                self.apply_control(action);
            } else {
                self.input.cancel_table_row_move();
                self.update_editor();
            }
            return;
        }
        if state == ElementState::Released && self.input.table_drag_selection_claimed() {
            let action = self.frame.layout().and_then(|layout| {
                self.input
                    .finish_table_drag_selection(self.frame.scene(), layout)
            });
            if let Some(action) = action {
                self.apply_control(action);
            } else {
                self.input.cancel_table_drag_selection();
                self.update_editor();
            }
            return;
        }
        if state == ElementState::Released
            && let Some(point) = self.input.drag_position()
            && self.finish_drag(point)
        {
            return;
        }
        if state == ElementState::Pressed {
            self.pending_clipboard = None;
            if self.frame.layout().is_some_and(|layout| {
                self.input.menu_press(self.frame.scene(), layout)
                    || self.input.choice_press(self.frame.scene(), layout)
            }) {
                self.update_editor();
                return;
            }
            if self.input.pointer_on_stack_slide() {
                return;
            }
            if let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.popup_outside_press(self.frame.scene(), layout))
            {
                self.apply_control(action);
            }
            if let Some(update) = self
                .frame
                .layout()
                .and_then(|layout| self.input.scroll_bar_press(self.frame.scene(), layout))
            {
                self.apply_scroll_bar(update, true);
                return;
            }
            if self
                .frame
                .layout()
                .is_some_and(|layout| self.input.dialog_pointer_press(layout))
            {
                self.update_editor();
                return;
            }
            if self.frame.layout().is_some_and(|layout| {
                self.input
                    .press_table_selection_handle(self.frame.scene(), layout)
            }) {
                self.update_editor();
                return;
            }
            if self.input.focused != self.input.hovered && !self.input.table_row_resize_cursor() {
                self.commit_spin();
            }
            if let Some(layout) = self.frame.layout() {
                if replay {
                    self.input.replay_tap_in_scene(self.frame.scene(), layout);
                } else {
                    self.input
                        .pointer_press_in_scene(self.frame.scene(), layout);
                }
            } else {
                self.input.pointer_press();
            }
            if let Some(point) = self.input.pointer_position() {
                if let Some(layout) = self.frame.layout() {
                    self.input.arm_drag(self.frame.scene(), layout, point);
                    self.input.arm_table_drag_selection(
                        self.frame.scene(),
                        layout,
                        self.modifiers.control_key() || self.modifiers.super_key(),
                    );
                }
                if !self.input.table_row_resize_cursor() {
                    let mouse_press = click
                        .as_ref()
                        .filter(|sample| !replay && sample.touch_device.is_none())
                        .map(|sample| sample.time);
                    self.place_text_caret(point, self.modifiers.shift_key(), mouse_press, false);
                }
            }
            if let Some(layout) = self.frame.layout() {
                let now = Instant::now();
                self.input
                    .begin_pointer_delay(self.frame.scene(), layout, now);
                self.input
                    .begin_pointer_button_hold(self.frame.scene(), layout, now);
                self.input.split_press(self.frame.scene(), layout);
                let _step_pressed = self.input.spin_press(self.frame.scene(), layout);
                #[cfg(target_os = "android")]
                if let Some(state) = &mut self.state {
                    // A stepper changes a number without opening an editor.
                    // A later tap on the text body restores native text input.
                    state.android_spin_step_focus = self
                        .input
                        .focused
                        .as_ref()
                        .filter(|_| _step_pressed)
                        .cloned();
                }
                #[cfg(target_os = "ios")]
                if let Some(state) = &mut self.state {
                    if !_step_pressed && self.input.hovered == self.input.focused {
                        state.ios_keyboard_dismissed_focus = None;
                    }
                    state.ios_spin_step_focus = self
                        .input
                        .focused
                        .as_ref()
                        .filter(|target| {
                            _step_pressed
                                && !state
                                    .ios_text
                                    .as_ref()
                                    .is_some_and(|input| input.editing(target))
                        })
                        .cloned();
                }
            }
            if let Some(input) = self
                .frame
                .layout()
                .and_then(|layout| self.input.slider_press(self.frame.scene(), layout))
            {
                self.adjust_range(input);
            }
            self.update_editor();
        } else if self.input.scroll_bar_captured() {
            let update = if let Some(layout) = self.frame.layout() {
                self.input
                    .release_scroll_bar(self.frame.scene(), layout)
                    .unwrap_or(ScrollBarUpdate::Unchanged)
            } else {
                self.input.finish_scroll_bar();
                ScrollBarUpdate::Unchanged
            };
            self.apply_scroll_bar(update, true);
        } else if self.input.menu_open() {
            if let Some(action) = self
                .frame
                .layout()
                .and_then(|layout| self.input.menu_release(self.frame.scene(), layout))
            {
                self.apply_control(action);
            } else {
                self.update_editor();
            }
        } else if self.input.choice_open() {
            if let Some(input) = self
                .frame
                .layout()
                .and_then(|layout| self.input.choice_release(self.frame.scene(), layout))
            {
                self.apply_control(input);
            } else {
                self.update_editor();
            }
        } else if let Some(action) = self.frame.layout().and_then(|layout| {
            self.input
                .dialog_pointer_release(self.frame.scene(), layout)
        }) {
            self.apply_control(action);
        } else if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.spin_release(self.frame.scene(), layout))
        {
            self.apply_control(input);
        } else if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.slider_release(self.frame.scene(), layout))
        {
            self.adjust_range(input);
        } else if self.input.finish_split_resize() || self.input.finish_table_resize() {
            self.layout_changed(true);
        } else if self.input.table_column_move_claimed() {
            let action = self.frame.layout().and_then(|layout| {
                self.input
                    .finish_table_column_move(self.frame.scene(), layout)
            });
            if let Some(action) = action {
                self.apply_control(action);
            } else {
                self.input.cancel_press();
                self.update_editor();
            }
        } else if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.control_part_release(self.frame.scene(), layout))
        {
            self.apply_control(input);
        } else if let Some(input) = self.input.table_header_release(
            self.frame.scene(),
            self.row_selection(false),
            self.modifiers.alt_key(),
        ) {
            self.apply_control(input);
        } else {
            let target = self.input.pointer_release_target();
            if let Some(target) = &target
                && let Some(inspector) = self.component.window_inspector(&self.base_scene)
            {
                inspector.record_click(self.frame.scene(), &target.path);
            }
            let edit_target = if self.row_selection(false) == RowSelection::Replace {
                target.as_ref()
            } else {
                None
            };
            let editing = self.frame.layout().is_some_and(|layout| {
                self.input
                    .table_cell_click(self.frame.scene(), layout, edit_target, Instant::now())
            });
            let double_button = click
                .as_ref()
                .zip(target.as_ref())
                .and_then(|(click, target)| {
                    let candidate = ButtonClick::new(
                        self.frame.scene(),
                        target,
                        click.touch_device,
                        (click.point, click.time),
                    )?;
                    if previous_button.is_some_and(|previous| candidate.follows(&previous)) {
                        Some(candidate)
                    } else {
                        self.last_button_click = Some(candidate);
                        None
                    }
                });
            let touch = click
                .as_ref()
                .is_some_and(|click| click.touch_device.is_some());
            let double_click = click.zip(target.as_ref()).and_then(|(click, target)| {
                let handle = self
                    .frame
                    .scene()
                    .interactive_at_path(&target.path)?
                    .pointer_handle()?;
                if previous_click.is_some_and(|(prior, row, previous)| {
                    prior == handle && row == target.row_key && click.follows(&previous)
                }) {
                    Some(handle)
                } else {
                    self.last_pointer_click = Some((handle, target.row_key, click));
                    None
                }
            });
            let origin = if touch {
                xrack_runtime::action_trace::Origin::Touch
            } else {
                xrack_runtime::action_trace::Origin::Mouse
            };
            self.activate_with_double_click(target, double_click, origin);
            if let (Some(click), Some(layout)) = (double_button, self.frame.layout())
                && click.deliver(&mut self.component, &self.input, self.frame.scene(), layout)
            {
                self.refresh_scene();
            }
            if editing {
                self.update_editor();
            }
        }
    }

    fn begin_direct_scroll(&mut self, contact: ScrollContact, point: Point, now: Instant) {
        let kind = match contact {
            ScrollContact::Touch(..) => ScrollGestureKind::Touch,
            ScrollContact::MousePan(_) => ScrollGestureKind::MousePan,
            ScrollContact::MouseControl(_) => ScrollGestureKind::MouseControl,
            ScrollContact::MouseViewport(_) => {
                unreachable!("a viewport pan starts with an ordinary press")
            }
        };
        let overscroll = self.input.overscroll_frame();
        let additive = kind == ScrollGestureKind::MouseControl
            && (self.modifiers.control_key() || self.modifiers.super_key());
        if self.frame.layout().is_some_and(|layout| {
            self.input.begin_scroll_gesture_with_selection(
                self.frame.scene(),
                layout,
                point,
                now,
                kind,
                additive,
            )
        }) {
            self.scroll_contact = Some(contact);
            self.pending_clipboard = None;
            if overscroll != self.input.overscroll_frame() {
                self.relayout_with_caret(false);
            } else {
                self.layout_changed(false);
            }
        }
    }

    fn requested_drag_action(&self) -> Option<DragAction> {
        xrack_runtime::KeyModifiers {
            control: self.modifiers.control_key(),
            shift: self.modifiers.shift_key(),
            ..Default::default()
        }
        .drag_action()
    }

    fn dispatch_drag(&mut self, update: DragUpdate) -> bool {
        let mut handled = false;
        for event in update.events {
            handled |= event.apply(&mut self.component, self.frame.scene());
        }
        handled
    }

    fn apply_drag(&mut self, update: DragUpdate) -> bool {
        let captured = update.captured;
        if self.dispatch_drag(update) {
            self.refresh_scene();
        }
        if captured && let Some(state) = &self.state {
            self.update_pointer_cursor();
            state.window.request_redraw();
        }
        captured
    }

    fn move_drag(&mut self, point: Point, now: Instant) -> bool {
        let requested = self.requested_drag_action();
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        let update = self
            .input
            .drag_motion_at(self.frame.scene(), layout, point, requested, now);
        self.apply_drag(update)
    }

    fn finish_drag(&mut self, point: Point) -> bool {
        let requested = self.requested_drag_action();
        let update = if let Some(layout) = self.frame.layout() {
            self.input
                .finish_drag(self.frame.scene(), layout, point, requested)
        } else {
            self.input.cancel_drag()
        };
        self.apply_drag(update)
    }

    fn cancel_drag(&mut self) -> bool {
        let update = self.input.cancel_drag();
        self.apply_drag(update)
    }

    fn flush_swipe_events(&mut self, previous: Option<&Node>) -> bool {
        let mut delivered = false;
        loop {
            if let Some(layout) = self.frame.layout() {
                self.input.reconcile_swipe(self.frame.scene(), layout);
            }
            let events = self.input.take_swipe_events();
            if events.is_empty() {
                return delivered;
            }
            delivered = true;
            for event in events {
                let scene = if event.matches(self.frame.scene()) {
                    &*self.frame.scene()
                } else {
                    previous.unwrap_or(self.frame.scene())
                };
                event.apply(&mut self.component, scene);
            }
        }
    }

    fn flush_button_press_events(&mut self) -> bool {
        self.frame.layout().is_some_and(|layout| {
            self.input
                .dispatch_button_press_events(&mut self.component, self.frame.scene(), layout)
        })
    }

    fn move_direct_scroll(&mut self, point: Point, now: Instant) -> bool {
        let was_claimed = self.input.mouse_viewport_pan_claimed();
        let was_dragging_table = self.input.scroll_table_drag_claimed();
        let moved = self.frame.layout().is_some_and(|layout| {
            self.input
                .move_scroll_gesture(self.frame.scene(), layout, point, now)
        });
        #[cfg(target_os = "ios")]
        let dismissed_keyboard = self.dismiss_ios_keyboard_for_scroll();
        #[cfg(target_os = "android")]
        self.dismiss_android_keyboard_for_scroll();
        #[cfg(not(target_os = "ios"))]
        let dismissed_keyboard = false;
        let claimed = self.input.mouse_viewport_pan_claimed();
        if self.input.has_pending_swipe_events() {
            self.refresh_after_update(false);
        } else if moved && self.input.scroll_table_drag_claimed() {
            if !was_dragging_table {
                self.update_editor();
            } else if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        } else if moved {
            self.relayout_after_scroll();
        } else if dismissed_keyboard {
            self.layout_changed(false);
        } else if claimed && !was_claimed {
            self.update_editor();
        }
        if self.flush_button_press_events() {
            self.refresh_scene();
        }
        claimed
    }

    #[cfg(target_os = "ios")]
    fn dismiss_ios_keyboard_for_scroll(&mut self) -> bool {
        if !self.input.take_scroll_keyboard_dismissal()
            || self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return false;
        }
        let (Some(state), Some(target)) = (&mut self.state, &self.input.focused) else {
            return false;
        };
        let Some(editor) = &state.ios_text else {
            return false;
        };
        if state.ios_keyboard_dismissed_focus.is_some()
            || !editor.can_dismiss_for_scroll(target)
            || !ios::software_keyboard_visible(&state.window, editor)
        {
            return false;
        }
        state.ios_keyboard_dismissed_focus = Some(target.clone());
        true
    }

    #[cfg(target_os = "android")]
    fn dismiss_android_keyboard_for_scroll(&mut self) {
        if !self.input.take_scroll_keyboard_dismissal() {
            return;
        }
        // Android IMEs can mark an already committed word for suggestions.
        self.finish_committed_suggestion();
        if !self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
            && let Some(state) = &self.state
            && let Some((native, target)) =
                state.android_text.as_ref().zip(self.input.focused.as_ref())
        {
            native.dismiss_keyboard_for_scroll(target);
        }
    }

    fn relayout_after_scroll(&mut self) {
        if self.component.scene_dirty() {
            self.sync_base_scene();
        }
        self.relayout_with_caret(false);
    }

    fn end_direct_scroll(&mut self, point: Point, now: Instant) {
        let contact = self.scroll_contact.take();
        let Some(layout) = self.frame.layout() else {
            self.cancel_direct_scroll();
            return;
        };
        let outcome = self
            .input
            .end_scroll_gesture(self.frame.scene(), layout, point, now);
        #[cfg(target_os = "ios")]
        self.dismiss_ios_keyboard_for_scroll();
        #[cfg(target_os = "android")]
        self.dismiss_android_keyboard_for_scroll();
        if self.input.has_pending_swipe_events() {
            self.refresh_after_update(false);
        }
        if outcome.scrolled {
            self.relayout_after_scroll();
        }
        if let Some(control) = outcome.control {
            self.apply_control(control);
        }
        if (outcome.tap
            || matches!(
                contact,
                Some(
                    ScrollContact::MousePan(_)
                        | ScrollContact::MouseControl(_)
                        | ScrollContact::MouseViewport(_)
                )
            ))
            && let Some(layout) = self.frame.layout()
        {
            self.input.pointer_move(self.frame.scene(), layout, point);
        }
        let previous_target = self.input.hovered.clone();
        let handled = self.flush_button_press_events();
        if handled {
            self.refresh_scene();
        }
        if outcome.tap && (!handled || previous_target == self.input.hovered) {
            let touch_device = match contact {
                Some(ScrollContact::Touch(device, _, _)) => Some(device),
                _ => None,
            };
            self.left_pointer_with_mode(ElementState::Pressed, None, true);
            self.left_pointer(
                ElementState::Released,
                Some(PointerClick {
                    touch_device,
                    point,
                    time: now,
                }),
            );
            self.input.pointer_leave();
        } else if !matches!(contact, Some(ScrollContact::MousePan(_))) {
            self.last_pointer_click = None;
            self.last_button_click = None;
        }
        self.layout_changed(false);
    }

    fn cancel_direct_scroll(&mut self) {
        self.cancel_direct_scroll_with_key(None);
    }

    fn cancel_direct_scroll_with_key(&mut self, key: Option<&Key>) {
        self.touch_hold = None;
        if self.pointer_capture.as_ref().is_some_and(|capture| {
            self.scroll_contact.map(PointerContact::for_scroll) == Some(capture.contact)
        }) {
            self.cancel_pointer();
        }
        let range_capture = self.input.touch_range_captured();
        let split_capture = match self.scroll_contact {
            Some(ScrollContact::Touch(_, _, TouchRoute::Split)) => {
                self.input.finish_split_resize();
                self.input.pointer_leave();
                true
            }
            Some(ScrollContact::Touch(_, _, TouchRoute::Direct)) => {
                self.input.finish_touch_scroll_bar();
                self.input.finish_touch_range();
                false
            }
            _ => false,
        };
        self.scroll_contact = None;
        let preview = self.input.tab_move_active()
            || self.input.tumbler_preview().is_some()
            || self.input.has_switch_preview()
            || self.input.has_swipe_preview()
            || self.input.drawer_preview().is_some()
            || self.input.has_overscroll();
        let table_drag = self.input.cancel_scroll_table_drag();
        match (self.frame.layout(), key) {
            (Some(layout), Some(Key::Named(NamedKey::Tab))) => self
                .input
                .cancel_scroll_gesture_for_picker_key(self.frame.scene(), layout, false),
            (Some(layout), Some(key)) if activation_key_value(key).is_some() => self
                .input
                .cancel_scroll_gesture_for_picker_key(self.frame.scene(), layout, true),
            _ => self.input.cancel_scroll_gesture(),
        }
        if self.input.has_pending_swipe_events() {
            self.refresh_after_update(false);
        } else if preview || self.component.scene_dirty() {
            self.relayout_after_scroll();
        } else if (table_drag || range_capture || split_capture)
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
    }

    fn touch_event(&mut self, touch: Touch) {
        let Some(state) = &self.state else {
            return;
        };
        let point = touch
            .location
            .to_logical::<f32>(state.window.scale_factor());
        let point = Point {
            x: point.x,
            y: point.y,
        };
        #[cfg(target_os = "android")]
        if self.android_back_motion(touch.phase, touch.id, point.x) {
            return;
        }
        #[cfg(target_os = "android")]
        if touch.phase == TouchPhase::Started
            && self
                .input
                .focused
                .as_ref()
                .and_then(|target| self.frame.layout()?.at_path(&target.path))
                .is_some_and(|item| item.visible_window_bounds(item.bounds).contains(point))
        {
            self.finish_committed_suggestion();
        }
        #[cfg(target_os = "android")]
        if touch.phase == TouchPhase::Started
            && self.frame.layout().is_some_and(|layout| {
                self.input
                    .touch_text_target(self.frame.scene(), layout, point)
                    .is_some()
            })
            && let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.android_text.as_mut())
        {
            native.request_keyboard();
        }
        self.update_touch(
            touch.device_id,
            touch.id,
            touch.phase,
            point,
            Instant::now(),
        );
    }

    fn update_touch(
        &mut self,
        device: DeviceId,
        id: u64,
        phase: TouchPhase,
        point: Point,
        now: Instant,
    ) {
        let contact = PointerContact::Touch(device, id);
        if phase == TouchPhase::Started {
            self.dismiss_tooltip();
        }
        if self.update_selection_handle_drag(contact, phase, point) {
            return;
        }
        if phase == TouchPhase::Started
            && self.input.touch_selection_target().is_some()
            && !self
                .touch_hold
                .as_ref()
                .is_some_and(|hold| matches!(hold.kind, TouchHoldKind::SelectingText { .. }))
        {
            self.input.set_touch_selection_handles(false);
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        }
        if let Some(layout) = self.frame.layout() {
            let (consumed, events) = self.scale_rotate.touch(
                &scale_rotate::Context {
                    scene: self.frame.scene(),
                    layout,
                    input: &self.input,
                },
                scale_rotate::ContactId(device, id),
                scale_rotate::phase(phase),
                point,
            );
            self.apply_scale_rotate_batch(events);
            if consumed {
                self.touch_hold = None;
                self.input.finish_touch_selection_scroll();
                return;
            }
        }
        if self.update_touch_hold(contact, phase, point) {
            return;
        }
        let route = match self.scroll_contact {
            Some(ScrollContact::Touch(current_device, current_id, route))
                if current_device == device && current_id == id =>
            {
                Some(route)
            }
            _ => None,
        };
        if matches!(route, Some(TouchRoute::Split)) {
            if matches!(phase, TouchPhase::Moved | TouchPhase::Ended)
                && self.input.split_resize_active()
                && self.input.pointer_position() != Some(point)
                && let Some(layout) = self.frame.layout()
            {
                self.input.pointer_move(self.frame.scene(), layout, point);
                if let Some(resize) = self.input.split_drag(self.frame.scene(), layout) {
                    self.apply_split_resize(resize);
                }
            }
            if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                self.cancel_direct_scroll();
                self.update_editor();
            }
            return;
        }
        let owned = route.is_some();
        match phase {
            TouchPhase::Started
                if self.scroll_contact.is_none()
                    && self.input.drag_position().is_none()
                    && !self.input.split_resize_active()
                    && !self.input.scroll_bar_captured() =>
            {
                if self.input.menu_open() {
                    self.begin_direct_scroll(
                        ScrollContact::Touch(device, id, TouchRoute::Direct),
                        point,
                        now,
                    );
                    return;
                }
                if let Some(update) = self.frame.layout().and_then(|layout| {
                    self.input
                        .touch_scroll_bar_press(self.frame.scene(), layout, point)
                }) {
                    self.scroll_contact =
                        Some(ScrollContact::Touch(device, id, TouchRoute::Direct));
                    self.apply_scroll_bar(update, true);
                    return;
                }
                if let Some(layout) = self.frame.layout()
                    && self
                        .input
                        .touch_range_press(self.frame.scene(), layout, point)
                {
                    self.scroll_contact =
                        Some(ScrollContact::Touch(device, id, TouchRoute::Direct));
                    if let Some(action) = self.input.slider_press(self.frame.scene(), layout) {
                        self.adjust_range(action);
                    } else {
                        self.update_editor();
                    }
                    return;
                }
                if let Some(layout) = self.frame.layout()
                    && self
                        .input
                        .touch_split_press(self.frame.scene(), layout, point)
                {
                    self.scroll_contact = Some(ScrollContact::Touch(device, id, TouchRoute::Split));
                    self.pending_clipboard = None;
                    self.update_editor();
                    return;
                }
                self.begin_direct_scroll(
                    ScrollContact::Touch(device, id, TouchRoute::Direct),
                    point,
                    now,
                );
                if self.scroll_contact.is_some()
                    && let Some(layout) = self.frame.layout()
                {
                    self.input
                        .arm_touch_drag(self.frame.scene(), layout, point, now);
                }
                if matches!(self.scroll_contact, Some(ScrollContact::Touch(current_device, current_id, _))
                    if current_device == device && current_id == id)
                {
                    self.arm_touch_hold(contact, point, now);
                    self.start_pointer(PointerContact::Touch(device, id), point, now);
                }
            }
            TouchPhase::Moved if owned && self.input.touch_range_captured() => {
                self.move_touch_range(point);
            }
            TouchPhase::Ended if owned && self.input.touch_range_captured() => {
                self.move_touch_range(point);
                let released = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.slider_release(self.frame.scene(), layout));
                self.input.finish_touch_range();
                self.scroll_contact = None;
                if let Some(action) = released {
                    self.adjust_range(action);
                } else {
                    self.update_editor();
                }
            }
            TouchPhase::Moved if owned && self.input.scroll_bar_captured() => {
                if let Some(update) = self.frame.layout().map(|layout| {
                    self.input
                        .touch_scroll_bar_drag(self.frame.scene(), layout, point)
                }) {
                    self.apply_scroll_bar(update, false);
                }
            }
            TouchPhase::Moved if owned => {
                let dragging = self.move_drag(point, now);
                if !dragging {
                    self.move_direct_scroll(point, now);
                }
                let kind = if dragging || self.input.direct_pointer_claimed() {
                    PointerEventKind::Cancel
                } else {
                    PointerEventKind::Move
                };
                self.advance_pointer(PointerContact::Touch(device, id), point, kind);
            }
            TouchPhase::Ended if owned && self.input.scroll_bar_captured() => {
                self.scroll_contact = None;
                let update = if let Some(layout) = self.frame.layout() {
                    self.input
                        .release_touch_scroll_bar(self.frame.scene(), layout, point)
                        .unwrap_or(ScrollBarUpdate::Unchanged)
                } else {
                    self.input.finish_touch_scroll_bar();
                    ScrollBarUpdate::Unchanged
                };
                self.apply_scroll_bar(update, true);
            }
            TouchPhase::Cancelled if owned && self.input.finish_touch_scroll_bar() => {
                self.scroll_contact = None;
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            TouchPhase::Ended if owned => {
                let contact = PointerContact::Touch(device, id);
                if self.finish_drag(point) {
                    self.advance_pointer(contact, point, PointerEventKind::Cancel);
                    self.scroll_contact = None;
                } else {
                    self.release_pointer(contact, point, now);
                    self.end_direct_scroll(point, now);
                }
            }
            TouchPhase::Cancelled if owned => {
                self.cancel_drag();
                self.cancel_direct_scroll();
            }
            TouchPhase::Started => {
                self.start_additional_touch(PointerContact::Touch(device, id), point, now)
            }
            phase => self.advance_pointer(
                PointerContact::Touch(device, id),
                point,
                match phase {
                    TouchPhase::Moved => PointerEventKind::Move,
                    TouchPhase::Ended => PointerEventKind::Up,
                    _ => PointerEventKind::Cancel,
                },
            ),
        }
    }

    fn arm_touch_hold(&mut self, contact: PointerContact, point: Point, now: Instant) {
        #[cfg(target_os = "ios")]
        if self
            .state
            .as_ref()
            .and_then(|state| state.file_drop.as_ref())
            .is_some_and(|bridge| bridge.can_drag_text_at(point))
        {
            // UIKit can cancel winit's touch when lifting selected text. The
            // native recognizer follows the hold through the finger's release.
            self.touch_hold = None;
            return;
        }
        self.touch_hold = self.frame.layout().and_then(|layout| {
            let hold_deadline = now + Duration::from_millis(500);
            #[cfg(target_os = "android")]
            if let Some(source) =
                self.file_drags
                    .source_at(self.frame.scene(), layout, &self.input, point)
            {
                return Some(TouchHold {
                    contact,
                    origin: point,
                    deadline: Some(hold_deadline),
                    kind: TouchHoldKind::FileDrag(source),
                });
            }
            let (kind, deadline) = if let Some(target) =
                self.input
                    .touch_context_menu_target(self.frame.scene(), layout, point)
            {
                (TouchHoldKind::ContextMenu(target), hold_deadline)
            } else if let Some(target) =
                self.input
                    .touch_text_target(self.frame.scene(), layout, point)
            {
                PointerCaret::new(
                    &self.input,
                    self.frame.scene(),
                    layout,
                    &target,
                    point,
                    point,
                    false,
                )?;
                (TouchHoldKind::Editor(target), hold_deadline)
            } else {
                let (tooltip, deadline) =
                    self.input
                        .touch_tooltip_at(self.frame.scene(), layout, point, now)?;
                (TouchHoldKind::Tooltip(tooltip), deadline)
            };
            Some(TouchHold {
                contact,
                origin: point,
                deadline: Some(deadline),
                kind,
            })
        });
    }

    fn tick_touch_hold(&mut self, now: Instant) {
        // Android drains input before drawing. Touch events that arrive during
        // a stalled frame must reach us before they can be outrun by this timer.
        #[cfg(target_os = "android")]
        let now = self.input_batch_started_at.unwrap_or(now);
        let Some(selection) = self
            .touch_hold
            .take_if(|selection| selection.deadline.is_some_and(|deadline| deadline <= now))
        else {
            return;
        };
        if self.input.direct_pointer_claimed()
            || self.input.drag_position().is_some()
            || self.scroll_contact.map(PointerContact::for_scroll) != Some(selection.contact)
            || self.pointer_capture.as_ref().is_some_and(|capture| {
                capture.contact == selection.contact
                    && (capture.sequence.press_and_hold_deadline().is_some()
                        || capture.sequence.press_and_hold_triggered())
            })
        {
            return;
        }
        let target = match selection.kind {
            #[cfg(target_os = "android")]
            TouchHoldKind::FileDrag(source) => {
                // NativeActivity sends touches to winit before ordinary Android children see them.
                let current = self.frame.layout().and_then(|layout| {
                    self.file_drags.source_at(
                        self.frame.scene(),
                        layout,
                        &self.input,
                        selection.origin,
                    )
                });
                if current == Some(source) && self.file_drags.begin(source) {
                    self.cancel_pointer_contact(selection.contact);
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                }
                return;
            }
            TouchHoldKind::ContextMenu(target) => {
                if self.input.delay_deadline().is_none()
                    && self.input.button_hold_deadline().is_none()
                    && self.frame.layout().is_some_and(|layout| {
                        self.input.open_touch_context_menu(
                            self.frame.scene(),
                            layout,
                            target,
                            selection.origin,
                        )
                    })
                {
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                    self.update_editor();
                }
                return;
            }
            TouchHoldKind::Tooltip(candidate) => {
                if self.input.delay_deadline().is_none()
                    && self.input.button_hold_deadline().is_none()
                    && self.input.table_touch_hold_deadline().is_none()
                    && let Some(layout) = self.frame.layout()
                    && self.input.show_touch_tooltip(
                        self.frame.scene(),
                        layout,
                        candidate,
                        selection.origin,
                        now,
                    )
                {
                    self.cancel_direct_scroll();
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                }
                return;
            }
            TouchHoldKind::Editor(target) => target,
            TouchHoldKind::SelectingText { .. } => return,
        };
        self.cancel_drag();
        self.cancel_direct_scroll();
        if self.input.focused.as_ref() != Some(&target) {
            self.commit_spin();
        }
        #[cfg(target_os = "android")]
        if self.input.focused.as_ref() == Some(&target) {
            self.finish_committed_suggestion();
        }
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return;
        };
        if self
            .input
            .touch_text_target(self.frame.scene(), layout, selection.origin)
            .as_ref()
            != Some(&target)
        {
            return;
        }
        let Some(caret) = PointerCaret::new(
            &self.input,
            self.frame.scene(),
            layout,
            &target,
            selection.origin,
            selection.origin,
            false,
        ) else {
            return;
        };
        if self
            .input
            .focus_text_from_touch(self.frame.scene(), layout, target.clone())
            && caret.place(
                &state.renderer.text,
                &mut self.input,
                self.frame.scene(),
                layout,
            )
            && let Some(node) = target.node_in(self.frame.scene())
        {
            self.pending_clipboard = None;
            self.input
                .apply_text_selection(self.frame.scene(), TextCommand::SelectWord);
            self.input.set_touch_selection_handles(true);
            self.touch_hold = Some(TouchHold {
                deadline: None,
                kind: TouchHoldKind::SelectingText {
                    target,
                    value: self.input.editor_value(node).into_owned(),
                },
                ..selection
            });
            self.update_editor();
        }
    }

    fn update_touch_hold(
        &mut self,
        contact: PointerContact,
        phase: TouchPhase,
        point: Point,
    ) -> bool {
        let Some(selection) = self.touch_hold.as_ref() else {
            return false;
        };
        if selection.contact != contact {
            if selection.deadline.is_none() {
                return true;
            }
            if phase == TouchPhase::Started {
                self.touch_hold = None;
            }
            return false;
        }
        let distance = (point.x - selection.origin.x).hypot(point.y - selection.origin.y);
        if selection.deadline.is_some() {
            // A queued release or swipe can arrive after the clock deadline.
            // Only the event-loop timer can activate a hold while contact continues.
            if distance > TOUCH_HOLD_SLOP
                || matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled)
            {
                self.touch_hold = None;
            }
            return false;
        }
        let Some(selection) = self.touch_hold.take() else {
            return false;
        };
        let TouchHoldKind::SelectingText { target, value } = &selection.kind else {
            return false;
        };
        let current = self.touch_text_selection_is_current(target, value);
        if let (Some(state), Some(layout)) = (&self.state, self.frame.layout())
            && current
            && matches!(phase, TouchPhase::Moved | TouchPhase::Ended)
            && distance > TOUCH_HOLD_SLOP
            && let Some(caret) = PointerCaret::new(
                &self.input,
                self.frame.scene(),
                layout,
                target,
                selection.origin,
                point,
                true,
            )
        {
            caret.during_touch_drag().place(
                &state.renderer.text,
                &mut self.input,
                self.frame.scene(),
                layout,
            );
        } else {
            self.input.finish_touch_selection_scroll();
        }
        if phase == TouchPhase::Moved {
            self.touch_hold = Some(selection);
        } else {
            self.input.finish_touch_selection_scroll();
            if phase == TouchPhase::Ended && current {
                self.open_touch_selection_menu(target.clone(), point);
            }
        }
        self.update_editor();
        true
    }

    fn update_selection_handle_drag(
        &mut self,
        contact: PointerContact,
        phase: TouchPhase,
        point: Point,
    ) -> bool {
        if let Some(drag) = self.selection_handle_drag.take() {
            if drag.contact != contact {
                self.selection_handle_drag = Some(drag);
                return true;
            }
            if matches!(phase, TouchPhase::Moved | TouchPhase::Ended)
                && drag.selection.is_current(&self.input, self.frame.scene())
                && let (Some(state), Some(layout)) = (&self.state, self.frame.layout())
            {
                drag.selection.update(
                    &state.renderer.text,
                    &mut self.input,
                    self.frame.scene(),
                    layout,
                    point,
                );
                if phase == TouchPhase::Ended {
                    self.input.finish_touch_selection_scroll();
                    self.open_touch_selection_menu(drag.selection.target, point);
                } else {
                    self.selection_handle_drag = Some(drag);
                }
            } else {
                self.input.finish_touch_selection_scroll();
                if phase == TouchPhase::Moved {
                    self.selection_handle_drag = Some(drag);
                }
            }
            self.update_editor();
            return true;
        }
        if phase != TouchPhase::Started || self.scroll_contact.is_some() {
            return false;
        }
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return false;
        };
        let Some(selection) = TouchSelectionDrag::begin(
            &state.renderer.text,
            &mut self.input,
            self.frame.scene(),
            layout,
            point,
        ) else {
            return false;
        };
        self.pending_clipboard = None;
        self.input.dismiss_menu();
        self.selection_handle_drag = Some(SelectionHandleDrag { contact, selection });
        self.update_editor();
        true
    }

    fn touch_text_selection_is_current(&self, target: &Target, value: &str) -> bool {
        self.input.touch_selection_target() == Some(target)
            && self.input.editor_active(&target.path)
            && target
                .node_in(self.frame.scene())
                .is_some_and(|node| self.input.editor_value(node) == value)
    }

    fn open_touch_selection_menu(&mut self, target: Target, mut point: Point) {
        let (Some(state), Some(layout)) = (&mut self.state, self.frame.layout()) else {
            return;
        };
        let handles =
            state
                .renderer
                .text
                .touch_selection_handles(self.frame.scene(), layout, &self.input);
        for handle in handles {
            point.y = point.y.max(handle.center.y + 14.0);
        }
        self.input
            .open_touch_text_menu(self.frame.scene(), layout, target, point);
        #[cfg(target_os = "ios")]
        if self.input.menu_open() {
            if state.ios_edit_menu.is_none() {
                state.ios_edit_menu = self.events.as_ref().and_then(|events| {
                    ios::edit_menu::EditMenu::new(&state.window, events.clone())
                });
            }
            if let Some(menu) = &state.ios_edit_menu
                && let Some(snapshot) = self.input.take_native_text_menu()
            {
                if let Some(anchor) = state.renderer.text.editor_menu_anchor(
                    self.frame.scene(),
                    layout,
                    &mut self.input,
                    state.ios_keyboard_occlusion.floating(),
                ) {
                    menu.present(snapshot, anchor);
                } else {
                    menu.dismiss();
                }
            }
        }
    }

    fn move_touch_range(&mut self, point: Point) {
        if self.input.pointer_position() == Some(point) {
            return;
        }
        if let Some(layout) = self.frame.layout() {
            self.input.pointer_move(self.frame.scene(), layout, point);
            if let Some(action) = self.input.slider_drag(self.frame.scene(), layout) {
                self.adjust_range(action);
            } else if self.input.has_slider_preview()
                && let Some(state) = &self.state
            {
                state.window.request_redraw();
            }
        }
    }

    fn dispatch_scale_rotate(&mut self, scene: &Node, event: scale_rotate::Delivery) {
        event.apply(&mut self.component, scene);
    }

    fn apply_scale_rotate(&mut self, event: scale_rotate::Delivery) {
        let scene = self.frame.scene().clone();
        self.apply_scale_rotate_in(&scene, event);
    }

    fn apply_scale_rotate_in(&mut self, scene: &Node, event: scale_rotate::Delivery) {
        if event.event == "started" {
            let mut cancels_scroll = true;
            let handoff = self.scale_rotate.exclusive_handoff();
            if let scale_rotate::GrabHandoff::Contacts(pair) = handoff {
                let contacts = pair
                    .map(|scale_rotate::ContactId(device, id)| PointerContact::Touch(device, id));
                for contact in contacts {
                    self.cancel_pointer_contact(contact);
                }
                cancels_scroll = self.scroll_contact.is_some_and(|scroll| {
                    matches!(PointerContact::for_scroll(scroll), PointerContact::Touch(device, id)
                        if handoff.includes(scale_rotate::ContactId(device, id)))
                });
            } else {
                self.cancel_all_pointers();
            }
            if cancels_scroll {
                self.input.finish_touch_range();
                if matches!(
                    self.scroll_contact,
                    Some(ScrollContact::Touch(_, _, TouchRoute::Split))
                ) {
                    self.input.finish_split_resize();
                    self.input.pointer_leave();
                }
                self.scroll_contact = None;
                self.pending_clipboard = None;
                self.input.cancel_press();
            }
        }
        self.dispatch_scale_rotate(scene, event);
        self.refresh_after_update(false);
    }

    fn apply_scale_rotate_batch(&mut self, events: [Option<scale_rotate::Delivery>; 2]) {
        if events.iter().all(Option::is_none) {
            return;
        }
        let starting = events[0]
            .as_ref()
            .is_some_and(|event| event.event == "started");
        let scene = self.frame.scene().clone();
        for event in events.into_iter().flatten() {
            if !starting || event.event != "updated" || self.scale_rotate.is_active() {
                self.apply_scale_rotate_in(&scene, event);
            }
        }
    }

    fn cancel_scale_rotate(&mut self) {
        if let Some(event) = self.scale_rotate.reset() {
            self.apply_scale_rotate(event);
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    fn update_trackpad_gesture(
        &mut self,
        device: DeviceId,
        phase: TouchPhase,
        delta: scale_rotate::TrackpadDelta,
    ) {
        let Some(layout) = self.frame.layout() else {
            return;
        };
        if self.scroll_contact.is_some() && !self.scale_rotate.is_active() {
            return;
        }
        let deliveries = self.scale_rotate.trackpad(
            &scale_rotate::Context {
                scene: self.frame.scene(),
                layout,
                input: &self.input,
            },
            device,
            scale_rotate::phase(phase),
            delta,
        );
        self.apply_scale_rotate_batch(deliveries);
    }

    fn tick_button_holds(&mut self, now: Instant) {
        let pending = self.input.delay_deadline().is_some();
        if let Some(action) = self
            .frame
            .layout()
            .and_then(|layout| self.input.advance_delay(self.frame.scene(), layout, now))
        {
            self.apply_control(action);
        } else if pending
            && self.input.delay_deadline().is_none()
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
        if let Some((target, event)) = self.frame.layout().and_then(|layout| {
            self.input
                .advance_button_hold(self.frame.scene(), layout, now)
        }) {
            self.last_button_click = None;
            match event {
                xrack_layout::ButtonHoldEvent::Repeat => {
                    self.activate(Some(target), xrack_runtime::action_trace::Origin::Repeat);
                }
                xrack_layout::ButtonHoldEvent::PressAndHold => {
                    if self
                        .component
                        .dispatch_at(self.frame.scene(), &target.path, event.handler())
                    {
                        self.refresh_scene();
                    }
                }
            }
        }
    }

    fn sync_window_effects(&mut self, now: Instant) {
        let effects = self
            .frame
            .prepared()
            .map_or_else(WindowEffects::default, PreparedFrame::window_effects);
        self.timers.sync(now, effects.timers());
        self.button_animations.sync(&effects.button_animations);
        self.native_dialogs.sync(&effects.dialogs());
        self.image_playback.sync(now, effects.playback());
        self.media.sync(effects.media());
    }

    fn tick_image_playback(&mut self, now: Instant) {
        if self.image_playback.advance(now) {
            self.refresh_after_update(false);
        }
        for _ in 0..64 {
            let Some(delivery) = self.image_playback.next_finished() else {
                break;
            };
            if delivery.finish() {
                self.refresh_after_update(false);
            }
        }
    }

    fn present_native_dialog(&mut self) {
        let (Some(state), Some(events)) = (&self.state, &self.events) else {
            return;
        };
        let Some(request) = self.native_dialogs.begin_next() else {
            return;
        };
        #[cfg(not(target_os = "android"))]
        let parent = state.window.clone();
        #[cfg(target_os = "android")]
        let parent = state.android_app.clone();
        #[cfg(target_os = "ios")]
        let queue = state.ios_modal_queue.clone();
        let events = events.clone();
        let id = request.id;
        if self
            .tasks
            .spawn(async move {
                if request.is_abandoned() {
                    events.post(UserEvent::NativeDialogFinished {
                        id,
                        result: NativeDialogResult::Abandoned,
                    });
                    return;
                }
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                let result = native_dialog::present(&parent, &request).await;
                #[cfg(target_os = "ios")]
                let result = match native_dialog::present(&parent, &request, queue).await {
                    native_dialog::IosDialogResult::Ready(result) => result,
                    native_dialog::IosDialogResult::ImportedFolders(folders) => {
                        events.post(UserEvent::IosFoldersImported { id, folders });
                        return;
                    }
                };
                #[cfg(target_os = "android")]
                let result = match native_dialog::present(&parent, &request).await {
                    native_dialog::AndroidDialogResult::Ready(result) => result,
                    native_dialog::AndroidDialogResult::Imported(files) => {
                        events.post(UserEvent::AndroidDocumentsImported { id, files });
                        return;
                    }
                };
                events.post(UserEvent::NativeDialogFinished { id, result });
            })
            .is_err()
        {
            self.process_user_event(UserEvent::NativeDialogFinished {
                id,
                result: NativeDialogResult::Failed("The UI executor is closed.".into()),
            });
        }
    }

    fn tick_timers(&mut self, now: Instant) {
        for _ in 0..64 {
            let Some(delivery) = self.timers.next_due(now) else {
                break;
            };
            #[cfg(target_os = "macos")]
            let timing = (self.frame_presentation != PresentationProfile::Disabled)
                .then(|| (Instant::now(), self.base_scene.clone()));
            if delivery.fire() {
                // A callback may stop another due timer or remove its owning subtree.
                self.refresh_after_update(false);
                #[cfg(target_os = "macos")]
                if let Some((started, previous)) = timing {
                    self.timer_presentation
                        .delivered(started, &previous, &self.base_scene);
                }
            }
        }
    }

    fn tick_table_hold(&mut self, now: Instant) {
        if self.frame.layout().is_some_and(|layout| {
            self.input
                .advance_table_touch_hold(self.frame.scene(), layout, now)
        }) {
            self.update_editor();
        }
    }

    fn apply_inspection_input(
        &mut self,
        inspector: &xrack_runtime::WindowInspector,
        action: xrack_runtime::RecordedAction,
    ) -> Result<(), String> {
        use xrack_runtime::RecordedAction;
        if self.pointer_capture.is_some() || self.scroll_contact.is_some() {
            return Err("The window is already handling a pointer gesture".into());
        }
        let (id, allowed) = match &action {
            RecordedAction::Click { id } => (id, &[ItemKind::Button][..]),
            RecordedAction::Fill { id, .. } => (
                id,
                &[
                    ItemKind::SearchField,
                    ItemKind::LineEdit,
                    ItemKind::TextEdit,
                ][..],
            ),
            RecordedAction::Reload { .. } => return Err("Expected a pointer or text action".into()),
        };
        let path = inspector
            .input_path(self.frame.scene(), id)
            .ok_or_else(|| format!("Target {id} is absent, repeated, or ambiguous"))?;
        let node = self
            .frame
            .scene()
            .at_path(&path)
            .ok_or("Target disappeared")?;
        if !allowed.contains(&node.kind)
            || node.is_password()
            || matches!(action, RecordedAction::Fill { .. }) && node.text_read_only()
        {
            return Err(format!(
                "Target {id} does not support that inspection action"
            ));
        }
        let item = self
            .frame
            .layout()
            .and_then(|layout| layout.at_path(&path))
            .filter(|item| item.visible && item.enabled)
            .ok_or("Target is hidden or disabled")?;
        let bounds = item.visible_window_bounds(item.bounds);
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return Err("Target is outside the visible window".into());
        }
        let point = Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        };
        let hit = self.frame.layout().and_then(|layout| {
            self.input.pointer_move(self.frame.scene(), layout, point);
            self.input.pointer_hover_target(self.frame.scene(), layout)
        });
        if !hit.is_some_and(|target| target.path == path) {
            return Err("Target center is covered by another control".into());
        }
        let contact = PointerContact::Mouse(PointerButton::Primary);
        self.left_pointer(ElementState::Pressed, None);
        self.start_pointer(contact, point, Instant::now());
        let now = Instant::now();
        self.release_pointer(contact, point, now);
        self.left_pointer(
            ElementState::Released,
            Some(PointerClick {
                touch_device: None,
                point,
                time: now,
            }),
        );
        self.publish_hover();
        if let RecordedAction::Fill { text, .. } = action {
            if !self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| target.path == path)
            {
                return Err("The text target did not receive keyboard focus".into());
            }
            self.edit_text_from(EditAction::ReplaceAll(&text), EditSource::Atomic);
        }
        Ok(())
    }

    fn prepare_canvases(&mut self) {
        let canvas_available = {
            let _scope = self.tasks.enter();
            let _focus = self.focus_requests.enter();
            let _scroll = self.scroll_requests.enter();
            self.state
                .as_mut()
                .is_some_and(|state| state.renderer.prepare_canvas_frame(self.frame.scene()))
        };
        if canvas_available {
            self.refresh_after_update(false);
        }
    }

    fn run_frame_animations(&mut self) -> (bool, bool) {
        if !self.timers.has_frame_animations() {
            return (false, false);
        }
        let mut ran = false;
        let mut redraw = false;
        for delivery in self.timers.frame_deliveries(Instant::now()) {
            if self.timers.frame_delivery_is_current(&delivery) && delivery.fire() {
                ran = true;
                redraw |= self.prepare_after_update(false, true, |_| {});
            }
        }
        (ran, redraw)
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn can_reuse_mobile_presentation(&self) -> bool {
        use xrack_runtime::SceneFeature;

        let (Some(state), Some(frame)) = (&self.state, self.frame.prepared()) else {
            return false;
        };
        #[cfg(target_os = "android")]
        if state.window.redraw_pending() {
            return false;
        }
        let Some((revision, scene)) = &state.mobile_presented_frame else {
            return false;
        };
        let size = drawable_size(&state.window);
        if *revision != frame.generation()
            || scene.as_ptr() != Rc::as_ptr(frame.scene())
            || size.width != state.config.width
            || size.height != state.config.height
            || !state.window.has_focus()
            || state.frame.is_dirty()
            || state.renderer.needs_redraw()
            || self.loader_redraw
            || self.component.scene_dirty()
            || !self.focus_requests.is_empty()
            || !self.scroll_requests.is_empty()
            || self.input.has_pending_swipe_events()
            || self.transition.running(Duration::ZERO)
            || self.stack_transitions.is_active()
            || self.input.scroll_motion_deadline().is_some()
            || self.input.delay_deadline().is_some()
            || self.button_animations.deadline().is_some()
        {
            return false;
        }
        // These renderers and playback queues can update pixels without replacing the layout.
        let now = Instant::now();
        self.media.deadline(now).is_none()
            && self.image_playback.deadline().is_none()
            && [
                SceneFeature::CanvasFrame,
                SceneFeature::CustomItem,
                SceneFeature::SceneViewport,
                SceneFeature::SceneTextureSource,
                SceneFeature::SceneImageTexture,
            ]
            .into_iter()
            .all(|feature| !frame.scene().contains_scene_feature(feature))
    }

    /// Sample the display tick and return the work needed for a paint, if any.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn mobile_display_frame(&mut self) -> Option<FrameCallbacks> {
        if let Some(state) = &self.state {
            state.animation_rate.sampled(Instant::now());
        }
        if !self.timers.has_frame_animations() || !self.can_reuse_mobile_presentation() {
            return Some(FrameCallbacks::Pending);
        }
        let (ran, redraw) = self.run_frame_animations();
        if redraw || !self.can_reuse_mobile_presentation() {
            return Some(FrameCallbacks::Sampled(ran));
        }
        if let Some(profiler) = &mut self.frame_profiler {
            profiler.preparation = Default::default();
        }
        if self.timers.has_frame_animations()
            && let Some(state) = &self.state
        {
            state.request_animation_frame(&mut self.animation_wake);
        }
        None
    }

    fn redraw(&mut self, display_tick: bool) -> Result<(), String> {
        #[cfg(target_os = "ios")]
        if !self.ios_application_active {
            return Ok(());
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(state) = &self.state {
            state.animation_rate.sampled(Instant::now());
        }
        let _canvas = self.canvas_callback_scope();
        let loader_redraw = std::mem::take(&mut self.loader_redraw);
        if loader_redraw
            || self.component.scene_dirty()
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.frame.slider_preview_changed(&self.input))
        {
            self.refresh_dependencies();
        }
        // Mounting can invalidate bindings that read Loader.status in the same scene.
        if loader_redraw && self.component.scene_dirty() {
            self.refresh_dependencies();
        }
        let now = Instant::now();
        self.tick_button_holds(now);
        self.tick_table_hold(now);
        self.tick_pointer_hold(now);
        self.tick_touch_hold(now);
        let animating = self.transition.running(Duration::ZERO);
        let elapsed = self.transition_epoch.elapsed();
        let tumbler = self.frame.layout().map_or_else(Default::default, |layout| {
            self.input
                .advance_tumbler_motion(self.frame.scene(), layout, now)
        });
        if let Some(control) = tumbler.control {
            self.apply_control(control);
        }
        let scrolled = self.frame.layout().is_some_and(|layout| {
            self.input
                .advance_scroll_motion(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_drag_scroll(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_table_column_move(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_table_row_move(self.frame.scene(), layout, now)
                || self
                    .input
                    .advance_table_drag_selection(self.frame.scene(), layout, now)
        });
        if scrolled || tumbler.scrolled {
            self.relayout_after_scroll();
        } else if animating
            || self.frame.layout().is_none()
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.frame.slider_preview_changed(&self.input))
        {
            self.prepare_frame(elapsed);
        }
        self.prepare_canvases();
        #[cfg(target_os = "android")]
        let early_callbacks = if display_tick {
            match self.mobile_display_frame() {
                Some(FrameCallbacks::Sampled(ran)) => Some(ran),
                Some(FrameCallbacks::Pending) => None,
                None => return Ok(()),
            }
        } else {
            None
        };
        #[cfg(not(target_os = "android"))]
        let _ = display_tick;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let early_callbacks = None;
        let Some(state) = &mut self.state else {
            return Ok(());
        };
        let size = drawable_size(&state.window);
        if size.width == 0 || size.height == 0 {
            self.timers.reset_frame_baselines();
            return Ok(());
        }
        // Configuring waits for GPU work. Apply the latest size once before acquiring a drawable.
        if (state.config.width, state.config.height) != (size.width, size.height) {
            state.configure_surface(size)?;
        }
        let inspector = self.component.window_inspector(&self.base_scene);
        let profile = inspector.as_ref().filter(|inspector| inspector.profiling());
        state
            .renderer
            .set_scene_observation(self.component.source_generation(), profile.is_some());
        state
            .renderer
            .set_viewport_statistics_enabled(profile.is_some());
        let acquire_start = self.frame_profiler.is_some().then(Instant::now);
        #[cfg(target_os = "macos")]
        let metal_frame = if self.frame_presentation != PresentationProfile::Disabled {
            metal_presentation::acquire(
                &state.surface,
                &state.renderer.device,
                self.frame_presentation == PresentationProfile::PresentedAndGpu,
            )
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        let native = metal_frame.is_some();
        #[cfg(not(target_os = "macos"))]
        let native = false;
        let (frame, suboptimal) = if native {
            (None, false)
        } else {
            #[cfg(target_os = "macos")]
            let acquiring = (self.frame_presentation == PresentationProfile::PresentedAndGpu)
                .then(Instant::now);
            let texture = state.surface.get_current_texture();
            #[cfg(target_os = "macos")]
            if let Some(acquiring) = acquiring {
                eprintln!(
                    "xrack_metal event=surface_acquire elapsed_us={}",
                    acquiring.elapsed().as_micros()
                );
            }
            match texture {
                wgpu::CurrentSurfaceTexture::Success(frame) => (Some(frame), false),
                wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (Some(frame), true),
                wgpu::CurrentSurfaceTexture::Timeout => {
                    state.window.request_redraw();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Occluded => {
                    self.timers.reset_frame_baselines();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Outdated => {
                    state.configure_surface(drawable_size(&state.window))?;
                    self.relayout();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Lost => {
                    let size = drawable_size(&state.window);
                    if size.width == 0 || size.height == 0 {
                        return Ok(());
                    }
                    state.surface = state
                        .renderer
                        .instance
                        .create_surface(state.window.clone())
                        .map_err(|e| e.to_string())?;
                    state.configure_surface(size)?;
                    self.relayout();
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    return Err("GPU surface validation failed".into());
                }
            }
        };
        let acquire_us = acquire_start.map_or(0, |start| {
            xrack_runtime::frame_profile::micros(start.elapsed())
        });
        // If we sampled the callbacks while checking for visual changes, use
        // those results for this draw. Other frames sample after acquisition.
        #[cfg(not(target_os = "ios"))]
        let ran_frame_callbacks = early_callbacks.unwrap_or_else(|| self.run_frame_animations().0);
        #[cfg(target_os = "ios")]
        let ran_frame_callbacks = match self.ios_frame_callbacks.take() {
            Some(FrameCallbacks::Sampled(ran)) => ran,
            Some(FrameCallbacks::Pending) => self.run_frame_animations().0,
            None if state.ios_frame_clock.is_none() => self.run_frame_animations().0,
            // UIKit can request a paint independently of the animation clock.
            None => false,
        };
        let animating = if ran_frame_callbacks {
            self.transition.running(Duration::ZERO)
        } else {
            animating
        };
        let elapsed = if ran_frame_callbacks {
            self.transition_epoch.elapsed()
        } else {
            elapsed
        };
        let Some(state) = &mut self.state else {
            return Ok(());
        };
        let target = frame.as_ref().map(|frame| &frame.texture);
        #[cfg(target_os = "macos")]
        let target = target.or_else(|| metal_frame.as_ref().map(|frame| &frame.texture));
        let target = target.ok_or("missing window drawable")?;
        self.stack_transitions.advance(Instant::now());
        let prepared = self
            .frame
            .prepared()
            .ok_or("layout was not prepared for the window")?;
        let (scene, layout) = prepared.parts();
        let pointer_changed = self.input.sync_stack_transitions(&self.stack_transitions);
        if pointer_changed {
            self.input.reconcile(scene, layout);
        }
        let outline = inspector.as_ref().and_then(|inspector| {
            if let Some((path, object)) = inspector.spatial_selection_path() {
                let node = scene.at_path(&path)?;
                let item = layout.at_path(&path).filter(|item| item.visible)?;
                let Some(xrack_runtime::Value::SceneObjects(model)) = node.properties.get("model")
                else {
                    return None;
                };
                let row = u32::try_from(model.named_row(&object)?).ok()?;
                let gizmo = xrack_runtime::scene3d::inspect_scene_transform(
                    node,
                    [item.bounds.width.into(), item.bounds.height.into()],
                    row,
                )?;
                let point = item.map_to_window(Point {
                    x: item.bounds.x + gizmo.origin.x.0 as f32,
                    y: item.bounds.y + gizmo.origin.y.0 as f32,
                });
                return Some(xrack_layout::Rect::new(
                    point.x - 9.0,
                    point.y - 9.0,
                    18.0,
                    18.0,
                ));
            }
            let path = inspector.selected_path()?;
            let item = layout.at_path(&path).filter(|item| item.visible)?;
            Some(item.visible_window_bounds(item.bounds))
        });
        state.renderer.set_inspection_outline(outline);
        let mut draw = || {
            state
                .renderer
                .draw_window_prepared(
                    scene,
                    layout,
                    target,
                    state.window.scale_factor() as f32,
                    &self.input,
                    &self.stack_transitions,
                )
                .map(|_| ())
        };
        let render_sample = if profile.is_some() || self.frame_profiler.is_some() {
            let mut result = Ok(());
            let sample = xrack_runtime::update_profile::measure(|| result = draw());
            result?;
            sample
        } else {
            draw()?;
            None
        };
        if animating {
            self.animation_wake = match self.transition.next_frame(elapsed) {
                Some(next) if next > elapsed => self.transition_epoch.checked_add(next),
                Some(_) => {
                    let mut fallback = None;
                    state.request_animation_frame(&mut fallback);
                    fallback
                }
                None => {
                    self.transition = SceneTransition::default();
                    None
                }
            };
        }
        #[cfg(not(target_os = "android"))]
        state.window.pre_present_notify();
        let feedback = profile.map(|inspector| inspector.presentation_feedback());
        if let Some(frame) = frame {
            state.renderer.queue.present(frame);
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                state.mobile_presented_frame =
                    Some((prepared.generation(), Rc::downgrade(prepared.scene())));
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(frame) = metal_frame {
            let cadence = state.renderer.presentation_cadence_feedback();
            frame.present(
                &state.renderer.device,
                &state.renderer.queue,
                (feedback, cadence),
                self.frame_profiler
                    .as_ref()
                    .map(|profiler| profiler.actions.presented_frame(profiler.next_frame().1)),
                self.profile_input_at,
                self.timer_presentation.stamp(&self.base_scene),
            )?;
            if profile.is_none() && self.frame_profiler.is_none() {
                self.profile_input_at = None;
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = feedback;
        let submitted_at = self.frame_profiler.is_some().then(Instant::now);
        if let Some(inspector) = profile {
            inspector.set_viewport_statistics(
                state
                    .renderer
                    .viewport_statistics()
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        if let Some(sample) = render_sample {
            let micros = self
                .profile_input_at
                .take()
                .map(|start| xrack_runtime::frame_profile::micros(start.elapsed()));
            if let Some((profiler, submitted_at)) = self.frame_profiler.as_mut().zip(submitted_at) {
                profiler.submit(
                    xrack_runtime::frame_profile::Frame {
                        revision: prepared.generation(),
                        acquire_us,
                        draw_us: sample.cpu_micros,
                        submissions: sample.gpu_submissions,
                        input_to_submit_us: micros,
                        ..Default::default()
                    },
                    submitted_at,
                );
            }
            if let Some(inspector) = profile {
                inspector.push_render_sample(
                    sample,
                    micros,
                    prepared.generation(),
                    state.renderer.scene_changes(),
                );
            }
        }
        if self.loader_frame_scene.as_ptr() != Rc::as_ptr(self.frame.scene()) {
            self.loader_frame_scene = Rc::downgrade(self.frame.scene());
            if xrack_runtime::finish_loader_frame(self.frame.scene()) {
                self.loader_redraw = true;
                state.request_animation_frame(&mut self.animation_wake);
            }
        }
        let completion = state.renderer.take_painted_combo_completion();
        self.input
            .set_painted_combo_completion(completion.filter(|_| state.window.has_focus()));
        let canvas_updated = state.renderer.finish_canvas_frame(scene, layout);
        if canvas_updated
            || state.renderer.needs_redraw()
            || self.stack_transitions.is_active()
            || self.timers.has_frame_animations()
            || (ran_frame_callbacks
                && (self.component.scene_dirty()
                    || state.frame.is_dirty()
                    || self.input.has_pending_swipe_events()
                    || !self.focus_requests.is_empty()
                    || !self.scroll_requests.is_empty()))
        {
            state.request_animation_frame(&mut self.animation_wake);
        }
        if suboptimal {
            state.configure_surface(drawable_size(&state.window))?;
            self.relayout();
        } else if pointer_changed {
            self.publish_hover();
        }
        if animating && !self.transition.running(Duration::ZERO) {
            self.update_accessibility();
        }
        #[cfg(target_os = "ios")]
        if let Some(state) = &mut self.state
            && state
                .ios_scroll_announcement
                .as_ref()
                .is_some_and(|scroll| scroll.ready(&self.stack_transitions))
            && let Some(scroll) = state.ios_scroll_announcement.take()
            && let Some(layout) = self.frame.layout()
            && self
                .input
                .accessibility_target(self.frame.scene(), layout, &scroll.target.path)
                .as_ref()
                == Some(&scroll.target)
        {
            scroll.announce(self.frame.scene(), layout);
        }
        Ok(())
    }
}

impl<C: Component> HostedWindow for Application<C> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn publish_application_state(&mut self, state: ApplicationState, notify: bool) {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component.publish_application_state(state, notify);
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn gamepad_target(&self) -> Option<u64> {
        (!self.gamepad_occluded
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.window.has_focus())
            && self.component.accepts_gamepad())
        .then(|| self.component.source_generation())
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn source_generation(&self) -> u64 {
        self.component.source_generation()
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn gamepad_changed(&mut self, event: xrack_runtime::GamepadEvent) {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component.gamepad_changed(event);
        self.refresh_dependencies();
    }

    fn refresh_after_desktop_update(&mut self) {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.refresh_after_update(false);
        if let Some(state) = &mut self.state
            && state
                .renderer
                .sync_scene_render_extensions(self.frame.scene())
        {
            state.window.request_redraw();
        }
        if let Some(inspector) = self.component.window_inspector(&self.base_scene)
            && let Some(input) = inspector.take_input()
        {
            let started_at = Instant::now();
            let result = self.apply_inspection_input(&inspector, input.action);
            if result.is_ok() && inspector.profiling() {
                self.profile_input_at = Some(started_at);
            }
            let _ = input.reply.send(result);
        }
        if let Some(state) = &mut self.state {
            let revision = self
                .component
                .window_inspector(&self.base_scene)
                .map(|inspector| inspector.revision());
            if state.inspection_revision != revision {
                state.inspection_revision = revision;
                state.window.request_redraw();
            }
        }
    }

    fn user_event(&mut self, event: UserEvent) {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.process_user_event(event);
    }

    fn close(&mut self) {
        if let Some(state) = &self.state {
            state.set_visible(false);
        }
        self.close_async();
        self.component.take_window_close_request();
        self.component.take_window_commands();
        self.native_dialogs.close();
        self.suspend();
    }

    fn request_close(&mut self) -> bool {
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component.take_window_close_request();
        let accepted = self.component.close_requested();
        // Synchronous requests made during the decision belong to that decision.
        self.component.take_window_close_request();
        if !accepted {
            self.refresh_after_update(false);
        }
        accepted
    }

    fn take_close_request(&mut self) -> bool {
        self.component.take_window_close_request()
    }

    fn window_id(&self) -> Option<WindowId> {
        self.state.as_ref().map(|state| state.window.id())
    }

    fn native_window(&self) -> Option<Arc<Window>> {
        self.state.as_ref().map(|state| state.window.clone())
    }

    fn secondary_windows(&self) -> Option<Rc<[SecondaryWindowRegistration]>> {
        if self.state.is_some() && self.base_scene.boolean("visible", true) {
            self.component.secondary_windows()
        } else {
            None
        }
    }

    fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    fn resume(
        &mut self,
        event_loop: &ActiveEventLoop,
        graphics: &mut DesktopGraphics,
        owner: Option<&Window>,
    ) -> Result<WindowId, String> {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(id) = self.window_id() {
            return Ok(id);
        }
        if self.base_scene.kind == ItemKind::SystemTrayIcon {
            return Err("use Desktop::register_tray for a SystemTrayIcon component".into());
        }
        #[cfg(not(target_os = "android"))]
        let attrs = Window::default_attributes()
            .with_title(self.base_scene.text("title").unwrap_or("XRack"))
            .with_visible(false);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let attrs = WindowChrome::read(&self.base_scene).attributes(attrs, &self.base_scene);
        #[cfg(not(target_os = "android"))]
        let window = event_loop
            .create_window(window_owner::attributes(attrs, owner)?)
            .map(Arc::new)
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "android")]
        let window = event_loop.create_window()?;
        let events = self
            .events
            .as_ref()
            .ok_or("window events are unavailable")?;
        let adapter = events.accessibility(event_loop, &window)?;
        let mut state = WindowState::new(
            window,
            adapter,
            graphics,
            &self.base_scene,
            owner,
            #[cfg(target_os = "macos")]
            self.frame_presentation,
            #[cfg(target_os = "android")]
            event_loop.android_app().clone(),
        )?;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        state.animation_rate.set(self.animation_frame_rate);
        #[cfg(target_os = "android")]
        {
            match android::text::TextInput::new(state.android_app.clone(), events.clone()) {
                Ok(input) => state.android_text = Some(input),
                Err(error) => eprintln!("XRack Android input: {error}"),
            }
        }
        #[cfg(target_os = "ios")]
        {
            state.ios_frame_clock = ios::frame_clock::FrameClock::new(events.clone());
            state._ios_scene_binding = ios::scene::SceneBinding::new(&state.window, events.clone());
            state.ios_content_geometry_observer =
                ios::ContentGeometryObserver::new(&state.window, events.clone());
            state._ios_accessibility_observer =
                Some(ios::AccessibilityObserver::new(events.clone()));
            state._ios_scroll_to_top = ios::ScrollToTop::new(&state.window, events.clone());
            state.ios_edge_back = ios::back::EdgeBack::new(&state.window, events.clone());
            ios::observe_system_appearance(&state.window, events.clone());
            state.ios_keyboard = ios::keyboard::KeyboardInput::new(&state.window, events.clone());
            state.ios_pointer = ios::pointer::PointerInput::new(&state.window, events.clone());
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if self.screen_orientation != ScreenOrientation::System {
            state.apply_screen_orientation(self.screen_orientation);
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(options) = self.mobile_system_bars {
            state.apply_mobile_system_bars(options);
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        state.apply_screen_privacy(self.screen_privacy);
        let id = state.window.id();
        state.set_visible(self.base_scene.boolean("visible", true));
        self.focus_active = state.window.has_focus();
        self.input.set_editor_window_active(self.focus_active);
        self.component
            .publish_window_status(state.sample_window_status());
        #[cfg(target_os = "android")]
        let scheme = android_color_scheme(&state.android_app).unwrap_or_default();
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let scheme = color_scheme(state.window.theme());
        self.web_views.resume(&state.window);
        self.state = Some(state);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_permission_readiness();
        let _canvas = self.canvas_callback_scope();
        #[cfg(not(target_os = "ios"))]
        self.update_system_appearance(scheme, None);
        #[cfg(target_os = "ios")]
        {
            self.sync_ios_appearance();
            self.sync_ios_accessibility_preferences();
        }
        self.publish_viewport();
        self.sync_base_scene();
        self.relayout();
        self.prepare_canvases();
        Ok(id)
    }
    fn suspend(&mut self) {
        self.web_views.suspend();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.file_drags.suspend();
        #[cfg(target_os = "ios")]
        self.input.set_system_back_offset(None);
        #[cfg(target_os = "android")]
        self.clear_android_back_gesture();
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            self.gamepad_occluded = false;
        }
        #[cfg(target_os = "android")]
        {
            self.modifiers = self.android_keyboard.clear();
        }
        if let Some(event) = self.scale_rotate.reset() {
            let scene = self.frame.scene().clone();
            self.dispatch_scale_rotate(&scene, event);
        }
        self.focus_requests.drain();
        self.input.dismiss_choice();
        self.focus_observers.clear();
        self.hover_observers.clear();
        self.hover_pointer = None;
        self.cancel_all_pointers();
        self.scroll_requests.drain();
        self.viewport_observers.clear();
        self.input.clear_scroll_events();
        self.focus_active = false;
        self.animation_wake = None;
        self.cancel_direct_scroll();
        self.pending_clipboard = None;
        self.input.dismiss_tooltip();
        self.input.dismiss_choice();
        self.input.dismiss_menu();
        self.input.discard_spin_draft();
        #[cfg(target_os = "android")]
        if let Some(editor) = self.input.editor.as_mut() {
            editor.set_preedit(String::new(), None);
        }
        self.input.cancel_press();
        self.input.pointer_leave();
        self.input.clear_file_drag();
        self.frame = WindowFrame::Unprepared(self.frame.scene().clone());
        self.timers = TimerQueue::default();
        self.button_animations.sync([]);
        self.image_playback.sync(Instant::now(), []);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.media.suspend_playback(Instant::now());
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        self.media.sync([]);
        // The Android system picker can suspend the surface while the dialog is open.
        #[cfg(not(target_os = "android"))]
        self.native_dialogs.sync(&[]);
        self.state = None;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_permission_readiness();
        self.component
            .publish_window_status(xrack_runtime::WindowStatus::default());
        self.component
            .publish_window_geometry(xrack_runtime::WindowGeometry::default());
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn trim_render_caches(&mut self) {
        if let Some(state) = &mut self.state {
            state.renderer.trim_render_caches();
        }
    }

    #[cfg(target_os = "ios")]
    fn set_ios_application_active(&mut self, active: bool) {
        self.ios_application_active = active;
        if !active {
            self.ios_frame_callbacks = None;
            if let Some(state) = &mut self.state {
                state.mobile_presented_frame = None;
                state.animation_rate.pause();
                state.ios_keyboard_deadline = None;
                if let Some(clock) = &state.ios_frame_clock {
                    clock.pause();
                }
            }
            self.timers.reset_frame_baselines();
            self.animation_wake = None;
            self.input.suspend_scroll_motion();
            self.sync_permission_readiness();
            self.media.suspend_playback(Instant::now());
            self.pending_text_drop = None;
            self.ios_edit_menu_escape_pressed = false;
            if let Some(menu) = self
                .state
                .as_ref()
                .and_then(|state| state.ios_edit_menu.as_ref())
            {
                menu.dismiss();
            }
            if let Some(bridge) = self
                .state
                .as_ref()
                .and_then(|state| state.file_drop.as_ref())
            {
                bridge.sync_text_source(None);
            }
            self.modifiers = ModifiersState::empty();
            self.ios_held_modifiers = Default::default();
            self.input.set_editor_window_active(false);
            self.cancel_ios_pointer_button();
            self.cancel_all_pointers();
            self.cancel_scale_rotate();
            if self.hover_pointer.take().is_some() {
                self.input.pointer_leave();
                self.publish_hover();
            }
            if self
                .pending_clipboard
                .as_ref()
                .is_some_and(|request| !request.reads_text())
            {
                self.pending_clipboard = None;
            }
            return;
        }
        self.focus_active = self
            .state
            .as_ref()
            .is_some_and(|state| state.window.has_focus());
        self.sync_permission_readiness();
        self.input.set_editor_window_active(self.focus_active);
        self.sync_ios_appearance();
        if self.sync_ios_accessibility_preferences() {
            self.relayout();
        } else {
            self.update_editor();
        }
        self.finish_deferred_paste();
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    fn begin_input_batch(&mut self, started_at: Instant) {
        self.input_batch_started_at = Some(started_at);
        self.profile_input_at = Some(started_at);
    }

    #[cfg(target_os = "android")]
    fn android_event(&mut self, event: AndroidEvent) {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(state) = &self.state else { return };
        match event {
            AndroidEvent::Touch(touch) => {
                let started = touch.phase == TouchPhase::Started;
                if started {
                    self.hover_pointer = None;
                }
                self.touch_event(touch);
                if started {
                    self.publish_hover();
                }
            }
            AndroidEvent::Key(physical, event) => {
                let (event, modifiers) = self.android_keyboard.translate(physical, event);
                self.modifiers = modifiers;
                self.keyboard_input(&event, false);
            }
            AndroidEvent::ConfigurationChanged => {
                let scheme = android_color_scheme(&state.android_app);
                let size = state.window.inner_size();
                self.cancel_scale_rotate();
                if let Some(scheme) = scheme {
                    self.update_system_appearance(scheme, None);
                }
                self.handle_window_event(WindowEvent::Resized(size), Instant::now());
            }
            AndroidEvent::DisplayFrame => {
                if let Err(error) = self.redraw(true) {
                    self.fail(error);
                }
            }
            AndroidEvent::RenderingPaused => {
                state.animation_rate.pause();
                self.timers.reset_frame_baselines();
                self.animation_wake = None;
                self.input.suspend_scroll_motion();
            }
            AndroidEvent::ContentChanged => {
                self.publish_viewport();
                self.relayout();
            }
        }
    }

    fn tick(&mut self, now: Instant) {
        let _canvas = self.canvas_callback_scope();
        xrack_runtime::poll_mesh_loaders();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(state) = &mut self.state {
            #[cfg(target_os = "linux")]
            self.web_views.pump();
            self.component
                .publish_window_status(state.sample_window_status());
            if state.renderer.viewport_gpu_timing_pending() {
                let inspector = self
                    .component
                    .window_inspector(&self.base_scene)
                    .filter(|inspector| inspector.profiling());
                state
                    .renderer
                    .set_scene_observation(self.component.source_generation(), inspector.is_some());
                state
                    .renderer
                    .set_viewport_statistics_enabled(inspector.is_some());
                if state.renderer.poll_viewport_gpu_timing()
                    && let Some(inspector) = inspector
                    && let Some(frame) = state
                        .renderer
                        .viewport_statistics()
                        .and_then(|statistics| statistics.gpu.clone())
                {
                    inspector.set_viewport_gpu_frame(frame);
                }
            }
        }
        if self
            .viewport_observers
            .scroll_activity_deadline()
            .is_some_and(|wake| now >= wake)
            && let Some(layout) = self.frame.layout()
        {
            self.viewport_observers.sync_scroll_activity(
                self.frame.scene(),
                layout,
                &self.input,
                now,
            );
        }
        self.refresh_dependencies();
        self.tick_button_holds(now);
        for _ in 0..64 {
            let Some(delivery) = self.button_animations.next(self.frame.scene(), now) else {
                break;
            };
            delivery.apply(&mut self.component, self.frame.scene());
            self.refresh_after_update(true);
        }
        self.tick_table_hold(now);
        self.tick_pointer_hold(now);
        self.tick_touch_hold(now);
        self.tick_timers(now);
        self.tick_image_playback(now);
        if self.media.advance(now) {
            self.refresh_after_update(false);
        }
    }

    fn refresh_deadline(&mut self, now: Instant) -> Option<Instant> {
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let window_deadline = self.apply_window_presentation(now);
        self.refresh_dependencies();
        if self.input.expire_password_echo(now) {
            self.refresh_editor(true);
        }
        let touch_selection = self
            .selection_handle_drag
            .as_ref()
            .map(|drag| (&drag.selection.target, drag.selection.value.as_str()))
            .or_else(|| match &self.touch_hold.as_ref()?.kind {
                TouchHoldKind::SelectingText { target, value } => Some((target, value.as_str())),
                _ => None,
            });
        if self.input.text_selection_scroll_deadline().is_some()
            && touch_selection
                .is_none_or(|(target, value)| !self.touch_text_selection_is_current(target, value))
        {
            self.input.finish_touch_selection_scroll();
        }
        if let (Some(state), Some(layout)) = (&self.state, self.frame.layout())
            && PointerCaret::advance_drag_scroll(
                &state.renderer.text,
                &mut self.input,
                self.frame.scene(),
                layout,
                now,
            )
        {
            self.pending_clipboard = None;
            self.refresh_editor(false);
        }
        self.present_native_dialog();
        self.publish_focus();
        self.update_accessibility();
        if self.button_animations.take_redraw()
            && let Some(state) = &self.state
        {
            state.window.request_redraw();
        }
        let deadline = if let Some(state) = &self.state
            && state.window.has_focus()
            && let Some(layout) = self.frame.layout()
        {
            if self.input.update_tooltip(self.frame.scene(), layout, now) {
                state.window.request_redraw();
            }
            self.input.tooltip_deadline()
        } else {
            None
        };
        if self.animation_wake.is_some_and(|wake| now >= wake) {
            self.animation_wake = None;
            if let Some(state) = &self.state {
                state.window.request_redraw();
            }
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(state) = &self.state
            && state.animation_rate.take_due(now)
        {
            state.request_display_frame(&mut self.animation_wake);
        }
        let motion_wake = self.input.scroll_motion_deadline();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let motion_wake = if self.input.scroll_motion_active()
            && motion_wake.is_some_and(|wake| now >= wake)
            && let Some(state) = &self.state
        {
            state.request_animation_frame(&mut self.animation_wake);
            None
        } else {
            motion_wake
        };
        let scroll_wake = self.state.as_ref().and_then(|state| {
            let wake =
                motion_wake
                    .into_iter()
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input.drag_scroll_deadline(self.frame.scene(), layout)
                    }))
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input
                            .table_column_move_deadline(self.frame.scene(), layout)
                    }))
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input
                            .table_row_move_deadline(self.frame.scene(), layout)
                    }))
                    .chain(self.frame.layout().and_then(|layout| {
                        self.input
                            .table_drag_selection_deadline(self.frame.scene(), layout)
                    }))
                    .min()?;
            if now >= wake {
                state.window.request_redraw();
                return None;
            }
            Some(wake)
        });
        [
            deadline,
            window_deadline,
            #[cfg(target_os = "linux")]
            self.web_views
                .has_views()
                .then_some(now + Duration::from_millis(16)),
            xrack_runtime::mesh_loader_deadline(now),
            self.state
                .as_ref()
                .is_some_and(|state| state.renderer.viewport_gpu_timing_pending())
                .then_some(now + Duration::from_millis(8)),
            (self.state.is_some() && self.component.has_window_commands()).then_some(now),
            self.animation_wake,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.state
                .as_ref()
                .and_then(|state| state.animation_rate.deadline()),
            scroll_wake,
            self.input.text_selection_scroll_deadline(),
            self.input.password_echo_deadline(),
            self.viewport_observers.scroll_activity_deadline(),
            self.input.table_touch_hold_deadline(),
            self.touch_hold
                .as_ref()
                .and_then(|selection| selection.deadline),
            self.input.delay_deadline(),
            self.input.button_hold_deadline(),
            self.button_animations.deadline(),
            self.pointer_capture
                .as_ref()
                .and_then(|capture| capture.sequence.press_and_hold_deadline()),
            self.timers.deadline(),
            self.image_playback.deadline(),
            self.media.deadline(now),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn window_event(&mut self, id: WindowId, event: WindowEvent) {
        self.window_event_at(id, event, Instant::now());
    }
}

impl<C: Component> Application<C> {
    fn canvas_callback_scope(&mut self) -> Option<xrack_renderer_wgpu::CanvasCallbackScope> {
        self.state.as_mut().map(|state| {
            state
                .renderer
                .set_canvas_device_scale(state.window.scale_factor() as f32);
            state
                .renderer
                .canvas_callback_scope(self.base_scene.clone())
        })
    }

    fn window_event_at(&mut self, id: WindowId, event: WindowEvent, at: Instant) {
        #[cfg(target_os = "windows")]
        if matches!(event, WindowEvent::Moved(_))
            && let Some(state) = &self.state
            && state.window.id() == id
        {
            self.web_views.parent_moved();
        }
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(state) = self.state.as_mut().filter(|state| state.window.id() == id) else {
            return;
        };
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        state.accessibility.process_event(&state.window, &event);
        let scale = state.window.scale_factor();
        let publish_hover = match &event {
            WindowEvent::CursorMoved { position, .. } => {
                self.hover_pointer =
                    (!matches!(self.scroll_contact, Some(ScrollContact::Touch(..))))
                        .then_some(*position);
                true
            }
            WindowEvent::CursorLeft { .. }
            | WindowEvent::Focused(false)
            | WindowEvent::Occluded(true) => {
                self.hover_pointer = None;
                true
            }
            WindowEvent::Touch(touch) if touch.phase == TouchPhase::Started => {
                self.hover_pointer = None;
                true
            }
            _ => false,
        };
        let point = self
            .hover_pointer
            .map(|position| {
                let logical = position.to_logical::<f32>(scale);
                Point {
                    x: logical.x,
                    y: logical.y,
                }
            })
            .or_else(|| self.input.pointer_position());
        if let WindowEvent::MouseInput {
            button: MouseButton::Left,
            state: button,
            ..
        } = &event
        {
            if std::mem::take(&mut self.inspection_press) && *button == ElementState::Released {
                return;
            }
            if *button == ElementState::Pressed
                && self.scroll_contact.is_none()
                && self.pointer_capture.is_none()
                && let Some((layout, point)) = self.frame.layout().zip(point)
                && let Some(inspector) = self.component.window_inspector(&self.base_scene)
                && (inspector.picking() || self.modifiers.alt_key())
            {
                let scene = self.frame.scene();
                let picked =
                    xrack_layout::inspection_scene_view(scene, layout, point, &mut Vec::new())
                        .is_some_and(|(view, item, local, path)| {
                            let point = xrack_runtime::Point2D::new(
                                xrack_runtime::Length((local.x - item.bounds.x).into()),
                                xrack_runtime::Length((local.y - item.bounds.y).into()),
                            );
                            let (hit, _, _) = xrack_runtime::scene3d::inspect_scene_view(
                                view,
                                [item.bounds.width.into(), item.bounds.height.into()],
                                point,
                                false,
                            );
                            hit.valid && inspector.pick_spatial(&path, &hit.object_id)
                        });
                if !picked {
                    let path = self.input.inspection_path(scene, layout, point);
                    inspector.pick(path.as_deref());
                }
                self.inspection_press = true;
                state.window.request_redraw();
                return;
            }
        }
        let mouse = match &event {
            WindowEvent::MouseInput { button, state, .. }
                if !matches!(self.scroll_contact, Some(ScrollContact::Touch(..))) =>
            {
                PointerContact::for_mouse(*button)
                    .zip(point)
                    .map(|(contact, point)| (contact, *state, point, Instant::now()))
            }
            _ => None,
        };
        let moved =
            matches!(&event, WindowEvent::CursorMoved { .. }) && self.hover_pointer.is_some();
        if matches!(
            &event,
            WindowEvent::Focused(false) | WindowEvent::Occluded(true)
        ) {
            #[cfg(target_os = "ios")]
            self.cancel_ios_pointer_button();
            self.cancel_all_pointers();
        } else if matches!(&event, WindowEvent::CursorLeft { .. })
            && self
                .pointer_capture
                .as_ref()
                .is_some_and(|capture| matches!(capture.contact, PointerContact::Mouse(_)))
        {
            self.cancel_pointer();
        }
        if let Some((contact, ElementState::Released, point, now)) = mouse {
            self.release_pointer(contact, point, now);
        }
        self.handle_window_event(event, at);
        if let Some((contact, ElementState::Pressed, point, now)) = mouse {
            self.start_pointer(contact, point, now);
        } else if moved && let Some(point) = point {
            self.move_mouse_pointer(point);
        }
        if publish_hover {
            self.publish_hover();
        }
    }
    #[cfg(target_os = "ios")]
    fn ios_pointer_event(&mut self, event: ios::pointer::PointerInputEvent) {
        use ios::pointer::PointerInputEvent;

        let Some(state) = &self.state else { return };
        if !self.ios_application_active
            || matches!(self.scroll_contact, Some(ScrollContact::Touch(..)))
        {
            return;
        }
        let id = state.window.id();
        let scale = state.window.scale_factor();
        let device_id = DeviceId::dummy();
        match event {
            PointerInputEvent::Moved(position) => {
                if self.ios_pressed_button.is_none() {
                    self.window_event(
                        id,
                        WindowEvent::CursorMoved {
                            device_id,
                            position: position.to_physical(scale),
                        },
                    );
                }
            }
            PointerInputEvent::Left => {
                if self.ios_pressed_button.is_none() && self.hover_pointer.is_some() {
                    self.window_event(id, WindowEvent::CursorLeft { device_id });
                }
            }
            PointerInputEvent::Button {
                button,
                position,
                phase,
                modifiers,
                at,
            } => {
                let modifiers = modifiers | self.ios_held_modifiers.flags();
                let button = if phase == TouchPhase::Started {
                    if self.ios_pressed_button.is_some() {
                        return;
                    }
                    let routed = if button == MouseButton::Left && modifiers.control_key() {
                        MouseButton::Right
                    } else {
                        button
                    };
                    self.ios_pressed_button = Some(ios::pointer::ButtonPress {
                        physical: button,
                        routed,
                    });
                    routed
                } else {
                    let Some(press) = self
                        .ios_pressed_button
                        .filter(|press| press.physical == button)
                    else {
                        return;
                    };
                    press.routed
                };
                let position = position.to_physical(scale);
                let size = state.window.inner_size();
                self.modifiers = modifiers;
                self.window_event(
                    id,
                    WindowEvent::CursorMoved {
                        device_id,
                        position,
                    },
                );
                match phase {
                    TouchPhase::Started => self.window_event_at(
                        id,
                        WindowEvent::MouseInput {
                            device_id,
                            state: ElementState::Pressed,
                            button,
                        },
                        at,
                    ),
                    TouchPhase::Ended => {
                        self.ios_pressed_button = None;
                        self.window_event_at(
                            id,
                            WindowEvent::MouseInput {
                                device_id,
                                state: ElementState::Released,
                                button,
                            },
                            at,
                        );
                        if position.x < 0.0
                            || position.x >= f64::from(size.width)
                            || position.y < 0.0
                            || position.y >= f64::from(size.height)
                        {
                            self.window_event(id, WindowEvent::CursorLeft { device_id });
                        }
                    }
                    _ => {}
                }
            }
            PointerInputEvent::ButtonCancelled(button) => {
                if self
                    .ios_pressed_button
                    .is_some_and(|press| press.physical == button)
                {
                    self.cancel_ios_pointer_button();
                    self.window_event(id, WindowEvent::CursorLeft { device_id });
                    self.update_editor();
                }
            }
            PointerInputEvent::Transform {
                position,
                delta,
                phase,
            } => {
                if phase == TouchPhase::Started && self.hover_pointer.is_none() {
                    let Some((position, layout)) = position.zip(self.frame.layout()) else {
                        return;
                    };
                    self.input.pointer_move(
                        self.frame.scene(),
                        layout,
                        Point {
                            x: position.x as f32,
                            y: position.y as f32,
                        },
                    );
                }
                self.update_trackpad_gesture(device_id, phase, delta);
            }
            PointerInputEvent::Scroll {
                position,
                delta,
                phase,
                modifiers,
            } => {
                if delta.x != 0.0 || delta.y != 0.0 {
                    // A trackpad pan's gesture location can move with the scroll.
                    // Keep routing from the last actual pointer location when available.
                    if self.hover_pointer.is_none()
                        && let Some(layout) = self.frame.layout()
                    {
                        self.input.pointer_move(
                            self.frame.scene(),
                            layout,
                            Point {
                                x: position.x as f32,
                                y: position.y as f32,
                            },
                        );
                    }
                    // Dispatch with the keyboard state carried by this scroll event.
                    let modifiers = modifiers | self.ios_held_modifiers.flags();
                    let previous_modifiers = std::mem::replace(&mut self.modifiers, modifiers);
                    self.window_event(
                        id,
                        WindowEvent::MouseWheel {
                            device_id,
                            delta: MouseScrollDelta::PixelDelta(delta.to_physical(scale)),
                            phase,
                        },
                    );
                    self.modifiers = previous_modifiers;
                } else if matches!(phase, TouchPhase::Started | TouchPhase::Cancelled) {
                    self.input.reset_wheel_adjustment();
                }
            }
        }
    }

    #[cfg(target_os = "ios")]
    fn cancel_ios_pointer_button(&mut self) {
        let Some(press) = self.ios_pressed_button.take() else {
            return;
        };
        let button = press.routed;
        if let Some(contact) = PointerContact::for_mouse(button) {
            self.cancel_pointer_contact(contact);
        }
        if button == MouseButton::Left {
            self.inspection_press = false;
            self.cancel_drag();
            self.cancel_direct_scroll();
            self.input.cancel_press();
        }
    }

    fn handle_window_event(&mut self, event: WindowEvent, at: Instant) {
        if matches!(
            &event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
                | WindowEvent::Touch(_)
        ) {
            self.profile_input_at = Some(at);
        }
        if self.state.is_none() {
            return;
        }
        match event {
            WindowEvent::ThemeChanged(theme) => {
                self.update_system_appearance(color_scheme(Some(theme)), None);
            }
            change @ (WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) => {
                let request_redraw: fn(&Window) =
                    if matches!(change, WindowEvent::ScaleFactorChanged { .. }) {
                        self.cancel_scale_rotate();
                        Window::request_redraw
                    } else {
                        request_resize_redraw
                    };
                self.publish_viewport();
                self.prepare_frame(self.transition_epoch.elapsed());
                self.refresh_editor_with_caret(CaretFollow::Viewports, request_redraw);
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw(false) {
                    self.fail(error);
                }
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::Touch(touch) => {
                #[cfg(target_os = "ios")]
                if touch.phase == TouchPhase::Started {
                    self.cancel_ios_pointer_button();
                }
                self.touch_event(touch);
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::PinchGesture {
                device_id,
                delta,
                phase,
            } => {
                self.update_trackpad_gesture(
                    device_id,
                    phase,
                    scale_rotate::TrackpadDelta::Scale(delta),
                );
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::RotationGesture {
                device_id,
                delta,
                phase,
            } => {
                self.update_trackpad_gesture(
                    device_id,
                    phase,
                    scale_rotate::TrackpadDelta::Rotation(f64::from(delta)),
                );
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[cfg(target_os = "macos")]
                if let Some(state) = self.state.as_mut()
                    && state.resize_drag.is_some()
                    && state.update_client_resize(self.frame.layout().is_some_and(|layout| {
                        self.input
                            .window_gestures_allowed(self.frame.scene(), layout)
                    }))
                {
                    return;
                }
                let Some(state) = self.state.as_ref() else {
                    return;
                };
                let p = position.to_logical::<f32>(state.window.scale_factor());
                let point = Point { x: p.x, y: p.y };
                if let Some(layout) = self.frame.layout()
                    && self
                        .input
                        .take_window_move(self.frame.scene(), layout, point)
                {
                    #[cfg(not(target_os = "android"))]
                    let _ = state.window.drag_window();
                    return;
                }
                match &mut self.scroll_contact {
                    Some(ScrollContact::Touch(..)) => return,
                    Some(
                        ScrollContact::MousePan(last)
                        | ScrollContact::MouseControl(last)
                        | ScrollContact::MouseViewport(last),
                    ) => {
                        *last = point;
                        self.move_direct_scroll(point, Instant::now());
                        return;
                    }
                    None => {
                        if self.move_direct_scroll(point, Instant::now()) {
                            self.scroll_contact = Some(ScrollContact::MouseViewport(point));
                            return;
                        }
                    }
                }
                if self.move_drag(point, Instant::now()) {
                    return;
                }
                let Some(state) = self.state.as_ref() else {
                    return;
                };
                if let Some(layout) = self.frame.layout() {
                    let before_resize = self.window_resize_cursor();
                    let changed = self.input.pointer_move(self.frame.scene(), layout, point);
                    if self.input.table_row_move_drag(layout, Instant::now()) {
                        state.window.request_redraw();
                        return;
                    }
                    let drag_was_claimed = self.input.table_drag_selection_claimed();
                    if self.input.move_table_drag_selection(layout, Instant::now()) {
                        if drag_was_claimed {
                            state.window.request_redraw();
                        } else {
                            self.update_editor();
                        }
                        return;
                    }
                    if changed || before_resize != self.window_resize_cursor() {
                        state.window.request_redraw();
                    }
                }
                if let Some(update) = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.scroll_bar_drag(self.frame.scene(), layout))
                {
                    self.apply_scroll_bar(update, false);
                    return;
                }
                if let Some(input) = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.split_drag(self.frame.scene(), layout))
                {
                    self.apply_split_resize(input);
                    return;
                }
                if let Some(input) = self.frame.layout().and_then(|layout| {
                    self.input
                        .table_resize_drag(self.frame.scene(), layout)
                        .or_else(|| self.input.table_row_resize_drag(self.frame.scene(), layout))
                }) {
                    self.apply_control(input);
                    return;
                }
                if self
                    .frame
                    .layout()
                    .is_some_and(|layout| self.input.table_column_move_drag(layout, Instant::now()))
                {
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                    return;
                }
                if self.input.pressed.is_some()
                    && self.input.pressed == self.input.focused
                    && self.input.focused.as_ref().is_some_and(|target| {
                        self.frame
                            .scene()
                            .at_path(&target.path)
                            .is_some_and(|node| self.input.is_text_editor(node, target))
                    })
                {
                    self.place_text_caret(point, true, None, true);
                    self.refresh_editor(false);
                }
                if let Some(input) = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.slider_drag(self.frame.scene(), layout))
                {
                    self.adjust_range(input);
                } else if self.input.has_slider_preview() {
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if matches!(self.scroll_contact, Some(ScrollContact::Touch(..))) {
                    return;
                }
                self.last_button_click = None;
                self.cancel_drag();
                self.input.pointer_leave();
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if matches!(self.scroll_contact, Some(ScrollContact::Touch(..))) {
                    return;
                }
                self.cancel_direct_scroll();
                if matches!(phase, TouchPhase::Started | TouchPhase::Cancelled) {
                    self.input.reset_wheel_adjustment();
                }
                if self.input.cancel_delay() {
                    self.update_editor();
                }
                self.dismiss_tooltip();
                let Some(state) = self.state.as_ref() else {
                    return;
                };
                let scale = state.window.scale_factor();
                let (delta, lines) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (
                        Point {
                            x: -x * 28.0,
                            y: -y * 28.0,
                        },
                        Some(Point { x: -x, y: -y }),
                    ),
                    MouseScrollDelta::PixelDelta(position) => (
                        Point {
                            x: -(position.x / scale) as f32,
                            y: -(position.y / scale) as f32,
                        },
                        None,
                    ),
                };
                let rows = if delta.y == 0.0 {
                    0
                } else {
                    delta.y.signum() as isize * ((delta.y.abs() / 28.0).round() as isize).max(1)
                };
                if self.frame.layout().is_some_and(|layout| {
                    self.input.menu_scroll(self.frame.scene(), layout, rows)
                        || self.input.choice_scroll(self.frame.scene(), layout, rows)
                }) {
                    self.input.reset_wheel_adjustment();
                    self.update_editor();
                } else if !self.input.pointer_on_stack_slide() {
                    let event = self.wheel_event(delta, lines);
                    if self.dispatch_wheel(event) {
                        self.input.reset_wheel_adjustment();
                        return;
                    }
                    if self.adjust_wheel(event, Instant::now()) {
                        return;
                    }
                    if !self.modifiers.shift_key()
                        && delta.y.abs() > delta.x.abs()
                        && let Some(layout) = self.frame.layout()
                    {
                        let distance = lines.map_or(delta.y, |lines| lines.y);
                        match self.input.tumbler_scroll(
                            self.frame.scene(),
                            layout,
                            distance,
                            lines.is_some(),
                        ) {
                            TumblerScroll::Select(action) => {
                                self.apply_control(action);
                                return;
                            }
                            TumblerScroll::Pending => return,
                            TumblerScroll::Unhandled => {}
                        }
                    }
                    let remaining = self.scroll_text_area(delta);
                    if self.frame.layout().is_some_and(|layout| {
                        self.input.scroll_wheel_in_scene(
                            self.frame.scene(),
                            layout,
                            remaining,
                            self.modifiers.shift_key() && delta.x == 0.0,
                        )
                    }) {
                        self.relayout_with_caret(false);
                    } else if remaining != delta {
                        self.refresh_editor(false);
                    }
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Released,
                ..
            } => {
                if self.input.pointer_on_stack_slide()
                    || matches!(self.scroll_contact, Some(ScrollContact::Touch(..)))
                {
                    return;
                }
                self.cancel_direct_scroll();
                self.dismiss_tooltip();
                if self.frame.layout().is_some_and(|layout| {
                    self.input
                        .pointer_context_menu_changes_focus(self.frame.scene(), layout)
                }) {
                    self.commit_spin();
                }
                if self.frame.layout().is_some_and(|layout| {
                    self.input
                        .open_context_menu(self.frame.scene(), layout, false)
                }) {
                    self.pending_clipboard = None;
                    self.update_editor();
                }
            }
            WindowEvent::MouseInput {
                button: button @ (MouseButton::Back | MouseButton::Forward),
                state: ElementState::Released,
                ..
            } => {
                self.cancel_direct_scroll();
                let key = if button == MouseButton::Back {
                    ShortcutKey::MouseBack
                } else {
                    ShortcutKey::MouseForward
                };
                let handled = MenuShortcut::new(key, ShortcutModifiers::default())
                    .is_some_and(|shortcut| self.route_shortcut(shortcut, false));
                if !handled && button == MouseButton::Back {
                    self.back_in_stack();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Middle,
                state,
                ..
            } => match (state, self.scroll_contact) {
                (ElementState::Pressed, None) if self.input.drag_position().is_none() => {
                    if let Some(point) = self.input.pointer_position() {
                        self.begin_direct_scroll(
                            ScrollContact::MousePan(point),
                            point,
                            Instant::now(),
                        );
                    }
                }
                (ElementState::Released, Some(ScrollContact::MousePan(point))) => {
                    self.end_direct_scroll(point, Instant::now());
                }
                _ => {}
            },
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => match (state, self.scroll_contact) {
                (_, Some(ScrollContact::Touch(..))) => {}
                (
                    ElementState::Released,
                    Some(ScrollContact::MouseControl(point) | ScrollContact::MouseViewport(point)),
                ) => {
                    self.end_direct_scroll(point, Instant::now());
                }
                (ElementState::Pressed, None) => {
                    if self.window_chrome_press() {
                        return;
                    }
                    if let Some(point) = self.input.pointer_position() {
                        self.begin_direct_scroll(
                            ScrollContact::MouseControl(point),
                            point,
                            Instant::now(),
                        );
                    }
                    if self.scroll_contact.is_none() {
                        let click = self.input.pointer_position().map(|point| PointerClick {
                            touch_device: None,
                            point,
                            time: at,
                        });
                        self.left_pointer(state, click);
                        if !self.input.table_drag_selection_armed()
                            && let (Some(layout), Some(point)) =
                                (self.frame.layout(), self.input.pointer_position())
                        {
                            self.input.arm_mouse_viewport_pan(
                                self.frame.scene(),
                                layout,
                                point,
                                Instant::now(),
                            );
                        }
                    }
                }
                _ => {
                    if state == ElementState::Released
                        && (self.input.cancel_window_move()
                            || self
                                .state
                                .as_mut()
                                .is_some_and(WindowState::finish_client_resize))
                    {
                        self.layout_changed(false);
                        return;
                    }
                    self.cancel_direct_scroll();
                    let click = self.input.pointer_position().map(|point| PointerClick {
                        touch_device: None,
                        point,
                        time: at,
                    });
                    self.left_pointer(state, click);
                }
            },
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                if self.input.drag_action().is_some()
                    && let Some(point) = self.input.drag_position()
                {
                    self.move_drag(point, Instant::now());
                }
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let event = KeyEvent::from(event);
                self.keyboard_input(&event, is_synthetic);
            }
            WindowEvent::Ime(Ime::Commit(value)) if !self.input.menu_open() => {
                if let Some(expected) = self.list_ime_focus.take() {
                    if self.input.list_typeahead_focus(self.frame.scene()) == Some(&expected) {
                        self.list_typeahead_text(&value);
                    }
                } else if !self.list_typeahead_text(&value) {
                    self.edit_text_from(EditAction::Insert(&value), EditSource::Ime);
                }
            }
            WindowEvent::Ime(Ime::Preedit(value, cursor)) if !self.input.menu_open() => {
                self.pending_clipboard = None;
                if !value.is_empty() {
                    self.input.cancel_shortcut_sequence();
                    self.list_ime_focus =
                        self.input.list_typeahead_focus(self.frame.scene()).cloned();
                }
                if !value.is_empty() && self.input.editor.is_some() {
                    self.input.dismiss_choice();
                }
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(value, cursor);
                }
                self.update_editor();
            }
            WindowEvent::Ime(Ime::Disabled) => {
                self.list_ime_focus = None;
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(String::new(), None);
                }
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                self.focus_active = focused;
                #[cfg(any(target_os = "android", target_os = "ios"))]
                self.sync_permission_readiness();
                self.input.set_editor_window_active(focused);
                if !focused {
                    #[cfg(target_os = "ios")]
                    {
                        self.pending_text_drop = None;
                        self.ios_held_modifiers = Default::default();
                        self.ios_edit_menu_escape_pressed = false;
                    }
                    #[cfg(target_os = "android")]
                    {
                        self.modifiers = self.android_keyboard.clear();
                        self.media.suspend_playback(Instant::now());
                    }
                    self.cancel_scale_rotate();
                    if let Some(state) = &mut self.state {
                        state.finish_client_resize();
                    }
                    self.cancel_drag();
                    self.input.cancel_shortcut_sequence();
                    self.input.set_painted_combo_completion(None);
                    self.cancel_direct_scroll();
                    self.dismiss_tooltip();
                    #[cfg(target_os = "ios")]
                    let preserve_paste = self
                        .pending_clipboard
                        .as_ref()
                        .is_some_and(PendingClipboard::reads_text);
                    #[cfg(not(target_os = "ios"))]
                    let preserve_paste = false;
                    if !preserve_paste {
                        self.pending_clipboard = None;
                        self.commit_spin();
                        self.input.cancel_table_edit();
                    }
                    self.input.dismiss_choice();
                    self.input.dismiss_menu();
                    self.input.cancel_press();
                    self.input.pointer_leave();
                    if let Some(editor) = &mut self.input.editor {
                        editor.set_preedit(String::new(), None);
                    }
                }
                self.update_editor();
                if focused {
                    self.finish_deferred_paste();
                }
            }
            WindowEvent::Occluded(occluded) => {
                #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
                {
                    self.gamepad_occluded = occluded;
                }
                if occluded {
                    self.timers.reset_frame_baselines();
                    self.cancel_scale_rotate();
                    if let Some(state) = &mut self.state {
                        state.finish_client_resize();
                    }
                    self.input.cancel_window_move();
                    self.cancel_drag();
                    self.input.set_painted_combo_completion(None);
                    self.cancel_direct_scroll();
                    self.input.finish_scroll_bar();
                } else {
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}

/// Open a native window and run a generated component on the main thread.
pub fn run<C: Component + 'static>(component: C) -> Result<(), String> {
    run_with_frame_profile(component, FrameProfileOptions::default())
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
