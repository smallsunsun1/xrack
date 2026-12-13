use grid_defense_ui::GridDefense;

fn main() -> Result<(), String> {
    let mut app = GridDefense::new();
    let _restored;
    if let Some(path) = checkpoint_storage::command_line_path("play_grid_defense", "--save-file")? {
        let destination = path.clone();
        app.on_store_checkpoint(move |text| {
            match checkpoint_storage::write_text(&destination, &text) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            }
        });
        let existing = path.is_file();
        let restored_path = path.clone();
        _restored = app.checkpoint_restored().connect(move |tick| {
            println!("Restored {} at tick {tick}", restored_path.display());
        });
        app.on_read_checkpoint(move || match checkpoint_storage::read_text(&path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                String::new()
            }
        });
        if existing {
            app.invoke_continue_slot();
        }
    }
    xrack_platform_winit::run(app)
}
