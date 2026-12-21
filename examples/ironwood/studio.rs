//! XRack Studio with embedded and standalone Ironwood players.
use clap::Parser;
use ironwood_game::{Arena, balance};
use std::{
    io::{self, Read, Seek, Write},
    path::PathBuf,
    process::Command,
};
use xrack_game::map::{MapFile, WorldMap};
use xrack_game_editor as studio;

#[derive(Parser)]
struct Options {
    /// Edit a Tiled Ironwood map. A missing file creates a mirrored scenario.
    #[arg(
        long,
        required_unless_present_any = ["playtest","project"],
        conflicts_with = "playtest"
    )]
    map_file: Option<PathBuf>,
    /// Open a registered project. A missing directory creates the starter maps.
    #[arg(long, conflicts_with_all=["map_file","playtest"])]
    project: Option<PathBuf>,
    /// Pick a level from game.json instead of the entry level.
    #[arg(long, requires = "project")]
    level: Option<String>,
    /// Read a bounded Tiled scene from stdin and run the RTS.
    #[arg(long)]
    playtest: bool,
    #[arg(long, requires = "playtest", hide = true)]
    asset_root: Option<PathBuf>,
    /// Start two loopback players with this map, or check 120 lockstep frames.
    #[arg(long)]
    local_duel: bool,
    #[arg(
        long,
        hide = true,
        requires = "playtest",
        conflicts_with = "local_duel"
    )]
    local_join: Option<u16>,
    /// Load the editor and the game without opening native windows.
    #[arg(long)]
    check: bool,
}

use ironwood_game::viewport::PALETTE;

// A seekable anonymous handle avoids a blocking write to a child that
// hasn't started yet. No draft path survives either process exiting first.
fn snapshot(map: &WorldMap) -> io::Result<std::fs::File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(&map.to_tiled()?)?;
    file.rewind()?;
    Ok(file)
}

fn read_snapshot(source: impl Read) -> io::Result<WorldMap> {
    use xrack_game::map::MAX_MAP_BYTES;
    let mut bytes = Vec::new();
    source
        .take(MAX_MAP_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MAP_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Playtest map exceeds the scene size limit",
        ));
    }
    WorldMap::from_tiled(&bytes)
}

fn launch_with_assets(
    map: &WorldMap,
    check: bool,
    pair: bool,
    assets: Option<&std::path::Path>,
) -> io::Result<()> {
    let mut player = Command::new(std::env::current_exe()?);
    player.arg("--playtest").stdin(snapshot(map)?);
    if let Some(root) = assets {
        player.arg("--asset-root").arg(root);
    }
    if pair {
        player.arg("--local-duel");
    }
    if check {
        return if player.arg("--check").status()?.success() {
            Ok(())
        } else {
            Err(io::Error::other("Ironwood could not load the draft"))
        };
    }
    let mut child = player.spawn()?;
    std::thread::spawn(move || match child.wait() {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("Ironwood exited with {status}"),
        Err(e) => eprintln!("Could not wait for Ironwood: {e}"),
    });
    Ok(())
}

fn main() -> Result<(), String> {
    run(Options::parse()).map_err(|e| e.to_string())
}

fn run(options: Options) -> io::Result<()> {
    if options.playtest {
        if options.local_duel || options.local_join.is_some() {
            let draft = if options.local_join.is_none() {
                Some(read_snapshot(io::stdin().lock())?)
            } else {
                None
            };
            return ironwood_game::viewport::duel(
                draft,
                options.local_join,
                options.check,
                options.asset_root.as_deref(),
            );
        }
        let assets = options
            .asset_root
            .as_deref()
            .map(studio::assets::Assets::load)
            .transpose()?
            .unwrap_or_default();
        let (mut game, _scope) = ironwood_game::playtest_with_assets(
            read_snapshot(io::stdin().lock())?,
            std::rc::Rc::new(assets),
            false,
        )?;
        if options.check {
            println!(
                "Ironwood playtest: {} gold, {} lumber, {} visible figures, {}",
                game.get_gold(),
                game.get_timber(),
                game.get_figures().len(),
                game.get_hero()
            );
            return Ok(());
        }
        game.set_smooth_motion(true);
        return xrack_platform_winit::run_game_window(
            game,
            xrack_platform_winit::GameWindowOptions {
                max_frames_in_flight: 2,
                frame_rate_limit: 60,
                ..Default::default()
            },
            Default::default(),
        )
        .map_err(io::Error::other);
    }
    let mut document = None;
    let path = if let Some(dir) = options.project {
        let host = studio::GameProject {
            game: "ironwood",
            validate: balance::validate,
        };
        if !dir.try_exists()? {
            host.create_linked(
                &dir,
                &[
                    ("Duskridge", balance::studio_template(Arena::Ford)?),
                    ("Forest", balance::studio_template(Arena::Forest)?),
                    ("Training", balance::training()?),
                ],
                &[balance::NAME],
            )?;
        }
        let doc = studio::ProjectDocument::game_level(&dir, options.level.as_deref(), "ironwood")?;
        let path = doc.path.clone();
        document = Some(doc);
        path
    } else {
        options
            .map_file
            .ok_or_else(|| io::Error::other("Missing map file"))?
    };
    if !path.try_exists()? {
        MapFile::new(&path).save(&balance::template(Arena::Ford)?)?;
    }
    let map = if let Some(doc) = &document {
        let m = WorldMap::from_tiled(&doc.bytes)?;
        balance::validate(&m)?;
        m
    } else {
        MapFile::new(&path).load(balance::validate)?
    };
    let keep = map
        .objects
        .iter()
        .find(|p| p.kind == "keep")
        .ok_or_else(|| io::Error::other("Missing starting keep"))?
        .id;
    if options.local_duel {
        return launch_with_assets(
            &map,
            options.check,
            true,
            document.as_ref().and_then(|d| d.workspace.as_deref()),
        );
    }
    let assets = document
        .as_ref()
        .map(studio::ProjectDocument::assets)
        .transpose()?
        .unwrap_or_default();
    let root = document.as_ref().and_then(|d| d.workspace.clone());
    let duel_root = root.clone();
    let preview: studio::LaunchPlayer =
        Box::new(move |map| launch_with_assets(map, options.check, false, root.as_deref()));
    let playtest = studio::Playtest {
        validate: balance::validate,
        palette: PALETTE,
        mirror_layout: true,
        viewport: Some(Box::new(
            ironwood_game::viewport::Workspace::with_duel(Box::new(move |map| {
                launch_with_assets(map, false, true, duel_root.as_deref())
            }))
            .with_assets(assets),
        )),
        launch: preview,
    };
    let profile = studio::GameProfile::new()?.with::<balance::IronwoodModule>()?;
    let (mut ui, _scope) = if let Some(doc) = document {
        studio::open_game_document(&doc, profile, playtest)?
    } else {
        studio::open_with_profile(&path, &[], profile, Some(playtest))?
    };
    studio::configure_desktop_language(&mut ui);
    ui.invoke_send("select".into(), f64::from(keep), 0., 0., 0.);
    if !ui.get_properties() {
        ui.invoke_action("properties".into());
    }
    ui.invoke_action("catalog".into());
    ui.set_filter_text(balance::NAME.into());
    ui.invoke_action("search".into());
    let entry = ui
        .get_results()
        .into_iter()
        .next()
        .ok_or_else(|| io::Error::other("Rules component not registered"))?;
    ui.invoke_send("pick-component".into(), entry.key as f64, 0., 0., 0.);
    if options.check {
        if !ui.get_component_name().starts_with(balance::NAME) {
            return Err(io::Error::other("Missing rules inspector"));
        }
        let dirty = ui.get_dirty();
        ui.invoke_action("play".into());
        if ui.get_game_mode() != 2 || ui.get_failed() {
            return Err(io::Error::other(ui.get_notice()));
        }
        ui.invoke_action("pie-step".into());
        if ui.get_game_tick() != 1 || !ui.get_game_paused() {
            return Err(io::Error::other("Inline player clock did not step"));
        }
        println!(
            "Studio PIE: {} entities at tick {}, {} gold, {} wood",
            ui.get_game_count(),
            ui.get_game_tick(),
            ui.get_game_gold(),
            ui.get_game_wood()
        );
        ui.invoke_action("pie-stop".into());
        if ui.get_game_mode() != 0 || ui.get_dirty() != dirty {
            return Err(io::Error::other("Playtest changed the draft"));
        }
        ui.invoke_action("pie-external".into());
        return if ui.get_failed() {
            Err(io::Error::other(ui.get_notice()))
        } else {
            Ok(())
        };
    }
    let mut profile = xrack_platform_winit::FrameProfileOptions::default();
    if std::env::var_os("XRACK_FRAME_PROFILE_DIR").is_some_and(|dir| !dir.is_empty()) {
        profile.presentation = xrack_platform_winit::PresentationProfile::Presented;
    }
    xrack_platform_winit::run_with_viewport_metrics_and_frame_profile(
        ui,
        |ui, metrics| {
            ui.set_game_device_scale(metrics.scale_factor);
        },
        profile,
    )
    .map_err(io::Error::other)
}

#[cfg(test)]
mod studio_checks;
