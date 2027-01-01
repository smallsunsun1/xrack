use crate::{
    Component, LoaderFrame, LoaderItem, LoaderMount, LoaderSlot, Node, Property,
    SceneLoaderRegistration, SystemAppearanceBinding, WeakComponent, loader_candidate_scene,
};
use std::{
    any::Any,
    cell::{OnceCell, RefCell},
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
    rc::{Rc, Weak},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
};

/// Source bytes and optional export selected by an external loader's worker.
#[doc(hidden)]
pub struct ExternalSource {
    pub location: String,
    pub path: Option<PathBuf>,
    pub component: Option<String>,
    pub text: String,
}

/// The interpreter-owned component and its non-owning host handle.
#[doc(hidden)]
pub struct LoadedExternal {
    pub(crate) ui: Box<dyn Component>,
    pub(crate) item: Box<dyn Any>,
}

impl LoadedExternal {
    pub fn new<T: Component + 'static>(ui: T, item: WeakComponent<T>) -> Self {
        Self {
            ui: Box::new(ui),
            item: Box::new(item),
        }
    }
}

/// Portable prepared data captured by the worker. Construct the object and
/// its UI-thread state when the request reaches the current loader slot.
#[doc(hidden)]
pub type ExternalFactory = Box<dyn FnOnce() -> Result<LoadedExternal, String> + Send>;
type Prepare = fn(ExternalSource, &AtomicBool) -> Result<ExternalFactory, String>;
static PREPARE: OnceLock<Prepare> = OnceLock::new();

#[doc(hidden)]
pub fn register_external_loader(prepare: Prepare) {
    let _ = PREPARE.set(prepare);
}

struct Request {
    build: mpsc::Receiver<Result<ExternalFactory, String>>,
    gate: Rc<Property<bool>>,
    progress: Option<Arc<AtomicU32>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Request {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

type Mounted = Rc<RefCell<LoadedExternal>>;
type PartialMount = RefCell<Option<Mounted>>;

enum BuildAdvance {
    Waiting(LoaderFrame),
    Finished(Mounted),
}

struct ExternalBuild {
    factory: RefCell<Option<ExternalFactory>>,
    slot: LoaderSlot,
}

impl ExternalBuild {
    fn new(factory: ExternalFactory) -> Self {
        Self {
            factory: RefCell::new(Some(factory)),
            slot: LoaderSlot::default(),
        }
    }

    fn advance(&self) -> Result<BuildAdvance, String> {
        self.slot.try_update::<PartialMount, _, String>(
            0,
            (true, false),
            |target| {
                let factory = self
                    .factory
                    .take()
                    .ok_or("missing external component constructor")?;
                target.replace(Some(Rc::new(RefCell::new(factory()?))));
                Ok(())
            },
            |target| {
                let component = target
                    .borrow()
                    .as_ref()
                    .cloned()
                    .ok_or("missing constructed external component")?;
                Ok(BuildAdvance::Finished(component))
            },
            BuildAdvance::Waiting,
            |error| error,
        )
    }
}

enum Content {
    Loading(Request),
    Building(Box<ExternalBuild>),
    Ready(Rc<RefCell<LoadedExternal>>, LoaderMount),
    Failed(String),
}

enum PreparedSource {
    Idle,
    Waiting(LoaderFrame),
    Ready(Rc<RefCell<LoadedExternal>>, LoaderMount),
    Failed(String),
}

struct Selection {
    source: String,
    content: Content,
}

/// One externally loaded component, with a request scoped to the selected URI.
#[doc(hidden)]
#[derive(Default)]
pub struct ExternalLoader {
    current: RefCell<Option<Selection>>,
    status: Property<&'static str>,
    progress: Property<f64>,
    appearance: OnceCell<SystemAppearanceBinding>,
}

impl ExternalLoader {
    pub fn inherit_system_appearance(&self, appearance: &SystemAppearanceBinding) {
        self.appearance.get_or_init(|| appearance.clone());
    }

    fn ready(&self, component: Mounted, mount: LoaderMount) -> PreparedSource {
        if let Some(appearance) = self.appearance.get() {
            component
                .borrow()
                .ui
                .set_system_appearance_context(appearance.context());
        }
        PreparedSource::Ready(component, mount)
    }

    pub fn scene_model(&self, source: &str) -> Option<std::sync::Arc<crate::scene3d::SceneModel>> {
        self.read_scene_model(source, |scene, _| scene)
    }

    pub fn mounted_scene_model(
        &self,
        source: &str,
    ) -> Option<std::sync::Arc<crate::scene3d::SceneModel>> {
        self.read_scene_model(source, |scene, mount| mount.prepare_scene(scene))
    }

    pub fn mounted_scene(
        &self,
        source: &str,
    ) -> Option<(Arc<crate::scene3d::SceneModel>, LoaderMount)> {
        self.read_scene_model(source, |scene, mount| (scene, mount))
    }

    fn read_scene_model<T>(
        &self,
        source: &str,
        project: impl FnOnce(std::sync::Arc<crate::scene3d::SceneModel>, LoaderMount) -> T,
    ) -> Option<T> {
        if source.is_empty() || self.status.get(|| "loading") != "ready" {
            return None;
        }
        let (component, mount) = {
            let current = self.current.try_borrow().ok()?;
            let selection = current
                .as_ref()
                .filter(|selection| selection.source == source)?;
            let Content::Ready(component, mount) = &selection.content else {
                return None;
            };
            (component.clone(), mount.clone())
        };
        let scene = component.try_borrow().ok()?.ui.exported_scene3d()?;
        Some(project(scene, mount))
    }

    pub fn item<T: 'static>(&self) -> Option<LoaderItem<T>> {
        let current = self.current.borrow();
        let Content::Ready(component, _) = &current.as_ref()?.content else {
            return None;
        };
        let item = component
            .try_borrow()
            .ok()?
            .item
            .downcast_ref::<WeakComponent<T>>()?
            .clone();
        let mount: Rc<dyn Any> = component.clone();
        Some(LoaderItem::with_mount(Rc::downgrade(&mount), item))
    }

    pub fn status(&self, source: &str) -> String {
        if source.is_empty() {
            return "null".into();
        }
        let status = self.status.get(|| "loading");
        if self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|selection| selection.source == source)
        {
            status.into()
        } else {
            "loading".into()
        }
    }

    pub fn progress(&self, source: &str) -> f64 {
        match self.status(source).as_str() {
            "ready" => 1.0,
            "loading"
                if self
                    .current
                    .borrow()
                    .as_ref()
                    .is_some_and(|current| current.source == source) =>
            {
                self.progress.get(|| 0.0)
            }
            _ => 0.0,
        }
    }

    fn prepare(&self, source: &str, record_progress: bool) -> PreparedSource {
        if source.is_empty() {
            self.current.take();
            self.status.set_if_changed("null");
            return PreparedSource::Idle;
        }
        let mut current = self.current.borrow_mut();
        if !current
            .as_ref()
            .is_some_and(|selection| selection.source == source)
        {
            self.status.set_if_changed("loading");
            self.progress.set_if_changed(0.0);
            *current = Some(Selection {
                source: source.into(),
                content: match PREPARE.get() {
                    Some(prepare) => match start_request(source, record_progress, *prepare) {
                        Ok(request) => Content::Loading(request),
                        Err(error) => Content::Failed(error),
                    },
                    None => {
                        Content::Failed("external Loader requires the XRack interpreter".into())
                    }
                },
            });
        }
        let Some(selection) = current.as_mut() else {
            return PreparedSource::Idle;
        };
        if let Content::Loading(request) = &mut selection.content
            && request.gate.get(|| false)
        {
            if let Some(progress) = &request.progress {
                self.progress
                    .set_if_changed(f64::from(progress.load(Ordering::Relaxed)) / 10_000.0);
            }
            match request.build.try_recv() {
                Ok(Ok(factory)) => {
                    selection.content = Content::Building(Box::new(ExternalBuild::new(factory)))
                }
                Ok(Err(error)) => selection.content = Content::Failed(error),
                Err(mpsc::TryRecvError::Empty) => request.gate = Rc::default(),
                Err(mpsc::TryRecvError::Disconnected) => {
                    selection.content =
                        Content::Failed("external Loader preparation did not complete".into());
                }
            }
        }
        match &selection.content {
            Content::Loading(request) => {
                PreparedSource::Waiting(LoaderFrame::pending(&request.gate))
            }
            Content::Building(build) => match build.advance() {
                Ok(BuildAdvance::Waiting(frame)) => PreparedSource::Waiting(frame),
                Ok(BuildAdvance::Finished(component)) => {
                    let mount = LoaderMount::default();
                    selection.content = Content::Ready(component.clone(), mount.clone());
                    self.ready(component, mount)
                }
                Err(error) => {
                    self.status.set_if_changed("error");
                    selection.content = Content::Failed(error.clone());
                    PreparedSource::Failed(error)
                }
            },
            Content::Ready(component, mount) => self.ready(component.clone(), mount.clone()),
            Content::Failed(error) => {
                self.status.set_if_changed("error");
                PreparedSource::Failed(error.clone())
            }
        }
    }

    pub fn render(&self, source: &str) -> Node {
        match self.prepare(source, false) {
            PreparedSource::Idle => Node::hidden(),
            PreparedSource::Waiting(frame) => {
                let mut node = Node::hidden();
                node.set_loader_frame(frame);
                node
            }
            PreparedSource::Ready(component, mount) => {
                let mut node = component.borrow().ui.render();
                node.set_loader_mount(mount);
                node.set_external_component(ExternalComponent(Rc::downgrade(&component)));
                self.status.set_if_changed("ready");
                loader_candidate_scene(vec![node])
            }
            PreparedSource::Failed(error) => {
                let mut node = Node::hidden();
                node.write_input("load-error", error);
                node
            }
        }
    }

    pub fn prepare_scene(&self, source: &str) -> SceneLoaderRegistration {
        match self.prepare(source, true) {
            PreparedSource::Waiting(frame) => SceneLoaderRegistration::waiting(frame),
            PreparedSource::Ready(component, mount) => {
                if self.status.cached_value() != Some("ready")
                    && component.borrow().ui.exported_scene3d().is_none()
                {
                    if let Some(current) = self.current.borrow_mut().as_mut()
                        && current.source == source
                    {
                        current.content = Content::Failed(
                            "Loader3D requires a public scenemodel3d scene property".into(),
                        );
                    }
                    self.status.set_if_changed("error");
                    return SceneLoaderRegistration::default();
                }
                self.status.set_if_changed("ready");
                SceneLoaderRegistration::mounted(mount)
            }
            PreparedSource::Idle | PreparedSource::Failed(_) => SceneLoaderRegistration::default(),
        }
    }
}

/// Route input only while the external slot still owns the component.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct ExternalComponent(pub(crate) Weak<RefCell<LoadedExternal>>);

impl PartialEq for ExternalComponent {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl ExternalComponent {
    pub(crate) fn with_mut<T>(&self, visit: impl FnOnce(&mut dyn Component) -> T) -> Option<T> {
        let component = self.0.upgrade()?;
        let mut component = component.try_borrow_mut().ok()?;
        Some(visit(component.ui.as_mut()))
    }
}

fn start_request(source: &str, record_progress: bool, prepare: Prepare) -> Result<Request, String> {
    let (send, build) = mpsc::channel();
    let source = source.to_owned();
    let progress = record_progress.then(Arc::<AtomicU32>::default);
    let worker_progress = progress.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    std::thread::Builder::new()
        .name("xrack-external-loader".into())
        .spawn(move || {
            let result = read_source(&source, worker_progress.as_deref()).and_then(|source| {
                if worker_cancelled.load(Ordering::Relaxed) {
                    return Err("external Loader request was cancelled".into());
                }
                prepare(source, &worker_cancelled)
            });
            let _ = send.send(result);
        })
        .map_err(|error| error.to_string())?;
    Ok(Request {
        build,
        gate: Rc::default(),
        progress,
        cancelled,
    })
}

const SOURCE_LIMIT: usize = 4 * 1024 * 1024;

fn read_source(source: &str, progress: Option<&AtomicU32>) -> Result<ExternalSource, String> {
    let (location, component) = source
        .rsplit_once('#')
        .map_or((source, None), |(path, name)| (path, Some(name.to_owned())));
    let (path, text) = if location.starts_with("https://") || location.starts_with("http://") {
        (None, read_http_source(location, progress)?)
    } else {
        let path = if let Some(uri) = location.strip_prefix("file://") {
            let uri = uri.strip_prefix("localhost").unwrap_or(uri);
            if !uri.starts_with('/') {
                return Err("file URL must use a local absolute path".into());
            }
            let decoded = decode_path(uri)?;
            #[cfg(windows)]
            let decoded = decoded.strip_prefix('/').unwrap_or(&decoded).to_owned();
            PathBuf::from(decoded)
        } else if location.contains("://") {
            return Err("external Loader supports file, HTTP and HTTPS URLs".into());
        } else {
            PathBuf::from(location)
        };
        let file =
            std::fs::File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let total = file.metadata().ok().map(|metadata| metadata.len());
        let mut file = file.take((SOURCE_LIMIT + 1) as u64);
        let text = if let Some((progress, total)) = progress.zip(total.filter(|&total| total > 0)) {
            let mut text = Vec::new();
            let mut buffer = [0; 16_384];
            loop {
                let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
                if read == 0 {
                    break;
                }
                text.extend_from_slice(&buffer[..read]);
                let count = text.len() as u64;
                progress.store(
                    (count * 10_000 / total).min(9_999) as u32,
                    Ordering::Relaxed,
                );
            }
            text
        } else {
            let mut text = Vec::new();
            file.read_to_end(&mut text)
                .map_err(|error| error.to_string())?;
            text
        };
        (Some(path), text)
    };
    if text.len() > SOURCE_LIMIT {
        return Err("external Loader source exceeds 4 MiB".into());
    }
    let text = String::from_utf8(text).map_err(|error| error.to_string())?;
    Ok(ExternalSource {
        location: location.into(),
        path,
        component,
        text,
    })
}

fn read_http_source(location: &str, progress: Option<&AtomicU32>) -> Result<Vec<u8>, String> {
    let mut command = Command::new("curl");
    command.args([
        "--disable",
        "--globoff",
        "--fail",
        "--show-error",
        "--location",
        "--max-redirs",
        "4",
        "--connect-timeout",
        "5",
        "--max-time",
        "15",
        "--max-filesize",
        "4194304",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--url",
        location,
    ]);
    if let Some(progress) = progress {
        command
            .arg("--progress-bar")
            .env("LC_ALL", "C")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| format!("could not run curl: {error}"))?;
        let Some(output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("missing curl response".into());
        };
        let Some(meter) = child.stderr.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("missing curl progress stream".into());
        };
        std::thread::scope(|scope| {
            let error = scope.spawn(move || monitor_curl(meter, progress));
            let mut response = Vec::new();
            let read = output
                .take((SOURCE_LIMIT + 1) as u64)
                .read_to_end(&mut response);
            let status = child.wait().map_err(|error| error.to_string())?;
            let error = error.join().ok().transpose()?.unwrap_or_default();
            read.map_err(|error| error.to_string())?;
            if !status.success() {
                return Err(format!("external Loader download failed: {error}"));
            }
            Ok(response)
        })
    } else {
        let output = command
            .arg("--silent")
            .output()
            .map_err(|error| format!("could not run curl: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "external Loader download failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(output.stdout)
    }
}

fn monitor_curl(meter: impl Read, progress: &AtomicU32) -> Result<String, String> {
    let mut message = String::new();
    for chunk in BufReader::new(meter).split(b'\r') {
        let chunk = chunk.map_err(|error| error.to_string())?;
        for line in String::from_utf8_lossy(&chunk).lines().map(str::trim) {
            if line.starts_with("curl:") {
                message = line.to_owned();
            } else if let Some(percent) = line
                .strip_suffix('%')
                .and_then(|line| line.split_ascii_whitespace().last())
                .and_then(|number| number.parse::<f64>().ok())
                .filter(|number| (0.0..=100.0).contains(number))
            {
                progress.fetch_max(((percent * 100.0) as u32).min(9_999), Ordering::Relaxed);
            }
        }
    }
    Ok(message)
}

fn decode_path(path: &str) -> Result<String, String> {
    let mut bytes = path.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hex = |byte: Option<u8>| {
                byte.and_then(|byte| (byte as char).to_digit(16))
                    .ok_or_else(|| "invalid percent-encoding in file URL".to_owned())
            };
            decoded.push((hex(bytes.next())? * 16 + hex(bytes.next())?) as u8);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ComponentLifetime, LoaderBuild, finish_loader_frame};
    use std::{cell::Cell, io::Write, thread, time::Duration};

    struct State {
        lifetime: ComponentLifetime,
        steps: Cell<usize>,
    }

    struct ComponentProbe(Rc<State>);

    impl Component for ComponentProbe {
        fn render(&self) -> Node {
            assert_eq!(self.0.steps.get(), 24);
            Node::hidden()
        }

        fn dispatch(&mut self, _element_id: &str, _event: &str) -> bool {
            false
        }
    }

    fn prepare_probe(
        source: ExternalSource,
        cancelled: &AtomicBool,
    ) -> Result<ExternalFactory, String> {
        assert_eq!(source.text, "external candidate");
        assert!(!cancelled.load(Ordering::Relaxed));
        let worker = thread::current().id();
        Ok(Box::new(move || {
            assert_ne!(thread::current().id(), worker);
            let build = LoaderBuild::current().expect("UI construction has a frame budget");
            let state = Rc::new(State {
                lifetime: ComponentLifetime::default(),
                steps: Cell::new(0),
            });
            for _ in 0..24 {
                let state = state.clone();
                build.enqueue(move || {
                    state.steps.set(state.steps.get() + 1);
                    Ok(())
                });
            }
            let item = WeakComponent::new(&state, &state.lifetime, ComponentProbe);
            Ok(LoadedExternal::new(ComponentProbe(state), item))
        }))
    }

    #[test]
    fn external_preparation_runs_on_worker_and_ui_construction_yields() {
        struct TemporarySource(PathBuf);
        impl Drop for TemporarySource {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let id = crate::component::dynamic_children::new_component_handle();
        let path =
            std::env::temp_dir().join(format!("xrack-external-{}-{id}.xr", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        let source = TemporarySource(path);
        file.write_all(b"external candidate").unwrap();
        drop(file);

        let request = start_request(&source.0.to_string_lossy(), true, prepare_probe).unwrap();
        let factory = request
            .build
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let cancelled = request.cancelled.clone();
        drop(request);
        assert!(cancelled.load(Ordering::Relaxed));

        let build = ExternalBuild::new(factory);
        let mut waits = 0;
        loop {
            match build.advance().unwrap() {
                BuildAdvance::Waiting(frame) => {
                    let mut node = Node::hidden();
                    node.set_loader_frame(frame);
                    assert!(finish_loader_frame(&node));
                    waits += 1;
                    assert!(waits <= 26);
                }
                BuildAdvance::Finished(component) => {
                    component.borrow().ui.render();
                    break;
                }
            }
        }
        assert!(waits >= 4, "{waits} frames before publication");
    }

    #[test]
    fn external_component_observes_the_parent_appearance_after_mount() {
        use crate::{ColorScheme, SystemAppearance, SystemAppearanceContext};

        struct AppearanceProbe(SystemAppearanceBinding);

        impl Component for AppearanceProbe {
            crate::component_capabilities!(WindowController);

            fn render(&self) -> Node {
                let mut node = Node::hidden();
                node.write_input("appearance", self.0.color_scheme());
                node
            }

            fn dispatch(&mut self, _id: &str, _event: &str) -> bool {
                false
            }
        }
        impl crate::capabilities::WindowController for AppearanceProbe {
            fn set_system_appearance_context(&self, context: SystemAppearanceContext) {
                self.0.set_context(context);
            }
        }

        let binding = SystemAppearanceBinding::default();
        let context = SystemAppearanceContext::default();
        binding.set_context(context.clone());
        let loader = ExternalLoader::default();
        loader.inherit_system_appearance(&binding);
        let component = Rc::new(RefCell::new(LoadedExternal {
            ui: Box::new(AppearanceProbe(SystemAppearanceBinding::default())),
            item: Box::new(()),
        }));
        loader.current.replace(Some(Selection {
            source: "example.xr".into(),
            content: Content::Ready(component.clone(), LoaderMount::default()),
        }));
        loader.render("example.xr");

        let read = || match component.borrow().ui.render().properties.get("appearance") {
            Some(crate::PropertyRef::ColorScheme(value)) => *value,
            _ => panic!("missing appearance"),
        };
        context.update(SystemAppearance {
            color_scheme: ColorScheme::Dark,
            ..SystemAppearance::default()
        });
        assert_eq!(read(), ColorScheme::Dark);
        context.update(SystemAppearance {
            color_scheme: ColorScheme::Light,
            ..SystemAppearance::default()
        });
        assert_eq!(read(), ColorScheme::Light);
    }
}
