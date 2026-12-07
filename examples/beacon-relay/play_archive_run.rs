use archive_run_ui::ArchiveRun;
use std::path::PathBuf;

mod checkpoint_storage;

fn save_path() -> Result<Option<PathBuf>, String> {
    let mut arguments = std::env::args_os().skip(1);
    let Some(flag) = arguments.next() else {
        return Ok(None);
    };
    if flag == "--save-file"
        && let Some(path) = arguments.next().filter(|path| !path.is_empty())
        && arguments.next().is_none()
    {
        let path = PathBuf::from(path);
        return Ok(Some(match std::env::var_os("BUILD_WORKING_DIRECTORY") {
            Some(directory) if path.is_relative() => PathBuf::from(directory).join(path),
            _ => path,
        }));
    }
    Err("usage: play_archive_run [--save-file PATH]".into())
}

fn main() -> Result<(), String> {
    let mut ui = ArchiveRun::new();
    if let Some(path) = save_path()? {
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
