fn main() -> Result<(), String> {
    let assets = animation_cues_ui::xrack_assets().map_err(|error| error.to_string())?;
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--verify-assets")
    {
        assets.verify().map_err(|error| error.to_string())?;
        println!("Animation Cues assets verified");
        return Ok(());
    }
    if std::env::args_os().skip(1).any(|arg| arg == "--dock") {
        return xrack_platform_winit::run(animation_cues_ui::MotionDock::new());
    }
    xrack_platform_winit::run(animation_cues_ui::AnimationCueDemo::new())
}
