use barcode_ui::BarcodeReaderDemo;
use std::{path::PathBuf, rc::Rc};
use xrack_platform_winit::{DecodedBarcode, Desktop, DesktopWindow, spawn_local};

#[derive(Clone, Copy)]
enum Source {
    Live,
    Camera,
    Gallery,
    Sample,
    Blank,
    SaveSample,
}

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let cache = desktop.application_cache_dir()?;
    let sample = cache.join("xrack-barcodes.png");
    let blank = cache.join("xrack-blank.png");
    std::fs::write(&sample, include_bytes!("assets/codes.png"))
        .map_err(|error| error.to_string())?;
    std::fs::write(&blank, include_bytes!("assets/blank.png"))
        .map_err(|error| error.to_string())?;
    let ui = BarcodeReaderDemo::new();
    let weak = ui.as_weak();
    let window = desktop.open(ui)?;
    let mut ui = weak.upgrade().ok_or("The barcode view was released.")?;
    let desktop = desktop.clone();
    let scan = Rc::new(move |source| {
        let Some(mut ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        let weak = weak.clone();
        let desktop = desktop.clone();
        let window = window.clone();
        let sample = sample.clone();
        let blank = blank.clone();
        let task = spawn_local(async move {
            let result = read(source, &desktop, &window, sample, blank).await;
            if let Some(mut ui) = weak.upgrade() {
                ui.set_busy(false);
                match result {
                    Ok(Some(codes)) => {
                        let status = if codes.is_empty() {
                            "No barcodes found"
                        } else {
                            "Barcodes decoded"
                        };
                        ui.set_status(status.into());
                        let description = codes
                            .iter()
                            .map(|code| format!("{}: {}", code.format.as_str(), code.text))
                            .collect::<Vec<_>>()
                            .join(" | ");
                        ui.set_contents(description);
                    }
                    Ok(None) => {
                        let status = if matches!(source, Source::SaveSample) {
                            "Sample saved"
                        } else {
                            "Selection canceled"
                        };
                        ui.set_status(status.into());
                    }
                    Err(error) => ui.set_status(error),
                }
            }
        });
        if let Err(error) = task {
            ui.set_busy(false);
            ui.set_status(error.to_string());
        }
    });
    let live = scan.clone();
    ui.on_scan_live(move || live(Source::Live));
    let camera = scan.clone();
    ui.on_take_photo(move || camera(Source::Camera));
    let gallery = scan.clone();
    ui.on_choose_photo(move || gallery(Source::Gallery));
    let sample = scan.clone();
    ui.on_scan_sample(move || sample(Source::Sample));
    let blank = scan.clone();
    ui.on_scan_blank(move || blank(Source::Blank));
    ui.on_save_sample(move || scan(Source::SaveSample));
    Ok(())
}

async fn read(
    source: Source,
    desktop: &Desktop,
    window: &DesktopWindow,
    sample: PathBuf,
    blank: PathBuf,
) -> Result<Option<Vec<DecodedBarcode>>, String> {
    match source {
        Source::Live => window
            .scan_barcode()
            .await
            .map(|code| code.map(|code| vec![code])),
        Source::Sample => desktop.decode_image_barcodes(sample).await.map(Some),
        Source::Blank => desktop.decode_image_barcodes(blank).await.map(Some),
        Source::Camera => {
            let Some(photo) = window.capture_photo().await? else {
                return Ok(None);
            };
            desktop.decode_image_barcodes(photo.path()).await.map(Some)
        }
        Source::Gallery => {
            let Some(photos) = window.select_photos(1).await? else {
                return Ok(None);
            };
            let path = photos
                .paths()
                .first()
                .ok_or("The photo picker returned no file.")?;
            desktop.decode_image_barcodes(path).await.map(Some)
        }
        Source::SaveSample => window.save_photo_to_library(sample).await.map(|()| None),
    }
}
