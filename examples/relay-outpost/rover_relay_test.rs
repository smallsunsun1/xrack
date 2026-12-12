use rover_relay_ui::RoverRelay;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn components(airborne: bool) -> TestResult<(RoverRelay, Instance)> {
    let path = "examples/relay-outpost/rover-relay.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("rover-relay.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, path, None)?;
    let live = program.create("RoverRelay")?;
    let mut aot = RoverRelay::new();
    assert!(aot.invoke_reset(airborne));
    assert_eq!(live.invoke("reset", &[airborne.into()])?, Some(true.into()));
    observe(&aot, &live)?;
    Ok((aot, live))
}

fn observe(aot: &RoverRelay, live: &Instance) -> TestResult {
    for (name, expected) in [
        ("position", aot.get_position().into()),
        ("velocity", aot.get_velocity().into()),
        ("rotation", aot.get_rotation().into()),
        ("deck-position", aot.get_deck_position().into()),
        ("grounded", aot.get_grounded().into()),
        ("reached", aot.get_reached().into()),
        ("ticks", aot.get_ticks().into()),
        ("rival-position", aot.get_rival_position().into()),
        ("rival-time", aot.get_rival_time().into()),
        ("rival-finished", aot.get_rival_finished().into()),
    ] {
        assert_eq!(live.get(name)?, expected, "{name}");
    }
    let HostValue::Record(wheel) = live.get("front-left")? else {
        panic!("front-left must be a VehicleWheelContact3D");
    };
    let aot_wheel = aot.get_front_left();
    for (field, expected) in [
        ("body", aot_wheel.body.into()),
        ("center", aot_wheel.center.into()),
        ("compression", aot_wheel.compression.into()),
        ("load", aot_wheel.load.into()),
        ("steering", aot_wheel.steering.into()),
        ("speed", aot_wheel.speed.into()),
    ] {
        assert_eq!(wheel.field(field), Some(&expected), "{field}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn tick(
    aot: &mut RoverRelay,
    live: &Instance,
    throttle: f64,
    steering: f64,
    brake: f64,
) -> TestResult {
    assert!(aot.invoke_tick(throttle, steering, brake));
    assert_eq!(
        live.invoke("tick", &[throttle.into(), steering.into(), brake.into()])?,
        Some(true.into())
    );
    observe(aot, live)
}

#[test]
fn wheel_load_drives_over_the_ramp_and_braking_takes_precedence() -> TestResult {
    let (mut aot, live) = components(false)?;
    assert_eq!(aot.get_grounded(), 4);
    let start = aot.get_position();
    let mut climbed = false;
    for _ in 0..240 {
        tick(&mut aot, &live, 1.0, 0.0, 0.0)?;
        climbed |= aot.get_position().y > start.y + 0.12;
        if aot.get_position().z > 3.2 {
            break;
        }
    }
    assert!(
        climbed && aot.get_position().z > 3.2,
        "{:?}",
        aot.get_position()
    );
    let speed = aot.get_velocity().z;
    assert!(speed > 1.0);
    for _ in 0..50 {
        tick(&mut aot, &live, 1.0, 0.0, 1.0)?;
    }
    assert!(
        aot.get_velocity().z.abs() < 0.2,
        "speed {:?}, position {:?}, contacts {} (initial z speed {speed})",
        aot.get_velocity(),
        aot.get_position(),
        aot.get_grounded()
    );
    assert!(aot.get_position().z < 4.8);
    for _ in 0..32 {
        tick(&mut aot, &live, -1.0, 0.0, 0.0)?;
    }
    assert!(aot.get_velocity().z < -0.5);
    Ok(())
}

#[test]
fn airborne_tires_cannot_drive_and_landing_loads_a_dynamic_support() -> TestResult {
    let (mut aot, live) = components(true)?;
    let start = aot.get_position();
    let deck = aot.get_deck_position();
    for _ in 0..12 {
        tick(&mut aot, &live, 1.0, 1.0, 0.0)?;
        assert_eq!(aot.get_grounded(), 0);
        assert_eq!(aot.get_position().z, start.z);
        assert_eq!(aot.get_deck_position(), deck);
    }
    for _ in 0..60 {
        tick(&mut aot, &live, 1.0, 1.0, 0.0)?;
        if aot.get_grounded() > 0 && aot.get_deck_position().y < deck.y - 0.01 {
            break;
        }
    }
    assert!(aot.get_grounded() > 0);
    assert!(
        aot.get_deck_position().y < deck.y - 0.01,
        "deck {:?}, chassis {:?}, contacts {}",
        aot.get_deck_position(),
        aot.get_position(),
        aot.get_grounded()
    );
    for _ in 0..8 {
        tick(&mut aot, &live, 1.0, 1.0, 0.0)?;
    }
    assert!(aot.get_rotation().x > 0.05, "{:?}", aot.get_rotation());
    Ok(())
}

#[test]
fn rejects_an_invalid_wheel_before_applying_loads_and_rejects_duplicate_prepares() -> TestResult {
    let (mut aot, live) = components(false)?;
    aot.invoke_set_invalid_wheel(true);
    live.invoke("set-invalid-wheel", &[true.into()])?;
    let driven = [1.0.into(), 0.0.into(), 0.0.into()];
    assert_eq!(aot.invoke_prepare(1.0, 0.0, 0.0), 0);
    assert_eq!(live.invoke("prepare", &driven)?, Some(0_i64.into()));
    assert!(aot.invoke_physics_step());
    assert_eq!(live.invoke("physics-step", &[])?, Some(true.into()));
    observe(&aot, &live)?;
    assert_eq!(aot.get_velocity().z, 0.0);

    aot.invoke_set_invalid_wheel(false);
    live.invoke("set-invalid-wheel", &[false.into()])?;
    for expected in [1_i64, 2] {
        assert_eq!(aot.invoke_prepare(1.0, 0.0, 0.0), expected);
        assert_eq!(live.invoke("prepare", &driven)?, Some(expected.into()));
    }
    assert!(aot.invoke_physics_step());
    assert_eq!(live.invoke("physics-step", &[])?, Some(true.into()));
    observe(&aot, &live)?;
    assert!(aot.get_velocity().z > 0.0);
    Ok(())
}

#[test]
fn autosave_on_finish_can_be_loaded_into_a_new_racer() -> TestResult {
    let (mut aot, live) = components(false)?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("rover.save.json");
    let output = path.clone();
    aot.set_autosave_best(true);
    aot.on_store_best(move |tokens| checkpoint_storage::write(&output, &tokens).is_ok());

    for _ in 0..240 {
        tick(&mut aot, &live, 1.0, 0.0, 0.0)?;
        if aot.get_reached() {
            break;
        }
    }
    assert!(aot.get_reached() && aot.get_has_ghost());
    let tokens = checkpoint_storage::read(&path)?;
    assert!(!tokens.is_empty());
    assert_eq!(
        live.invoke("export-save", &[])?,
        Some(xrack_interpreter::HostValue::StringList(tokens.clone()))
    );

    let (mut restarted, live_restart) = components(false)?;
    assert!(restarted.invoke_import_save(tokens.clone()));
    assert_eq!(
        live_restart.invoke(
            "import-save",
            &[xrack_interpreter::HostValue::StringList(tokens)]
        )?,
        Some(true.into())
    );
    assert_eq!(restarted.get_best_time(), aot.get_best_time());
    assert_eq!(live_restart.get("best-time")?, aot.get_best_time().into());
    assert!(restarted.get_ghost_visible());
    assert_eq!(live_restart.get("ghost-visible")?, true.into());
    Ok(())
}

#[test]
fn the_rival_steers_its_own_chassis_through_both_gates() -> TestResult {
    let (mut aot, live) = components(false)?;
    aot.set_rival_mode(true);
    live.set("rival-mode", true.into())?;
    assert!(aot.invoke_reset(false));
    assert_eq!(live.invoke("reset", &[false.into()])?, Some(true.into()));
    let mut steered = false;
    for _ in 0..350 {
        tick(&mut aot, &live, 0.0, 0.0, 1.0)?;
        steered |= aot.get_rival_position().x > 1.27;
        if aot.get_rival_finished() {
            break;
        }
    }
    assert!(steered);
    assert!(aot.get_rival_finished());
    assert!(!aot.get_reached());
    assert_eq!(aot.get_result(), "Rival won");
    Ok(())
}
