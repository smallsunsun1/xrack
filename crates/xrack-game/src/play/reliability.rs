//! Deterministic generated cases. Reproduce with --test_env=XRACK_TEST_SEED=N.
use super::*;
use crate::{
    GameSession, GameplayCommand,
    navigation::traversal::{Landing, Link, Passage, TraversalMap},
    save::SceneSave,
};
use xrack_ecs::Inspection;

type Test = Result<(), Box<dyn std::error::Error>>;

struct Samples(u64);
impl Samples {
    // SplitMix64. The sequence is identical on 32-bit and 64-bit hosts.
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((z ^ (z >> 31)) % u64::from(n)) as u32
    }
}
fn seeds(count: u64) -> Vec<u64> {
    match std::env::var("XRACK_TEST_SEED") {
        Ok(value) => vec![
            value
                .parse()
                .expect("XRACK_TEST_SEED must be a decimal u64"),
        ],
        Err(_) => (0..count).collect(),
    }
}

#[test]
fn generated_routes_match_all_pairs_costs_after_passage_edits() -> Test {
    for seed in seeds(48) {
        let mut rng = Samples(seed);
        let n = 3 + rng.below(7);
        let mut network = TraversalMap {
            points: vec![Landing::default(); n as usize],
            links: (0..3 * n)
                .map(|i| {
                    let a = rng.below(n);
                    Link {
                        from: a,
                        to: (a + 1 + rng.below(n - 1)) % n,
                        kind: [Passage::Door, Passage::Bridge, Passage::Walk, Passage::Lift]
                            [i as usize % 4],
                        enabled: rng.below(4) != 0,
                        one_way: rng.below(2) == 1,
                        travel_ticks: 1 + rng.below(15),
                        wait_ticks: rng.below(20),
                    }
                })
                .collect(),
        };
        for edit in 0..5 {
            let index = rng.below(network.links.len() as u32);
            network.set_open(index, !network.links[index as usize].enabled)?;
            // Floyd-Warshall is independent of the production route search.
            // Compare costs so that equally good paths need not match.
            let mut costs = vec![vec![u32::MAX; n as usize]; n as usize];
            for (i, row) in costs.iter_mut().enumerate() {
                row[i] = 0;
            }
            for link in &network.links {
                if !link.enabled {
                    continue;
                }
                let (a, b) = (link.from as usize, link.to as usize);
                let duration = link.travel_ticks + link.wait_ticks;
                costs[a][b] = costs[a][b].min(duration);
                if !link.one_way {
                    costs[b][a] = costs[b][a].min(duration);
                }
            }
            for k in 0..costs.len() {
                for i in 0..costs.len() {
                    for j in 0..costs.len() {
                        costs[i][j] = costs[i][j].min(costs[i][k].saturating_add(costs[k][j]));
                    }
                }
            }
            for start in 0..n {
                for goal in 0..n {
                    let mut at = start;
                    let mut total = u32::MAX;
                    let context = || format!("seed={seed} edit={edit} route={start}->{goal}");
                    if let Some(path) = network.route(start, goal) {
                        assert!(path.len() < n as usize, "{}", context());
                        total = 0;
                        for hop in path {
                            let link = network
                                .links
                                .get(hop as usize)
                                .unwrap_or_else(|| panic!("{}", context()));
                            assert!(link.enabled, "disabled link, {}", context());
                            at = if at == link.from {
                                link.to
                            } else {
                                assert!(!link.one_way && at == link.to, "{}", context());
                                link.from
                            };
                            total += link.travel_ticks + link.wait_ticks;
                        }
                        assert_eq!(at, goal, "{}", context());
                    }
                    assert_eq!(total, costs[start as usize][goal as usize], "{}", context());
                }
            }
        }
    }
    Ok(())
}

#[test]
fn generated_pulses_match_fractional_clock_model() -> Test {
    let modules = modules()?;
    let map = tests::arena()?;
    for seed in seeds(10) {
        let mut game = SceneWorld::start(&map, &modules)?;
        let mut rng = Samples(seed);
        let mut expected = 0;
        for phase in 0..8 {
            let rate = match phase {
                0 => 100,
                1 => 0,
                2 => 50,
                _ => rng.below(101) as u8,
            };
            let hold = rng.below(6);
            game.pace(Pacing::new(rate, hold, false, false)?);
            let before = expected;
            for i in 1..=25u32 {
                let next = before + u64::from(i.saturating_sub(hold)) * u64::from(rate) / 100;
                assert_eq!(
                    game.pulse()?,
                    next > expected,
                    "seed={seed} phase={phase} pulse={i}"
                );
                expected = next;
                assert_eq!(
                    game.clock().tick,
                    expected,
                    "seed={seed} phase={phase} pulse={i}"
                );
            }
        }
    }
    Ok(())
}

fn events(scene: &SceneWorld) -> (Vec<u32>, Vec<i32>) {
    let w = &scene.app.world;
    (
        w.current_events::<Ready>().iter().map(|e| e.1).collect(),
        w.current_events::<SceneCue>().iter().map(|e| e.1).collect(),
    )
}

fn same_save(a: &[u8], b: &[u8], seed: u64, step: u32, cut: u32) {
    if a != b {
        let at = a
            .iter()
            .zip(b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()));
        let sample = |bytes: &[u8]| {
            String::from_utf8_lossy(&bytes[at.saturating_sub(36)..bytes.len().min(at + 40)])
                .into_owned()
        };
        panic!(
            "seed={seed} restored before step {cut}, first unequal step {step}, save byte {at}: {:?} vs {:?}",
            sample(a),
            sample(b)
        );
    }
}

#[test]
fn generated_cold_restore_matches_continuous_play_after_every_step() -> Test {
    for seed in seeds(10) {
        restore_case(seed).unwrap_or_else(|e| panic!("seed={seed}: {e}"));
    }
    Ok(())
}

fn restore_case(seed: u64) -> Test {
    let modules = modules()?;
    let mut map = tests::arena()?;
    let mut owner = map.scene.components(1).unwrap().clone();
    owner.insert(
        "TreeSpawner".into(),
        Inspection::collect(&TreeSpawner::new(2)).stored,
    );
    map.set_components(1, owner)?;
    // The roster only schedules Ready for actors with Appearance. Assert a
    // real delivery below so two empty event streams cannot pass by accident.
    let mut prototype = map.scene.components(2).unwrap().clone();
    prototype.insert(
        "Appearance".into(),
        Inspection::collect(&Appearance::default()).stored,
    );
    map.set_components(2, prototype)?;
    let mut control = SceneWorld::start(&map, &modules)?;
    let mut candidate = SceneWorld::start(&map, &modules)?;
    let mut rng = Samples(seed);
    let mut cut = 0;
    let mut first_spawn = None;
    for step in 1..=32 {
        let mut commands = vec![];
        if step == 1 {
            commands.push(GameplayCommand::Slot {
                actor: 1,
                slot: 0,
                target: 2,
            });
        }
        if step == 1 || rng.below(5) == 0 {
            commands.push(GameplayCommand::Interlude {
                pulses: 1 + rng.below(4) as u16,
                film: true,
                dialogue: true,
            });
        }
        let live = spawned_trees(&control.app.world, 1);
        if live.is_empty() || (step > 3 && live.len() < 3 && rng.below(4) == 0) {
            commands.push(GameplayCommand::SpawnTree {
                owner: 1,
                at: [800 + rng.below(400), 700 + rng.below(300)],
            });
        } else if step == 3 || (step > 3 && rng.below(3) == 0) {
            commands.push(GameplayCommand::RecycleTree {
                owner: 1,
                root: live[rng.below(live.len() as u32) as usize].root().id(),
            });
        }
        for order in commands {
            control.issue(&order)?;
            candidate.issue(&order)?;
        }
        // Save *between* issuing commands and committing the tick. Include the
        // ready queue, pending spawns, recycled IDs, cooldowns and film cues.
        if step <= 3 || rng.below(4) == 0 {
            cut = step;
            let bytes = candidate.checkpoint(&map, &modules)?.encode()?;
            drop(candidate);
            let disk = SceneSave::decode(&bytes)?;
            if step == 2 {
                assert_eq!(
                    disk.pending_activation(),
                    &[first_spawn.unwrap()],
                    "seed={seed} missing saved Ready"
                );
            }
            candidate = SceneWorld::restore(&map, &disk, &modules)?;
            assert!(candidate.is_paused());
            candidate.set_paused(false);
        }
        control.step_checked()?;
        candidate.step_checked()?;
        let observed = events(&candidate);
        if step == 1 {
            let handles = spawned_trees(&control.app.world, 1);
            assert_eq!(handles.len(), 1, "seed={seed} missing spawn");
            first_spawn = handles[0].root().id();
            assert!(first_spawn.is_some(), "seed={seed} missing root");
            assert_eq!(observed.1, [7], "seed={seed} missing film cue");
        } else if step == 2 {
            assert_eq!(
                observed.0,
                [first_spawn.unwrap()],
                "seed={seed} wrong Ready delivery"
            );
        } else {
            assert!(
                !observed.0.contains(&first_spawn.unwrap()),
                "seed={seed} step={step} duplicate Ready"
            );
            if step == 3 {
                assert!(
                    spawned_trees(&candidate.app.world, 1).is_empty(),
                    "seed={seed} recycle failed"
                );
            }
        }
        assert_eq!(
            events(&control),
            observed,
            "seed={seed} step={step} cut={cut}"
        );
        same_save(
            &control.checkpoint(&map, &modules)?.encode()?,
            &candidate.checkpoint(&map, &modules)?.encode()?,
            seed,
            step,
            cut,
        );
    }
    Ok(())
}
