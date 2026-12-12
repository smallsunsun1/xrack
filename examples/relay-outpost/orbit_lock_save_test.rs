use orbit_lock_ui::OrbitLock;
use xrack_interpreter::{HostValue, Instance, Program};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn live_game() -> TestResult<Instance> {
    let module = xrack_compiler::prepare_preview(
        include_str!("orbit-lock.xr"),
        "examples/relay-outpost/orbit-lock.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&module.module)?.create("OrbitLock")?)
}

fn live_save(live: &Instance) -> TestResult<Vec<String>> {
    let Some(HostValue::StringList(tokens)) = live.invoke("export-save", &[])? else {
        return Err("missing game save".into());
    };
    Ok(tokens)
}

fn compare(native: &OrbitLock, live: &Instance) -> TestResult {
    for (name, value) in [
        ("phase", native.get_phase().into()),
        ("age", native.get_age().into()),
        ("angle", native.get_angle().into()),
        ("locks", native.get_locks().into()),
        ("misses", native.get_misses().into()),
        ("remaining", native.get_remaining().into()),
        ("playing", native.get_playing().into()),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn native_file_opens_in_a_fresh_interpreter_and_round_trips_back_to_native() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("orbit.save.json");
    let mut app = OrbitLock::new();
    let file = path.clone();
    app.on_store_save(move |tokens| checkpoint_storage::write(&file, &tokens).is_ok());
    assert!(!app.invoke_save_point());
    assert!(!path.exists());
    assert!(app.invoke_start());
    // A miss followed by a successful capture, two ticks into "seated".
    assert!(app.invoke_activate());
    for _ in 0..40 {
        assert!(app.invoke_advance());
    }
    assert!(app.invoke_activate());
    for _ in 0..2 {
        assert!(app.invoke_advance());
    }
    assert!(app.invoke_save_point());
    let live = live_game()?;
    let saved = checkpoint_storage::read(&path)?;
    assert_eq!(
        live.invoke("import-save", &[HostValue::StringList(saved)])?,
        Some(true.into())
    );
    compare(&app, &live)?;
    assert_eq!(
        (app.get_locks(), app.get_misses(), app.get_age()),
        (1, 1, 2)
    );
    assert_ne!(live.get("ticket")?, app.get_ticket().into());
    for _ in 0..30 {
        assert!(app.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        compare(&app, &live)?;
    }
    assert_eq!(app.get_phase(), "aligned");
    let tokens = live_save(&live)?;
    checkpoint_storage::write(&path, &tokens)?;
    let mut fresh = OrbitLock::new();
    fresh.on_read_save(move || checkpoint_storage::read(&path).unwrap());
    assert!(fresh.invoke_load_point());
    compare(&fresh, &live)?;
    assert!(fresh.invoke_activate());
    assert_eq!(live.invoke("activate", &[])?, Some(true.into()));
    assert_eq!(fresh.get_locks(), 2);
    compare(&fresh, &live)
}

#[test]
fn corrupted_save_cannot_mutate_an_active_game_or_award_a_free_lock() -> TestResult {
    let mut app = OrbitLock::new();
    let live = live_game()?;
    assert!(app.invoke_start());
    assert_eq!(live.invoke("start", &[])?, Some(true.into()));
    for _ in 0..24 {
        assert!(app.invoke_advance());
        assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
    }
    let saved = app.invoke_export_save();
    assert_eq!(saved, live_save(&live)?);
    assert_eq!(saved[10], "aligned");
    assert_eq!(saved[12], "score");
    for (index, text) in [
        (0, "obsolete"),
        (2, "score"),
        (4, "invalid"),
        (5, "other-level"),
        (6, "180"),
        (7, "0"),
        (8, "ready"),
        (9, "1"),
        (10, "seated"),
        (11, "0"),
        (11, "25"),
        (14, "2"),
        (15, "9223372036854775807"),
    ] {
        let mut corrupt = saved.clone();
        corrupt[index] = text.into();
        assert!(
            !app.invoke_import_save(corrupt.clone()),
            "accepted invalid field {index}"
        );
        assert_eq!(
            live.invoke("import-save", &[HostValue::StringList(corrupt)])?,
            Some(false.into())
        );
        assert_eq!(app.invoke_export_save(), saved);
        assert_eq!(live_save(&live)?, saved);
        compare(&app, &live)?;
    }
    assert!(app.invoke_activate());
    assert_eq!(app.get_locks(), 1);
    Ok(())
}

#[test]
fn resume_does_not_replay_an_expired_guard_or_extend_the_round() -> TestResult {
    let mut app = OrbitLock::new();
    assert!(app.invoke_start());
    let live = live_game()?;
    for tick in 1..=180 {
        assert!(app.invoke_advance());
        if tick == 32 {
            // The 8-tick guard was false. The 12-tick timeout is still due.
            assert_eq!(app.get_age(), 8);
            assert_eq!(
                live.invoke(
                    "import-save",
                    &[HostValue::StringList(app.invoke_export_save())]
                )?,
                Some(true.into())
            );
        } else if tick > 32 {
            assert_eq!(live.invoke("advance", &[])?, Some(true.into()));
        }
        if tick >= 32 {
            compare(&app, &live)?;
        }
        if tick == 36 {
            assert_eq!(app.get_phase(), "sweep");
        }
    }
    assert_eq!(app.get_phase(), "timeout");
    let mut restored = OrbitLock::new();
    assert!(restored.invoke_import_save(live_save(&live)?));
    assert!(!restored.invoke_advance());
    assert_eq!(restored.get_remaining(), 0);
    assert!(restored.invoke_activate());
    assert_eq!(restored.get_remaining(), 180);
    Ok(())
}
