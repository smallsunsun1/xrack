//! Replay and simulate without compiling a generated UI or opening a window.
//! The shared simulation also defines presentation helpers used by the player.
#![allow(
    dead_code,
    reason = "the headless driver omits the interactive HUD and local player"
)]

mod battle;
mod commands;
mod director;
mod realm;
mod duel;
mod doctrine;
mod frontier;
mod heroes;
mod link;
mod maps;
mod orders;
mod quartermaster;
mod routing;
mod skirmish;
mod tactics;
mod terrain;
mod vision;
mod wilds;

use battle::Battle;
use clap::Parser;
use std::{io, path::PathBuf};

#[derive(Parser)]
struct Options {
    /// Check and run a mirrored Tiled point map.
    #[arg(long,conflicts_with_all=["map","replay"])]
    map_file: Option<PathBuf>,
    /// Start from one of the built-in arenas.
    #[arg(long,value_parser=["ford","forest"],conflicts_with="replay")]
    map: Option<String>,
    /// Write a starter map without overwriting any existing file.
    #[arg(long,conflicts_with_all=["map_file","replay"])]
    export_map: Option<PathBuf>,
    #[arg(long,value_parser=["passive","easy","normal","hard"],conflicts_with="replay")]
    bot: Option<String>,
    /// Benchmark a legal west-side opening against the chosen opponent.
    #[arg(long,value_parser=["idle","garrison","march"], conflicts_with_all=["replay","export_map"])]
    opening: Option<String>,
    /// Write a new playable recording of the selected opening.
    #[arg(long, requires = "opening")]
    record: Option<PathBuf>,
    /// Rebuild an IW07-IW10 match, then optionally advance more ticks.
    #[arg(long, conflicts_with = "seed")]
    replay: Option<PathBuf>,
    /// Use this match seed instead of the default seed 1.
    #[arg(long)]
    seed: Option<u64>,
    /// Fixed 50 ms simulation steps. Defaults to 1200 for a new match, 0 for a recording.
    #[arg(long)]
    ticks: Option<u32>,
}

fn main() -> io::Result<()> {
    let options = Options::parse();
    use skirmish::{Arena, Bot};
    let arena = if options.map.as_deref() == Some("forest") {
        Arena::Forest
    } else {
        Arena::Ford
    };
    let bot = match options.bot.as_deref() {
        Some("passive") => Bot::Passive,
        Some("easy") => Bot::Easy,
        Some("hard") => Bot::Hard,
        _ => Bot::Normal,
    };
    if let Some(path) = options.export_map {
        let map = maps::template(arena)?;
        maps::validate(&map)?;
        xrack_game::map::MapFile::new(&path).save(&map)?;
        println!("{} pairs written to {}", map.objects.len(), path.display());
        return Ok(());
    }
    let ticks = options
        .ticks
        .unwrap_or(if options.replay.is_some() { 0 } else { 1200 });
    let mut game = if let Some(path) = options.replay {
        link::Tape::restore(&path)?
    } else if let Some(path) = options.map_file {
        Battle::from_layout(
            options.seed.unwrap_or(1),
            Arena::Workshop,
            bot,
            Some(maps::Scenario::new(
                xrack_game::map::MapFile::new(path).load(|_| Ok(()))?,
            )?),
        )
    } else {
        Battle::skirmish(options.seed.unwrap_or(1), arena, bot)
    };
    let mut tape = options
        .record
        .as_ref()
        .map(|p| link::Tape::create(p, game.wilds.seed, game.scenario.as_deref()))
        .transpose()?;
    if let Some(writer) = &mut tape {
        let settings = link::Event::input(
            "match",
            battle::Pos(game.arena as u8 as f64, game.bot as u8 as f64),
            battle::Pos::default(),
        )
        .ok_or_else(|| io::Error::other("missing match command"))?;
        settings.write(writer)?;
    }
    let mut audit = Audit::default();
    for _ in 0..ticks {
        if !game.result.is_empty() || game.paused || game.setup {
            break;
        }
        if let Some(opening) = options.opening.as_deref() {
            for event in audit.orders(&mut game, opening) {
                if let Some(writer) = &mut tape {
                    event.write(writer)?;
                }
            }
        }
        if let Some(writer) = &mut tape {
            link::Event::Step.write(writer)?;
        }
        game.step();
        if options.opening.is_some() {
            audit.sample(&game);
        }
    }
    if let Some(opening) = options.opening {
        println!(
            "opening={opening} first_sortie={} first_home_threat={} first_keep_damage={} west_peak={} east_peak={} sorties={} west_hall={} west_paid={}",
            audit.sortie,
            audit.threat,
            audit.damage,
            audit.west,
            audit.east,
            game.commander.sorties,
            audit.hall,
            game.blue.missions.deliveries.progress()
        );
    }
    println!(
        "tick={} entities={} visible={} west={}/{} east={}/{} camps={} drops={} result={:?}",
        game.tick,
        game.world.len(),
        game.scene_frame().rows().len(),
        game.blue.gold,
        game.blue.stock,
        game.red.gold,
        game.red.stock,
        game.wilds.camps.iter().filter(|c| c.alive == 0).count(),
        game.wilds.drops.len(),
        game.result
    );
    Ok(())
}

// Use the same input dispatcher as the interactive player. The harness has
// no setters for balances, unit stats, construction progress or cooldowns.
#[derive(Default)]
struct Audit {
    sortie: u32,
    threat: u32,
    damage: u32,
    west: usize,
    east: usize,
    hall: u32,
}
impl Audit {
    fn sample(&mut self, b: &Battle) {
        use battle::Kind::*;
        self.west = self.west.max(b.population());
        self.east = self.east.max(b.population_for(skirmish::Side::East));
        if self.sortie == 0 && b.commander.sorties > 0 {
            self.sortie = b.tick;
        }
        if self.threat == 0
            && b.bodies()
                .iter()
                .any(|v| v.kind.enemy() && v.kind.mobile() && v.pos.dist(frontier::HOME) < 7.)
        {
            self.threat = b.tick;
        }
        if self.damage == 0
            && !b
                .units()
                .any(|(_, u)| u.kind == Keep && u.hp == Keep.max_hp())
        {
            self.damage = b.tick;
        }
        if self.hall == 0 && b.has_hall() {
            self.hall = b.tick;
        }
    }
    fn orders(&self, b: &mut Battle, opening: &str) -> Vec<link::Event> {
        use battle::{Kind::*, Pos};
        let mut actions = vec![];
        if opening == "idle" {
            return actions;
        }
        let mut issue = |game: &mut Battle, code: &str, p: Pos| {
            let (a, d) = if code == "map-order" {
                (Pos::default(), p)
            } else {
                let s = game.screen(p);
                (s, s)
            };
            if let Some(event) = link::Event::input(code, a, d) {
                actions.push(event);
                event.apply(game);
            }
        };
        let home = frontier::HOME;
        if b.tick == 0 {
            for code in ["k", "w", "escape"] {
                issue(b, code, home)
            }
            let workforce = b
                .bodies()
                .into_iter()
                .filter(|u| u.kind == Worker)
                .collect::<Vec<_>>();
            for (w, dest) in workforce.iter().zip([Pos(-18.6, 4.2), Pos(-20.35, 0.)]) {
                issue(b, "select", w.pos);
                issue(b, "order", dest);
            }
            for code in ["b", "b", "select"] {
                issue(b, code, Pos(-11.3, 4.2))
            }
        }
        if b.tick == 175 {
            for code in ["b", "f", "select"] {
                issue(b, code, Pos(-14.1, 4.3))
            }
        }
        if b.tick == 350 {
            issue(b, "order", Pos(-20.35, 0.));
        }
        if (360..1080).contains(&b.tick)
            && b.tick.is_multiple_of(90)
            && let Some(site) = b
                .bodies()
                .into_iter()
                .find(|u| u.kind == Hall && u.complete)
        {
            issue(b, "select", site.pos);
            issue(b, if b.tick.is_multiple_of(270) { "w" } else { "q" }, home);
        }
        if b.tick == 1080 {
            issue(b, "1", home);
            issue(b, "a", home);
            issue(
                b,
                "map-order",
                if opening == "march" {
                    skirmish::Side::East.home()
                } else {
                    Pos(-12., 0.)
                },
            );
        }
        if b.tick > 1080
            && b.tick.is_multiple_of(60)
            && let Some(hero) = b.hero()
            && b.bodies().iter().any(|u| {
                u.kind.friendly()
                    && u.kind.mobile()
                    && u.pos.dist(hero.pos) < 3.5
                    && b.unit(u.id).is_some_and(|n| n.hp < u.kind.max_hp() - 18)
            })
        {
            issue(b, "f1", hero.pos);
            issue(b, "w", hero.pos);
        }
        actions
    }
}
