use marker_workshop_ui::MarkerWorkshop;
use std::path::Path;

fn stage_editor() -> MarkerWorkshop {
    let mut ui = MarkerWorkshop::new();
    ui.set_native_files(true);
    ui.on_read_stage_file(
        |path| match checkpoint_storage::read_text(Path::new(&path)) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("{path}: {error}");
                String::new()
            }
        },
    );
    ui.on_write_stage_file(|path, contents| {
        match checkpoint_storage::write_text(Path::new(&path), &contents) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("{path}: {error}");
                false
            }
        }
    });
    ui
}

fn main() -> Result<(), String> {
    let mut ui = stage_editor();
    if let Some(path) = checkpoint_storage::command_line_path("play_marker_workshop", "--stage")? {
        let text = checkpoint_storage::read_text(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !ui.invoke_load(text) {
            return Err(format!("{}: {}", path.display(), ui.get_status()));
        }
    } else {
        ui.invoke_setup();
    }
    xrack_platform_winit::run(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_edit_reopens_and_plays_in_a_fresh_window() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("relay-edited.xrstage");
        let file = path.to_str().ok_or("stage path must be UTF-8")?.to_owned();
        let mut author = stage_editor();
        author.invoke_setup();
        assert!(author.invoke_move_and_seal(18));
        assert!(author.invoke_save_stage_file(file.clone()));
        let saved = checkpoint_storage::read_text(&path)?;
        assert!(saved.contains("pickup cell-pack 4 2 battery"));

        let mut player = stage_editor();
        assert!(player.invoke_open_stage_file(file));
        assert_eq!(player.invoke_export_stage(), saved);
        assert!(player.invoke_wall_body(17) > 0);
        assert!(player.invoke_plan());
        for _ in 0..240 {
            player.invoke_advance();
            if player.get_collected() {
                break;
            }
        }
        assert!(player.get_collected());
        assert_eq!(player.get_actor_cell(), 18);
        Ok(())
    }
}
