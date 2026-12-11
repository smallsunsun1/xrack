use crossing_archive_ui::CrossingArchive;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpreted() -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("crossing-archive.xr"),
        "examples/beacon-relay/crossing-archive.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create("CrossingArchive")?)
}

fn check(native: &CrossingArchive, live: &Instance) -> TestResult {
    for (key, value) in [
        ("stage", Value::String(native.get_stage().into())),
        ("ticket", native.get_ticket().into()),
        ("station", native.get_station().into()),
        ("cleared", native.get_cleared().into()),
        ("can-advance", native.get_can_advance().into()),
        ("journal", native.get_journal().into()),
        ("cells", native.get_cells().into()),
        ("rng", native.get_rng().into()),
        ("drive", Value::String(native.get_drive().into())),
        ("checkpoint", Value::String(native.get_checkpoint().into())),
        ("entered", native.get_entered().into()),
        ("restored", native.get_restored().into()),
        ("coherent", native.get_coherent().into()),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(live.get(key)?, value, "{key}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn play(native: &mut CrossingArchive, live: &Instance, action: &str) -> TestResult {
    match action {
        "begin" => native.invoke_begin(),
        "travel" => native.invoke_travel(),
        "progress-run" => native.invoke_progress_run(),
        "next-stage" => native.invoke_next_stage(),
        _ => return Err(format!("unknown action {action}").into()),
    }
    live.invoke(action, &[])?;
    check(native, live)
}

fn save(native: &mut CrossingArchive, live: &Instance) -> TestResult<Vec<String>> {
    assert!(native.invoke_save_game());
    assert_eq!(live.invoke("save-game", &[])?, Some(true.into()));
    let tokens = native.invoke_read_save();
    assert_eq!(
        live.invoke("read-save", &[])?,
        Some(Value::StringList(tokens.clone()))
    );
    Ok(tokens)
}

fn load(
    native: &mut CrossingArchive,
    live: &Instance,
    tokens: Vec<String>,
    accepted: bool,
) -> TestResult {
    assert_eq!(native.invoke_load(tokens.clone()), accepted);
    assert_eq!(
        live.invoke("load", &[Value::StringList(tokens)])?,
        Some(accepted.into())
    );
    check(native, live)
}

fn edit(tokens: &[String], marker: &str, offset: usize, value: &str) -> TestResult<Vec<String>> {
    let mut bad = tokens.to_vec();
    let index = bad
        .iter()
        .position(|token| token == marker)
        .ok_or(marker.to_owned())?;
    *bad.get_mut(index + offset).ok_or("missing token")? = value.into();
    Ok(bad)
}

#[test]
fn game_run_restores_a_graph_checkpoint_with_the_player_profile() -> TestResult {
    let mut native = CrossingArchive::new();
    let live = interpreted()?;
    native.set_branching(true);
    live.set("branching", true.into())?;
    for action in [
        "begin",
        "travel",
        "travel",
        "progress-run",
        "next-stage",
        "travel",
        "travel",
        "progress-run",
    ] {
        play(&mut native, &live, action)?;
    }
    assert_eq!(native.get_checkpoint(), "tower-platform");
    let tokens = save(&mut native, &live)?;
    assert!(tokens.iter().any(|token| token == "xrack-campaign-3"));

    let mut resumed = CrossingArchive::new();
    let replay = interpreted()?;
    load(&mut resumed, &replay, tokens.clone(), false)?;
    resumed.set_branching(true);
    replay.set("branching", true.into())?;
    load(&mut resumed, &replay, tokens.clone(), true)?;
    assert_eq!(resumed.get_checkpoint(), "tower-platform");
    assert_eq!(resumed.get_drive(), "coil");
    assert_eq!(resumed.get_journal(), 2);
    assert!(resumed.get_coherent());
    Ok(())
}

#[test]
fn restoring_a_cleared_stage_retains_advance_and_rejects_stale_work() -> TestResult {
    let mut native = CrossingArchive::new();
    let live = interpreted()?;
    for action in ["begin", "travel", "travel", "progress-run"] {
        play(&mut native, &live, action)?;
    }
    assert_eq!(native.get_stage(), "dock");
    assert!(native.get_cleared() && native.get_can_advance());
    assert_eq!(native.get_checkpoint(), "dock-cache");
    let dock = save(&mut native, &live)?;

    play(&mut native, &live, "next-stage")?;
    let stale = native.get_ticket();
    assert_eq!(native.get_stage(), "tower");
    assert_eq!(native.get_checkpoint(), "");
    for action in ["travel", "travel", "progress-run"] {
        play(&mut native, &live, action)?;
    }
    let entries = native.get_entered();
    let tower_rng = native.get_rng();
    let tower_cells = native.get_cells();
    assert!(tower_cells > 0 && native.get_journal() == 2);

    for (marker, offset, replacement, message) in [
        ("xrack-campaign-2", 2, "unknown-progress", "Stage rejected"),
        ("objectives-1", 1, "unknown-objective", "Journal rejected"),
        ("loot-rng-1", 1, "-1", "Player rejected"),
        ("checkpoint", 2, "tower", "Checkpoint rejected"),
    ] {
        load(
            &mut native,
            &live,
            edit(&dock, marker, offset, replacement)?,
            false,
        )?;
        assert_eq!(native.get_status(), message);
        assert_eq!(native.get_ticket(), stale);
        assert_eq!(native.get_stage(), "tower");
        assert_eq!(native.get_checkpoint(), "tower-platform");
        assert_eq!(native.get_station(), 2.0);
        assert_eq!(native.get_cells(), tower_cells);
        assert_eq!(native.get_rng(), tower_rng);
        assert_eq!(native.get_journal(), 2);
        assert_eq!((native.get_entered(), native.get_restored()), (entries, 0));
    }

    load(&mut native, &live, dock, true)?;
    assert_eq!(native.get_stage(), "dock");
    assert_eq!(native.get_station(), 2.0);
    assert_eq!(native.get_checkpoint(), "dock-cache");
    assert_eq!(native.get_drive(), "coil");
    assert_eq!(
        (native.get_journal(), native.get_cells(), native.get_rng()),
        (1, 0, 17)
    );
    assert_eq!((native.get_entered(), native.get_restored()), (entries, 1));
    assert!(native.get_coherent() && native.get_cleared() && native.get_can_advance());
    assert!(native.get_ticket() > stale);
    assert!(!native.invoke_archive_action(stale));
    assert_eq!(
        live.invoke("archive-action", &[stale.into()])?,
        Some(false.into())
    );
    play(&mut native, &live, "next-stage")?;
    assert_eq!(native.get_stage(), "tower");
    assert_eq!(native.get_checkpoint(), "");
    Ok(())
}

#[test]
fn disk_save_restores_the_3d_stage_in_fresh_aot_and_interpreter_instances() -> TestResult {
    let mut native = CrossingArchive::new();
    let live = interpreted()?;
    for action in [
        "begin",
        "travel",
        "travel",
        "progress-run",
        "next-stage",
        "travel",
        "travel",
        "progress-run",
    ] {
        play(&mut native, &live, action)?;
    }
    assert_eq!(native.get_checkpoint(), "tower-platform");
    assert_eq!(native.get_journal(), 2);
    assert!(native.get_cleared() && native.get_cells() > 0);
    let tokens = save(&mut native, &live)?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("run.json");
    checkpoint_storage::write(&path, &tokens)?;
    let from_disk = checkpoint_storage::read(&path)?;

    let mut fresh = CrossingArchive::new();
    let fresh_live = interpreted()?;
    load(&mut fresh, &fresh_live, from_disk, true)?;
    assert_eq!(fresh.get_stage(), "tower");
    assert_eq!(fresh.get_station(), 2.0);
    assert_eq!(fresh.get_checkpoint(), "tower-platform");
    assert_eq!(fresh.get_drive(), "coil");
    assert_eq!(fresh.get_cells(), native.get_cells());
    assert_eq!(fresh.get_rng(), native.get_rng());
    assert_eq!(fresh.get_journal(), native.get_journal());
    assert!(fresh.get_coherent() && fresh.get_cleared());
    assert_eq!((fresh.get_entered(), fresh.get_restored()), (0, 1));
    assert_eq!(save(&mut fresh, &fresh_live)?, tokens);
    Ok(())
}
