use patrol_ui::DepotPatrol;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn instances() -> Result<(DepotPatrol, Instance), Box<dyn std::error::Error>> {
    const FILE: &str = "examples/depot-patrol/patrol.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("patrol.xr"), FILE, Default::default())?;
    let interpreted = Program::from_module(&preview.module)?.create("DepotPatrol")?;
    Ok((DepotPatrol::new(), interpreted))
}

fn check(aot: &DepotPatrol, interpreted: &Instance) -> TestResult {
    for (name, expected) in [
        ("position", Value::Point3D(aot.get_position())),
        ("anchor", Value::Int(aot.get_anchor())),
        ("route", Value::IntList(aot.model_route().snapshot())),
        ("direct-clear", Value::Bool(aot.get_direct_clear())),
        ("returning", Value::Bool(aot.get_returning())),
        ("blocked", Value::Bool(aot.get_blocked())),
        ("arrived", Value::Bool(aot.get_arrived())),
        ("deliveries", Value::Int(aot.get_deliveries())),
        ("gate-open", Value::Bool(aot.get_gate_open())),
        ("crate-in-lane", Value::Bool(aot.get_crate_in_lane())),
        ("replay-ticks", Value::Int(aot.get_replay_ticks())),
        ("replay-cursor", Value::Int(aot.get_replay_cursor())),
    ] {
        assert_eq!(interpreted.get(name)?, expected, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn tick(aot: &mut DepotPatrol, interpreted: &Instance) -> TestResult {
    aot.invoke_advance();
    interpreted.invoke("advance", &[])?;
    check(aot, interpreted)
}

#[derive(Debug, PartialEq)]
struct RecordedState {
    position: Point3D,
    gates: [bool; 4],
    route: Vec<i64>,
    deliveries: i64,
}

fn state(app: &DepotPatrol) -> RecordedState {
    RecordedState {
        position: app.get_position(),
        gates: [
            app.get_gate_open(),
            app.get_crate_in_lane(),
            app.get_direct_clear(),
            app.get_blocked(),
        ],
        route: app.model_route().snapshot(),
        deliveries: app.get_deliveries(),
    }
}

fn sample_step(aot: &mut DepotPatrol, interpreted: &Instance) -> TestResult {
    aot.invoke_sample_step();
    interpreted.invoke("sample-step", &[])?;
    check(aot, interpreted)
}

#[test]
fn depot_replays_physical_targets_and_can_step_the_gate_change_while_paused() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_toggle_recording();
    interpreted.invoke("toggle-recording", &[])?;
    aot.invoke_queue_dispatch();
    interpreted.invoke("queue-dispatch", &[])?;
    aot.invoke_queue_crate();
    interpreted.invoke("queue-crate", &[])?;
    let mut track = Vec::new();
    for tick in 0..480 {
        if tick == 80 {
            assert!(aot.get_blocked() && aot.get_direct_clear());
            aot.invoke_queue_gate();
            interpreted.invoke("queue-gate", &[])?;
        }
        if tick == 104 {
            assert!(aot.get_blocked() && !aot.get_direct_clear());
            aot.invoke_queue_crate();
            interpreted.invoke("queue-crate", &[])?;
        }
        sample_step(&mut aot, &interpreted)?;
        track.push(state(&aot));
        if aot.get_arrived() {
            break;
        }
    }
    assert!(aot.get_arrived() && track.iter().any(|frame| frame.position.z < -1.2));
    assert_eq!(aot.get_replay_ticks(), track.len() as i64);

    aot.invoke_start_replay();
    interpreted.invoke("start-replay", &[])?;
    for (index, expected) in track.iter().enumerate() {
        if index == 80 {
            let previous = state(&aot);
            aot.invoke_toggle_pause();
            interpreted.invoke("toggle-pause", &[])?;
            aot.invoke_queue_crate(); // Live controls are ignored throughout playback.
            interpreted.invoke("queue-crate", &[])?;
            sample_step(&mut aot, &interpreted)?;
            assert_eq!(aot.get_replay_cursor(), 80);
            assert_eq!(state(&aot), previous);
            aot.invoke_single_step();
            interpreted.invoke("single-step", &[])?;
            check(&aot, &interpreted)?;
            assert_eq!(aot.get_replay_cursor(), 81);
            assert!(!aot.get_direct_clear());
            sample_step(&mut aot, &interpreted)?;
            assert_eq!(aot.get_replay_cursor(), 81);
            aot.invoke_toggle_pause();
            interpreted.invoke("toggle-pause", &[])?;
        } else {
            sample_step(&mut aot, &interpreted)?;
        }
        assert_eq!(state(&aot), *expected, "replay tick {index}");
    }
    assert_eq!(aot.get_deliveries(), 1);
    assert!(aot.get_arrived());
    Ok(())
}

#[test]
fn physical_blocking_does_not_advance_the_route_and_the_gate_replans_it() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    aot.invoke_set_crate(true);
    interpreted.invoke("set-crate", &[true.into()])?;
    for _ in 0..85 {
        tick(&mut aot, &interpreted)?;
    }
    assert!(aot.get_blocked());
    assert_eq!(aot.get_anchor(), 0);
    assert_eq!(aot.model_route().snapshot(), [0, 1, 2, 3]);
    assert!(
        (-3.8..-3.4).contains(&aot.get_position().x),
        "{:?}",
        aot.get_position()
    );
    assert!(!aot.get_arrived());

    aot.invoke_set_gate(false);
    interpreted.invoke("set-gate", &[false.into()])?;
    assert!(aot.get_direct_clear(), "kinematic target is still pending");
    tick(&mut aot, &interpreted)?;
    assert!(!aot.get_direct_clear());
    assert_eq!(aot.model_route().snapshot(), [0, 1, 4, 5, 2, 3]);
    assert!(aot.get_blocked());

    aot.invoke_set_crate(false);
    interpreted.invoke("set-crate", &[false.into()])?;
    let mut visited_bypass = false;
    for _ in 0..410 {
        tick(&mut aot, &interpreted)?;
        visited_bypass |= aot.get_position().z < -1.2;
        if aot.get_arrived() {
            break;
        }
    }
    assert!(
        visited_bypass && aot.get_arrived(),
        "worker ended at {:?}",
        aot.get_position()
    );
    assert_eq!(aot.get_anchor(), 3);
    assert_eq!(aot.get_deliveries(), 1);
    for _ in 0..20 {
        tick(&mut aot, &interpreted)?;
    }
    assert_eq!(aot.get_deliveries(), 1);
    Ok(())
}

#[test]
fn blocked_link_replans_back_through_the_last_reached_junction() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    aot.invoke_dispatch();
    interpreted.invoke("dispatch", &[])?;
    for _ in 0..110 {
        tick(&mut aot, &interpreted)?;
        if aot.get_position().x > -1.4 {
            break;
        }
    }
    assert_eq!(aot.get_anchor(), 1);
    assert!((-1.4..-1.2).contains(&aot.get_position().x));
    aot.invoke_set_gate(false);
    interpreted.invoke("set-gate", &[false.into()])?;
    tick(&mut aot, &interpreted)?;
    let closing_position = aot.get_position();
    assert!(aot.get_returning());
    assert_eq!(aot.model_route().snapshot(), [1, 4, 5, 2, 3]);
    for _ in 0..5 {
        tick(&mut aot, &interpreted)?;
    }
    assert!(aot.get_position().x < closing_position.x - 0.15);
    assert_eq!(aot.get_anchor(), 1);
    assert!((aot.get_position().z - closing_position.z).abs() < 0.025);
    Ok(())
}
