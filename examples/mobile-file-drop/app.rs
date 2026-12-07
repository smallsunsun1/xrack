use file_drop_ui::FileDropConsumer;
use std::{cell::RefCell, fs::File, io::Read, path::Path, rc::Rc};
use xrack_platform_winit::{ApplicationState, Desktop};

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    let mut ui = FileDropConsumer::new();
    let weak = ui.as_weak();
    let imported = Rc::new(RefCell::new(Vec::<String>::new()));
    let resume = ui.as_weak();
    let last = imported.clone();
    desktop.on_application_state_changed(move |state| {
        if state == ApplicationState::Active
            && !last.borrow().is_empty()
            && let Some(mut ui) = resume.upgrade()
        {
            show_preview(&mut ui, &last.borrow());
        }
    })?;
    ui.on_imported(move |paths| {
        if let Some(mut ui) = weak.upgrade() {
            show_preview(&mut ui, &paths);
            imported.replace(paths);
        }
    });
    desktop.open(ui)?;
    Ok(())
}

fn show_preview(ui: &mut FileDropConsumer, paths: &[String]) {
    ui.set_contents(
        preview(paths).unwrap_or_else(|error| format!("Could not preview files: {error}")),
    );
}

fn preview(paths: &[String]) -> std::io::Result<String> {
    let mut notes = Vec::new();
    for path in paths {
        let path = Path::new(path);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Document");
        let mut text = Vec::new();
        File::open(path)?.take(128).read_to_end(&mut text)?;
        notes.push(format!("{name}: {}", String::from_utf8_lossy(&text).trim()));
    }
    Ok(notes.join(" | "))
}
