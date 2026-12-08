use camera_ui::CameraDemo;
use std::{cell::RefCell, rc::Rc};
use xrack_platform_winit::{CapturedPhoto, Desktop, DesktopWindow, PhotoSelection, spawn_local};

xrack_platform_winit::mobile_main!(setup);

#[derive(Clone, Copy)]
enum Source {
    Camera,
    Picker,
}

enum Photos {
    Captured(CapturedPhoto),
    Selected(PhotoSelection),
}

enum Destination {
    Files,
    Library,
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = CameraDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The camera window was released.")?;
    let current = Rc::new(RefCell::new(None::<Rc<Photos>>));

    let capture_window = window.clone();
    let capture_ui = weak.clone();
    let capture_slot = current.clone();
    let acquire = Rc::new(move |source| {
        let Some(mut ui) = capture_ui.upgrade() else {
            return;
        };
        ui.set_busy(true);
        ui.set_status(match source {
            Source::Camera => "Opening camera".into(),
            Source::Picker => "Opening photo picker".into(),
        });
        let (window, weak, slot) = (
            capture_window.clone(),
            capture_ui.clone(),
            capture_slot.clone(),
        );
        if let Err(error) = spawn_local(async move {
            let result = match source {
                Source::Camera => window
                    .capture_photo()
                    .await
                    .map(|photo| photo.map(Photos::Captured)),
                Source::Picker => window
                    .select_photos(3)
                    .await
                    .map(|selection| selection.map(Photos::Selected)),
            };
            let Some(mut ui) = weak.upgrade() else { return };
            let status = match result {
                Ok(Some(photo)) => {
                    let status = match &photo {
                        Photos::Captured(_) => "Photo captured".into(),
                        Photos::Selected(selection) if selection.paths().len() == 1 => {
                            "1 photo selected".into()
                        }
                        Photos::Selected(selection) => {
                            format!("{} photos selected", selection.paths().len())
                        }
                    };
                    *slot.borrow_mut() = Some(Rc::new(photo));
                    ui.set_has_photo(true);
                    status
                }
                Ok(None) => match source {
                    Source::Camera => "Capture canceled".into(),
                    Source::Picker => "Photo selection canceled".into(),
                },
                Err(error) => error,
            };
            ui.set_status(status);
            ui.set_busy(false);
        }) {
            ui.set_status(error.to_string());
            ui.set_busy(false);
        }
    });
    let take = acquire.clone();
    ui.on_take_photo(move || take(Source::Camera));
    ui.on_choose_photos(move || acquire(Source::Picker));

    let save = Rc::new(move |destination| {
        let (Some(mut ui), Some(photo)) = (weak.upgrade(), current.borrow().clone()) else {
            return;
        };
        ui.set_busy(true);
        let (window, weak) = (window.clone(), weak.clone());
        if let Err(error) = spawn_local(async move {
            let paths = match &*photo {
                Photos::Captured(capture) => vec![capture.path().to_owned()],
                Photos::Selected(selection) => selection.paths().to_vec(),
            };
            let status = match destination {
                Destination::Files => save_to_files(&window, paths).await,
                Destination::Library => save_to_library(&window, &paths).await,
            };
            drop(photo);
            let Some(mut ui) = weak.upgrade() else { return };
            ui.set_status(status);
            ui.set_busy(false);
        }) {
            ui.set_status(error.to_string());
            ui.set_busy(false);
        }
    });
    let files = save.clone();
    ui.on_save_photo(move || files(Destination::Files));
    ui.on_save_to_photos(move || save(Destination::Library));
    Ok(())
}

async fn save_to_files(window: &DesktopWindow, paths: Vec<std::path::PathBuf>) -> String {
    let multiple = paths.len() > 1;
    let result = match paths.as_slice() {
        [path] => window.export_file(path).await,
        _ => window.export_files(paths).await,
    };
    match result {
        Ok(true) if multiple => "Photos saved".into(),
        Ok(true) => "Photo saved".into(),
        Ok(false) => "Save canceled".into(),
        Err(error) => error,
    }
}

async fn save_to_library(window: &DesktopWindow, paths: &[std::path::PathBuf]) -> String {
    for (saved, path) in paths.iter().enumerate() {
        if let Err(error) = window.save_photo_to_library(path).await {
            return if saved == 0 {
                error
            } else {
                format!("Saved {saved} of {} photos to Photos. {error}", paths.len())
            };
        }
    }
    if paths.len() == 1 {
        "Photo saved to Photos".into()
    } else {
        format!("{} photos saved to Photos", paths.len())
    }
}
