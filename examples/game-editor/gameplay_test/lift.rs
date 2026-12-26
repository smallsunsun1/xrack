use super::*;
use xrack_game::{
    GameSession,
    navigation::traversal::{Landing, Link, Passage, TraversalAgent, TraversalMap},
    play::Realtime,
};

const SOURCE: &str = include_str!("../samples/lift.xr");

#[test]
fn lift_ports_agree_for_aot_interpreter_and_scene_replay() -> Result<(), Box<dyn std::error::Error>>
{
    let profile = studio::GameProfile::new()?;
    let ast = xrack_compiler::parse_document(SOURCE, "lift.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "lift.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = lift_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let trace = a.clone();
    native.on_set_passage_open(move |i, v| trace.borrow_mut().push((i, v)));
    native.on_current_landing(|| 1);
    let trace = b.clone();
    live.on_mut("set-passage-open", move |args| {
        let [Value::Int(i), Value::Bool(v)] = args else {
            panic!("invalid passage arguments")
        };
        trace.borrow_mut().push((*i, *v));
        Ok(None)
    })?;
    live.on_mut("current-landing", |_| Ok(Some(Value::Int(1))))?;
    native.invoke_tick(0, 10);
    live.invoke("tick", &[Value::Int(0), Value::Int(10)])?;
    for (landing, floor) in [(0, 1), (1, 0), (1, 1)] {
        native.emit_landing_reached(landing, floor);
        live.emit_signal("landing-reached", &[Value::Int(landing), Value::Int(floor)])?;
    }
    assert_eq!(*a.borrow(), [(0, true), (0, false)]);
    assert_eq!(a, b);

    let mut map = WorldMap::new([36, 24], [100; 2])?;
    let id = map.place("lift", [500, 500])?;
    let network = TraversalMap {
        points: vec![
            Landing {
                millimetres: [0, 0, 0],
                floor: 0,
            },
            Landing {
                millimetres: [0, 3000, 0],
                floor: 1,
            },
        ],
        links: vec![Link {
            kind: Passage::Lift,
            travel_ticks: 3,
            enabled: false,
            ..Default::default()
        }],
    };
    let agent = TraversalAgent {
        network: xrack_ecs::EntityRef::new(id),
        goal: 1,
        ..Default::default()
    };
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
                Inspection::collect(&xrack_game::combat::Attributes::default()).stored,
            ),
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            ("TraversalMap".into(), Inspection::collect(&network).stored),
            ("TraversalAgent".into(), Inspection::collect(&agent).stored),
            ("XRack".into(), Inspection::collect(&script).stored),
        ]
        .into(),
    )?;
    let mut game = profile.start(&map, Default::default())?;
    game.record_actions("lift")?;
    let pace = |rate, hold| {
        studio::play::HudAction::parse(
            "pace",
            &[
                Value::Int(rate),
                Value::Int(hold),
                Value::Bool(true),
                Value::Bool(false),
            ],
        )
    };
    assert!(pace(101, 0).is_none());
    game.hud_input(pace(50, 2).unwrap())?;
    assert!(!game.input_key_for(id, "Space", true));
    for _ in 0..12 {
        if game.pulse()? && game.clock().tick == 3 {
            assert_eq!(game.actors.get(id).unwrap().pose, Some((90, 100)));
        }
    }
    assert_eq!(game.clock().tick, 5);
    let tape = game.finish_recording()?;
    let mut replay = profile.start(&map, Default::default())?;
    replay.replay_actions("lift", tape)?;
    for _ in 0..5 {
        assert!(replay.pulse()?);
        if replay.clock().tick == 3 {
            assert_eq!(replay.actors.get(id).unwrap().pose, Some((90, 100)));
        }
    }
    for s in [&game, &replay] {
        assert_eq!(s.position(id), Some([0., 3., 0.]));
        let entity = s.entity(id).unwrap();
        let w = &s.runtime.app.world;
        assert_eq!(w.get::<TraversalAgent>(entity).unwrap().landing, 1);
        assert!(!w.get::<TraversalMap>(entity).unwrap().links[0].enabled);
    }
    Ok(())
}
