use gap_runner_ui::GapRunner;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{ComponentExt, GamepadEvent, PhysicsWorld3D, Point3D, Value, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn runners() -> TestResult<(GapRunner, Instance)> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("gap-runner.xr"),
        "examples/relay-outpost/gap-runner.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("GapRunner")?;
    let mut native = GapRunner::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    Ok((native, live))
}

fn compare(native: &GapRunner, live: &Instance) -> TestResult {
    for (name, value) in [
        ("position", Value::Point3D(native.get_position())),
        ("grounded", native.get_grounded().into()),
        ("jumps", native.get_jumps().into()),
        ("gamepad-axis", native.get_gamepad_axis().into()),
        ("reached", native.get_reached().into()),
        ("message", Value::String(native.get_message().into())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn advance(native: &mut GapRunner, live: &Instance) -> TestResult {
    native.invoke_advance();
    live.invoke("advance", &[])?;
    compare(native, live)
}

fn jump(native: &mut GapRunner, live: &Instance, expected: bool) -> TestResult {
    assert_eq!(native.invoke_jump(), expected);
    assert_eq!(live.invoke("jump", &[])?, Some(Value::Bool(expected)));
    compare(native, live)
}

#[test]
fn a_buffered_request_waits_for_landing_and_a_short_request_expires() -> TestResult {
    let (mut native, live) = runners()?;
    native.invoke_reset(true);
    live.invoke("reset", &[true.into()])?;
    assert!(!native.get_grounded());
    let original = native.get_position();
    jump(&mut native, &live, true)?;
    assert_eq!(native.get_position(), original);
    assert_eq!(native.get_jumps(), 0);
    for _ in 0..60 {
        advance(&mut native, &live)?;
        if native.get_grounded() {
            break;
        }
        assert_eq!(native.get_jumps(), 0, "jumped before touching the dock");
    }
    assert!(native.get_grounded());
    let on_dock = native.get_position().y;
    advance(&mut native, &live)?;
    assert!(native.get_position().y > on_dock && !native.get_grounded());
    assert_eq!(native.get_jumps(), 1);

    native.invoke_reset(true);
    live.invoke("reset", &[true.into()])?;
    native.set_buffer_seconds(0.002);
    live.set("buffer-seconds", 0.002.into())?;
    jump(&mut native, &live, true)?;
    for _ in 0..60 {
        advance(&mut native, &live)?;
    }
    assert!(native.get_grounded());
    assert_eq!(native.get_jumps(), 0);
    Ok(())
}

#[test]
fn leaving_the_dock_grants_one_jump_and_can_expire_before_it_is_used() -> TestResult {
    let (mut native, live) = runners()?;
    native.set_buffer_seconds(0.0);
    live.set("buffer-seconds", 0.0.into())?;
    for expired in [true, false] {
        native.invoke_reset(false);
        live.invoke("reset", &[false.into()])?;
        assert!(native.get_grounded());
        native.invoke_run();
        live.invoke("run", &[])?;
        for _ in 0..65 {
            advance(&mut native, &live)?;
            if !native.get_grounded() {
                break;
            }
        }
        assert!(!native.get_grounded());
        assert!(native.get_position().x < 0.45);
        if expired {
            for _ in 0..9 {
                advance(&mut native, &live)?;
            }
            jump(&mut native, &live, false)?;
        } else {
            jump(&mut native, &live, true)?;
            jump(&mut native, &live, false)?;
            for _ in 0..90 {
                advance(&mut native, &live)?;
                if native.get_reached() {
                    break;
                }
            }
            assert!(native.get_reached(), "ended at {:?}", native.get_position());
            assert_eq!(native.get_jumps(), 1);
        }
    }
    Ok(())
}

#[test]
fn gamepad_short_press_reaches_3d_physics_and_disconnect_stops_motion() -> TestResult {
    let (mut native, mut live) = runners()?;
    fn send(native: &mut GapRunner, live: &mut Instance, event: GamepadEvent) {
        native.gamepad_changed(event);
        live.gamepad_changed(event);
    }
    let walking = GamepadEvent {
        device: 1,
        connected: true,
        left_stick: Vector3D::new(0.8, 0.0, 0.0),
        ..GamepadEvent::default()
    };
    send(&mut native, &mut live, walking);
    let start = native.get_position();
    for _ in 0..6 {
        advance(&mut native, &live)?;
    }
    let walking_distance = native.get_position().x - start.x;
    assert!(walking_distance > 0.15);
    assert!(native.get_gamepad_axis() > 0.5);
    send(
        &mut native,
        &mut live,
        GamepadEvent {
            buttons: 1,
            ..walking
        },
    );
    send(&mut native, &mut live, walking);
    advance(&mut native, &live)?;
    assert_eq!(native.get_jumps(), 1);
    assert!(!native.get_grounded());
    send(&mut native, &mut live, GamepadEvent::disconnected(1));
    advance(&mut native, &live)?;
    assert_eq!(native.get_gamepad_axis(), 0.0);
    let stopped = native.get_position().x;
    for _ in 0..6 {
        advance(&mut native, &live)?;
    }
    let drift = (native.get_position().x - stopped).abs();
    assert!(
        drift < walking_distance * 0.01,
        "post-disconnect drift {drift} exceeded 1% of the driven movement {walking_distance}"
    );
    assert_eq!(native.get_jumps(), 1);
    Ok(())
}

#[test]
fn exact_expiry_and_teleport_are_honored_inside_a_substep_batch() {
    let world = PhysicsWorld3D::new(Vector3D::new(0.0, -11.0, 0.0), 0.1);
    let floor = world.add_box(
        Point3D::new(0.0, -0.1, 0.0),
        Vector3D::new(4.0, 0.2, 4.0),
        0.0,
        0.4,
        0.0,
    );
    let start = Point3D::new(0.0, 0.58, 0.0);
    let player = world.add_character(start, 0.25, 0.5);
    assert!(!world.request_character_jump(floor, 3.0, 1.0, 1.0));
    assert!(!world.request_character_jump(player, 3.0, 0.0, 1.0));
    assert!(!world.request_character_jump(player, 3.0, f64::INFINITY, 0.0));
    assert!(!world.request_character_jump(player, 3.0, 0.1, -1.0));
    assert!(world.request_character_jump(player, 3.0, 0.1, 0.0));
    assert_eq!(world.advance(0.2, 2), 2);
    assert!(!world.character_grounded(player));
    assert!(world.position(player).y > start.y);
    assert_eq!(world.character_jump_count(player), 1);

    assert!(world.teleport_character(player, start));
    assert!(world.request_character_jump(player, 3.0, 0.1, 0.0));
    assert!(world.teleport_character(player, start));
    assert_eq!(world.advance(0.2, 2), 2);
    assert!(world.character_grounded(player));
    assert!(world.position(player).y < start.y);
    assert_eq!(world.character_jump_count(player), 0);
}
