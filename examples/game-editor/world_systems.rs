//! One world, two compute budgets. Compare actual decisions, ordered damage
//! and paths, keeping scene construction and verification outside the timer.
use std::{
    io,
    num::NonZeroUsize,
    time::{Duration, Instant},
};
use xrack_ecs::{ComputeBudget, Inspection, World};
use xrack_game::{
    GameApp, GameError,
    brain::{Brain, BrainPlugin},
    combat::{Attributes, CombatPlugin, Skill, Vitals},
    map::Placement,
    perception::{Engagement, Faction, Perception, TargetChanged},
    squad::{SquadGoal, SquadNavigation},
    transform::LocalTransform,
};
type Test<T> = Result<T, Box<dyn std::error::Error>>;
fn battle() -> Result<GameApp, GameError> {
    let mut app = GameApp::new(Duration::from_millis(20))?;
    app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
    for n in 0..1024u32 {
        let stats = Attributes {
            health: 100_000,
            ..Default::default()
        };
        let id = app.world.spawn((
            Placement {
                id: n + 1,
                kind: "guard".into(),
                at: [0; 2],
            },
            LocalTransform::at(f64::from(n % 32) * 2., 0., f64::from(n / 32) * 2.),
            stats,
            Vitals::full(stats),
            Faction { team: n % 2 },
            Skill {
                cooldown: 2,
                range: 5,
                cost: 0,
                ..Default::default()
            },
        ));
        app.world
            .insert(id, Brain::default())
            .map_err(|_| GameError::Host("Invalid brain".into()))?;
        app.world
            .insert(id, Perception::default())
            .map_err(|_| GameError::Host("Invalid sensor".into()))?;
    }
    app.propagate();
    Ok(app)
}
fn stats(title: &str, mut times: [Vec<f64>; 2]) {
    for items in &mut times {
        items.sort_by(f64::total_cmp);
    }
    let n = times[0].len();
    let median = n / 2;
    let p95 = (n * 95).div_ceil(100) - 1;
    println!(
        "{title} · serial {:.3}/{:.3} ms · parallel {:.3}/{:.3} ms · {:.2}x P50",
        times[0][median],
        times[0][p95],
        times[1][median],
        times[1][p95],
        times[0][median] / times[1][median]
    );
}
fn main() -> Test<()> {
    let budgets = [
        ComputeBudget::new(NonZeroUsize::MIN),
        ComputeBudget::new(NonZeroUsize::new(4).ok_or("invalid count")?),
    ];
    let mut games = [battle()?, battle()?];
    let mut nav =
        SquadNavigation::bake_cells([52., 36.], [40, 30], |[x, z]| x.abs() > 1.5 || z.abs() > 6.)?;
    let mut w = World::new();
    let ids = (0..64)
        .map(|n| {
            w.spawn((LocalTransform::at(
                -19. + f64::from(n % 8) * 0.9,
                0.,
                f64::from(n / 8) - 4.,
            ),))
        })
        .collect::<Vec<_>>();
    let mut combat = [vec![], vec![]];
    let mut paths = [vec![], vec![]];
    let mut stable = [vec![], vec![]];
    for i in 0..35 {
        let mut routes = [vec![], vec![]];
        for k in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let game = &mut games[k];
            // Force all 1,024 guards to search on the same tick.
            for (_, e) in game.world.query_mut::<Engagement>() {
                e.target = 0;
            }
            let at = Instant::now();
            budgets[k].run(|| game.step())?;
            let elapsed = at.elapsed();
            if i >= 4 {
                combat[k].push(elapsed.as_secs_f64() * 1000.);
            }
            assert_eq!(game.world.current_events::<TargetChanged>().len(), 1024);
            let at = Instant::now();
            budgets[k].run(|| game.step())?;
            if i >= 4 {
                stable[k].push(at.elapsed().as_secs_f64() * 1000.);
            }
            let at = Instant::now();
            budgets[k].run(|| nav.order(&mut w, &ids, [15., -5. + (i % 3) as f64]))?;
            if i >= 4 {
                paths[k].push(at.elapsed().as_secs_f64() * 1000.);
            }
            for &id in &ids {
                let path = w
                    .get::<SquadGoal>(id)
                    .ok_or_else(|| io::Error::other("missing route"))?;
                routes[k].push(Inspection::collect(path).stored);
            }
        }
        assert_eq!(routes[0], routes[1]);
        let state = |game: &GameApp| {
            game.world
                .ordered::<Engagement>()
                .map(|(id, e)| (e.target, game.world.get::<Vitals>(id).cloned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(state(&games[0]), state(&games[1]));
    }
    assert!(
        games[0]
            .world
            .query::<Vitals>()
            .any(|(_, v)| v.health < 100_000)
    );
    println!(
        "{} participants · 4 warm-up + 31 paired runs · identical targets, vitals and routes",
        budgets[1].participants()
    );
    stats("1,024 new targets + combat", combat);
    stats("1,024 retained targets + combat", stable);
    stats("64 concurrent formation paths", paths);
    Ok(())
}
