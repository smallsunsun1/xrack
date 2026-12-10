use file_drop_ui::FileDropConsumer;
use std::{cell::RefCell, rc::Rc};
use xrack_platform_winit::{Desktop, FileDrag, FileDragOptions, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let cache = desktop.application_cache_dir()?;
    let fixtures = tempfile::Builder::new()
        .prefix("drag-fixture-")
        .tempdir_in(cache)
        .map_err(|error| error.to_string())?;
    let paths = [("巡检.TXT", "first"), ("next.md", "second")]
        .into_iter()
        .map(|(name, contents)| {
            let path = fixtures.path().join(name);
            std::fs::write(&path, contents).map(|()| path)
        })
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;

    let mut ui = FileDropConsumer::new();
    let weak = ui.as_weak();
    let drag = Rc::new(RefCell::new(None::<(FileDrag, tempfile::TempDir)>));
    let retained = drag.clone();
    // Keep the registered region alive for the duration of the component.
    ui.on_imported(move |_| {
        let _ = &retained;
    });
    let window = desktop.open(ui)?;
    spawn_local(async move {
        let result = async {
            let source = window
                .attach_file_drag(FileDragOptions::new("file-drag-handle", paths))
                .await?;
            source.ready().await?;
            Ok::<_, String>(source)
        }
        .await;
        if let Some(mut ui) = weak.upgrade() {
            match result {
                Ok(source) => {
                    ui.set_drag_ready(true);
                    ui.set_show_drag_source(true);
                    drag.replace(Some((source, fixtures)));
                }
                Err(error) => ui.set_contents(error),
            }
        }
    })
    .map_err(|error| error.to_string())?;
    Ok(())
}
