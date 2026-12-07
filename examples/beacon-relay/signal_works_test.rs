use joint_range_2d_ui::JointRange2DProbe;
use signal_works_ui::SignalWorks;
use xrack_interpreter::{Instance, Program};
use xrack_layout::{LayoutNode, Point, Size, layout};
use xrack_runtime::{Component, Length, Node, Value};
use xrack_testing::FixedText;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreted(
    source: &str,
    filename: &str,
    name: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn assert_properties<const N: usize>(
    instance: &Instance,
    values: [(&str, Value); N],
) -> TestResult {
    for (name, expected) in values {
        assert_eq!(instance.get(name)?, expected, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

fn signal_parity(aot: &SignalWorks, interpreter: &Instance) -> TestResult {
    assert_properties(
        interpreter,
        [
            ("ticks", aot.get_ticks().into()),
            ("arm-raised", aot.get_arm_raised().into()),
            ("route-open", aot.get_route_open().into()),
            ("running", aot.get_running().into()),
            ("arm-angle", aot.get_arm_angle().into()),
            ("latch-travel", aot.get_latch_travel().into()),
        ],
    )?;
    for (name, pose) in [
        ("arm-pose", aot.get_arm_pose()),
        ("lamp-pose", aot.get_lamp_pose()),
        ("latch-pose", aot.get_latch_pose()),
    ] {
        let Value::Record(record) = interpreter.get(name)? else {
            return Err(format!("{name} did not produce a body pose").into());
        };
        assert_eq!(
            record.field("position"),
            Some(&pose.position.into()),
            "{name}"
        );
        assert_eq!(record.field("angle"), Some(&pose.angle.into()), "{name}");
    }
    Ok(())
}

fn simulate_signal(aot: &mut SignalWorks, interpreter: &Instance) -> TestResult {
    for _ in 0..120 {
        let advanced = aot.invoke_advance();
        assert_eq!(
            interpreter.invoke("advance", &[])?,
            Some(Value::Bool(advanced))
        );
        signal_parity(aot, interpreter)?;
        if !advanced {
            break;
        }
    }
    Ok(())
}

fn layout_by_id<'a>(scene: &Node, layout: &'a LayoutNode, id: &str) -> Option<&'a LayoutNode> {
    if scene.element_id() == Some(id) {
        return Some(layout);
    }
    scene
        .children
        .iter()
        .zip(layout.children.iter())
        .find_map(|(scene, layout)| layout_by_id(scene, layout, id))
}

fn assert_drawn_hinge_anchor(scene: &Node) -> TestResult {
    let layout = layout(scene, Size::new(620.0, 416.0), &mut FixedText);
    let arm = layout_by_id(scene, &layout, "arm-body").ok_or("missing signal arm layout")?;
    let hinge = arm.world_transform().map_point(Point {
        x: arm.bounds.x,
        y: arm.bounds.y + arm.bounds.height / 2.0,
    });
    assert!(
        (hinge.x - 128.0).hypot(hinge.y - 276.0) < 1.5,
        "the painted arm moved away from the hinge: {hinge:?}"
    );
    Ok(())
}

#[test]
fn hinge_releases_the_interlock_and_slider_opens_the_route_in_both_backends() -> TestResult {
    let mut aot = SignalWorks::new();
    let interpreter = interpreted(
        include_str!("signal-works.xr"),
        "examples/beacon-relay/signal-works.xr",
        "SignalWorks",
    )?;
    signal_parity(&aot, &interpreter)?;
    assert!(!aot.invoke_release_latch());
    assert_eq!(
        interpreter.invoke("release-latch", &[])?,
        Some(Value::Bool(false))
    );

    assert!(aot.invoke_raise_arm());
    assert_eq!(
        interpreter.invoke("raise-arm", &[])?,
        Some(Value::Bool(true))
    );
    simulate_signal(&mut aot, &interpreter)?;
    assert!(aot.get_arm_raised(), "arm angle {}", aot.get_arm_angle());
    assert!((-66.0..=-62.0).contains(&aot.get_arm_angle()));
    let arm = aot.get_arm_pose().position;
    let lamp = aot.get_lamp_pose().position;
    assert!(((arm.x.0 - 104.0).hypot(arm.y.0 - 184.0) - 58.0).abs() < 1.5);
    assert!(((lamp.x.0 - arm.x.0).hypot(lamp.y.0 - arm.y.0) - 52.0).abs() < 1.5);
    assert_drawn_hinge_anchor(&aot.render_shared())?;
    assert_drawn_hinge_anchor(interpreter.try_render()?.as_ref())?;
    assert!(!aot.get_route_open());
    assert_eq!(aot.get_latch_travel(), Length(0.0));

    assert!(aot.invoke_release_latch());
    assert_eq!(
        interpreter.invoke("release-latch", &[])?,
        Some(Value::Bool(true))
    );
    simulate_signal(&mut aot, &interpreter)?;
    assert!(
        aot.get_route_open(),
        "latch travel {:?}",
        aot.get_latch_travel()
    );
    assert!((117.0..=122.0).contains(&aot.get_latch_travel().0));
    assert!((aot.get_latch_pose().position.y.0 - 161.0).abs() < 0.01);
    assert!(aot.get_latch_pose().angle.abs() < 0.01);

    aot.invoke_reset();
    interpreter.invoke("reset", &[])?;
    signal_parity(&aot, &interpreter)?;
    assert!(!(aot.get_running() || aot.get_route_open() || aot.get_arm_raised()));
    assert_eq!(aot.get_ticks(), 0);
    Ok(())
}

fn simulate_tether(aot: &mut JointRange2DProbe, interpreter: &Instance) -> TestResult {
    for _ in 0..80 {
        assert!(aot.invoke_advance());
        assert_eq!(interpreter.invoke("advance", &[])?, Some(Value::Bool(true)));
        assert_properties(
            interpreter,
            [
                ("span", aot.get_span().into()),
                ("bob-position", aot.get_bob_position().into()),
            ],
        )?;
    }
    Ok(())
}

#[test]
fn distance_joint_honors_updated_limits_and_detaches_when_its_anchor_is_removed() -> TestResult {
    let mut aot = JointRange2DProbe::new();
    let interpreter = interpreted(
        include_str!("joint-range-2d.xr"),
        "examples/beacon-relay/joint-range-2d.xr",
        "JointRange2DProbe",
    )?;
    assert!(aot.invoke_setup());
    assert_eq!(interpreter.invoke("setup", &[])?, Some(Value::Bool(true)));
    assert!(aot.invoke_rejects_invalid_joints());
    assert_eq!(
        interpreter.invoke("rejects-invalid-joints", &[])?,
        Some(Value::Bool(true))
    );
    assert!((aot.get_span().0 - 145.0).abs() < 0.001);

    assert!(aot.invoke_impulse(Length(-500.0)));
    interpreter.invoke("impulse", &[Length(-500.0).into()])?;
    simulate_tether(&mut aot, &interpreter)?;
    assert!((aot.get_span().0 - 100.0).abs() < 2.0);

    assert!(aot.invoke_impulse(Length(500.0)));
    interpreter.invoke("impulse", &[Length(500.0).into()])?;
    simulate_tether(&mut aot, &interpreter)?;
    assert!((aot.get_span().0 - 170.0).abs() < 2.0);

    assert!(aot.invoke_cap_distance(Length(132.0)));
    interpreter.invoke("cap-distance", &[Length(132.0).into()])?;
    simulate_tether(&mut aot, &interpreter)?;
    assert!((100.0..=134.0).contains(&aot.get_span().0));

    assert!(aot.invoke_remove_mount());
    interpreter.invoke("remove-mount", &[])?;
    assert!(!aot.invoke_remove_tether());
    assert_eq!(
        interpreter.invoke("remove-tether", &[])?,
        Some(Value::Bool(false))
    );
    assert!(aot.invoke_impulse(Length(400.0)));
    interpreter.invoke("impulse", &[Length(400.0).into()])?;
    simulate_tether(&mut aot, &interpreter)?;
    assert_eq!(aot.get_span(), Length(0.0));
    assert!(aot.get_bob_position().x.0 > 170.0);

    assert!(aot.invoke_setup());
    assert_eq!(interpreter.invoke("setup", &[])?, Some(Value::Bool(true)));
    assert!(aot.invoke_remove_tether());
    assert_eq!(
        interpreter.invoke("remove-tether", &[])?,
        Some(Value::Bool(true))
    );
    assert_eq!(aot.get_span(), Length(0.0));
    assert_eq!(interpreter.get("span")?, Length(0.0).into());
    Ok(())
}
