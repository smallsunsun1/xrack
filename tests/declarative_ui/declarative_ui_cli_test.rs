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
fn mobile_definition_replays_geometry_focus_back_and_lifecycle() {
    let (compiler, scenario) = locations();
    let result = run(&compiler, &scenario.with_file_name("tst_mobile.xr"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["completed_steps"], 53);
    assert_eq!(report["backend"], "interpreter");
}

fn mobile_scenario(steps: Value, name: &str) -> Output {
    let (compiler, original) = locations();
    let scenario = serde_json::json!({
        "version":1, "source": original.with_file_name("mobile.xr"),
        "component":"MobileForm","viewport":[390,844],"steps":steps
    });
    let path = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap()).join(name);
    fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    run(&compiler, &path)
}

#[test]
fn editor_actions_report_rejected_submissions_and_navigation() {
    let result = mobile_scenario(
        serde_json::json!([
            {"type":"click","id":"open-form"},
            {"type":"fill","id":"editor","text":"x"},
            {"type":"submit_editor","accepted":false},
            {"type":"expect_focus","id":"editor"},
            {"type":"fill","id":"editor","text":"ready"},
            {"type":"submit_editor","accepted":true},
            {"type":"expect_focus","id":"detail"},
            {"type":"submit_editor","accepted":true},
            {"type":"expect_focus","id":"editor"}
        ]),
        "keyboard-actions.xrtest",
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = mobile_scenario(
        serde_json::json!([
            {"type":"click","id":"open-form"},
            {"type":"click","id":"editor"},
            {"type":"submit_editor","accepted":true}
        ]),
        "keyboard-rejection.xrtest",
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("editor submission accepted"));
}

#[test]
fn floating_keyboard_cannot_hide_a_control_from_the_test_report() {
    let result = mobile_scenario(
        serde_json::json!([
            {"type":"click", "id":"open-form"},
            {"type":"show_keyboard","bounds":[244,700,146,144]},
            {"type":"expect_property","name":"usable-height","value":844},
            {"type":"expect_in_view","id":"save","min_height":44}
        ]),
        "covered.xrtest",
    );
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["failure"]["step"], 4);
    assert_eq!(report["failure"]["actual"]["keyboard"][0], 244.0);
    assert_eq!(report["failure"]["actual"]["bounds"][2], 132.0);
    let result = mobile_scenario(
        serde_json::json!([
            {"type":"click","id":"open-form"},
            {"type":"show_keyboard","bounds":[244,700,146,144]},
            {"type":"click","id":"save"}
        ]),
        "keyboard-hit.xrtest",
    );
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["failure"]["step"], 3);
}

#[test]
fn inactive_scenes_reject_input_and_unknown_keyboard_fields_are_not_ignored() {
    let result = mobile_scenario(
        serde_json::json!([
            {"type":"set_application_state", "state":"inactive"},
            {"type":"system_back", "handled": false},
            {"type":"click", "id":"open-form"}
        ]),
        "inactive.xrtest",
    );
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["failure"]["step"], 3);
    assert!(
        report["failure"]["message"]
            .as_str()
            .unwrap()
            .contains("inactive")
    );
    let result = mobile_scenario(
        serde_json::json!([
            {"type":"hide_keyboard", "bounds":[1,2,3,4]}
        ]),
        "bad-keyboard.xrtest",
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("bounds"));
}

#[test]
fn focus_loss_cancels_touch_and_allows_reusing_the_contact() {
    let (compiler, original) = locations();
    let mut scenario: Value = serde_json::from_slice(&fs::read(&original).unwrap()).unwrap();
    scenario["source"] = serde_json::json!(original.with_file_name("counter.xr"));
    scenario["steps"] = serde_json::json!([
        {"type":"set_application_state","state":"active"},
        {"type":"pointer_event","contact":3,"device":"touch","phase":"down","at":[200,20]},
        {"type":"set_application_state","state":"inactive"},
        {"type":"set_application_state","state":"background"},
        {"type":"expect_property","name":"pointer-code","value":14},
        {"type":"set_application_state","state":"active"},
        {"type":"pointer_event","contact":3,"device":"touch","phase":"down","at":[200,20]},
        {"type":"pointer_event","contact":3,"device":"touch","phase":"up","at":[200,20]},
        {"type":"expect_property","name":"pointer-code","value":1413}
    ]);
    let path = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap()).join("cancel-touch.xrtest");
    fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    let result = run(&compiler, &path);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn invalid_mobile_metrics_fail_before_any_actions_run() {
    for action in [
        serde_json::json!({"type":"set_viewport","width":0,"height":600}),
        serde_json::json!({"type":"set_viewport","width":320,"height":600,"safe_area":[0,-1,0,0]}),
        serde_json::json!({"type":"show_keyboard","bounds":[0,20,120,0]}),
        serde_json::json!({"type":"expect_in_view","id":"save","min_height":-1}),
    ] {
        let result = mobile_scenario(
            serde_json::json!([{"type":"click","id":"missing"}, action]),
            "invalid-geometry.xrtest",
        );
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("step 2"));
        assert!(result.stdout.is_empty());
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
    let failed = &report["failure"];
    assert_eq!(failed["source"]["element"], "increment");
    assert!(failed["source"]["line"].as_u64().unwrap() > 0);
    assert_eq!(failed["reproduction"]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(failed["snapshot"]["asserted"], 1);
    let events = failed["timeline"][0]["events"].as_array().unwrap();
    assert!(
        events
            .iter()
            .any(|e| e["kind"] == "write" && e["target"] == "root.count" && e["after"] == "1"),
        "{events:?}"
    );
    let replay = output_dir.join("replay.xrtest");
    fs::write(
        &replay,
        serde_json::to_vec(&failed["reproduction"]).unwrap(),
    )
    .unwrap();
    let output = run(&compiler, &replay);
    assert!(!output.status.success());
    let rerun: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rerun["failure"]["actual"], failed["actual"]);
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

#[test]
fn test_case_can_fork_and_replay_from_a_scaled_clock() {
    let (compiler, scenario) = locations();
    let output = run(&compiler, &scenario.with_file_name("tst_timeline.xr"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["completed_steps"], 18);
    assert!(report["failure"].is_null());
}

fn game_test(name: &str, body: &str, steps: Value) -> PathBuf {
    let directory = PathBuf::from(env::var_os("TEST_TMPDIR").unwrap()).join(name);
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("game.xr"),
        format!("export component Game inherits Window {{ {body} }}"),
    )
    .unwrap();
    let path = directory.join("game.xrtest");
    let test = serde_json::json!({
        "version": 1, "source": "game.xr", "component": "Game", "steps": steps,
    });
    fs::write(&path, serde_json::to_vec(&test).unwrap()).unwrap();
    path
}

#[test]
fn invalid_checkpoint_sequences_and_signatures_fail_before_replay_or_codegen() {
    use serde_json::json;
    let (compiler, _) = locations();
    let save = json!({"type":"checkpoint","name":"start"});
    let restore = json!({"type":"restore_checkpoint","name":"start"});
    let export = r#"callback export-save() -> [string] => { ["ok"] }"#;
    for (body, steps, message) in [
        (
            "",
            json!([{"type":"advance_ticks","ticks":0}]),
            "positive tick count",
        ),
        (
            "",
            json!([{"type":"checkpoint","name":"   "}]),
            "checkpoint needs a name",
        ),
        ("", json!([save, save]), "step 2: duplicate checkpoint"),
        ("", json!([restore, save]), "step 1: unknown checkpoint"),
        (
            "",
            json!([{"type":"expect_checkpoint","name":"late"}]),
            "unknown checkpoint",
        ),
        ("", json!([save]), "export-save() -> [string]"),
        (
            "callback export-save() -> int => { 42 }",
            json!([save]),
            "export-save() -> [string]",
        ),
        (
            export,
            json!([save, restore]),
            "import-save(tokens: [string]) -> bool",
        ),
        (
            r#"callback export-save() -> [string] => { ["ok"] }
            callback import-save(data: string) -> bool => { true }"#,
            json!([save, restore]),
            "import-save(tokens: [string]) -> bool",
        ),
    ] {
        let test = game_test("invalid-hooks", body, steps);
        for mode in ["ui-test", "ui-test-rust"] {
            let output = Command::new(&compiler)
                .args(["--emit", mode])
                .arg(&test)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && stderr.contains(message),
                "{mode}: {stderr}, expected {message}"
            );
        }
    }
    // A read-only save assertion does not need an importer.
    let test = game_test(
        "export-only",
        export,
        json!([save, {"type":"expect_checkpoint","name":"start"}]),
    );
    assert!(run(&compiler, &test).status.success());
}

#[test]
fn inactive_clocks_rejected_imports_and_private_save_mismatches_report_the_step() {
    use serde_json::json;
    let (compiler, _) = locations();
    let save = json!({"type":"checkpoint","name":"entry"});
    for (body, steps, step, message) in [
        (
            "",
            json!([{"type":"advance_ticks","ticks":1}]),
            1,
            "no active GameClock",
        ),
        (
            "clock := GameClock { running: true; time-scale: 0; }",
            json!([{"type":"advance_ticks","ticks":1}]),
            1,
            "no active GameClock",
        ),
        (
            "property <int> n; clock := GameClock { running <- root.n < 2; step(d, e, t) => { root.n += 1; } }",
            json!([{"type":"advance_ticks","ticks":3}]),
            1,
            "after 2 of 3 ticks",
        ),
        (
            "property <[string]> empty; callback export-save() -> [string] => { root.empty }",
            json!([save]),
            1,
            "empty save",
        ),
        (
            r#"callback export-save() -> [string] => { ["private-token"] }
            callback import-save(data: [string]) -> bool => { false }"#,
            json!([save, {"type":"restore_checkpoint","name":"entry"}]),
            2,
            "import-save rejected",
        ),
        (
            r#"property <string> data: "private-token";
            clock := GameClock { running: true; step(d, e, t) => { root.data = "private-token-changed"; } }
            callback export-save() -> [string] => { ["v1",root.data] }"#,
            json!([save, {"type":"advance_ticks","ticks":1}, {"type":"expect_checkpoint","name":"entry"}]),
            3,
            "differs at token 2",
        ),
    ] {
        let test = game_test("game-errors", body, steps);
        let output = run(&compiler, &test);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains(message),
            "{stderr}, expected {message}"
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["failure"]["step"], step);
        assert!(report["failure"]["expected"].is_null());
        assert!(report["failure"]["actual"].is_null());
        assert!(!report.to_string().contains("private-token") && !stderr.contains("private-token"));
    }
}

#[test]
fn tick_steps_follow_the_earliest_clock_including_a_partial_frame() {
    let (compiler, _) = locations();
    let path = game_test(
        "clock-boundaries",
        r#"
        out property <int> fast;
        out property <int> slow;
        a := GameClock {
            running: true; steps-per-second: 60;
            step(d, e, t) => { root.fast = t; }
        }
        b := GameClock {
            running: true; steps-per-second: 30; time-scale: 0.5;
            step(d, e, t) => { root.slow = t; }
        }
    "#,
        serde_json::json!([
            {"type":"advance_ticks","ticks":1},
            {"type":"advance_frames","frames":1,"milliseconds":15},
            {"type":"advance_ticks","ticks":2},
            {"type":"expect_property","name":"fast","value":3},
            {"type":"expect_property","name":"slow","value":0},
            {"type":"advance_ticks","ticks":1},
            {"type":"expect_property","name":"fast","value":4},
            {"type":"expect_property","name":"slow","value":1}
        ]),
    );
    let output = run(&compiler, &path);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
