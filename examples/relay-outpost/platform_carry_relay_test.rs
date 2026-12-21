use platform_carry_relay_ui::PlatformCarryRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn components() -> TestResult<(PlatformCarryRelay, Instance)> {
    let path = "examples/relay-outpost/platform-carry-relay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("platform-carry-relay.xr"),
        path,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("PlatformCarryRelay")?;
    let mut aot = PlatformCarryRelay::new();
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    Ok((aot, live))
}

fn tick(aot: &mut PlatformCarryRelay, live: &Instance, x: f64, y: f64, axis: f64) -> TestResult {
    assert!(aot.invoke_tick(x, y, axis));
    assert_eq!(
        live.invoke("tick", &[x.into(), y.into(), axis.into()])?,
        Some(true.into())
    );
    for (name, expected) in [
        ("flat-carry", aot.get_flat_carry().into()),
        ("depth-carry", aot.get_depth_carry().into()),
        ("flat-phase", aot.get_flat_phase().into()),
        ("depth-phase", aot.get_depth_phase().into()),
        ("flat-x", aot.get_flat_x().into()),
        ("depth-x", aot.get_depth_x().into()),
    ] {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn riding_preserves_stance_and_wall_contact_clips_the_reported_carry() -> TestResult {
    let (mut aot, live) = components()?;
    assert!(aot.get_flat_grounded() && aot.get_depth_grounded());
    let flat_before = aot.get_flat_x();
    let depth_before = aot.get_depth_x();
    tick(&mut aot, &live, 1.40, 0.67, 0.0)?;
    assert!((aot.get_flat_x() - flat_before - 0.05).abs() < 0.00001);
    assert!((aot.get_depth_x() - depth_before - 0.05).abs() < 0.00001);
    assert!((aot.get_flat_carry().y.0 + 3.0).abs() < 0.00001);
    assert!((aot.get_depth_carry().y - 0.03).abs() < 0.00001);
    assert_eq!(aot.get_flat_phase(), 0.0);
    assert_eq!(aot.get_depth_phase(), 0.0);

    let mut flat_clipped = false;
    let mut depth_clipped = false;
    for index in 1..=59 {
        let before = [aot.get_flat_x(), aot.get_depth_x()];
        tick(&mut aot, &live, 1.40 + f64::from(index) * 0.05, 0.67, 0.0)?;
        let flat = aot.get_flat_carry().x.0 / 100.0;
        let depth = aot.get_depth_carry().x;
        assert!((aot.get_flat_x() - before[0] - flat).abs() < 0.00001);
        assert!((aot.get_depth_x() - before[1] - depth).abs() < 0.00025);
        assert_eq!(aot.get_flat_phase(), 0.0);
        assert_eq!(aot.get_depth_phase(), 0.0);
        flat_clipped |= flat < 0.049;
        depth_clipped |= depth < 0.049;
    }
    assert!(flat_clipped && depth_clipped);
    assert!(aot.get_flat_x() <= 3.84 && aot.get_depth_x() <= 3.84);
    Ok(())
}

#[test]
fn walking_on_the_deck_advances_gait_from_motion_relative_to_the_support() -> TestResult {
    let (mut aot, live) = components()?;
    for index in 1..=12 {
        let before = aot.get_depth_x();
        tick(&mut aot, &live, 1.35 + f64::from(index) * 0.02, 0.64, 1.0)?;
        let step = aot.get_depth_x() - before - aot.get_depth_carry().x;
        assert!((step - 1.0 / 60.0).abs() < 0.002, "tick {index}: {step}");
    }
    let cadence = 12.0 / (60.0 * 0.8);
    assert!((aot.get_flat_phase() - cadence).abs() < 0.00001);
    assert!((aot.get_depth_phase() - cadence).abs() < 0.002);
    assert!((aot.get_flat_x() - 1.79).abs() < 0.00001);
    assert!((aot.get_depth_x() - 1.79).abs() < 0.002);
    Ok(())
}

#[test]
fn rotating_support_motion_is_accumulated_across_a_step_batch() {
    let world = PhysicsWorld3D::new(Vector3D::new(0.0, -9.81, 0.0), 0.016);
    let platform = world.add_box(
        Point3D::new(0.0, -0.2, 0.0),
        Vector3D::new(3.2, 0.4, 2.0),
        1.0,
        0.5,
        0.0,
    );
    assert!(world.set_kinematic(platform, true));
    let rider = world.add_character(Point3D::new(0.55, 0.606, 0.0), 0.2, 0.8);
    assert!(rider > 0);
    for _ in 0..10 {
        assert!(world.step());
    }
    assert_eq!(world.character_support(rider), platform);
    let before = world.position(rider);
    assert!(world.set_kinematic_target(
        platform,
        Point3D::new(0.20, -0.2, 0.0),
        Vector3D::new(90.0, 0.0, 0.0),
    ));
    assert_eq!(world.advance(0.032, 2), 2);
    let after = world.position(rider);
    let carried = world.character_carried_motion(rider);
    assert!((carried.x - (after.x - before.x)).abs() < 0.00001);
    assert!((carried.z - (after.z - before.z)).abs() < 0.00001);
    assert!((carried.x + 0.35).abs() < 0.00001);
    assert!((carried.z + 0.55).abs() < 0.00001);
    assert_eq!(world.advance(0.0, 2), 0);
    assert_eq!(world.character_carried_motion(rider), carried);
    assert!(world.teleport_character(rider, after));
    assert_eq!(world.character_carried_motion(rider), Vector3D::default());
    assert!(world.step());
    assert_eq!(world.character_carried_motion(rider), Vector3D::default());
}
