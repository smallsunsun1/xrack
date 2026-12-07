use behavior_tree_probe_ui::BehaviorTreeProbe;
use sentry_relay_ui::SentryRelay;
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
fn tree_short_circuits_and_preserves_the_previous_plan_when_configuration_fails() -> TestResult {
    let live = interpret(
        "BehaviorTreeProbe",
        "behavior-tree-probe.xr",
        include_str!("behavior-tree-probe.xr"),
    )?;
    let mut aot = BehaviorTreeProbe::new();

    assert!(!aot.get_ready());
    assert!(aot.invoke_configure());
    assert_eq!(live.invoke("configure", &[])?, Some(true.into()));
    assert_eq!(aot.get_issue(), "valid");
    assert!(aot.get_ready());

    for (guard, outcome, action, status, changes) in [
        (false, 1, "fallback", "running", 1),
        (true, 1, "primary", "running", 2),
        (true, 0, "fallback", "running", 3),
        (true, 2, "followup", "running", 4),
        (true, 2, "followup", "running", 4),
        (true, 3, "", "success", 5),
        (false, 3, "", "failure", 6),
        (false, 1, "fallback", "running", 7),
    ] {
        aot.set_guard(guard);
        aot.set_outcome(outcome);
        live.set("guard", guard.into())?;
        live.set("outcome", outcome.into())?;
        aot.invoke_tick();
        live.invoke("tick", &[])?;
        assert_eq!(aot.get_action(), action);
        assert_eq!(aot.get_node(), action);
        assert_eq!(aot.get_status(), status);
        assert_eq!(aot.get_changes(), changes);
        compare(
            &live,
            &[
                ("node", aot.get_node().into()),
                ("action", aot.get_action().into()),
                ("status", aot.get_status().into()),
                ("changes", changes.into()),
            ],
        )?;
    }

    for (shape, issue) in [(1, "depth"), (2, "id"), (3, "children"), (4, "argument")] {
        aot.set_shape(shape);
        live.set("shape", shape.into())?;
        assert!(!aot.invoke_configure(), "accepted invalid shape {shape}");
        assert_eq!(live.invoke("configure", &[])?, Some(false.into()));
        assert_eq!(aot.get_issue(), issue);
        assert!(aot.get_ready());
        aot.invoke_tick();
        live.invoke("tick", &[])?;
        assert_eq!(aot.get_action(), "fallback");
        assert_eq!(aot.get_changes(), 7);
        compare(
            &live,
            &[
                ("issue", aot.get_issue().into()),
                ("ready", true.into()),
                ("action", aot.get_action().into()),
                ("changes", 7_i64.into()),
            ],
        )?;
    }
    Ok(())
}

fn advance(aot: &mut SentryRelay, live: &Instance, seconds: f64) -> TestResult {
    aot.invoke_advance(seconds);
    live.invoke("advance", &[seconds.into()])?;
    check_sentries(aot, live)
}

fn check_sentries(aot: &SentryRelay, live: &Instance) -> TestResult {
    compare(
        live,
        &[
            ("active", aot.get_active().into()),
            ("action", aot.get_action().into()),
            ("destination", aot.get_destination().into()),
            ("flat-anchor", aot.get_flat_anchor().into()),
            ("depth-anchor", aot.get_depth_anchor().into()),
            ("last-seen", aot.get_last_seen().into()),
            ("switches", aot.get_switches().into()),
        ],
    )
}

#[test]
fn sentries_retreat_then_follow_the_last_observation_with_both_navigators() -> TestResult {
    let live = interpret(
        "SentryRelay",
        "sentry-relay.xr",
        include_str!("sentry-relay.xr"),
    )?;
    let mut aot = SentryRelay::new();
    aot.invoke_start();
    live.invoke("start", &[])?;
    check_sentries(&aot, &live)?;
    assert!(aot.get_active());
    assert_eq!(aot.get_action(), "patrol");
    assert_eq!(aot.get_destination(), 4);
    advance(&mut aot, &live, 0.5)?;
    assert_eq!((aot.get_flat_anchor(), aot.get_depth_anchor()), (1, 1));

    aot.invoke_toggle_signal();
    live.invoke("toggle-signal", &[])?;
    check_sentries(&aot, &live)?;
    assert_eq!(aot.get_action(), "pursue");
    assert_eq!(aot.get_last_seen(), 14);
    assert_eq!(aot.get_destination(), 14);
    advance(&mut aot, &live, 0.5)?;

    aot.invoke_toggle_alert();
    live.invoke("toggle-alert", &[])?;
    check_sentries(&aot, &live)?;
    assert_eq!(aot.get_action(), "retreat");
    assert_eq!(aot.get_destination(), 0);
    aot.invoke_toggle_signal();
    live.invoke("toggle-signal", &[])?;
    aot.invoke_move_signal();
    live.invoke("move-signal", &[])?;
    assert_eq!(aot.get_signal_cell(), 10);
    assert_eq!(aot.get_last_seen(), 14);
    assert_eq!(aot.get_switches(), 2);
    for _ in 0..12 {
        advance(&mut aot, &live, 0.5)?;
    }
    assert_eq!((aot.get_flat_anchor(), aot.get_depth_anchor()), (0, 0));

    aot.invoke_toggle_alert();
    live.invoke("toggle-alert", &[])?;
    check_sentries(&aot, &live)?;
    assert_eq!(aot.get_action(), "investigate");
    assert_eq!(aot.get_destination(), 14);
    for _ in 0..12 {
        advance(&mut aot, &live, 0.5)?;
        if aot.get_last_seen() == -1 {
            break;
        }
    }
    assert_eq!((aot.get_flat_anchor(), aot.get_depth_anchor()), (14, 14));
    assert_eq!(aot.get_last_seen(), -1);
    advance(&mut aot, &live, 0.0)?;
    assert_eq!(aot.get_destination(), 4);
    assert_eq!(aot.get_action(), "patrol");
    assert_eq!(aot.get_switches(), 4);
    Ok(())
}
