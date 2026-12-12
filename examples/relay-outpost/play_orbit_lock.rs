fn main() -> Result<(), String> {
    let mut ui = orbit_lock_ui::OrbitLock::new();
    if let Some(path) = checkpoint_storage::command_line_path("play_orbit_lock", "--save-file")? {
        let output = path.clone();
        ui.on_store_save(
            move |tokens| match checkpoint_storage::write(&output, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", output.display());
                    false
                }
            },
        );
        ui.on_read_save(move || match checkpoint_storage::read(&path) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                Vec::new()
            }
        });
    }
    xrack_platform_winit::run(ui)
}
