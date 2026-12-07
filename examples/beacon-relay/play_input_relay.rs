fn main() -> Result<(), String> {
    let mut relay = input_relay_ui::InputRelay::new();
    if let Some(path) = checkpoint_storage::command_line_path("play_input_relay", "--profile-file")?
    {
        match checkpoint_storage::read(&path) {
            Ok(tokens) if tokens.is_empty() => {}
            Ok(tokens) => {
                if relay.invoke_load_input_profile(tokens) {
                    println!("Loaded gamepad profile from {}", path.display());
                } else {
                    eprintln!("{}: invalid gamepad profile", path.display());
                }
            }
            Err(error) => eprintln!("{}: {error}", path.display()),
        }
        relay.on_store_input_profile(move |tokens| {
            match checkpoint_storage::write(&path, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", path.display());
                    false
                }
            }
        });
    }
    xrack_platform_winit::run(relay)
}
