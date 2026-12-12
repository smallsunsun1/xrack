use print_ui::PrintSample;
use xrack_platform_winit::{Desktop, spawn_local};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let cache = desktop.application_cache_dir()?;
    let pdf = cache.join("xrack-print-sample.pdf");
    std::fs::write(&pdf, include_bytes!("../pdf_viewer/sample.pdf"))
        .map_err(|error| error.to_string())?;

    let page = PrintSample::new();
    let weak = page.as_weak();
    let window = desktop.open(page)?;
    let mut page = weak.upgrade().ok_or("The print sample window closed.")?;
    page.on_print(move || {
        let Some(mut page) = weak.upgrade() else {
            return;
        };
        page.set_printing(true);
        let weak = weak.clone();
        let window = window.clone();
        let pdf = pdf.clone();
        if let Err(error) = spawn_local(async move {
            let result = window.print_pdf(pdf, "XRack Print Sample").await;
            let Some(mut page) = weak.upgrade() else {
                return;
            };
            let status = match result {
                Ok(true) => "Print accepted".into(),
                Ok(false) => "Print canceled".into(),
                Err(error) => error,
            };
            page.set_status(status);
            page.set_printing(false);
        }) {
            page.set_status(error.to_string());
            page.set_printing(false);
        }
    });
    Ok(())
}
