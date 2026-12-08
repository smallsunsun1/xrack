use crossing_archive_ui::CrossingArchive;

fn main() -> Result<(), String> {
    let mut ui = CrossingArchive::new();
    if let Some(path) =
        checkpoint_storage::command_line_path("play_crossing_archive", "--save-file")?
    {
        let destination = path.clone();
        ui.on_store_save(
            move |tokens| match checkpoint_storage::write(&destination, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            },
        );
        let existing = path.is_file();
        ui.on_read_save(move || match checkpoint_storage::read(&path) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                vec![String::new()]
            }
        });
        if existing {
            ui.invoke_continue_game();
        }
    }
    xrack_platform_winit::run(ui)
}
