use std::time::{Duration, Instant};

use relay_ui::BeaconRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Length, Node, Point3D, TimerQueue, Value};

fn frame(clock: &mut TimerQueue, ui: &impl Component, now: Instant) -> usize {
    clock.sync(now, &ui.render_shared().timers());
    let mut fired = 0;
    for delivery in clock.frame_deliveries(now) {
        if clock.frame_delivery_is_current(&delivery) && delivery.fire() {
            fired += 1;
            clock.sync(now, &ui.render_shared().timers());
        }
    }
    fired
}

fn verify_views(aot: &BeaconRelay, interp: &Instance) {
    for (name, expected) in [
        ("tick", Value::Int(aot.get_tick())),
        ("elapsed", Value::Float(aot.get_elapsed())),
        ("player-x", Value::Float(aot.get_player_x())),
        ("player-y", Value::Float(aot.get_player_y())),
        ("beacons", Value::Int(aot.get_beacons())),
        ("playing", Value::Bool(aot.get_playing())),
    ] {
        assert_eq!(interp.get(name), Ok(expected), "{name}");
    }
    assert_eq!(interp.take_error(), None);
}

fn verify_board_and_scene(ui: &impl Component, x: f64, y: f64) {
    fn named<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
        if node.element_id() == Some(id) {
            return Some(node);
        }
        node.children.iter().find_map(|child| named(child, id))
    }

    let scene = ui.render_shared();
    let rover = named(&scene, "rover").unwrap();
    assert_eq!(
        rover.properties.get("x"),
        Some(&Value::Length(Length(27.0 + 36.0 * x)))
    );
    assert_eq!(
        rover.properties.get("y"),
        Some(&Value::Length(Length(3.0 + 37.0 * y)))
    );
    let stage = named(&scene, "stage").unwrap();
    let Some(Value::SceneObjects(model)) = stage.properties.get("model") else {
        panic!("missing 3D scene model");
    };
    let position = model
        .map_position("rover-solid", "", Point3D::default())
        .unwrap();
    assert!((position.x - (x - 4.0)).abs() < 1e-5);
    assert!((position.z - (y - 3.0)).abs() < 1e-5);
}

#[test]
fn fixed_updates_and_game_state_match_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/relay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("relay.xr"), SOURCE, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let interp = program.create("BeaconRelay")?;
    let mut aot = BeaconRelay::new();
    let mut native_clock = TimerQueue::default();
    let mut preview_clock = TimerQueue::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    aot.invoke_steer(1, 0);
    interp.invoke("steer", &[1_i64.into(), 0_i64.into()])?;
    for (ms, count, tick) in [
        (0, 0, 0),
        (8, 0, 0),
        (17, 1, 1),
        (55, 2, 3),
        (200, 4, 7),
        (208, 0, 7),
    ] {
        assert_eq!(frame(&mut native_clock, &aot, at(ms)), count);
        assert_eq!(frame(&mut preview_clock, &interp, at(ms)), count);
        assert_eq!(aot.get_tick(), tick);
        assert_eq!(aot.get_elapsed(), tick as f64 / 60.0);
        verify_views(&aot, &interp);
    }
    assert!((aot.get_player_x() - (1.0 + 28.0 / 60.0)).abs() < 1e-12);
    verify_board_and_scene(&aot, aot.get_player_x(), aot.get_player_y());
    verify_board_and_scene(&interp, aot.get_player_x(), aot.get_player_y());

    native_clock.reset_frame_baselines();
    preview_clock.reset_frame_baselines();
    for (ms, count, tick) in [(10_000, 0, 7), (10_009, 1, 8)] {
        assert_eq!(frame(&mut native_clock, &aot, at(ms)), count);
        assert_eq!(frame(&mut preview_clock, &interp, at(ms)), count);
        assert_eq!(aot.get_tick(), tick);
        verify_views(&aot, &interp);
    }
    aot.set_rate(30);
    interp.set("rate", 30_i64.into())?;
    for (ms, count, tick) in [(10_010, 0, 8), (10_044, 1, 1)] {
        assert_eq!(frame(&mut native_clock, &aot, at(ms)), count);
        assert_eq!(frame(&mut preview_clock, &interp, at(ms)), count);
        assert_eq!(aot.get_tick(), tick);
        verify_views(&aot, &interp);
    }

    aot.invoke_reset();
    interp.invoke("reset", &[])?;
    verify_views(&aot, &interp);
    let mut ms = 11_000;
    assert_eq!(frame(&mut native_clock, &aot, at(ms)), 0);
    assert_eq!(frame(&mut preview_clock, &interp, at(ms)), 0);
    for (dx, dy, score, start_x, start_y) in [
        (1, 0, 1, None, None),
        (-1, 0, 1, Some(3.0), None),
        (0, 1, 2, None, None),
        (0, -1, 2, None, Some(1.0)),
        (1, 0, 3, None, None),
    ] {
        aot.invoke_steer(dx, dy);
        interp.invoke("steer", &[dx.into(), dy.into()])?;
        for _ in 0..130 {
            let stops_this_batch = score == 3 && (6.55..6.72).contains(&aot.get_player_x());
            ms += if stops_this_batch { 200 } else { 17 };
            let count = frame(&mut native_clock, &aot, at(ms));
            assert_eq!(frame(&mut preview_clock, &interp, at(ms)), count);
            verify_views(&aot, &interp);
            if stops_this_batch {
                assert_eq!(
                    count, 1,
                    "stop must discard the other three scheduled ticks"
                );
                assert!(!aot.get_playing());
            }
            let arrived = start_x.is_some_and(|x: f64| (aot.get_player_x() - x).abs() < 0.10)
                || start_y.is_some_and(|y: f64| (aot.get_player_y() - y).abs() < 0.10)
                || start_x.is_none() && start_y.is_none() && aot.get_beacons() == score;
            if arrived {
                break;
            }
        }
        assert_eq!(aot.get_beacons(), score);
    }
    assert!(!aot.get_playing());
    assert_eq!(frame(&mut native_clock, &aot, at(ms + 1_000)), 0);
    assert_eq!(frame(&mut preview_clock, &interp, at(ms + 1_000)), 0);
    aot.invoke_reset();
    interp.invoke("reset", &[])?;
    verify_views(&aot, &interp);
    assert_eq!(
        (aot.get_tick(), aot.get_beacons(), aot.get_playing()),
        (0, 0, true)
    );
    Ok(())
}
