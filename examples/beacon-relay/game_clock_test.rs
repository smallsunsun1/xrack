use std::time::{Duration, Instant};

use relay_ui::BeaconRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, Length, Node, Point3D, TimerQueue, Value};

#[derive(Default)]
struct Driver {
    clocks: TimerQueue,
    cache: xrack_layout::FrameCache,
    input: xrack_layout::Interaction,
}

impl Driver {
    fn settle(&mut self, ui: &mut impl Component, now: Instant) {
        let size = xrack_layout::Size::new(800.0, 460.0);
        for _ in 0..12 {
            let frame = self
                .cache
                .prepare(ui.render_shared(), size, &self.input, |scene| {
                    xrack_layout::prepare_scene_with_input(
                        ui,
                        scene,
                        size,
                        &mut xrack_testing::FixedText,
                        &self.input,
                    )
                });
            if xrack_runtime::dispatch_loader_events(ui, frame.scene()) {
                self.clocks.sync(now, frame.window_effects().timers());
                return;
            }
        }
        panic!("scene events did not settle");
    }
}

fn frame(driver: &mut Driver, ui: &mut impl Component, now: Instant) -> usize {
    driver.settle(ui, now);
    let mut fired = 0;
    for delivery in driver.clocks.frame_deliveries(now) {
        if driver.clocks.frame_delivery_is_current(&delivery) && delivery.fire() {
            fired += 1;
            driver.settle(ui, now);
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
        ("drone-x", Value::Float(aot.get_drone_x())),
        ("drone-y", Value::Float(aot.get_drone_y())),
        ("drone-moving", Value::Bool(aot.get_drone_moving())),
        ("beacons", Value::Int(aot.get_beacons())),
        ("playing", Value::Bool(aot.get_playing())),
        ("paused", Value::Bool(aot.get_paused())),
        ("speed", Value::Float(aot.get_speed())),
    ] {
        assert_eq!(interp.get(name), Ok(expected), "{name}");
    }
    assert_eq!(interp.take_error(), None);
}

fn verify_board_and_scene(
    ui: &impl Component,
    x: f64,
    y: f64,
    drone: [f64; 2],
) -> Result<(), &'static str> {
    fn named<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
        if node.element_id() == Some(id) {
            return Some(node);
        }
        node.children.iter().find_map(|child| named(child, id))
    }

    let scene = ui.render_shared();
    let rover = named(&scene, "rover").ok_or("missing rover on the game board")?;
    assert_eq!(
        rover.properties.get("x"),
        Some(xrack_runtime::PropertyRef::Length(Length(27.0 + 36.0 * x)))
    );
    assert_eq!(
        rover.properties.get("y"),
        Some(xrack_runtime::PropertyRef::Length(Length(9.0 + 36.0 * y)))
    );
    let stage = named(&scene, "stage").ok_or("missing 3D stage")?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = stage.properties.get("model")
    else {
        return Err("missing 3D scene model");
    };
    let position = model
        .map_position("rover-solid", "", Point3D::default())
        .ok_or("missing rover position in the 3D scene")?;
    assert!((position.x - (x - 4.0)).abs() < 1e-5);
    assert!((position.z - (y - 3.0)).abs() < 1e-5);
    let body = named(&scene, "drone").ok_or("missing drone on the game board")?;
    assert_eq!(
        body.properties.get("x"),
        Some(xrack_runtime::PropertyRef::Length(Length(
            30.0 + 36.0 * drone[0]
        )))
    );
    let world = model
        .map_position("drone-solid", "", Point3D::default())
        .ok_or("missing drone position in the 3D scene")?;
    assert!((world.x - (drone[0] - 4.0)).abs() < 1e-5 && (world.z - (drone[1] - 3.0)).abs() < 1e-5);
    let inspection = model.inspection_nodes();
    let walls: Vec<_> = inspection
        .iter()
        .filter(|node| {
            node.kind == "Model3D" && node.visible && node.id.rsplit('/').next() == Some("wall")
        })
        .collect();
    assert_eq!(walls.len(), 15, "one model per solid map cell");
    assert!(
        walls
            .iter()
            .any(|wall| wall.world_position[0] == -3.0 && wall.world_position[2] == 0.0)
    );
    Ok(())
}

#[test]
fn fixed_updates_and_game_state_match_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/relay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("relay.xr"), SOURCE, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let mut interp = program.create("BeaconRelay")?;
    let mut aot = BeaconRelay::new();
    let mut native_clock = Driver::default();
    let mut preview_clock = Driver::default();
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
        assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), count);
        assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), count);
        assert_eq!(aot.get_tick(), tick);
        assert_eq!(aot.get_elapsed(), tick as f64 / 60.0);
        verify_views(&aot, &interp);
    }
    assert!((aot.get_player_x() - (1.0 + 28.0 / 60.0)).abs() < 1e-12);
    verify_board_and_scene(&aot, aot.get_player_x(), aot.get_player_y(), [2.0, 4.0])?;
    verify_board_and_scene(&interp, aot.get_player_x(), aot.get_player_y(), [2.0, 4.0])?;

    native_clock.clocks.reset_frame_baselines();
    preview_clock.clocks.reset_frame_baselines();
    for (ms, count, tick) in [(10_000, 0, 7), (10_009, 1, 8)] {
        assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), count);
        assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), count);
        assert_eq!(aot.get_tick(), tick);
        verify_views(&aot, &interp);
    }
    aot.set_rate(30);
    interp.set("rate", 30_i64.into())?;
    for (ms, count, tick) in [(10_010, 0, 8), (10_044, 1, 1)] {
        assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), count);
        assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), count);
        assert_eq!(aot.get_tick(), tick);
        verify_views(&aot, &interp);
    }

    aot.invoke_reset();
    interp.invoke("reset", &[])?;
    verify_views(&aot, &interp);
    aot.invoke_steer(0, 1);
    interp.invoke("steer", &[0_i64.into(), 1_i64.into()])?;
    for (ms, expected) in [(10_100, 0), (10_300, 4), (10_500, 4)] {
        assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), expected);
        assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), expected);
        verify_views(&aot, &interp);
    }
    assert!((aot.get_player_y() - 2.2).abs() < 1e-12);
    assert_eq!(aot.get_beacons(), 0);
    aot.invoke_reset();
    interp.invoke("reset", &[])?;
    let mut ms = 11_000;
    assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), 0);
    assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), 0);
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
            let count = frame(&mut native_clock, &mut aot, at(ms));
            assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), count);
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
    assert_eq!(frame(&mut native_clock, &mut aot, at(ms + 1_000)), 0);
    assert_eq!(frame(&mut preview_clock, &mut interp, at(ms + 1_000)), 0);
    aot.invoke_reset();
    interp.invoke("reset", &[])?;
    verify_views(&aot, &interp);
    assert_eq!(
        (aot.get_tick(), aot.get_beacons(), aot.get_playing()),
        (0, 0, true)
    );
    aot.set_rate(1);
    interp.set("rate", 1_i64.into())?;
    aot.invoke_send_drone(25);
    interp.invoke("send-drone", &[25_i64.into()])?;
    assert!(aot.get_drone_moving());
    ms += 2_000;
    assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), 0);
    assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), 0);
    for _ in 0..6 {
        ms += 1_000;
        assert_eq!(frame(&mut native_clock, &mut aot, at(ms)), 1);
        assert_eq!(frame(&mut preview_clock, &mut interp, at(ms)), 1);
        verify_views(&aot, &interp);
        if !aot.get_drone_moving() {
            break;
        }
    }
    assert!(!aot.get_drone_moving());
    assert_eq!([aot.get_drone_x(), aot.get_drone_y()], [7.0, 2.0]);
    verify_board_and_scene(&aot, 1.0, 2.0, [7.0, 2.0])?;
    verify_board_and_scene(&interp, 1.0, 2.0, [7.0, 2.0])?;
    Ok(())
}

#[test]
fn suspension_and_time_scale_keep_the_same_fixed_simulation_step()
-> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/beacon-relay/relay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("relay.xr"), SOURCE, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let mut interp = program.create("BeaconRelay")?;
    let mut aot = BeaconRelay::new();
    let mut native_clock = Driver::default();
    let mut preview_clock = Driver::default();
    let start = Instant::now();

    aot.invoke_steer(1, 0);
    interp.invoke("steer", &[1_i64.into(), 0_i64.into()])?;

    for (ms, paused, speed, count, tick) in [
        (0, false, 1.0, 0, 0),
        (25, false, 1.0, 1, 1),
        (26, true, 1.0, 0, 1),
        (1_000, true, 2.0, 0, 1),
        (4_000, true, 0.5, 0, 1),
        (6_000, false, 0.5, 0, 1),
        (6_015, false, 0.5, 0, 1),
        (6_017, false, 0.5, 1, 2),
        (6_047, false, 0.5, 0, 2),
        (6_051, false, 0.5, 1, 3),
        (6_052, false, 2.0, 0, 3),
        (6_077, false, 2.0, 3, 6),
        (6_102, false, 2.0, 3, 9),
    ] {
        aot.set_paused(paused);
        interp.set("paused", paused.into())?;
        aot.set_speed(speed);
        interp.set("speed", speed.into())?;
        let now = start + Duration::from_millis(ms);
        assert_eq!(frame(&mut native_clock, &mut aot, now), count, "{ms}");
        assert_eq!(frame(&mut preview_clock, &mut interp, now), count, "{ms}");
        assert_eq!(native_clock.clocks.has_frame_animations(), !paused);
        assert_eq!(preview_clock.clocks.has_frame_animations(), !paused);
        assert!(aot.get_playing());
        assert_eq!(aot.get_tick(), tick, "{ms}");
        assert_eq!(aot.get_elapsed(), tick as f64 / 60.0);
        assert!((aot.get_player_x() - (1.0 + 4.0 * tick as f64 / 60.0)).abs() < 1e-12);
        verify_views(&aot, &interp);
    }
    verify_board_and_scene(&aot, aot.get_player_x(), aot.get_player_y(), [2.0, 4.0])?;
    verify_board_and_scene(&interp, aot.get_player_x(), aot.get_player_y(), [2.0, 4.0])?;
    Ok(())
}
