//! A full campaign using the shipping game and effects targets.
mod assets;
mod auto;
mod game;
mod harbor;
mod host;
mod inspection;
mod paint;
mod rehearsal;
#[cfg(all(test, feature = "render-test"))]
mod render;
#[cfg(all(test, not(feature = "render-test")))]
mod tests;
use art::Result;
use clap::Parser;
use game::Mode;
use harbor::Harbor;
use host::{Host, mount};
use std::path::PathBuf;
use tidelight_ui::{FxLine, Tidelight};
use xrack::{
    effects::{self, art as view},
    game::{art2d as art, vfx as fx},
};
#[derive(Parser)]
struct Options {
    /// Play an external .xrstage. A bare --stage opens the bridge rehearsal.
    #[arg(long,num_args=0..=1,default_missing_value="bridge.xrstage")]
    stage: Option<PathBuf>,
    /// Reuse a verified contact and water recording made by Atelier.
    #[arg(long, requires = "stage")]
    take: Option<PathBuf>,
    #[arg(long,default_value="desktop",value_parser=["desktop","mobile-compute","mobile-cpu"])]
    tier: String,
    /// UI language. The standalone launchers choose Simplified Chinese.
    #[arg(long, default_value = "en-US")]
    locale: String,
    /// Play all crossings using normal game commands without opening a window.
    #[arg(long)]
    check: bool,
    /// Record the requested point in the actual window as a PNG.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    /// Start at a particular crossing.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=3))]
    chapter: u32,
    /// Send guided inputs before taking a snapshot or handing over control.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=2400))]
    ticks: u32,
    /// Bypass the title.
    #[arg(long)]
    play: bool,
    /// Start with guided motion and allow a player to take over.
    #[arg(long)]
    demo: bool,
    #[arg(long)]
    jade: bool,
    #[arg(long)]
    indirect: bool,
    #[arg(long)]
    diagnostic: bool,
    #[arg(long)]
    quiet: bool,
}
fn control(game: &mut Harbor, n: u32) -> Result<()> {
    for _ in 0..n {
        if game.run.mode != Mode::Active {
            break;
        }
        let keys = auto::controls(&game.run, game.level());
        game.step(keys)?;
    }
    Ok(())
}
fn complete(game: &mut Harbor) -> Result<()> {
    game.enter(0, false)?;
    for stage in 0..3 {
        if stage == 1 {
            game.command("outfit")?;
        }
        control(game, 2400)?;
        let g = &game.run;
        let end = if stage == 2 { Mode::Won } else { Mode::Clear };
        if g.mode != end || g.level != stage || !g.charged(game.level()) {
            return Err(format!(
                "Chapter {} stalled at {:?}, position {:?}, {} embers",
                stage + 1,
                g.mode,
                g.player.at,
                g.gold
            ));
        }
        game.draw()?;
        if stage != 2 {
            game.command("accept")?;
        }
    }
    Ok(())
}
fn snapshot(host: Host, path: &std::path::Path) -> Result<()> {
    use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
    if !path.extension().is_some_and(|s| s == "png") {
        return Err("Choose a .png snapshot".into());
    }
    let driver =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let mut renderer =
        pollster::block_on(Renderer::new(driver, None)).map_err(|e| e.to_string())?;
    let mut view = PreviewScene::new(Box::new(host.ui));
    let frame = view
        .snapshot_at_scale(&mut renderer, 1)
        .map_err(|e| e.to_string())?;
    let mut png = vec![];
    frame.write_png(&mut png).map_err(|e| e.to_string())?;
    std::fs::write(path, png).map_err(|e| e.to_string())
}
fn run(opts: Options) -> Result<()> {
    if let Some(input) = &opts.stage {
        return rehearsal::run(input, &opts);
    }
    let mut game = Harbor::open(
        &assets::Source::locate()?,
        fx::DeviceTier::parse(&opts.tier)?,
    )?;
    game.gi = opts.indirect;
    game.quiet = opts.quiet || opts.snapshot.is_some();
    game.run.jade = opts.jade;
    if opts.diagnostic {
        game.command("stats")?;
    }
    if opts.check {
        complete(&mut game)?;
        let g = &game.run;
        println!(
            "Won {} crossings in {} ticks. {} embers, {} compass seals, {} enemies, {} breaks, {} graph inputs, {} splashes.",
            g.level + 1,
            g.total,
            g.gold + g.previous,
            g.sigils.count_ones(),
            g.defeats,
            g.broken,
            game.inputs,
            game.splash_count
        );
        println!(
            "FX profile {}   budget {} slots, {} lights, {} listeners, density {:.2}",
            game.tier.label(),
            game.policy.slots,
            game.policy.lights,
            game.policy.listeners,
            game.policy.density
        );
        if opts.snapshot.is_none() {
            return Ok(());
        }
    } else if opts.play || opts.demo || opts.ticks != 0 || opts.chapter != 1 {
        game.enter((opts.chapter - 1) as usize, false)?;
        control(&mut game, opts.ticks)?;
        game.guided = opts.demo;
    }
    let host = mount(game, &opts.locale, opts.snapshot.is_none())?;
    if let Some(path) = opts.snapshot {
        return snapshot(host, &path);
    }
    xrack_platform_winit::run(host.ui).map_err(|e| e.to_string())
}
fn main() -> std::process::ExitCode {
    match run(Options::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
