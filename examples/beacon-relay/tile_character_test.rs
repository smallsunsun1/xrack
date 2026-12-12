use tile_character_ui::TileCharacterProbe;
use wall_relay_ui::WallRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Vector2D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

fn characters() -> TestResult<(TileCharacterProbe, Instance)> {
    const PATH: &str = "examples/beacon-relay/tile-character.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("tile-character.xr"),
        PATH,
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("TileCharacterProbe")?;
    Ok((TileCharacterProbe::new(), interpreted))
}

fn check_parity(native: &TileCharacterProbe, interpreted: &Instance) -> TestResult {
    for (property, expected) in [
        ("position", native.get_position().into()),
        ("velocity", native.get_velocity().into()),
        ("floor-cell", native.get_floor_cell().into()),
        ("grounded", native.get_grounded().into()),
        ("on-platform", native.get_on_platform().into()),
        ("dropping", native.get_dropping().into()),
        ("drop-accepted", native.get_drop_accepted().into()),
        ("wall", native.get_wall().into()),
        ("ceiling", native.get_ceiling().into()),
        ("wall-side", native.get_wall_side().into()),
        ("wall-sliding", native.get_wall_sliding().into()),
        ("wall-kicks", native.get_wall_kicks().into()),
        ("launch-side", native.get_launch_side().into()),
        ("jumps", native.get_jumps().into()),
        ("jump-pending", native.get_jump_pending().into()),
        ("landings", native.get_landings().into()),
        ("last-floor", native.get_last_floor().into()),
    ] {
        assert_eq!(interpreted.get(property)?, expected, "{property}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn wall_sliding_depends_on_intent_and_solid_side_contact() -> TestResult {
    let (mut native, mut interpreted) = characters()?;
    native.set_wall_slide_speed(Length(48.0));
    interpreted.set("wall-slide-speed", Length(48.0).into())?;
    native.set_wall_jump_speed(Length(240.0));
    interpreted.set("wall-jump-speed", Length(240.0).into())?;

    place(&mut native, &mut interpreted, point(15.0, 48.0))?;
    sample(&mut native, &mut interpreted, 0.1, 1.0, false)?;
    assert_eq!(native.get_wall_side(), 1);
    assert!(native.get_wall_sliding());
    assert_eq!(native.get_velocity().y, Length(48.0));
    sample(&mut native, &mut interpreted, 0.02, -1.0, false)?;
    assert!(!native.get_wall_sliding());
    assert_eq!(native.get_velocity().y, Length(66.0));

    // A corner and the side of a one-way tile cannot launch a wall jump.
    for position in [point(15.0, 35.0), point(75.0, 48.0)] {
        place(&mut native, &mut interpreted, position)?;
        sample(&mut native, &mut interpreted, 0.01, 0.0, true)?;
        assert_eq!(native.get_jumps(), 0);
        assert!(!native.get_wall_sliding());
    }
    Ok(())
}

#[test]
fn the_wall_contact_consumes_a_buffer_and_the_kick_overrides_held_input() -> TestResult {
    let (mut native, mut interpreted) = characters()?;
    native.set_wall_jump_speed(Length(240.0));
    interpreted.set("wall-jump-speed", Length(240.0).into())?;
    native.set_jump_buffer_seconds(0.15);
    interpreted.set("jump-buffer-seconds", 0.15.into())?;
    place(&mut native, &mut interpreted, point(12.0, 45.0))?;
    sample(&mut native, &mut interpreted, 0.02, 1.0, true)?;
    assert_eq!(native.get_wall_side(), 1);
    assert!(native.get_jump_pending());
    assert_eq!(native.get_jumps(), 0);
    sample(&mut native, &mut interpreted, 0.02, 1.0, false)?;
    assert_eq!(native.get_jumps(), 1);
    assert_eq!(native.get_wall_kicks(), 1);
    assert_eq!(native.get_launch_side(), 1);
    assert!(!native.get_jump_pending());
    assert_eq!(native.get_velocity().x, Length(-240.0));
    let launch = native.get_position();
    sample(&mut native, &mut interpreted, 0.02, 1.0, false)?;
    assert!(native.get_position().x.0 < launch.x.0);

    place(&mut native, &mut interpreted, point(45.0, 48.0))?;
    sample(&mut native, &mut interpreted, 0.02, -1.0, true)?;
    assert_eq!(native.get_launch_side(), -1);
    assert_eq!(native.get_velocity().x, Length(240.0));

    place(&mut native, &mut interpreted, point(55.0, 95.0))?;
    assert!(native.get_grounded());
    sample(&mut native, &mut interpreted, 0.02, 0.0, true)?;
    assert_eq!(native.get_jumps(), 1);
    assert_eq!(native.get_wall_kicks(), 2, "the floor jump has priority");
    Ok(())
}

#[test]
fn wall_relay_practice_climbs_to_the_beacon_on_both_backends() -> TestResult {
    const PATH: &str = "examples/beacon-relay/wall-relay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("wall-relay.xr"), PATH, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let live = program.create("WallRelay")?;
    let mut native = WallRelay::new();
    native.set_realtime(false);
    live.set("realtime", false.into())?;
    native.invoke_start_practice();
    live.invoke("start-practice", &[])?;
    let step = 1.0 / 60.0;
    for _ in 0..250 {
        native.invoke_advance(step);
        live.invoke("advance", &[step.into()])?;
        assert_eq!(live.get("position")?, native.get_position().into());
        assert_eq!(live.get("wall-kicks")?, native.get_wall_kicks().into());
        if native.get_won() {
            break;
        }
    }
    assert!(native.get_won(), "{:?}", native.get_position());
    assert!(native.get_wall_kicks() >= 3);
    assert_eq!(live.get("won")?, true.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn jump_through_and_drop_to_each_lower_surface_on_both_backends() -> TestResult {
    let (mut native, mut interpreted) = characters()?;
    let dt = 1.0 / 60.0;
    place(&mut native, &mut interpreted, point(90.0, 95.0))?;
    sample(&mut native, &mut interpreted, 40.0 / 340.0, 0.0, true)?;
    assert_eq!(native.get_position(), point(90.0, 55.0));
    assert!(
        !native.get_grounded(),
        "touching a top face while ascending is not a landing"
    );
    place(&mut native, &mut interpreted, point(90.0, 95.0))?;
    sample(&mut native, &mut interpreted, dt, 0.0, true)?;
    let mut crossed_upper = false;
    for _ in 0..90 {
        sample(&mut native, &mut interpreted, dt, 0.0, false)?;
        assert!(!native.get_ceiling());
        crossed_upper |= native.get_position().y.0 < 35.0;
        if native.get_grounded() {
            break;
        }
    }
    assert!(crossed_upper && native.get_on_platform());
    assert_eq!(native.get_position(), point(90.0, 35.0));
    assert_eq!(native.get_floor_cell(), 16);
    assert_eq!(native.get_landings(), 1);

    for (expected_y, cell, landings) in [(55.0, 22, 2), (95.0, 34, 3)] {
        native.invoke_drop();
        interpreted.invoke("drop", &[])?;
        check_parity(&native, &interpreted)?;
        assert!(native.get_drop_accepted() && native.get_dropping());
        assert!(!native.get_grounded());
        for _ in 0..60 {
            sample(&mut native, &mut interpreted, dt, 0.0, false)?;
            if native.get_grounded() {
                break;
            }
        }
        assert_eq!(native.get_position(), point(90.0, expected_y));
        assert_eq!(native.get_floor_cell(), cell);
        assert_eq!(native.get_landings(), landings);
        assert!(!native.get_dropping());
    }
    native.invoke_drop();
    interpreted.invoke("drop", &[])?;
    check_parity(&native, &interpreted)?;
    assert!(!native.get_drop_accepted());

    // A solid beside a one-way tile supports a body straddling their seam.
    native.invoke_set_tile(17, 1);
    interpreted.invoke("set-tile", &[17_i64.into(), 1_i64.into()])?;
    place(&mut native, &mut interpreted, point(100.0, 35.0))?;
    assert_eq!(native.get_floor_cell(), 17);
    assert!(!native.get_on_platform());
    native.invoke_drop();
    interpreted.invoke("drop", &[])?;
    check_parity(&native, &interpreted)?;
    assert!(!native.get_drop_accepted());
    Ok(())
}

fn sample(
    native: &mut TileCharacterProbe,
    interpreted: &mut Instance,
    seconds: f64,
    horizontal: f64,
    jump: bool,
) -> TestResult {
    native.invoke_sample(seconds, horizontal, jump);
    interpreted.invoke("sample", &[seconds.into(), horizontal.into(), jump.into()])?;
    check_parity(native, interpreted)
}

fn place(
    native: &mut TileCharacterProbe,
    interpreted: &mut Instance,
    target: Point2D,
) -> TestResult {
    native.invoke_place(target);
    interpreted.invoke("place", &[target.into()])?;
    check_parity(native, interpreted)
}

#[test]
fn fixed_steps_land_jump_and_stop_at_tile_faces_on_both_backends() -> TestResult {
    let (mut native, mut interpreted) = characters()?;
    let step = 1.0 / 60.0;
    check_parity(&native, &interpreted)?;
    assert!(!native.get_grounded());
    for _ in 0..30 {
        sample(&mut native, &mut interpreted, step, 0.0, false)?;
    }
    assert_eq!(native.get_position(), point(30.0, 95.0));
    assert_eq!(native.get_velocity(), Vector2D::default());
    assert!(native.get_grounded());
    assert_eq!(native.get_landings(), 1);
    assert_eq!(native.get_last_floor(), 31);

    // A held direction stops at the wall without dropping the floor contact.
    sample(&mut native, &mut interpreted, 1.0, 1.0, false)?;
    assert_eq!(native.get_position(), point(55.0, 95.0));
    assert_eq!(native.get_velocity(), Vector2D::default());
    assert!(native.get_wall());
    assert!(native.get_grounded());
    assert_eq!(native.get_landings(), 1);
    sample(&mut native, &mut interpreted, step, 0.0, false)?;
    assert!(!native.get_wall());

    place(&mut native, &mut interpreted, point(30.0, 95.0))?;
    assert!(native.get_grounded());
    sample(&mut native, &mut interpreted, step, 0.0, true)?;
    assert!(!native.get_grounded());
    assert!(native.get_velocity().y.0 < 0.0);
    for _ in 0..20 {
        sample(&mut native, &mut interpreted, step, 0.0, false)?;
        if native.get_ceiling() {
            break;
        }
    }
    assert!(native.get_ceiling());
    assert_eq!(native.get_position(), point(30.0, 65.0));
    assert_eq!(native.get_velocity(), Vector2D::default());
    sample(&mut native, &mut interpreted, step, 0.0, true)?;
    assert!(native.get_velocity().y.0 > 0.0);
    assert!(!native.get_ceiling());
    for _ in 0..30 {
        sample(&mut native, &mut interpreted, step, 0.0, false)?;
    }
    assert_eq!(native.get_position(), point(30.0, 95.0));
    assert_eq!(native.get_landings(), 2);

    // A corner touching the map is not a support surface.
    place(&mut native, &mut interpreted, point(-5.0, 95.0))?;
    assert_eq!(native.get_floor_cell(), -1);
    place(&mut native, &mut interpreted, point(-4.5, 95.0))?;
    assert_eq!(native.get_floor_cell(), 30);
    sample(&mut native, &mut interpreted, 0.0, -1.0, true)?;
    assert_eq!(native.get_position(), point(-4.5, 95.0));
    assert_eq!(native.get_landings(), 2);

    for (tile, contact) in [(0_i64, -1), (1, 30)] {
        native.invoke_set_tile(30, tile);
        interpreted.invoke("set-tile", &[30_i64.into(), tile.into()])?;
        check_parity(&native, &interpreted)?;
        assert_eq!(native.get_floor_cell(), contact);
        assert_eq!(native.get_position(), point(-4.5, 95.0));
    }
    Ok(())
}

#[test]
fn grounded_step_respects_height_and_overhead_clearance() -> TestResult {
    let (mut native, mut interpreted) = characters()?;
    for (height, target, stopped) in [
        (0.0, point(55.0, 95.0), true),
        (19.0, point(55.0, 95.0), true),
        (20.0, point(61.0, 75.0), false),
    ] {
        native.set_step_height(Length(height));
        interpreted.set("step-height", Length(height).into())?;
        place(&mut native, &mut interpreted, point(45.0, 95.0))?;
        sample(&mut native, &mut interpreted, 0.1, 1.0, false)?;
        assert_eq!(native.get_position(), target);
        assert_eq!(native.get_wall(), stopped);
        assert!(native.get_grounded());
    }
    native.invoke_set_tile(20, 1);
    interpreted.invoke("set-tile", &[20_i64.into(), 1_i64.into()])?;
    place(&mut native, &mut interpreted, point(45.0, 95.0))?;
    sample(&mut native, &mut interpreted, 0.1, 1.0, false)?;
    assert_eq!(native.get_position(), point(55.0, 95.0));
    assert!(native.get_wall());
    Ok(())
}
