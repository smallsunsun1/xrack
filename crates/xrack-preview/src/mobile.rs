//! Typed development host for the device. Only the workstation invokes xrackc.
//! The transport is the app's private cache, with one writer and an atomic request.
use std::{
    cell::OnceCell,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use xrack_interpreter::load_mlir_file;
pub use xrack_interpreter::{
    __xr_forward_component_methods, LiveComponent, LiveUi, ReloadableInstance,
};

thread_local! {
    static ROOT: OnceCell<PathBuf> = const { OnceCell::new() };
}

pub fn initialize(cache: PathBuf) -> Result<(), String> {
    ROOT.with(|root| {
        root.set(cache.join("xrack-live"))
            .map_err(|_| "A mobile live host is already installed on this thread".into())
    })
}

fn generation(root: &Path, file: &str) -> Option<String> {
    let value = fs::read_to_string(root.join(file)).ok()?;
    (value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit())).then_some(value)
}

fn load(root: &Path, id: &str) -> Result<xrack_interpreter::Program, String> {
    load_mlir_file(root.join(id).join("ui.mlir")).map_err(|error| error.to_string())
}

fn publish(root: &Path, name: &str, contents: &str) -> std::io::Result<()> {
    let temp = root.join(format!(".{name}.tmp"));
    fs::write(&temp, contents)?;
    fs::rename(temp, root.join(name))
}

// A bundle owns its assets. Retain one prior generation for frames finishing
// a transition, and reclaim older generations on the worker. Only retire
// tokens observed by this session, never a directory being transferred.
fn discard(root: &Path, id: &str) {
    let directory = root.join(id);
    if directory.join("ui.mlir").is_file() && generation(root, "current").as_deref() != Some(id) {
        let _ = fs::remove_dir_all(directory);
    }
}

// Called by the generated Rust facade. All component mutation, including
// validation of the candidate scene, happens inside the window's event loop.
pub fn open_live<T: LiveUi>(_source: &str, name: &str) -> Result<LiveComponent<T>, String> {
    let root = ROOT
        .with(|root| root.get().cloned())
        .ok_or("Mobile live host was not initialized")?;
    let id = generation(&root, "current").ok_or("Start this development app with --live")?;
    let program = load(&root, &id)?;
    let component = ReloadableInstance::for_live::<T>(
        program.create(name).map_err(|error| error.to_string())?,
    )?;
    let weak = component.as_weak();
    let session = Arc::new(());
    let alive = Arc::downgrade(&session);
    thread::Builder::new()
        .name("xrack-device-live".into())
        .spawn(move || {
            let mut previous = id.clone();
            let mut active = id;
            let mut retired: Option<String> = None;
            let interval = Duration::from_millis(120);
            loop {
                thread::sleep(interval);
                // The last handle can be dropped while this thread sleeps.
                // Do not post an old generation into a replacement UI loop.
                if alive.strong_count() == 0 {
                    break;
                }
                let Some(request) = generation(&root, "request").filter(|id| id != &previous)
                else {
                    continue;
                };
                // A rejected generation is removed after validation. On the
                // next launch its request marker can still be present.
                if fs::read_to_string(root.join("response"))
                    .ok()
                    .is_some_and(|reply| reply.lines().next() == Some(request.as_str()))
                {
                    previous = request;
                    continue;
                }
                let next = request.clone();
                let directory = root.clone();
                let (completed, result) = mpsc::sync_channel(1);
                if weak
                    .upgrade_in_event_loop(move |ui| {
                        let applied = load(&directory, &next).and_then(|program| {
                            ui.reload_if_current(&program, || {
                                generation(&directory, "request").as_ref() == Some(&next)
                            })
                            .map_err(|error| error.to_string())
                        });
                        let _ = completed.send(applied);
                    })
                    .is_err()
                {
                    // The application may still be installing its event loop.
                    continue;
                }
                let Ok(applied) = result.recv() else { break };
                if alive.strong_count() == 0 {
                    break;
                }
                let status = match applied {
                    Ok(false) => {
                        discard(&root, &request);
                        continue;
                    }
                    Ok(true) => match publish(&root, "current", &request) {
                        Ok(()) => {
                            let prior = std::mem::replace(&mut active, request.clone());
                            if let Some(expired) = retired.replace(prior) {
                                discard(&root, &expired);
                            }
                            "ok".to_owned()
                        }
                        Err(error) => {
                            format!("UI changed but could not persist generation: {error}")
                        }
                    },
                    Err(error) => {
                        discard(&root, &request);
                        error
                    }
                };
                if let Err(error) = publish(&root, "response", &format!("{request}\n{status}")) {
                    eprintln!("XRack live acknowledgement: {error}");
                }
                previous = request;
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(LiveComponent::with_session(component, session))
}
