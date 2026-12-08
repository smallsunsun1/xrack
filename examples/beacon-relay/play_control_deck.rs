use control_deck_ui::ControlDeck;

fn main() -> Result<(), String> {
    let mut ui = ControlDeck::new();
    if let Some(path) =
        checkpoint_storage::command_line_path("play_control_deck", "--profile-file")?
    {
        let destination = path.clone();
        ui.on_store_profile(
            move |tokens| match checkpoint_storage::write(&destination, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            },
        );
        let existing = path.is_file();
        ui.on_read_profile(move || match checkpoint_storage::read(&path) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                Vec::new()
            }
        });
        if existing {
            ui.invoke_load_profile();
        }
    }
    xrack_platform_winit::run(ui)
}
