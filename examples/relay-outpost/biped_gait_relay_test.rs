use biped_gait_relay_ui::BipedGaitRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Point2D, Point3D, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret() -> TestResult<Instance> {
    let path = "examples/relay-outpost/biped-gait-relay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("biped-gait-relay.xr"),
        path,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    Ok(program.create("BipedGaitRelay")?)
}

fn mirrored(planar: Point2D, spatial: Point3D) {
    assert!((planar.x.0 / 100.0 - spatial.x).abs() < 0.00001);
    assert!((-planar.y.0 / 100.0 - spatial.y).abs() < 0.00001);
}

fn same_contact(a: Point3D, b: Point3D) {
    assert!((a.x - b.x).abs() < 0.000000001);
    assert!((a.y - b.y).abs() < 0.000000001);
    assert!((a.z - b.z).abs() < 0.000000001);
}

fn compare(aot: &BipedGaitRelay, live: &Instance) -> TestResult {
    for (name, value) in [
        ("actor-x", aot.get_actor_x().into()),
        ("phase", aot.get_phase().into()),
        ("left-status", aot.get_left_status().into()),
        ("right-status", aot.get_right_status().into()),
        ("left-foot", Value::Point3D(aot.get_left_foot())),
        ("right-foot", Value::Point3D(aot.get_right_foot())),
        ("flat-left", Value::Point2D(aot.get_flat_left())),
        ("flat-right", Value::Point2D(aot.get_flat_right())),
        ("flat-left-status", aot.get_flat_left_status().into()),
        ("flat-right-status", aot.get_flat_right_status().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    assert_eq!(aot.get_phase(), aot.get_flat_phase());
    assert_eq!(aot.get_left_status(), aot.get_flat_left_status());
    assert_eq!(aot.get_right_status(), aot.get_flat_right_status());
    mirrored(aot.get_flat_left(), aot.get_left_foot());
    mirrored(aot.get_flat_right(), aot.get_right_foot());
    Ok(())
}

#[test]
fn alternating_steps_find_the_raised_deck_and_settle_at_rest() -> TestResult {
    let mut aot = BipedGaitRelay::new();
    let live = interpret()?;
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    compare(&aot, &live)?;
    let start_left = aot.get_left_foot();
    let start_right = aot.get_right_foot();
    let mut left_swung = false;
    let mut right_swung = false;
    let mut took_higher_step = false;
    let mut cleared_the_floor = false;
    for tick in 0..82 {
        let previous_left = (aot.get_left_status(), aot.get_left_foot());
        let previous_right = (aot.get_right_status(), aot.get_right_foot());
        assert!(aot.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        compare(&aot, &live)?;
        if tick < 4 {
            assert_eq!(aot.get_left_foot(), start_left);
            assert_eq!(aot.get_right_foot(), start_right);
        }
        let left = aot.get_left_status();
        let right = aot.get_right_status();
        if previous_left.0 == "Planted" && left == "Planted" {
            same_contact(aot.get_left_foot(), previous_left.1);
        }
        if previous_right.0 == "Planted" && right == "Planted" {
            same_contact(aot.get_right_foot(), previous_right.1);
        }
        left_swung |= left == "Swing";
        right_swung |= right == "Swing";
        cleared_the_floor |= aot.get_actor_x() < 1.3
            && (left == "Swing" && aot.get_left_foot().y > 0.1
                || right == "Swing" && aot.get_right_foot().y > 0.1);
        took_higher_step |= (left == "Planted" && aot.get_left_foot().y > 0.23)
            || (right == "Planted" && aot.get_right_foot().y > 0.23);
        assert!(left == "Planted" || right == "Planted" || left == "Seeking" || right == "Seeking");
    }
    assert!(left_swung && right_swung);
    assert!(took_higher_step && cleared_the_floor);
    assert!((aot.get_actor_x() - 2.29).abs() < 0.00001);

    let before_stop = aot.get_actor_x();
    aot.invoke_stop();
    live.invoke("stop", &[])?;
    compare(&aot, &live)?;
    assert_eq!(aot.get_phase(), 0.0);
    assert_eq!(aot.get_actor_x(), before_stop);
    assert_eq!(aot.get_left_status(), "Planted");
    assert_eq!(aot.get_right_status(), "Planted");
    assert!((aot.get_left_foot().y - 0.24).abs() < 0.00001);
    assert!((aot.get_right_foot().y - 0.24).abs() < 0.00001);

    aot.set_backwards(true);
    live.set("backwards", true.into())?;
    for _ in 0..82 {
        assert!(aot.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        compare(&aot, &live)?;
    }
    aot.invoke_stop();
    live.invoke("stop", &[])?;
    compare(&aot, &live)?;
    assert!((aot.get_actor_x() - 0.65).abs() < 0.00001);
    assert!((aot.get_left_foot().y - 0.02).abs() < 0.00001);
    assert!((aot.get_right_foot().y - 0.02).abs() < 0.00001);
    Ok(())
}

#[test]
fn both_feet_check_the_whole_sole_and_release_unreachable_locks() -> TestResult {
    let mut native = BipedGaitRelay::new();
    let live = interpret()?;
    for (footprint, reach) in [(1.6, 0.), (0.2, 0.1)] {
        native.set_footprint(footprint);
        native.set_reach(reach);
        live.set("footprint", footprint.into())?;
        live.set("reach", reach.into())?;
        assert!(native.invoke_reset());
        assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
        compare(&native, &live)?;
        let expected = if footprint > 1. { "Seeking" } else { "Planted" };
        assert_eq!(native.get_left_status(), expected);
        assert_eq!(native.get_right_status(), expected);
        for (name, heading) in [
            ("left-heading", native.get_left_heading()),
            ("right-heading", native.get_right_heading()),
        ] {
            assert_eq!(live.get(name)?, Value::Vector3D(heading));
            assert_eq!(heading.x, if footprint > 1. { 0. } else { 1. });
        }
    }
    assert!(native.invoke_advance());
    assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
    compare(&native, &live)?;
    assert_eq!(native.get_left_status(), "Lost");
    assert_eq!(native.get_left_heading().x, 0.);
    assert_eq!(
        live.get("left-heading")?,
        Value::Vector3D(native.get_left_heading())
    );
    // A shoe spanning both deck edges fails in 3D while a planar sole fits.
    native.set_reach(0.);
    native.set_shoe_width(2.4);
    live.set("reach", 0.0.into())?;
    live.set("shoe-width", 2.4.into())?;
    assert!(native.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    assert_eq!(native.get_left_status(), "Seeking");
    assert_eq!(native.get_flat_left_status(), "Planted");
    assert_eq!(live.get("left-status")?, native.get_left_status().into());
    assert_eq!(
        live.get("flat-left-status")?,
        native.get_flat_left_status().into()
    );
    assert_eq!(live.take_error(), None);
    Ok(())
}
