use drift_replay_ui::DriftReplay;
use replay_audit_probe_ui::ReplayAuditProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted(source: &str, file: &str, name: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        source,
        &format!("examples/beacon-relay/{file}"),
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create(name)?)
}

fn check(native: &DriftReplay, live: &Instance) -> TestResult {
    for (property, value) in [
        ("tick", native.get_tick().into()),
        ("active", native.get_active().into()),
        ("samples", native.get_samples().into()),
        ("matched", native.get_matched().into()),
        ("mismatch-tick", native.get_mismatch_tick().into()),
        (
            "mismatch-key",
            Value::String(native.get_mismatch_key().into()),
        ),
        (
            "expected-text",
            Value::String(native.get_expected_text().into()),
        ),
        (
            "actual-text",
            Value::String(native.get_actual_text().into()),
        ),
        ("notices", native.get_notices().into()),
        ("charge", native.get_charge().into()),
        ("rng", native.get_rng().into()),
        ("position-x", native.get_position_x().into()),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(live.get(property)?, value, "{property}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn play(native: &mut DriftReplay, live: &Instance, command: &str) -> TestResult {
    match command {
        "record-route" => native.invoke_record_route(),
        "start-replay" => assert!(native.invoke_start_replay()),
        "step-replay" => native.invoke_step_replay(),
        _ => return Err(format!("unrecognized command {command}").into()),
    }
    let result = live.invoke(command, &[])?;
    if command == "start-replay" {
        assert_eq!(result, Some(true.into()));
    }
    check(native, live)
}

#[test]
fn command_replay_checks_physics_and_rng_and_stops_at_the_first_changed_field() -> TestResult {
    let live = interpreted(
        include_str!("drift-replay.xr"),
        "drift-replay.xr",
        "DriftReplay",
    )?;
    let mut native = DriftReplay::new();
    play(&mut native, &live, "record-route")?;
    assert_eq!(native.get_samples(), 9);
    assert_eq!(native.get_tick(), 8);
    let end = (
        native.get_position_x(),
        native.get_charge(),
        native.get_rng(),
    );

    play(&mut native, &live, "start-replay")?;
    assert_eq!(native.get_tick(), 0);
    assert_eq!(native.get_matched(), 1);
    for tick in 1..=8 {
        play(&mut native, &live, "step-replay")?;
        assert_eq!(native.get_matched(), tick + 1);
    }
    assert_eq!(native.get_status(), "Replay matched");
    assert_eq!(
        (
            native.get_position_x(),
            native.get_charge(),
            native.get_rng()
        ),
        end
    );

    native.set_inject_drift(true);
    live.set("inject-drift", true.into())?;
    play(&mut native, &live, "start-replay")?;
    for _ in 0..5 {
        play(&mut native, &live, "step-replay")?;
    }
    assert_eq!(native.get_status(), "Divergence detected");
    assert_eq!(native.get_mismatch_tick(), 3);
    assert_eq!(native.get_tick(), 3);
    assert_eq!(native.get_matched(), 3);
    assert_eq!(native.get_notices(), 1);
    assert_eq!(native.get_mismatch_key(), "rover.position");
    assert_ne!(native.get_expected_text(), native.get_actual_text());
    assert!(!native.get_active());

    native.set_inject_drift(false);
    live.set("inject-drift", false.into())?;
    play(&mut native, &live, "start-replay")?;
    assert_eq!(native.get_matched(), 1);
    assert_eq!(native.get_mismatch_key(), "");
    for _ in 0..8 {
        play(&mut native, &live, "step-replay")?;
    }
    assert_eq!(native.get_status(), "Replay matched");
    assert_eq!(native.get_notices(), 1);
    Ok(())
}

fn probe() -> TestResult<(ReplayAuditProbe, Instance)> {
    let mut native = ReplayAuditProbe::new();
    let live = interpreted(
        include_str!("replay-audit-probe.xr"),
        "replay-audit-probe.xr",
        "ReplayAuditProbe",
    )?;
    assert!(native.invoke_prepare());
    assert_eq!(live.invoke("prepare", &[])?, Some(true.into()));
    assert_eq!(native.get_count(), 2);
    assert_eq!(live.get("count")?, Value::Int(2));
    Ok((native, live))
}

fn verify(
    native: &mut ReplayAuditProbe,
    live: &Instance,
    tick: i64,
    count: i64,
    variant: &str,
    expected: bool,
) -> TestResult {
    assert_eq!(native.invoke_verify(tick, count, variant.into()), expected);
    assert_eq!(
        live.invoke(
            "verify",
            &[tick.into(), count.into(), Value::String(variant.into())]
        )?,
        Some(expected.into())
    );
    assert_eq!(live.get("fault")?, Value::String(native.get_fault().into()));
    assert_eq!(live.get("key")?, Value::String(native.get_key().into()));
    assert_eq!(live.get("matched")?, Value::Int(native.get_matched()));
    assert_eq!(live.get("fault-tick")?, Value::Int(native.get_fault_tick()));
    assert_eq!(live.get("notices")?, Value::Int(native.get_notices()));
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn audit_validates_order_and_captures_independent_state() -> TestResult {
    let (mut native, live) = probe()?;
    verify(&mut native, &live, 0, 1, "", true)?;
    assert!(!native.invoke_bad_load());
    assert_eq!(live.invoke("bad-load", &[])?, Some(false.into()));
    verify(&mut native, &live, 1, 99, "", true)?;
    assert_eq!(native.get_matched(), 1);
    verify(&mut native, &live, 2, 3, "", true)?;
    assert_eq!(native.get_matched(), 2);
    assert!(native.invoke_finish(2));
    assert_eq!(live.invoke("finish", &[2_i64.into()])?, Some(true.into()));
    assert!(native.get_passed());
    assert_eq!(live.get("passed")?, Value::Bool(true));
    Ok(())
}

#[test]
fn audit_reports_skips_duplicates_and_named_field_mismatches_once() -> TestResult {
    for (tick, value, variant, reason, failure_at, key) in [
        (3, 3, "", "skipped sample", 2, ""),
        (0, 1, "", "invalid tick", 0, ""),
        (2, 3, "duplicate", "invalid fields", 2, ""),
        (2, 3, "missing", "missing field", 2, "open"),
        (2, 3, "extra", "extra field", 2, "extra"),
        (2, 3, "moved", "changed field", 2, "grid.cell"),
        (2, 99, "", "changed field", 2, "charge"),
    ] {
        let (mut native, live) = probe()?;
        verify(&mut native, &live, 0, 1, "", true)?;
        verify(&mut native, &live, tick, value, variant, false)?;
        assert_eq!(native.get_fault(), reason);
        assert_eq!(native.get_fault_tick(), failure_at);
        assert_eq!(native.get_key(), key);
        assert_eq!(native.get_notices(), 1);
        verify(&mut native, &live, 10, 4, "", false)?;
        assert_eq!(native.get_fault(), reason);
        assert_eq!(native.get_notices(), 1);
    }
    let (mut native, live) = probe()?;
    verify(&mut native, &live, 0, 1, "", true)?;
    assert!(!native.invoke_finish(0));
    assert_eq!(live.invoke("finish", &[0_i64.into()])?, Some(false.into()));
    assert_eq!(native.get_fault(), "skipped sample");
    assert_eq!(native.get_fault_tick(), 2);
    assert_eq!(live.get("fault-tick")?, Value::Int(2));
    Ok(())
}

fn drift_interpreted() -> TestResult<Instance> {
    interpreted(
        include_str!("drift-replay.xr"),
        "drift-replay.xr",
        "DriftReplay",
    )
}

#[test]
fn invalid_files_do_not_replace_the_live_or_recorded_run() -> TestResult {
    let live = drift_interpreted()?;
    let mut native = DriftReplay::new();
    play(&mut native, &live, "record-route")?;
    play(&mut native, &live, "start-replay")?;
    play(&mut native, &live, "step-replay")?;
    let saved = native.invoke_export_replay();
    assert!(!saved.is_empty());
    let tick = native.get_tick();
    let position = native.get_position_x();
    let command = saved
        .iter()
        .position(|item| item.starts_with("XRACK-COMMAND-TAPE/1"))
        .ok_or("missing command tape")?;
    let initial = saved
        .iter()
        .position(|item| item == "drift-start-1")
        .ok_or("missing baseline")?;
    let samples = saved
        .iter()
        .position(|item| item == "replay-samples-1")
        .ok_or("missing checkpoints")?;
    for invalid in [
        vec!["not a replay".into()],
        {
            let mut broken = saved.clone();
            broken[initial + 1] = "817".into();
            broken
        },
        {
            let mut broken = saved.clone();
            broken[command] = broken[command].replace("throttle", "unsupported");
            broken
        },
        {
            let mut broken = saved.clone();
            broken[samples + 3] = "9223372036854775807".into();
            broken
        },
        {
            let mut broken = saved.clone();
            broken.pop();
            broken
        },
    ] {
        assert!(!native.invoke_import_replay(invalid.clone()));
        assert_eq!(
            live.invoke("import-replay", &[Value::StringList(invalid)])?,
            Some(false.into())
        );
        assert_eq!(native.get_file_status(), "Replay file rejected");
        assert_eq!(
            live.get("file-status")?,
            Value::String("Replay file rejected".into())
        );
        assert!(native.get_active());
        assert_eq!(native.get_tick(), tick);
        assert_eq!(native.get_position_x(), position);
        assert_eq!(native.invoke_export_replay(), saved);
        check(&native, &live)?;
    }
    for _ in 1..8 {
        play(&mut native, &live, "step-replay")?;
    }
    assert_eq!(native.get_status(), "Replay matched");
    Ok(())
}

#[test]
fn an_audited_reproduction_can_be_shared_with_a_fresh_process() -> TestResult {
    use std::process::Command;

    let temporary = tempfile::tempdir()?;
    let origin = temporary.path().join("recorded.replay.json");
    let recipient = temporary.path().join("recipient");
    std::fs::create_dir(&recipient)?;
    let relocated = recipient.join("relocated.replay.json");
    let native_test = std::env::current_exe()?;
    for (phase, path) in [("record", &origin), ("replay", &relocated)] {
        if phase == "replay" {
            std::fs::rename(&origin, &relocated)?;
        }
        let result = Command::new(&native_test)
            .args(["--exact", "replay_audit_test::replay_file_process"])
            .env("XRACK_REPLAY_TEST_PHASE", phase)
            .env("XRACK_REPLAY_TEST_FILE", path)
            .output()?;
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{phase}: {}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr),
        );
    }
    Ok(())
}

#[test]
fn replay_file_process() -> TestResult {
    let Some(path) = std::env::var_os("XRACK_REPLAY_TEST_FILE") else {
        return Ok(());
    };
    let path = std::path::PathBuf::from(path);
    let mut native = DriftReplay::new();
    if std::env::var("XRACK_REPLAY_TEST_PHASE")? == "record" {
        native.set_route_seed(-72);
        native.set_route_slot(2);
        native.invoke_record_route();
        native.on_store_file(move |tokens| checkpoint_storage::write(&path, &tokens).is_ok());
        assert!(native.invoke_save_file());
    } else {
        let tokens = checkpoint_storage::read(&path)?;
        let from_file = tokens.clone();
        native.on_read_file(move || from_file.clone());
        assert!(native.invoke_load_file());
        let live = drift_interpreted()?;
        assert_eq!(
            live.invoke("import-replay", &[Value::StringList(tokens)])?,
            Some(true.into())
        );
        check(&native, &live)?;
        assert!((native.get_position_x() - -1.24).abs() < 1e-6);
        assert_eq!(native.get_tick(), 0);
        for _ in 0..8 {
            play(&mut native, &live, "step-replay")?;
        }
        assert_eq!(native.get_status(), "Replay matched");
        assert_eq!(native.get_matched(), 9);
        assert_eq!(native.get_notices(), 0);
    }
    Ok(())
}

#[test]
fn archive_checks_the_terminal_command_boundary_and_retains_typed_fields() -> TestResult {
    let (mut native, live) = probe()?;
    for (boundary, accepted) in [(2, false), (3, true), (4, false)] {
        assert_eq!(native.invoke_terminal_archive(boundary), accepted);
        assert_eq!(
            live.invoke("terminal-archive", &[boundary.into()])?,
            Some(accepted.into())
        );
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn rust_round_trips_aot_recordings_into_independent_preview_instances() -> TestResult {
    use xrack_runtime::{native::audit, world::ArchiveLimits};
    let mut writer = DriftReplay::new();
    writer.invoke_record_route();
    let original = writer.invoke_export_replay();
    let decoded = audit::decode_archive(original.clone(), ArchiveLimits::STANDARD);
    assert!(decoded.valid);
    assert_eq!(decoded.archive.samples.len(), 9);
    assert_eq!(decoded.archive.tape.ticks, 8);
    let tokens = audit::encode_archive(decoded.archive, ArchiveLimits::STANDARD);
    assert_eq!(tokens, original);

    let preview = xrack_compiler::prepare_preview(
        include_str!("drift-replay.xr"),
        "examples/beacon-relay/drift-replay.xr",
        Default::default(),
    )?;
    let program = Program::from_module(&preview.module)?;
    let left = program.create("DriftReplay")?;
    let right = program.create("DriftReplay")?;
    let mut player = DriftReplay::new();
    assert!(player.invoke_import_replay(tokens.clone()));
    for instance in [&left, &right] {
        assert_eq!(
            instance.invoke("import-replay", &[Value::StringList(tokens.clone())])?,
            Some(true.into())
        );
    }
    for _ in 0..8 {
        play(&mut player, &left, "step-replay")?;
    }
    assert_eq!(player.get_status(), "Replay matched");
    assert_eq!(right.get("tick")?, Value::Int(0));
    right.invoke("step-replay", &[])?;
    assert_eq!(right.get("tick")?, Value::Int(1));
    assert_eq!(left.get("tick")?, Value::Int(8));
    assert_eq!(right.take_error(), None);
    assert_eq!(writer.invoke_export_replay(), original);
    Ok(())
}
