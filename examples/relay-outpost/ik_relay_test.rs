use ik_relay_ui::IKRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret() -> TestResult<Instance> {
    let path = "examples/relay-outpost/ik-relay.xr";
    let source = include_str!("ik-relay.xr");
    let preview = xrack_compiler::prepare_preview(source, path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    Ok(program.create("IKRelay")?)
}

fn length(a: Point3D, b: Point3D) -> f64 {
    (b.x - a.x).hypot(b.y - a.y).hypot(b.z - a.z)
}

fn check(aot: &IKRelay, live: &Instance) -> TestResult {
    for (name, expected) in [
        ("valid-2d", aot.get_valid_2d().into()),
        ("valid-3d", aot.get_valid_3d().into()),
        ("reached-2d", aot.get_reached_2d().into()),
        ("reached-3d", aot.get_reached_3d().into()),
        ("elbow-2d", Value::Point2D(aot.get_elbow_2d())),
        ("tip-2d", Value::Point2D(aot.get_tip_2d())),
        ("elbow-3d", Value::Point3D(aot.get_elbow_3d())),
        ("tip-3d", Value::Point3D(aot.get_tip_3d())),
        ("rig-tip-valid", aot.get_rig_tip_valid().into()),
        ("rig-end", Value::Point3D(aot.get_rig_end())),
    ] {
        assert_eq!(live.get(name)?, expected, "property {name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn aim(aot: &mut IKRelay, live: &Instance, x: f64, y: f64, z: f64) -> TestResult {
    aot.invoke_aim(x, y, z);
    live.invoke("aim", &[x.into(), y.into(), z.into()])?;
    check(aot, live)
}

#[test]
fn both_solvers_preserve_lengths_and_drive_the_imported_rig() -> TestResult {
    let mut aot = IKRelay::new();
    let live = interpret()?;
    for (x, y, z, planar_reached, spatial_reached, reach) in [
        (1.2, 0.5, 0.0, true, true, 1.3),
        (1.0, 0.6, 0.8, true, true, 2.0_f64.sqrt()),
        (1.8, 1.0, 1.5, true, false, 2.3),
        (3.0, 0.0, 0.0, false, false, 2.3),
        (0.0, 0.0, 0.0, false, false, 0.2),
    ] {
        aim(&mut aot, &live, x, y, z)?;
        assert!(aot.get_valid_2d() && aot.get_valid_3d());
        assert_eq!(aot.get_reached_2d(), planar_reached);
        assert_eq!(aot.get_reached_3d(), spatial_reached);
        let base = Point3D::new(0.0, 0.0, 0.0);
        let elbow = aot.get_elbow_3d();
        let tip = aot.get_tip_3d();
        assert!((length(base, elbow) - 1.25).abs() < 0.00001);
        assert!((length(elbow, tip) - 1.05).abs() < 0.00001);
        assert!((length(base, tip) - reach).abs() < 0.00001);
        assert!(aot.get_rig_tip_valid());
        assert!(
            length(aot.get_rig_end(), tip) < 0.00001,
            "rig tip {:?} should match solved tip {tip:?}",
            aot.get_rig_end()
        );
        if z == 0.0 {
            let flat = |p: xrack_runtime::Point2D| {
                Point3D::new((p.x.0 - 154.0) / 62.0, (133.0 - p.y.0) / 62.0, 0.0)
            };
            assert!(length(flat(aot.get_elbow_2d()), elbow) < 0.00001);
            assert!(length(flat(aot.get_tip_2d()), tip) < 0.00001);
        }
    }
    Ok(())
}

#[test]
fn flipping_the_bend_preserves_the_tip_and_invalid_input_recovers() -> TestResult {
    let mut aot = IKRelay::new();
    let live = interpret()?;
    aim(&mut aot, &live, 1.6, 0.0, 0.0)?;
    let before = aot.get_elbow_3d();
    assert!(before.y < 0.0);
    let tip = aot.get_tip_3d();
    aot.set_clockwise(false);
    live.set("clockwise", false.into())?;
    check(&aot, &live)?;
    assert!((aot.get_elbow_3d().y + before.y).abs() < 0.00001);
    assert_eq!(aot.get_tip_3d(), tip);
    assert!(
        length(aot.get_rig_end(), tip) < 0.00001,
        "rig tip {:?} should match solved tip {tip:?}",
        aot.get_rig_end()
    );

    aim(&mut aot, &live, f64::NAN, 0.0, 0.0)?;
    assert!(!aot.get_valid_2d());
    assert!(!aot.get_valid_3d());
    aim(&mut aot, &live, 1.0, 0.2, 0.5)?;
    assert!(aot.get_valid_2d() && aot.get_valid_3d());
    assert!(length(aot.get_tip_3d(), Point3D::new(1.0, 0.2, 0.5)) < 0.00001);
    Ok(())
}
