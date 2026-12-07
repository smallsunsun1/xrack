use std::path::PathBuf;

mod checkpoint_storage;

fn profile_path() -> Result<Option<PathBuf>, String> {
    let mut arguments = std::env::args_os().skip(1);
    let Some(flag) = arguments.next() else {
        return Ok(None);
    };
    if flag == "--profile-file"
        && let Some(path) = arguments.next().filter(|path| !path.is_empty())
        && arguments.next().is_none()
    {
        let path = PathBuf::from(path);
        return Ok(Some(match std::env::var_os("BUILD_WORKING_DIRECTORY") {
            Some(directory) if path.is_relative() => PathBuf::from(directory).join(path),
            _ => path,
        }));
    }
    Err("usage: play_input_relay [--profile-file PATH]".into())
}

fn main() -> Result<(), String> {
    let mut relay = input_relay_ui::InputRelay::new();
    if let Some(path) = profile_path()? {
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
