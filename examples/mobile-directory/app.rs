use directory_ui::DirectoryConsumer;
use std::{cell::RefCell, fs, io::Write, path::Path, rc::Rc};
#[cfg(target_os = "ios")]
use xrack_platform_winit::IosDirectory as Directory;
#[cfg(target_os = "android")]
use xrack_platform_winit::{AndroidApp, AndroidDirectory as Directory};
use xrack_platform_winit::{Desktop, spawn_local};

const REPORT: &[u8] = b"Saved report in authorized directory";

#[derive(Clone)]
struct Platform {
    #[cfg(target_os = "android")]
    app: AndroidApp,
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let platform = Platform { app: app.clone() };
    if let Err(error) =
        xrack_platform_winit::run_android(app, move |desktop| setup(desktop, platform.clone()))
    {
        eprintln!("XRack Directory Notebook failed: {error}");
    }
}

#[cfg(target_os = "ios")]
xrack_platform_winit::mobile_main!(setup_ios);

#[cfg(target_os = "ios")]
fn setup_ios(desktop: &Desktop) -> Result<(), String> {
    setup(desktop, Platform {})
}

#[derive(Clone, Copy)]
enum Operation {
    Choose(bool),
    Restore,
    ReadNote(usize),
    SaveReport,
    ReadReport,
    Forget,
}

fn setup(desktop: &Desktop, platform: Platform) -> Result<(), String> {
    let bookmark = desktop
        .application_data_dir()?
        .join("directory-notebook.bookmark");
    let mut view = DirectoryConsumer::new();
    view.set_remembered(bookmark.is_file());
    let weak = view.as_weak();
    let state: Rc<RefCell<Option<Directory>>> = Rc::default();
    let window = desktop.open(view)?;
    let mut view = weak.upgrade().ok_or("The directory window was released")?;
    let run = Rc::new(move |operation: Operation| {
        let Some(mut view) = weak.upgrade() else {
            return;
        };
        if view.get_busy() {
            return;
        }
        view.set_busy(true);
        let (weak, window, bookmark, platform, state) = (
            weak.clone(),
            window.clone(),
            bookmark.clone(),
            platform.clone(),
            state.clone(),
        );
        if let Err(error) = spawn_local(async move {
            let result = async {
                let selected = match operation {
                    Operation::Choose(true) => window.select_writable_directory().await?,
                    Operation::Choose(false) => window.select_directory().await?,
                    _ => None,
                };
                if matches!(operation, Operation::Choose(_)) && selected.is_none() {
                    return Ok((None, "Folder selection canceled".into()));
                }
                let open = state.borrow().clone();
                let (send, receive) = tokio::sync::oneshot::channel();
                let worker_bookmark = bookmark.clone();
                std::thread::Builder::new()
                    .name("xrack-directory-notebook".into())
                    .spawn(move || {
                        let _ = send.send(perform(
                            operation,
                            selected,
                            open,
                            &worker_bookmark,
                            &platform,
                        ));
                    })
                    .map_err(|error| error.to_string())?;
                receive.await.map_err(|_| "The folder operation stopped.")?
            }
            .await;
            if let Some(mut view) = weak.upgrade() {
                let message = match result {
                    Ok((Some(directory), message)) => {
                        *state.borrow_mut() = Some(directory);
                        message
                    }
                    Ok((None, message)) => message,
                    Err(error) => error,
                };
                if !bookmark.is_file() {
                    state.borrow_mut().take();
                }
                view.set_opened(state.borrow().is_some());
                view.set_remembered(bookmark.is_file());
                view.set_status(message);
                view.set_busy(false);
            }
        }) {
            view.set_status(error.to_string());
            view.set_busy(false);
        }
    });

    let choose_read = run.clone();
    view.on_choose_folder(move || choose_read(Operation::Choose(false)));
    let choose_write = run.clone();
    view.on_choose_writable_folder(move || choose_write(Operation::Choose(true)));
    let restore = run.clone();
    view.on_restore_folder(move || restore(Operation::Restore));
    let read = run.clone();
    view.on_read_note(move || read(Operation::ReadNote(4096)));
    let read_limited = run.clone();
    view.on_read_limited(move || read_limited(Operation::ReadNote(1)));
    let save = run.clone();
    view.on_save_report(move || save(Operation::SaveReport));
    let read = run.clone();
    view.on_read_report(move || read(Operation::ReadReport));
    view.on_forget_folder(move || run(Operation::Forget));
    Ok(())
}

fn perform(
    operation: Operation,
    selected: Option<Directory>,
    open: Option<Directory>,
    bookmark: &Path,
    platform: &Platform,
) -> Result<(Option<Directory>, String), String> {
    let message = match operation {
        Operation::Choose(_) => {
            let directory = selected.ok_or("No folder selected")?;
            platform.remember(&directory, bookmark)?;
            return Ok((Some(directory), "Folder remembered".into()));
        }
        Operation::Restore => {
            return Ok((Some(platform.restore(bookmark)?), "Folder restored".into()));
        }
        Operation::Forget => {
            #[cfg(target_os = "android")]
            platform.forget(bookmark)?;
            fs::remove_file(bookmark).map_err(|error| error.to_string())?;
            #[cfg(target_os = "android")]
            {
                "Folder access released".into()
            }
            #[cfg(target_os = "ios")]
            {
                "Folder forgotten".into()
            }
        }
        Operation::ReadNote(limit) => read(
            &open.ok_or("No folder opened")?,
            "notes",
            "field-note.txt",
            limit,
        )?,
        Operation::ReadReport => read(
            &open.ok_or("No folder opened")?,
            "exports",
            "report.txt",
            4096,
        )?,
        Operation::SaveReport => {
            save(&open.ok_or("No folder opened")?)?;
            "Report saved".into()
        }
    };
    Ok((None, message))
}

impl Platform {
    fn remember(&self, directory: &Directory, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .ok_or("The bookmark has no parent directory")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let mut stored =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        stored
            .write_all(&[u8::from(directory.is_writable())])
            .map_err(|error| error.to_string())?;
        #[cfg(target_os = "android")]
        let previous = fs::read(path).ok();
        #[cfg(target_os = "android")]
        let bytes = if directory.is_writable() {
            directory.persist_write_access()?
        } else {
            directory.persist_read_access()?
        }
        .into_bytes();
        #[cfg(target_os = "ios")]
        let bytes = directory
            .bookmark_data()
            .map_err(|error| error.to_string())?;
        stored
            .write_all(&bytes)
            .map_err(|error| error.to_string())?;
        stored
            .persist(path)
            .map_err(|error| error.error.to_string())?;
        #[cfg(target_os = "android")]
        if let Some(previous) = previous.as_deref().and_then(|stored| stored.get(1..))
            && previous != bytes
            && let Ok(uri) = std::str::from_utf8(previous)
            && let Err(error) = Directory::release_persisted_uri(&self.app, uri)
        {
            eprintln!("The previous folder grant could not be released: {error}");
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn forget(&self, path: &Path) -> Result<(), String> {
        let stored = fs::read(path).map_err(|error| error.to_string())?;
        let uri = stored.get(1..).ok_or("The saved bookmark is empty")?;
        let uri = std::str::from_utf8(uri).map_err(|error| error.to_string())?;
        Directory::release_persisted_uri(&self.app, uri)
    }

    fn restore(&self, path: &Path) -> Result<Directory, String> {
        let stored = fs::read(path).map_err(|error| error.to_string())?;
        let (&mode, bookmark) = stored.split_first().ok_or("The saved bookmark is empty")?;
        #[cfg(target_os = "android")]
        {
            let uri = std::str::from_utf8(bookmark).map_err(|error| error.to_string())?;
            if mode == 1 {
                Directory::from_persisted_writable_uri(&self.app, uri)
            } else {
                Directory::from_persisted_uri(&self.app, uri)
            }
        }
        #[cfg(target_os = "ios")]
        {
            if mode == 1 {
                Directory::from_writable_bookmark(bookmark)
            } else {
                Directory::from_bookmark(bookmark)
            }
            .map_err(|error| error.to_string())
        }
    }
}

#[cfg(target_os = "android")]
fn read(directory: &Directory, child: &str, file: &str, limit: usize) -> Result<String, String> {
    let child = directory
        .entries()?
        .into_iter()
        .find(|item| item.name() == child)
        .and_then(|item| item.directory())
        .ok_or("The document folder is missing")?;
    child
        .entries()?
        .into_iter()
        .find(|item| item.name() == file)
        .ok_or("The document is missing")?
        .read_to_string(limit)
        .map_err(|error| {
            if error == "The document exceeds the requested byte limit." {
                "The file exceeds the requested byte limit.".into()
            } else {
                error
            }
        })
}

#[cfg(target_os = "ios")]
fn read(directory: &Directory, child: &str, file: &str, limit: usize) -> Result<String, String> {
    use std::io::Read;
    directory
        .with_read_access(Path::new(child).join(file), |path| {
            let mut contents = String::new();
            fs::File::open(path)?
                .take(limit as u64 + 1)
                .read_to_string(&mut contents)?;
            if contents.len() > limit {
                return Err(std::io::Error::other(
                    "The file exceeds the requested byte limit.",
                ));
            }
            Ok(contents)
        })
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "android")]
fn save(directory: &Directory) -> Result<(), String> {
    let existing = directory
        .entries()?
        .into_iter()
        .find(|item| item.name() == "exports");
    let exports = match existing {
        Some(item) => item
            .directory()
            .ok_or("The report destination has the name of an existing file")?,
        None => directory.create_directory("exports")?,
    };
    exports.create_file("report.txt", "text/plain", REPORT)
}

#[cfg(target_os = "ios")]
fn save(directory: &Directory) -> Result<(), String> {
    use std::io::ErrorKind;
    match directory.create_directory("exports") {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    directory
        .create_file("exports/report.txt", REPORT)
        .map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                "An item with that name already exists.".into()
            } else {
                error.to_string()
            }
        })
}
