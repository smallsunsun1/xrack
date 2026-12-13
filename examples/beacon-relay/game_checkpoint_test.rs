use checkpoint_courier_ui::CheckpointCourier;
use checkpoint_probe_3d_ui::CheckpointProbe3D;
use game_health_probe_ui::GameHealthProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Length, Point2D, Point3D, Value};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn interpreted(
    source: &str,
    filename: &str,
    component: &str,
) -> Result<Instance, Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, filename, None)?;
    Ok(program.create(component)?)
}

fn check<const N: usize>(instance: &Instance, properties: [(&str, Value); N]) -> TestResult {
    for (name, expected) in properties {
        assert_eq!(instance.get(name)?, expected, "{name}");
    }
    assert_eq!(instance.take_error(), None);
    Ok(())
}

fn step(aot: &mut CheckpointCourier, interpreter: &Instance) -> TestResult {
    let dt = 1.0 / 60.0;
    aot.invoke_advance(dt);
    interpreter.invoke("advance", &[dt.into()])?;
    check(
        interpreter,
        [
            ("position", aot.get_position().into()),
            ("cell", aot.get_cell().into()),
            ("has-key", aot.get_has_key().into()),
            ("charged", aot.get_charged().into()),
            ("gate-open", aot.get_gate_open().into()),
            ("delivered", aot.get_delivered().into()),
            (
                "checkpoint-id",
                Value::String(aot.get_checkpoint_id().into()),
            ),
            ("respawns", aot.get_respawns().into()),
            ("hull", aot.get_hull().into()),
            ("shield", aot.get_shield().into()),
        ],
    )
}

fn drive_until(
    aot: &mut CheckpointCourier,
    interpreter: &Instance,
    [x, y]: [i64; 2],
    reached: impl Fn(&CheckpointCourier) -> bool,
) -> TestResult {
    aot.invoke_steer(x, y);
    interpreter.invoke("steer", &[x.into(), y.into()])?;
    for _ in 0..200 {
        step(aot, interpreter)?;
        if reached(aot) {
            return Ok(());
        }
    }
    Err(format!(
        "route stalled at {:?}, cell {}",
        aot.get_position(),
        aot.get_cell()
    )
    .into())
}

#[test]
fn hazard_restores_the_key_and_rolls_back_the_unsaved_charge_and_gate() -> TestResult {
    let mut aot = CheckpointCourier::new();
    let instance = interpreted(
        include_str!("checkpoint-courier.xr"),
        "examples/beacon-relay/checkpoint-courier.xr",
        "CheckpointCourier",
    )?;
    drive_until(&mut aot, &instance, [1, 0], |courier| courier.get_charged())?;
    assert!(aot.get_has_key() && aot.get_gate_open());
    assert_eq!(aot.get_checkpoint_id(), "service-pad");
    drive_until(&mut aot, &instance, [1, 0], |courier| {
        courier.get_respawns() == 1
    })?;
    assert_eq!(
        aot.get_position(),
        Point2D::new(Length(180.0), Length(100.0))
    );
    assert!(aot.get_has_key());
    assert!(!aot.get_charged() && !aot.get_gate_open());
    assert_eq!((aot.get_hull(), aot.get_shield()), (3, 1));

    drive_until(&mut aot, &instance, [1, 0], |courier| {
        courier.get_position().x.0 >= 300.0
    })?;
    assert!(aot.get_charged());
    drive_until(&mut aot, &instance, [0, -1], |courier| {
        courier.get_position().y.0 <= 60.0
    })?;
    drive_until(&mut aot, &instance, [1, 0], |courier| {
        courier.get_position().x.0 >= 380.0
    })?;
    drive_until(&mut aot, &instance, [0, 1], |courier| {
        courier.get_position().y.0 >= 100.0
    })?;
    drive_until(&mut aot, &instance, [1, 0], |courier| {
        courier.get_delivered()
    })?;
    assert_eq!(aot.get_respawns(), 1);
    Ok(())
}

#[test]
fn the_2d_shock_tile_spends_the_shield_and_respawn_restores_it() -> TestResult {
    let mut aot = CheckpointCourier::new();
    let instance = interpreted(
        include_str!("checkpoint-courier.xr"),
        "examples/beacon-relay/checkpoint-courier.xr",
        "CheckpointCourier",
    )?;
    drive_until(&mut aot, &instance, [1, 0], |courier| {
        courier.get_position().x.0 >= 300.0
    })?;
    drive_until(&mut aot, &instance, [0, 1], |courier| {
        courier.get_cell() == 43
    })?;
    assert_eq!(
        (aot.get_hull(), aot.get_shield(), aot.get_respawns()),
        (3, 0, 0)
    );
    aot.invoke_steer(0, 0);
    instance.invoke("steer", &[0_i64.into(), 0_i64.into()])?;
    for _ in 0..20 {
        step(&mut aot, &instance)?;
    }
    assert_eq!((aot.get_hull(), aot.get_shield()), (3, 0));
    aot.invoke_respawn();
    instance.invoke("respawn", &[])?;
    step(&mut aot, &instance)?;
    assert_eq!(
        (aot.get_hull(), aot.get_shield(), aot.get_respawns()),
        (3, 1, 1)
    );
    Ok(())
}

#[test]
fn health_applies_damage_once_per_hit_and_restores_only_living_targets() -> TestResult {
    let mut aot = GameHealthProbe::new();
    let instance = interpreted(
        include_str!("game-health-probe.xr"),
        "examples/beacon-relay/game-health-probe.xr",
        "GameHealthProbe",
    )?;
    let hits = std::rc::Rc::new(std::cell::Cell::new(0));
    let host_hits = hits.clone();
    let _subscription =
        aot.damage_recorded()
            .connect_weak(std::rc::Rc::downgrade(&host_hits), |count, report| {
                assert!(!report.source.is_empty());
                count.set(count.get() + 1);
            });
    let interpreted_hits = std::rc::Rc::new(std::cell::Cell::new(0));
    let tracked = interpreted_hits.clone();
    let _interpreted_subscription = instance.connect("damage-recorded", move |args| {
        assert!(matches!(args, [Value::Record(_)]));
        tracked.set(tracked.get() + 1);
    })?;
    let check_health = |native: &GameHealthProbe, hull, shield, protection, events| -> TestResult {
        assert_eq!(hits.get(), events);
        assert_eq!(interpreted_hits.get(), events);
        assert_eq!(
            (
                native.get_health(),
                native.get_shield(),
                native.get_protection_left(),
                native.get_events()
            ),
            (hull, shield, protection, events),
        );
        check(
            &instance,
            [
                ("health", native.get_health().into()),
                ("shield", native.get_shield().into()),
                ("protection-left", native.get_protection_left().into()),
                ("alive", native.get_alive().into()),
                ("events", native.get_events().into()),
                ("last-health-lost", native.get_last_health_lost().into()),
                ("last-shield-lost", native.get_last_shield_lost().into()),
                (
                    "last-source",
                    Value::String(native.get_last_source().into()),
                ),
                (
                    "committed-before-event",
                    native.get_committed_before_event().into(),
                ),
            ],
        )
    };
    let hit = |native: &mut GameHealthProbe,
               amount: i64,
               bypass: bool,
               source: &str,
               result: &str|
     -> TestResult {
        assert_eq!(native.invoke_damage(amount, bypass, source.into()), result);
        assert_eq!(
            instance.invoke(
                "damage",
                &[amount.into(), bypass.into(), Value::String(source.into())]
            )?,
            Some(Value::String(result.into()))
        );
        Ok(())
    };
    let advance = |native: &mut GameHealthProbe, seconds: f64| -> TestResult {
        native.invoke_advance(seconds);
        instance.invoke("advance", &[seconds.into()])?;
        Ok(())
    };
    let restore =
        |native: &mut GameHealthProbe, hull: i64, shield: i64, applied: bool| -> TestResult {
            assert_eq!(native.invoke_restore(hull, shield), applied);
            assert_eq!(
                instance.invoke("restore", &[hull.into(), shield.into()])?,
                Some(Value::Bool(applied))
            );
            Ok(())
        };

    check_health(&aot, 6, 3, 0.0, 0)?;
    hit(&mut aot, -1, false, "invalid", "invalid")?;
    hit(&mut aot, 4, false, "blast", "hit")?;
    assert!(aot.get_committed_before_event());
    assert_eq!(aot.get_last_source(), "blast");
    assert_eq!(
        (aot.get_last_health_lost(), aot.get_last_shield_lost()),
        (1, 3)
    );
    hit(&mut aot, 20, true, "too soon", "blocked")?;
    advance(&mut aot, f64::INFINITY)?;
    check_health(&aot, 5, 0, 0.25, 1)?;

    restore(&mut aot, 0, 2, true)?;
    restore(&mut aot, -1, 1, false)?;
    advance(&mut aot, 0.125)?;
    check_health(&aot, 5, 2, 0.125, 1)?;
    advance(&mut aot, 0.125)?;
    hit(&mut aot, 2, true, "needle", "hit")?;
    check_health(&aot, 3, 2, 0.25, 2)?;
    restore(&mut aot, i64::MAX, 0, true)?;
    advance(&mut aot, 1.0)?;
    hit(&mut aot, i64::MAX, false, "overkill", "defeated")?;
    assert_eq!(
        (aot.get_last_health_lost(), aot.get_last_shield_lost()),
        (6, 2)
    );
    hit(&mut aot, 1, false, "repeat", "dead")?;
    restore(&mut aot, 100, 100, false)?;
    check_health(&aot, 0, 0, 0.0, 3)?;

    aot.set_starting_health(11);
    instance.set("starting-health", 11_i64.into())?;
    aot.set_starting_shield(-3);
    instance.set("starting-shield", (-3_i64).into())?;
    check_health(&aot, 0, 0, 0.0, 3)?;
    aot.invoke_respawn();
    instance.invoke("respawn", &[])?;
    check_health(&aot, 11, 0, 0.0, 3)?;
    Ok(())
}

fn probe_parity(aot: &CheckpointProbe3D, instance: &Instance) -> TestResult {
    check(
        instance,
        [
            ("position", aot.get_position().into()),
            ("has-fuse", aot.get_has_fuse().into()),
            ("charges", aot.get_charges().into()),
            ("attempts", aot.get_attempts().into()),
            ("active-id", Value::String(aot.get_active_id().into())),
            ("restores", aot.get_restores().into()),
            (
                "committed-before-event",
                aot.get_committed_before_event().into(),
            ),
        ],
    )
}

#[test]
fn a_detached_checkpoint_restores_a_physical_3d_character_and_rejects_invalid_replacements()
-> TestResult {
    let mut aot = CheckpointProbe3D::new();
    let instance = interpreted(
        include_str!("checkpoint-probe-3d.xr"),
        "examples/beacon-relay/checkpoint-probe-3d.xr",
        "CheckpointProbe3D",
    )?;
    assert!(!aot.invoke_restore());
    assert_eq!(instance.invoke("restore", &[])?, Some(Value::Bool(false)));
    assert!(aot.invoke_setup());
    assert_eq!(instance.invoke("setup", &[])?, Some(Value::Bool(true)));
    let spawn = aot.get_position();
    assert!((spawn.x - 1.25).abs() < 1e-6 && (spawn.z + 0.8).abs() < 1e-6);

    aot.invoke_corrupt_input_and_copy();
    instance.invoke("corrupt-input-and-copy", &[])?;
    assert!(!aot.invoke_capture_duplicate());
    assert_eq!(
        instance.invoke("capture-duplicate", &[])?,
        Some(Value::Bool(false))
    );
    assert!(!aot.invoke_capture_bad_number(f64::NAN));
    assert_eq!(
        instance.invoke("capture-bad-number", &[f64::NAN.into()])?,
        Some(Value::Bool(false))
    );
    assert!(!aot.invoke_capture_unset());
    assert_eq!(
        instance.invoke("capture-unset", &[])?,
        Some(Value::Bool(false))
    );
    assert_eq!(aot.get_active_id(), "bay");
    probe_parity(&aot, &instance)?;

    for attempt in 1..=2 {
        aot.invoke_leave();
        instance.invoke("leave", &[])?;
        assert_eq!(aot.get_position(), Point3D::new(4.0, spawn.y, 3.0));
        assert!(!aot.get_has_fuse());
        assert!(aot.invoke_restore());
        assert_eq!(instance.invoke("restore", &[])?, Some(Value::Bool(true)));
        assert_eq!(aot.get_position(), spawn);
        assert_eq!(
            (aot.get_restores(), aot.get_attempts(), aot.get_charges()),
            (attempt, attempt, 3)
        );
        assert!(aot.get_has_fuse() && aot.get_committed_before_event());
        probe_parity(&aot, &instance)?;
    }

    aot.invoke_clear();
    instance.invoke("clear", &[])?;
    assert!(!aot.invoke_restore());
    assert_eq!(instance.invoke("restore", &[])?, Some(Value::Bool(false)));
    assert!(aot.get_active_id().is_empty());
    assert_eq!(aot.get_restores(), 0);
    probe_parity(&aot, &instance)
}

#[test]
fn file_save_restores_a_fresh_courier_in_both_backends() -> TestResult {
    let storage = tempfile::tempdir()?;
    let path = storage.path().join("courier.json");
    let mut original = CheckpointCourier::new();
    let destination = path.clone();
    original.on_store_save(move |state| checkpoint_storage::write(&destination, &state).is_ok());

    original.invoke_steer(1, 0);
    for _ in 0..150 {
        original.invoke_advance(1.0 / 60.0);
        if original.get_charged() {
            break;
        }
    }
    assert!(original.get_has_key() && original.get_charged() && original.get_gate_open());
    assert!(original.invoke_save_game());
    assert_eq!(original.get_save_status(), "Checkpoint saved");
    drop(original);

    let state = checkpoint_storage::read(&path)?;
    assert_eq!(
        state.first().map(String::as_str),
        Some("xrack-checkpoint-1")
    );
    let saved_bytes = std::fs::read(&path)?;
    assert!(
        checkpoint_storage::write(&path, &["x".repeat(checkpoint_storage::MAX_SAVE_BYTES)])
            .is_err()
    );
    assert_eq!(std::fs::read(&path)?, saved_bytes);

    let mut aot = CheckpointCourier::new();
    let aot_state = state.clone();
    aot.on_read_save(move || aot_state.clone());
    let instance = interpreted(
        include_str!("checkpoint-courier.xr"),
        "examples/beacon-relay/checkpoint-courier.xr",
        "CheckpointCourier",
    )?;
    instance.on(
        "read-save",
        std::rc::Rc::new(move |_| Ok(Some(Value::StringList(state.clone())))),
    )?;

    assert!(aot.invoke_continue_game());
    assert_eq!(
        instance.invoke("continue-game", &[])?,
        Some(Value::Bool(true))
    );
    assert_eq!(
        aot.get_position(),
        Point2D::new(Length(180.0), Length(100.0))
    );
    assert!(aot.get_has_key() && !aot.get_charged() && !aot.get_gate_open());
    assert_eq!(aot.get_save_status(), "Save loaded");
    step(&mut aot, &instance)
}

#[test]
fn versioned_state_round_trips_typed_values_and_rejects_malformed_saves_atomically() -> TestResult {
    let mut aot = CheckpointProbe3D::new();
    let instance = interpreted(
        include_str!("checkpoint-probe-3d.xr"),
        "examples/beacon-relay/checkpoint-probe-3d.xr",
        "CheckpointProbe3D",
    )?;
    assert!(aot.invoke_setup());
    assert_eq!(instance.invoke("setup", &[])?, Some(Value::Bool(true)));
    let saved_tokens = || -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let Some(Value::StringList(tokens)) = instance.invoke("save-state", &[])? else {
            return Err("save-state did not return a string list".into());
        };
        Ok(tokens)
    };
    let state = aot.invoke_save_state();
    assert_eq!(saved_tokens()?, state);
    assert!(aot.invoke_can_load_state(state.clone().into()));
    assert_eq!(
        instance.invoke(
            "can-load-state",
            &[Value::StringModel(state.clone().into())]
        )?,
        Some(Value::Bool(true))
    );
    assert!(state.iter().any(|token| token == "北门 · \"relay\"\n| 🚀"));
    assert!(state.iter().any(|token| token == "9223372036854775807"));
    assert!(state.iter().any(|token| token == "0.1234567891234567"));
    let exact = |index: usize, value: &str| {
        let mut broken = state.clone();
        broken[index] = value.into();
        broken
    };
    let mut truncated = state.clone();
    truncated.pop();
    for broken in [
        exact(0, "xrack-checkpoint-2"),
        exact(3, "NaN"),
        exact(8, "yes"),
        exact(9, "unexpected"),
        exact(11, "fuse"),
        truncated,
    ] {
        assert!(!aot.invoke_can_load_state(broken.clone().into()));
        assert_eq!(
            instance.invoke(
                "can-load-state",
                &[Value::StringModel(broken.clone().into())]
            )?,
            Some(Value::Bool(false))
        );
        assert!(!aot.invoke_load_state(broken.clone().into()));
        assert_eq!(
            instance.invoke("load-state", &[Value::StringModel(broken.into())])?,
            Some(Value::Bool(false))
        );
        assert_eq!(aot.invoke_save_state(), state);
        assert_eq!(saved_tokens()?, state);
    }

    aot.invoke_leave();
    instance.invoke("leave", &[])?;
    aot.invoke_clear();
    instance.invoke("clear", &[])?;
    assert!(aot.invoke_load_state(state.clone().into()));
    assert_eq!(
        instance.invoke("load-state", &[Value::StringModel(state.clone().into())])?,
        Some(Value::Bool(true))
    );
    assert_eq!(aot.invoke_save_state(), state);
    assert_eq!(saved_tokens()?, state);
    assert!(aot.invoke_restore());
    assert_eq!(instance.invoke("restore", &[])?, Some(Value::Bool(true)));
    assert!(aot.get_has_fuse());
    assert_eq!(aot.get_charges(), 3);
    probe_parity(&aot, &instance)
}
