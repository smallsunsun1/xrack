use std::{cell::RefCell, path::PathBuf, process::Command, rc::Rc};

use archive_run_ui::ArchiveRun;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

mod checkpoint_storage;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn live() -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("archive-run.xr"),
        "examples/beacon-relay/archive-run.xr",
        Default::default(),
    )?;
    Ok(Program::from_module(&preview.module)?.create("ArchiveRun")?)
}

fn cross_check(native: &ArchiveRun, live: &Instance) -> TestResult {
    for (property, value) in [
        ("level-id", Value::String(native.get_level_id().into())),
        ("cleared", native.get_cleared().into()),
        ("scanners", native.get_scanners().into()),
        ("progress", native.get_progress().into()),
        ("uploaded", native.get_uploaded().into()),
        ("message", Value::String(native.get_message().into())),
    ] {
        assert_eq!(live.get(property)?, value, "{property}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn tower(native: &mut ArchiveRun) {
    native.invoke_begin();
    native.invoke_recover();
    native.invoke_enter_tower();
    assert_eq!(native.get_level_id(), "tower");
    assert_eq!(
        (
            native.get_scanners(),
            native.get_progress(),
            native.get_cleared()
        ),
        (1, 1, 1)
    );
}

#[test]
fn malformed_or_inadmissible_sections_leave_all_progress_unchanged() -> TestResult {
    let original = live()?;
    let mut native_original = ArchiveRun::new();
    tower(&mut native_original);
    for method in ["begin", "recover", "enter-tower"] {
        original.invoke(method, &[])?;
    }
    assert!(native_original.invoke_save_game());
    assert_eq!(original.invoke("save-game", &[])?, Some(Value::Bool(true)));
    let original_tokens = native_original.invoke_read_save();
    assert_eq!(
        original.invoke("read-save", &[])?,
        Some(Value::StringList(original_tokens.clone()))
    );
    let inventory = original_tokens
        .iter()
        .position(|token| token == "inventory-1")
        .ok_or("missing inventory section")?;
    let objectives = original_tokens
        .iter()
        .position(|token| token == "objectives-1")
        .ok_or("missing objectives section")?;

    let mut native = ArchiveRun::new();
    let restored = live()?;
    native.invoke_begin();
    restored.invoke("begin", &[])?;
    let slot = Rc::new(RefCell::new(original_tokens.clone()));
    let reader = slot.clone();
    native.on_read_save(move || reader.borrow().clone());
    let reader = slot.clone();
    restored.on(
        "read-save",
        Rc::new(move |_| Ok(Some(Value::StringList(reader.borrow().clone())))),
    )?;

    let edit = |index: usize, value: &str| {
        let mut tokens = original_tokens.clone();
        tokens[index] = value.into();
        tokens
    };
    let mut excess = original_tokens.clone();
    excess.push("trailing token".into());
    for corrupt in [
        edit(0, "unknown-version"),
        edit(1, "9223372036854775807"),
        edit(inventory - 2, "campaign"),
        edit(inventory - 1, "9223372036854775807"),
        edit(inventory + 2, "2"),
        edit(objectives + 1, "upload"),
        excess,
    ] {
        *slot.borrow_mut() = corrupt;
        assert!(!native.invoke_continue_game());
        assert_eq!(
            restored.invoke("continue-game", &[])?,
            Some(Value::Bool(false))
        );
        assert_eq!(native.get_level_id(), "dock");
        assert_eq!(
            (
                native.get_scanners(),
                native.get_progress(),
                native.get_cleared()
            ),
            (0, 0, 0)
        );
        cross_check(&native, &restored)?;
    }

    *slot.borrow_mut() = original_tokens;
    assert!(native.invoke_continue_game());
    assert_eq!(
        restored.invoke("continue-game", &[])?,
        Some(Value::Bool(true))
    );
    assert_eq!(native.get_level_id(), "tower");
    assert_eq!(
        (
            native.get_scanners(),
            native.get_progress(),
            native.get_cleared()
        ),
        (1, 1, 1)
    );
    cross_check(&native, &restored)?;
    native.invoke_upload();
    restored.invoke("upload", &[])?;
    assert!(native.get_uploaded());
    assert_eq!(native.get_cleared(), 2);
    cross_check(&native, &restored)
}

#[test]
fn archive_persistence_worker() -> TestResult {
    let Some(path) = std::env::var_os("XRACK_ARCHIVE_TEST_PATH") else {
        return Ok(());
    };
    let path = PathBuf::from(path);
    let mut native = ArchiveRun::new();
    match std::env::var("XRACK_ARCHIVE_TEST_PHASE")?.as_str() {
        "write" => {
            let target = path.clone();
            native.on_store_save(move |tokens| checkpoint_storage::write(&target, &tokens).is_ok());
            tower(&mut native);
            assert!(native.invoke_save_game());
        }
        "read" => {
            let tokens = checkpoint_storage::read(&path)?;
            native.on_read_save(move || tokens.clone());
            assert!(native.invoke_continue_game());
            assert_eq!(native.get_level_id(), "tower");
            assert_eq!(
                (
                    native.get_scanners(),
                    native.get_progress(),
                    native.get_cleared()
                ),
                (1, 1, 1)
            );
            native.invoke_upload();
            assert!(native.get_uploaded());
        }
        phase => return Err(format!("unknown worker phase {phase}").into()),
    }
    Ok(())
}

#[test]
fn the_save_file_continues_an_aot_run_in_a_fresh_process() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("archive.json");
    let executable = std::env::current_exe()?;
    for phase in ["write", "read"] {
        let output = Command::new(&executable)
            .args(["--exact", "archive_persistence_worker"])
            .env("XRACK_ARCHIVE_TEST_PATH", &path)
            .env("XRACK_ARCHIVE_TEST_PHASE", phase)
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
