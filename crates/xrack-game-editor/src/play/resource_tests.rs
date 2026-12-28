use super::*;
use xrack_ecs::{Fields, World};
use xrack_game::atlas::Strip;
use xrack_game::{Plugin, save::ModuleResources};

#[derive(Default, Resource, Reflect)]
struct Wallet {
    coins: u64,
}
#[derive(Default, Resource, Reflect)]
struct Quests {
    complete: u32,
}
#[derive(Default)]
struct Economy;
impl Plugin for Economy {
    fn build(self, world: &mut World, _: &mut Schedule) {
        world.insert_resource(Wallet { coins: 25 });
        world.insert_resource(Quests::default());
    }
}
impl GameModule for Economy {
    const ID: &'static str = "test.economy";
    fn register(_: &mut Registry) -> Result<(), EditError> {
        Ok(())
    }
    fn save_resources(schema: &mut ModuleResources<'_>) -> io::Result<()> {
        schema.register_migrating::<Wallet>("bank", 2, |old, fields| {
            if old != 1 {
                return Err(invalid("unknown wallet schema"));
            }
            let coins = fields.get("gold").ok_or_else(|| invalid("no gold"))?;
            Ok(Fields::from([("coins".into(), coins.clone())]))
        })?;
        schema.register::<Quests>("quests", 1)
    }
}

#[test]
fn bound_enemy_survives_live_edits_and_checkpoint_without_resetting_vitals()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::campaign::{
        GameSettings,
        catalog::{BINDING, EnemyResource},
    };
    let mut profile = GameProfile::new()?;
    let settings = GameSettings {
        resources: serde_json::from_str(
            r#"{
            "pack::cut":{"kind":"ability","damage":10,"cooldown":"550ms"},
            "pack::boss":{"kind":"enemy","health":120,"ability":"pack::cut"}
        }"#,
        )?,
        ..Default::default()
    };
    profile.configure_settings(&Default::default(), settings)?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let spawn = |map: &mut WorldMap, x| -> io::Result<u32> {
        let id = map.place("guard", [x, 500])?;
        let binding = EnemyResource {
            key: "pack::boss".into(),
            ..Default::default()
        };
        map.set_components(
            id,
            [(BINDING.into(), Inspection::collect(&binding).stored)].into(),
        )?;
        Ok(id)
    };
    let first = spawn(&mut map, 500)?;
    let mut game = profile.start(&map, Default::default())?;
    game.step()?;
    let entity = game.entity(first).unwrap();
    let vitals = game.runtime.app.world.get_mut::<Vitals>(entity).unwrap();
    assert_eq!(vitals.health, 120);
    vitals.health = 37;
    vitals.cooldown = 7;
    let mut next = map.clone();
    let second = spawn(&mut next, 900)?;
    let moved = game.migrate(&map, &next, Default::default(), Default::default())?;
    let new_id = moved.entity(second).unwrap();
    assert_eq!(
        moved
            .runtime
            .app
            .world
            .get::<Skill>(new_id)
            .unwrap()
            .cooldown,
        28
    );
    for copy in [game.fork(&map)?, moved] {
        let old = copy.entity(first).unwrap();
        let stored = copy.runtime.app.world.get::<Vitals>(old).unwrap();
        assert_eq!((stored.health, stored.cooldown), (37, 7));
    }
    assert!(!map.scene.components(first).unwrap().contains_key("Skill"));
    Ok(())
}

#[test]
fn module_resources_survive_disk_fork_and_live_reconfiguration() -> io::Result<()> {
    let profile = GameProfile::new()?.with::<Economy>()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    map.place("spawn", [1200, 500])?;
    let mut s = profile.start(&map, Default::default())?;
    s.runtime.app.world.insert_resource(Wallet { coins: 93 });
    s.runtime.app.world.insert_resource(Quests { complete: 2 });
    let mut next = map.clone();
    next.place("guard", [900, 200])?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.xrsave");
    s.save(&map, &path)?;
    for copy in [
        s.fork(&map)?,
        profile.load(&map, &path, Default::default())?,
        s.migrate(&map, &next, Default::default(), HostHealth::default())?,
    ] {
        assert_eq!(
            copy.runtime.app.world.resource::<Wallet>().unwrap().coins,
            93
        );
        assert_eq!(
            copy.runtime
                .app
                .world
                .resource::<Quests>()
                .unwrap()
                .complete,
            2
        );
    }
    assert!(
        GameProfile::new()?
            .load(&map, &path, Default::default())
            .is_err()
    );
    let legacy = GameProfile::new()?
        .start(&map, Default::default())?
        .checkpoint(&map)?;
    let up = profile.restore(&map, &legacy, Default::default())?;
    assert_eq!(up.runtime.app.world.resource::<Wallet>().unwrap().coins, 25);
    Ok(())
}

#[test]
fn module_resources_upgrade_and_reject_partial_restore() -> io::Result<()> {
    let profile = GameProfile::new()?.with::<Economy>()?;
    let schema = profile.resource_schema();
    let mut world = World::default();
    world.insert_resource(Wallet { coins: 42 });
    assert!(schema.capture(&world).is_err());
    let mut old = xrack_ecs::ComponentData::from([
        (
            "module/test.economy/bank@1".into(),
            Fields::from([("gold".into(), "81".into())]),
        ),
        (
            "module/test.economy/quests@1".into(),
            Fields::from([("complete".into(), "bad".into())]),
        ),
    ]);
    assert!(schema.restore(&mut world, &old).is_err());
    assert_eq!(world.resource::<Wallet>().unwrap().coins, 42);
    old.remove("module/test.economy/quests@1");
    schema.restore(&mut world, &old)?;
    assert_eq!(world.resource::<Wallet>().unwrap().coins, 81);
    for suffix in ["2", "3", "0", "01", "unknown"] {
        let key = format!("module/test.economy/bank@{suffix}");
        old.insert(key.clone(), Default::default());
        assert!(schema.restore(&mut world, &old).is_err());
        old.remove(&key);
    }
    let mut clone = schema.clone();
    assert!(clone.register::<Economy>().is_err());
    assert_eq!(clone.declarations().count(), 2);
    Ok(())
}

#[test]
fn timers_are_per_actor_and_resume_on_the_right_tick() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let source = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
            signal pose(yaw:int, scale:int);
            signal tilt(pitch:int, roll:int);
            signal drive(vx:int,vz:int);
            callback turn-by(degrees:int)->int;
            public function tick(frame:int,hp:int){}
            signal timer-elapsed(count:int,total:int);
            on root.timer-elapsed(count,total)=>{let next=root.turn-by(count);}
        }"#
        .into(),
        ..Default::default()
    };
    let mut ids = vec![];
    for n in 2..4 {
        let id = map.place("spawn", [n * 400, 500])?;
        let mut timer = ActorTimer::default();
        timer.start(n, true)?;
        map.set_components(
            id,
            [
                ("ActorTimer".to_owned(), Inspection::collect(&timer).stored),
                (
                    "Appearance".to_owned(),
                    Inspection::collect(&Appearance::default()).stored,
                ),
                ("XRack".to_owned(), Inspection::collect(&source).stored),
            ]
            .into(),
        )?;
        ids.push(id);
    }
    let mut session = profile.start(&map, Default::default())?;
    session.step()?;
    let save = session.checkpoint(&map)?;
    let mut replay = profile.restore(&map, &save, Default::default())?;
    for expected in [[1, 0], [1, 1], [2, 1]] {
        for run in [&mut session, &mut replay] {
            run.step()?;
            for (&id, n) in ids.iter().zip(expected) {
                let entity = run.entity(id).unwrap();
                assert_eq!(
                    run.runtime.app.world.get::<Appearance>(entity).unwrap().yaw,
                    n
                );
            }
        }
    }
    Ok(())
}

#[test]
fn sprite_completed_signal_survives_fork_and_runs_only_once()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::atlas::{Grid, Playback};
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [150, 142])?;
    let source = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
            signal pose(yaw:int,scale:int);
            signal tilt(pitch:int,roll:int);
            signal drive(vx:int,vz:int);
            callback turn-by(degrees:int)->int;
            callback sprite-frame()->int;
            public function tick(frame:int,hp:int){}
            signal sprite-finished(frame:int);
            on root.sprite-finished(frame)=>{let angle=root.turn-by(root.sprite-frame()+frame);}
        }"#
        .into(),
        ..Default::default()
    };
    let sprite = Flipbook {
        grid: Grid {
            columns: 4,
            ..Default::default()
        },
        clip: Strip {
            first: 1,
            frames: 3,
            ticks: 2,
        },
        mode: Playback::Once,
        ..Default::default()
    };
    map.set_components(
        id,
        [
            ("Flipbook".into(), Inspection::collect(&sprite).stored),
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("XRack".into(), Inspection::collect(&source).stored),
        ]
        .into(),
    )?;
    let mut game = profile.start(&map, Default::default())?;
    for _ in 0..3 {
        game.step()?;
    }
    let mut restored = game.fork(&map)?;
    for (frame, yaw) in [(3, 0), (3, 0), (3, 6), (3, 6), (3, 6)] {
        for current in [&mut game, &mut restored] {
            current.step()?;
            let actor = current.entity(id).unwrap();
            assert_eq!(
                current
                    .runtime
                    .app
                    .world
                    .get::<Flipbook>(actor)
                    .unwrap()
                    .frame(),
                frame
            );
            assert_eq!(
                current
                    .runtime
                    .app
                    .world
                    .get::<Appearance>(actor)
                    .unwrap()
                    .yaw,
                yaw
            );
        }
    }
    Ok(())
}

#[test]
fn single_actor_follows_a_bridge_restores_mid_route_and_rejects_blocked_orders()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::terrain::{Surface, Terrain, TileBrush};
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [8 * 16, 8 * 16])?;
    let mut t = Terrain::sample([18, 12], 200, |_| 0, |_| Surface::Grass)?;
    t.paint_tiles(&[[9, 0], [9, 11]], Surface::Water, TileBrush::Rectangle)?;
    map.scene.terrain = Some(t);
    let target = [10., -5.];
    let mut closed = profile.start(&map, Default::default())?;
    assert!(closed.direct_ground(&map, target, None).is_err());
    map.scene.terrain.as_mut().unwrap().paint_tiles(
        &[[9, 9]],
        Surface::Bridge,
        TileBrush::Stroke,
    )?;
    let mut game = profile.start(&map, Default::default())?;
    game.direct_ground(&map, target, None)?;
    for _ in 0..52 {
        game.step()?;
    }
    assert!(game.direct_ground(&map, [1., -2.], None).is_err());
    let mut replay = game.fork(&map)?;
    let mut crossed = false;
    let terrain = map.scene.terrain.as_ref().unwrap();
    for _ in 0..360 {
        game.step()?;
        replay.step()?;
        let [x, y, z] = game.position(id).unwrap();
        assert_eq!(replay.position(id), Some([x, y, z]));
        let tile = terrain.surface([x, z]);
        assert!(tile.passable(), "walked through {tile:?} at {x}, {z}");
        crossed |= tile == Surface::Bridge;
    }
    assert!(crossed);
    let [x, _, z] = game.position(id).unwrap();
    assert!((x - target[0]).hypot(z - target[1]) < 1e-6);
    Ok(())
}

#[test]
fn silent_and_audible_sessions_share_sound_end_and_restore_phase()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::audio::{AudioMix, SoundClip, SoundSource};
    let mut profile = GameProfile::new()?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    let actor = map.place("spawn", [192, 128])?;
    let source = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
            signal pose(yaw:int,scale:int);
            signal tilt(pitch:int,roll:int);
            signal drive(vx:int,vz:int);
            callback turn-by(degrees:int)->int;
            callback sound-frame()->int;
            public function tick(frame:int,hp:int){}
            signal sound-finished();
            on root.sound-finished()=>{let angle=root.turn-by(root.sound-frame()%360);}
        }"#
        .into(),
        ..Default::default()
    };
    let key = "music.wav.xrsound";
    let mut buses = AudioMix::default();
    buses.buses[2].gain = 50;
    let clip = SoundClip::from_stereo([0.5, -0.25].repeat(2300).into())?;
    let mut data = map.scene.components(actor).cloned().unwrap_or_default();
    data.insert("AudioMix".into(), Inspection::collect(&buses).stored);
    data.insert(
        "Appearance".into(),
        Inspection::collect(&Appearance::default()).stored,
    );
    data.insert("XRack".into(), Inspection::collect(&source).stored);
    let settings = SoundSource {
        clip: AssetRef::new(key)?,
        spatial: false,
        ..Default::default()
    };
    data.insert("SoundSource".into(), Inspection::collect(&settings).stored);
    map.set_components(actor, data)?;
    assert!(validate_audio(&map, &Default::default()).is_err());
    let bank = [(key.into(), clip.into())].into();
    profile.bind_sounds(&bank)?;
    let mut session = profile.start(&map, Default::default())?;
    session.audio_mode(AudioMode::Capture);
    session.step()?;
    assert_eq!(session.audio_frames(), &[[0.25, -0.125]; 960]);
    let save = session.checkpoint(&map)?;
    let mut silent = profile.restore(&map, &save, Default::default())?;
    let mut fork = session.fork(&map)?;
    fork.audio_mode(AudioMode::Capture);
    for (yaw, audible) in [(0, 960), (140, 380), (140, 0)] {
        for game in [&mut session, &mut silent, &mut fork] {
            game.step()?;
            let entity = game.entity(actor).unwrap();
            assert_eq!(
                game.runtime
                    .app
                    .world
                    .get::<Appearance>(entity)
                    .unwrap()
                    .yaw,
                yaw
            );
        }
        assert_eq!(session.audio_frames(), fork.audio_frames());
        assert!(silent.audio_frames().is_empty());
        assert_eq!(
            session
                .audio_frames()
                .iter()
                .filter(|v| **v != [0.; 2])
                .count(),
            audible
        );
    }
    Ok(())
}

#[test]
fn text_ports_compare_and_select_without_allowing_unbounded_concatenation() -> io::Result<()> {
    let profile = GameProfile::new()?;
    let source = r#"export component ActorLogic inherits Object {
        signal pose(yaw:int, scale:int);
        signal tilt(pitch:int, roll:int);
        signal drive(vx:int, vz:int);
        callback active-clip()->string;
        callback play-clip(name:string,restart:bool);
        public function tick(frame:int,hp:int){
            let current=root.active-clip();
            let clip=hp>5 ? current : "Hurt";
            if clip != current && frame + 1 > 0 {root.play-clip(clip,true);}
        }
    }"#;
    let doc = logic::source::Projection::parse(source)?;
    logic::host::check(&doc, &profile)?;
    let expanded = source.replace("hp>5 ? current : \"Hurt\"", "current + current");
    let doc = logic::source::Projection::parse(&expanded)?;
    assert!(logic::host::check(&doc, &profile).is_err());
    assert!(logic::source::Projection::parse(&source.replace("Hurt", &"a".repeat(1025))).is_err());
    Ok(())
}

#[test]
fn local_actions_reach_the_script_on_the_next_step_and_stay_out_of_saves()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::activity::InputActions;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [150, 142])?;
    let script = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
            signal pose(yaw:int, scale:int);
            signal tilt(pitch:int, roll:int);
            signal drive(vx:int,vz:int);
            callback turn-by(degrees:int)->int;
            callback action-held(name:string)->bool;
            callback action-pressed(name:string)->bool;
            callback action-released(name:string)->bool;
            public function tick(frame:int,hp:int){
                if root.action-held("right") { let a=root.turn-by(1); }
                if root.action-pressed("right") { let b=root.turn-by(2); }
                if root.action-released("right") { let c=root.turn-by(4); }
            }
            signal action-changed(name:string,down:bool);
            on root.action-changed(name,down)=>{
                if name == "right" { let d=root.turn-by(down ? 8 : 16); }
            }
        }"#
        .into(),
        ..Default::default()
    };
    map.set_components(
        id,
        [
            (
                "InputActions".to_owned(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "Appearance".to_owned(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("XRack".to_owned(), Inspection::collect(&script).stored),
        ]
        .into(),
    )?;
    let map = WorldMap::from_scene(&map.to_scene()?)?;
    let mut s = profile.start(&map, Default::default())?;
    let yaw = |s: &Session| {
        s.runtime
            .app
            .world
            .get::<Appearance>(s.entity(id).unwrap())
            .unwrap()
            .yaw
    };
    assert!(!s.input_key("z", true));
    assert!(s.input_key("D", true));
    assert_eq!(yaw(&s), 0);
    s.step()?;
    assert_eq!(yaw(&s), 11);
    s.step()?;
    assert_eq!(yaw(&s), 12);
    let saved = s.checkpoint(&map)?;
    let mut loaded = profile.restore(&map, &saved, Default::default())?;
    assert!(loaded.runtime.app.paused());
    assert!(!loaded.input_key("d", true));
    loaded.pause(false);
    loaded.step()?;
    assert_eq!(yaw(&loaded), 12);
    assert!(loaded.input_action("right", true));
    loaded.step()?;
    assert_eq!(yaw(&loaded), 23);
    s.pause(true);
    assert!(!s.input_key("d", true));
    s.pause(false);
    s.step()?;
    assert_eq!(yaw(&s), 32);
    s.step()?;
    assert_eq!(yaw(&s), 32);
    Ok(())
}

#[test]
fn top_down_motion_steals_orders_and_respects_terrain_and_pause()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{
        activity::InputActions,
        terrain::{Surface, Terrain, TileBrush},
    };
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [8 * 16, 8 * 16])?;
    let mut field = Terrain::sample([18, 12], 200, |_| 0, |_| Surface::Grass)?;
    field.paint_tiles(&[[9, 0], [9, 11]], Surface::Water, TileBrush::Rectangle)?;
    map.scene.terrain = Some(field);
    map.set_components(
        id,
        [
            (
                "InputActions".to_owned(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "TopDownController".to_owned(),
                Inspection::collect(&TopDownController::default()).stored,
            ),
        ]
        .into(),
    )?;
    let mut s = profile.start(&map, Default::default())?;
    let x = |s: &Session| s.position(id).unwrap()[0];
    let initial = x(&s);
    s.direct_ground(&map, [-14., -4.], None)?;
    s.step()?;
    assert!((x(&s) - initial + 0.1).abs() < 1e-6);
    assert!(s.input_key("d", true));
    s.step()?;
    assert!((x(&s) - initial).abs() < 1e-6);
    s.input_key("d", false);
    s.step()?;
    assert!((x(&s) - initial).abs() < 1e-6);
    s.input_key("d", true);
    for _ in 0..120 {
        s.step()?;
    }
    assert!((x(&s) + 0.24).abs() < 1e-5, "{}", x(&s));
    assert!(s.direct_ground(&map, [1., -4.], None).is_err());
    s.input_key("d", false);
    s.input_key("a", true);
    s.pause(true);
    s.pause(false);
    let rest = x(&s);
    s.step()?;
    assert_eq!(x(&s), rest);
    s.direct_ground(&map, [-5., -4.], None)?;
    for _ in 0..60 {
        s.step()?;
    }
    assert!((x(&s) + 5.).abs() < 1e-6);
    Ok(())
}

#[test]
fn action_replay_reproduces_mixed_input_on_disk_and_stops_at_the_first_changed_step()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use xrack_ecs::Inspection;
    use xrack_game::activity::InputActions;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [16 * 16, 8 * 16])?;
    let data = xrack_ecs::ComponentData::from([
        (
            "InputActions".to_owned(),
            Inspection::collect(&InputActions::default()).stored,
        ),
        (
            "TopDownController".to_owned(),
            Inspection::collect(&TopDownController::default()).stored,
        ),
    ]);
    map.set_components(id, data)?;
    let mut s = profile.start(&map, Default::default())?;
    s.record_actions("board")?;
    assert!(s.finish_recording().is_err());
    s.input_key("d", true);
    for _ in 0..10 {
        s.step()?;
    }
    s.input_key("d", false);
    s.direct_ground(&map, [-3., -4.], None)?;
    for _ in 0..10 {
        s.step()?;
    }
    assert!(s.input_stick([-0.17, 0.3]));
    for _ in 0..5 {
        s.step()?;
    }
    s.input_stick([0., 0.]);
    s.step()?;
    let tape = s.finish_recording()?;
    assert_eq!((tape.ticks(), tape.commands()), (26, 1));
    let root = tempfile::tempdir()?;
    let path = root.path().join("input.xrreplay");
    tape.write(&path)?;
    assert!(tape.write(&path).is_err());
    let saved = std::fs::read(&path)?;
    assert!(!String::from_utf8_lossy(&saved).contains("ArrowRight"));
    let stored = Arc::new(ActionReplay::read(&path)?);
    let mut second = profile.start(&map, Default::default())?;
    assert!(second.replay_actions("arena", stored.clone()).is_err());
    second.replay_actions("board", stored.clone())?;
    assert!(!second.input_key("w", true));
    second.audio_mode(AudioMode::Capture);
    for _ in 0..26 {
        second.step()?;
        assert_eq!(second.audio_frames().len(), 960);
    }
    assert!(!second.is_replaying() && second.runtime.app.paused());
    second.pause(true);
    assert!(second.audio_frames().is_empty());
    assert_eq!(second.position(id), s.position(id));
    assert_eq!(
        second.checkpoint(&map)?.encode()?,
        s.checkpoint(&map)?.encode()?
    );
    let mut different = map.clone();
    let mut fields = map.scene.components(id).unwrap().clone();
    fields
        .get_mut("TopDownController")
        .unwrap()
        .insert("speed".into(), "100".into());
    different.set_components(id, fields)?;
    let mut divergent = profile.start(&different, Default::default())?;
    divergent.replay_actions("board", stored)?;
    let failure = divergent.step().unwrap_err();
    assert!(failure.to_string().contains("frame 1"), "{failure}");
    assert!(divergent.runtime.app.paused());
    assert!(!divergent.is_replaying());
    Ok(())
}

#[test]
fn a_live_gate_stalls_an_order_replans_without_tunneling_and_reports_slide_normals()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{
        activity::InputActions,
        physics::{Collider2D, Footprint, Shape2D},
    };
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let actor = map.place("spawn", [14 * 16, 12 * 16])?;
    let wall = map.place("gate", [18 * 16, 12 * 16])?;
    let script = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
            signal pose(yaw:int,scale:int);
            signal tilt(pitch:int,roll:int);
            signal drive(vx:int,vz:int);
            callback slide-count()->int;
            callback turn-by(degrees:int)->int;
            public function tick(frame:int,hp:int){
                if root.slide-count() > 0 { let a=root.turn-by(1); }
            }
            signal slide-collision(id:int,normal:vector3d);
            on root.slide-collision(id,normal)=>{
                if id > 0 { let b=root.turn-by(10); }
            }
        }"#
        .into(),
        ..Default::default()
    };
    map.set_components(
        actor,
        [
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            (
                "TopDownController".into(),
                Inspection::collect(&TopDownController::default()).stored,
            ),
            ("XRack".into(), Inspection::collect(&script).stored),
        ]
        .into(),
    )?;
    let solid = Collider2D {
        enabled: false,
        footprint: Footprint {
            shape: Shape2D::Rectangle,
            width: 20,
            depth: 2400,
            ..Default::default()
        },
    };
    map.set_components(
        wall,
        [("Collider2D".into(), Inspection::collect(&solid).stored)].into(),
    )?;
    let profile = GameProfile::new()?;
    let mut session = profile.start(&map, Default::default())?;
    let close = |s: &mut Session, enabled| {
        let gate = s.entity(wall).unwrap();
        s.runtime
            .app
            .world
            .get_mut::<Collider2D>(gate)
            .unwrap()
            .enabled = enabled;
    };
    session.direct_ground(&map, [4., 0.], Some(actor))?;
    session.step()?;
    let before = session.position(actor).unwrap();
    close(&mut session, true);
    for _ in 0..15 {
        session.step()?;
    }
    assert_eq!(session.position(actor), Some(before));
    assert!(session.direct_ground(&map, [0., 0.], Some(actor)).is_err());
    let mut second = session.fork(&map)?;
    for s in [&mut session, &mut second] {
        close(s, false);
        for _ in 0..90 {
            s.step()?;
        }
        assert!((s.position(actor).unwrap()[0] - 4.).abs() < 1e-7);
    }
    close(&mut session, true);
    assert!(session.input_key("a", true));
    for _ in 0..37 {
        session.step()?;
    }
    let e = session.entity(actor).unwrap();
    assert!((session.position(actor).unwrap()[0] - 0.34).abs() < 1e-6);
    assert_eq!(
        session.runtime.app.world.get::<Appearance>(e).unwrap().yaw,
        11
    );
    let motion = session
        .runtime
        .app
        .world
        .get::<TopDownController>(e)
        .unwrap()
        .motion;
    assert_eq!(motion.first_hit.unwrap().contact.normal, [1., 0.]);
    session.input_key("a", false);
    close(&mut session, false);
    session.step()?;
    assert!((session.position(actor).unwrap()[0] - 0.34).abs() < 1e-6);
    assert_eq!(
        session
            .runtime
            .app
            .world
            .get::<TopDownController>(e)
            .unwrap()
            .motion
            .collisions,
        0
    );
    Ok(())
}

#[test]
fn an_obstacle_appearing_across_a_planned_segment_triggers_a_detour()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{
        activity::InputActions,
        physics::{Collider2D, Footprint, Shape2D},
    };
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let actor = map.place("spawn", [13 * 16, 12 * 16])?;
    let wall = map.place("prop", [18 * 16, 12 * 16])?;
    map.set_components(
        actor,
        [
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "TopDownController".into(),
                Inspection::collect(&TopDownController::default()).stored,
            ),
        ]
        .into(),
    )?;
    let solid = Collider2D {
        enabled: false,
        footprint: Footprint {
            shape: Shape2D::Rectangle,
            width: 20,
            depth: 400,
            ..Default::default()
        },
    };
    map.set_components(
        wall,
        [("Collider2D".into(), Inspection::collect(&solid).stored)].into(),
    )?;
    let mut session = GameProfile::new()?.start(&map, Default::default())?;
    session.direct_ground(&map, [5., 0.], None)?;
    session.step()?;
    let gate = session.entity(wall).unwrap();
    session
        .runtime
        .app
        .world
        .get_mut::<Collider2D>(gate)
        .unwrap()
        .enabled = true;
    let mut max_z = 0f64;
    for _ in 0..160 {
        session.step()?;
        let [x, _, z] = session.position(actor).unwrap();
        assert!(x.abs() >= 0.34 || z.abs() >= 2.);
        max_z = max_z.max(z.abs());
    }
    assert!(max_z > 2.24);
    assert!((session.position(actor).unwrap()[0] - 5.).abs() < 1e-7);
    Ok(())
}

fn character_map(options: xrack_game::physics::MotorOptions) -> io::Result<(WorldMap, u32)> {
    use xrack_ecs::Inspection;
    use xrack_game::activity::{CharacterController3D, InputActions};
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let actor = map.place("spawn", [13 * 16, 12 * 16])?;
    map.set_components(
        actor,
        [
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "CharacterMotor".into(),
                Inspection::collect(&CharacterMotor {
                    options,
                    ..Default::default()
                })
                .stored,
            ),
            (
                "CharacterController3D".into(),
                Inspection::collect(&CharacterController3D::default()).stored,
            ),
        ]
        .into(),
    )?;
    Ok((map, actor))
}

#[test]
fn the_character_driver_preserves_short_air_jumps_and_grounded_contacts_across_restore()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::{CharacterEvent, JumpKind, MotorOptions};
    let profile = GameProfile::new()?;
    let (map, actor) = character_map(MotorOptions {
        air_jumps: 1,
        air_jump_speed: 3.,
        ..Default::default()
    })?;
    let mut session = profile.start(&map, Default::default())?;
    let state = |s: &Session| {
        s.runtime
            .app
            .world
            .get::<CharacterMotor>(s.entity(actor).unwrap())
            .unwrap()
            .status
            .unwrap()
    };
    let jumped = |s: &Session, expected| {
        s.runtime
            .app
            .world
            .current_events::<CharacterEvent>()
            .iter()
            .any(|e| matches!(e,CharacterEvent::Jumped{kind,..} if *kind==expected))
    };
    for _ in 0..10 {
        session.step()?;
    }
    assert!(state(&session).state.grounded);
    let y = session.position(actor).unwrap()[1];
    assert!(session.input_key(" ", true));
    session.step()?;
    assert!(jumped(&session, JumpKind::Ground));
    let mut high = session.fork(&map)?;
    assert!(session.input_key(" ", false));
    for _ in 0..5 {
        session.step()?;
        high.step()?;
    }
    assert!(session.position(actor).unwrap()[1] < high.position(actor).unwrap()[1] - 0.1);
    assert!(session.input_key(" ", true));
    session.step()?;
    assert!(jumped(&session, JumpKind::Air));
    session.input_key(" ", false);
    session.step()?;
    assert_eq!(state(&session).state.air_used, 1);
    let mut copy = session.fork(&map)?;
    assert_eq!(state(&copy), state(&session));
    let mut landed = 0;
    for tick in 0..70 {
        session.step()?;
        copy.step()?;
        assert_eq!(state(&copy), state(&session), "tick {tick}");
        assert_eq!(copy.position(actor), session.position(actor));
        landed += session
            .runtime
            .app
            .world
            .current_events::<CharacterEvent>()
            .iter()
            .filter(|e| matches!(e, CharacterEvent::Landed { .. }))
            .count();
    }
    assert_eq!(landed, 1);
    assert_eq!(state(&session).state.air_used, 0);
    assert!((session.position(actor).unwrap()[1] - y).abs() < 0.01);
    assert_eq!(
        copy.checkpoint(&map)?.encode()?,
        session.checkpoint(&map)?.encode()?
    );
    Ok(())
}

#[test]
fn a_character_order_drives_rapier_instead_of_teleporting_and_a_stick_takes_over()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::physics::{CharacterHit, MotorOptions};
    let (mut map, actor) = character_map(MotorOptions {
        report_hits: true,
        ..Default::default()
    })?;
    let wall = map.place("wall", [18 * 16, 12 * 16])?;
    let mut collider = Inspection::collect(&Collider {
        shape: Geometry::Box,
        radius: 100,
        bounce: 0,
    })
    .stored;
    collider.insert("$version".into(), "2".into());
    map.set_components(wall, [("Collider".into(), collider)].into())?;
    let mut s = GameProfile::new()?.start(&map, Default::default())?;
    s.direct_ground(&map, [4., 0.], Some(actor))?;
    let mut contacts = 0;
    for _ in 0..85 {
        s.step()?;
        contacts += s
            .runtime
            .app
            .world
            .current_events::<CharacterHit>()
            .iter()
            .filter(|e| e.id == wall && e.normal[0] < -0.9)
            .count();
    }
    let id = s.entity(actor).unwrap();
    let motor = s.runtime.app.world.get::<CharacterMotor>(id).unwrap();
    assert!(s.position(actor).unwrap()[0] < -1.31);
    assert!(contacts > 0);
    assert!(motor.status.unwrap().state.hit_wall);
    assert!(motor.velocity[0] > 4.9 && motor.status.unwrap().velocity[0].abs() < 0.01);
    let old = s.position(actor).unwrap()[0];
    assert!(s.input_stick([-1., 0.]));
    let mut observations = vec![];
    for _ in 0..3 {
        s.step()?;
        let m = s.runtime.app.world.get::<CharacterMotor>(id).unwrap();
        observations.push((
            s.position(actor).unwrap()[0],
            m.velocity[0],
            m.status.unwrap().velocity[0],
        ));
    }
    assert!(
        s.position(actor).unwrap()[0] < old - 0.25,
        "{old}, {observations:?}"
    );
    assert!(!s.runtime.app.world.has::<Destination>(id));
    Ok(())
}

#[test]
fn a_buffered_jump_and_invalid_tuning_are_handled_at_the_project_boundary()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::physics::MotorOptions;
    let profile = GameProfile::new()?;
    let (bad, _) = character_map(MotorOptions {
        max_slope: Some(99.),
        ..Default::default()
    })?;
    assert!(profile.start(&bad, Default::default()).is_err());
    let (map, actor) = character_map(MotorOptions {
        buffer_ms: 500,
        ..Default::default()
    })?;
    let mut s = profile.start(&map, Default::default())?;
    let id = s.entity(actor).unwrap();
    s.runtime
        .app
        .world
        .get_mut::<LocalTransform>(id)
        .unwrap()
        .set_position(0., 1.25, 0.);
    s.input_key(" ", true);
    s.input_key(" ", false);
    s.step()?;
    let pending = s
        .runtime
        .app
        .world
        .get::<CharacterMotor>(id)
        .unwrap()
        .status
        .unwrap()
        .state
        .buffered_jump;
    assert!(pending.unwrap().released);
    let mut copy = s.fork(&map)?;
    let mut max = 0f64;
    for _ in 0..40 {
        copy.step()?;
        s.step()?;
        assert_eq!(s.position(actor), copy.position(actor));
        max = max.max(s.position(actor).unwrap()[1]);
    }
    let motor = s.runtime.app.world.get::<CharacterMotor>(id).unwrap();
    assert_eq!(motor.status.unwrap().state.jumps, 1);
    assert!(max < 1.5);
    Ok(())
}

#[test]
fn editing_visuals_in_midair_keeps_controller_history_and_rebinds_support()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    let (map, id) = character_map(Default::default())?;
    let mut s = GameProfile::new()?.start(&map, Default::default())?;
    for _ in 0..10 {
        s.step()?;
    }
    s.input_key(" ", true);
    s.step()?;
    s.input_key(" ", false);
    for _ in 0..4 {
        s.step()?;
    }
    let mut edited = map.clone();
    let mut components = map.scene.components(id).unwrap().clone();
    components.insert(
        "Appearance".into(),
        Inspection::collect(&Appearance {
            yaw: 30,
            ..Default::default()
        })
        .stored,
    );
    edited.set_components(id, components)?;
    let mut next = s.migrate(&map, &edited, Default::default(), Default::default())?;
    let state = |session: &Session| {
        session
            .runtime
            .app
            .world
            .get::<CharacterMotor>(session.entity(id).unwrap())
            .unwrap()
            .status
            .unwrap()
    };
    assert_eq!(state(&next), state(&s));
    for _ in 0..55 {
        s.step()?;
        next.step()?;
        assert_eq!(next.position(id), s.position(id));
        assert_eq!(state(&next), state(&s));
    }
    let actor = next.entity(id).unwrap();
    let support = next
        .runtime
        .app
        .world
        .get::<xrack_game::physics::Grounding>(actor)
        .unwrap()
        .support
        .unwrap();
    assert!(
        next.runtime
            .app
            .world
            .has::<xrack_game::physics::GroundSurface>(support)
    );
    assert!(!s.runtime.app.world.contains(support));
    assert_eq!(
        next.runtime.app.world.get::<Appearance>(actor).unwrap().yaw,
        30
    );
    Ok(())
}

#[test]
fn changing_the_scene_during_a_contact_rebinds_members_and_delivers_a_pending_exit()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::physics::{Area2D, AreaEvent2D, AreaPhase, Collider2D};
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [10; 2])?;
    let observer = map.place("zone", [180, 120])?;
    let body = map.place("actor", [185, 120])?;
    map.set_components(
        observer,
        [(
            "Area2D".into(),
            Inspection::collect(&Area2D::default()).stored,
        )]
        .into(),
    )?;
    map.set_components(
        body,
        [(
            "Collider2D".into(),
            Inspection::collect(&Collider2D::default()).stored,
        )]
        .into(),
    )?;
    let mut s = profile.start(&map, Default::default())?;
    s.step()?;
    let mut changed = map.clone();
    changed.remove(body);
    let mut next = s.migrate(&map, &changed, Default::default(), Default::default())?;
    let mut loaded = next.fork(&changed)?;
    for session in [&mut next, &mut loaded] {
        session.step()?;
        let events = session.runtime.app.world.current_events::<AreaEvent2D>();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].target.id, body);
        assert_eq!(events[0].phase, AreaPhase::Exited);
        assert!(!session.runtime.app.world.contains(events[0].target.entity));
        session.step()?;
        assert!(
            session
                .runtime
                .app
                .world
                .current_events::<AreaEvent2D>()
                .is_empty()
        );
    }
    Ok(())
}

#[test]
fn xr_spawner_creates_a_complete_tree_and_recycles_after_restore()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let root = map.place("gate", [500, 300])?;
    let sensor = map.place("sensor", [525, 300])?;
    let lamp = map.place("lamp", [535, 300])?;
    map.reparent(sensor, Some(root))?;
    map.reparent(lamp, Some(sensor))?;
    let owner = map.place("switch", [100, 100])?;
    let source = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
            callback spawn-tree(x:int,y:int);
            callback recycle-tree();
            public function tick(frame:int,hp:int) {
                if frame == 1 {root.spawn-tree(1000,500);}
                if frame == 3 {root.recycle-tree();}
            }
        }"#
        .into(),
        ..Default::default()
    };
    let spawner = TreeSpawner::new(root);
    map.set_components(
        owner,
        [
            (
                "TreeSpawner".to_owned(),
                Inspection::collect(&spawner).stored,
            ),
            (logic::NAME.to_owned(), Inspection::collect(&source).stored),
        ]
        .into(),
    )?;
    let mut session = profile.start(&map, Default::default())?;
    session.step()?;
    let copy = session.spawned_tree(owner).unwrap();
    let keys = session.scene.subtree_ids(copy)?;
    assert_eq!(keys.len(), 3);
    assert_eq!(session.prototype(keys[1]), Some(sensor));
    assert_eq!(session.prototype(keys[2]), Some(lamp));
    assert!(session.retire(keys[1]).is_err());
    let mut restored = session.fork(&map)?;
    for play in [&mut session, &mut restored] {
        assert_eq!(play.spawned_tree(owner), Some(copy));
        play.step()?;
        play.step()?;
        assert_eq!(play.spawned_tree(owner), None);
        assert!(keys.iter().all(|&id| play.entity(id).is_none()));
        assert_eq!(play.scene.subtree_ids(root)?, [root, sensor, lamp]);
    }
    Ok(())
}

#[test]
fn portable_actor_contract_checks_capabilities_inside_read_only_source() {
    use crate::logic::script::Script;
    let source = |s: &str| {
        format!(
            "export component ActorLogic inherits Object {{public function tick(frame:int,hp:int){{{s}}}}}"
        )
    };
    assert!(Script::parse(&source("for i in [1,2] { root.undeclared(); }")).is_err());
    assert!(
        Script::parse(&source(
            "let a = [1,2]; for x in a {for y in a { let z=x+y; }}"
        ))
        .is_ok()
    );
    let hostile = format!(
        "let a=[{}1]; for x in a {{ for y in a {{ let k=x+y; }} }}",
        "1,".repeat(120)
    );
    assert!(Script::parse(&source(&hostile)).is_err());
    assert!(Script::parse(&source("let v = root.read-int(\"Object\",\"value\");")).is_err());
    assert!(Script::parse(&source("let v = @image-url(\"image.png\");")).is_err());
    assert!(Script::parse(&source("").replace("frame:int", "frame:bool")).is_err());
}

#[test]
fn pending_ready_is_durable_exactly_once_after_tree_checkout()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let door = map.place("door", [400, 520])?;
    let lamp = map.place("lamp", [410, 520])?;
    map.reparent(lamp, Some(door))?;
    let script = logic::ActorSource {
        source: r#"export component ActorLogic inherits Object {
        callback turn-by(degrees:int)->int;
        public function tick(frame:int,hp:int) {}
        signal ready(id:int);
        on root.ready(id) => {let angle=root.turn-by(11);}
    }"#
        .into(),
        ..Default::default()
    };
    for key in [door, lamp] {
        map.set_components(
            key,
            [
                (
                    "Appearance".to_owned(),
                    Inspection::collect(&Appearance::default()).stored,
                ),
                ("XRack".to_owned(), Inspection::collect(&script).stored),
            ]
            .into(),
        )?;
    }
    let mut s = profile.start(&map, Default::default())?;
    let instance = s.spawn_tree_at(door, [1500, 600])?;
    let keys = s.scene.subtree_ids(instance)?;
    let mut save = s.checkpoint(&map)?;
    assert_eq!(save.pending_activation(), keys.as_slice());
    assert!(
        save.set_pending_activation(vec![instance, instance])
            .is_err()
    );
    assert!(save.set_pending_activation(vec![u32::MAX]).is_err());
    let save = SceneSave::decode(&save.encode()?)?;
    let mut restored = profile.restore(&map, &save, Default::default())?;
    for session in [&mut s, &mut restored] {
        session.step()?;
        assert!(session.checkpoint(&map)?.pending_activation().is_empty());
        session.step()?;
        for &key in &keys {
            let e = session.entity(key).unwrap();
            assert_eq!(
                session.runtime.app.world.get::<Appearance>(e).unwrap().yaw,
                11
            );
        }
        let transient = session.spawn_tree_at(door, [2000, 700])?;
        session.retire(transient)?;
        assert!(session.checkpoint(&map)?.pending_activation().is_empty());
    }
    assert_eq!(
        restored.checkpoint(&map)?.state_digest()?,
        s.checkpoint(&map)?.state_digest()?
    );
    Ok(())
}

#[test]
fn summons_keep_their_owner_and_restore_children_before_retirement()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let shard = map.place("shard", [200, 200])?;
    let enemy = map.place("enemy", [300, 200])?;
    let tower = map.place("tower", [500, 100])?;
    for (id, prototype, frame) in [(tower, enemy, 1), (enemy, shard, 2)] {
        let script = logic::ActorSource {
            source: format!(
                r#"export component ActorLogic inherits Object {{
            callback spawn-tree(x:int,y:int);
            public function tick(frame:int,hp:int) {{
                if frame == {frame} {{root.spawn-tree(300,400);}}
            }}
        }}"#
            ),
            ..Default::default()
        };
        map.set_components(
            id,
            [
                (
                    "TreeSpawner".to_owned(),
                    Inspection::collect(&TreeSpawner::new(prototype)).stored,
                ),
                (logic::NAME.to_owned(), Inspection::collect(&script).stored),
            ]
            .into(),
        )?;
    }
    let mut game = profile.start(&map, Default::default())?;
    game.step()?;
    let parent = game.spawned_trees(tower)[0];
    let id = parent.root().id().unwrap();
    game.step()?;
    let child = game.spawned_trees(id)[0];
    assert_eq!(child.owner().id(), Some(id));
    let mut play = game.fork(&map)?;
    assert!(play.recycle_tree(parent).is_err());
    assert!(play.resolve_tree(child).is_some());
    assert_eq!(play.recycle_tree(child)?, shard);
    assert_eq!(play.recycle_tree(parent)?, enemy);
    assert!(play.resolve_tree(child).is_none());
    assert!(play.resolve_tree(parent).is_none());
    Ok(())
}

#[test]
fn wave_batch_is_atomic_and_matches_scalar_sessions() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Instant;
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([64, 64], [100, 100])?;
    let body = map.place("enemy", [100, 100])?;
    let weapon = map.place("sword", [110, 110])?;
    map.reparent(weapon, Some(body))?;
    let mut play = profile.start(&map, Default::default())?;
    let digest = play.checkpoint(&map)?.state_digest()?;
    assert!(
        play.spawn_trees_at(body, &[[100, 100], [u32::MAX, 100]])
            .is_err()
    );
    assert!(play.spawn_trees_at(body, &[[100, 100]; 65]).is_err());
    assert_eq!(play.checkpoint(&map)?.state_digest()?, digest);
    let at = (0..20).map(|i| [200 + i * 100, 200]).collect::<Vec<_>>();
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..9 {
        let mut results = Vec::new();
        for k in [round % 2, 1 - round % 2] {
            let mut s = profile.start(&map, Default::default())?;
            let start = Instant::now();
            let roots = if k == 0 {
                at.iter()
                    .map(|&p| s.spawn_tree_at(body, p))
                    .collect::<io::Result<Vec<_>>>()?
            } else {
                s.spawn_trees_at(body, &at)?
            };
            let create = start.elapsed();
            let active = s.checkpoint(&map)?.state_digest()?;
            assert!(s.retire_trees(&[roots[0], roots[0]]).is_err());
            assert_eq!(s.checkpoint(&map)?.state_digest()?, active);
            let start = Instant::now();
            if k == 0 {
                for &id in &roots {
                    s.retire(id)?;
                }
            } else {
                s.retire_trees(&roots)?;
            }
            let retire = start.elapsed();
            if round > 0 {
                samples[k].push((create.as_nanos(), retire.as_nanos()));
            }
            results.push((roots, active, s.checkpoint(&map)?.state_digest()?));
        }
        assert_eq!(results[0], results[1]);
    }
    for (name, values) in ["scalar", "batch"].into_iter().zip(samples) {
        let mut create = values.iter().map(|p| p.0).collect::<Vec<_>>();
        let mut retire = values.iter().map(|p| p.1).collect::<Vec<_>>();
        create.sort();
        retire.sort();
        eprintln!(
            "wave20 {name} median create_ns={} retire_ns={}",
            (create[3] + create[4]) / 2,
            (retire[3] + retire[4]) / 2
        );
    }
    Ok(())
}

#[test]
fn kit_skills_replay_and_restore_a_pending_cast_with_the_same_target()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{
        abilities,
        activity::InputActions,
        brain::PendingCast,
        campaign::{GameSettings, catalog},
    };
    let mut profile = GameProfile::new()?;
    let settings = GameSettings {
        resources: serde_json::from_str(
            r#"{
        "kit::ward":{"kind":"effect","operation":"shield","power":6,"duration":"800ms"},
        "kit::boost":{"kind":"effect","operation":"empower","power":3,"duration":"600ms"},
        "kit::slash":{"kind":"ability","damage":12,"cooldown":"1s","range":2},
        "kit::bash":{"kind":"ability","damage":5,"cooldown":"400ms","windup":"60ms","range":10,"cost":4,"effects":["kit::ward","kit::boost"]},
        "kit::ai":{"kind":"behavior","team":1,"sight":12,"leash":16,"speed":4},
        "kit::guard":{"kind":"enemy","health":96,"abilities":["kit::slash","kit::bash"],"behavior":"kit::ai"}
    }"#,
        )?,
        ..Default::default()
    };
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let guard = map.place("guard", [1200, 500])?;
    let hero = map.place("hero", [1300, 500])?;
    let mut data = xrack_ecs::ComponentData::new();
    catalog::materialize_enemy(
        &settings.resources,
        "kit::guard",
        TICKS_PER_SECOND,
        &mut data,
    )?;
    map.set_components(guard, data)?;
    map.set_components(
        hero,
        [
            (
                "Attributes".into(),
                Inspection::collect(&Attributes::default()).stored,
            ),
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
        ]
        .into(),
    )?;
    profile.configure_settings(&Default::default(), settings)?;
    let mut game = profile.start(&map, Default::default())?;
    game.record_actions("arena")?;
    assert!(game.cast_slot(guard, 2, hero).is_err());
    game.cast_slot(guard, 1, hero)?;
    assert!(game.cast_slot(guard, 0, hero).is_err());
    game.step()?;
    let id = game.entity(guard).unwrap();
    assert_eq!(
        game.runtime.app.world.get::<PendingCast>(id).unwrap().slot,
        1
    );
    let mut copy = game.fork(&map)?;
    for _ in 0..3 {
        game.step()?;
        copy.step()?;
    }
    let tape = game.finish_recording()?;
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("arena", tape)?;
    for _ in 0..4 {
        replay.step()?;
    }
    let restored = game.fork(&map)?;
    for session in [&game, &copy, &replay, &restored] {
        let world = &session.runtime.app.world;
        let actor = session.entity(guard).unwrap();
        let victim = session.entity(hero).unwrap();
        let stats = world.get::<Vitals>(actor).unwrap();
        assert_eq!(
            (stats.mana, stats.shield.amount, stats.power.amount),
            (96, 6, 3)
        );
        assert_eq!(abilities::remaining(world, actor, 1), Ok(20));
        assert_eq!(world.get::<Vitals>(victim).unwrap().health, 97);
    }
    Ok(())
}

#[test]
fn actor_command_selects_a_secondary_skill_and_receives_one_release_event()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::campaign::catalog;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let caster = map.place("caster", [500, 500])?;
    let target = map.place("target", [600, 500])?;
    assert_eq!(target, 2);
    let resources: catalog::Catalog = serde_json::from_str(
        r#"{
        "hit":{"kind":"ability","damage":9,"cooldown":"1s"},
        "zap":{"kind":"ability","damage":22,"cooldown":"2s","cost":10},
        "mage":{"kind":"enemy","health":120,"abilities":["hit","zap"]}
    }"#,
    )?;
    let mut data = xrack_ecs::ComponentData::new();
    catalog::materialize_enemy(&resources, "mage", TICKS_PER_SECOND, &mut data)?;
    let script = logic::ActorSource {
        source: r#"
        export struct EntityRef { id: int }
        export component ActorLogic inherits Object {
            callback cast-slot(slot: int, target: EntityRef);
            signal ability-cast(slot:int);
            callback turn-by(degrees:int) -> int;
            on root.ability-cast(slot) => { let yaw = root.turn-by(slot + 1); }
            public function tick(frame:int,hp:int) {
                if frame == 1 {root.cast-slot(1,EntityRef {id:2});}
            }
        }
        "#
        .into(),
        ..Default::default()
    };
    data.insert(logic::NAME.into(), Inspection::collect(&script).stored);
    data.insert(
        "Appearance".into(),
        Inspection::collect(&Appearance::default()).stored,
    );
    map.set_components(caster, data)?;
    map.set_components(
        target,
        [(
            "Attributes".into(),
            Inspection::collect(&Attributes::default()).stored,
        )]
        .into(),
    )?;
    let mut game = GameProfile::new()?.start(&map, Default::default())?;
    for _ in 0..6 {
        game.step()?;
    }
    let world = &game.runtime.app.world;
    let caster = game.entity(caster).unwrap();
    assert_eq!(
        world
            .get::<Vitals>(game.entity(target).unwrap())
            .unwrap()
            .health,
        80
    );
    assert_eq!(world.get::<Vitals>(caster).unwrap().mana, 90);
    assert_eq!(world.get::<Appearance>(caster).unwrap().yaw, 2);
    Ok(())
}

#[test]
fn launched_skill_and_active_burn_survive_checkpoint_without_duplicate_hits()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::campaign::catalog;
    let config: catalog::Catalog = serde_json::from_str(
        r#"{
        "orb":{"kind":"ability","damage":10,"range":15,"cost":8,"cooldown":"2s","delivery":{"projectile_speed":5,"radius":2,"tick_damage":5,"interval":"100ms","duration":"500ms"}},
        "mage":{"kind":"enemy","health":80,"ability":"orb"}
    }"#,
    )?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let source = map.place("mage", [800, 500])?;
    let target = map.place("target", [1200, 500])?;
    let mut data = xrack_ecs::ComponentData::new();
    catalog::materialize_enemy(&config, "mage", TICKS_PER_SECOND, &mut data)?;
    data.insert(
        "AbilityControl".into(),
        Inspection::collect(&AbilityControl::default()).stored,
    );
    map.set_components(source, data)?;
    map.set_components(
        target,
        [(
            "Attributes".into(),
            Inspection::collect(&Attributes::default()).stored,
        )]
        .into(),
    )?;
    let profile = GameProfile::new()?;
    let mut game = profile.start(&map, Default::default())?;
    game.cast_slot(source, 0, target)?;
    for _ in 0..10 {
        game.step()?;
    }
    let mut flying = game.fork(&map)?;
    for session in [&game, &flying] {
        let mut visuals = Vec::new();
        session.visit_projectiles(0, 0, |effect, point| {
            assert_eq!(effect.layers.len(), 1);
            visuals.push(point);
        });
        assert_eq!(visuals.len(), 1);
        session.visit_projectiles(0, 8192, |_, _| panic!("particle budget exhausted"));
    }
    let health = |s: &Session| {
        s.runtime
            .app
            .world
            .get::<Vitals>(s.entity(target).unwrap())
            .unwrap()
            .health
    };
    assert_eq!(health(&flying), 100);
    for _ in 0..38 {
        game.step()?;
        flying.step()?;
        assert_eq!(health(&game), health(&flying));
    }
    assert_eq!(health(&game), 89);
    game.visit_projectiles(0, 0, |_, _| panic!("projectile outlived impact"));
    let mut burning = game.fork(&map)?;
    for _ in 0..30 {
        game.step()?;
        burning.step()?;
        flying.step()?;
        assert_eq!(health(&game), health(&burning));
        assert_eq!(health(&game), health(&flying));
    }
    assert_eq!(health(&game), 77);
    Ok(())
}

#[test]
fn animated_attack_saved_before_and_after_hit_replays_once()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::Inspection;
    use xrack_game::{activity::InputActions, campaign::catalog, melee};
    let resources: catalog::Catalog = serde_json::from_str(
        r#"{
        "cut":{"kind":"ability","damage":13,"cost":5,"range":3,"cooldown":"1s",
            "attack":{"clip":"Cut","socket":"BladeGrip","fps":50,"hit_frame":3,"hit_end":5,"radius_cm":8,"stagger":"120ms",
                "combo":{"open":3,"close":5,"next":"back"},
                "samples":[{"frame":0,"grip":[0,100,0],"tip":[0,100,-160]},
                {"frame":3,"grip":[0,100,-10],"tip":[0,100,-180],"root":[0,-24]},
                {"frame":7,"grip":[0,100,0],"tip":[0,100,-180],"root":[0,-40]}]}},
        "back":{"kind":"ability","damage":11,"cooldown":"500ms","range":3},
        "fighter":{"kind":"enemy","health":100,"abilities":["cut","back"]}
    }"#,
    )?;
    catalog::validate(&resources)?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let a = map.place("spawn", [1000, 500])?;
    let b = map.place("target", [1200, 500])?;
    let mut data = xrack_ecs::ComponentData::new();
    catalog::materialize_enemy(&resources, "fighter", TICKS_PER_SECOND, &mut data)?;
    data.insert(
        "InputActions".into(),
        Inspection::collect(&InputActions::default()).stored,
    );
    data.insert(
        "Animator".into(),
        Inspection::collect(&Animator::default()).stored,
    );
    map.set_components(a, data)?;
    map.set_components(
        b,
        [(
            "Attributes".into(),
            Inspection::collect(&Attributes::default()).stored,
        )]
        .into(),
    )?;
    let profile = GameProfile::new()?;
    let mut game = profile.start(&map, Default::default())?;
    let hp = |s: &Session| {
        s.runtime
            .app
            .world
            .get::<Vitals>(s.entity(b).unwrap())
            .unwrap()
            .health
    };
    let hand = |s: &Session| melee::socket(&s.runtime.app.world, s.entity(a).unwrap(), "BladeGrip");
    game.record_actions("duel")?;
    game.cast_slot(a, 0, b)?;
    game.step()?;
    game.step()?;
    assert!(game.cast_slot(a, 1, b).is_err());
    let mut before = game.fork(&map)?;
    assert_eq!(hand(&game), hand(&before));
    assert!(hand(&before).is_some());
    for s in [&mut game, &mut before] {
        s.step()?;
        assert_eq!(hp(s), 100);
        s.step()?;
        assert_eq!(hp(s), 89);
        assert!(melee::staggered(&s.runtime.app.world, s.entity(b).unwrap()));
        assert_eq!(
            s.runtime.app.world.current_events::<melee::Contact>()[0].frame,
            3
        );
        s.cast_slot(a, 1, b)?;
        s.step()?;
    }
    let mut after = game.fork(&map)?;
    let mut edited = map.clone();
    edited.place("unrelated", [300, 300])?;
    let mut migrated = game.migrate(&map, &edited, Default::default(), Default::default())?;
    for s in [&mut game, &mut before, &mut after, &mut migrated] {
        let entity = s.entity(a).unwrap();
        assert_eq!(
            s.runtime.app.world.get::<Swing>(entity).unwrap().queued,
            Some(1)
        );
        for _ in 0..8 {
            s.step()?;
        }
        assert_eq!(hp(s), 80);
        assert!(!s.runtime.app.world.has::<Swing>(entity));
        assert!(!melee::staggered(
            &s.runtime.app.world,
            s.entity(b).unwrap()
        ));
        let start = map.map_position(&map.objects[0], 0.);
        assert!((s.position(a).unwrap()[0] - start[0] - 0.40).abs() < 1e-6);
    }
    let tape = game.finish_recording()?;
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("duel", tape)?;
    for _ in 0..13 {
        replay.step()?;
    }
    assert_eq!(hp(&replay), 80);
    assert_eq!(
        replay.checkpoint(&map)?.state_digest()?,
        game.checkpoint(&map)?.state_digest()?
    );
    Ok(())
}
