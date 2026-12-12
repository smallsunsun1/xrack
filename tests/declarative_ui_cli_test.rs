#![cfg(test)]

use runfiles::Runfiles;
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn locations() -> (PathBuf, PathBuf) {
    let runfiles = Runfiles::create().unwrap();
    let compiler = runfiles
        .rlocation(env::var("XRACK_TEST_COMPILER").unwrap())
        .unwrap();
    let test = runfiles
        .rlocation(env::var("XRACK_TEST_SCENARIO").unwrap())
        .unwrap();
    (compiler, test)
}

fn run(compiler: &Path, path: &Path) -> Output {
    Command::new(compiler)
        .arg("--emit")
        .arg("ui-test")
        .arg(path)
        .output()
        .unwrap()
}

#[test]
fn json_and_xr_scenarios_replay_the_same_component() {
    let (compiler, scenario) = locations();
    for test in [scenario.clone(), scenario.with_file_name("tst_counter.xr")] {
        let output = run(&compiler, &test);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["component"], "TestCounter");
        assert_eq!(report["backend"], "interpreter");
        assert_eq!(report["completed_steps"], 23);
        assert!(report["failure"].is_null());
    }
}

#[test]
fn failed_assertions_return_nonzero_and_keep_the_failure_context() {
    let (compiler, original) = locations();
    let mut scenario: Value = serde_json::from_slice(&fs::read(&original).unwrap()).unwrap();
    scenario["source"] = Value::from(original.with_file_name("counter.xr").to_str().unwrap());
    scenario["steps"][1]["value"] = Value::from(99);
    let output_dir = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap());
    let test = output_dir.join("failing.xrtest");
    fs::write(&test, serde_json::to_vec(&scenario).unwrap()).unwrap();
    let output = run(&compiler, &test);
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["completed_steps"], 1);
    assert_eq!(report["failure"]["step"], 2);
    assert_eq!(report["failure"]["expected"], 99);
    assert_eq!(report["failure"]["actual"], 1);
    assert_eq!(report["failure"]["focused"], "increment");
}

#[test]
fn bad_targets_are_reported_without_aborting_the_test_driver() {
    let (compiler, original) = locations();
    let mut scenario: Value = serde_json::from_slice(&fs::read(&original).unwrap()).unwrap();
    scenario["source"] = Value::from(original.with_file_name("counter.xr").to_str().unwrap());
    scenario["steps"][0]["id"] = Value::from("missing");
    let output_dir = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap());
    let test = output_dir.join("missing.xrtest");
    fs::write(&test, serde_json::to_vec(&scenario).unwrap()).unwrap();
    let output = run(&compiler, &test);
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["failure"]["step"], 1);
    assert!(
        report["failure"]["message"]
            .as_str()
            .unwrap()
            .contains("missing")
    );
}

#[test]
fn frame_sequences_reject_a_zero_frame_count() {
    let (compiler, original) = locations();
    let mut scenario: Value = serde_json::from_slice(&fs::read(&original).unwrap()).unwrap();
    scenario["steps"] =
        serde_json::json!([{"type": "advance_frames", "frames": 0, "milliseconds": 17}]);
    let test = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap()).join("zero-frames.xrtest");
    fs::write(&test, serde_json::to_vec(&scenario).unwrap()).unwrap();
    let output = run(&compiler, &test);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("positive frame count"));
}

#[test]
fn input_steps_reject_invalid_values() {
    let (compiler, original) = locations();
    let mut scenario: Value = serde_json::from_slice(&fs::read(&original).unwrap()).unwrap();
    let test = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap()).join("invalid-input.xrtest");
    for (step, message) in [
        (
            serde_json::json!({"type": "key_event", "key": "", "pressed": true}),
            "key_event requires a key name",
        ),
        (
            serde_json::json!({"type": "gamepad", "device": 1, "connected": true, "left_stick": [1.2, 0]}),
            "gamepad sticks must be in [-1, 1]",
        ),
    ] {
        scenario["steps"] = Value::Array(vec![step]);
        fs::write(&test, serde_json::to_vec(&scenario).unwrap()).unwrap();
        let output = run(&compiler, &test);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(message));
    }
}
