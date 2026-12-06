use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};
use touch_ui::TouchDemo;
#[cfg(target_os = "ios")]
use xrack_platform_winit::IosDirectory as Directory;
#[cfg(target_os = "android")]
use xrack_platform_winit::{AndroidApp, AndroidDirectory as Directory};
use xrack_platform_winit::{Desktop, DesktopWindow, spawn_local};

pub fn register(
    app: &mut TouchDemo,
    desktop: &Desktop,
    window: DesktopWindow,
    #[cfg(target_os = "android")] android_app: AndroidApp,
) {
    let folder = desktop
        .application_data_dir()
        .map(|path| path.join("Pocket Tasks/notes-folder.bookmark"));
    app.set_saved_folder_available(folder.as_deref().is_ok_and(Path::is_file));
    let access = FolderAccess {
        #[cfg(target_os = "android")]
        android_app,
    };
    let weak = app.as_weak();
    let import = Rc::new(move |selection| {
        let Some(mut app) = weak.upgrade() else {
            return;
        };
        let original = app.get_notes();
        let weak = weak.clone();
        let window = window.clone();
        let folder = folder.clone();
        let access = access.clone();
        app.set_transfer_status(String::new());
        app.set_transfer_pending(true);
        if spawn_local(async move {
            let result = import_folder(&window, selection, access, folder.clone()).await;
            if let Some(mut app) = weak.upgrade() {
                let status = match result {
                    Ok(Some(_)) if app.get_notes_locked() || app.get_notes() != original => {
                        "Current notes kept".into()
                    }
                    Ok(Some(import)) => {
                        app.set_notes(import.notes);
                        if let Some(error) = import.bookmark_error {
                            format!(
                                "{} imported. Could not remember folder: {error}",
                                import.count
                            )
                        } else {
                            format!("{} imported from folder", import.count)
                        }
                    }
                    Ok(None) => "Folder import canceled".into(),
                    Err(error) => error,
                };
                app.set_saved_folder_available(folder.as_deref().is_ok_and(Path::is_file));
                app.set_transfer_pending(false);
                app.set_transfer_status(status);
            }
        })
        .is_err()
        {
            app.set_transfer_pending(false);
            app.set_transfer_status("The UI event loop is unavailable.".into());
        }
    });
    let choose = import.clone();
    app.on_import_folder(move || choose(FolderSource::Picker));
    app.on_reload_folder(move || import(FolderSource::Bookmark));
}

enum FolderSource {
    Picker,
    Bookmark,
}

struct FolderImport {
    notes: String,
    count: usize,
    bookmark_error: Option<String>,
}

#[derive(Clone)]
struct FolderAccess {
    #[cfg(target_os = "android")]
    android_app: AndroidApp,
}

async fn import_folder(
    window: &DesktopWindow,
    source: FolderSource,
    access: FolderAccess,
    folder: Result<PathBuf, String>,
) -> Result<Option<FolderImport>, String> {
    let selection = match source {
        FolderSource::Picker => {
            let Some(directory) = window.select_directory().await? else {
                return Ok(None);
            };
            Some(directory)
        }
        FolderSource::Bookmark => None,
    };
    let (send, receive) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("pocket-tasks-import".into())
        .spawn(move || {
            let read = || -> Result<FolderImport, String> {
                let remember = selection.is_some();
                let directory = match selection {
                    Some(directory) => directory,
                    None => access
                        .restore(folder.as_deref().map_err(|error| error.clone())?)
                        .map_err(|error| format!("Choose the folder again. {error}"))?,
                };
                let (notes, count) = read_folder(&directory)?;
                let bookmark_error = if remember {
                    folder
                        .as_deref()
                        .map_err(|error| error.clone())
                        .and_then(|path| access.remember(&directory, path))
                        .err()
                } else {
                    None
                };
                Ok(FolderImport {
                    notes,
                    count,
                    bookmark_error,
                })
            };
            let _ = send.send(read());
        })
        .map_err(|error| error.to_string())?;
    receive
        .await
        .map_err(|_| "The folder import stopped.")?
        .map(Some)
}

impl FolderAccess {
    #[cfg(target_os = "ios")]
    fn restore(&self, path: &Path) -> Result<Directory, String> {
        let data = fs::read(path).map_err(|error| error.to_string())?;
        Directory::from_bookmark(&data).map_err(|error| error.to_string())
    }

    #[cfg(target_os = "android")]
    fn restore(&self, path: &Path) -> Result<Directory, String> {
        let key = fs::read_to_string(path).map_err(|error| error.to_string())?;
        Directory::from_persisted_uri(&self.android_app, &key)
    }

    #[cfg(target_os = "ios")]
    fn remember(&self, directory: &Directory, path: &Path) -> Result<(), String> {
        let data = directory
            .bookmark_data()
            .map_err(|error| error.to_string())?;
        crate::write_private_file(path, &data).map_err(|error| error.to_string())
    }

    #[cfg(target_os = "android")]
    fn remember(&self, directory: &Directory, path: &Path) -> Result<(), String> {
        let previous = fs::read_to_string(path).ok();
        let key = directory.persist_read_access()?;
        if previous.as_deref() == Some(key.as_str()) {
            return Ok(());
        }
        if let Err(error) = crate::write_private_file(path, key.as_bytes()) {
            let _ = directory.release_persisted_read_access();
            return Err(error.to_string());
        }
        if let Some(previous) = previous
            && let Ok(old) = Directory::from_persisted_uri(&self.android_app, &previous)
            && let Err(error) = old.release_persisted_read_access()
        {
            eprintln!("Pocket Tasks could not release the previous folder: {error}");
        }
        Ok(())
    }
}

fn is_note(name: &Path) -> bool {
    name.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("txt") || extension.eq_ignore_ascii_case("md")
        })
}

#[cfg(target_os = "android")]
fn read_folder(directory: &Directory) -> Result<(String, usize), String> {
    let mut files = directory.entries()?;
    files.retain(|file| !file.is_directory() && is_note(Path::new(file.name())));
    files.sort_by(|first, second| first.name().cmp(second.name()));
    if files.is_empty() {
        return Err("No text notes in this folder".into());
    }
    let mut notes = String::new();
    for (index, file) in files.iter().enumerate() {
        let separator = if index == 0 { "" } else { "\n\n" };
        let remaining = (64 * 1024_usize)
            .checked_sub(notes.len() + separator.len())
            .ok_or("Notes exceed 64 KiB")?;
        let content = file.read_to_string(remaining)?;
        notes.push_str(separator);
        notes.push_str(&content);
    }
    Ok((notes, files.len()))
}

#[cfg(target_os = "ios")]
fn read_folder(directory: &Directory) -> Result<(String, usize), String> {
    let paths = directory
        .with_read_access("", |root| {
            let mut paths = Vec::new();
            for entry in fs::read_dir(root)? {
                let entry = entry?;
                let name = PathBuf::from(entry.file_name());
                if is_note(&name) && entry.file_type()?.is_file() {
                    paths.push(name);
                }
            }
            paths.sort();
            Ok(paths)
        })
        .map_err(|error| error.to_string())?;
    if paths.is_empty() {
        return Err("No text notes in this folder".into());
    }
    let mut notes = String::new();
    for (index, name) in paths.iter().enumerate() {
        directory
            .with_read_access(name, |path| crate::append_note(path, index, &mut notes))
            .map_err(|error| error.to_string())?;
    }
    Ok((notes, paths.len()))
}
