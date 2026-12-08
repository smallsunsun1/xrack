fn main() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let save = checkpoint_storage::command_line_path("play_outpost_traverse", "--save-file")?;
    xrack_platform_winit::run(outpost_host::prepare(&executable, save)?)
}
