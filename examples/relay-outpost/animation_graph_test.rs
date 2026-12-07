use animation_graph_probe_ui::AnimationGraphProbe;
use animation_relay_ui::AnimationRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str, file: &str, source: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &path, None)?;
    Ok(program.create(name)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn graph_selects_valid_yet_specific_transitions_and_ignores_stale_completion() -> TestResult {
    let live = interpret(
        "AnimationGraphProbe",
        "animation-graph-probe.xr",
        include_str!("animation-graph-probe.xr"),
    )?;
    let mut aot = AnimationGraphProbe::new();
    let check = |aot: &AnimationGraphProbe| {
        compare(
            &live,
            &[
                ("state", aot.get_state().into()),
                ("ticket", aot.get_ticket().into()),
                ("blend", aot.get_blend().into()),
                ("completed", aot.get_completed().into()),
            ],
        )
    };
    for (id, expected) in [("invalid", false), ("idle", true)] {
        assert_eq!(aot.invoke_start(id.into()), expected);
        assert_eq!(
            live.invoke("start", &[id.to_owned().into()])?,
            Some(expected.into())
        );
    }
    assert!(!aot.invoke_complete(1));
    assert_eq!(
        live.invoke("complete", &[1_i64.into()])?,
        Some(false.into())
    );

    assert!(aot.invoke_signal("go".into()));
    assert_eq!(
        live.invoke("signal", &["go".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(aot.get_state(), "action");
    assert_eq!(aot.get_ticket(), 2);
    assert_eq!(aot.get_blend(), 0.25);
    check(&aot)?;

    assert!(aot.invoke_signal("hit".into()));
    assert_eq!(
        live.invoke("signal", &["hit".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(aot.get_state(), "hurt");
    for (ticket, accepted) in [(2_i64, false), (3, true), (3, false)] {
        assert_eq!(aot.invoke_complete(ticket), accepted);
        assert_eq!(
            live.invoke("complete", &[ticket.into()])?,
            Some(accepted.into())
        );
    }
    assert!(aot.get_completed());
    check(&aot)?;

    aot.invoke_stop();
    live.invoke("stop", &[])?;
    check(&aot)?;
    assert!(aot.invoke_start("idle".into()));
    assert_eq!(
        live.invoke("start", &["idle".to_owned().into()])?,
        Some(true.into())
    );
    assert_eq!(aot.get_ticket(), 4);
    aot.set_blocked(true);
    live.set("blocked", true.into())?;
    assert!(aot.invoke_signal("go".into()));
    live.invoke("signal", &["go".to_owned().into()])?;
    assert_eq!(aot.get_state(), "fallback");
    check(&aot)?;

    aot.set_blocked(false);
    live.set("blocked", false.into())?;
    assert!(aot.invoke_start("idle".into()));
    live.invoke("start", &["idle".to_owned().into()])?;
    assert!(aot.invoke_signal("go".into()));
    live.invoke("signal", &["go".to_owned().into()])?;
    aot.set_return_enabled(true);
    live.set("return-enabled", true.into())?;
    assert!(aot.invoke_complete(7));
    assert_eq!(live.invoke("complete", &[7_i64.into()])?, Some(true.into()));
    assert_eq!(aot.get_state(), "idle");
    assert_eq!(aot.get_ticket(), 8);
    assert!(!aot.get_completed());
    check(&aot)
}

fn check_players(aot: &AnimationRelay, live: &Instance) -> TestResult {
    compare(
        live,
        &[
            ("state", aot.get_state().into()),
            ("ticket", aot.get_ticket().into()),
            ("moving", aot.get_moving().into()),
            ("flat-clip", aot.get_flat_clip().into()),
            ("flat-frame", aot.get_flat_frame().into()),
            ("depth-clip", aot.get_depth_clip().into()),
            ("depth-target", aot.get_depth_target().into()),
            ("depth-blend", aot.get_depth_blend().into()),
            ("completed-actions", aot.get_completed_actions().into()),
            ("flat-cues", aot.get_flat_cues().into()),
            ("depth-cues", aot.get_depth_cues().into()),
        ],
    )
}

#[test]
fn both_players_blend_locomotion_and_finish_an_interrupted_action_consistently() -> TestResult {
    let live = interpret(
        "AnimationRelay",
        "animation-relay.xr",
        include_str!("animation-relay.xr"),
    )?;
    let mut aot = AnimationRelay::new();
    aot.invoke_start();
    live.invoke("start", &[])?;
    assert_eq!(aot.get_state(), "idle");
    assert_eq!(aot.get_flat_clip(), "Step");
    assert_eq!(aot.get_depth_clip(), "Step");
    check_players(&aot, &live)?;

    aot.invoke_toggle_movement();
    live.invoke("toggle-movement", &[])?;
    aot.invoke_advance(0.25);
    live.invoke("advance", &[0.25_f64.into()])?;
    assert_eq!(aot.get_state(), "moving");
    assert_eq!(aot.get_depth_target(), "Slide");
    assert_eq!(aot.get_depth_blend(), 0.5);
    check_players(&aot, &live)?;

    aot.invoke_strike();
    live.invoke("strike", &[])?;
    aot.invoke_advance(0.25);
    live.invoke("advance", &[0.25_f64.into()])?;
    assert_eq!(aot.get_state(), "strike");
    assert!(aot.get_depth_target().is_empty());
    assert_eq!(aot.get_depth_clip(), "Curve");
    assert_eq!(aot.get_flat_cues(), 0);

    aot.invoke_hit();
    live.invoke("hit", &[])?;
    for _ in 0..4 {
        aot.invoke_advance(0.25);
        live.invoke("advance", &[0.25_f64.into()])?;
        check_players(&aot, &live)?;
    }
    assert_eq!(aot.get_state(), "moving");
    assert_eq!(aot.get_completed_actions(), 1);
    assert_eq!((aot.get_flat_cues(), aot.get_depth_cues()), (0, 0));

    aot.invoke_strike();
    live.invoke("strike", &[])?;
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!((aot.get_flat_cues(), aot.get_depth_cues()), (1, 1));
    aot.invoke_toggle_movement();
    live.invoke("toggle-movement", &[])?;
    assert_eq!(aot.get_state(), "strike");
    aot.invoke_advance(0.5);
    live.invoke("advance", &[0.5_f64.into()])?;
    assert_eq!(aot.get_state(), "idle");
    assert_eq!(aot.get_ticket(), 7);
    assert_eq!(aot.get_completed_actions(), 2);
    check_players(&aot, &live)
}
