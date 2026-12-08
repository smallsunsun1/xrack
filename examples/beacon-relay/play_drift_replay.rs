use drift_replay_ui::DriftReplay;

fn main() -> Result<(), String> {
    let mut ui = DriftReplay::new();
    if let Some(path) = checkpoint_storage::command_line_path("play_drift_replay", "--replay-file")?
    {
        let destination = path.clone();
        ui.on_store_file(
            move |tokens| match checkpoint_storage::write(&destination, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            },
        );
        let existing = path.is_file();
        ui.on_read_file(move || match checkpoint_storage::read(&path) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                Vec::new()
            }
        });
        if existing {
            ui.invoke_load_file();
        }
    }
    xrack_platform_winit::run(ui)
}
