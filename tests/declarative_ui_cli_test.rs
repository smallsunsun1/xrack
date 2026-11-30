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
        assert_eq!(report["completed_steps"], 10);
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
