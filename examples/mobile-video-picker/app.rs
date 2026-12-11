use library_video_ui::LibraryVideo;
use std::{cell::RefCell, rc::Rc};
use xrack_platform_winit::{Desktop, VideoSelection, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let view = LibraryVideo::new();
    let weak = view.as_weak();
    let window = desktop.open(view)?;
    let mut view = weak.upgrade().ok_or("The video view was released.")?;
    let retained = Rc::new(RefCell::new(None::<VideoSelection>));
    view.on_choose_video(move || {
        let Some(mut view) = weak.upgrade() else {
            return;
        };
        if view.get_picking() {
            return;
        }
        view.set_picking(true);
        view.set_selection_status("Choosing a video".into());
        let weak = weak.clone();
        let window = window.clone();
        let retained = retained.clone();
        if let Err(error) = spawn_local(async move {
            let result = window.select_videos(1).await;
            let Some(mut view) = weak.upgrade() else {
                return;
            };
            view.set_picking(false);
            match result {
                Ok(Some(selection)) => {
                    let path = selection.paths().first().and_then(|path| path.to_str());
                    if let Some(path) = path {
                        view.set_video_source(path.to_owned());
                        retained.replace(Some(selection));
                        view.set_selection_status("Video selected".into());
                    } else {
                        view.set_selection_status(
                            "The picker returned no playable file path.".into(),
                        );
                    }
                }
                Ok(None) => view.set_selection_status("Selection canceled".into()),
                Err(error) => view.set_selection_status(error),
            }
        }) {
            view.set_picking(false);
            view.set_selection_status(error.to_string());
        }
    });
    Ok(())
}
