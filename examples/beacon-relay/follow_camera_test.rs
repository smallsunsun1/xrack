use follow_camera_ui::FollowCameraProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Value, Vector2D};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn point(x: f64, y: f64) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

fn pair() -> Result<(FollowCameraProbe, Instance), Box<dyn std::error::Error>> {
    const PATH: &str = "examples/beacon-relay/follow-camera.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("follow-camera.xr"),
        PATH,
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("FollowCameraProbe")?;
    Ok((FollowCameraProbe::new(), interpreted))
}

fn verify(native: &FollowCameraProbe, interpreted: &Instance) -> TestResult {
    for (name, value) in [
        ("follow-center", Value::Point2D(native.get_follow_center())),
        ("center", Value::Point2D(native.get_center())),
        ("shake-offset", Value::Vector2D(native.get_shake_offset())),
        ("shaking", Value::Bool(native.get_shaking())),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn advance(native: &mut FollowCameraProbe, interpreted: &Instance, seconds: f64) -> TestResult {
    native.invoke_advance(seconds);
    interpreted.invoke("advance", &[seconds.into()])?;
    verify(native, interpreted)
}

#[test]
fn dead_zone_and_bounded_lead_use_the_same_half_life_in_both_backends() -> TestResult {
    let (mut native, interpreted) = pair()?;
    native.invoke_snap();
    interpreted.invoke("snap", &[])?;
    native.set_target(point(114.0, 74.0));
    interpreted.set("target", point(114.0, 74.0).into())?;
    advance(&mut native, &interpreted, 0.5)?;
    assert_eq!(native.get_follow_center(), point(100.0, 64.0));

    let velocity = Vector2D::new(Length(40.0), Length(200.0));
    native.set_target(point(200.0, 94.0));
    native.set_velocity(velocity);
    interpreted.set("target", point(200.0, 94.0).into())?;
    interpreted.set("velocity", velocity.into())?;
    advance(&mut native, &interpreted, 1.0)?;
    assert_eq!(native.get_follow_center(), point(144.0, 73.0));
    advance(&mut native, &interpreted, 1.0)?;
    assert_eq!(native.get_follow_center(), point(166.0, 77.5));

    native.set_target(point(100.0, 64.0));
    interpreted.set("target", point(100.0, 64.0).into())?;
    native.invoke_snap();
    interpreted.invoke("snap", &[])?;
    native.set_target(point(200.0, 94.0));
    interpreted.set("target", point(200.0, 94.0).into())?;
    advance(&mut native, &interpreted, 0.5)?;
    advance(&mut native, &interpreted, 0.5)?;
    assert!((native.get_follow_center().x.0 - 144.0).abs() < 1e-9);
    assert!((native.get_follow_center().y.0 - 73.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn seeded_pulses_replay_without_drifting_the_follow_center() -> TestResult {
    let (mut native, interpreted) = pair()?;
    native.set_target(point(200.0, 94.0));
    interpreted.set("target", point(200.0, 94.0).into())?;
    let mut pulses = Vec::new();
    for reset in [true, true, false] {
        if reset {
            native.invoke_snap();
            interpreted.invoke("snap", &[])?;
        }
        native.invoke_shake(Length(10.0), 0.5);
        interpreted.invoke("shake", &[Length(10.0).into(), 0.5.into()])?;
        assert!(native.get_shaking());
        assert_eq!(native.get_shake_offset(), Vector2D::default());
        advance(&mut native, &interpreted, 0.125)?;
        let offset = native.get_shake_offset();
        assert_ne!(offset, Vector2D::default());
        assert!(offset.x.0.abs() <= 7.5 && offset.y.0.abs() <= 7.5);
        advance(&mut native, &interpreted, -1.0)?;
        assert_eq!(native.get_shake_offset(), offset);
        assert_eq!(native.get_follow_center(), point(200.0, 94.0));
        pulses.push(offset);
        advance(&mut native, &interpreted, 0.375)?;
        assert!(!native.get_shaking());
        assert_eq!(native.get_center(), point(200.0, 94.0));
    }
    assert_eq!(pulses[0], pulses[1]);
    assert_ne!(pulses[1], pulses[2]);
    Ok(())
}
