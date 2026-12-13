use std::process::Command;

use convoy_archive_ui::ConvoyArchive;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn live() -> TestResult<Instance> {
    let source = xrack_compiler::prepare_preview(
        include_str!("convoy-archive.xr"),
        "examples/beacon-relay/convoy-archive.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&source.module)?.create("ConvoyArchive")?)
}

fn check(native: &ConvoyArchive, interpreted: &Instance) -> TestResult {
    for (property, value) in [
        ("motor", Value::String(native.get_motor().into())),
        ("speed", native.get_speed().into()),
        ("crystal", native.get_crystal().into()),
        ("fiber", native.get_fiber().into()),
        ("boost", native.get_boost().into()),
        ("starter", native.get_starter().into()),
        ("slots", native.get_slots().into()),
        ("rng", native.get_rng().into()),
        ("changes", native.get_changes().into()),
        (
            "observed-motor",
            Value::String(native.get_observed_motor().into()),
        ),
        ("observed-rng", native.get_observed_rng().into()),
        ("last-draw", Value::String(native.get_last_draw().into())),
        ("draw-quantity", native.get_draw_quantity().into()),
        ("status", Value::String(native.get_status().into())),
    ] {
        assert_eq!(interpreted.get(property)?, value, "{property}");
    }
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

fn play(native: &mut ConvoyArchive, interpreted: &Instance, step: &str) -> TestResult {
    match step {
        "setup" => native.invoke_setup(),
        "swap-motor" => native.invoke_swap_motor(),
        "draw" => native.invoke_draw(),
        "try-bad-save" => native.invoke_try_bad_save(),
        _ => return Err(format!("unknown step {step}").into()),
    }
    interpreted.invoke(step, &[])?;
    check(native, interpreted)
}

fn cargo(native: &ConvoyArchive) -> (i64, i64, i64, i64, i64) {
    (
        native.get_crystal(),
        native.get_fiber(),
        native.get_starter(),
        native.get_boost(),
        native.get_slots(),
    )
}

fn next_draw(native: &ConvoyArchive) -> (String, i64, i64) {
    (
        native.get_last_draw().into(),
        native.get_draw_quantity(),
        native.get_rng(),
    )
}

#[test]
fn continuation_restores_gear_bag_and_the_next_draw_together() -> TestResult {
    let mut native = ConvoyArchive::new();
    let interpreted = live()?;

    play(&mut native, &interpreted, "setup")?;
    assert!(native.get_ready());
    assert_eq!(native.get_motor(), "starter");
    assert_eq!(native.get_speed(), 2.5);
    assert_eq!(cargo(&native), (0, 0, 0, 1, 1));
    assert_eq!(native.get_rng(), 7);

    play(&mut native, &interpreted, "draw")?;
    assert!(native.invoke_save_game());
    assert_eq!(
        interpreted.invoke("save-game", &[])?,
        Some(Value::Bool(true))
    );
    let tokens = native.invoke_read_save();
    assert_eq!(
        interpreted.invoke("read-save", &[])?,
        Some(Value::StringList(tokens.clone()))
    );
    let saved_cargo = cargo(&native);
    let saved_rng = native.get_rng();

    play(&mut native, &interpreted, "swap-motor")?;
    assert_eq!(native.get_motor(), "boost");
    assert_eq!(native.get_speed(), 4.5);
    play(&mut native, &interpreted, "draw")?;
    let expected = next_draw(&native);
    assert!(!expected.0.is_empty());
    let mutated_cargo = cargo(&native);
    let changes = native.get_changes();

    play(&mut native, &interpreted, "try-bad-save")?;
    assert_eq!(native.get_status(), "Save rejected");

    let mut rejected = Vec::new();
    for (marker, offset, replacement, status) in [
        ("inventory-1", 1, "retired-item", "Inventory rejected"),
        ("equipment-1", 1, "missing-slot", "Loadout rejected"),
        ("equipment-1", 2, "crystal", "Loadout rejected"),
    ] {
        let mut edited = tokens.clone();
        let start = edited
            .iter()
            .position(|token| token == marker)
            .ok_or("missing section")?;
        *edited.get_mut(start + offset).ok_or("missing payload")? = replacement.into();
        rejected.push((edited, status));
    }
    for (invalid, status) in rejected {
        native.invoke_load(invalid.clone());
        interpreted.invoke("load", &[Value::StringList(invalid)])?;
        assert_eq!(native.get_status(), status);
        assert_eq!(cargo(&native), mutated_cargo);
        assert_eq!(native.get_motor(), "boost");
        assert_eq!(next_draw(&native), expected);
        assert_eq!(native.get_changes(), changes);
        check(&native, &interpreted)?;
    }

    assert!(native.invoke_continue_game());
    assert_eq!(
        interpreted.invoke("continue-game", &[])?,
        Some(Value::Bool(true))
    );
    check(&native, &interpreted)?;
    assert_eq!(cargo(&native), saved_cargo);
    assert_eq!(native.get_rng(), saved_rng);
    assert_eq!(native.get_motor(), "starter");
    assert_eq!(native.get_speed(), 2.5);
    assert_eq!(native.get_changes(), changes + 1);
    assert_eq!(native.get_observed_motor(), "starter");
    assert_eq!(native.get_observed_rng(), saved_rng);

    play(&mut native, &interpreted, "draw")?;
    assert_eq!(next_draw(&native), expected);
    Ok(())
}

#[test]
fn profile_persistence_worker() -> TestResult {
    let Some(path) = std::env::var_os("XRACK_PROFILE_TEST_PATH") else {
        return Ok(());
    };
    let path = std::path::PathBuf::from(path);
    let mut native = ConvoyArchive::new();
    native.invoke_setup();
    match std::env::var("XRACK_PROFILE_TEST_PHASE")?.as_str() {
        "write" => {
            native.on_store_save(move |tokens| checkpoint_storage::write(&path, &tokens).is_ok());
            native.invoke_draw();
            native.invoke_swap_motor();
            assert!(native.invoke_save_game());
        }
        "read" => {
            let tokens = checkpoint_storage::read(&path)?;
            native.on_read_save(move || tokens.clone());
            assert!(native.invoke_continue_game());
            assert_eq!(native.get_motor(), "boost");
            assert_eq!(native.get_speed(), 4.5);
            assert_eq!((native.get_starter(), native.get_boost()), (1, 0));

            let mut uninterrupted = ConvoyArchive::new();
            uninterrupted.invoke_setup();
            uninterrupted.invoke_draw();
            uninterrupted.invoke_swap_motor();
            assert_eq!(cargo(&native), cargo(&uninterrupted));
            assert_eq!(native.get_rng(), uninterrupted.get_rng());
            native.invoke_draw();
            uninterrupted.invoke_draw();
            assert_eq!(next_draw(&native), next_draw(&uninterrupted));
        }
        phase => return Err(format!("unknown phase {phase}").into()),
    }
    Ok(())
}

#[test]
fn a_fresh_native_process_can_continue_the_saved_convoy() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("convoy.json");
    let executable = std::env::current_exe()?;
    for phase in ["write", "read"] {
        let output = Command::new(&executable)
            .args(["--exact", "player_profile_test::profile_persistence_worker"])
            .env("XRACK_PROFILE_TEST_PATH", &path)
            .env("XRACK_PROFILE_TEST_PHASE", phase)
            .output()?;
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{phase}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
    Ok(())
}
