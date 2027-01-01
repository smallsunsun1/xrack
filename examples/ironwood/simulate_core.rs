//! Run the same battle and commands as the player without Studio, a compiler,
//! a window, or a renderer. Use the project host for authored scripts.
#![allow(dead_code, reason = "the simulation shares the player's game modules")]

mod balance;
mod battle;
mod commands;
mod director;
mod doctrine;
mod duel;
mod expedition;
mod frontier;
mod heroes;
mod link;
mod maps;
mod orders;
mod quartermaster;
mod realm;
mod room;
mod routing;
mod skirmish;
mod tactics;
mod terrain;
mod vision;
mod wilds;
mod workload;

use clap::{ArgGroup, Parser};
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::PathBuf,
};
use xrack_assets::project::{BundleReader, ProjectArchive, Source};
use xrack_game::{
    map::{MapFile, WorldMap},
    project::Manifest,
};

#[derive(Parser)]
#[command(group(ArgGroup::new("scenario").args(["project","bundle","map_file"])))]
struct Options {
    /// Open a native game directory or a standalone world.xra archive.
    #[arg(long,conflicts_with_all=["soak","threaded_battle","replay"])]
    project: Option<PathBuf>,
    /// Read a cooked release without installing it.
    #[arg(long,conflicts_with_all=["soak","threaded_battle","replay"])]
    bundle: Option<PathBuf>,
    /// An installed base directory for unchanged files in a delta bundle.
    #[arg(long, requires = "bundle")]
    base: Option<PathBuf>,
    /// Use a single Tiled level directly.
    #[arg(long,conflicts_with_all=["soak","threaded_battle","replay"])]
    map_file: Option<PathBuf>,
    #[arg(long, requires = "scenario", conflicts_with = "map_file")]
    level: Option<String>,
    #[arg(long,requires="scenario",value_parser=["idle","garrison","march"])]
    opening: Option<String>,
    #[arg(long, requires = "scenario", value_enum)]
    bot: Option<skirmish::Bot>,
    #[arg(long, requires = "scenario", value_enum)]
    house: Option<realm::House>,
    #[arg(long, requires = "scenario", value_enum)]
    opponent: Option<realm::House>,
    /// Check every serial tick against the parallel simulation.
    #[arg(long, conflicts_with_all=["threaded_battle","replay"])]
    soak: bool,
    /// Number of fighters in a threaded four-seat replay.
    #[arg(long, value_parser=clap::value_parser!(u16).range(8..=96),conflicts_with_all=["seed","replay"])]
    threaded_battle: Option<u16>,
    #[arg(long, conflicts_with = "replay")]
    seed: Option<u64>,
    #[arg(long, value_parser=clap::value_parser!(u32).range(1..),conflicts_with="replay")]
    ticks: Option<u32>,
    /// Replay a recording without an embedded project snapshot.
    #[arg(long)]
    replay: Option<PathBuf>,
}

fn snapshot<B: AsRef<[u8]>>(
    requested: Option<&str>,
    read: impl Fn(&str, usize) -> io::Result<B>,
) -> io::Result<WorldMap> {
    let index = Manifest::read_from(&read)?;
    index.native_level("ironwood", requested)?.load_with(read)
}

impl Options {
    fn map(&self) -> io::Result<Option<WorldMap>> {
        let level = self.level.as_deref();
        let map = if let Some(path) = &self.project {
            if path.is_file() {
                let archive = ProjectArchive::open(Source::file(File::open(path)?)?)?;
                snapshot(level, |name, limit| archive.file(name, limit))?
            } else {
                Manifest::read(path)?
                    .native_level("ironwood", level)?
                    .load(path)?
            }
        } else if let Some(path) = &self.bundle {
            let bundle = BundleReader::open(path, self.base.as_deref())?;
            snapshot(level, |name, limit| bundle.read(name, limit))?
        } else if let Some(path) = &self.map_file {
            MapFile::new(path).load(|_| Ok(()))?
        } else {
            return Ok(None);
        };
        if maps::needs_host(&map, |_| false) {
            return Err(io::Error::other(
                "Use the project host for authored components",
            ));
        }
        Ok(Some(map))
    }
}

fn main() -> io::Result<()> {
    let options = Options::parse();
    if let Some(path) = options.replay {
        let mut file = BufReader::new(File::open(path)?);
        if file.fill_buf()?.starts_with(link::PROJECT) {
            return Err(io::Error::other(
                "Embedded project requires //examples/ironwood:simulate",
            ));
        }
        let mut battle = link::read_header(&mut file)?;
        if let Some(scenario) = battle.scenario.as_ref()
            && maps::needs_host(scenario.map(), |_| false)
        {
            return Err(io::Error::other(
                "Use the project host for authored components",
            ));
        }
        while !file.fill_buf()?.is_empty() {
            link::Event::read(&mut file)?.apply(&mut battle);
        }
        println!(
            "tick={} digest={:016x}",
            battle.tick,
            duel::Duel::battle_digest(&battle)
        );
        return Ok(());
    }
    if let Some(n) = options.threaded_battle {
        return workload::threaded_battle(n, options.ticks.unwrap_or(80));
    }
    if let Some(map) = options.map()? {
        let mut game = battle::Battle::from_layout(
            options.seed.unwrap_or(1),
            skirmish::Arena::Custom,
            options.bot.unwrap_or_default(),
            Some(maps::Scenario::new(map)?),
        );
        game.set_houses([
            options.house.unwrap_or_default(),
            options.opponent.unwrap_or_default(),
        ]);
        workload::play_ticks(
            &mut game,
            options.ticks.unwrap_or(1200),
            options.opening.as_deref(),
            |_| Ok(()),
            |game| {
                link::Event::Step.apply(game);
                Ok(())
            },
        )?;
        println!(
            "tick={} digest={:016x}",
            game.tick,
            duel::Duel::battle_digest(&game)
        );
        return Ok(());
    }
    workload::soak(options.ticks.unwrap_or(72000), options.seed.unwrap_or(1))
}
