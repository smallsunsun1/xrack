#[cfg(target_os = "android")]
use crate::android::host::{
    ActiveEventLoop, AndroidEvent, ApplicationHandler, EventLoop, EventLoopProxy, Window,
};
#[cfg(target_os = "linux")]
use crate::linux_gamepad::Monitor as GamepadMonitor;
#[cfg(target_os = "macos")]
use crate::macos_gamepad;
#[cfg(target_os = "macos")]
use crate::macos_gamepad::Monitor as GamepadMonitor;
use crate::system_tray::{self, TrayActivation, TrayHost};
#[cfg(target_os = "windows")]
use crate::windows_gamepad::Monitor as GamepadMonitor;
use crate::{Application, ClipboardPort, LocalExecutor, UserEvent, queue::EventQueue};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    rc::{Rc, Weak},
    sync::{Arc, mpsc::TrySendError},
    time::Instant,
};
#[cfg(not(target_os = "android"))]
use winit::{
    application::ApplicationHandler,
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    window::Window,
};
use winit::{event::WindowEvent, event_loop::ControlFlow, window::WindowId};
use xrack_renderer_wgpu::{GpuMemoryHint, GpuSelection, RenderDevice, Renderer};
#[cfg(any(target_os = "android", target_os = "ios"))]
use xrack_runtime::ApplicationState;
use xrack_runtime::{
    Component, EventLoopError, EventLoopRegistration, LocaleContext, LocaleId,
    SecondaryWindowRegistration,
};

type WindowKey = u64;
type UiCallback = Box<dyn FnOnce() + Send>;
const CALLBACK_CAPACITY: usize = 256;

#[cfg(any(target_os = "android", target_os = "ios"))]
type StateHandler = Rc<dyn Fn(ApplicationState)>;
#[cfg(any(target_os = "android", target_os = "ios"))]
type UrlHandler = Rc<dyn Fn(&str)>;

#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Clone)]
enum DocumentsHandler {
    Temporary(Rc<dyn Fn(Result<crate::OpenedDocuments, String>)>),
    #[cfg(target_os = "android")]
    ShareInbox(Rc<dyn Fn(Result<crate::ReceivedShare, String>)>),
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl DocumentsHandler {
    fn delivery_mode(&self) -> crate::open_documents::DeliveryMode {
        use crate::open_documents::DeliveryMode;
        match self {
            Self::Temporary(_) => DeliveryMode::Temporary,
            #[cfg(target_os = "android")]
            Self::ShareInbox(_) => DeliveryMode::ShareInbox,
        }
    }
}

pub(crate) enum DesktopEvent {
    Commands,
    InvokeCallbacks,
    PollTasks,
    #[cfg(target_os = "macos")]
    Gamepad(macos_gamepad::Message),
    #[cfg(target_os = "ios")]
    ApplicationState(ApplicationState),
    #[cfg(target_os = "android")]
    TrimRenderCaches,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    OpenUrl(String),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    OpenDocuments(crate::open_documents::Documents),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    DocumentsReady(crate::open_documents::Delivery),
    #[cfg(target_os = "ios")]
    RestoreSessionState(Vec<u8>),
    Window(WindowKey, Option<crate::host::Ticket>, UserEvent),
    Tray(WindowKey, TrayEvent),
}

#[cfg(any(target_os = "android", target_os = "ios"))]
enum MobileOpenRequest {
    Url(String),
    Documents(crate::open_documents::Documents),
}

pub(crate) enum TrayEvent {
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", target_os = "windows")),
        allow(dead_code)
    )]
    Activated(TrayActivation),
    PollTasks,
    #[cfg(target_os = "linux")]
    Failed {
        mount: u64,
        error: String,
    },
    #[cfg(target_os = "windows")]
    ContextMenu {
        mount: u64,
        anchor: (i32, i32),
    },
    #[cfg(target_os = "windows")]
    Restore {
        mount: u64,
        taskbar_created: bool,
    },
}

#[derive(Clone)]
pub(crate) struct TrayEvents {
    key: WindowKey,
    proxy: EventLoopProxy<DesktopEvent>,
}

impl TrayEvents {
    #[cfg(target_os = "linux")]
    pub fn key(&self) -> WindowKey {
        self.key
    }

    pub fn post(&self, event: TrayEvent) {
        let _ = self.proxy.send_event(DesktopEvent::Tray(self.key, event));
    }
}

#[derive(Clone)]
pub(crate) struct WindowEvents {
    key: WindowKey,
    ticket: Option<crate::host::Ticket>,
    proxy: EventLoopProxy<DesktopEvent>,
}

impl WindowEvents {
    pub(crate) fn for_surface(&self, ticket: crate::host::Ticket) -> Self {
        Self {
            ticket: Some(ticket),
            ..self.clone()
        }
    }

    pub(crate) fn post(&self, event: UserEvent) -> bool {
        if self
            .ticket
            .as_ref()
            .is_some_and(crate::host::Ticket::expired)
        {
            return false;
        }
        self.proxy
            .send_event(DesktopEvent::Window(self.key, self.ticket.clone(), event))
            .is_ok()
    }

    pub(crate) fn accessibility(
        &self,
        _event_loop: &ActiveEventLoop,
        window: &Window,
    ) -> Result<crate::WindowAccessibility, &'static str> {
        #[cfg(not(target_os = "android"))]
        let handler = AccessibilityEvents {
            events: self.clone(),
            window_id: window.id(),
        };
        #[cfg(target_os = "ios")]
        return crate::ios::Accessibility::new(window, self.clone(), handler)
            .ok_or("the iOS window does not have an accessibility view");
        #[cfg(target_os = "android")]
        return Ok(crate::android::accessibility::Accessibility::new(
            _event_loop.android_app().clone(),
            self.clone(),
            window.id(),
        ));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        Ok(accesskit_winit::Adapter::with_direct_handlers(
            _event_loop,
            window,
            handler.clone(),
            handler.clone(),
            handler,
        ))
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
struct AccessibilityEvents {
    events: WindowEvents,
    window_id: WindowId,
}

#[cfg(not(target_os = "android"))]
impl AccessibilityEvents {
    fn post(&self, window_event: accesskit_winit::WindowEvent) {
        self.events
            .post(UserEvent::Accessibility(accesskit_winit::Event {
                window_id: self.window_id,
                window_event,
            }));
    }
}

#[cfg(not(target_os = "android"))]
impl accesskit::ActivationHandler for AccessibilityEvents {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        self.post(accesskit_winit::WindowEvent::InitialTreeRequested);
        None
    }
}

#[cfg(not(target_os = "android"))]
impl accesskit::ActionHandler for AccessibilityEvents {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        self.post(accesskit_winit::WindowEvent::ActionRequested(request));
    }
}

#[cfg(not(target_os = "android"))]
impl accesskit::DeactivationHandler for AccessibilityEvents {
    fn deactivate_accessibility(&mut self) {
        self.post(accesskit_winit::WindowEvent::AccessibilityDeactivated);
    }
}

pub(crate) struct DesktopGraphics {
    pub(crate) instance: wgpu::Instance,
    devices: Vec<RenderDevice>,
    memory_hint: GpuMemoryHint,
}

impl DesktopGraphics {
    fn new(_event_loop: &ActiveEventLoop, memory_hint: GpuMemoryHint) -> Self {
        #[cfg(not(target_os = "android"))]
        let descriptor = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(
            _event_loop.owned_display_handle(),
        ));
        #[cfg(target_os = "android")]
        let descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        Self {
            instance: wgpu::Instance::new(descriptor),
            devices: Vec::new(),
            memory_hint,
        }
    }

    pub(crate) fn renderer(
        &mut self,
        surface: &wgpu::Surface<'_>,
        initial_scene: &xrack_runtime::Node,
    ) -> Result<Renderer, String> {
        if let Some(device) = self
            .devices
            .iter()
            .find(|device| device.supports_surface(surface))
        {
            return Renderer::with_device(device.clone());
        }
        let selection = GpuSelection {
            memory_hint: self.memory_hint,
            ..GpuSelection::from_env()?
        };
        #[cfg(target_os = "windows")]
        if let Some(loader) = crate::window_warmup::take_request() {
            let device = pollster::block_on(RenderDevice::request_with_selection(
                self.instance.clone(),
                Some(surface),
                selection,
            ))?;
            // Attach before the first painter or speculative program can compile.
            loader.bind(device.clone());
            let mut renderer = Renderer::with_device(device.clone())?;
            renderer.set_streaming_uploads(
                std::env::var_os("XRACK_STREAM_UPLOADS").is_none_or(|v| v != "0"),
            );
            self.devices.push(device);
            return Ok(renderer);
        }
        let (renderer, device) = pollster::block_on(Renderer::new_with_render_device(
            self.instance.clone(),
            Some(surface),
            Some(initial_scene),
            selection,
        ))?;
        self.devices.push(device);
        Ok(renderer)
    }
}

#[cfg(all(test, windows))]
pub(super) fn mount_ime_test(
    app: &mut Application<impl Component>,
    proxy: EventLoopProxy<DesktopEvent>,
    el: &ActiveEventLoop,
) -> Result<Arc<Window>, String> {
    app.events = Some(WindowEvents {
        key: 1,
        ticket: None,
        proxy,
    });
    let mut graphics = DesktopGraphics::new(el, GpuMemoryHint::Compact);
    app.resume(el, &mut graphics, None)?;
    app.native_window()
        .ok_or_else(|| "The IME probe resumed without a native window".to_owned())
}

pub(crate) trait HostedWindow {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn gamepad_target(&self) -> Option<u64>;
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn source_generation(&self) -> u64;
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn gamepad_changed(&mut self, event: xrack_runtime::GamepadEvent);
    fn resume(
        &mut self,
        event_loop: &ActiveEventLoop,
        graphics: &mut DesktopGraphics,
        owner: Option<&Window>,
    ) -> Result<WindowId, String>;
    fn suspend(&mut self);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn publish_application_state(&mut self, state: ApplicationState, notify: bool);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn trim_render_caches(&mut self);
    #[cfg(target_os = "ios")]
    fn set_ios_application_active(&mut self, active: bool);
    fn window_id(&self) -> Option<WindowId>;
    fn native_window(&self) -> Option<Arc<Window>>;
    fn secondary_windows(&self) -> Option<Rc<[SecondaryWindowRegistration]>>;
    fn close(&mut self);
    fn request_close(&mut self) -> bool;
    fn take_close_request(&mut self) -> bool;
    #[cfg(target_os = "android")]
    fn begin_input_batch(&mut self, started_at: Instant);
    #[cfg(target_os = "android")]
    fn android_event(&mut self, event: AndroidEvent);
    fn tick(&mut self, now: Instant);
    fn refresh_deadline(&mut self, now: Instant) -> Option<Instant>;
    fn refresh_after_desktop_update(&mut self);
    fn user_event(&mut self, event: UserEvent);
    fn window_event(&mut self, id: WindowId, event: WindowEvent);
    fn take_error(&mut self) -> Option<String>;
}

type SharedClipboard = Rc<RefCell<ClipboardPort>>;
type WindowFactory = Box<dyn FnOnce(WindowEvents, SharedClipboard) -> Box<dyn HostedWindow>>;

enum Command {
    Open(WindowKey, WindowFactory),
    Close(WindowKey),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    AddScreenAwake(WindowKey, u64),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    RemoveScreenAwake(u64),
    OpenTray(WindowKey, TrayHost),
    CloseTray(WindowKey),
    SetLocale(LocaleId),
    FollowSystemLocale,
}

struct Commands {
    frame_profile: crate::FrameProfileOptions,
    memory_hint: Cell<Option<GpuMemoryHint>>,
    locale: LocaleContext,
    next: Cell<WindowKey>,
    closed: Cell<bool>,
    checking_close: Cell<Option<WindowKey>>,
    pending: RefCell<Vec<Command>>,
    proxy: EventLoopProxy<DesktopEvent>,
    #[cfg(target_os = "android")]
    android_app: android_activity::AndroidApp,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    application_data_dir: Result<std::path::PathBuf, String>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    application_cache_dir: Result<std::path::PathBuf, String>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    credential_store: crate::MobileCredentialStore,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    application_state: tokio::sync::watch::Sender<ApplicationState>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    state_handler: RefCell<Option<StateHandler>>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    foreground: Rc<crate::local_task::active::ActiveTasks>,
    #[cfg(target_os = "ios")]
    motion: crate::ios::motion::MotionService,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    url_handler: RefCell<Option<UrlHandler>>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    documents_handler: RefCell<Option<(u64, DocumentsHandler)>>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    session_state: RefCell<Option<Rc<crate::session_state::SessionState>>>,
}

impl Commands {
    #[expect(
        clippy::expect_used,
        reason = "window and tray events can outlive their owners, so desktop IDs cannot be reused"
    )]
    fn key(&self) -> WindowKey {
        let key = self.next.get();
        self.next.set(
            key.checked_add(1)
                .expect("desktop window identities exhausted"),
        );
        key
    }

    fn enqueue(&self, command: Command) -> Result<(), String> {
        if self.closed.get() {
            return Err("the XRack desktop is closed".into());
        }
        let mut pending = self.pending.borrow_mut();
        if let Command::Close(key) = &command
            && (self.checking_close.get() == Some(*key)
                || pending
                    .iter()
                    .any(|queued| matches!(queued, Command::Close(other) if other == key)))
        {
            return Ok(());
        }
        if pending.is_empty() {
            self.proxy
                .send_event(DesktopEvent::Commands)
                .map_err(|_| "the XRack desktop is closed")?;
        }
        pending.push(command);
        Ok(())
    }

    fn events(&self, key: WindowKey) -> WindowEvents {
        WindowEvents {
            key,
            ticket: None,
            proxy: self.proxy.clone(),
        }
    }
}

/// A UI-thread handle for opening additional windows in the same event loop.
#[derive(Clone)]
pub struct Desktop(Weak<Commands>);

impl Desktop {
    /// Locate private, persistent storage for this Android or iOS application.
    /// The application can create its own subdirectories and files here.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn application_data_dir(&self) -> Result<std::path::PathBuf, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        commands.application_data_dir.clone()
    }

    /// Open a durable snapshot store in the mobile application's private data directory.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn application_state_store(&self) -> Result<crate::ApplicationStateStore, String> {
        self.application_data_dir()
            .map(crate::ApplicationStateStore::new)
    }

    /// Access background transfers associated with this application.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn downloads(&self) -> Result<crate::MobileDownloads, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        #[cfg(target_os = "ios")]
        drop(commands);
        Ok(crate::MobileDownloads {
            #[cfg(target_os = "android")]
            app: commands.android_app.clone(),
        })
    }

    /// Restore a document from bytes previously returned by `MobileDocument::bookmark_data`.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn restore_document(
        &self,
        bookmark: Vec<u8>,
        writable: bool,
    ) -> Result<crate::MobileDocument, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        #[cfg(target_os = "android")]
        let app = commands.android_app.clone();
        drop(commands);
        crate::native_dialog::file_worker(move || {
            #[cfg(target_os = "android")]
            return crate::MobileDocument::restore(app, &bookmark, writable)
                .map_err(std::io::Error::other);
            #[cfg(target_os = "ios")]
            return crate::MobileDocument::restore(&bookmark, writable);
        })
        .await
        .map_err(|error| error.to_string())
    }

    /// Release an Android document grant even if the original file has moved.
    #[cfg(target_os = "android")]
    pub async fn release_document_access(&self, bookmark: Vec<u8>) -> Result<(), String> {
        let app = self
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .android_app
            .clone();
        crate::native_dialog::file_worker(move || {
            crate::MobileDocument::forget(&app, &bookmark).map_err(std::io::Error::other)
        })
        .await
        .map_err(|error| error.to_string())
    }

    /// Locate private, discardable storage for this Android or iOS application.
    /// The system may remove cached files. Create needed directories before writing.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn application_cache_dir(&self) -> Result<std::path::PathBuf, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        commands.application_cache_dir.clone()
    }

    /// Open the application's device-local credential store.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn credential_store(&self) -> Result<crate::MobileCredentialStore, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        Ok(commands.credential_store.clone())
    }

    /// Subscribe to the application's default network path.
    /// Android apps must declare `android.permission.ACCESS_NETWORK_STATE`.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn watch_network(&self) -> Result<crate::NetworkWatch, String> {
        let _commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        crate::NetworkWatch::new(
            #[cfg(target_os = "android")]
            &_commands.android_app,
        )
    }

    /// Subscribe to accelerometer or gyroscope readings while the app is active.
    ///
    /// Sampling pauses in the background and resumes with the next foreground session.
    /// The requested period is a hint, with a minimum of five milliseconds.
    /// Returns an error if the device does not provide the requested sensor.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn watch_motion(
        &self,
        sensor: crate::MotionSensor,
        period: std::time::Duration,
    ) -> Result<crate::MotionUpdates, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        crate::MotionUpdates::new(
            #[cfg(target_os = "android")]
            &commands.android_app,
            #[cfg(target_os = "ios")]
            &commands.motion,
            sensor,
            period,
        )
    }

    /// Decode distinct textual barcodes from a local image on a worker thread.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn decode_image_barcodes(
        &self,
        path: impl Into<std::path::PathBuf>,
    ) -> Result<Vec<crate::DecodedBarcode>, String> {
        let _commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        crate::barcode::decode(
            path.into(),
            #[cfg(target_os = "android")]
            _commands.android_app.clone(),
        )
        .await
    }

    /// Speak text through the system voice. Starting another utterance stops the current one.
    /// Dropping the future stops its utterance without affecting a newer request.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn speak_text(
        &self,
        text: &str,
        options: crate::SpeechOptions,
    ) -> Result<crate::SpeechOutcome, String> {
        options.validate(text)?;
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        #[cfg(target_os = "android")]
        let result = crate::android::speech::speak(&commands.android_app, text, &options).await;
        #[cfg(target_os = "ios")]
        let result = {
            drop(commands);
            crate::ios::speech::speak(text, &options).await
        };
        result
    }

    /// Stop the current utterance. Its pending request completes with `SpeechOutcome::Stopped`.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn stop_speech(&self) -> Result<(), String> {
        let _commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        #[cfg(target_os = "android")]
        return crate::android::speech::stop(&_commands.android_app);
        #[cfg(target_os = "ios")]
        {
            crate::ios::speech::stop();
            Ok(())
        }
    }

    /// Observe the current power-saving policy and thermal state.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn watch_power(&self) -> Result<crate::PowerWatch, String> {
        let _commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        crate::PowerWatch::new(
            #[cfg(target_os = "android")]
            &_commands.android_app,
        )
    }

    /// Read the application's last reported mobile lifecycle state.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn application_state(&self) -> Result<ApplicationState, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        Ok(*commands.application_state.borrow())
    }

    /// Replace the callback for foreground state changes on the UI thread.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn on_application_state_changed(
        &self,
        handler: impl Fn(ApplicationState) + 'static,
    ) -> Result<(), String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        commands.state_handler.replace(Some(Rc::new(handler)));
        Ok(())
    }

    /// Receive URLs delivered by the OS. Register during setup to receive the launch URL.
    /// The application can validate the URL and use it to select a destination.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn on_open_url(&self, handler: impl Fn(&str) + 'static) -> Result<(), String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        commands.url_handler.replace(Some(Rc::new(handler)));
        Ok(())
    }

    /// Replace the app's dynamic launcher actions from the UI thread. Shortcuts
    /// are delivered to the same `on_open_url` handler as other app links.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn set_app_shortcuts(&self, actions: &[crate::AppShortcut]) -> Result<(), String> {
        let actions = crate::app_shortcuts::validated(actions)?;
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        #[cfg(target_os = "android")]
        {
            let app = commands.android_app.clone();
            drop(commands);
            crate::app_shortcuts::replace_android(app, actions).await
        }
        #[cfg(target_os = "ios")]
        {
            drop(commands);
            crate::ios::app_shortcuts::replace(&actions)
        }
    }

    /// Register during setup to capture and restore app-defined UI state.
    /// The operating system carries up to 64 KiB of opaque state between
    /// instances. Save callbacks run on the UI thread and should capture a
    /// small snapshot without blocking. Returning `None` skips the snapshot.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn on_session_state(
        &self,
        save: impl Fn() -> Result<Option<Vec<u8>>, String> + 'static,
        restore: impl Fn(&[u8]) -> Result<(), String> + 'static,
    ) -> Result<(), String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        commands
            .session_state
            .replace(Some(Rc::new(crate::session_state::SessionState::new(
                save, restore,
            ))));
        Ok(())
    }

    /// During setup, register an inbox for files opened with this application.
    /// The handler receives a batch of private copies or an error on the UI thread.
    /// The limit applies to the sum of all bytes in a batch. Each batch can contain
    /// up to 32 documents.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn on_open_documents(
        &self,
        max_total_bytes: u64,
        handler: impl Fn(Result<crate::OpenedDocuments, String>) + 'static,
    ) -> Result<(), String> {
        self.set_document_handler(
            max_total_bytes,
            DocumentsHandler::Temporary(Rc::new(handler)),
        )
    }

    /// Open Android's durable inbox for complete share and document-open deliveries.
    #[cfg(target_os = "android")]
    pub fn share_inbox(&self) -> Result<crate::ShareInbox, String> {
        Ok(crate::ShareInbox::in_container(
            &self.application_data_dir()?,
        ))
    }

    /// During Android setup, register a document receiver that saves each batch
    /// before invoking the UI-thread handler. This registers the application's
    /// document receiver in place of `on_open_documents`.
    #[cfg(target_os = "android")]
    pub fn on_open_documents_inbox(
        &self,
        max_total_bytes: u64,
        handler: impl Fn(Result<crate::ReceivedShare, String>) + 'static,
    ) -> Result<(), String> {
        self.set_document_handler(
            max_total_bytes,
            DocumentsHandler::ShareInbox(Rc::new(handler)),
        )
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn set_document_handler(
        &self,
        max_total_bytes: u64,
        handler: DocumentsHandler,
    ) -> Result<(), String> {
        if max_total_bytes == 0 || i64::try_from(max_total_bytes).is_err() {
            return Err(
                "Set a positive document byte limit within the 64-bit signed range.".into(),
            );
        }
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        commands
            .documents_handler
            .replace(Some((max_total_bytes, handler)));
        Ok(())
    }

    /// Share the desktop's language context with a component from its creation.
    pub fn locale_context(&self) -> Result<LocaleContext, String> {
        self.0
            .upgrade()
            .map(|commands| commands.locale.clone())
            .ok_or_else(|| "the XRack desktop is closed".into())
    }

    /// Use the mobile host's system languages again, or the catalog defaults on desktop.
    pub fn follow_system_locale(&self) -> Result<(), String> {
        self.0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .enqueue(Command::FollowSystemLocale)
    }

    /// Select the UI language for windows and tray icons on this desktop.
    pub fn set_locale(&self, locale: &str) -> Result<(), String> {
        let locale = locale
            .parse::<LocaleId>()
            .map_err(|error| format!("invalid UI locale `{locale}`: {error}"))?;
        self.0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .enqueue(Command::SetLocale(locale))
    }

    /// Set the graphics allocation policy before the desktop creates its
    /// first device. Windows sharing this desktop also share its policy.
    pub fn set_gpu_memory_hint(&self, hint: GpuMemoryHint) -> Result<(), String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        if commands.memory_hint.get().is_none() {
            return Err("The desktop has already initialized its graphics device".into());
        }
        commands.memory_hint.set(Some(hint));
        Ok(())
    }

    pub fn open<C: Component + 'static>(&self, component: C) -> Result<DesktopWindow, String> {
        self.open_window(component, None, None)
    }

    /// Apply the resource limits before the first draw and whenever a mobile
    /// surface is recreated. The renderer's quality policy stays unchanged.
    pub fn open_game<C: Component + 'static>(
        &self,
        component: C,
        budget: crate::GameGpuBudget,
    ) -> Result<DesktopWindow, String> {
        budget.validate()?;
        self.open_window(component, None, Some(budget))
    }

    /// Open a window and report its available logical content size before layout
    /// and when the native viewport changes.
    pub fn open_with_viewport<C: Component + 'static>(
        &self,
        component: C,
        mut handler: impl FnMut(&mut C, crate::Size) + 'static,
    ) -> Result<DesktopWindow, String> {
        self.open_window(
            component,
            Some(Box::new(move |component, metrics| {
                handler(component, metrics.logical_size)
            })),
            None,
        )
    }

    fn open_window<C: Component + 'static>(
        &self,
        component: C,
        viewport_handler: Option<crate::ViewportHandler<C>>,
        game_budget: Option<crate::GameGpuBudget>,
    ) -> Result<DesktopWindow, String> {
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        component.set_locale_context(commands.locale.clone());
        let key = commands.key();
        let frame_profile = commands.frame_profile.clone();
        commands.enqueue(Command::Open(
            key,
            Box::new(move |events, clipboard| {
                let mut window = make_window(component, events, clipboard, frame_profile);
                window.viewport_handler = viewport_handler;
                window.game_budget = game_budget;
                Box::new(window)
            }),
        ))?;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        commands.foreground.open(key);
        Ok(DesktopWindow {
            desktop: self.clone(),
            key,
        })
    }

    /// Register a windowless SystemTrayIcon component with the desktop.
    pub fn register_tray<C: Component + 'static>(
        &self,
        component: C,
    ) -> Result<DesktopTray, String> {
        if !crate::host::capabilities().tray_menu {
            return Err(system_tray::unsupported());
        }
        let commands = self.0.upgrade().ok_or("the XRack desktop is closed")?;
        component.set_locale_context(commands.locale.clone());
        let key = commands.key();
        let events = TrayEvents {
            key,
            proxy: commands.proxy.clone(),
        };
        commands.enqueue(Command::OpenTray(
            key,
            TrayHost::new(Box::new(component), events)?,
        ))?;
        Ok(DesktopTray {
            desktop: self.clone(),
            key,
        })
    }
}

/// A UI-thread handle for removing a system tray component from the desktop.
#[derive(Clone)]
pub struct DesktopTray {
    desktop: Desktop,
    key: WindowKey,
}

impl DesktopTray {
    pub fn close(&self) -> Result<(), String> {
        self.desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .enqueue(Command::CloseTray(self.key))
    }
}

/// A UI-thread handle for a hosted window.
#[derive(Clone)]
pub struct DesktopWindow {
    desktop: Desktop,
    key: WindowKey,
}

/// A request to keep the screen awake while its window is open and the app is active.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[must_use = "keep this guard alive while the screen should stay awake"]
pub struct ScreenAwakeGuard {
    desktop: Desktop,
    request: u64,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl Drop for ScreenAwakeGuard {
    fn drop(&mut self) {
        if let Some(commands) = self.desktop.0.upgrade() {
            let _ = commands.enqueue(Command::RemoveScreenAwake(self.request));
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl DesktopWindow {
    /// Run a fresh UI-thread future once per active period. Going inactive
    /// drops the previous future, including on rapid background/return cycles.
    /// Completion waits for a new activation. Closing the window or calling
    /// ForegroundTask::abort stops all future runs of this registration.
    pub fn repeat_while_active<F: Future<Output = ()> + 'static>(
        &self,
        start: impl Fn() -> F + 'static,
    ) -> Result<crate::ForegroundTask, String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        commands.foreground.register(self.key, start)
    }

    /// Obtain one foreground position after requesting `MobilePermission::Location`.
    /// The request ends when the application leaves the foreground.
    pub async fn current_location(&self) -> Result<crate::LocationFix, String> {
        let (events, lifecycle) = self.location_context()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::CurrentLocation(crate::location::Request {
            lifecycle,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the location request finished")?
    }

    /// Subscribe to positions after requesting `MobilePermission::Location`.
    ///
    /// Pass zero to receive fixes at the system's cadence, or request a minimum
    /// movement in meters. Dropping the handle or leaving the foreground ends
    /// the subscription. Provider errors surface through `next_fix()`.
    pub fn watch_location(
        &self,
        minimum_distance_meters: f32,
    ) -> Result<crate::LocationUpdates, String> {
        let (events, lifecycle) = self.location_context()?;
        let (request, updates) =
            crate::location::WatchRequest::new(minimum_distance_meters, lifecycle)?;
        if events.post(UserEvent::WatchLocation(request)) {
            Ok(updates)
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    fn location_context(
        &self,
    ) -> Result<(WindowEvents, tokio::sync::watch::Receiver<ApplicationState>), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        let lifecycle = commands.application_state.subscribe();
        if *lifecycle.borrow() != ApplicationState::Active {
            return Err("Request a location from the active application.".into());
        }
        Ok((commands.events(self.key), lifecycle))
    }

    /// Render a pending animation from the display-link event on the UI thread.
    /// Ordinary windows retain UIKit redraw scheduling by default.
    #[cfg(target_os = "ios")]
    pub fn set_display_link_rendering(&self, enabled: bool) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::RenderOnDisplayLink(enabled))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Observe foreground surface submissions without changing resolution,
    /// effects or refresh policy. Replaces any existing observer on this window.
    /// The callback runs on the UI thread and should return immediately.
    pub fn observe_submissions(
        &self,
        report: impl FnMut(crate::SubmissionPacing) + Send + 'static,
    ) -> Result<(), String> {
        self.set_submission_monitor(Some(crate::mobile_frame_rate::monitor::Monitor::new(
            report,
        )))
    }

    pub fn stop_observing_submissions(&self) -> Result<(), String> {
        self.set_submission_monitor(None)
    }

    fn set_submission_monitor(
        &self,
        monitor: Option<crate::mobile_frame_rate::monitor::Monitor>,
    ) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::ObserveSubmissions(monitor))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Limit continuous animation refreshes for this window. Zero uses the display cadence.
    ///
    /// The window may refresh sooner for user input, layout changes, and ordinary timers.
    pub fn set_animation_frame_rate(&self, frames_per_second: u16) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::SetAnimationFrameRate(frames_per_second))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Request that the system keep the screen awake while this window is open
    /// and the app is active. Dropping the guard releases the request.
    pub fn keep_screen_awake(&self) -> Result<ScreenAwakeGuard, String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        let request = commands.key();
        commands.enqueue(Command::AddScreenAwake(self.key, request))?;
        Ok(ScreenAwakeGuard {
            desktop: self.desktop.clone(),
            request,
        })
    }

    /// Set the orientation policy of this Android Activity or iOS scene.
    /// `Ok` means the request was queued. The OS may retain its current
    /// orientation, for example in multi-window mode.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn set_screen_orientation(
        &self,
        orientation: crate::ScreenOrientation,
    ) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::ScreenOrientation(orientation))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Set mobile system bar visibility and icon appearance for this window.
    /// Android allows temporarily revealing hidden bars with edge gestures.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn set_system_bars(&self, options: crate::MobileSystemBars) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::MobileSystemBars(options))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Apply the native screen privacy policy while this window displays sensitive content.
    /// Android protects the window's captured pixels. iOS covers the view when its scene
    /// resigns activity or indicates an active capture.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn set_screen_privacy_enabled(&self, enabled: bool) -> Result<(), String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        if commands
            .events(self.key)
            .post(UserEvent::ScreenPrivacy(enabled))
        {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Queue system touch feedback from a user interaction in this mobile window.
    /// The host rechecks focus when it delivers the request.
    pub fn perform_haptic_feedback(&self, feedback: crate::HapticFeedback) -> Result<(), String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        if events.post(UserEvent::HapticFeedback(feedback)) {
            Ok(())
        } else {
            Err("the XRack desktop is closed".into())
        }
    }

    /// Ask the operating system to open an absolute link in its registered app.
    /// Call from a user action. Returns whether the system accepted the launch.
    pub async fn open_external_url(&self, url: &str) -> Result<bool, String> {
        let url = crate::mobile_navigation::absolute_external_url(url)?;
        self.mobile_navigation(crate::mobile_navigation::Target::Url(url))
            .await
    }

    /// Open this app's system settings so the user can manage its permissions.
    /// Returns whether the system accepted the launch.
    pub async fn open_app_settings(&self) -> Result<bool, String> {
        self.mobile_navigation(crate::mobile_navigation::Target::AppSettings)
            .await
    }

    /// Open this application's notification settings, or its reminder channel on Android.
    pub async fn open_notification_settings(&self) -> Result<bool, String> {
        self.mobile_navigation(crate::mobile_navigation::Target::NotificationSettings)
            .await
    }

    async fn mobile_navigation(
        &self,
        target: crate::mobile_navigation::Target,
    ) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::MobileNavigation(
            crate::mobile_navigation::Request { target, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the system handled the link")?
    }

    /// Query a configured mobile permission from an active window without prompting the user.
    pub async fn permission_status(
        &self,
        permission: crate::MobilePermission,
    ) -> Result<crate::PermissionStatus, String> {
        self.permission_operation(permission, crate::permission::Operation::Query)
            .await
    }

    /// Ask the operating system for a configured permission from an active window.
    /// Call in response to a user action. If already granted, returns without prompting.
    pub async fn request_permission(
        &self,
        permission: crate::MobilePermission,
    ) -> Result<crate::PermissionStatus, String> {
        let status = self
            .permission_operation(permission, crate::permission::Operation::Request)
            .await?;
        self.refresh_permission_observers();
        Ok(status)
    }

    /// Observe a configured permission without prompting the user.
    /// The observation refreshes on window activation and after permission requests.
    pub fn observe_permission(
        &self,
        permission: crate::MobilePermission,
    ) -> Result<crate::PermissionUpdates, String> {
        self.observe_setting(|updates| {
            crate::permission::Observation::Permission(permission, updates)
        })
    }

    pub async fn location_authorization(&self) -> Result<crate::LocationAuthorization, String> {
        crate::permission::read(
            &self.mobile_window_events()?,
            UserEvent::LocationAuthorization,
        )
        .await
    }

    /// Observe foreground location permission and its precision without starting a location request.
    pub fn observe_location_authorization(
        &self,
    ) -> Result<crate::MobileSettingsUpdates<crate::LocationAuthorization>, String> {
        self.observe_setting(crate::permission::Observation::Location)
    }

    pub async fn notification_settings(&self) -> Result<crate::MobileNotificationSettings, String> {
        crate::permission::read(
            &self.mobile_window_events()?,
            UserEvent::NotificationSettings,
        )
        .await
    }

    /// Observe notification permission and the platform's delivery settings.
    pub fn observe_notification_settings(
        &self,
    ) -> Result<crate::MobileSettingsUpdates<crate::MobileNotificationSettings>, String> {
        self.observe_setting(crate::permission::Observation::Notifications)
    }

    fn observe_setting<T>(
        &self,
        observe: impl FnOnce(crate::permission::Updates<T>) -> crate::permission::Observation,
    ) -> Result<crate::MobileSettingsUpdates<T>, String> {
        let events = self.mobile_window_events()?;
        let (updates, receiver) = tokio::sync::watch::channel(None);
        if !events.post(UserEvent::ObservePermission(observe(updates))) {
            return Err("the XRack desktop is closed".into());
        }
        Ok(crate::MobileSettingsUpdates(receiver))
    }

    fn mobile_window_events(&self) -> Result<WindowEvents, String> {
        let commands = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?;
        Ok(commands.events(self.key))
    }

    /// Ask the active mobile window to present system device-owner authentication.
    /// Call in response to a user action. Dropping the future cancels the request.
    pub async fn authenticate_device(
        &self,
        reason: impl Into<String>,
    ) -> Result<crate::DeviceAuthentication, String> {
        let reason = reason.into();
        let reason = reason.trim();
        if reason.is_empty() {
            return Err("Device authentication requires a nonempty reason.".into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AuthenticateDevice(
            crate::device_authentication::Request {
                reason: reason.to_owned(),
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before authentication finished")?
    }

    /// Open the mobile system camera and return its temporary JPEG, if the user takes a photo.
    /// Call from a user action. iOS requires `NSCameraUsageDescription` in the application's Info.plist.
    pub async fn capture_photo(&self) -> Result<Option<crate::CapturedPhoto>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::CapturePhoto(crate::photo_capture::Request {
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the camera finished")?
    }

    /// Open the mobile system camera to record a private movie with audio.
    /// The default limits are 60 seconds and a 256 MiB output file.
    pub async fn record_video(&self) -> Result<Option<crate::CapturedVideo>, String> {
        self.record_video_with_limits(
            crate::video_capture::DEFAULT_MAX_SECONDS,
            crate::video_capture::DEFAULT_MAX_BYTES,
        )
        .await
    }

    /// Set the camera's duration limit and the maximum accepted file size.
    /// Android delegates recording limits to the system camera and enforces the
    /// file size on return. iOS requires camera and microphone usage descriptions.
    /// Returns `Ok(None)` when the user dismisses the camera.
    pub async fn record_video_with_limits(
        &self,
        max_seconds: u32,
        max_bytes: u64,
    ) -> Result<Option<crate::CapturedVideo>, String> {
        let limits = crate::video_capture::Limits::new(max_seconds, max_bytes)?;
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::RecordVideo(crate::video_capture::Request {
            limits,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before recording finished")?
    }

    /// Save a local image to the mobile system photo library after a user action.
    /// Keep the source file alive until the request completes. On iOS declare
    /// `NSPhotoLibraryAddUsageDescription` in the application's Info.plist.
    pub async fn save_photo_to_library(
        &self,
        path: impl Into<std::path::PathBuf>,
    ) -> Result<(), String> {
        self.save_media_to_library(path.into(), crate::media_selection::MediaKind::Photos)
            .await
    }

    /// Add a local video to the system photo library. Keep the source file alive until completion.
    /// On iOS declare `NSPhotoLibraryAddUsageDescription` in the application's Info.plist.
    pub async fn save_video_to_library(
        &self,
        path: impl Into<std::path::PathBuf>,
    ) -> Result<(), String> {
        self.save_media_to_library(path.into(), crate::media_selection::MediaKind::Videos)
            .await
    }

    async fn save_media_to_library(
        &self,
        path: std::path::PathBuf,
        kind: crate::media_selection::MediaKind,
    ) -> Result<(), String> {
        if !path.is_absolute() || path.file_name().is_none() {
            let error = match kind {
                crate::media_selection::MediaKind::Photos => {
                    "Provide an absolute local image path."
                }
                crate::media_selection::MediaKind::Videos => {
                    "Provide an absolute local video path."
                }
            };
            return Err(error.into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SaveToPhotoLibrary(
            crate::photo_library::Request { path, kind, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the media file was saved")?
    }

    /// Open the system print panel for a local PDF. Returns true when the
    /// system accepts the document and false if the user cancels.
    pub async fn print_pdf(
        &self,
        path: impl Into<std::path::PathBuf>,
        title: impl Into<String>,
    ) -> Result<bool, String> {
        let path = path.into();
        let title = title.into();
        if !path.is_absolute() || title.trim().is_empty() {
            return Err("Printing requires an absolute PDF path and a job name.".into());
        }
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::PrintPdf(crate::native_dialog::PrintPdfRequest {
            path,
            title,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "The window closed before the print dialog finished.")?
    }

    /// Preview a read-only snapshot of a local file. Returns false if a
    /// suitable preview is unavailable. Android returns after launching the
    /// viewer. iOS returns after Quick Look is dismissed.
    pub async fn preview_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        let path = path.into();
        if !path.is_absolute() {
            return Err("Document preview requires an absolute file path.".into());
        }
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::PreviewFile(
            crate::native_dialog::PreviewFileRequest { path, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "The window closed before the document preview finished.")?
    }

    /// Present the system editor for a new event. The user chooses whether to
    /// save it. Android reports handoff, while iOS reports the editor outcome.
    pub async fn edit_calendar_event(
        &self,
        draft: crate::CalendarEvent,
    ) -> Result<crate::CalendarEventOutcome, String> {
        draft.validate_title()?;
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::EditCalendarEvent(
            crate::calendar_event::Request { draft, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "The window closed before the calendar editor finished.")?
    }

    /// Present the native mobile date picker. Canceling returns `None`.
    pub async fn pick_date(
        &self,
        initial: xrack_runtime::Date,
        range: std::ops::RangeInclusive<xrack_runtime::Date>,
    ) -> Result<Option<xrack_runtime::Date>, String> {
        let picker = crate::calendar_selection::Picker::date(initial, range)?;
        self.pick_date_time(picker)
            .await?
            .map(|value| picker.selected_date(value))
            .transpose()
    }

    /// Present the native mobile time picker and preserve the initial seconds.
    /// The user selects hours and minutes within the inclusive range.
    pub async fn pick_time(
        &self,
        initial: xrack_runtime::Time,
        range: std::ops::RangeInclusive<xrack_runtime::Time>,
    ) -> Result<Option<xrack_runtime::Time>, String> {
        let picker = crate::calendar_selection::Picker::time(initial, range)?;
        self.pick_date_time(picker)
            .await?
            .map(|value| picker.selected_time(value))
            .transpose()
    }

    async fn pick_date_time(
        &self,
        picker: crate::calendar_selection::Picker,
    ) -> Result<Option<i32>, String> {
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SelectDateTime(
            crate::calendar_selection::Request { picker, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the date or time picker finished")?
    }

    /// Open a live camera scanner and return the first recognized textual barcode.
    /// Canceling or dropping the request closes the scanner.
    pub async fn scan_barcode(&self) -> Result<Option<crate::DecodedBarcode>, String> {
        #[cfg(target_os = "android")]
        if self
            .request_permission(crate::MobilePermission::Camera)
            .await?
            != crate::PermissionStatus::Granted
        {
            return Err("Camera access is unavailable.".into());
        }
        let events = self.mobile_window_events()?;
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::ScanBarcode(crate::barcode::ScanRequest {
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the barcode scanner finished")?
    }

    /// Pick one phone or email through the system contacts interface.
    /// Cancellation returns `Ok(None)`.
    pub async fn select_contact(
        &self,
        field: crate::ContactField,
    ) -> Result<Option<crate::SelectedContact>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SelectContact(
            crate::contact_selection::Request { field, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the contact picker finished")?
    }

    /// Pick images with the mobile system picker. The selection owns app-local copies.
    /// The selection limit must be positive. Cancellation returns `Ok(None)`.
    pub async fn select_photos(
        &self,
        selection_limit: usize,
    ) -> Result<Option<crate::PhotoSelection>, String> {
        if selection_limit == 0 {
            return Err("The photo selection limit must be positive.".into());
        }
        self.select_media(
            crate::media_selection::MediaKind::Photos,
            selection_limit,
            None,
        )
        .await
        .map(|selection| selection.map(crate::PhotoSelection))
    }

    /// Pick videos without an application-level size budget. The copies
    /// require free space. Use `select_videos_with_byte_limit` for a quota.
    ///
    /// Keep the returned selection alive while playing or copying its files.
    /// Cancellation returns `Ok(None)`.
    pub async fn select_videos(
        &self,
        selection_limit: usize,
    ) -> Result<Option<crate::VideoSelection>, String> {
        self.pick_videos(selection_limit, None).await
    }

    /// Pick up to 32 videos and limit the total size of the app-local copies.
    pub async fn select_videos_with_byte_limit(
        &self,
        selection_limit: usize,
        max_total_bytes: u64,
    ) -> Result<Option<crate::VideoSelection>, String> {
        self.pick_videos(selection_limit, Some(max_total_bytes))
            .await
    }

    async fn pick_videos(
        &self,
        selection_limit: usize,
        max_total_bytes: Option<u64>,
    ) -> Result<Option<crate::VideoSelection>, String> {
        if !(1..=32).contains(&selection_limit) {
            return Err("The video selection limit must be between 1 and 32.".into());
        }
        if max_total_bytes.is_some_and(|n| n == 0 || n > i64::MAX as u64) {
            return Err("The video selection byte limit must be positive and fit in a signed 64-bit integer.".into());
        }
        self.select_media(
            crate::media_selection::MediaKind::Videos,
            selection_limit,
            max_total_bytes,
        )
        .await
        .map(|selection| selection.map(crate::VideoSelection))
    }

    async fn select_media(
        &self,
        kind: crate::media_selection::MediaKind,
        limit: usize,
        max_total_bytes: Option<u64>,
    ) -> Result<Option<crate::media_selection::MediaSelection>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::SelectMedia(crate::media_selection::Request {
            kind,
            limit,
            max_total_bytes,
            reply,
        })) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the media picker finished")?
    }

    /// Schedule a local notification. The app must already have notification authorization.
    pub async fn schedule_local_notification(
        &self,
        notification: crate::LocalNotification,
    ) -> Result<(), String> {
        self.schedule_local_notification_with_actions(notification, Vec::new())
            .await
    }

    /// Schedule a reminder with foreground buttons that each open an application route.
    pub async fn schedule_local_notification_with_actions(
        &self,
        notification: crate::LocalNotification,
        actions: Vec<crate::LocalNotificationAction>,
    ) -> Result<(), String> {
        crate::local_notification::validate_id(&notification.id)?;
        crate::local_notification::validate_actions(&actions)?;
        if notification.title.trim().is_empty() {
            return Err("A local notification requires a nonempty title.".into());
        }
        if self
            .permission_status(crate::MobilePermission::Notifications)
            .await?
            != crate::PermissionStatus::Granted
        {
            return Err("Notification permission has not been granted.".into());
        }
        self.local_notification(crate::local_notification::Operation::Schedule(
            notification,
            actions,
        ))
        .await?;
        self.refresh_permission_observers();
        Ok(())
    }

    /// Cancel pending delivery and remove any displayed notification with this ID.
    pub async fn cancel_local_notification(&self, id: impl Into<String>) -> Result<(), String> {
        let id = id.into();
        crate::local_notification::validate_id(&id)?;
        self.local_notification(crate::local_notification::Operation::Cancel(id))
            .await
    }

    async fn local_notification(
        &self,
        operation: crate::local_notification::Operation,
    ) -> Result<(), String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::LocalNotification(
            crate::local_notification::Request { operation, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the notification operation finished")?
    }

    /// Request microphone authorization and start receiving voice frames from the current input.
    /// Call in response to a user action. Keep the returned capture alive while the app uses it.
    #[cfg(feature = "media")]
    pub async fn start_voice_capture(&self) -> Result<crate::voice::VoiceCapture, String> {
        let status = self
            .request_permission(crate::MobilePermission::Microphone)
            .await?;
        if status != crate::PermissionStatus::Granted {
            return Err(
                "Microphone access is unavailable. Check the application's permissions.".into(),
            );
        }
        crate::voice::VoiceCapture::start(None).map_err(|error| error.to_string())
    }

    /// Record a new PCM WAV file from the current microphone after a user action.
    /// Stop the recorder when the application goes into the background.
    #[cfg(feature = "media")]
    pub async fn start_voice_recording(
        &self,
        destination: impl Into<std::path::PathBuf>,
        max_seconds: u32,
    ) -> Result<crate::voice::VoiceRecorder, String> {
        let capture = self.start_voice_capture().await?;
        crate::voice::VoiceRecorder::start(capture, destination.into(), max_seconds)
            .map_err(|error| error.to_string())
    }

    async fn permission_operation(
        &self,
        permission: crate::MobilePermission,
        operation: crate::permission::Operation,
    ) -> Result<crate::PermissionStatus, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        crate::permission::run(&events, permission, operation).await
    }

    fn refresh_permission_observers(&self) {
        if let Ok(events) = self.mobile_window_events() {
            events.post(UserEvent::RefreshPermissions);
        }
    }
}

#[cfg(target_os = "ios")]
impl DesktopWindow {
    /// Present the iOS color picker and return its final color when dismissed.
    /// With alpha controls hidden, the returned color keeps the initial alpha.
    /// Dropping the future cancels the native request.
    pub async fn select_color(
        &self,
        initial: xrack_runtime::Color,
        show_alpha: bool,
    ) -> Result<xrack_runtime::Color, String> {
        self.request_color(initial, show_alpha, None)?
            .await
            .map_err(|_| "the window closed before the color picker finished")?
    }

    /// Present the iOS color picker with live color previews.
    /// The callback runs in the task awaiting this future. Rapid updates may
    /// be combined. The return value is the final color after dismissal.
    /// Dropping this future cancels the request and stops the callback.
    pub async fn select_color_with_preview(
        &self,
        initial: xrack_runtime::Color,
        show_alpha: bool,
        on_preview: impl FnMut(xrack_runtime::Color),
    ) -> Result<xrack_runtime::Color, String> {
        let (preview, updates) = tokio::sync::watch::channel(initial);
        let result = self.request_color(initial, show_alpha, Some(preview))?;
        crate::native_dialog::receive_color_with_preview(result, updates, on_preview).await
    }

    fn request_color(
        &self,
        initial: xrack_runtime::Color,
        show_alpha: bool,
        preview: Option<tokio::sync::watch::Sender<xrack_runtime::Color>>,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<xrack_runtime::Color, String>>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::IosSelectColor(
            crate::native_dialog::ColorRequest {
                initial,
                show_alpha,
                preview,
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        Ok(result)
    }

    /// Present the iOS share sheet with text from this window.
    /// Returns false if the activity was canceled.
    pub async fn share_text(&self, text: impl Into<String>) -> Result<bool, String> {
        self.transfer(crate::native_dialog::Transfer::ShareText(text.into()))
            .await
    }

    /// Present the iOS share sheet for an existing file with an absolute path.
    /// Keep the source file available until this future completes.
    pub async fn share_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        self.share_files([path.into()]).await
    }

    /// Present one iOS share sheet for a nonempty batch of existing local files.
    /// Keep all source files available until this future completes.
    /// Returns false if the activity was canceled.
    pub async fn share_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to share.".into());
        }
        self.transfer(crate::native_dialog::Transfer::ShareFiles(paths))
            .await
    }

    /// Let the user export a copy of an existing file to Files.
    /// Keep the source file available until this future completes.
    /// Returns false if the user canceled the export.
    pub async fn export_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        self.export_files([path.into()]).await
    }

    /// Copy a nonempty batch of existing local files to a destination selected in Files.
    /// Keep the source files available until this future completes.
    /// Returns false if the folder picker is canceled and true after all copies are written.
    /// Existing files are kept. Copies with conflicting names receive a numeric suffix.
    pub async fn export_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to export.".into());
        }
        self.transfer(crate::native_dialog::Transfer::ExportFiles(paths))
            .await
    }

    /// Let the user grant access to an existing directory through iOS Files.
    /// Returns `Ok(None)` if the selection is canceled.
    pub async fn select_directory(&self) -> Result<Option<crate::IosDirectory>, String> {
        self.select_ios_directory(false).await
    }

    /// Select a directory where the application can create new files and folders.
    pub async fn select_writable_directory(&self) -> Result<Option<crate::IosDirectory>, String> {
        self.select_ios_directory(true).await
    }

    async fn select_ios_directory(
        &self,
        writable: bool,
    ) -> Result<Option<crate::IosDirectory>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::IosSelectDirectory(
            crate::native_dialog::DirectoryRequest { reply, writable },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the directory picker finished")?
    }

    async fn transfer(&self, operation: crate::native_dialog::Transfer) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::IosTransfer(
            crate::native_dialog::TransferRequest { operation, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the system operation finished")?
    }
}

#[cfg(target_os = "android")]
impl DesktopWindow {
    /// Copy a nonempty batch of local files into a directory selected by the user.
    /// Keep the source files available until this future completes. Returns false on cancellation.
    /// Creates new documents, preserving existing files with the same name.
    pub async fn export_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to export.".into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ExportFiles { paths, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the export finished")?
    }

    /// Share text through Android's system share sheet.
    /// Returns true when the user selects a receiving application, false on dismissal.
    pub async fn share_text(&self, text: impl Into<String>) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ShareText {
                text: text.into(),
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the share sheet finished")?
    }

    /// Present the Android share sheet for an existing file with an absolute path.
    pub async fn share_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        self.share_files([path.into()]).await
    }

    /// Share a nonempty batch of local files through one Android share sheet.
    /// Keep the sources available until this future completes. The chosen application receives
    /// temporary read-only access to copies. Returns false when the chooser is dismissed.
    pub async fn share_files(
        &self,
        paths: impl IntoIterator<Item = impl Into<std::path::PathBuf>>,
    ) -> Result<bool, String> {
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        if paths.is_empty() {
            return Err("Choose at least one file to share.".into());
        }
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ShareFiles { paths, reply },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the share sheet finished")?
    }

    /// Export an existing absolute file through Android's system document picker.
    /// Keep the source file available until this future completes.
    pub async fn export_file(&self, path: impl Into<std::path::PathBuf>) -> Result<bool, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::ExportFile {
                path: path.into(),
                reply,
            },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the export finished")?
    }

    /// Grant access to a directory through Android's system document picker.
    /// Returns `Ok(None)` when the user cancels.
    pub async fn select_directory(&self) -> Result<Option<crate::AndroidDirectory>, String> {
        self.select_android_directory(false).await
    }

    /// Select a directory where the application can create new files and folders.
    pub async fn select_writable_directory(
        &self,
    ) -> Result<Option<crate::AndroidDirectory>, String> {
        self.select_android_directory(true).await
    }

    async fn select_android_directory(
        &self,
        writable: bool,
    ) -> Result<Option<crate::AndroidDirectory>, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        if !events.post(UserEvent::AndroidSystem(
            crate::native_dialog::AndroidSystemRequest::SelectDirectory { reply, writable },
        )) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the directory picker finished")?
    }
}

impl DesktopWindow {
    /// Open an original document through the Android or iOS file picker.
    /// An empty list accepts all file types. Returns None on cancellation.
    /// Call `MobileDocument::bookmark_data` on a worker thread to keep access.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn open_document(
        &self,
        extensions: impl IntoIterator<Item = impl Into<String>>,
        writable: bool,
    ) -> Result<Option<crate::MobileDocument>, String> {
        let extensions = extensions.into_iter().map(Into::into).collect();
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        let (reply, result) = tokio::sync::oneshot::channel();
        #[cfg(target_os = "android")]
        let request =
            UserEvent::AndroidSystem(crate::native_dialog::AndroidSystemRequest::OpenDocument {
                reply,
                extensions,
                writable,
            });
        #[cfg(target_os = "ios")]
        let request = UserEvent::IosOpenDocument(crate::native_dialog::OpenDocumentRequest {
            reply,
            extensions,
            writable,
        });
        if !events.post(request) {
            return Err("the XRack desktop is closed".into());
        }
        result
            .await
            .map_err(|_| "the window closed before the document picker finished")?
    }

    /// Queue a native webpage mount at a named XRack layout element.
    pub fn attach_web_view(
        &self,
        options: crate::WebViewOptions,
    ) -> Result<crate::WebView, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        crate::web_view::attach(events, options)
    }

    /// Offer a private snapshot of files from a dedicated region of a mobile window.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub async fn attach_file_drag(
        &self,
        options: crate::FileDragOptions,
    ) -> Result<crate::FileDrag, String> {
        let events = self
            .desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .events(self.key);
        crate::file_drag::attach(events, options).await
    }

    /// Queue a close request for the window's close handler.
    pub fn close(&self) -> Result<(), String> {
        self.desktop
            .0
            .upgrade()
            .ok_or("the XRack desktop is closed")?
            .enqueue(Command::Close(self.key))
    }
}

fn make_window<C: Component>(
    component: C,
    events: WindowEvents,
    clipboard: SharedClipboard,
    frame_profile: crate::FrameProfileOptions,
) -> Application<C> {
    let task_events = events.clone();
    let tasks = LocalExecutor::new(move || {
        task_events.post(UserEvent::PollTasks);
    });
    let _scope = tasks.enter();
    let mut app = Application::new(component, tasks.clone());
    app.configure_frame_profile(frame_profile);
    app.events = Some(events);
    app.clipboard = Some(clipboard);
    app
}

struct DesktopRuntime {
    callbacks: Arc<EventQueue<UiCallback>>,
    tasks: Rc<LocalExecutor>,
    commands: Rc<Commands>,
    clipboard: SharedClipboard,
    windows: BTreeMap<WindowKey, Box<dyn HostedWindow>>,
    trays: BTreeMap<WindowKey, TrayHost>,
    owned: BTreeMap<WindowKey, OwnedWindow>,
    native: HashMap<WindowId, WindowKey>,
    graphics: Option<DesktopGraphics>,
    resumed: bool,
    error: Option<String>,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    gamepad: Option<GamepadMonitor>,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    gamepad_target: Option<(WindowKey, u64)>,
    #[cfg(target_os = "macos")]
    gamepad_epoch: u64,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    screen_awake: crate::screen_awake::Requests,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    idle_timer: crate::screen_awake::IdleTimer,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    document_inbox: Option<crate::open_documents::Inbox>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pending_open_requests: Option<Vec<MobileOpenRequest>>,
}

struct OwnedWindow {
    owner: WindowKey,
    registration: SecondaryWindowRegistration,
}

impl DesktopRuntime {
    fn new(
        event_loop: &EventLoop<DesktopEvent>,
        frame_profile: crate::FrameProfileOptions,
    ) -> Self {
        let proxy = event_loop.create_proxy();
        let callback_events = proxy.clone();
        let callbacks = Arc::new(EventQueue::new(CALLBACK_CAPACITY, move || {
            let _ = callback_events.send_event(DesktopEvent::InvokeCallbacks);
        }));
        let task_events = proxy.clone();
        let tasks = LocalExecutor::new(move || {
            let _ = task_events.send_event(DesktopEvent::PollTasks);
        });
        let locale = LocaleContext::default();
        #[cfg(target_os = "android")]
        if let Ok(tags) =
            crate::android::application::preferred_locale_tags(event_loop.android_app())
        {
            locale.set_system_locales(tags.split(','));
        }
        #[cfg(target_os = "ios")]
        locale.set_system_locales(crate::ios_preferred_locales());
        Self {
            callbacks,
            tasks: tasks.clone(),
            commands: Rc::new(Commands {
                frame_profile,
                memory_hint: Cell::new(Some(GpuMemoryHint::default())),
                locale,
                next: Cell::new(0),
                closed: Cell::new(false),
                checking_close: Cell::new(None),
                pending: RefCell::new(Vec::new()),
                proxy,
                #[cfg(target_os = "android")]
                android_app: event_loop.android_app().clone(),
                #[cfg(target_os = "android")]
                application_data_dir: event_loop
                    .android_app()
                    .internal_data_path()
                    .ok_or_else(|| "Android application storage is unavailable".into()),
                #[cfg(target_os = "ios")]
                application_data_dir: crate::ios::directory::application_data_dir(),
                #[cfg(target_os = "android")]
                application_cache_dir: crate::android::directory::application_cache_dir(
                    event_loop.android_app(),
                ),
                #[cfg(target_os = "ios")]
                application_cache_dir: crate::ios::directory::application_cache_dir(),
                #[cfg(target_os = "android")]
                credential_store: crate::MobileCredentialStore::new(
                    event_loop.android_app().clone(),
                ),
                #[cfg(target_os = "ios")]
                credential_store: crate::MobileCredentialStore::new(),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                application_state: tokio::sync::watch::Sender::new(ApplicationState::Background),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                state_handler: RefCell::new(None),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                foreground: crate::local_task::active::ActiveTasks::new(&tasks),
                #[cfg(target_os = "ios")]
                motion: crate::ios::motion::MotionService::default(),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                url_handler: RefCell::new(None),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                documents_handler: RefCell::new(None),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                session_state: RefCell::new(None),
            }),
            clipboard: Rc::new(RefCell::new(ClipboardPort::new(
                #[cfg(target_os = "android")]
                event_loop.android_app().clone(),
            ))),
            windows: BTreeMap::new(),
            trays: BTreeMap::new(),
            owned: BTreeMap::new(),
            native: HashMap::new(),
            graphics: None,
            resumed: false,
            error: None,
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            gamepad: None,
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            gamepad_target: None,
            #[cfg(target_os = "macos")]
            gamepad_epoch: 0,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            screen_awake: crate::screen_awake::Requests::default(),
            #[cfg(target_os = "android")]
            idle_timer: crate::screen_awake::IdleTimer::new(event_loop.android_app().clone()),
            #[cfg(target_os = "ios")]
            idle_timer: crate::screen_awake::IdleTimer::default(),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            document_inbox: None,
            #[cfg(any(target_os = "android", target_os = "ios"))]
            pending_open_requests: Some(Vec::new()),
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    fn sync_gamepad_target(&mut self) {
        let target = if self.resumed {
            self.windows.iter().find_map(|(&key, window)| {
                window.gamepad_target().map(|generation| (key, generation))
            })
        } else {
            None
        };
        if self.gamepad_target == target {
            return;
        }

        let previous = std::mem::replace(&mut self.gamepad_target, target);
        #[cfg(target_os = "macos")]
        {
            self.gamepad_epoch = self.gamepad_epoch.wrapping_add(1);
        }
        if let Some(previous_monitor) = self.gamepad.take() {
            let disconnects = previous_monitor.stop();
            if let Some((key, generation)) = previous
                && let Some(window) = self.windows.get_mut(&key)
            {
                for event in disconnects {
                    if window.source_generation() != generation {
                        break;
                    }
                    window.gamepad_changed(event);
                }
            }
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        if target.is_some() {
            self.gamepad = GamepadMonitor::new();
        }
        #[cfg(target_os = "macos")]
        if let Some((key, generation)) = target
            && let Some(window) = self.windows.get_mut(&key)
        {
            let proxy = self.commands.proxy.clone();
            let epoch = self.gamepad_epoch;
            self.gamepad = GamepadMonitor::new(move |change| {
                let _ = proxy.send_event(DesktopEvent::Gamepad(macos_gamepad::Message {
                    epoch,
                    change,
                }));
            });
            if let Some(monitor) = &mut self.gamepad {
                for event in monitor.discover() {
                    if window.source_generation() != generation {
                        break;
                    }
                    window.gamepad_changed(event);
                }
            }
        }
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    fn poll_gamepad(&mut self, now: Instant) -> Option<Instant> {
        let (key, generation) = self.gamepad_target?;
        let window = self.windows.get_mut(&key)?;
        let (changes, deadline) = self.gamepad.as_mut()?.poll(now);
        for event in changes {
            if window.source_generation() != generation {
                break;
            }
            window.gamepad_changed(event);
        }
        Some(deadline)
    }

    fn register_event_loop(&self) -> Result<EventLoopRegistration, String> {
        let callbacks = self.callbacks.clone();
        EventLoopRegistration::new(move |callback| {
            callbacks.try_push(callback).map_err(|error| match error {
                TrySendError::Full(_) => EventLoopError::QueueFull,
                TrySendError::Disconnected(_) => EventLoopError::NotRunning,
            })
        })
        .map_err(|error| error.to_string())
    }

    fn invoke_callbacks(&mut self) {
        let _scope = self.tasks.enter();
        let callbacks = self.callbacks.take_batch();
        if callbacks.is_empty() {
            return;
        }
        for callback in callbacks {
            callback();
        }
        self.refresh_windows();
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn apply_session_state(&mut self, bytes: &[u8]) {
        if self.pending_open_requests.is_none() {
            return;
        }
        let session = self.commands.session_state.borrow().clone();
        if let Some(session) = session {
            let _scope = self.tasks.enter();
            session.restore(bytes);
            self.refresh_windows();
        }
        self.finish_session_startup();
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn finish_session_startup(&mut self) {
        let Some(pending) = self.pending_open_requests.take() else {
            return;
        };
        if let Some(session) = self.commands.session_state.borrow().as_ref() {
            session.finish_startup();
        }
        for request in pending {
            self.deliver_open_request(request);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn receive_open_request(&mut self, request: MobileOpenRequest) {
        // The platform can deliver launch input before the saved scene is available.
        let request = match (
            self.pending_open_requests.as_mut(),
            self.commands.session_state.borrow().as_ref(),
        ) {
            (Some(pending), Some(session)) => session.defer_open_request(request, pending),
            _ => Some(request),
        };
        if let Some(request) = request {
            self.deliver_open_request(request);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn deliver_open_request(&mut self, request: MobileOpenRequest) {
        match request {
            MobileOpenRequest::Url(url) => self.deliver_url(url),
            MobileOpenRequest::Documents(files) => self.enqueue_documents(files),
        }
    }

    fn refresh_windows(&mut self) {
        for window in self.windows.values_mut() {
            window.refresh_after_desktop_update();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn publish_application_state(&mut self, state: ApplicationState) {
        if self
            .commands
            .application_state
            .send_if_modified(|previous| {
                if *previous == state {
                    return false;
                }
                *previous = state;
                true
            })
        {
            self.sync_screen_awake();
            #[cfg(target_os = "ios")]
            self.commands
                .motion
                .set_active(state == ApplicationState::Active);
            if state == ApplicationState::Background {
                self.trim_render_caches();
                #[cfg(target_os = "ios")]
                crate::ios::speech::stop();
            }
            let handler = self.commands.state_handler.borrow().clone();
            let _scope = self.tasks.enter();
            self.commands
                .foreground
                .set_active(state == ApplicationState::Active);
            for window in self.windows.values_mut() {
                window.publish_application_state(state, true);
            }
            if let Some(handler) = handler {
                handler(state);
            }
            self.refresh_windows();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn trim_render_caches(&mut self) {
        // Android may destroy the window surface before reporting background.
        Renderer::trim_shared_image_cache();
        for window in self.windows.values_mut() {
            window.trim_render_caches();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn sync_screen_awake(&mut self) {
        let active =
            self.resumed && *self.commands.application_state.borrow() == ApplicationState::Active;
        if let Err(error) = self
            .idle_timer
            .set_awake(self.screen_awake.effective(active))
        {
            eprintln!("XRack screen awake: {error}");
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn deliver_url(&mut self, url: String) {
        let handler = self.commands.url_handler.borrow().clone();
        if let Some(handler) = handler {
            let _scope = self.tasks.enter();
            handler(&url);
            self.refresh_windows();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn enqueue_documents(&mut self, files: crate::open_documents::Documents) {
        let delivery = self
            .commands
            .documents_handler
            .borrow()
            .as_ref()
            .map(|(limit, handler)| (*limit, handler.delivery_mode()));
        if let Some((inbox, (limit, mode))) = self.document_inbox.as_ref().zip(delivery)
            && let Err(error) = inbox.try_send((files, limit, mode))
        {
            let message = match error {
                std::sync::mpsc::TrySendError::Full(_) => {
                    "The document inbox is full. Open the files again after the current import."
                }
                std::sync::mpsc::TrySendError::Disconnected(_) => {
                    "The document import worker has stopped."
                }
            };
            use crate::open_documents::{Delivery, DeliveryMode};
            self.deliver_documents(match mode {
                DeliveryMode::Temporary => Delivery::Temporary(Err(message.into())),
                #[cfg(target_os = "android")]
                DeliveryMode::ShareInbox => Delivery::Saved(Err(message.into())),
            });
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn deliver_documents(&mut self, outcome: crate::open_documents::Delivery) {
        use crate::open_documents::Delivery;
        let handler = self
            .commands
            .documents_handler
            .borrow()
            .as_ref()
            .map(|(_, handler)| handler.clone());
        if let Some(handler) = handler {
            let _scope = self.tasks.enter();
            match (handler, outcome) {
                (DocumentsHandler::Temporary(handler), Delivery::Temporary(result)) => {
                    handler(result)
                }
                #[cfg(target_os = "android")]
                (DocumentsHandler::ShareInbox(handler), Delivery::Saved(result)) => handler(result),
                #[cfg(target_os = "android")]
                _ => return,
            }
            self.refresh_windows();
        }
    }

    fn retire(&mut self, key: WindowKey) {
        let children: Vec<_> = self
            .owned
            .iter()
            .filter_map(|(&child, owned)| (owned.owner == key).then_some(child))
            .collect();
        for child in children {
            self.retire(child);
        }
        self.owned.remove(&key);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.commands.foreground.close_window(key);
        if let Some(mut window) = self.windows.remove(&key) {
            if let Some(id) = window.window_id() {
                self.native.remove(&id);
            }
            window.close();
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.screen_awake.close_window(key);
            self.sync_screen_awake();
        }
    }

    fn finish_close(&mut self, key: WindowKey) {
        let registration = self.owned.get(&key).map(|owned| owned.registration.clone());
        self.retire(key);
        if let Some(registration) = registration {
            registration.closed();
        }
    }

    fn request_close(&mut self, key: WindowKey) {
        let Some(window) = self.windows.get_mut(&key) else {
            return;
        };
        self.commands.checking_close.set(Some(key));
        let accepted = window.request_close();
        self.commands.checking_close.set(None);
        if accepted {
            self.finish_close(key);
        }
    }

    fn consume_close_requests(&mut self) -> bool {
        let pending: Vec<_> = self
            .windows
            .iter_mut()
            .filter_map(|(&key, window)| window.take_close_request().then_some(key))
            .collect();
        let consumed = !pending.is_empty();
        for key in pending {
            self.request_close(key);
        }
        consumed
    }

    fn exit_if_empty(&self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty()
            && self.trays.is_empty()
            && self.commands.pending.borrow().is_empty()
        {
            event_loop.exit();
        }
    }

    fn apply_commands(&mut self, event_loop: &ActiveEventLoop) {
        let pending = self.commands.pending.take();
        for command in pending {
            match command {
                Command::Open(key, make) => {
                    let window = make(self.commands.events(key), self.clipboard.clone());
                    self.windows.insert(key, window);
                    #[cfg(any(target_os = "android", target_os = "ios"))]
                    if let Some(window) = self.windows.get_mut(&key) {
                        let state = *self.commands.application_state.borrow();
                        window.publish_application_state(state, false);
                    }
                }
                Command::Close(key) => self.request_close(key),
                #[cfg(any(target_os = "android", target_os = "ios"))]
                Command::AddScreenAwake(key, request) => {
                    if self.windows.contains_key(&key) {
                        self.screen_awake.add(request, key);
                    }
                }
                #[cfg(any(target_os = "android", target_os = "ios"))]
                Command::RemoveScreenAwake(request) => self.screen_awake.remove(request),
                Command::OpenTray(key, tray) => {
                    self.trays.insert(key, tray);
                }
                Command::CloseTray(key) => {
                    self.trays.remove(&key);
                }
                Command::SetLocale(locale) => self.commands.locale.set_language(locale),
                Command::FollowSystemLocale => self.commands.locale.follow_system_locale(),
            }
        }
        self.consume_close_requests();
        if self.resumed {
            let keys: Vec<_> = self.windows.keys().copied().collect();
            for key in keys {
                self.mount_window(event_loop, key);
            }
            self.sync_secondary_windows(event_loop);
            self.sync_trays();
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_screen_awake();
        self.exit_if_empty(event_loop);
    }

    fn sync_tray(&mut self, key: WindowKey) -> bool {
        let Some(tray) = self.trays.get_mut(&key) else {
            return false;
        };
        if let Err(error) = tray.sync() {
            self.error.get_or_insert(error);
            self.trays.remove(&key);
            false
        } else {
            true
        }
    }

    fn sync_trays(&mut self) {
        if self.resumed {
            let keys: Vec<_> = self.trays.keys().copied().collect();
            for key in keys {
                self.sync_tray(key);
            }
        }
    }

    fn mount_window(&mut self, event_loop: &ActiveEventLoop, key: WindowKey) {
        let owner = self
            .owned
            .get(&key)
            .and_then(|owned| self.windows.get(&owned.owner))
            .and_then(|window| window.native_window());
        let Some(window) = self
            .windows
            .get_mut(&key)
            .filter(|window| window.window_id().is_none())
        else {
            return;
        };
        let graphics = self.graphics.get_or_insert_with(|| {
            DesktopGraphics::new(
                event_loop,
                self.commands.memory_hint.take().unwrap_or_default(),
            )
        });
        match window.resume(event_loop, graphics, owner.as_deref()) {
            Ok(id) => {
                self.native.insert(id, key);
            }
            Err(error) => {
                self.error.get_or_insert(error);
                self.finish_close(key);
            }
        }
    }

    fn sync_secondary_windows(&mut self, event_loop: &ActiveEventLoop) {
        if !self.resumed {
            return;
        }
        let mut requested = BTreeMap::new();
        for (&owner, window) in &self.windows {
            if let Some(windows) = window.secondary_windows() {
                for registration in windows.iter() {
                    requested.insert((owner, registration.id()), registration.clone());
                }
            }
        }
        let hidden: Vec<_> = self
            .owned
            .iter()
            .filter_map(|(&key, owned)| {
                (!requested.contains_key(&(owned.owner, owned.registration.id()))).then_some(key)
            })
            .collect();
        for key in hidden {
            self.retire(key);
        }
        for owned in self.owned.values() {
            requested.remove(&(owned.owner, owned.registration.id()));
        }
        for ((owner, _), registration) in requested {
            if !self.windows.contains_key(&owner) {
                continue;
            }
            let Some(component) = registration.mount() else {
                continue;
            };
            let key = self.commands.key();
            let mut window = make_window(
                component,
                self.commands.events(key),
                self.clipboard.clone(),
                self.commands.frame_profile.clone(),
            );
            let closing = window.take_close_request();
            self.windows.insert(key, Box::new(window));
            self.owned.insert(
                key,
                OwnedWindow {
                    owner,
                    registration,
                },
            );
            if closing {
                self.request_close(key);
            }
            self.mount_window(event_loop, key);
        }
    }
}

impl ApplicationHandler<DesktopEvent> for DesktopRuntime {
    #[cfg(target_os = "android")]
    fn application_state_changed(&mut self, state: ApplicationState) {
        self.publish_application_state(state);
    }

    #[cfg(target_os = "android")]
    fn capture_session_state(&mut self) -> Option<Vec<u8>> {
        let session = self.commands.session_state.borrow().clone()?;
        let _scope = self.tasks.enter();
        session.capture()
    }

    #[cfg(target_os = "android")]
    fn restore_initial_session_state(&mut self, bytes: Option<Vec<u8>>) {
        if let Some(bytes) = bytes {
            self.apply_session_state(&bytes);
        } else {
            self.finish_session_startup();
        }
    }

    #[cfg(target_os = "android")]
    fn new_events(&mut self) {
        let started_at = Instant::now();
        for window in self.windows.values_mut() {
            window.begin_input_batch(started_at);
        }
    }

    #[cfg(target_os = "android")]
    fn android_event(&mut self, event_loop: &ActiveEventLoop, event: AndroidEvent) {
        if matches!(&event, AndroidEvent::ConfigurationChanged)
            && let Ok(tags) =
                crate::android::application::preferred_locale_tags(event_loop.android_app())
            && self.commands.locale.set_system_locales(tags.split(','))
        {
            self.refresh_windows();
        }
        if let Some(&key) = self.native.get(&WindowId::dummy())
            && let Some(window) = self.windows.get_mut(&key)
        {
            window.android_event(event);
            if let Some(error) = window.take_error() {
                self.error.get_or_insert(error);
                self.finish_close(key);
            }
            self.exit_if_empty(event_loop);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if let Ok(tags) =
            crate::android::application::preferred_locale_tags(event_loop.android_app())
        {
            self.commands.locale.set_system_locales(tags.split(','));
        }
        self.resumed = true;
        self.apply_commands(event_loop);
        #[cfg(target_os = "ios")]
        for window in self.windows.values_mut() {
            window.set_ios_application_active(true);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    fn memory_warning(&mut self, _: &ActiveEventLoop) {
        self.trim_render_caches();
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.resumed = false;
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.sync_gamepad_target();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.sync_screen_awake();
        for tray in self.trays.values_mut() {
            tray.suspend();
        }
        // Winit delivers UIKit's WillResignActive as Suspended. System sheets
        // can send that notification without putting the app in the background.
        #[cfg(target_os = "ios")]
        for window in self.windows.values_mut().rev() {
            window.set_ios_application_active(false);
        }
        #[cfg(not(target_os = "ios"))]
        {
            self.native.clear();
            for window in self.windows.values_mut().rev() {
                window.suspend();
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.resumed = false;
            self.sync_screen_awake();
        }
        self.callbacks.close();
        self.tasks.close();
        self.commands.closed.set(true);
        self.commands.pending.take();
        self.trays.clear();
        for window in self.windows.values_mut().rev() {
            window.close();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: DesktopEvent) {
        let (key, event) = match event {
            DesktopEvent::Commands => {
                self.apply_commands(event_loop);
                return;
            }
            DesktopEvent::InvokeCallbacks => {
                self.invoke_callbacks();
                return;
            }
            DesktopEvent::PollTasks => {
                let _scope = self.tasks.enter();
                if self.tasks.poll_ready() {
                    self.refresh_windows();
                }
                return;
            }
            #[cfg(target_os = "macos")]
            DesktopEvent::Gamepad(message) => {
                self.sync_gamepad_target();
                if message.epoch == self.gamepad_epoch
                    && let Some((key, generation)) = self.gamepad_target
                    && let Some(window) = self.windows.get_mut(&key)
                    && let Some(monitor) = &mut self.gamepad
                {
                    monitor.update(message.change, |event| {
                        if window.source_generation() == generation {
                            window.gamepad_changed(event);
                        }
                    });
                }
                return;
            }
            #[cfg(target_os = "ios")]
            DesktopEvent::ApplicationState(state) => {
                if state == ApplicationState::Active {
                    self.finish_session_startup();
                    if self
                        .commands
                        .locale
                        .set_system_locales(crate::ios_preferred_locales())
                    {
                        self.refresh_windows();
                    }
                }
                self.publish_application_state(state);
                return;
            }
            #[cfg(target_os = "android")]
            DesktopEvent::TrimRenderCaches => {
                self.trim_render_caches();
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            DesktopEvent::OpenUrl(url) => {
                self.receive_open_request(MobileOpenRequest::Url(url));
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            DesktopEvent::OpenDocuments(files) => {
                self.receive_open_request(MobileOpenRequest::Documents(files));
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            DesktopEvent::DocumentsReady(outcome) => {
                self.deliver_documents(outcome);
                return;
            }
            #[cfg(target_os = "ios")]
            DesktopEvent::RestoreSessionState(bytes) => {
                self.apply_session_state(&bytes);
                return;
            }
            // A window may be recreated after an OS reply was posted but
            // before it reached this queue. Application tasks have no ticket.
            DesktopEvent::Window(key, ticket, event) => {
                if ticket.as_ref().is_some_and(crate::host::Ticket::expired) {
                    return;
                }
                (key, event)
            }
            DesktopEvent::Tray(key, event) => {
                match event {
                    TrayEvent::Activated(event) if self.resumed && self.sync_tray(key) => {
                        if let Some(tray) = self.trays.get_mut(&key) {
                            tray.activate(event);
                        }
                        self.sync_tray(key);
                    }
                    TrayEvent::PollTasks => {
                        if let Some(tray) = self.trays.get(&key) {
                            tray.poll_tasks();
                        }
                        if self.resumed {
                            self.sync_tray(key);
                        }
                    }
                    #[cfg(target_os = "linux")]
                    TrayEvent::Failed { mount, error }
                        if self
                            .trays
                            .get(&key)
                            .is_some_and(|tray| tray.has_mount(mount)) =>
                    {
                        self.error.get_or_insert(error);
                        self.trays.remove(&key);
                        self.exit_if_empty(event_loop);
                    }
                    #[cfg(target_os = "windows")]
                    TrayEvent::ContextMenu { mount, anchor }
                        if self.resumed && self.sync_tray(key) =>
                    {
                        if let Some(tray) = self.trays.get(&key) {
                            tray.request_menu(mount, anchor);
                        }
                    }
                    #[cfg(target_os = "windows")]
                    TrayEvent::Restore {
                        mount,
                        taskbar_created,
                    } if self.resumed && self.sync_tray(key) => {
                        if let Some(tray) = self.trays.get_mut(&key)
                            && let Err(error) = tray.restore(mount, taskbar_created)
                        {
                            self.error.get_or_insert(error);
                            self.trays.remove(&key);
                        }
                    }
                    _ => {}
                }
                return;
            }
        };
        if let Some(window) = self.windows.get_mut(&key) {
            window.user_event(event);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(&key) = self.native.get(&id) else {
            return;
        };
        #[cfg(target_os = "ios")]
        if matches!(event, WindowEvent::Occluded(true)) {
            // iOS reports DidEnterBackground via Occluded. Discard transient
            // input and release graphics at that point.
            self.native.remove(&id);
            if let Some(window) = self.windows.get_mut(&key) {
                window.suspend();
            }
            return;
        }
        #[cfg(target_os = "ios")]
        if !self.resumed && matches!(event, WindowEvent::RedrawRequested) {
            return;
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let gamepad_focus_changed =
            matches!(event, WindowEvent::Focused(_) | WindowEvent::Occluded(_));
        if matches!(event, WindowEvent::CloseRequested) {
            self.request_close(key);
        } else if matches!(event, WindowEvent::Destroyed) {
            self.finish_close(key);
        } else if let Some(window) = self.windows.get_mut(&key) {
            window.window_event(id, event);
            if let Some(error) = window.take_error() {
                self.error.get_or_insert(error);
                self.finish_close(key);
            }
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if gamepad_focus_changed {
            self.sync_gamepad_target();
        }
        self.sync_trays();
        self.exit_if_empty(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.consume_close_requests();
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.sync_gamepad_target();
        let now = Instant::now();
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let gamepad_deadline = self.poll_gamepad(now);
        for window in self.windows.values_mut() {
            window.tick(now);
        }
        let closes = self.consume_close_requests();
        let deadline = self
            .windows
            .values_mut()
            .filter_map(|window| window.refresh_deadline(now))
            .min();
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let deadline = deadline.into_iter().chain(gamepad_deadline).min();
        self.sync_secondary_windows(event_loop);
        self.sync_trays();
        event_loop.set_control_flow(if closes {
            // A close handler can request closure of another window.
            ControlFlow::Poll
        } else {
            deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
        self.exit_if_empty(event_loop);
    }
}

#[cfg(not(target_os = "android"))]
fn event_loop() -> Result<EventLoop<DesktopEvent>, String> {
    EventLoop::with_user_event()
        .build()
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "android")]
fn event_loop() -> Result<EventLoop<DesktopEvent>, String> {
    Err("Android requires run_android with the Activity's AndroidApp".into())
}

/// Run windows and system tray components on one UI thread.
pub fn run_desktop(setup: impl FnOnce(&Desktop) -> Result<(), String>) -> Result<(), String> {
    run_desktop_with_frame_profile(crate::FrameProfileOptions::default(), setup)
}

/// Run a desktop with explicit diagnostic settings for its windows.
pub fn run_desktop_with_frame_profile(
    frame_profile: crate::FrameProfileOptions,
    setup: impl FnOnce(&Desktop) -> Result<(), String>,
) -> Result<(), String> {
    run(event_loop()?, frame_profile, setup)
}

/// Run an XRack component from the Android Activity's native entry point.
#[cfg(target_os = "android")]
pub fn run_android(
    app: android_activity::AndroidApp,
    setup: impl FnOnce(&Desktop) -> Result<(), String>,
) -> Result<(), String> {
    run_android_with_frame_profile(app, crate::FrameProfileOptions::default(), setup)
}

/// Run the Android Activity with explicit diagnostics for its windows.
#[cfg(target_os = "android")]
pub fn run_android_with_frame_profile(
    app: android_activity::AndroidApp,
    frame_profile: crate::FrameProfileOptions,
    setup: impl FnOnce(&Desktop) -> Result<(), String>,
) -> Result<(), String> {
    #[cfg(feature = "media")]
    crate::android::directory::with_activity(&app, crate::register_android_media_host)?;
    run(EventLoop::new(app), frame_profile, setup)
}

fn run(
    event_loop: EventLoop<DesktopEvent>,
    frame_profile: crate::FrameProfileOptions,
    setup: impl FnOnce(&Desktop) -> Result<(), String>,
) -> Result<(), String> {
    crate::install_media_backend();
    let mut desktop = DesktopRuntime::new(&event_loop, frame_profile);
    let _registration = desktop.register_event_loop()?;
    {
        let _scope = desktop.tasks.enter();
        setup(&Desktop(Rc::downgrade(&desktop.commands)))?;
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let documents_enabled = desktop.commands.documents_handler.borrow().is_some();
    #[cfg(any(target_os = "android", target_os = "ios"))]
    if documents_enabled {
        desktop.document_inbox = Some(crate::open_documents::start(
            desktop.commands.proxy.clone(),
            #[cfg(target_os = "android")]
            event_loop.android_app().clone(),
        )?);
    }
    #[cfg(target_os = "ios")]
    let _application_events = crate::ios::application::install(
        desktop.commands.proxy.clone(),
        documents_enabled,
        desktop.commands.session_state.borrow().clone(),
    );
    #[cfg(target_os = "android")]
    let _application_events =
        if documents_enabled || desktop.commands.url_handler.borrow().is_some() {
            Some(crate::android::application::Registration::new(
                event_loop.android_app().clone(),
                desktop.commands.proxy.clone(),
                documents_enabled,
            )?)
        } else {
            None
        };
    event_loop
        .run_app(&mut desktop)
        .map_err(|error| error.to_string())?;
    desktop.error.take().map_or(Ok(()), Err)
}

pub(crate) fn run_window<C: Component + 'static>(
    component: C,
    viewport_handler: Option<crate::ViewportHandler<C>>,
    system_color_scheme_handler: Option<crate::SystemColorSchemeHandler<C>>,
    frame_profile: crate::FrameProfileOptions,
) -> Result<(), String> {
    run_paced_window(
        component,
        viewport_handler,
        system_color_scheme_handler,
        frame_profile,
        None,
        None,
        None,
    )
}

pub(crate) fn run_paced_window<C: Component + 'static>(
    component: C,
    viewport_handler: Option<crate::ViewportHandler<C>>,
    system_color_scheme_handler: Option<crate::SystemColorSchemeHandler<C>>,
    frame_profile: crate::FrameProfileOptions,
    pacing: Option<crate::GameWindowOptions>,
    quality: Option<crate::RenderQuality>,
    first_submission: Option<Box<dyn FnOnce()>>,
) -> Result<(), String> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    let _frame_thread = xrack_renderer_wgpu::window_scope();
    crate::install_media_backend();
    let event_loop = event_loop()?;
    let mut desktop = DesktopRuntime::new(&event_loop, frame_profile);
    let _registration = desktop.register_event_loop()?;
    let key = desktop.commands.key();
    let mut window = make_window(
        component,
        desktop.commands.events(key),
        desktop.clipboard.clone(),
        desktop.commands.frame_profile.clone(),
    );
    window.game_window = pacing;
    window.first_submission = first_submission;
    window.render_quality = quality;
    #[cfg(target_os = "macos")]
    if pacing.is_some() && window.frame_presentation == crate::PresentationProfile::Disabled {
        window.frame_presentation = crate::PresentationProfile::Presented;
    }
    window.viewport_handler = viewport_handler;
    window.system_color_scheme_handler = system_color_scheme_handler;
    desktop.windows.insert(key, Box::new(window));
    #[cfg(target_os = "ios")]
    let _application_events =
        crate::ios::application::install(desktop.commands.proxy.clone(), false, None);
    event_loop
        .run_app(&mut desktop)
        .map_err(|error| error.to_string())?;
    desktop.error.take().map_or(Ok(()), Err)
}

impl Drop for DesktopRuntime {
    fn drop(&mut self) {
        self.callbacks.close();
        self.tasks.close();
    }
}
