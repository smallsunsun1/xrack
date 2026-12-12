use preview_ui::DocumentPreviewSample;
use xrack_platform_winit::{Desktop, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let cache = desktop.application_cache_dir()?;
    let pdf = cache.join("xrack-preview-sample.pdf");
    std::fs::write(&pdf, include_bytes!("../pdf_viewer/sample.pdf"))
        .map_err(|error| error.to_string())?;
    let note = cache.join("xrack-preview-note.txt");
    std::fs::write(&note, include_bytes!("sample.txt")).map_err(|error| error.to_string())?;

    let page = DocumentPreviewSample::new();
    let weak = page.as_weak();
    let window = desktop.open(page)?;
    let mut page = weak
        .upgrade()
        .ok_or("The document preview sample window closed.")?;
    page.on_preview(move |use_pdf| {
        let Some(mut page) = weak.upgrade() else {
            return;
        };
        page.set_previewing(true);
        let weak = weak.clone();
        let window = window.clone();
        let path = if use_pdf { pdf.clone() } else { note.clone() };
        if let Err(error) = spawn_local(async move {
            let result = window.preview_file(path).await;
            let Some(mut page) = weak.upgrade() else {
                return;
            };
            page.set_status(match result {
                Ok(true) => "Preview requested".into(),
                Ok(false) => "No compatible document viewer".into(),
                Err(error) => error,
            });
            page.set_previewing(false);
        }) {
            page.set_status(error.to_string());
            page.set_previewing(false);
        }
    });
    Ok(())
}
