use super::*;
use xrack_game::{
    atlas::{Flipbook, Grid, Playback, SpriteClip, Strip},
    combat::Attributes,
    physics::CharacterMotor,
};
use xrack_runtime::Vector3D;

const SOURCE: &str = include_str!("../samples/action-chain.xr");

#[test]
fn named_axes_and_sprite_chain_use_identical_ports_on_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = studio::GameProfile::new()?;
    let graph = studio::logic::source::Projection::parse(SOURCE)?;
    studio::logic::host::check(&graph, &profile)?;
    let (index, node) = graph
        .nodes
        .iter()
        .enumerate()
        .find(|(_, n)| n.inputs.len() == 4)
        .unwrap();
    assert_eq!(&SOURCE[node.inputs[3].text.clone()], r#""down""#);
    let renamed = graph.replace(index, &[(3, r#""south""#)])?;
    assert_eq!(renamed, SOURCE.replace(r#""down""#, r#""south""#));

    let ast = xrack_compiler::parse_document(SOURCE, "action-chain.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "action-chain.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = action_chain_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::<String>::new()));
    let b = Rc::new(RefCell::new(Vec::<String>::new()));
    let sample = Vector3D::new(-0.6, 0., 0.8);
    native.on_action_vector(move |l, r, u, d| {
        assert_eq!([l, r, u, d], ["left", "right", "up", "down"]);
        sample
    });
    native.on_action_axis(|l, r| {
        assert_eq!([l, r], ["left", "right"]);
        -0.6
    });
    native.on_action_pressed(|name| name == "interact");
    native.on_action_strength(|name| if name == "interact" { 1. } else { 0. });
    native.on_queued_clip_count(|| 0);
    let trace = a.clone();
    native.on_set_velocity(move |v| {
        assert_eq!(v, sample);
        trace.borrow_mut().push("move".into());
    });
    let trace = a.clone();
    native.on_play_clip(move |name, reset| {
        assert!(reset);
        trace.borrow_mut().push(name);
    });
    let trace = a.clone();
    native.on_queue_clip(move |name| trace.borrow_mut().push(name));
    let trace = a.clone();
    native.on_clear_clip_queue(move || trace.borrow_mut().push("clear".into()));
    let trace = a.clone();
    let _native = native
        .pose()
        .connect(move |(yaw, _)| trace.borrow_mut().push(yaw.to_string()));

    live.on_mut("action-vector", move |args| {
        assert_eq!(
            args.iter()
                .map(|v| match v {
                    Value::String(n) => n.as_str(),
                    _ => "",
                })
                .collect::<Vec<_>>(),
            ["left", "right", "up", "down"]
        );
        Ok(Some(Value::Vector3D(sample)))
    })?;
    live.on_mut("action-axis", |args| {
        assert_eq!(args.len(), 2);
        Ok(Some(Value::Float(-0.6)))
    })?;
    live.on_mut("action-pressed", |_| Ok(Some(Value::Bool(true))))?;
    live.on_mut("action-strength", |_| Ok(Some(Value::Float(1.))))?;
    live.on_mut("queued-clip-count", |_| Ok(Some(Value::Int(0))))?;
    let trace = b.clone();
    live.on_mut("set-velocity", move |args| {
        assert_eq!(args[0], Value::Vector3D(sample));
        trace.borrow_mut().push("move".into());
        Ok(None)
    })?;
    for port in ["play-clip", "queue-clip"] {
        let trace = b.clone();
        live.on_mut(port, move |args| {
            let Value::String(name) = &args[0] else {
                panic!()
            };
            trace.borrow_mut().push(name.clone());
            Ok(None)
        })?;
    }
    let trace = b.clone();
    live.on_mut("clear-clip-queue", move |_| {
        trace.borrow_mut().push("clear".into());
        Ok(None)
    })?;
    let trace = b.clone();
    let _live = live.signal("pose")?.connect(move |args| {
        if let Some(Value::Int(yaw)) = args.first() {
            trace.borrow_mut().push(yaw.to_string());
        }
    });
    for hp in [100, 0] {
        native.invoke_tick(1, hp);
        live.invoke("tick", &[Value::Int(1), Value::Int(hp)])?;
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [
            "move", "180", "Cast", "Recover", "Idle", "move", "180", "clear"
        ]
    );
    Ok(())
}

fn scene() -> std::io::Result<(WorldMap, u32)> {
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let id = map.place("spawn", [240, 192])?;
    let mut sprite = Flipbook {
        grid: Grid {
            columns: 6,
            ..Default::default()
        },
        ..Default::default()
    };
    for (first, name, mode) in [
        (0, "Idle", Playback::Loop),
        (2, "Cast", Playback::Once),
        (4, "Recover", Playback::Once),
    ] {
        sprite.define(
            None,
            SpriteClip {
                name: name.into(),
                strip: Strip {
                    first,
                    frames: 2,
                    ticks: 1,
                },
                mode,
                keys: vec![],
            },
        )?;
    }
    sprite.play_clip("Idle", true)?;
    let script = studio::logic::ActorSource {
        source: SOURCE.into(),
        ..Default::default()
    };
    map.set_components(
        id,
        [
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            (
                "Attributes".into(),
                Inspection::collect(&Attributes::default()).stored,
            ),
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "CharacterMotor".into(),
                Inspection::collect(&CharacterMotor::default()).stored,
            ),
            ("Flipbook".into(), Inspection::collect(&sprite).stored),
            ("XRack".into(), Inspection::collect(&script).stored),
        ]
        .into(),
    )?;
    Ok((map, id))
}

#[test]
fn four_input_actor_card_edits_the_fourth_expression_and_can_undo()
-> Result<(), Box<dyn std::error::Error>> {
    let (map, id) = scene()?;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("controller.xrscene");
    std::fs::write(&path, map.to_scene()?)?;
    let (mut ui, _owner) = studio::open(&path, &[])?;
    ui.invoke_action("model".into());
    ui.invoke_send("select".into(), f64::from(id), 0., 0., 0.);
    ui.invoke_action("xr-open".into());
    let cards = ui.get_xr_cards();
    let card = cards
        .iter()
        .find(|c| !c.fourth.is_empty())
        .unwrap_or_else(|| panic!("{}", ui.get_notice()));
    assert_eq!(card.third, r#""up""#);
    assert_eq!(card.fourth, r#""down""#);
    ui.invoke_send("xr-select".into(), card.key as f64, 0., 0., 0.);
    assert_eq!(ui.get_xr_inputs(), 4);
    assert_eq!(ui.get_xr_fourth(), r#""down""#);
    ui.set_xr_fourth(r#""south""#.into());
    ui.invoke_action("xr-set".into());
    assert_eq!(
        ui.get_xr_source(),
        SOURCE.replace(r#""down""#, r#""south""#),
        "{}",
        ui.get_notice()
    );
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_xr_source(), SOURCE);
    Ok(())
}

#[test]
fn a_real_actor_resumes_its_queued_clips_and_replays_the_same_inputs()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = studio::GameProfile::new()?;
    let (map, id) = scene()?;
    assert!(
        studio::logic::ports::attached(&profile, &map, id)
            .any(|e| e.port.name == "action-vector" && e.port.parameters.len() == 4)
    );
    let state = |s: &Session| {
        s.runtime
            .app
            .world
            .get::<Flipbook>(s.entity(id).unwrap())
            .unwrap()
            .clone()
    };
    let mut game = profile.start(&map, Default::default())?;
    game.record_actions("arena")?;
    assert!(game.input_key("a", true));
    assert!(game.input_key("Space", true));
    game.step()?;
    let first = state(&game);
    assert_eq!(first.active, "Cast");
    assert_eq!(first.queued, ["Recover", "Idle"]);
    let actor = game.entity(id).unwrap();
    assert_eq!(
        game.runtime
            .app
            .world
            .get::<CharacterMotor>(actor)
            .unwrap()
            .velocity[0],
        -1.
    );
    let save = game.checkpoint(&map)?;
    let mut copy = profile.restore(&map, &save, Default::default())?;
    assert_eq!(state(&copy), first);
    game.input_key("a", false);
    game.input_key("Space", false);
    for clip in ["Cast", "Recover", "Recover", "Idle"] {
        game.step()?;
        copy.step()?;
        assert_eq!(state(&game).active, clip);
        assert_eq!(state(&game), state(&copy));
    }
    let tape = game.finish_recording()?;
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("arena", tape)?;
    for _ in 0..5 {
        replay.step()?;
    }
    assert_eq!(state(&replay), state(&game));
    Ok(())
}
