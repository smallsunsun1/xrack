use foot_plant_relay_ui::FootPlantRelay;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret() -> TestResult<Instance> {
    let path = "examples/relay-outpost/foot-plant-relay.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("foot-plant-relay.xr"),
        path,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    Ok(program.create("FootPlantRelay")?)
}

fn check(aot: &FootPlantRelay, live: &Instance, state: &str) -> TestResult {
    assert_eq!(aot.get_flat_status(), state);
    assert_eq!(aot.get_depth_status(), state);
    for (name, value) in [
        ("flat-status", aot.get_flat_status().into()),
        ("depth-status", aot.get_depth_status().into()),
        ("flat-foot", Value::Point2D(aot.get_flat_foot())),
        ("depth-foot", Value::Point3D(aot.get_depth_foot())),
        ("depth-normal", Value::Vector3D(aot.get_depth_normal())),
        ("flat-solved", Value::Point2D(aot.get_flat_solved())),
        ("depth-solved", Value::Point3D(aot.get_depth_solved())),
        ("flat-support", aot.get_flat_support().into()),
        ("depth-support", aot.get_depth_support().into()),
    ] {
        assert_eq!(live.get(name)?, value, "property {name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn sample(aot: &mut FootPlantRelay, live: &Instance, stance: bool, state: &str) -> TestResult {
    let expected = state == "Planted";
    assert_eq!(aot.invoke_sample(stance), expected);
    assert_eq!(
        live.invoke("sample", &[stance.into()])?,
        Some(expected.into())
    );
    check(aot, live, state)
}

fn contact(aot: &FootPlantRelay, x: f64, y: f64) {
    let depth = aot.get_depth_foot();
    let flat = aot.get_flat_foot();
    assert!((depth.x - x).abs() < 0.00001, "depth foot {depth:?}");
    assert!((depth.y - y).abs() < 0.00001, "depth foot {depth:?}");
    assert!(
        ((flat.x.0 - 157.0) / 100.0 - x).abs() < 0.00001,
        "flat foot {flat:?}"
    );
    assert!(
        ((190.0 - flat.y.0) / 100.0 - y).abs() < 0.00001,
        "flat foot {flat:?}"
    );
    assert_eq!(aot.get_depth_solved(), depth);
    assert_eq!(aot.get_flat_solved(), flat);
}

fn move_deck(aot: &mut FootPlantRelay, live: &Instance, x: f64, angle: f64) -> TestResult {
    assert!(aot.invoke_move_deck(x, angle));
    assert_eq!(
        live.invoke("move-deck", &[x.into(), angle.into()])?,
        Some(true.into())
    );
    Ok(())
}

#[test]
fn stance_point_follows_the_surface_and_waits_for_a_new_footfall_after_removal() -> TestResult {
    let mut aot = FootPlantRelay::new();
    let live = interpret()?;
    sample(&mut aot, &live, true, "Seeking ground")?;
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    check(&aot, &live, "Planted")?;
    let support = aot.get_depth_support();
    assert!(support > 0);
    contact(&aot, 0.16, 0.02);

    aot.invoke_shift_actor(0.30);
    live.invoke("shift-actor", &[0.30_f64.into()])?;
    check(&aot, &live, "Planted")?;
    contact(&aot, 0.16, 0.02);

    move_deck(&mut aot, &live, 0.30, 18.0)?;
    check(&aot, &live, "Planted")?;
    assert_eq!(aot.get_depth_support(), support);
    let (sin, cos) = 18.0_f64.to_radians().sin_cos();
    contact(
        &aot,
        0.30 + 0.16 * cos - 0.11 * sin,
        -0.09 + 0.16 * sin + 0.11 * cos,
    );
    let normal = aot.get_depth_normal();
    assert!((normal.x + sin).abs() < 0.00001);
    assert!((normal.y - cos).abs() < 0.00001);

    assert!(aot.invoke_remove_deck());
    assert_eq!(live.invoke("remove-deck", &[])?, Some(true.into()));
    check(&aot, &live, "Support lost")?;
    assert_eq!(aot.get_depth_support(), 0);
    sample(&mut aot, &live, true, "Support lost")?;
    sample(&mut aot, &live, false, "Swing")?;
    sample(&mut aot, &live, true, "Planted")?;
    assert_ne!(aot.get_depth_support(), support);
    contact(&aot, 0.46, -0.22);
    Ok(())
}

#[test]
fn a_support_that_becomes_too_steep_is_released_until_the_next_stance() -> TestResult {
    let mut aot = FootPlantRelay::new();
    let live = interpret()?;
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    move_deck(&mut aot, &live, 0.0, 75.0)?;
    check(&aot, &live, "Support lost")?;
    move_deck(&mut aot, &live, 0.0, 0.0)?;
    check(&aot, &live, "Support lost")?;
    sample(&mut aot, &live, false, "Swing")?;
    sample(&mut aot, &live, true, "Planted")?;
    contact(&aot, 0.16, 0.02);
    Ok(())
}

#[test]
fn sole_corners_follow_tilt_and_release_at_an_edge_or_tether_limit() -> TestResult {
    use xrack_runtime::Vector3D;
    let mut aot = FootPlantRelay::new();
    let live = interpret()?;
    aot.set_use_sole(true);
    live.set("use-sole", true.into())?;
    assert!(aot.invoke_reset());
    assert_eq!(live.invoke("reset", &[])?, Some(true.into()));
    move_deck(&mut aot, &live, 0., 18.)?;
    check(&aot, &live, "Planted")?;
    let heading = aot.get_depth_heading();
    assert_eq!(live.get("depth-heading")?, Value::Vector3D(heading));
    assert!((heading.y - 18f64.to_radians().sin()).abs() < 1e-4);
    assert!(heading.dot(aot.get_depth_normal()).abs() < 1e-5);
    move_deck(&mut aot, &live, 0., 0.)?;
    aot.set_break_distance(0.3);
    live.set("break-distance", 0.3.into())?;
    aot.invoke_shift_actor(0.53);
    live.invoke("shift-actor", &[0.53.into()])?;
    assert_eq!(aot.get_depth_status(), "Support lost");
    assert_eq!(aot.get_depth_heading(), Vector3D::default());
    assert_eq!(
        live.get("depth-status")?,
        Value::String("Support lost".into())
    );
    // The ankle is over the top face but the front edge of the shoe is not.
    sample(&mut aot, &live, false, "Swing")?;
    assert!(!aot.invoke_sample(true));
    assert_eq!(live.invoke("sample", &[true.into()])?, Some(false.into()));
    assert_eq!(aot.get_depth_status(), "Seeking ground");
    assert_eq!(
        live.get("depth-status")?,
        Value::String("Seeking ground".into())
    );
    aot.invoke_shift_actor(0.25);
    live.invoke("shift-actor", &[0.25.into()])?;
    check(&aot, &live, "Planted")?;
    assert_eq!(live.take_error(), None);
    Ok(())
}
