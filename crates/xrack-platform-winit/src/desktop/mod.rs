mod documents;
mod event_loop;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile;
mod session;
mod windows;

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
