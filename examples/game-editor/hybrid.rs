//! A code-authored project that stays editable in Studio.
use clap::Parser;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use studio::GameProfile;
use xrack_game::map::WorldMap;
use xrack_game_editor as studio;

#[derive(Parser)]
struct Options {
    #[arg(long)]
    project: PathBuf,
    /// Initialize a new folder. Existing projects are never replaced.
    #[arg(long)]
    create: bool,
    /// Run the same systems and linked actor without opening a window.
    #[arg(long)]
    check: Option<u32>,
    #[arg(long, conflicts_with = "check")]
    play: bool,
}

fn create(root: &Path, profile: &GameProfile) -> io::Result<()> {
    if root.try_exists()? {
        return Err(io::Error::other("Choose a new project directory"));
    }
    let parent = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = tempfile::tempdir_in(parent)?;
    let dir = staging.path().join("project");
    studio::create_project(&dir, "empty")?;
    let mut catalog = xrack_game::scenes::SceneCatalog::default();
    catalog.set_modules(profile.modules())?;
    fs::write(dir.join("scenes.json"), catalog.encode()?)?;
    fs::create_dir(dir.join("scripts"))?;
    fs::write(dir.join(rotor::NAME), rotor::SCRIPT)?;
    let scene = WorldMap::new([32, 20], [32, 32])?;
    let plan = scene.regenerate(profile.declarations("scene")?, profile, |_| {
        Err(io::Error::other("Unexpected new scene conflict"))
    })?;
    fs::write(dir.join("scene.xrscene"), plan.preview().to_scene()?)?;
    studio::check_project_with_profile(&dir, 1, profile.clone())?;
    fs::rename(dir, root)
}

fn main() -> io::Result<()> {
    let options = Options::parse();
    let root = &options.project;
    let profile = GameProfile::new()?.with::<rotor::RotorModule>()?;
    if options.create {
        create(root, &profile)?;
    }
    studio::index_project(root, profile.clone())?;
    if let Some(steps) = options.check {
        studio::check_project_with_profile(root, steps, profile)?;
        println!("Simulated {steps} ticks with RotorModule");
        return Ok(());
    }
    let (mut ui, _scope) = studio::open_project_with_profile(root, options.play, profile)?;
    studio::configure_desktop_language(&mut ui);
    if !options.play {
        ui.invoke_action("xr-open".into());
    }
    xrack_platform_winit::run(ui).map_err(io::Error::other)
}
