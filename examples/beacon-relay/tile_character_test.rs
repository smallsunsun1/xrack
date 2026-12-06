use tile_character_ui::TileCharacterProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Vector2D};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

fn check_parity(native: &TileCharacterProbe, interpreted: &Instance) -> TestResult {
    for (property, expected) in [
        ("position", native.get_position().into()),
        ("velocity", native.get_velocity().into()),
        ("floor-cell", native.get_floor_cell().into()),
        ("grounded", native.get_grounded().into()),
        ("wall", native.get_wall().into()),
        ("ceiling", native.get_ceiling().into()),
        ("landings", native.get_landings().into()),
        ("last-floor", native.get_last_floor().into()),
    ] {
        assert_eq!(interpreted.get(property)?, expected, "{property}");
    }
    assert_eq!(interpreted.take_error(), None);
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
    const PATH: &str = "examples/beacon-relay/tile-character.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("tile-character.xr"),
        PATH,
        Default::default(),
    )?;
    let mut interpreted = Program::from_module(&preview.module)?.create("TileCharacterProbe")?;
    let mut native = TileCharacterProbe::new();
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
