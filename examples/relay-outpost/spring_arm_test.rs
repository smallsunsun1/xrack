use spring_arm_ui::SpringArmTest;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point3D, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn check_parity(native: &SpringArmTest, interpreted: &Instance) -> TestResult {
    for (property, expected) in [
        ("eye", Value::Point3D(native.get_eye())),
        ("aim", Value::Quaternion3D(native.get_aim())),
        ("arm-length", Value::Float(native.get_arm_length())),
        ("blocked", Value::Bool(native.get_blocked())),
        ("impact", Value::PhysicsHit3D(native.get_impact())),
        ("thin-ray", Value::PhysicsHit3D(native.get_thin_ray())),
    ] {
        assert_eq!(interpreted.get(property)?, expected, "{property}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn spring_arm_checks_volume_and_reacts_to_the_current_physics_world() -> TestResult {
    const PATH: &str = "examples/relay-outpost/spring-arm.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("spring-arm.xr"), PATH, Default::default())?;
    let mut interpreted = Program::from_module(&preview.module)?.create("SpringArmTest")?;
    let mut native = SpringArmTest::new();
    let full_eye = Point3D::new(0.0, 1.0, 6.0);
    let pivot = Point3D::new(0.0, 1.0, 0.0);
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_eye(), full_eye);
    let orientation = native.get_aim();

    native.invoke_setup();
    interpreted.invoke("setup", &[])?;
    check_parity(&native, &interpreted)?;
    let impact = native.get_impact();
    assert!(native.get_blocked());
    assert_eq!(impact.body, native.get_wall());
    assert_eq!(native.get_thin_ray().body, 0);
    assert!((2.6..2.9).contains(&impact.distance), "{impact:?}");
    assert!((native.get_eye().z - (impact.distance - 0.1)).abs() < 1e-9);
    assert_eq!(native.get_aim(), orientation);

    native.set_groups(1);
    interpreted.set("groups", 1_i64.into())?;
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_eye(), full_eye, "filtered wall and sensor");

    native.set_ignore_player(false);
    interpreted.set("ignore-player", false.into())?;
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_impact().body, native.get_player());
    assert_eq!(native.get_eye(), pivot, "initial overlap");
    assert_eq!(native.get_aim(), orientation);
    native.set_ignore_player(true);
    interpreted.set("ignore-player", true.into())?;
    native.set_groups(2);
    interpreted.set("groups", 2_i64.into())?;

    native.set_enabled(false);
    interpreted.set("enabled", false.into())?;
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_eye(), full_eye);
    native.set_enabled(true);
    interpreted.set("enabled", true.into())?;
    assert_eq!(native.get_impact(), impact);

    native.invoke_move_wall(3.0);
    interpreted.invoke("move-wall", &[3.0.into()])?;
    check_parity(&native, &interpreted)?;
    assert!(
        native.get_blocked(),
        "target is applied on the physics step"
    );
    native.invoke_tick();
    interpreted.invoke("tick", &[])?;
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_eye(), full_eye);

    native.invoke_move_wall(0.0);
    interpreted.invoke("move-wall", &[0.0.into()])?;
    native.invoke_tick();
    interpreted.invoke("tick", &[])?;
    check_parity(&native, &interpreted)?;
    assert!(native.get_blocked());
    native.set_radius(0.0);
    interpreted.set("radius", 0.0.into())?;
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_eye(), full_eye);

    native.set_radius(0.35);
    interpreted.set("radius", 0.35.into())?;
    native.set_target(pivot);
    interpreted.set("target", pivot.into())?;
    check_parity(&native, &interpreted)?;
    assert_eq!(native.get_eye(), pivot);
    assert!(!native.get_blocked());
    Ok(())
}
