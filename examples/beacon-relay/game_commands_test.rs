use command_probe_ui::CommandProbe;
use command_relay_ui::CommandRelay;
use xrack_interpreter::{Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted(source: &str, path: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

fn probe() -> TestResult<(CommandProbe, Instance)> {
    let mut native = CommandProbe::new();
    let live = interpreted(
        include_str!("command-probe.xr"),
        "examples/beacon-relay/command-probe.xr",
        "CommandProbe",
    )?;
    assert!(native.invoke_configure(false));
    assert_eq!(
        live.invoke("configure", &[false.into()])?,
        Some(true.into())
    );
    Ok((native, live))
}

fn feed(
    native: &mut CommandProbe,
    live: &Instance,
    input: (i64, i64, i64),
    expected: &str,
) -> TestResult {
    let (pressed, held, released) = input;
    assert_eq!(native.invoke_feed(pressed, held, released), expected);
    assert_eq!(
        live.invoke("feed", &[pressed.into(), held.into(), released.into()])?,
        Some(expected.to_owned().into())
    );
    assert_eq!(live.get("tick")?, native.get_tick().into());
    assert_eq!(live.get("pending")?, native.get_pending().into());
    assert_eq!(
        live.get("notifications")?,
        native.get_notifications().into()
    );
    assert!(native.get_committed());
    assert_eq!(live.get("committed")?, true.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn repeated_press_uses_an_inclusive_gap_and_the_longest_suffix() -> TestResult {
    let (mut native, live) = probe()?;
    feed(&mut native, &live, (1, 0, 1), "tap")?;
    assert_eq!(native.get_pending(), 1);
    feed(&mut native, &live, (0, 1, 0), "")?;
    assert_eq!(native.get_pending(), 0);
    feed(&mut native, &live, (1, 0, 1), "dash")?;
    assert_eq!(native.get_notifications(), 2);
    assert_eq!(native.get_pending(), 1);
    assert!(!native.invoke_awaiting("same-dash".into()));
    for _ in 0..2 {
        feed(&mut native, &live, (0, 0, 0), "")?;
        assert!(native.invoke_awaiting("dash".into()));
    }
    feed(&mut native, &live, (0, 0, 0), "")?;
    assert!(!native.invoke_consume("dash".into()));
    assert_eq!(
        live.invoke("consume", &["dash".to_owned().into()])?,
        Some(false.into())
    );
    feed(&mut native, &live, (1, 0, 1), "tap")?;
    feed(&mut native, &live, (32, 0, 32), "")?;
    feed(&mut native, &live, (1, 0, 1), "tap")?;
    assert_eq!(native.get_notifications(), 4);
    Ok(())
}

#[test]
fn modifiers_and_simultaneous_presses_keep_the_full_integer_mask() -> TestResult {
    let (mut native, live) = probe()?;
    let high = 1_i64 << 62;
    for (left, right) in [(high + 1, high + 2), (-1, high + 7), (i64::MIN, -1)] {
        native.set_left(left);
        native.set_right(right);
        live.set("left", left.into())?;
        live.set("right", right.into())?;
        for (name, actual, expected) in [
            ("intersection", native.get_intersection(), left & right),
            ("union", native.get_union(), left | right),
            ("signed-constant", native.get_signed_constant(), high | 3),
        ] {
            assert_eq!(actual, expected);
            assert_eq!(live.get(name)?, expected.into());
        }
    }
    feed(&mut native, &live, (2, 0, 2), "")?;
    feed(&mut native, &live, (0, 6, 0), "")?;
    feed(&mut native, &live, (2, 4, 2), "guarded")?;
    feed(&mut native, &live, (6, 0, 6), "guarded")?;
    assert_eq!(native.get_pending(), 1);
    for expected in [true, false] {
        assert_eq!(native.invoke_consume("guarded".into()), expected);
        assert_eq!(
            live.invoke("consume", &["guarded".to_owned().into()])?,
            Some(expected.into())
        );
    }
    feed(&mut native, &live, (8, 0, 8), "")?;
    feed(&mut native, &live, (16, 8, 16), "")?;
    feed(&mut native, &live, (24, 0, 24), "simultaneous")?;
    let tick = native.get_tick();
    feed(&mut native, &live, (-1, 0, 0), "")?;
    assert_eq!(native.get_tick(), tick);
    Ok(())
}

#[test]
fn invalid_reconfiguration_preserves_history_and_nested_steps_are_snapshotted() -> TestResult {
    let (mut native, live) = probe()?;
    feed(&mut native, &live, (1, 0, 1), "tap")?;
    native.invoke_change_source();
    live.invoke("change-source", &[])?;
    assert!(!native.invoke_configure(true));
    assert_eq!(
        live.invoke("configure", &[true.into()])?,
        Some(false.into())
    );
    assert_eq!(native.get_tick(), 1);
    assert_eq!(native.get_pending(), 1);
    feed(&mut native, &live, (1, 0, 1), "dash")?;
    assert!(native.invoke_configure(false));
    assert_eq!(
        live.invoke("configure", &[false.into()])?,
        Some(true.into())
    );
    assert_eq!((native.get_tick(), native.get_pending()), (0, 0));
    feed(&mut native, &live, (1, 0, 1), "tap")?;
    feed(&mut native, &live, (16, 0, 16), "dash")?;
    native.invoke_reset();
    live.invoke("reset", &[])?;
    assert_eq!((native.get_tick(), native.get_pending()), (0, 0));
    feed(&mut native, &live, (16, 0, 16), "")?;
    Ok(())
}

#[test]
fn replay_recognizes_the_same_patterns_from_recorded_edges() -> TestResult {
    let (mut native, live) = probe()?;
    native.invoke_record();
    live.invoke("record", &[])?;
    let inputs: [(i64, i64, i64); 4] = [(1, 0, 1), (0, 1, 0), (1, 0, 1), (2, 4, 2)];
    let expected = ["tap", "", "dash", "guarded"];
    for recording in [true, false] {
        if !recording {
            assert!(native.invoke_play());
            assert_eq!(live.invoke("play", &[])?, Some(true.into()));
        }
        for ((pressed, held, released), name) in inputs.into_iter().zip(expected) {
            let (pressed, held, released) = if recording {
                (pressed, held, released)
            } else {
                (0, 0, 0)
            };
            assert_eq!(native.invoke_replay_step(pressed, held, released), name);
            assert_eq!(
                live.invoke(
                    "replay-step",
                    &[pressed.into(), held.into(), released.into()]
                )?,
                Some(name.to_owned().into())
            );
        }
        assert_eq!(native.get_tick(), 4);
        assert_eq!(live.get("tick")?, 4_i64.into());
        assert_eq!(live.take_error(), None);
    }
    assert!(native.invoke_replay_step(1, 0, 1).is_empty());
    assert_eq!(
        live.invoke("replay-step", &[1_i64.into(), 0_i64.into(), 1_i64.into()])?,
        Some(String::new().into())
    );
    assert_eq!(native.get_tick(), 4);
    Ok(())
}

#[test]
fn the_demo_applies_buffered_dash_and_strike_once_when_unlocked() -> TestResult {
    let mut native = CommandRelay::new();
    let live = interpreted(
        include_str!("command-relay.xr"),
        "examples/beacon-relay/command-relay.xr",
        "CommandRelay",
    )?;
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    let advance = |native: &mut CommandRelay| -> TestResult {
        native.invoke_advance();
        live.invoke("advance", &[])?;
        for (name, expected) in [
            ("lane", native.get_lane().into()),
            ("dash-queued", native.get_dash_queued().into()),
            ("strike-queued", native.get_strike_queued().into()),
            ("dashes", native.get_dashes().into()),
            ("strikes", native.get_strikes().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    };
    for pressed in [1_i64, 1, 6] {
        native.invoke_tap(pressed);
        live.invoke("tap", &[pressed.into()])?;
        advance(&mut native)?;
    }
    assert!(native.get_dash_queued() && native.get_strike_queued());
    assert_eq!((native.get_dashes(), native.get_strikes()), (0, 0));
    native.set_ready(true);
    live.set("ready", true.into())?;
    for _ in 0..3 {
        advance(&mut native)?;
        assert_eq!(
            (native.get_lane(), native.get_dashes(), native.get_strikes()),
            (1, 1, 1)
        );
        assert!(!native.get_dash_queued() && !native.get_strike_queued());
    }
    Ok(())
}
