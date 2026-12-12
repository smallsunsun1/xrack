use switchback_sprint_ui::SwitchbackSprint;

fn main() -> Result<(), String> {
    let mut ui = SwitchbackSprint::new();
    if let Some(path) =
        checkpoint_storage::command_line_path("play_switchback_sprint", "--save-file")?
    {
        match checkpoint_storage::read(&path) {
            Ok(tokens) if !tokens.is_empty() => {
                if !ui.invoke_import_save(tokens) {
                    eprintln!(
                        "{}: the best ghost did not match this course",
                        path.display()
                    );
                }
            }
            Ok(_) => {}
            Err(error) => eprintln!("{}: {error}", path.display()),
        }
        ui.set_autosave_best(true);
        ui.on_store_best(
            move |tokens| match checkpoint_storage::write(&path, &tokens) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("{}: {error}", path.display());
                    false
                }
            },
        );
    }
    xrack_platform_winit::run(ui)
}
