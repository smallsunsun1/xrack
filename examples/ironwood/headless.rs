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
mod quartermaster;
mod realm;
mod room;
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
    #[arg(long,value_parser=["passive","easy","normal","hard"],conflicts_with="replay")]
    bot: Option<String>,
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
        let mut worker = room::endurance::Replay::threaded(n)?;
        let ticks = options.ticks.unwrap_or(80);
        let mut sent = 0;
        let mut digest = 0;
        let start = std::time::Instant::now();
        for expected in 1..=ticks {
            while sent < ticks && worker.outstanding() < 2 {
                worker
                    .try_step(())
                    .map_err(|_| io::Error::other("simulation input unavailable"))?;
                sent += 1;
            }
            let (tick, checksum) = worker.receive().map_err(io::Error::other)??;
            if tick != expected {
                return Err(io::Error::other("simulation snapshot out of order"));
            }
            digest = checksum;
        }
        worker
            .finish()
            .map_err(|_| io::Error::other("simulation worker failed"))?;
        println!(
            "fighters={n} ticks={ticks} digest={digest:016x} elapsed_ms={:.2}",
            start.elapsed().as_secs_f64() * 1000.
        );
        return Ok(());
    }
    if options.soak {
        return soak(options.ticks.unwrap_or(72_000), options.seed.unwrap_or(1));
    }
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
            socket.step(&mut game, input, runner.as_mut())?;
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
        .map(|p| link::Tape::create(p, game.wilds.seed, game.scenario.as_deref(), snapshot))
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
        authored::event(&mut game, &mut runner, link::Event::Step)?;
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

fn soak(ticks: u32, seed: u64) -> io::Result<()> {
    use skirmish::{Arena, Bot};
    if ticks == 0 {
        return Err(io::Error::other("Expected positive soak duration"));
    }
    let mut done = 0u32;
    let mut games = 0u32;
    let mut peak_entities = 0usize;
    let mut peak_buffers = 0usize;
    let mut max_step_us = 0u128;
    let mut checksum = 0u64;
    let started = std::time::Instant::now();
    while done < ticks {
        let arena = if games % 2 == 0 {
            Arena::Ford
        } else {
            Arena::Forest
        };
        let current = seed.wrapping_add(u64::from(games));
        let create = || Battle::skirmish(current, arena, Bot::Normal);
        let mut serial = create();
        let mut parallel = create();
        parallel
            .simulation
            .set_execution(xrack_ecs::Execution::Parallel);
        let audit = Audit::default();
        for _ in 0..(ticks - done).min(7200) {
            let step = std::time::Instant::now();
            for event in audit.orders(&mut serial, "march") {
                event.apply(&mut parallel);
            }
            let prior = serial.tick;
            serial.step();
            parallel.step();
            let digest = duel::Duel::battle_digest(&serial);
            if serial.tick != prior + 1
                || serial.tick != parallel.tick
                || serial.result != parallel.result
                || serial.world.len() != parallel.world.len()
                || digest != duel::Duel::battle_digest(&parallel)
            {
                return Err(io::Error::other(format!(
                    "Simulation divergence or stall, seed {current}, tick {prior}"
                )));
            }
            checksum = checksum.rotate_left(7) ^ digest;
            max_step_us = max_step_us.max(step.elapsed().as_micros());
            done += 1;
            if done % 100 == 0 || done == ticks || !serial.result.is_empty() {
                let usage = serial.world.storage_usage();
                peak_entities = peak_entities.max(usage.entities);
                peak_buffers = peak_buffers.max(usage.buffer_bytes());
                if usage.buffer_bytes() > 128 * 1024 * 1024
                    || usage.entities > 100_000
                    || usage.current_events() > 100_000
                {
                    return Err(io::Error::other(format!(
                        "Storage limit exceeded, seed {current}, tick {}",
                        serial.tick
                    )));
                }
            }
            if !serial.result.is_empty() {
                break;
            }
        }
        games += 1;
    }
    println!(
        "soak_ticks={done} games={games} seed={seed} digest={checksum:016x} peak_entities={peak_entities} peak_ecs_bytes={peak_buffers} max_pair_us={max_step_us} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

#[test]
fn deterministic_soak_exercises_authored_orders() -> io::Result<()> {
    soak(400, 17)
}
