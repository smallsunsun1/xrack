use consumer_aot::DocumentConsumer;
use std::fs;
use xrack_platform_winit::{Desktop, OpenedDocuments};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let ui = DocumentConsumer::new();
    let weak = ui.as_weak();
    desktop.on_open_documents(4096, move |result| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        match result.and_then(read_documents) {
            Ok(contents) => {
                ui.set_document_status("Documents received".into());
                ui.set_contents(contents);
                ui.set_deliveries(ui.get_deliveries() + 1);
            }
            Err(error) => ui.set_document_status(format!("Could not open documents: {error}")),
        }
    })?;
    desktop.open(ui)?;
    Ok(())
}

fn read_documents(batch: OpenedDocuments) -> Result<String, String> {
    // This example accepts short UTF-8 notes. The native worker has already
    // copied the entire batch under the 4 KiB limit.
    let mut contents = batch
        .paths()
        .iter()
        .map(|path| fs::read_to_string(path).map(|text| text.trim().to_owned()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    if let Some(text) = batch.shared_text() {
        contents.insert(0, text.to_owned());
    }
    Ok(contents.join(" | "))
}
