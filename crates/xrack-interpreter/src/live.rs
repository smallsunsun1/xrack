//! Development-mode support shared by the Cargo and workspace build paths.

use crate::Program;
#[cfg(unix)]
use crate::live_attach as attach;
use serde::Deserialize;
#[cfg(any(unix, windows))]
use std::rc::Rc;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, Weak, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};
use xrack_runtime::WeakComponent;

#[doc(hidden)]
pub use crate::{__xr_forward_component_methods, LiveComponent, LiveUi, ReloadableInstance};

#[doc(hidden)]
#[derive(Deserialize)]
pub struct PreparedUi {
    pub mlir: String,
    pub inputs: BTreeSet<PathBuf>,
}

enum LiveIr {
    Text(String),
    Verified(xrack_mlir::PreparedModule),
}
type Generation = (LiveIr, BTreeSet<PathBuf>);

#[doc(hidden)]
pub type SavedSources = BTreeMap<PathBuf, Result<String, io::ErrorKind>>;

type Buffers = BTreeMap<PathBuf, String>;

#[derive(Clone, Default)]
pub(crate) struct EditorSources(Arc<EditorUpdates>);

#[derive(Default)]
struct EditorUpdates {
    state: Mutex<EditorState>,
    changed: Condvar,
}

#[derive(Default)]
struct EditorState {
    buffers: Arc<Buffers>,
    diagnostic: Option<String>,
    #[cfg(any(unix, windows))]
    source_versions: crate::live_inspect::SourceVersions,
}

impl EditorSources {
    fn lock(&self) -> std::sync::MutexGuard<'_, EditorState> {
        // The lock only protects replacements of snapshots and diagnostics.
        self.0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(unix)]
    pub(crate) fn replace(&self, buffers: Buffers) {
        let mut editor = self.lock();
        if *editor.buffers != buffers {
            editor.buffers = Arc::new(buffers);
            self.0.changed.notify_one();
        }
    }

    fn snapshot(&self) -> Arc<Buffers> {
        self.lock().buffers.clone()
    }

    fn wait(&self, seen: &Arc<Buffers>, interval: Duration) -> Arc<Buffers> {
        let state = self.lock();
        let (state, _) = self
            .0
            .changed
            .wait_timeout_while(state, interval, |state| Arc::ptr_eq(seen, &state.buffers))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.buffers.clone()
    }

    fn diagnostic(&self, diagnostic: Option<String>) {
        self.lock().diagnostic = diagnostic;
    }

    pub(crate) fn last_diagnostic(&self) -> Option<String> {
        self.lock().diagnostic.clone()
    }

    #[cfg(any(unix, windows))]
    pub(crate) fn source_versions(&self) -> crate::live_inspect::SourceVersions {
        self.lock().source_versions.clone()
    }

    #[cfg(any(unix, windows))]
    fn set_source_versions(&self, versions: crate::live_inspect::SourceVersions) {
        self.lock().source_versions = versions;
    }
}

impl<T: LiveUi> LiveComponent<T> {
    pub fn open_bundled(
        filename: &str,
        name: &str,
        compiler: &str,
        project: &str,
    ) -> Result<Self, String> {
        let compiler = PathBuf::from(compiler);
        Self::open_with(
            filename,
            name,
            Some(Path::new(project)),
            move |source, saved| compile_with_command(&compiler, source, saved),
        )
    }

    pub fn open_with(
        filename: &str,
        name: &str,
        project: Option<&Path>,
        compile: impl Fn(&Path, &SavedSources) -> Result<PreparedUi, String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::open_inner(filename, name, project, move |source, saved| {
            let prepared = compile(source, saved)?;
            Ok((LiveIr::Text(prepared.mlir), prepared.inputs))
        })
    }

    /// The in-process compiler can transfer verified IR without printing,
    /// reparsing and optimizing the entire document again on the UI thread.
    #[doc(hidden)]
    pub fn open_prepared(
        filename: &str,
        name: &str,
        project: Option<&Path>,
        mut compile: impl FnMut(
            &Path,
            &SavedSources,
        )
            -> Result<(xrack_mlir::PreparedModule, BTreeSet<PathBuf>), String>
        + Send
        + 'static,
    ) -> Result<Self, String> {
        Self::open_inner(filename, name, project, move |source, saved| {
            let (module, inputs) = compile(source, saved)?;
            Ok((LiveIr::Verified(module), inputs))
        })
    }

    fn open_inner(
        filename: &str,
        name: &str,
        project: Option<&Path>,
        mut compile: impl FnMut(&Path, &SavedSources) -> Result<Generation, String> + Send + 'static,
    ) -> Result<Self, String> {
        let source = env::var_os("XRACK_LIVE_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                env::var_os("BUILD_WORKSPACE_DIRECTORY")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join(filename)
            });
        let source = source
            .canonicalize()
            .map_err(|error| format!("{}: {error}", source.display()))?;
        let initial = BTreeMap::from([(source.clone(), read(&source))]);
        let (module, inputs) = compile(&source, &initial)?;
        let mut imports = xrack_resources::ImportCache::default();
        let (program, files) = load(&source, module, &mut imports)?;
        let instance = program.create(name).map_err(|error| error.to_string())?;
        let component = ReloadableInstance::for_live::<T>(instance)?;
        *component.imports() = imports;
        let weak = component.as_weak();
        let watch_lifetime = Arc::new(());
        let alive = Arc::downgrade(&watch_lifetime);
        let editor = EditorSources::default();
        let saved = watched(&source, inputs, initial);
        #[cfg(any(unix, windows))]
        editor.set_source_versions(crate::live_inspect::source_versions(&saved));
        #[cfg(unix)]
        let legacy = project.and_then(|project| {
            attach::Session::open(project, &source, name, weak.clone(), editor.clone())
                .inspect_err(|error| eprintln!("XRack inspection unavailable: {error}"))
                .ok()
        });
        #[cfg(not(unix))]
        let legacy = None::<()>;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let bridge = crate::live_bridge::open(name, &source, weak.clone(), editor.clone())
            .inspect_err(|error| eprintln!("XRack DevTools unavailable: {error}"))
            .ok()
            .flatten();
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        let bridge = None::<()>;
        #[cfg(any(unix, windows))]
        if legacy.is_some() || bridge.is_some() {
            let enabled = |name| env::var_os(name).is_some_and(|value| value == "1");
            let capture_values = enabled("XRACK_DEBUG_VALUES");
            component
                .current()
                .attach_trace(Rc::new(crate::live_trace::Trace::new(capture_values)));
            component.inspector().configure_observation(
                enabled("XRACK_RECORD_UI"),
                capture_values,
                enabled("XRACK_PROFILE_UI"),
                enabled("XRACK_CONTROL_UI"),
            );
        }
        #[cfg(not(unix))]
        let _ = project;
        eprintln!("XRack live reload watching {}", source.display());
        thread::Builder::new()
            .name("xrack-live-reload".into())
            .spawn(move || watch(source, saved, files, weak, alive, editor, compile))
            .map_err(|error| error.to_string())?;
        Ok(Self::with_session(
            component,
            (watch_lifetime, legacy, bridge),
        ))
    }
}

#[doc(hidden)]
pub fn source_text<'a>(source: &Path, saved: &'a SavedSources) -> Result<&'a str, String> {
    saved[source]
        .as_deref()
        .map_err(|error| format!("{}: {error}", source.display()))
}

#[doc(hidden)]
pub fn imported_sources(source: &Path, saved: &SavedSources) -> BTreeMap<PathBuf, String> {
    saved
        .iter()
        .filter(|(path, _)| path.as_path() != source)
        .filter_map(|(path, content)| Some((path.clone(), content.as_ref().ok()?.clone())))
        .collect()
}

fn compile_with_command(
    compiler: &Path,
    source: &Path,
    saved: &SavedSources,
) -> Result<PreparedUi, String> {
    let request = serde_json::to_vec(&serde_json::json!({
        "text": source_text(source, saved)?,
        "buffers": imported_sources(source, saved),
    }))
    .map_err(|error| error.to_string())?;
    let mut child = Command::new(compiler)
        .args(["--emit", "live-module"])
        .arg(source)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{}: {error}", compiler.display()))?;
    let sent = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("live compiler stdin is unavailable"))
        .and_then(|mut stdin| stdin.write_all(&request));
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    sent.map_err(|error| error.to_string())?;
    serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())
}

fn load(
    source: &Path,
    ir: LiveIr,
    cache: &mut xrack_resources::ImportCache,
) -> Result<(Program, BTreeSet<PathBuf>), String> {
    // Textual MLIR is not trusted to supply layout/cache hints. Recompute them
    // before loading so the interpreter and the runtime report use the same plan.
    let module = match ir {
        LiveIr::Text(mlir) => xrack_mlir::Module::parse(&mlir)?.optimize()?,
        LiveIr::Verified(module) => module.open()?,
    };
    let translations =
        xrack_resources::resolve_translations(&module, source, None, &BTreeMap::new())?;
    let resources = Program::resolve_inputs(&module, translations.catalog.as_ref(), || {
        xrack_resources::resolve_cached(&module, source, cache)
    })
    .map_err(|e| e.to_string())?;
    Program::load_resolved_resources(&module, source, translations.catalog, resources, None, None)
        .map_err(|e| e.to_string())
}

fn read(path: &Path) -> Result<String, io::ErrorKind> {
    fs::read_to_string(path).map_err(|error| error.kind())
}

fn watched(source: &Path, inputs: BTreeSet<PathBuf>, mut saved: SavedSources) -> SavedSources {
    inputs
        .into_iter()
        .filter(|path| path == source || path.extension().is_some_and(|ext| ext == "xr"))
        .map(|path| {
            let contents = saved.remove(&path).unwrap_or_else(|| read(&path));
            (path, contents)
        })
        .collect()
}

// Poll metadata on the watcher thread. Hash input bytes only when resolving
// the next generation, including dependencies such as glTF buffers and atlases.
type FileState = BTreeMap<PathBuf, Option<(SystemTime, u64)>>;
fn file_state(paths: impl IntoIterator<Item = PathBuf>) -> FileState {
    paths
        .into_iter()
        .map(|path| {
            let stamp = fs::metadata(&path)
                .ok()
                .and_then(|info| Some((info.modified().ok()?, info.len())));
            (path, stamp)
        })
        .collect()
}

fn watch(
    source: PathBuf,
    mut saved: SavedSources,
    files: BTreeSet<PathBuf>,
    ui: WeakComponent<ReloadableInstance>,
    alive: Weak<()>,
    editor: EditorSources,
    mut compile: impl FnMut(&Path, &SavedSources) -> Result<Generation, String>,
) {
    let interval = Duration::from_millis(60);
    let mut attempted = saved.clone();
    let mut watched_files = file_state(files);
    let mut source_state = FileState::new();
    let mut next_scan = Instant::now();
    let mut seen = editor.snapshot();
    while alive.strong_count() != 0 {
        let buffers = editor.wait(&seen, interval);
        let updated_files = file_state(watched_files.keys().cloned());
        let stamps = file_state(saved.keys().cloned());
        // Most polls see no change. Keep a periodic byte comparison for
        // tools that preserve both file length and modification time.
        if Arc::ptr_eq(&buffers, &seen)
            && stamps == source_state
            && updated_files == watched_files
            && Instant::now() < next_scan
        {
            continue;
        }
        next_scan = Instant::now() + Duration::from_secs(1);
        seen = buffers.clone();
        source_state = stamps;
        let disk: SavedSources = saved
            .keys()
            .map(|path| (path.clone(), read(path)))
            .collect();
        let effective = overlay(&disk, &buffers);
        if effective == attempted && watched_files == updated_files {
            continue;
        }
        let (module, inputs) = match compile(&source, &effective) {
            Ok(prepared) => prepared,
            Err(error) => {
                if Arc::ptr_eq(&buffers, &editor.snapshot()) {
                    eprintln!("XRack live reload skipped: {error}");
                    editor.diagnostic(Some(error));
                    attempted = effective;
                    watched_files = updated_files;
                }
                continue;
            }
        };
        if alive.strong_count() == 0 {
            return;
        }
        // A second save can overtake the compiler. Discard the obsolete
        // generation before handing it to the UI, just like an editor overlay.
        if !Arc::ptr_eq(&buffers, &editor.snapshot())
            || source_state != file_state(saved.keys().cloned())
        {
            continue;
        }
        let filename = source.clone();
        let next_saved = watched(&source, inputs, disk);
        #[cfg(any(unix, windows))]
        let versions = crate::live_inspect::source_versions(&effective);
        let editor_for_ui = editor.clone();
        let (done, received) = mpsc::channel();
        if ui
            .upgrade_in_event_loop(move |ui| {
                if !Arc::ptr_eq(&buffers, &editor_for_ui.snapshot()) {
                    let _ = done.send((false, None));
                    return;
                }
                let program = load(&filename, module, &mut ui.imports());
                let result = program.and_then(|(program, files)| {
                    ui.reload_if_current(&program, || {
                        Arc::ptr_eq(&buffers, &editor_for_ui.snapshot())
                    })
                    .map(|applied| (applied, files))
                    .map_err(|error| error.to_string())
                });
                match result {
                    Ok((false, _)) => {
                        let _ = done.send((false, None));
                        return;
                    }
                    Ok((true, files)) => {
                        #[cfg(any(unix, windows))]
                        editor_for_ui.set_source_versions(versions);
                        eprintln!("XRack live reload applied: {}", filename.display());
                        editor_for_ui.diagnostic(None);
                        let _ = done.send((true, Some(files)));
                    }
                    Err(error) => {
                        eprintln!("XRack live reload skipped: {error}");
                        editor_for_ui.diagnostic(Some(error));
                        let _ = done.send((true, None));
                    }
                }
            })
            .is_err()
        {
            // The application may still be starting its event loop.
            next_scan = Instant::now();
            continue;
        }
        loop {
            match received.recv_timeout(interval) {
                Ok((applied, files)) => {
                    if applied {
                        // Keep the exact inputs just rendered. Adding a newly
                        // imported file to the watch set can require one more pass.
                        attempted = effective;
                        saved = next_saved;
                        watched_files = match files {
                            Some(paths) => paths
                                .into_iter()
                                .map(|path| {
                                    // Retain the pre-load stamp to catch edits racing the import.
                                    let stamp =
                                        updated_files.get(&path).copied().unwrap_or_else(|| {
                                            fs::metadata(&path).ok().and_then(|info| {
                                                Some((info.modified().ok()?, info.len()))
                                            })
                                        });
                                    (path, stamp)
                                })
                                .collect(),
                            None => updated_files,
                        };
                    }
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) if alive.strong_count() != 0 => {}
                Err(_) => return,
            }
        }
    }
}

fn overlay(disk: &SavedSources, buffers: &Buffers) -> SavedSources {
    disk.iter()
        .map(|(path, value)| {
            let value = buffers
                .get(path)
                .map_or_else(|| value.clone(), |text| Ok(text.clone()));
            (path.clone(), value)
        })
        .collect()
}
