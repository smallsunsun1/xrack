//! Replay and simulate without compiling a generated UI or opening a window.
//! The shared simulation also defines presentation helpers used by the player.
#![allow(
    dead_code,
    reason = "the headless driver omits the interactive HUD and local player"
)]

mod authored;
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
mod project_tape;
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
use workload::soak;

use battle::Battle;
use clap::Parser;
use std::{io, path::PathBuf};

#[derive(Parser)]
struct Options {
    /// Replay a four-seat battle on an independent bounded simulation thread.
    #[cfg(not(target_family = "wasm"))]
    #[arg(long,value_parser=clap::value_parser!(u16).range(8..=96),conflicts_with_all=["soak","seed","record","replay","project","map_file","map","opening","bot","house","opponent","room_host","room_join","duel_host","join","export_map"])]
    threaded_battle: Option<u16>,
    /// Drive serial and parallel skirmishes with the same inputs and compare every tick.
    #[arg(long,conflicts_with_all=["record","replay","project","map_file","map","opening","bot","house","opponent","room_host","room_join","duel_host","join","export_map"])]
    soak: bool,
    /// Host a shared-army room, e.g. 127.0.0.1:43172. You lead the west.
    #[arg(long, conflicts_with_all=["room_join","duel_host","join","bot","map_file","record","replay","opening","export_map"])]
    room_host: Option<std::net::SocketAddr>,
    /// Join a trusted LAN room as east commander, either assistant, or observer.
    #[arg(long, conflicts_with_all=["duel_host","join","bot","map_file","map","seed","house","opponent","record","replay","opening","export_map"])]
    room_join: Option<std::net::SocketAddr>,
    /// Choose east, west-support, east-support or watch.
    #[arg(long, value_enum, requires = "room_join")]
    seat: Option<room::Station>,

    /// Host a two-player lockstep game, e.g. 127.0.0.1:43171.
    #[arg(long,conflicts_with_all=["join","bot","record","replay","opening","export_map"])]
    duel_host: Option<std::net::SocketAddr>,
    /// Join a friend. The host supplies the map and seed.
    #[arg(long,conflicts_with_all=["map","map_file","seed","bot","record","replay","opening","export_map"])]
    join: Option<std::net::SocketAddr>,
    /// Your house. Both sides can choose freely.
    #[arg(long,value_enum,conflicts_with_all=["replay","export_map"])]
    house: Option<realm::House>,
    #[arg(long,value_enum,conflicts_with_all=["duel_host","join","replay","export_map"])]
    opponent: Option<realm::House>,
    /// Check and run a mirrored Tiled point map.
    #[arg(long,conflicts_with_all=["map","replay"])]
    map_file: Option<PathBuf>,
    /// Open a complete game project, including external scripts and assets.
    #[arg(long,conflicts_with_all=["map_file","map","replay","export_map","duel_host","room_host","room_join","join"])]
    project: Option<PathBuf>,
    #[arg(long, requires = "project")]
    level: Option<String>,
    /// Start from one of the built-in arenas.
    #[arg(long,value_parser=["ford","forest"],conflicts_with="replay")]
    map: Option<String>,
    /// Write a starter map without overwriting any existing file.
    #[arg(long,conflicts_with_all=["map_file","replay"])]
    export_map: Option<PathBuf>,
    #[arg(long, value_enum, conflicts_with = "replay")]
    bot: Option<skirmish::Bot>,
    /// Benchmark a legal west-side opening against the chosen opponent.
    #[arg(long,value_parser=["idle","garrison","march"], conflicts_with_all=["replay","export_map"])]
    opening: Option<String>,
    /// Write a new playable recording of the selected opening.
    #[arg(long, requires = "opening")]
    record: Option<PathBuf>,
    /// Rebuild an IW07-IW14 match, then optionally advance more ticks.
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
    #[cfg(not(target_family = "wasm"))]
    if let Some(n) = options.threaded_battle {
        return workload::threaded_battle(n, options.ticks.unwrap_or(80));
    }
    if options.soak {
        return soak(options.ticks.unwrap_or(72_000), options.seed.unwrap_or(1));
    }
    use skirmish::Arena;
    let arena = if options.map.as_deref() == Some("forest") {
        Arena::Forest
    } else {
        Arena::Ford
    };
    let bot = options.bot.unwrap_or_default();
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
    if let Some(addr) = options.room_host.or(options.room_join) {
        use room::Station;
        let host = options.room_host.is_some();
        let station = if host {
            Station::West
        } else {
            options.seat.unwrap_or(Station::East)
        };
        let mut client = room::Room::open(
            addr,
            station,
            host.then(|| room::Rules {
                seed: options.seed.unwrap_or(1),
                arena,
                houses: [
                    options.house.unwrap_or_default(),
                    options.opponent.unwrap_or_default(),
                ],
            }),
        )?;
        eprintln!("Room ready · {}", client.label());
        let mut started = false;
        loop {
            client.poll_until(ticks)?;
            let (tick, over) = client.view(|g| (g.tick, !g.result.is_empty()));
            if tick >= ticks || over {
                println!(
                    "seat={station:?} tick={tick} digest={:016x}",
                    client.digest()
                );
                if host {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                }
                return Ok(());
            }
            if !started && tick > 0 && station != Station::Watch {
                for key in if matches!(station, Station::WestSupport | Station::EastSupport) {
                    ["f1", "t"]
                } else {
                    ["home", "w"]
                } {
                    if let Some(event) =
                        link::Event::input(key, Default::default(), Default::default())
                    {
                        client.input(event);
                    }
                }
                started = true;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
    if let Some(addr) = options.duel_host.or(options.join) {
        let house = options.house.unwrap_or_default();
        let (mut game, mut socket) = if options.join.is_some() {
            duel::Socket::join(addr, house)?
        } else {
            let scenario = options
                .map_file
                .as_ref()
                .map(|p| maps::Scenario::new(xrack_game::map::MapFile::new(p).load(|_| Ok(()))?))
                .transpose()?;
            duel::Socket::host(
                addr,
                options.seed.unwrap_or(1),
                if scenario.is_some() {
                    Arena::Custom
                } else {
                    arena
                },
                scenario,
                house,
            )?
        };
        let mut runner = authored::Runner::new(&mut game.game, Default::default())?;
        for n in 0..ticks {
            if !game.game.result.is_empty() {
                break;
            }
            let mut input = vec![];
            let orders: &[&str] = match n {
                0 => &["home", "w", "u"],
                1 => &["f1", "k", "q", "escape"],
                3 => &["2"],
                100 => &["1", "a"],
                _ => &[],
            };
            for code in orders {
                if let Some(ev) = link::Event::input(code, Default::default(), Default::default()) {
                    input.push(ev);
                }
            }
            if n == 3 || n == 100 {
                let pos = game.side.position(if n == 3 {
                    battle::Pos(-20.35, 0.)
                } else {
                    battle::Pos(-1., 0.)
                });
                if let Some(e) = link::Event::input("map-order", Default::default(), pos) {
                    input.push(e);
                }
            }
            socket.step(&mut game, input, authored::turn_hook(&mut runner))?;
        }
        println!(
            "seat={:?} tick={} digest={:016x} west={}/{} east={}/{} tiers={}/{} result={:?}",
            game.side,
            game.game.tick,
            game.digest(),
            game.game.blue.gold,
            game.game.blue.stock,
            game.game.red.gold,
            game.game.red.stock,
            game.game.blue.realm.tier,
            game.game.red.realm.tier,
            game.game.result
        );
        return Ok(());
    }
    let mut snapshot = None;
    let (mut game, mut runner) = if let Some(path) = options.replay {
        authored::restore(&path)?
    } else {
        let mut assets = Default::default();
        let map = if let Some(root) = options.project {
            let doc = xrack_game_editor::ProjectDocument::game_level(
                &root,
                options.level.as_deref(),
                "ironwood",
            )?;
            (assets, snapshot) = authored::project_assets(&doc, options.record.is_some())?;
            Some(xrack_game::map::WorldMap::from_tiled(&doc.bytes)?)
        } else {
            options
                .map_file
                .map(|path| xrack_game::map::MapFile::new(path).load(|_| Ok(())))
                .transpose()?
        };
        let mut game = if let Some(map) = map {
            Battle::from_layout(
                options.seed.unwrap_or(1),
                Arena::Custom,
                bot,
                Some(maps::Scenario::new(map)?),
            )
        } else {
            Battle::skirmish(options.seed.unwrap_or(1), arena, bot)
        };
        game.set_houses([
            options.house.unwrap_or_default(),
            options.opponent.unwrap_or_default(),
        ]);
        let runner = authored::Runner::new(&mut game, assets)?;
        (game, runner)
    };
    let mut tape = options
        .record
        .as_ref()
        .map(|p| project_tape::Tape::create(p, game.wilds.seed, game.scenario.as_deref(), snapshot))
        .transpose()?;
    if let Some(writer) = &mut tape {
        let settings = link::Event::input(
            "match",
            battle::Pos(game.arena as u8 as f64, game.bot as u8 as f64),
            battle::Pos::default(),
        )
        .ok_or_else(|| io::Error::other("missing match command"))?;
        settings.write(writer)?;
        if let Some(ev) = link::Event::input(
            "houses",
            battle::Pos(game.lineup[0] as u8 as f64, game.lineup[1] as u8 as f64),
            Default::default(),
        ) {
            ev.write(writer)?;
        }
    }
    let audit = workload::play_ticks(
        &mut game,
        ticks,
        options.opening.as_deref(),
        |event| {
            if let Some(writer) = &mut tape {
                event.write(writer)?;
            }
            Ok(())
        },
        |game| authored::event(game, &mut runner, link::Event::Step),
    )?;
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
    if let Some(r) = runner {
        println!(
            "authored_tick={} pose_digest={:016x} actors={}",
            r.runtime.tick(),
            r.runtime.pose_digest(),
            r.runtime.poses().len()
        );
    }
    if let Some(rules) = game.rules() {
        println!(
            "melee west_level={} east_level={} west_xp={} east_xp={} normal_sortie_s={} hero_damage_pct={}",
            game.blue.heroes[0].level(),
            game.red.heroes[0].level(),
            game.blue.heroes[0].experience,
            game.red.heroes[0].experience,
            rules.first_attack_seconds,
            rules.hero_damage_percent
        );
    }
    println!(
        "tick={} entities={} visible={} west={}/{} east={}/{} camps={} drops={} result={:?} digest={:016x}",
        game.tick,
        game.world.len(),
        game.scene_frame().rows().len(),
        game.blue.gold,
        game.blue.stock,
        game.red.gold,
        game.red.stock,
        game.wilds.camps.iter().filter(|c| c.alive == 0).count(),
        game.wilds.drops.len(),
        game.result,
        duel::Duel::battle_digest(&game)
    );
    Ok(())
}

#[test]
fn deterministic_soak_exercises_authored_orders() -> io::Result<()> {
    soak(400, 17)
}
