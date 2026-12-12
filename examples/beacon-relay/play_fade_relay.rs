use fade_relay_ui::FadeRelay;

fn main() -> Result<(), String> {
    let mut scene = FadeRelay::new();
    if let Some(path) = checkpoint_storage::command_line_path("play_fade_relay", "--save-file")? {
        let destination = path.clone();
        scene.on_store_save(
            move |tokens| match checkpoint_storage::write(&destination, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            },
        );
        let load_at_start = path.is_file();
        scene.on_read_save(move || match checkpoint_storage::read(&path) {
            Ok(tokens) => tokens,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                Vec::new()
            }
        });
        if load_at_start {
            scene.invoke_restore_checkpoint();
        }
    }
    xrack_platform_winit::run(scene)
}
