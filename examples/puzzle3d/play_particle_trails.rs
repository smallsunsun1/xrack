fn main() -> Result<(), String> {
    let assets = particle_trails_ui::xrack_assets().map_err(|error| error.to_string())?;
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--verify-assets")
    {
        assets.verify().map_err(|error| error.to_string())?;
        println!("Particle Trails assets verified");
        return Ok(());
    }
    match std::env::args_os()
        .skip(1)
        .find(|arg| {
            matches!(
                arg.to_str(),
                Some("--birth-track" | "--impacts" | "--mapping" | "--follow" | "--follow-surface")
            )
        })
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--follow-surface") => {
            xrack_platform_winit::run(particle_trails_ui::ParticleSurfaceFollowDemo::new())
        }
        Some("--birth-track") => {
            let mut app = particle_trails_ui::ParticleBirthTrackDemo::new();
            if std::env::args_os().any(|arg| arg == "--distance") {
                app.set_uneven(true);
                app.set_by_distance(true);
                app.set_time(2.);
            }
            xrack_platform_winit::run(app)
        }
        Some("--impacts") => {
            xrack_platform_winit::run(particle_trails_ui::ParticleImpactDemo::new())
        }
        Some("--mapping") => xrack_platform_winit::run(particle_trails_ui::TrailMappingDemo::new()),
        Some("--follow") => {
            xrack_platform_winit::run(particle_trails_ui::ParticleFollowDemo::new())
        }
        _ => xrack_platform_winit::run(particle_trails_ui::ParticleTrailsDemo::new()),
    }
}
