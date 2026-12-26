use super::*;
use xrack_game::{
    animation::{MotionPlayback, PlaybackMode, Player},
    groups::{Delivery, GroupMessage, Groups},
};
const SCRIPT: &str = include_str!("../samples/group-motion.xr");

type Test = Result<(), Box<dyn std::error::Error>>;

fn crew(
    profile: &studio::GameProfile,
    script: &str,
) -> Result<WorldMap, Box<dyn std::error::Error>> {
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let source = studio::logic::ActorSource {
        source: script.into(),
        ..Default::default()
    };
    for i in 0..2 {
        let id = map.place("actor", [128 + i * 32, 128])?;
        let mut data = xrack_ecs::ComponentData::new();
        for name in ["XRack", "Groups", "MotionPlayback", "InputActions"] {
            profile.attach_data(&mut data, name)?;
        }
        data.insert("XRack".into(), Inspection::collect(&source).stored);
        map.set_components(id, data)?;
    }
    map.reparent(1, Some(2))?;
    Ok(WorldMap::from_scene(&map.to_scene()?)?)
}

#[test]
fn shared_actors_receive_queued_signals_after_restore_and_drive_a_real_graph() -> Test {
    let profile = studio::GameProfile::new()?;
    let map = crew(&profile, SCRIPT)?;
    let mut s = profile.start(&map, Default::default())?;
    assert_eq!(s.group_members("crew"), [2, 1]);
    for tick in 1..=4 {
        let save = xrack_game::save::SceneSave::decode(&s.checkpoint(&map)?.encode()?)?;
        let mut copy = profile.restore(&map, &save, Default::default())?;
        s.step()?;
        copy.step()?;
        assert_eq!(
            copy.checkpoint(&map)?.state_digest()?,
            s.checkpoint(&map)?.state_digest()?
        );
        let messages = s.runtime.app.world.current_events::<GroupMessage>();
        if tick == 1 {
            assert_eq!(messages.len(), 2);
            for id in [1, 2] {
                assert_eq!(s.actors.get(id).unwrap().pose, Some((1, 102)));
                let e = s.entity(id).unwrap();
                assert_eq!(
                    s.runtime.app.world.get::<MotionPlayback>(e).unwrap().mode,
                    PlaybackMode::Travel
                );
            }
            s.notify_group(1, "crew", 3, Delivery::Reverse)?;
            s.notify_group(1, "crew", 99, Delivery::Forward)?;
        } else if tick == 2 {
            assert_eq!(messages.len(), 4);
            for id in [1, 2] {
                let output = s.actors.get(id).unwrap();
                assert_eq!(output.pose, Some((3, 102)));
                assert_eq!(output.tilt, Some((4, 0)));
                assert_eq!(
                    s.runtime
                        .app
                        .world
                        .get::<Player>(s.entity(id).unwrap())
                        .unwrap()
                        .node,
                    4
                );
            }
        } else if tick == 3 {
            assert_eq!(s.actors.get(1).unwrap().tilt, Some((0, -1)));
            s.runtime
                .app
                .world
                .get_mut::<Groups>(s.entity(1).unwrap())
                .unwrap()
                .leave("crew");
            s.notify_group(1, "crew", 0, Delivery::Forward)?;
        } else {
            assert_eq!(s.group_members("crew"), [2]);
            assert_eq!(s.actors.get(1).unwrap().pose, None);
            assert_eq!(s.actors.get(2).unwrap().pose, Some((4, 101)));
        }
    }
    Ok(())
}

#[test]
fn reverse_and_forward_delivery_preserve_shared_receiver_and_local_state() -> Test {
    let script = r#"export component ActorLogic inherits Object {
        private property <int> count: 0;
        callback via-skill-target-turn-by(degrees: int) -> int;
        callback join-group(name:string) -> bool;
        callback notify-group-unique(name:string,value:int);
        signal group-message(name:string,value:int);
        signal pose(yaw:int,scale:int);
        signal tilt(pitch:int,roll:int);
        public function tick(frame:int,hp:int) {
            if frame == 0 {let joined = root.join-group("crew");}
            root.count += 1;
        }
        on root.group-message(name,value) => {
            let n = root.via-skill-target-turn-by(value);
            if value == 10 {
                root.pose.emit(n,100 + root.count);
                root.notify-group-unique(name,1);
            } else {
                root.tilt.emit(n,root.count);
            }
        }
    }"#;
    let profile = studio::GameProfile::new()?;
    let mut map = crew(&profile, script)?;
    let target = map.place("dial", [200, 200])?;
    map.set_components(
        target,
        [(
            "Appearance".into(),
            Inspection::collect(&Appearance::default()).stored,
        )]
        .into(),
    )?;
    for id in [1, 2] {
        let mut data = map.scene.components(id).unwrap().clone();
        profile.attach_data(&mut data, "Skill")?;
        data.get_mut("Skill")
            .unwrap()
            .insert("target".into(), target.to_string());
        map.set_components(id, data)?;
    }
    let mut s = profile.start(&map, Default::default())?;
    s.notify_group(1, "crew", 10, Delivery::Forward)?;
    s.notify_group(1, "crew", 2, Delivery::Reverse)?;
    s.step()?;
    let a = s.actors.get(1).unwrap();
    let b = s.actors.get(2).unwrap();
    assert_eq!((a.pose, b.pose), (Some((20, 102)), Some((10, 102))));
    assert_eq!((a.tilt, b.tilt), (Some((22, 2)), Some((24, 2))));
    s.step()?;
    assert_eq!(s.actors.get(1).unwrap().tilt, Some((26, 3)));
    assert_eq!(s.actors.get(2).unwrap().tilt, Some((25, 3)));
    Ok(())
}

#[test]
fn group_calls_and_motion_signals_match_in_interpreted_and_generated_actors() -> Test {
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(
        &studio::logic::source::Projection::for_editor(SCRIPT)?,
        &profile,
    )?;
    let doc = xrack_compiler::parse_document(SCRIPT, "groups.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "groups.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = group_motion_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let trace = a.clone();
    native.on_join_group(move |name| {
        trace.borrow_mut().push(Value::String(name));
        true
    });
    let trace = a.clone();
    native.on_notify_group_unique(move |name, value| {
        trace
            .borrow_mut()
            .extend([Value::String(name), Value::Int(value)])
    });
    native.on_group_size(|_| 2);
    let trace = a.clone();
    native.on_travel_motion(move |state, reset| {
        trace
            .borrow_mut()
            .extend([Value::Int(state), Value::Bool(reset)])
    });
    let trace = a.clone();
    native.on_release_motion(move || trace.borrow_mut().push(Value::Int(-1)));
    let trace = a.clone();
    let _pose = native
        .pose()
        .connect(move |&(a, b)| trace.borrow_mut().extend([Value::Int(a), Value::Int(b)]));
    let trace = a.clone();
    let _tilt = native
        .tilt()
        .connect(move |&(a, b)| trace.borrow_mut().extend([Value::Int(a), Value::Int(b)]));
    for name in [
        "join-group",
        "group-size",
        "notify-group-unique",
        "travel-motion",
        "release-motion",
    ] {
        let trace = b.clone();
        live.on_mut(name, move |args| {
            if name == "group-size" {
                return Ok(Some(Value::Int(2)));
            }
            if name == "release-motion" {
                trace.borrow_mut().push(Value::Int(-1));
            }
            trace.borrow_mut().extend_from_slice(args);
            Ok((name == "join-group").then_some(Value::Bool(true)))
        })?;
    }
    let trace = b.clone();
    let _p = live.connect("pose", move |args| {
        trace.borrow_mut().extend_from_slice(args)
    })?;
    let trace = b.clone();
    let _t = live.connect("tilt", move |args| {
        trace.borrow_mut().extend_from_slice(args)
    })?;
    native.invoke_tick(0, 100);
    live.invoke("tick", &[Value::Int(0), Value::Int(100)])?;
    for (name, state) in [("other", 10), ("crew", 4), ("crew", 0)] {
        native.emit_group_message(name.into(), state);
        live.emit_signal(
            "group-message",
            &[Value::String(name.into()), Value::Int(state)],
        )?;
    }
    native.emit_motion_arrived(4, true);
    live.emit_signal("motion-arrived", &[Value::Int(4), Value::Bool(true)])?;
    native.emit_motion_rejected(99);
    live.emit_signal("motion-rejected", &[Value::Int(99)])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [
            Value::String("crew".into()),
            Value::String("crew".into()),
            Value::Int(4),
            Value::Int(1),
            Value::Int(102),
            Value::Int(4),
            Value::Bool(true),
            Value::Int(2),
            Value::Int(102),
            Value::Int(-1),
            Value::Int(4),
            Value::Int(10),
            Value::Int(0),
            Value::Int(-1)
        ]
    );
    Ok(())
}

#[test]
fn recording_replays_external_notifications_and_manual_motion_commands() -> Test {
    let profile = studio::GameProfile::new()?;
    let map = crew(&profile, SCRIPT)?;
    let mut s = profile.start(&map, Default::default())?;
    s.record_actions("crew")?;
    s.start_motion(1, 2, true)?;
    s.step()?;
    s.travel_motion(1, 3, true)?;
    s.notify_group(1, "crew", 4, Delivery::Reverse)?;
    s.step()?;
    s.release_motion(2)?;
    for _ in 0..6 {
        s.step()?;
    }
    let recording = s.finish_recording()?;
    assert_eq!(recording.commands(), 4);
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("groups.xrreplay");
    recording.write(&file)?;
    let tape = std::sync::Arc::new(studio::play::ActionReplay::read(&file)?);
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("crew", tape)?;
    assert!(replay.release_motion(1).is_err());
    assert!(
        replay
            .notify_group(1, "crew", 0, Delivery::Forward)
            .is_err()
    );
    for _ in 0..8 {
        replay.step()?;
    }
    assert!(!replay.is_replaying());
    for id in [1, 2] {
        let player = |s: &Session| {
            s.runtime
                .app
                .world
                .get::<Player>(s.entity(id).unwrap())
                .unwrap()
                .clone()
        };
        assert_eq!(player(&s), player(&replay));
        assert_eq!(s.actors.get(id), replay.actors.get(id));
    }
    Ok(())
}

#[test]
fn checkpoint_owners_can_restore_constant_reads_without_exposing_private_fields() -> Test {
    let text = r#"export component ActorLogic inherits Object {
        private property <int> hidden: 4;
        private property <vector3d> anchor: Vector3D.new(1.0, 2.0, 3.0);
        signal pose(yaw:int,scale:int);
        public function tick(frame:int,hp:int) {
            root.pose.emit(root.hidden + frame, 100);
        }
    }"#;
    let doc = xrack_compiler::parse_document(text, "private.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_host_storage(
        &doc,
        "private.xr",
        Some(&[]),
        "ActorLogic",
        &["hidden", "anchor"],
    )?;
    let program = xrack_interpreter::Program::from_module(&module)?;
    let (instance, slots) = program.create_with_storage("ActorLogic", &["hidden", "anchor"])?;
    assert!(instance.get("hidden").is_err());
    assert!(instance.set("hidden", Value::Int(99)).is_err());
    assert!(instance.get("anchor").is_err());
    assert_eq!(slots[0].capture()?, Value::Int(4));
    slots[0].restore(Value::Int(19))?;
    assert!(slots[1].restore(Value::Int(19)).is_err());
    let value = Rc::new(Cell::new(-1));
    let out = value.clone();
    let _watch = instance.connect("pose", move |args| {
        if let [Value::Int(yaw), _] = args {
            out.set(*yaw);
        }
    })?;
    instance.invoke("tick", &[Value::Int(3), Value::Int(100)])?;
    assert_eq!(value.get(), 22);
    Ok(())
}

#[test]
fn restored_travel_crosses_a_full_machine_and_reports_arrival_exactly_once() -> Test {
    use xrack_game::{
        animation::{MotionResult, Pose},
        graph::{
            Guard, MotionGraph, NodeKind, Wire,
            motion::{MAX_STATES, MAX_TRANSITIONS, MotionSet},
        },
        save::SceneSave,
    };
    let mut machine = MotionGraph {
        graph: Default::default(),
    };
    for i in 0..MAX_STATES {
        machine.graph.add(
            NodeKind::State {
                pose: Pose::Idle,
                clip: format!("Rest{i}"),
                repeat: true,
            },
            0,
            0,
        )?;
    }
    for i in 0..MAX_STATES {
        for j in 1..=MAX_TRANSITIONS / MAX_STATES {
            machine.graph.wires.push(Wire {
                from: (i + 1) as u32,
                to: ((i + j) % MAX_STATES + 1) as u32,
                guard: Guard::On(Pose::Fallen),
                blend: 1,
                ..Default::default()
            });
        }
    }
    machine.graph.arrange();
    let goal = MAX_STATES as u32;
    let expected = machine.travel_path(1, goal)?.unwrap();
    assert_eq!(expected.len(), 64);
    let asset = MotionSet::from_graph("Hero".into(), &machine.graph)?;
    let machine = MotionSet::decode(&asset.encode()?)?.compile()?;
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([16; 2], [8; 2])?;
    let id = map.place("actor", [16; 2])?;
    let mut data = xrack_ecs::ComponentData::default();
    profile.attach_data(&mut data, "MotionPlayback")?;
    data.insert("MotionGraph".into(), Inspection::collect(&machine).stored);
    map.set_components(id, data)?;
    let map = WorldMap::from_scene(&map.to_scene()?)?;
    let mut session = profile.start(&map, Default::default())?;
    session.travel_motion(id, goal, true)?;
    let mut observed = Vec::new();
    let mut arrivals = Vec::new();
    for tick in 1..=135 {
        if tick == 50 {
            let save = SceneSave::decode(&session.checkpoint(&map)?.encode()?)?;
            session = profile.restore(&map, &save, Default::default())?;
        }
        session.step()?;
        let world = &session.runtime.app.world;
        let e = session.entity(id).unwrap();
        let node = world.get::<Player>(e).unwrap().node;
        if observed.last() != Some(&node) {
            observed.push(node);
        }
        for result in world.current_events::<MotionResult>() {
            assert_eq!(
                *result,
                MotionResult::Arrived {
                    entity: e,
                    target: goal,
                    teleported: false
                }
            );
            arrivals.push(tick);
        }
    }
    assert_eq!(observed, expected);
    assert_eq!(arrivals, [127]);
    Ok(())
}

#[test]
fn subtree_ticks_keep_the_last_pose_between_steps_and_after_restore() -> Test {
    let profile = studio::GameProfile::new()?;
    let mut map = crew(
        &profile,
        r#"export component ActorLogic inherits Object {
        signal tilt(pitch: int, roll: int);
        public function tick(frame: int, hp: int) {root.tilt.emit(frame,0);}
    }"#,
    )?;
    let mut data = map.scene.components(2).unwrap().clone();
    profile.attach_data(&mut data, "TimeDomain")?;
    data.get_mut("TimeDomain")
        .unwrap()
        .insert("percent".into(), "50".into());
    map.set_components(2, data)?;
    let mut live = profile.start(&map, Default::default())?;
    for step in 1..=6 {
        live.step()?;
        for id in [1, 2] {
            assert_eq!(
                live.actors.get(id).unwrap().tilt,
                Some((step / 2, 0)),
                "step {step} actor {id}"
            );
        }
        if step == 3 {
            let save = live.checkpoint(&map)?;
            live = profile.restore(&map, &save, Default::default())?;
            assert_eq!(live.actors.get(1).unwrap().tilt, Some((1, 0)));
        }
    }
    Ok(())
}

#[test]
fn accelerated_domain_executes_each_script_tick_once() -> Test {
    let profile = studio::GameProfile::new()?;
    let mut map = crew(
        &profile,
        r#"export component ActorLogic inherits Object {
        private property <int> calls: 0;
        signal tilt(pitch:int,roll:int);
        public function tick(frame:int,hp:int) {root.calls+=1;root.tilt.emit(frame,root.calls);}
    }"#,
    )?;
    let mut data = map.scene.components(2).unwrap().clone();
    profile.attach_data(&mut data, "TimeDomain")?;
    data.get_mut("TimeDomain")
        .unwrap()
        .insert("percent".into(), "250".into());
    map.set_components(2, data)?;
    let mut live = profile.start(&map, Default::default())?;
    for frame in [2, 5, 7, 10] {
        live.step()?;
        for id in [1, 2] {
            assert_eq!(live.actors.get(id).unwrap().tilt, Some((frame, frame + 1)));
        }
    }
    Ok(())
}

#[test]
fn independent_script_worlds_keep_group_state_during_pause_and_cold_resume() -> Test {
    use xrack_game::{
        GameSession, GameplayCommand, ScenePhase, WorldSet,
        worlds::{PostError, SuspendedWorld},
    };
    let profile = studio::GameProfile::new()?;
    let map = crew(&profile, SCRIPT)?;
    let mut set = WorldSet::new();
    let a = set.mount(profile.start(&map, Default::default())?)?;
    let b = set.mount(profile.start(&map, Default::default())?)?;
    let dt = set.get(a).unwrap().clock().delta;
    let notify = |value| GameplayCommand::Notify {
        sender: 1,
        group: "crew".into(),
        value,
        delivery: Delivery::Forward,
    };
    let status = set.status(a).unwrap();
    let token = set.token(a)?;
    let tx = set.sender(a)?;
    set.pause(b, true)?;
    let report = set.advance(dt);
    assert_eq!((report[&a].steps, report[&b].steps), (1, 0));
    assert_eq!(
        set.get(a).unwrap().actors.get(1).unwrap().pose,
        Some((1, 102))
    );
    assert!(
        set.world(b)
            .unwrap()
            .current_events::<GroupMessage>()
            .is_empty()
    );
    set.pause(b, false)?;
    set.set_rate(a, 150)?;
    set.set_ai_enabled(a, false)?;
    tx.command(notify(3))?;
    let report = set.advance(dt);
    assert_eq!(report[&a].accepted, 1);
    assert_eq!(
        set.get(a).unwrap().actors.get(1).unwrap().pose,
        Some((2, 102))
    );
    assert_eq!(
        set.get(b).unwrap().actors.get(1).unwrap().pose,
        Some((1, 102))
    );
    let suspended = set.hibernate(a, |s| s.checkpoint(&map))?;
    assert!(!token.is_alive());
    assert_eq!(status.phase(), ScenePhase::Disposed);
    assert_eq!(tx.command(notify(9)), Err(PostError::Closed));
    let serialized = serde_json::to_vec(&suspended)?;
    let saved: SuspendedWorld<xrack_game::save::SceneSave> = serde_json::from_slice(&serialized)?;
    assert!(
        set.wake(&saved, |_| profile.start(&map, Default::default()))
            .is_err()
    );
    assert_eq!(set.len(), 1);
    let restored = set.wake(&saved, |s| profile.restore(&map, s, Default::default()))?;
    assert_ne!(a, restored);
    assert!(!xrack_game::worlds::ai_enabled(
        set.world(restored).unwrap()
    ));
    assert_eq!(
        set.get(restored).unwrap().actors.get(1).unwrap().pose,
        Some((2, 102))
    );
    assert!(set.token(b)?.is_alive());
    let report = set.advance(dt);
    assert_eq!((report[&restored].steps, report[&b].steps), (2, 1));
    assert!(
        set.world(restored)
            .unwrap()
            .current_events::<GroupMessage>()
            .is_empty()
    );
    Ok(())
}

#[test]
fn two_generated_actors_observe_only_their_own_interpreted_world_messages() -> Test {
    use xrack_game::{GameSession, GameplayCommand, WorldSet};
    let profile = studio::GameProfile::new()?;
    let map = crew(&profile, SCRIPT)?;
    let mut worlds = WorldSet::new();
    let a = worlds.mount(profile.start(&map, Default::default())?)?;
    let b = worlds.mount(profile.start(&map, Default::default())?)?;
    let dt = worlds.get(a).unwrap().clock().delta;
    let mut generated = [
        group_motion_ui::ActorLogic::new(),
        group_motion_ui::ActorLogic::new(),
    ];
    let poses = [Rc::new(Cell::new(None)), Rc::new(Cell::new(None))];
    let mut subscriptions = Vec::new();
    for (actor, pose) in generated.iter_mut().zip(&poses) {
        actor.on_group_size(|_| 2);
        actor.on_travel_motion(|_, _| {});
        actor.on_release_motion(|| {});
        let pose = pose.clone();
        subscriptions.push(
            actor
                .pose()
                .connect(move |&(angle, scale)| pose.set(Some((angle, scale)))),
        );
    }
    for target in [None, Some(a), Some(a), Some(b)] {
        if let Some(target) = target {
            worlds.sender(target)?.command(GameplayCommand::Notify {
                sender: 1,
                group: "crew".into(),
                value: 0,
                delivery: Delivery::Forward,
            })?;
        }
        let report = worlds.advance(dt);
        for (i, id) in [a, b].into_iter().enumerate() {
            assert_eq!(report[&id].steps, 1);
            let session = worlds.get(id).unwrap();
            let actor = session.entity(1).unwrap();
            for message in session.runtime.app.world.current_events::<GroupMessage>() {
                if message.recipient == actor {
                    generated[i].emit_group_message(message.group.clone(), message.value);
                    assert_eq!(
                        poses[i].get(),
                        session
                            .actors
                            .get(1)
                            .unwrap()
                            .pose
                            .map(|(yaw, scale)| (i64::from(yaw), i64::from(scale)))
                    );
                }
            }
        }
    }
    assert_eq!(
        (poses[0].get(), poses[1].get()),
        (Some((3, 102)), Some((2, 102)))
    );
    Ok(())
}

#[test]
fn scripted_worlds_parallel_ecs_keeps_vm_and_render_extraction_on_the_host() -> Test {
    use xrack_game::{GameSession, GameplayCommand, WorldSet};
    let profile = studio::GameProfile::new()?;
    let map = crew(&profile, SCRIPT)?;
    let make = || -> Result<_, Box<dyn std::error::Error>> {
        let mut set = WorldSet::new();
        for rate in [100, 150, 50] {
            let id = set.mount(profile.start(&map, Default::default())?)?;
            set.set_rate(id, rate)?;
        }
        Ok(set)
    };
    let mut serial = make()?;
    let mut parallel = make()?;
    let pool = xrack_ecs::ComputeBudget::new(std::num::NonZeroUsize::new(3).unwrap());
    let dt = serial
        .get(serial.ids().next().unwrap())
        .unwrap()
        .clock()
        .delta;
    for step in 0..5 {
        if step == 2 {
            for worlds in [&serial, &parallel] {
                let id = worlds.ids().nth(1).unwrap();
                worlds.sender(id)?.command(GameplayCommand::Notify {
                    sender: 1,
                    group: "crew".into(),
                    value: 7,
                    delivery: Delivery::Forward,
                })?;
            }
        }
        let l = serial.advance(dt);
        let r = parallel.advance_parallel(dt, &pool);
        for (a, b) in serial.ids().zip(parallel.ids()) {
            assert_eq!(l[&a].steps, r[&b].steps);
            assert!(l[&a].error.is_none() && r[&b].error.is_none());
            let x = serial.get(a).unwrap();
            let y = parallel.get(b).unwrap();
            assert_eq!(
                x.checkpoint(&map)?.state_digest()?,
                y.checkpoint(&map)?.state_digest()?
            );
            for actor in [1, 2] {
                assert_eq!(x.actors.get(actor), y.actors.get(actor));
            }
            if let Some(last) = &y.sample {
                assert_eq!(last.time, y.clock());
            }
        }
    }
    Ok(())
}
