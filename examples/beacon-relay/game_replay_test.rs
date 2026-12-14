use game_replay_ui::GameReplayProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn instances() -> Result<(GameReplayProbe, Instance), Box<dyn std::error::Error>> {
    const PATH: &str = "examples/beacon-relay/game-replay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("game-replay.xr"), PATH, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("GameReplayProbe")?;
    Ok((GameReplayProbe::new(), interpreted))
}

fn parity(aot: &GameReplayProbe, interpreted: &Instance) -> TestResult {
    for (property, value) in [
        ("ticks", Value::Int(aot.get_ticks())),
        ("runs", Value::Int(aot.get_runs())),
        ("cursor", Value::Int(aot.get_cursor())),
        ("tape-rate", Value::Int(aot.get_tape_rate())),
        ("mode", Value::String(aot.get_mode().into())),
        ("full", Value::Bool(aot.get_full())),
        ("loadable", Value::Bool(aot.get_loadable())),
        ("accepted", Value::Bool(aot.get_accepted())),
        ("available", Value::Bool(aot.get_available())),
        ("movement", Value::Float(aot.get_movement())),
        ("pressed", Value::Int(aot.get_pressed())),
        ("drop", Value::Bool(aot.get_drop())),
    ] {
        assert_eq!(interpreted.get(property)?, value, "{property}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn feed(aot: &mut GameReplayProbe, interpreted: &Instance, x: f64, mask: i64) -> TestResult {
    aot.invoke_feed(x, mask);
    interpreted.invoke("feed", &[x.into(), mask.into()])?;
    parity(aot, interpreted)
}

#[test]
fn taped_ticks_replay_with_their_edges_and_stop_after_the_last_sample() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_record();
    interpreted.invoke("record", &[])?;
    let input = [
        (-0.75, 0),
        (-0.75, 0),
        (-0.75, 0),
        (0.0, 2),
        (0.0, 2),
        (0.0, 0),
    ];
    for (x, pressed) in input {
        feed(&mut aot, &interpreted, x, pressed)?;
    }
    assert!(aot.get_full());
    assert_eq!(
        (aot.get_ticks(), aot.get_runs(), aot.get_tape_rate()),
        (6, 3, 60)
    );
    assert_eq!(aot.get_mode(), "live");

    aot.invoke_change_snapshot();
    interpreted.invoke("change-snapshot", &[])?;
    aot.set_rate(120);
    interpreted.set("rate", 120_i64.into())?;
    aot.invoke_play();
    interpreted.invoke("play", &[])?;
    parity(&aot, &interpreted)?;
    assert!(!aot.get_accepted());

    aot.set_rate(60);
    interpreted.set("rate", 60_i64.into())?;
    aot.invoke_play();
    interpreted.invoke("play", &[])?;
    assert!(aot.get_accepted());
    for (index, expected) in input.into_iter().enumerate() {
        feed(&mut aot, &interpreted, 0.9, 1)?;
        assert!(aot.get_available());
        assert_eq!((aot.get_movement(), aot.get_pressed()), expected);
        assert_eq!(aot.get_drop(), expected.1 == 2);
        assert_eq!(aot.get_cursor(), index as i64 + 1);
    }
    assert_eq!(aot.get_mode(), "finished");
    feed(&mut aot, &interpreted, 0.9, 1)?;
    assert!(!aot.get_available());
    assert_eq!((aot.get_movement(), aot.get_pressed()), (0.0, 0));
    aot.invoke_stop();
    interpreted.invoke("stop", &[])?;
    feed(&mut aot, &interpreted, 0.5, 1)?;
    assert!(aot.get_available());
    assert_eq!(aot.get_movement(), 0.5);
    Ok(())
}

#[test]
fn loaded_tapes_are_validated_and_own_their_frames() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    for (ticks, rate, valid) in [
        (3, 60, true),
        (0, 60, false),
        (i64::MAX, 60, false),
        (4, 0, false),
    ] {
        aot.invoke_load_plan(ticks, rate);
        interpreted.invoke("load-plan", &[ticks.into(), rate.into()])?;
        parity(&aot, &interpreted)?;
        assert_eq!(aot.get_loadable(), valid);
        assert_eq!(aot.get_accepted(), valid);
        assert_eq!((aot.get_ticks(), aot.get_runs()), (3, 1));
    }
    aot.invoke_play();
    interpreted.invoke("play", &[])?;
    feed(&mut aot, &interpreted, -1.0, 0)?;
    assert_eq!((aot.get_movement(), aot.get_pressed()), (0.5, 2));
    aot.set_rate(30);
    interpreted.set("rate", 30_i64.into())?;
    feed(&mut aot, &interpreted, -1.0, 0)?;
    assert_eq!(aot.get_mode(), "finished");
    assert!(!aot.get_available());
    assert_eq!(aot.get_cursor(), 1);
    Ok(())
}

#[test]
fn pausing_preserves_the_cursor_and_manual_steps_consume_one_input() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_load_plan(4, 60);
    interpreted.invoke("load-plan", &[4_i64.into(), 60_i64.into()])?;
    aot.invoke_play();
    interpreted.invoke("play", &[])?;
    feed(&mut aot, &interpreted, -1.0, 0)?;
    assert_eq!(aot.get_cursor(), 1);
    aot.invoke_pause();
    interpreted.invoke("pause", &[])?;
    feed(&mut aot, &interpreted, 1.0, 1)?;
    assert_eq!(aot.get_mode(), "paused");
    assert_eq!(aot.get_cursor(), 1);
    assert!(!aot.get_available());

    aot.set_rate(30);
    interpreted.set("rate", 30_i64.into())?;
    aot.invoke_single_step();
    interpreted.invoke("single-step", &[])?;
    parity(&aot, &interpreted)?;
    assert_eq!(aot.get_cursor(), 1);
    assert!(!aot.get_available());
    assert_eq!(aot.get_mode(), "paused");

    aot.set_rate(60);
    interpreted.set("rate", 60_i64.into())?;
    aot.invoke_single_step();
    interpreted.invoke("single-step", &[])?;
    parity(&aot, &interpreted)?;
    assert!(aot.get_available());
    assert_eq!(aot.get_mode(), "paused");
    assert_eq!(aot.get_cursor(), 2);
    assert_eq!((aot.get_movement(), aot.get_pressed()), (0.5, 2));

    aot.invoke_resume();
    interpreted.invoke("resume", &[])?;
    assert!(aot.get_accepted());
    feed(&mut aot, &interpreted, 1.0, 0)?;
    assert_eq!(aot.get_cursor(), 3);
    aot.invoke_pause();
    interpreted.invoke("pause", &[])?;
    aot.invoke_single_step();
    interpreted.invoke("single-step", &[])?;
    parity(&aot, &interpreted)?;
    assert_eq!(aot.get_cursor(), 4);
    assert_eq!(aot.get_mode(), "finished");
    assert!(aot.get_available());
    Ok(())
}
