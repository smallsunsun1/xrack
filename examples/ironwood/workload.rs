//! Deterministic CLI workloads shared by the runtime-only and project hosts.
use crate::{
    battle::{self, Battle},
    duel, frontier, link, skirmish,
};
use std::io;

#[cfg(not(target_family = "wasm"))]
pub(crate) fn threaded_battle(n: u16, ticks: u32) -> io::Result<()> {
    let mut worker = crate::room::endurance::Replay::threaded(n)?;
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
    Ok(())
}

// Use the same input dispatcher as the interactive player. The harness has
// no setters for balances, unit stats, construction progress or cooldowns.
#[derive(Default)]
pub(crate) struct Audit {
    pub(crate) sortie: u32,
    pub(crate) threat: u32,
    pub(crate) damage: u32,
    pub(crate) west: usize,
    pub(crate) east: usize,
    pub(crate) hall: u32,
}
impl Audit {
    pub(crate) fn sample(&mut self, b: &Battle) {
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
    pub(crate) fn orders(&self, b: &mut Battle, opening: &str) -> Vec<link::Event> {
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

/// Both command-line hosts use the same ordering for an opening, its
/// recording, fixed steps and sampling. The scripted host supplies the step.
pub(crate) fn play_ticks(
    game: &mut Battle,
    ticks: u32,
    opening: Option<&str>,
    mut record: impl FnMut(link::Event) -> io::Result<()>,
    mut step: impl FnMut(&mut Battle) -> io::Result<()>,
) -> io::Result<Audit> {
    let mut audit = Audit::default();
    for _ in 0..ticks {
        if !game.result.is_empty() || game.paused || game.setup {
            break;
        }
        if let Some(opening) = opening {
            for event in audit.orders(game, opening) {
                record(event)?;
            }
        }
        record(link::Event::Step)?;
        step(game)?;
        if opening.is_some() {
            audit.sample(game);
        }
    }
    Ok(audit)
}

pub(crate) fn soak(ticks: u32, seed: u64) -> io::Result<()> {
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
