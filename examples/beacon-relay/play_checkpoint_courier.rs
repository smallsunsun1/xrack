use checkpoint_courier_ui::CheckpointCourier;
use std::path::PathBuf;

mod checkpoint_storage;

fn save_file() -> Result<Option<PathBuf>, String> {
    let mut args = std::env::args_os().skip(1);
    let Some(flag) = args.next() else {
        return Ok(None);
    };
    let filename = args.next();
    if flag == "--save-file" && args.next().is_none() {
        if let Some(filename) = filename.filter(|filename| !filename.is_empty()) {
            let path = PathBuf::from(filename);
            if path.is_relative()
                && let Some(directory) = std::env::var_os("BUILD_WORKING_DIRECTORY")
            {
                return Ok(Some(PathBuf::from(directory).join(path)));
            }
            return Ok(Some(path));
        }
    }
    Err("usage: play_checkpoint_courier [--save-file PATH]".into())
}

fn main() -> Result<(), String> {
    let mut ui = CheckpointCourier::new();
    if let Some(path) = save_file()? {
        let destination = path.clone();
        ui.on_store_save(
            move |state| match checkpoint_storage::write(&destination, &state) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", destination.display());
                    false
                }
            },
        );
        let load_at_start = path.is_file();
        ui.on_read_save(move || match checkpoint_storage::read(&path) {
            Ok(state) => state,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                Vec::new()
            }
        });
        if load_at_start {
            ui.invoke_continue_game();
        }
    }
    xrack_platform_winit::run(ui)
}
