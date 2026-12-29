fn main() -> Result<(), String> {
    let pack = lantern_relay_ui::xrack_assets().map_err(|e| e.to_string())?;
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--verify-assets")
    {
        pack.verify().map_err(|e| e.to_string())?;
        println!("Lantern Relay assets verified");
        return Ok(());
    }
    let mut app = lantern_relay_ui::LanternRelay::new();
    app.set_demo(std::env::args_os().skip(1).any(|arg| arg == "--demo"));
    app.set_moonlight(std::env::args_os().skip(1).any(|arg| arg == "--moonlight"));
    app.set_grid_shadows(!std::env::args_os().skip(1).any(|arg| arg == "--local-mask"));
    let _report = app.demo_finished().connect_once(|(success, steps)| {
        println!("Lantern Relay finished in {steps} simulation steps, success={success}");
    });
    xrack_platform_winit::run_game_window(app, Default::default(), Default::default())
}
