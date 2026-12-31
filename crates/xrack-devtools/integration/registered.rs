//! Integration with the actual trusted compiler and Studio worker binaries.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use xrack_devtools::Workspace;

fn binary(name: &str) -> std::io::Result<PathBuf> {
    let path = std::env::var_os(name).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Missing test executable path in {name}"),
        )
    })?;
    PathBuf::from(path).canonicalize()
}

#[test]
fn studio_launcher_preserves_saved_diagnostics_and_utf16_columns() -> std::io::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(temp.path()).unwrap();
    let entry = "项目 file.xr";
    let source =
        "export component Demo inherits Window {\r\n Text { text <- \"中🙂\" + unknown; }\r\n}";
    fs::write(temp.path().join(entry), source).unwrap();
    let result = Command::new(binary("XRACK_STUDIO")?)
        .arg("check-source")
        .arg("--workspace")
        .arg(temp.path())
        .args(["--entry", entry])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report, workspace.check_source(entry, "studio").value);
    assert_eq!(report["data"]["passed"], false);
    let start = &report["data"]["diagnostics"][0]["range"]["start"];
    assert_eq!(start["line"], 1);
    assert_eq!(
        start["character"],
        " Text { text <- \"中🙂\" + ".encode_utf16().count()
    );
    Ok(())
}

#[test]
fn registered_workers_verify_isolated_content_and_handle_negative_results() -> std::io::Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let compiler = binary("XRACKC")?;
    let studio = binary("XRACK_STUDIO")?;
    let project = root.join("test.xrgame");
    let cook = root.join("cook");
    let install = root.join("install");
    for result in [
        Command::new(&studio)
            .arg("new")
            .arg(&project)
            .args(["--template", "field-kit"])
            .output()
            .unwrap(),
        Command::new(&studio)
            .arg("--project")
            .arg(&project)
            .arg("--cook")
            .arg(&cook)
            .output()
            .unwrap(),
        Command::new(&studio)
            .arg("--install")
            .arg(&cook)
            .arg("--export")
            .arg(&install)
            .output()
            .unwrap(),
    ] {
        assert!(result.status.success(), "{result:?}");
    }
    let scene = fs::read(project.join("scene.xrscene")).unwrap();
    fs::write(
        root.join("app.xr"),
        r#"export component Demo inherits Window {
        in-out property <int> value: 0;
        go := Button { width: 80px; height: 40px; clicked => {root.value=1;} }
    }"#,
    )
    .unwrap();
    let scenario = json!({"version":1,"source":"app.xr","component":"Demo","viewport":[120,100],
        "steps":[{"type":"click","id":"go"},{"type":"expect_property","name":"value","value":1}]});
    fs::write(root.join("test.xrtest"), scenario.to_string()).unwrap();
    fs::write(root.join("steps.json"),r#"[{"steps":15,"events":[{"type":"key","key":"d","down":true,"shift":false,"control":false}]},{"steps":15,"events":[{"type":"key","key":"d","down":false,"shift":false,"control":false}]}]"#).unwrap();
    let config = root.join("trusted.json");
    fs::write(&config,json!({"workspace":root,"compiler":compiler,"studio":studio,"cases":{
        "ui":{"kind":"ui","file":"test.xrtest"},
        "assets":{"kind":"resources","entry":"app.xr"},
        "map":{"kind":"trial","project":"test.xrgame","input":"steps.json","inputScene":"arena"},
        "media":{"kind":"audio","directory":"."},
        "release":{"kind":"release","index":"cook","installed":"install","previous":"cook"}
    }}).to_string()).unwrap();
    let workspace = Workspace::open(&root)
        .unwrap()
        .for_mcp()
        .unwrap()
        .with_tasks(Some(&config))
        .unwrap();
    let call = |op: &str, args: Value| {
        let desc = workspace.operations().find(|d| d.id() == op).unwrap();
        let response = workspace.execute(desc, &args, "test");
        assert_eq!(response.value["ok"], true, "{}", response.value);
        response.value["data"].clone()
    };
    let test = call("test.run@1", json!({"caseId":"ui"}));
    let resources = call("assets.validate@1", json!({"caseId":"assets"}));
    assert_eq!(resources["report"]["passed"], true, "{resources}");
    assert_eq!(test["report"]["completed_steps"], 2, "{test}");
    assert_eq!(test["passed"], true);
    let mut broken = scenario;
    broken["steps"][1]["value"] = json!(333);
    fs::write(root.join("test.xrtest"), broken.to_string()).unwrap();
    let failed = call("test.run@1", json!({"caseId":"ui"}));
    assert_eq!(failed["passed"], false, "{failed}");
    assert!(!failed["report"]["failure"].is_null());
    fs::write(
        root.join("app.xr"),
        r#"export component Demo inherits Window {
        Image { source: @image-url("missing.png"); }
    }"#,
    )
    .unwrap();
    let assets = call("assets.validate@1", json!({"caseId":"assets"}));
    assert_eq!(assets["passed"], false, "{assets}");
    assert!(
        assets["message"]
            .as_str()
            .is_some_and(|s| s.contains("missing.png"))
    );
    assert!(
        !assets
            .to_string()
            .contains(root.file_name().unwrap().to_str().unwrap())
    );
    let release = call("release.verify@1", json!({"caseId":"release"}));
    assert_eq!(release["report"]["changedCount"], 0, "{release}");
    let victim = install.join("scene.xrscene");
    assert!(victim.is_file());
    fs::write(victim, b"modified").unwrap();
    assert_eq!(
        call("release.verify@1", json!({"caseId":"release"}))["passed"],
        false
    );
    let trial = call("game.step@1", json!({"caseId":"map","steps":5}));
    assert_eq!(trial["report"]["verifiedTick"], "5", "{trial}");
    let replay = call("game.replay@1", json!({"caseId":"map","steps":30}));
    assert_eq!(replay["report"]["verifiedTick"], "30", "{replay}");
    let start = call(
        "project.preflight@1",
        json!({"caseId":"map","steps":4,"background":true}),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let status = call("job.status@1", json!({"jobId":start["jobId"]}));
        if status["state"] != "running" {
            assert_eq!(status["state"], "succeeded", "{status}");
            assert_eq!(status["result"]["report"]["published"], false);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::write(root.join("bad.wav"), b"bad data").unwrap();
    let media = call("assets.validate@1", json!({"caseId":"media"}));
    assert_eq!(media["report"]["errors"], 1, "{media}");
    assert_eq!(media["passed"], false);
    assert_eq!(fs::read(project.join("scene.xrscene"))?, scene);
    Ok(())
}
