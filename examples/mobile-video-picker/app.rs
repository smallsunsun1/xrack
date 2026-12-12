use library_video_ui::LibraryVideo;
use std::{cell::RefCell, path::Path, rc::Rc};
use xrack_platform_winit::{CapturedVideo, Desktop, VideoSelection, spawn_local};

xrack_platform_winit::mobile_main!(setup);

enum LocalVideo {
    Selection(VideoSelection),
    Recording(CapturedVideo),
}

impl LocalVideo {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Selection(selection) => selection.paths().first().map(|path| path.as_path()),
            Self::Recording(recording) => Some(recording.path()),
        }
    }
}

fn setup(desktop: &Desktop) -> Result<(), String> {
    let view = LibraryVideo::new();
    let weak = view.as_weak();
    let window = desktop.open(view)?;
    let mut view = weak.upgrade().ok_or("The video view was released.")?;
    let retained = Rc::new(RefCell::new(None::<Rc<LocalVideo>>));
    let picker_view = weak.clone();
    let picker_window = window.clone();
    let selected = retained.clone();
    let acquire = move |recording: bool| {
        let Some(mut view) = picker_view.upgrade() else {
            return;
        };
        if view.get_picking() || view.get_saving() {
            return;
        }
        view.set_picking(true);
        view.set_selection_status(
            if recording {
                "Opening the camera"
            } else {
                "Choosing a video"
            }
            .into(),
        );
        let weak = picker_view.clone();
        let window = picker_window.clone();
        let retained = selected.clone();
        if let Err(error) = spawn_local(async move {
            let result = if recording {
                window
                    .record_video()
                    .await
                    .map(|video| video.map(LocalVideo::Recording))
            } else {
                window
                    .select_videos(1)
                    .await
                    .map(|video| video.map(LocalVideo::Selection))
            };
            let Some(mut view) = weak.upgrade() else {
                return;
            };
            view.set_picking(false);
            match result {
                Ok(Some(selection)) => {
                    let path = selection.path().and_then(Path::to_str);
                    if let Some(path) = path {
                        view.set_video_source(path.to_owned());
                        retained.replace(Some(Rc::new(selection)));
                        view.set_selection_status(
                            if recording {
                                "Video recorded"
                            } else {
                                "Video selected"
                            }
                            .into(),
                        );
                    } else {
                        view.set_selection_status("No playable file path was returned.".into());
                    }
                }
                Ok(None) => view.set_selection_status(
                    if recording {
                        "Recording canceled"
                    } else {
                        "Selection canceled"
                    }
                    .into(),
                ),
                Err(error) => view.set_selection_status(error),
            }
        }) {
            view.set_picking(false);
            view.set_selection_status(error.to_string());
        }
    };
    let select = acquire.clone();
    view.on_choose_video(move || select(false));
    view.on_record_video(move || acquire(true));
    view.on_save_video(move || {
        let Some(mut view) = weak.upgrade() else {
            return;
        };
        if view.get_picking() || view.get_saving() {
            return;
        }
        let Some(selection) = retained.borrow().clone() else {
            return;
        };
        let window = window.clone();
        let weak = weak.clone();
        view.set_saving(true);
        view.set_selection_status("Saving a copy".into());
        if let Err(error) = spawn_local(async move {
            let result = match selection.path() {
                Some(path) => window.save_video_to_library(path).await,
                None => Err("The selection has no video to save.".into()),
            };
            if let Some(mut view) = weak.upgrade() {
                view.set_saving(false);
                view.set_selection_status(match result {
                    Ok(()) => "Video saved to Photos".into(),
                    Err(error) => error,
                });
            }
        }) {
            view.set_saving(false);
            view.set_selection_status(error.to_string());
        }
    });
    Ok(())
}
