use parcel_yard_ui::ParcelYard;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn instances() -> Result<(ParcelYard, Instance), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("parcel-yard.xr"),
        "examples/beacon-relay/parcel-yard.xr",
        Default::default(),
    )?;
    let interpreted = Program::from_module(&preview.module)?.create("ParcelYard")?;
    Ok((ParcelYard::new(), interpreted))
}

fn parity(aot: &ParcelYard, interpreted: &Instance) -> TestResult {
    for (name, value) in [
        ("tick", aot.get_tick().into()),
        ("running", aot.get_running().into()),
        ("delivered", aot.get_delivered().into()),
        ("roller-impacts", aot.get_roller_impacts().into()),
        ("dock-entries", aot.get_dock_entries().into()),
        ("roller-velocity", aot.get_roller_velocity().into()),
    ] {
        assert_eq!(interpreted.get(name)?, value, "{name}");
    }
    for (name, pose) in [
        ("roller-pose", aot.get_roller_pose()),
        ("parcel-pose", aot.get_parcel_pose()),
        ("falling-pose", aot.get_falling_pose()),
    ] {
        let Value::Record(record) = interpreted.get(name)? else {
            return Err(format!("{name} did not produce a body pose").into());
        };
        assert_eq!(
            record.field("position"),
            Some(&pose.position.into()),
            "{name}"
        );
        assert_eq!(record.field("angle"), Some(&pose.angle.into()), "{name}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn step(aot: &mut ParcelYard, interpreted: &Instance) -> TestResult {
    aot.invoke_step();
    interpreted.invoke("step", &[])?;
    parity(aot, interpreted)
}

fn roll(aot: &mut ParcelYard, interpreted: &Instance) -> TestResult {
    assert!(aot.invoke_roll());
    assert_eq!(interpreted.invoke("roll", &[])?, Some(Value::Bool(true)));
    parity(aot, interpreted)
}

#[test]
fn falls_hits_fixed_terrain_and_transfers_momentum_in_both_backends() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    parity(&aot, &interpreted)?;
    let initial = aot.get_parcel_pose().position;
    roll(&mut aot, &interpreted)?;
    assert!((529.0..531.0).contains(&aot.get_roller_velocity().x.0));

    for _ in 0..15 {
        step(&mut aot, &interpreted)?;
    }
    let falling = aot.get_falling_pose().position;
    assert!((110.0..200.0).contains(&falling.y.0), "{falling:?}");
    let roller = aot.get_roller_pose();
    assert!(roller.angle.abs() > 1.0, "{roller:?}");

    for _ in 0..125 {
        step(&mut aot, &interpreted)?;
        let falling = aot.get_falling_pose().position;
        assert!(
            falling.y.0 < 248.0,
            "body fell through fixed terrain: {falling:?}"
        );
    }
    let settled = aot.get_falling_pose().position;
    assert!(
        (237.0..242.0).contains(&settled.y.0),
        "expected the falling body to settle near y=239, got {settled:?}"
    );
    assert!(aot.get_parcel_pose().position.x.0 > initial.x.0 + 12.0);

    for _ in 0..8 {
        if aot.get_delivered() {
            break;
        }
        roll(&mut aot, &interpreted)?;
        for _ in 0..60 {
            step(&mut aot, &interpreted)?;
        }
    }
    assert!(aot.get_delivered(), "{:?}", aot.get_parcel_pose().position);
    assert!(aot.get_roller_impacts() > 0);
    assert_eq!(aot.get_dock_entries(), 1);
    let finished = aot.get_tick();
    step(&mut aot, &interpreted)?;
    assert_eq!(aot.get_tick(), finished);
    Ok(())
}

#[test]
fn removes_a_live_body_and_resets_the_same_scene() -> TestResult {
    let (mut aot, interpreted) = instances()?;
    let start = aot.get_falling_pose().position;
    roll(&mut aot, &interpreted)?;
    for _ in 0..10 {
        step(&mut aot, &interpreted)?;
    }
    assert!(aot.get_falling_pose().position.y.0 > start.y.0);
    assert!(aot.invoke_remove_falling());
    assert_eq!(
        interpreted.invoke("remove-falling", &[])?,
        Some(Value::Bool(true))
    );
    assert!(!aot.invoke_remove_falling());
    assert_eq!(
        interpreted.invoke("remove-falling", &[])?,
        Some(Value::Bool(false))
    );
    for _ in 0..20 {
        step(&mut aot, &interpreted)?;
    }
    assert_eq!(aot.get_falling_pose().position, start);

    aot.invoke_reset();
    interpreted.invoke("reset", &[])?;
    parity(&aot, &interpreted)?;
    assert_eq!(aot.get_tick(), 0);
    assert_eq!(aot.get_roller_impacts(), 0);
    assert_eq!(aot.get_dock_entries(), 0);
    let reset = aot.get_falling_pose().position;
    assert!((reset.x.0 - start.x.0).abs() < 0.001 && (reset.y.0 - start.y.0).abs() < 0.001);
    roll(&mut aot, &interpreted)?;
    for _ in 0..10 {
        step(&mut aot, &interpreted)?;
    }
    assert!(aot.get_falling_pose().position.y.0 > start.y.0);
    Ok(())
}
