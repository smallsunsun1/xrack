use stage_dispatch_ui::StageDispatch;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn check(native: &StageDispatch, live: &Instance) -> TestResult {
    for (name, value) in [
        ("entered", native.get_entered().into()),
        ("exited", native.get_exited().into()),
        ("picked", native.get_picked().into()),
        (
            "checkpoint-crossings",
            native.get_checkpoint_crossings().into(),
        ),
        ("checkpoint-loot", native.get_checkpoint_loot().into()),
        ("inside", native.get_inside().into()),
        ("taken", native.get_taken().into()),
        ("batteries", native.get_batteries().into()),
        ("scout-cell", native.get_scout_cell().into()),
        ("rover-cell", native.get_rover_cell().into()),
        ("crate-taken", native.get_crate_taken().into()),
        ("spare-taken", native.get_spare_taken().into()),
        ("winner", Value::String(native.get_winner().into())),
        ("order", Value::String(native.get_order().into())),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(live.get(name)?, value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn play(native: &mut StageDispatch, live: &Instance, action: &str) -> TestResult {
    match action {
        "setup" => native.invoke_setup(),
        "enter-relay" => native.invoke_enter_relay(),
        "shift-relay" => native.invoke_shift_relay(),
        "take-crate" => native.invoke_take_crate(),
        "try-spare" => native.invoke_try_spare(),
        "spend" => native.invoke_spend(),
        "shift-crate" => native.invoke_shift_crate(),
        _ => return Err(format!("unknown action {action}").into()),
    }
    live.invoke(action, &[])?;
    check(native, live)
}

fn pair() -> TestResult<(StageDispatch, Instance)> {
    let file = "examples/beacon-relay/stage-dispatch.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("stage-dispatch.xr"),
        file,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, file, None)?;
    let live = program.create("StageDispatch")?;
    let mut native = StageDispatch::new();
    play(&mut native, &live, "setup")?;
    Ok((native, live))
}

#[test]
fn the_same_stage_resolves_two_coordinate_spaces_and_claims_each_pickup_once() -> TestResult {
    let (mut native, live) = pair()?;
    assert_eq!((native.get_scout_cell(), native.get_rover_cell()), (0, 14));
    assert!(!native.invoke_report_positions(4, 999));
    assert_eq!(
        live.invoke("report-positions", &[4_i64.into(), 999_i64.into()])?,
        Some(false.into())
    );
    assert_eq!((native.get_batteries(), native.get_picked()), (0, 0));
    check(&native, &live)?;

    play(&mut native, &live, "enter-relay")?;
    play(&mut native, &live, "enter-relay")?;
    assert_eq!((native.get_scout_cell(), native.get_rover_cell()), (2, 2));
    assert_eq!(
        (
            native.get_entered(),
            native.get_exited(),
            native.get_inside()
        ),
        (2, 0, 2)
    );

    play(&mut native, &live, "shift-relay")?;
    assert_eq!(
        (
            native.get_entered(),
            native.get_exited(),
            native.get_inside()
        ),
        (2, 2, 0)
    );
    play(&mut native, &live, "enter-relay")?;
    assert_eq!((native.get_scout_cell(), native.get_rover_cell()), (3, 3));
    assert_eq!(
        (
            native.get_entered(),
            native.get_exited(),
            native.get_inside()
        ),
        (4, 2, 2)
    );

    play(&mut native, &live, "take-crate")?;
    play(&mut native, &live, "take-crate")?;
    assert_eq!((native.get_picked(), native.get_batteries()), (1, 1));
    assert_eq!(native.get_checkpoint_crossings(), 2);
    assert_eq!(native.get_checkpoint_loot(), 1);
    assert_eq!(native.get_inside(), 0);
    assert_eq!(native.get_winner(), "scout");
    assert_eq!(
        native.get_order(),
        "+scout +rover -scout -rover +scout +rover -scout -rover *scout "
    );
    play(&mut native, &live, "shift-crate")?;
    assert!(native.get_crate_taken());
    assert_eq!(native.get_picked(), 1);

    play(&mut native, &live, "try-spare")?;
    assert_eq!(native.get_rover_cell(), 18);
    assert!(!native.get_spare_taken());
    assert_eq!((native.get_picked(), native.get_batteries()), (1, 1));
    play(&mut native, &live, "spend")?;
    assert!(native.get_spare_taken());
    assert_eq!(
        (
            native.get_picked(),
            native.get_taken(),
            native.get_batteries()
        ),
        (2, 2, 1)
    );
    assert_eq!(native.get_winner(), "rover");
    Ok(())
}

#[test]
fn saved_claims_survive_edits_and_reject_duplicate_or_foreign_records() -> TestResult {
    let (mut native, live) = pair()?;
    play(&mut native, &live, "take-crate")?;
    play(&mut native, &live, "try-spare")?;
    play(&mut native, &live, "spend")?;
    let saved = native.invoke_save_objects();
    assert_eq!(
        live.invoke("save-objects", &[])?,
        Some(Value::StringList(saved.clone()))
    );
    let (mut restored, restored_live) = pair()?;
    assert!(restored.invoke_load_objects(saved.clone()));
    assert_eq!(
        restored_live.invoke("load-objects", &[Value::StringList(saved.clone())])?,
        Some(true.into())
    );
    play(&mut restored, &restored_live, "take-crate")?;
    play(&mut restored, &restored_live, "try-spare")?;
    assert_eq!(
        (
            restored.get_taken(),
            restored.get_batteries(),
            restored.get_picked()
        ),
        (2, 0, 0),
        "restoring into an empty inventory must not grant consumed pickups"
    );

    let duplicated = vec![
        "stage-objects-1".into(),
        "dispatch/1".into(),
        "2".into(),
        "crate".into(),
        "battery".into(),
        "crate".into(),
        "battery".into(),
    ];
    let mut foreign = saved.clone();
    foreign[1] = "other-level".into();
    let mut truncated = saved.clone();
    truncated.pop();
    for rejected in [duplicated, foreign, truncated] {
        assert!(!native.invoke_load_objects(rejected.clone()));
        assert_eq!(
            live.invoke("load-objects", &[Value::StringList(rejected)])?,
            Some(false.into())
        );
        assert_eq!(native.get_taken(), 2);
        check(&native, &live)?;
    }

    assert!(native.invoke_reset_objects());
    assert_eq!(live.invoke("reset-objects", &[])?, Some(true.into()));
    assert_eq!(native.get_taken(), 0);
    check(&native, &live)?;

    assert!(native.invoke_load_objects(saved.clone()));
    assert_eq!(
        live.invoke("load-objects", &[Value::StringList(saved)])?,
        Some(true.into())
    );
    play(&mut native, &live, "shift-crate")?;
    play(&mut native, &live, "spend")?;
    assert_eq!(
        (
            native.get_taken(),
            native.get_picked(),
            native.get_batteries()
        ),
        (2, 2, 0)
    );
    assert!(native.get_crate_taken());
    assert!(native.get_spare_taken());

    native.set_zone("dispatch/2".into());
    live.set("zone", Value::String("dispatch/2".into()))?;
    play(&mut native, &live, "try-spare")?;
    assert!(!native.get_crate_taken());
    assert!(native.get_spare_taken());
    assert_eq!(
        (
            native.get_taken(),
            native.get_picked(),
            native.get_batteries()
        ),
        (1, 3, 1)
    );
    Ok(())
}
