use dock_hop_ui::DockHop;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn hops() -> TestResult<(DockHop, Instance)> {
    const FILE: &str = "examples/beacon-relay/dock-hop.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("dock-hop.xr"), FILE, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, FILE, None)?;
    let live = program.create("DockHop")?;
    let mut native = DockHop::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    Ok((native, live))
}

fn compare(native: &DockHop, live: &Instance) -> TestResult {
    for (property, expected) in [
        ("position", Value::Point2D(native.get_position())),
        ("grounded", native.get_grounded().into()),
        ("support", Value::String(native.get_support().into())),
        ("pending", native.get_pending().into()),
        ("jumps", native.get_jumps().into()),
        ("reached", native.get_reached().into()),
        ("message", Value::String(native.get_message().into())),
    ] {
        assert_eq!(live.get(property)?, expected, "{property}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn reset(native: &mut DockHop, live: &Instance, drop: bool) -> TestResult {
    native.invoke_reset(drop);
    live.invoke("reset", &[drop.into()])?;
    compare(native, live)
}

fn press(native: &mut DockHop, live: &Instance) -> TestResult {
    native.invoke_jump();
    live.invoke("jump", &[])?;
    Ok(())
}

fn step(native: &mut DockHop, live: &Instance, seconds: f64) -> TestResult {
    native.invoke_advance(seconds);
    live.invoke("advance", &[seconds.into()])?;
    compare(native, live)
}

#[test]
fn a_buffer_including_the_landing_boundary_jumps_on_the_next_step() -> TestResult {
    let (mut native, live) = hops()?;
    reset(&mut native, &live, true)?;
    native.set_buffer_seconds(0.25);
    live.set("buffer-seconds", 0.25.into())?;
    press(&mut native, &live)?;
    step(&mut native, &live, 0.25)?;
    assert_eq!(native.get_support(), "ferry");
    assert!(native.get_grounded() && native.get_pending());
    assert_eq!(native.get_jumps(), 0);
    let landing = native.get_position();
    step(&mut native, &live, 1.0 / 60.0)?;
    assert!(native.get_position().y.0 < landing.y.0);
    assert_eq!(native.get_jumps(), 1);
    assert!(!native.get_pending());
    assert!(native.get_support().is_empty());

    reset(&mut native, &live, true)?;
    native.set_buffer_seconds(0.01);
    live.set("buffer-seconds", 0.01.into())?;
    press(&mut native, &live)?;
    for _ in 0..28 {
        step(&mut native, &live, 1.0 / 60.0)?;
    }
    assert!(native.get_grounded() && !native.get_pending());
    assert_eq!(native.get_jumps(), 0);
    Ok(())
}

#[test]
fn leaving_the_moving_ferry_allows_one_coyote_jump_before_the_window_expires() -> TestResult {
    let (mut native, live) = hops()?;
    native.set_buffer_enabled(false);
    live.set("buffer-enabled", false.into())?;
    for expired in [true, false] {
        reset(&mut native, &live, false)?;
        assert_eq!(native.get_support(), "ferry");
        native.invoke_run_right();
        live.invoke("run-right", &[])?;
        for _ in 0..50 {
            step(&mut native, &live, 1.0 / 60.0)?;
            if !native.get_grounded() {
                break;
            }
        }
        assert!(!native.get_grounded());
        if expired {
            for _ in 0..9 {
                step(&mut native, &live, 1.0 / 60.0)?;
            }
            assert!(!native.get_grounded());
            press(&mut native, &live)?;
            step(&mut native, &live, 1.0 / 60.0)?;
            assert_eq!(native.get_jumps(), 0);
        } else {
            press(&mut native, &live)?;
            step(&mut native, &live, 1.0 / 60.0)?;
            assert_eq!(native.get_jumps(), 1);
            press(&mut native, &live)?;
            step(&mut native, &live, 1.0 / 60.0)?;
            assert_eq!(native.get_jumps(), 1);
            for _ in 0..60 {
                step(&mut native, &live, 1.0 / 60.0)?;
                if native.get_reached() {
                    break;
                }
            }
            assert!(native.get_reached(), "reached {:?}", native.get_position());
        }
    }
    Ok(())
}

#[test]
fn deliberate_drops_and_teleports_clear_pending_requests() -> TestResult {
    let (mut native, live) = hops()?;
    for teleport in [true, false] {
        reset(&mut native, &live, true)?;
        press(&mut native, &live)?;
        step(&mut native, &live, 0.25)?;
        assert!(native.get_pending() && native.get_grounded());
        if teleport {
            reset(&mut native, &live, false)?;
            assert!(native.get_grounded());
        } else {
            assert!(native.invoke_drop_through());
            assert_eq!(live.invoke("drop-through", &[])?, Some(Value::Bool(true)));
            assert!(!native.get_grounded());
        }
        assert!(!native.get_pending());
        step(&mut native, &live, 1.0 / 60.0)?;
        assert_eq!(native.get_jumps(), 0);
    }
    Ok(())
}
