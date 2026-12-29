//! Select one demonstration before creating a window. Linking the four
//! UI libraries directly shares one renderer and one native window host.
use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
enum Sample {
    /// Play Lantern Relay. N switches the light rig.
    Relay,
    /// Replay fixed inputs through the same game window.
    Watch,
    /// Align a glTF clip to either landing pad.
    Dock,
    /// Inspect marker crossings and transitions.
    Cues,
    /// Compare distance and time emission on a variable-speed track.
    Trails,
    /// Inspect layered materials with raster or ray lighting.
    Surface,
}

#[derive(Parser)]
#[command(about = "XRack rendering and animation samples")]
struct Options {
    #[arg(value_enum, default_value = "relay")]
    sample: Sample,
    /// Verify all installed packs without opening a window or a GPU device.
    #[arg(long)]
    verify_assets: bool,
    /// Use the moving shadow canvas in Lantern Relay.
    #[arg(long)]
    local_mask: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse();
    if options.verify_assets {
        animation_cues_ui::xrack_assets()?.verify()?;
        lantern_relay_ui::xrack_assets()?.verify()?;
        particle_trails_ui::xrack_assets()?.verify()?;
        println!("All three Render Lab packs verified");
        return Ok(());
    }

    // Open only the selected sample's resource index during normal startup.
    match options.sample {
        Sample::Relay | Sample::Watch => {
            lantern_relay_ui::xrack_assets()?;
            let mut game = lantern_relay_ui::LanternRelay::new();
            game.set_demo(matches!(options.sample, Sample::Watch));
            game.set_grid_shadows(!options.local_mask);
            game.set_moonlight(true);
            let _report = game.demo_finished().connect_once(|(success, steps)| {
                println!("Lantern Relay finished in {steps} simulation steps, success={success}");
            });
            xrack_platform_winit::run_game_window(game, Default::default(), Default::default())?;
        }
        Sample::Dock => {
            animation_cues_ui::xrack_assets()?;
            xrack_platform_winit::run(animation_cues_ui::MotionDock::new())?;
        }
        Sample::Cues => {
            animation_cues_ui::xrack_assets()?;
            xrack_platform_winit::run(animation_cues_ui::AnimationCueDemo::new())?;
        }
        Sample::Trails => {
            particle_trails_ui::xrack_assets()?;
            let mut app = particle_trails_ui::ParticleBirthTrackDemo::new();
            app.set_uneven(true);
            app.set_by_distance(true);
            app.set_time(2.);
            xrack_platform_winit::run(app)?;
        }
        Sample::Surface => {
            let mut app = material_layers_ui::SurfaceLab::new();
            app.set_traced(
                std::env::var("XRACK_RT_MODE").as_deref() == Ok("path")
                    && !matches!(
                        std::env::var("XRACK_RAY_TRACING").as_deref(),
                        Ok("off" | "0")
                    ),
            );
            xrack_platform_winit::run(app)?;
        }
    }
    Ok(())
}
