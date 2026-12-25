use super::*;
use crate::{
    GameApp, GameError,
    abilities::{AbilityControl, SkillSlot, SlotActivated},
    animation::{Animator, AnimatorPlugin, Player, Pose},
    brain::{BrainPlugin, CastInterrupted, CastTiming},
    combat::{Attributes, CombatPlugin, Skill},
    transform::LocalTransform,
};
use std::time::Duration;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn attack() -> Strike {
    // Neither endpoint overlaps the victim at z = -2. Contact is possible
    // only on the sweep between frames two and three.
    Strike {
        slot: 0,
        clip: "Slash".into(),
        socket: "BladeGrip".into(),
        motion_root: "Pelvis".into(),
        fps: 50,
        hit_frame: 2,
        hit_end: 4,
        radius_cm: 8,
        stagger_ms: 80,
        combo_open: 3,
        combo_close: 4,
        combo_next: "return".into(),
        samples: [
            (0, -100, 0),
            (2, -100, -20),
            (3, 100, -30),
            (4, -100, -40),
            (6, -100, -40),
        ]
        .into_iter()
        .map(|(frame, x, root)| Sample {
            frame,
            grip: [x, 100, -30],
            tip: [x, 100, -230],
            root: [0, root],
        })
        .collect(),
    }
}
fn duel(ms: u64) -> std::result::Result<(GameApp, Entity, Entity), GameError> {
    let mut app = GameApp::new(Duration::from_millis(ms))?;
    let mut spawn = |id, z| {
        app.world.spawn((
            Placement {
                id,
                kind: "guard".into(),
                at: [0, 0],
            },
            LocalTransform::at(0., 0., z),
            Attributes {
                power: 0,
                armor: 0,
                regen: 0,
                ..Default::default()
            },
            Animator::default(),
            AbilityControl::default(),
        ))
    };
    let a = spawn(1, 0.);
    let b = spawn(2, -2.);
    let skill = Skill {
        cost: 5,
        strength: 10,
        cooldown: 30,
        range: 3,
        ..Default::default()
    };
    for actor in [a, b] {
        app.world.insert(actor, skill).unwrap();
        app.world
            .insert(
                actor,
                CastTiming {
                    recovery: 12,
                    ..Default::default()
                },
            )
            .unwrap();
        app.world
            .insert(
                actor,
                HurtSphere {
                    radius_cm: 10,
                    height_cm: 100,
                },
            )
            .unwrap();
    }
    app.world
        .insert(
            a,
            SkillSet {
                primary: "slash".into(),
                automatic: false,
                additional: vec![SkillSlot {
                    key: "return".into(),
                    skill: Skill {
                        strength: 15,
                        ..skill
                    },
                    ..Default::default()
                }],
            },
        )
        .unwrap();
    app.world
        .insert(
            a,
            AttackSet {
                tracks: vec![attack()],
            },
        )
        .unwrap();
    app.add_plugin(CombatPlugin)?
        .add_plugin(BrainPlugin)?
        .add_plugin(AnimatorPlugin)?;
    Ok((app, a, b))
}
fn queue(app: &mut GameApp, id: Entity, slot: u32, target: u32) {
    app.world
        .get_mut::<AbilityControl>(id)
        .unwrap()
        .request(slot, EntityRef::new(target))
        .unwrap();
}
fn hp(app: &GameApp, id: Entity) -> u32 {
    app.world.get::<Vitals>(id).unwrap().health
}
#[test]
fn socket_animation_and_root_share_one_clock_and_one_swept_hit() -> Result {
    let (mut game, a, b) = duel(20)?;
    queue(&mut game, a, 0, 2);
    for tick in 0..=6 {
        game.step()?;
        let w = &game.world;
        let player = w.get::<Player>(a).unwrap();
        let sample = player.sample(w.get::<Animator>(a).unwrap(), Duration::from_millis(20));
        assert_eq!(player.state, Pose::Cast);
        assert_eq!(sample.source, "Slash");
        assert!((sample.source_time - f64::from(tick) * 0.02).abs() < 1e-8);
        assert!(socket(w, a, "missing").is_none());
        let grip = socket(w, a, "BladeGrip").unwrap().grip;
        let (_, offset) = model_pose(w, a, 1.).unwrap();
        assert!(
            (origin(w, a).unwrap()[2] - offset[1]).abs() < 1e-7,
            "model must not receive root displacement twice"
        );
        assert!((grip[2] + 0.3 + f64::from(tick.min(4)) * 0.1).abs() < 1e-8);
        assert_eq!(w.current_events::<Contact>().len(), usize::from(tick == 3));
        assert_eq!(
            w.current_events::<SlotActivated>().len(),
            usize::from(tick == 3)
        );
        assert_eq!(hp(&game, b), if tick < 3 { 100 } else { 90 });
        assert_eq!(
            w.get::<Vitals>(a).unwrap().mana,
            if tick < 3 { 100 } else { 95 }
        );
    }
    game.step()?;
    assert!(!game.world.has::<Swing>(a));
    assert!(socket(&game.world, a, "BladeGrip").is_none());
    assert!((origin(&game.world, a).unwrap()[2] + 0.4).abs() < 1e-8);
    Ok(())
}
#[test]
fn skipped_markers_and_out_of_plane_miss_do_not_produce_extra_hits() -> Result {
    for ms in [10, 25, 100] {
        let (mut game, a, b) = duel(ms)?;
        queue(&mut game, a, 0, 2);
        let mut hits = 0;
        for _ in 0..18 {
            game.step()?;
            hits += game.world.current_events::<Contact>().len();
        }
        assert_eq!((hits, hp(&game, b)), (1, 90));
    }
    let (mut game, a, b) = duel(20)?;
    game.world.get_mut::<HurtSphere>(b).unwrap().height_cm = 260;
    queue(&mut game, a, 0, 2);
    for _ in 0..8 {
        game.step()?;
    }
    assert_eq!(game.world.current_events::<Miss>().len(), 1);
    assert_eq!(
        (hp(&game, b), game.world.get::<Vitals>(a).unwrap().mana),
        (100, 100)
    );
    assert_eq!(abilities::remaining(&game.world, a, 0), Ok(0));
    Ok(())
}
#[test]
fn combo_requires_the_right_target_and_window_and_consumes_one_followup() -> Result {
    for (frame, expected) in [(1, false), (3, true), (4, true), (5, false)] {
        let (mut game, a, b) = duel(20)?;
        queue(&mut game, a, 0, 2);
        for _ in 0..=frame {
            game.step()?;
        }
        assert_eq!(combo_open(&game.world, a, 1, 2), expected);
        assert!(!combo_open(&game.world, a, 1, 1));
        assert!(!combo_open(&game.world, a, 0, 2));
        queue(&mut game, a, 1, 2);
        game.step()?;
        assert_eq!(
            game.world.current_events::<ComboQueued>().len(),
            usize::from(expected)
        );
        if expected {
            queue(&mut game, a, 1, 2);
        }
        for _ in 0..9 {
            game.step()?;
        }
        assert_eq!(hp(&game, b), if expected { 75 } else { 90 });
        assert_eq!(
            game.world.get::<Vitals>(a).unwrap().mana,
            if expected { 90 } else { 95 }
        );
    }
    Ok(())
}
#[test]
fn stagger_interrupts_both_buffered_and_pending_actions_then_unlocks() -> Result {
    let (mut game, a, b) = duel(20)?;
    game.world.get_mut::<CastTiming>(b).unwrap().windup = 10;
    queue(&mut game, a, 0, 2);
    queue(&mut game, b, 0, 1);
    for _ in 0..4 {
        game.step()?;
    }
    assert_eq!(game.world.current_events::<CastInterrupted>().len(), 1);
    assert_eq!(game.world.current_events::<Staggered>()[0].ticks, 4);
    assert_eq!(game.world.get::<Player>(b).unwrap().state, Pose::Hurt);
    assert!(staggered(&game.world, b));
    assert_eq!(
        combat::check_slot(&game.world, b, a, 0),
        Err(Rejected::Busy)
    );
    queue(&mut game, b, 0, 1);
    queue(&mut game, a, 1, 2);
    game.step()?;
    assert_eq!(game.world.get::<Swing>(a).unwrap().queued, Some(1));
    assert!(!game.world.has::<brain::PendingCast>(b));
    let time = game.time();
    stun(&mut game.world, a, 100, time);
    assert!(!game.world.has::<Swing>(a));
    for _ in 0..3 {
        game.step()?;
    }
    assert!(!staggered(&game.world, b));
    assert!(combat::check_slot(&game.world, b, a, 0).is_ok());
    for _ in 0..7 {
        game.step()?;
    }
    assert_eq!(hp(&game, b), 90);
    assert_eq!(game.world.get::<Vitals>(b).unwrap().mana, 100);
    Ok(())
}
#[test]
fn invalid_keys_and_reversed_windows_fail_early() {
    let mut track = attack();
    assert!(track.definition().valid());
    track.samples[1].frame = 0;
    assert!(!track.definition().valid());
    track = attack();
    track.combo_close = 1;
    assert!(!track.definition().valid());
    track = attack();
    track.radius_cm = 0;
    assert!(!track.definition().valid());
}

#[test]
fn root_motion_uses_the_character_controller_and_stops_at_a_wall() -> Result {
    use crate::physics::{Body, BodyMode, PhysicsBridge, Shape};
    use xrack_runtime::Vector3D;
    for wall in [false, true] {
        let step = Duration::from_millis(20);
        let mut app = GameApp::with_host(step, PhysicsBridge::new(Vector3D::default(), step)?)?;
        let source = app.world.spawn((
            Placement {
                id: 1,
                kind: "fighter".into(),
                at: [0, 0],
            },
            LocalTransform::at(0., 0., 0.),
            Attributes::default(),
            Skill {
                cost: 0,
                ..Default::default()
            },
            CharacterMotor::default(),
        ));
        let mut track = attack();
        track.combo_next.clear();
        track.combo_open = 0;
        track.combo_close = 0;
        app.world
            .insert(
                source,
                AttackSet {
                    tracks: vec![track],
                },
            )
            .unwrap();
        assert!(
            app.world
                .insert(
                    source,
                    brain::CastOrder {
                        target: EntityRef::new(2)
                    }
                )
                .is_ok()
        );
        let victim = app.world.spawn((
            Placement {
                id: 2,
                kind: "enemy".into(),
                at: [0, 0],
            },
            LocalTransform::at(0., 0., -2.),
            Attributes::default(),
        ));
        if wall {
            app.world.spawn((
                Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(3., 4., 0.1))),
                LocalTransform::at(0., 0., -0.54),
            ));
        }
        app.add_plugin(CombatPlugin)?.add_plugin(BrainPlugin)?;
        for _ in 0..8 {
            app.step()?;
        }
        let z = origin(&app.world, source).unwrap()[2];
        let life = app.world.get::<Vitals>(victim).unwrap().health;
        if wall {
            assert_eq!(life, 100, "a strike cannot pass through the wall");
            assert!(z > -0.3 && z <= 0., "blocked z={z}");
        } else {
            assert!(life < 100, "the same attack must land without the wall");
            assert!((z + 0.4).abs() < 0.002, "open z={z}");
        }
        assert_eq!(
            app.world.get::<CharacterMotor>(source).unwrap().velocity[2],
            0.
        );
    }
    Ok(())
}
