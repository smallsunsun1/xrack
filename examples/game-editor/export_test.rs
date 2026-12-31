//! Relocation smoke test using the actual desktop CLI and the packaged binary.
use std::{fs, io, path::PathBuf, process::Command};

#[test]
fn native_package_survives_relocation() -> io::Result<()> {
    let root = std::env::temp_dir().join(format!("xrack-player-{}", std::process::id()));
    fs::create_dir(&root)?;
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let dest = root.join("desktop");
    let export = || {
        Command::new(&editor)
            .env("HOME", &root)
            .arg("--export")
            .arg(&dest)
            .arg("--bundle")
            .output()
    };
    let out = export()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!export()?.status.success());
    let moved = root.join("moved game");
    fs::rename(&dest, &moved)?;
    let player = moved.join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX));
    let check = || {
        Command::new(&player)
            .current_dir(&root)
            .args(["--check", "120"])
            .output()
    };
    let out = check()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("simulated 120 ticks"));
    fs::remove_file(moved.join("content.xrgame/scene.xrscene"))?;
    assert!(!check()?.status.success());
    fs::remove_dir_all(root)
}

#[test]
fn bundled_patrol_uses_declared_mesh_and_material() -> io::Result<()> {
    let dest = std::env::temp_dir().join(format!("xrack-route-{}", std::process::id()));
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let out = Command::new(&editor)
        .arg("--map")
        .arg(std::env::var_os("XRACK_TEST_MAP").unwrap())
        .arg("--asset")
        .arg(std::env::var_os("XRACK_TEST_MODEL").unwrap())
        .arg("--export")
        .arg(&dest)
        .output()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dest.join("assets/0000/beacon.mtl").is_file());
    let check = Command::new(&editor)
        .current_dir(&dest)
        .args(["--project", ".", "--check", "700"])
        .output()?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(String::from_utf8_lossy(&check.stdout).contains("simulated 700 ticks"));
    std::fs::remove_dir_all(dest)?;
    Ok(())
}

#[test]
fn create_two_scenes_build_move_and_validate_every_level() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("new-game-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let project = dir.join("prism");
    let bundle = dir.join("game");
    let create = || {
        Command::new(&editor)
            .arg("--new")
            .arg(&project)
            .args(["--template", "arena"])
            .output()
    };
    let made = create()?;
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    assert!(!create()?.status.success());
    assert!(project.join("arena.xrscene").is_file());
    let packaged = Command::new(&editor)
        .arg("--project")
        .arg(&project)
        .arg("--export")
        .arg(&bundle)
        .arg("--bundle")
        .output()?;
    assert!(
        packaged.status.success(),
        "{}",
        String::from_utf8_lossy(&packaged.stderr)
    );
    let full = dir.join("full");
    let patch = dir.join("patch");
    let base = dir.join("base");
    let updated = dir.join("updated");
    let run = |args: &[&str]| -> io::Result<String> {
        let r = Command::new(&editor)
            .current_dir(&dir)
            .args(args)
            .output()?;
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        Ok(String::from_utf8_lossy(&r.stdout).to_string())
    };
    run(&[
        "--project",
        project.to_str().unwrap(),
        "--cook",
        full.to_str().unwrap(),
    ])?;
    run(&[
        "--install",
        full.to_str().unwrap(),
        "--export",
        base.to_str().unwrap(),
    ])?;
    let mut changed = fs::read(project.join("scene.xrscene"))?;
    changed.push(b' ');
    fs::write(project.join("scene.xrscene"), &changed)?;
    assert!(
        run(&[
            "--project",
            project.to_str().unwrap(),
            "--cook",
            patch.to_str().unwrap(),
            "--previous",
            full.to_str().unwrap()
        ])?
        .contains("packed 1 files")
    );
    run(&[
        "--install",
        patch.to_str().unwrap(),
        "--base",
        base.to_str().unwrap(),
        "--export",
        updated.to_str().unwrap(),
    ])?;
    assert_eq!(fs::read(updated.join("scene.xrscene"))?, changed);
    run(&["--project", updated.to_str().unwrap(), "--check", "3"])?;
    fs::remove_dir_all(project)?;
    let moved = dir.join("moved");
    fs::rename(bundle, &moved)?;
    let run = || {
        Command::new(moved.join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX)))
            .args(["--check", "240"])
            .current_dir(&dir)
            .output()
    };
    let ok = run()?;
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    fs::write(moved.join("content.xrgame/scene.xrscene"), "bad")?;
    assert!(!run()?.status.success());
    fs::remove_dir_all(dir)
}

#[test]
fn offline_merge_writes_a_new_validated_file() -> io::Result<()> {
    let root = std::env::temp_dir().join(format!("scene-merge-{}", std::process::id()));
    fs::create_dir(&root)?;
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let run = |args: &[&str]| Command::new(&editor).current_dir(&root).args(args).output();
    assert!(
        run(&["--new", "base", "--template", "empty"])?
            .status
            .success()
    );
    let source = fs::read_to_string(root.join("base/scene.xrscene"))?;
    let edited = source.replace("\"x\": 0.0", "\"x\": 612.125");
    assert_ne!(source, edited);
    fs::write(root.join("their.xrscene"), edited)?;
    let args = [
        "--ancestor",
        "base/scene.xrscene",
        "--map",
        "base/scene.xrscene",
        "--merge",
        "their.xrscene",
        "--export",
        "next.xrscene",
    ];
    let output = run(&args)?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(fs::read_to_string(root.join("next.xrscene"))?.contains("\"x\": 612.125"));
    assert!(!run(&args)?.status.success());
    assert_eq!(fs::read_to_string(root.join("base/scene.xrscene"))?, source);
    fs::remove_dir_all(root)
}

#[test]
fn workbench_repairs_a_missing_source_without_changing_its_key_or_scenes() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("studio-repair-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let project = dir.join("project");
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    assert!(
        Command::new(&editor)
            .arg("--new")
            .arg(&project)
            .args(["--template", "patrol"])
            .output()?
            .status
            .success()
    );
    let scene = fs::read(project.join("scene.xrscene"))?;
    let before = fs::read(project.join("assets.json"))?;
    fs::remove_file(project.join("assets/beacon.obj"))?;
    let check = || {
        Command::new(&editor)
            .arg("--project")
            .arg(&project)
            .args(["--check", "2"])
            .output()
    };
    assert!(!check()?.status.success());
    let replace = dir.join("replacement.obj");
    let repair = || {
        Command::new(&editor)
            .arg("--project")
            .arg(&project)
            .args(["--repair-model", "beacon.obj", "--replacement"])
            .arg(&replace)
            .output()
    };
    assert!(!repair()?.status.success());
    assert_eq!(fs::read(project.join("assets.json"))?, before);
    fs::write(&replace, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let out = repair()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::remove_file(&replace)?;
    assert!(check()?.status.success());
    assert_eq!(fs::read(project.join("scene.xrscene"))?, scene);
    let manifest = fs::read_to_string(project.join("assets.json"))?;
    assert!(manifest.contains("beacon.obj") && manifest.contains("replacement.obj"));
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn module_catalog_and_linked_source_survive_a_delta_and_real_replay() -> io::Result<()> {
    use xrack_game::map::WorldMap;
    let tmp = tempfile::tempdir()?;
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let hybrid = PathBuf::from(std::env::var_os("XRACK_TEST_HYBRID").unwrap()).canonicalize()?;
    let root = tmp.path();
    let command = |args: &[&str]| {
        Command::new(&editor)
            .current_dir(root)
            .env("HOME", root)
            .args(args)
            .output()
    };
    let run = |args: &[&str]| -> io::Result<()> {
        let output = command(args)?;
        assert!(
            output.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    };
    let created = Command::new(&hybrid)
        .current_dir(root)
        .env("HOME", root)
        .args(["--project", "project", "--create", "--check", "3"])
        .output()?;
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    run(&["--project", "project", "--check", "120"])?;
    run(&["--project", "project", "--cook", "full"])?;
    run(&["--install", "full", "--export", "base"])?;
    let script = root.join("project/scripts/Rotor.xr");
    let file = root.join("project/scene.xrscene");
    let original = fs::read(&file)?;
    let source = fs::read_to_string(&script)?;
    let changed = source.replace("angle, 100", "angle, 167");
    assert_ne!(source, changed);
    fs::write(script, &changed)?;
    run(&[
        "--project",
        "project",
        "--cook",
        "patch",
        "--previous",
        "full",
    ])?;
    run(&[
        "--install",
        "patch",
        "--base",
        "base",
        "--export",
        "installed",
    ])?;
    run(&["--project", "project", "--export", "exported"])?;
    for folder in ["exported", "installed"] {
        let map = WorldMap::from_scene(&fs::read(root.join(folder).join("scene.xrscene"))?)?;
        let id = map.generated_id("rotor.main").unwrap();
        assert_eq!(
            map.scene.components(id).unwrap()["XRack"]["source"],
            changed
        );
        assert_eq!(
            fs::read_to_string(root.join(folder).join("scripts/Rotor.xr"))?,
            changed
        );
        run(&["--project", folder, "--check", "12"])?;
    }
    assert_eq!(fs::read(file)?, original);
    run(&[
        "--project",
        "installed",
        "--check",
        "8",
        "--record-replay",
        "saved",
    ])?;
    run(&["--project", "installed", "--verify-replay", "saved"])?;
    let path = root.join("installed/scenes.json");
    let mut catalog: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(catalog["modules"][0]["id"], "example.rotor");
    for (id, version) in [("example.rotor", 99), ("missing.module", 1)] {
        catalog["modules"][0] = serde_json::json!({"id":id,"version":version});
        fs::write(&path, serde_json::to_vec(&catalog)?)?;
        let result = command(&["--project", "installed", "--check", "1"])?;
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(id));
    }
    Ok(())
}

#[test]
fn independent_studio_defaults_to_empty_and_diagnoses_native_requirements() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let hybrid = PathBuf::from(std::env::var_os("XRACK_TEST_HYBRID").unwrap()).canonicalize()?;
    let project = tmp.path().join("My workspace");
    let create = Command::new(&editor).arg("--new").arg(&project).output()?;
    assert!(create.status.success(), "{:?}", create.stderr);
    assert!(project.join("scene.xrscene").is_file());
    assert!(!project.join("arena.xrscene").exists());
    let inspect = |path: &std::path::Path| -> io::Result<serde_json::Value> {
        let result = Command::new(&editor)
            .arg("--inspect-project")
            .arg(path)
            .output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(serde_json::from_slice(&result.stdout)?)
    };
    let ready = inspect(&project)?;
    assert_eq!(ready["compatible"], true);
    assert_eq!(ready["entry"], "scene");
    let out = tmp.path().join("export");
    assert!(
        Command::new(&editor)
            .arg("--project")
            .arg(&project)
            .arg("--export")
            .arg(&out)
            .arg("--bundle")
            .status()?
            .success()
    );
    let moved = tmp.path().join("Relocated player");
    fs::rename(&out, &moved)?;
    #[cfg(windows)]
    {
        let redirect = if cfg!(target_arch = "aarch64") {
            "mimalloc-redirect-arm64.dll"
        } else {
            "mimalloc-redirect.dll"
        };
        for file in ["mimalloc-override.dll", redirect] {
            assert_eq!(
                fs::read(moved.join(file))?,
                fs::read(editor.with_file_name(file))?
            );
        }
        assert!(fs::read_to_string(moved.join("mimalloc.txt"))?.contains("MIT License"));
    }
    let launched = Command::new(
        moved
            .join("xrack-player")
            .with_extension(std::env::consts::EXE_EXTENSION),
    )
    .current_dir(tmp.path())
    .args(["--check", "60"])
    .output()?;
    assert!(
        launched.status.success(),
        "Relocated player exited with {}: {}",
        launched.status,
        String::from_utf8_lossy(&launched.stderr)
    );
    assert!(String::from_utf8_lossy(&launched.stdout).contains("60 ticks"));
    fs::rename(
        project.join("scene.xrscene"),
        project.join("renamed.xrscene"),
    )?;
    let missing = inspect(&project)?;
    assert_eq!(missing["compatible"], false);
    assert_eq!(missing["missing_scenes"][0], "scene.xrscene");
    let mixed = tmp.path().join("native");
    assert!(
        Command::new(hybrid)
            .arg("--project")
            .arg(&mixed)
            .args(["--create", "--check", "3"])
            .status()?
            .success()
    );
    let required = inspect(&mixed)?;
    assert_eq!(required["compatible"], false);
    assert_eq!(required["modules"][0]["id"], "example.rotor");
    assert!(
        required["module_error"]
            .as_str()
            .unwrap()
            .contains("example.rotor")
    );
    Ok(())
}

#[test]
fn preflight_locates_rejected_properties_and_preserves_broken_drafts() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let studio = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&studio)
            .current_dir(temp.path())
            .env("HOME", temp.path())
            .args(args)
            .output()
    };
    let create = run(&["new", "world.xrgame", "--template", "field-kit"])?;
    assert!(
        create.status.success(),
        "{}",
        String::from_utf8_lossy(&create.stderr)
    );
    let scene = temp.path().join("world.xrgame/arena.xrscene");
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&scene)?)?;
    for (component, field, bad, required) in [
        (
            "MotionGraph",
            "graph.wires[0].priority",
            "0",
            "InvalidValue",
        ),
        (
            "MotionGraph",
            "graph.wires[0].advance",
            "Unknown",
            "InvalidValue",
        ),
        (
            "MotionGraph",
            "graph.wires[0].to",
            "98765",
            "End point not found",
        ),
        ("Groups", "names[1]", "crew", "duplicates"),
    ] {
        let mut draft = original.clone();
        let record = &mut draft["objects"][0]["components"][component];
        if component == "Groups" {
            record["names.len"] = "2".into();
        }
        record[field] = bad.into();
        let damaged = serde_json::to_vec(&draft)?;
        fs::write(&scene, &damaged)?;
        let result = run(&[
            "preflight",
            "--project",
            "world.xrgame",
            "--target",
            "content",
            "--ticks",
            "2",
            "--export",
            "installed",
        ])?;
        assert!(!result.status.success());
        assert!(!temp.path().join("installed").exists());
        assert_eq!(fs::read(&scene)?, damaged);
        let report: serde_json::Value = serde_json::from_slice(&result.stdout)?;
        assert_eq!(report["ready"], false);
        let error = report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|row| row["error"].as_str())
            .unwrap();
        for part in [
            "arena.xrscene",
            "object #1",
            &format!("{component}.{field}"),
            required,
        ] {
            assert!(error.contains(part), "Missing {part} in {error}");
        }
    }
    Ok(())
}

#[test]
fn preflight_checks_every_scene_then_publishes_without_overwrite() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&editor)
            .current_dir(root)
            .env("HOME", root)
            .args(args)
            .output()
    };
    let make = run(&["--new", "project", "--template", "arena"])?;
    assert!(make.status.success(), "{:?}", make.stderr);
    let check = |options: &[&str], ok: bool| -> io::Result<serde_json::Value> {
        let mut args = vec!["preflight", "--project", "project", "--ticks", "3"];
        args.extend_from_slice(options);
        let r = run(&args)?;
        assert_eq!(
            r.status.success(),
            ok,
            "{} {}",
            String::from_utf8_lossy(&r.stdout),
            String::from_utf8_lossy(&r.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&r.stdout)?;
        assert_eq!(report["ready"], ok);
        Ok(report)
    };
    let before = fs::read(root.join("project/arena.xrscene"))?;
    fs::write(
        root.join("portable.json"),
        r#"{"target":"content","ticks":9,"require_clean":true}"#,
    )?;
    let preset = check(&["--preset", "portable.json"], true)?;
    assert_eq!(preset["target"], "content");
    assert_eq!(preset["ticks_per_level"], 3);
    let inputs = preset["inputs"].as_array().unwrap();
    assert!(!inputs.is_empty());
    assert_eq!(
        preset["input_bytes"],
        inputs
            .iter()
            .map(|entry| entry["bytes"].as_u64().unwrap())
            .sum::<u64>()
    );
    fs::write(root.join("limit.json"), r#"{"max_input_bytes":0}"#)?;
    check(
        &["--preset", "limit.json", "--export", "over-budget"],
        false,
    )?;
    assert!(!root.join("over-budget").exists());
    fs::write(root.join("project/.xrack-recovery"), b"unsaved")?;
    check(
        &["--preset", "portable.json", "--export", "with-draft"],
        false,
    )?;
    assert!(!root.join("with-draft").exists());
    fs::remove_file(root.join("project/.xrack-recovery"))?;
    let input = root
        .join("project")
        .join(inputs[0]["file"].as_str().unwrap());
    let backup = root.join("backup");
    fs::rename(&input, &backup)?;
    let broken = check(&["--preset", "portable.json"], false)?;
    assert!(broken["inputs"][0]["error"].is_string());
    assert_eq!(broken["inputs"][0]["assets"], inputs[0]["assets"]);
    fs::rename(&backup, &input)?;
    check(&["--target", "mobile-project", "--export", "touch"], true)?;
    assert!(root.join("touch/BUILD.bazel").is_file());
    assert!(root.join("touch/main.rs").is_file());
    assert!(root.join("touch/bundle/payload/arena.xrscene").is_file());
    let mobile = check(&["--target", "mobile-bundle", "--export", "portable"], true)?;
    assert_eq!(
        mobile["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["stage"] == "suspend_and_restart")
            .count(),
        2
    );
    assert!(root.join("portable/bundle.json").is_file());
    assert!(root.join("portable/payload/arena.xrscene").is_file());
    let dry = check(&["--target", "content"], true)?;
    assert_eq!(dry["published"], false);
    let replay = dry["replay"].as_array().unwrap();
    assert_eq!(replay.len(), 2);
    for level in replay {
        assert_eq!(level["restored_tick"], 3);
        assert_eq!(level["compared_steps"], 3);
        assert!(level["checkpoint_bytes"].as_u64().unwrap() > 0);
    }
    assert_eq!(
        dry["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["stage"] == "simulate_and_restore")
            .count(),
        2
    );
    assert_eq!(before, fs::read(root.join("project/arena.xrscene"))?);
    let cooked = run(&["--project", "project", "--cook", "initial-cook"])?;
    assert!(cooked.status.success(), "{:?}", cooked.stderr);
    let installed = run(&["--install", "initial-cook", "--export", "initial-install"])?;
    assert!(installed.status.success(), "{:?}", installed.stderr);
    let original_install = fs::read(root.join("initial-install/arena.xrscene"))?;
    let mut modified = before.clone();
    modified.push(b'\n');
    fs::write(root.join("project/arena.xrscene"), modified)?;
    let patch = check(
        &[
            "--target",
            "content",
            "--previous",
            "initial-cook",
            "--base",
            "initial-install",
            "--export",
            "updated",
        ],
        true,
    )?;
    assert_eq!(patch["incremental"], true);
    assert!(patch["cooked_files"].as_u64() < patch["installed_files"].as_u64());
    assert_eq!(
        original_install,
        fs::read(root.join("initial-install/arena.xrscene"))?
    );
    assert!(root.join("updated/arena.xrscene").is_file());
    check(
        &[
            "--target",
            "content",
            "--previous",
            "initial-cook",
            "--base",
            "missing",
            "--export",
            "partial",
        ],
        false,
    )?;
    assert!(!root.join("partial").exists());
    let invalid = check(&["--target", "android", "--export", "unsupported"], false)?;
    assert_eq!(invalid["checks"][0]["stage"], "target");
    assert!(!root.join("unsupported").exists());
    let done = check(&["--export", "build"], true)?;
    assert_eq!(done["published"], true);
    let player = root
        .join("build")
        .join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX));
    let r = Command::new(player)
        .env("HOME", root)
        .args(["--check", "3"])
        .output()?;
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    check(&["--export", "build"], false)?;
    assert!(root.join("build/content.xrgame/arena.xrscene").is_file());
    for name in dry["levels"].as_array().unwrap() {
        fs::remove_file(root.join(format!("project/{}.xrscene", name.as_str().unwrap())))?;
    }
    let failed = check(&["--export", "bad"], false)?;
    assert_eq!(
        failed["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["stage"] == "scene_file" && v["error"].is_string())
            .count(),
        2
    );
    assert!(!root.join("bad").exists());
    Ok(())
}

#[test]
fn balance_sheet_rejects_stale_or_invalid_edits_before_creating_a_project() -> io::Result<()> {
    let d = tempfile::tempdir()?;
    let editor = PathBuf::from(std::env::var_os("XRACK_TEST_EDITOR").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&editor)
            .current_dir(d.path())
            .env("HOME", d.path())
            .args(args)
            .output()
    };
    assert!(
        run(&["--new", "demo", "--template", "arena"])?
            .status
            .success()
    );
    let read = |name: &str| -> io::Result<serde_json::Value> {
        let out = run(&["balance", "--project", name, "--component", "Attributes"])?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(serde_json::from_slice(&out.stdout)?)
    };
    let source = read("demo")?;
    let mut sheet = source.clone();
    let rows = sheet["rows"].as_array_mut().unwrap();
    let i = rows.iter().position(|r| r["field"] == "health").unwrap();
    let apply = |sheet: &serde_json::Value| {
        fs::write(d.path().join("sheet.json"), serde_json::to_vec(sheet)?)?;
        run(&[
            "balance",
            "--project",
            "demo",
            "--apply",
            "sheet.json",
            "--export",
            "result",
        ])
    };
    sheet["rows"][i]["value"] = "0".into();
    assert!(!apply(&sheet)?.status.success());
    assert!(!d.path().join("result").exists());
    sheet["rows"][i]["value"] = "543".into();
    let mut stale = sheet.clone();
    stale["rows"][i]["original"] = "17".into();
    assert!(!apply(&stale)?.status.success());
    let result = apply(&sheet)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(read("result")?["rows"][i]["value"], "543");
    assert_eq!(read("demo")?, source);
    assert!(!apply(&sheet)?.status.success());
    Ok(())
}

#[test]
fn browser_preflight_compiles_linked_actors_and_hud_before_publishing() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let studio = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&studio)
            .current_dir(tmp.path())
            .env("HOME", tmp.path())
            .args(args)
            .output()
    };
    let make = run(&["new", "kit", "--template", "field-kit"])?;
    assert!(
        make.status.success(),
        "{}",
        String::from_utf8_lossy(&make.stderr)
    );
    let base = [
        "preflight",
        "--project",
        "kit",
        "--ticks",
        "4",
        "--target",
        "web",
    ];
    let result = run(&base)?;
    assert!(
        result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(report["levels"].as_array().unwrap().len(), 4);
    assert!(
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["stage"] == "web_aot")
    );
    assert_eq!(report["published"], false);
    let mut publish = base.to_vec();
    publish.extend(["--export", "web-out"]);
    let blocked = run(&publish)?;
    assert!(!blocked.status.success());
    assert!(!tmp.path().join("web-out").exists());
    fs::write(
        tmp.path().join("kit/scripts/gate.xr"),
        b"export component Broken inherits Object {}",
    )?;
    let bad = run(&base)?;
    assert!(!bad.status.success());
    Ok(())
}

#[test]
fn field_kit_installed_input_recording_uses_the_same_campaign_on_restart() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let studio = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&studio)
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .args(args)
            .output()
    };
    let success = |args: &[&str]| -> io::Result<()> {
        let result = run(args)?;
        assert!(
            result.status.success(),
            "{args:?} {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(())
    };
    success(&["new", "kit", "--template", "field-kit"])?;
    let operations = r#"[{"steps":1,"events":[{"type":"buy","key":"blade"}]},{"steps":2,"events":[{"type":"equip","key":"blade","enabled":true},{"type":"assert_fact","key":"gold","value":25}]}]"#;
    fs::write(dir.path().join("bad.json"), operations.replace("25", "24"))?;
    let failed = run(&[
        "preflight",
        "--project",
        "kit",
        "--target",
        "content",
        "--ticks",
        "3",
        "--play-scene",
        "board",
        "--play-input",
        "bad.json",
        "--export",
        "bad-install",
    ])?;
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stdout).contains("Expected gold=24"));
    assert!(!dir.path().join("bad-install").exists());
    fs::write(dir.path().join("shop.json"), operations)?;
    success(&[
        "preflight",
        "--play-scene",
        "board",
        "--play-input",
        "shop.json",
        "--project",
        "kit",
        "--target",
        "content",
        "--ticks",
        "3",
        "--export",
        "installed",
    ])?;
    fs::write(dir.path().join("idle"), r#"[{"steps":2,"events":[]}]"#)?;
    fs::write(
        dir.path().join("move"),
        r#"[{"steps":1,"events":[{"type":"key","key":"d","down":true,"shift":false,"control":false}]},{"steps":1,"events":[{"type":"key","key":"d","down":false,"shift":false,"control":false}]}]"#,
    )?;
    for level in ["board", "arena", "platform"] {
        for input in ["idle", "move"] {
            let tape = format!("{level}-{input}.xrreplay");
            success(&[
                "--project",
                "installed",
                "--trial-scene",
                level,
                "--trial-input",
                input,
                "--check",
                "2",
                "--record-replay",
                &tape,
            ])?;
            for project in ["kit", "installed"] {
                success(&["--project", project, "--verify-replay", &tape])?;
            }
        }
    }
    let file = dir.path().join("kit/play.json");
    let mut cfg: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    cfg["globals"]["gold"] = 36.into();
    fs::write(file, serde_json::to_vec(&cfg)?)?;
    let failed = run(&["--project", "kit", "--verify-replay", "board-idle.xrreplay"])?;
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("difference at frame 1"));
    Ok(())
}

#[test]
fn package_install_bind_shared_data_and_atomic_upgrade() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let studio = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&studio)
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .args(args)
            .output()
    };
    let ok = |args: &[&str]| -> io::Result<()> {
        let result = run(args)?;
        assert!(
            result.status.success(),
            "{args:?} {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(())
    };
    let source = r#"export component ActorLogic inherits Object {
        callback read-int(owner:string,path:string)->int;
        signal pose(yaw:int,scale:int);
        public function tick(frame:int,hp:int){root.pose.emit(frame%root.read-int("Skill","cooldown"),100);}
    }"#;
    let package = |name: &str,
                   revision: u32,
                   health: i64,
                   ability: &str,
                   requires: serde_json::Value|
     -> io::Result<()> {
        let path = dir.path().join(name);
        fs::create_dir_all(&path)?;
        fs::write(path.join("Guard.xr"), source)?;
        let mut resources =
            serde_json::json!({"unit":{"kind":"enemy","health":health,"ability":ability}});
        if name != "patrol" {
            resources["strike"] = serde_json::json!({"kind":"ability","damage":revision*7,"cooldown":"550ms","windup":"220ms"});
        }
        fs::write(
            path.join("kit.json"),
            serde_json::to_vec(&serde_json::json!({
                "name":name,"revision":revision,"actors":["Guard"],"bindings":{"Guard":"unit"},"resources":resources,"requires":requires
            }))?,
        )
    };
    ok(&["new", "base", "--template", "field-kit"])?;
    package("oversized", 1, 100_001, "strike", serde_json::json!({}))?;
    let rejected = run(&["build-kit", "--source", "oversized", "--output", "invalid"])?;
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Invalid enemy definition unit"));
    assert!(!dir.path().join("invalid").exists());
    package("combat", 1, 96, "strike", serde_json::json!({}))?;
    ok(&[
        "install-kit",
        "--project",
        "base",
        "--kit",
        "combat",
        "--output",
        "one",
    ])?;
    let bind = |base: &str, name: &str, id: &str, out: &str| {
        ok(&[
            "bind-kit",
            "--name",
            name,
            "--project",
            base,
            "--level",
            "arena",
            "--placement",
            id,
            "--actor",
            "Guard",
            "--output",
            out,
        ])
    };
    bind("one", "combat", "4", "two")?;
    bind("two", "combat", "5", "three")?;
    let scene = |name: &str| -> io::Result<serde_json::Value> {
        Ok(serde_json::from_slice(&fs::read(
            dir.path().join(name).join("arena.xrscene"),
        )?)?)
    };
    for obj in &scene("three")?["objects"].as_array().unwrap()[3..5] {
        assert_eq!(obj["components"]["Attributes"]["health"], "96");
        assert_eq!(obj["components"]["Skill"]["cooldown"], "28");
        assert_eq!(obj["components"]["CastTiming"]["windup"], "11");
    }
    let tune = |from: &str, out: &str, health: Option<&str>| -> io::Result<()> {
        let result = run(&["balance", "--project", from, "--component", "Attributes"])?;
        assert!(result.status.success());
        let mut sheet: serde_json::Value = serde_json::from_slice(&result.stdout)?;
        let row = sheet["rows"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["level"] == "arena" && r["actor"] == 4 && r["field"] == "health")
            .unwrap();
        if let Some(n) = health {
            row["value"] = n.into();
        } else {
            row["inherit"] = true.into();
        }
        fs::write(dir.path().join("change.json"), serde_json::to_vec(&sheet)?)?;
        ok(&[
            "balance",
            "--project",
            from,
            "--apply",
            "change.json",
            "--export",
            out,
        ])
    };
    // Reproduce an already installed project from before overrides existed.
    for (file, pointer) in [
        ("kits.lock.json", "/combat/mounts/0/applied/EnemyResource"),
        ("arena.xrscene", "/objects/3/components/EnemyResource"),
    ] {
        let path = dir.path().join("two").join(file);
        let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        data.pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("overrides.len");
        fs::write(path, serde_json::to_vec(&data)?)?;
    }
    tune("two", "edited", Some("133"))?;
    assert!(dir.path().join("edited/kits.lock.json").is_file());
    bind("edited", "combat", "5", "pair")?;
    let hp = |project: &str, expected: &str| -> io::Result<()> {
        let trace = format!("{project}.jsonl");
        ok(&[
            "debug-actor",
            "--project",
            project,
            "--scene",
            "1",
            "--actor",
            "4",
            "--ticks",
            "2",
            "--output",
            &trace,
        ])?;
        let text = fs::read_to_string(dir.path().join(trace))?;
        assert!(text.contains(&format!("hp = {expected}")), "{text}");
        Ok(())
    };
    hp("pair", "133")?;
    let install = |from: &str, name: &str, out: &str| {
        ok(&[
            "install-kit",
            "--project",
            from,
            "--kit",
            name,
            "--output",
            out,
        ])
    };
    package("patrol", 1, 32, "strike", serde_json::json!({"combat":1}))?;
    install("three", "patrol", "four")?;
    package("other", 1, 55, "strike", serde_json::json!({}))?;
    install("four", "other", "five")?;
    let upgrade = |from: &str, name: &str, out: &str| {
        run(&[
            "install-kit",
            "--project",
            from,
            "--kit",
            name,
            "--upgrade",
            "--output",
            out,
        ])
    };
    package(
        "patrol",
        2,
        32,
        "strike",
        serde_json::json!({"combat":1,"other":1}),
    )?;
    let failure = upgrade("five", "patrol", "bad")?;
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("Ambiguous"));
    assert!(!dir.path().join("bad").exists());
    package(
        "patrol",
        2,
        32,
        "combat::strike",
        serde_json::json!({"combat":1,"other":1}),
    )?;
    assert!(upgrade("five", "patrol", "six")?.status.success());
    // The dependency used by this actor is mounted in a different level.
    ok(&[
        "bind-kit",
        "--project",
        "six",
        "--level",
        "scene",
        "--placement",
        "4",
        "--actor",
        "Guard",
        "--name",
        "patrol",
        "--output",
        "dependent",
    ])?;
    package("combat", 2, 120, "strike", serde_json::json!({}))?;
    let preview = run(&["preview-kit", "--project", "dependent", "--kit", "combat"])?;
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&preview.stdout)?;
    assert_eq!(report["from"], 1);
    assert_eq!(report["to"], 2);
    assert_eq!(report["dependents"], serde_json::json!(["patrol"]));
    assert_eq!(report["placements"].as_array().unwrap().len(), 3);
    assert_eq!(
        scene("dependent")?["objects"][3]["components"]["Attributes"]["health"],
        "96"
    );
    let blocked = run(&[
        "uninstall-kit",
        "--project",
        "dependent",
        "--name",
        "combat",
        "--output",
        "denied",
    ])?;
    assert!(!blocked.status.success());
    assert!(!dir.path().join("denied").exists());
    assert!(upgrade("pair", "combat", "updated")?.status.success());
    hp("updated", "133")?;
    let upgraded = scene("updated")?;
    assert_eq!(
        upgraded["objects"][3]["components"]["Skill"]["strength"],
        "14"
    );
    assert_eq!(
        upgraded["objects"][4]["components"]["Attributes"]["health"],
        "120"
    );
    tune("updated", "inherited", None)?;
    hp("inherited", "120")?;
    ok(&[
        "unbind-kit",
        "--project",
        "updated",
        "--name",
        "combat",
        "--level",
        "arena",
        "--placement",
        "4",
        "--output",
        "single",
    ])?;
    assert_eq!(scene("single")?["objects"][3], scene("base")?["objects"][3]);
    assert_eq!(
        scene("single")?["objects"][4],
        scene("updated")?["objects"][4]
    );
    bind("single", "combat", "4", "rebound")?;
    hp("rebound", "120")?;
    ok(&[
        "uninstall-kit",
        "--project",
        "rebound",
        "--name",
        "combat",
        "--output",
        "clean",
    ])?;
    assert_eq!(scene("clean")?, scene("base")?);
    let play: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("clean/play.json"))?)?;
    assert!(play["resources"].get("combat::unit").is_none());
    install("clean", "combat", "again")?;
    let raw = run(&["--project", "updated", "--export", "copy"])?;
    assert!(
        raw.status.success(),
        "{}",
        String::from_utf8_lossy(&raw.stderr)
    );
    assert!(dir.path().join("copy/kits.lock.json").is_file());
    hp("copy", "133")?;
    let done = upgrade("dependent", "combat", "seven")?;
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let dependent: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("seven/scene.xrscene"))?)?;
    let guard = &dependent["objects"][3]["components"];
    assert_eq!(guard["Attributes"]["health"], "32");
    assert_eq!(guard["Skill"]["strength"], "14");
    let new = scene("seven")?;
    for obj in &new["objects"].as_array().unwrap()[3..5] {
        assert_eq!(obj["components"]["Attributes"]["health"], "120");
        assert_eq!(obj["components"]["Skill"]["strength"], "14");
    }
    let settings: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("seven/play.json"))?)?;
    assert_eq!(
        settings["resources"]["patrol::unit"]["ability"],
        "combat::strike"
    );
    assert_eq!(
        settings["resources"]["other::unit"]["ability"],
        "other::strike"
    );
    let path = dir.path().join("seven/arena.xrscene");
    let mut edited = new.clone();
    edited["objects"][4]["components"]["Attributes"]["health"] = "88".into();
    fs::write(&path, serde_json::to_vec(&edited)?)?;
    package("combat", 3, 200, "strike", serde_json::json!({}))?;
    assert!(
        !run(&["preview-kit", "--project", "seven", "--kit", "combat"])?
            .status
            .success()
    );
    assert!(!upgrade("seven", "combat", "conflict")?.status.success());
    assert!(!dir.path().join("conflict").exists());
    assert_eq!(scene("seven")?, edited);
    let only = dir.path().join("stats");
    fs::create_dir(&only)?;
    fs::write(
        only.join("kit.json"),
        r#"{"name":"stats","revision":1,"resources":{
        "strike":{"kind":"ability","damage":12,"cooldown":"1s"}
    }}"#,
    )?;
    install("base", "stats", "stats-installed")?;
    package(
        "patrol",
        1,
        32,
        "stats::strike",
        serde_json::json!({"stats":1}),
    )?;
    install("stats-installed", "patrol", "stats-linked")?;
    bind("stats-linked", "patrol", "4", "stats-play")?;
    assert_eq!(
        scene("stats-play")?["objects"][3]["components"]["Skill"]["strength"],
        "12"
    );
    Ok(())
}

#[test]
fn warden_kit_selects_hostiles_and_replays_explicit_skill_slots() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let studio = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let kit = root.join("source");
    fs::create_dir(&kit)?;
    for file in ["kit.json", "Rules.xr", "Warden.xr"] {
        fs::copy(
            PathBuf::from("examples/emberwatch").join(file),
            kit.join(file),
        )?;
    }
    let ok = |args: &[&str]| -> io::Result<Vec<u8>> {
        let result = Command::new(&studio)
            .current_dir(root)
            .env("HOME", root)
            .args(args)
            .output()?;
        assert!(
            result.status.success(),
            "{args:?} {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(result.stdout)
    };
    ok(&["new", "base", "--template", "field-kit"])?;
    ok(&[
        "build-kit",
        "--source",
        kit.to_str().unwrap(),
        "--output",
        "guards",
    ])?;
    ok(&[
        "install-kit",
        "--project",
        "base",
        "--kit",
        "guards",
        "--output",
        "installed",
    ])?;
    for (src, id, dest) in [("installed", "4", "one"), ("one", "5", "pair")] {
        ok(&[
            "bind-kit",
            "--project",
            src,
            "--name",
            "emberwatch",
            "--actor",
            "Warden",
            "--level",
            "arena",
            "--placement",
            id,
            "--output",
            dest,
        ])?;
    }
    ok(&[
        "debug-actor",
        "--project",
        "pair",
        "--scene",
        "1",
        "--actor",
        "4",
        "--ticks",
        "360",
        "--output",
        "trace.jsonl",
    ])?;
    let trace = fs::read_to_string(root.join("trace.jsonl"))?;
    let rows = trace
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(rows.iter().any(|v| {
        v["event"] == "target-changed"
            && v["arguments"]
                .as_str()
                .is_some_and(|s| s.ends_with("target = 2"))
    }));
    let blade = rows.iter().find(|r| r["event"] == "weapon-hit").unwrap();
    assert_eq!(blade["weapon"]["socket"], "BladeGrip");
    assert_eq!(blade["weapon"]["hit"], true);
    assert!(
        blade["weapon"]["frame"]
            .as_f64()
            .is_some_and(|n| (3.0..=6.0).contains(&n))
    );
    assert_ne!(blade["weapon"]["grip"], blade["weapon"]["tip"]);
    assert!(rows.iter().any(|r| r["event"] == "combo-queued"));
    let launch = rows
        .iter()
        .find(|r| r["event"] == "ability-cast" && r["arguments"] == "slot = 1")
        .unwrap();
    let hit = rows
        .iter()
        .find(|r| r["event"] == "ability-hit" && r["arguments"] == "slot = 1")
        .unwrap();
    assert!(hit["tick"].as_u64().unwrap() > launch["tick"].as_u64().unwrap());
    assert!(rows.iter().any(|row| {
        row["projectiles"]
            .as_array()
            .is_some_and(|shots| !shots.is_empty())
    }));
    for slot in [0, 1] {
        let index = rows
            .iter()
            .position(|v| {
                v["event"] == "ability-cast" && v["arguments"] == format!("slot = {slot}")
            })
            .unwrap();
        // An instant impact can have its own signal row in the same tick.
        // Inspect the first pose evaluation after the cast.
        let next = rows[index + 1..]
            .iter()
            .find(|row| row["event"] == "tick")
            .unwrap();
        assert_eq!(
            next["tick"].as_u64(),
            rows[index]["tick"].as_u64().map(|tick| tick + 1)
        );
        assert!(next["output"]["pose"][1].as_i64().unwrap() > 100);
    }
    // Put the manual attacker in the clear east-west corridor. Range alone
    // cannot make a projectile cross the rock ridge around its spawn.
    let scene_file = root.join("pair/arena.xrscene");
    let mut scene: serde_json::Value = serde_json::from_slice(&fs::read(&scene_file)?)?;
    let actor = scene["objects"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["id"] == 4)
        .unwrap();
    actor["space"]["point"] = serde_json::json!([520, 322]);
    fs::write(&scene_file, serde_json::to_vec(&scene)?)?;
    // Give the manual scenario enough range to attack on the first tick,
    // and exercise nested instance overrides on a secondary skill.
    let mut sheet: serde_json::Value = serde_json::from_slice(&ok(&[
        "balance",
        "--project",
        "pair",
        "--component",
        "SkillSet",
    ])?)?;
    let row = sheet["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| {
            row["level"] == "arena"
                && row["actor"] == 4
                && row["field"] == "additional[0].skill.range"
        })
        .unwrap();
    row["value"] = "20".into();
    fs::write(root.join("range.json"), serde_json::to_vec(&sheet)?)?;
    ok(&[
        "balance",
        "--project",
        "pair",
        "--apply",
        "range.json",
        "--export",
        "manual",
    ])?;
    fs::write(
        root.join("manual.json"),
        r#"[{"steps":12,"events":[{"type":"cast_slot","actor":4,"slot":1,"target":2}]}]"#,
    )?;
    ok(&[
        "--project",
        "manual",
        "--trial-scene",
        "arena",
        "--trial-input",
        "manual.json",
        "--check",
        "12",
        "--record-replay",
        "tape.xrreplay",
    ])?;
    ok(&["--project", "manual", "--verify-replay", "tape.xrreplay"])?;
    Ok(())
}

#[test]
fn dependency_reimport_reviews_sidecars_and_rejects_stale_publication() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let studio = PathBuf::from(std::env::var_os("XRACK_TEST_STUDIO").unwrap()).canonicalize()?;
    let run = |args: &[&str]| {
        Command::new(&studio)
            .current_dir(tmp.path())
            .env("HOME", tmp.path())
            .args(args)
            .output()
    };
    let success = |args: &[&str]| -> io::Result<Vec<u8>> {
        let out = run(args)?;
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(out.stdout)
    };
    success(&["new", "kit", "--template", "field-kit"])?;
    let project = tmp.path().join("kit");
    let index = project.join("assets.json");
    success(&["asset-paths", "--project", "kit", "--index"])?;
    let prior = fs::read(&index)?;
    let manifest: serde_json::Value = serde_json::from_slice(&prior)?;
    let row = &manifest["assets"]["beacon.obj"];
    let sidecar = row["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .find(|s| s.ends_with(".mtl"))
        .unwrap();
    let file = project.join(sidecar);
    let preview = || -> io::Result<serde_json::Value> {
        Ok(serde_json::from_slice(&success(&[
            "reimport-changed",
            "--project",
            "kit",
        ])?)?)
    };
    let apply = |p: &serde_json::Value| {
        run(&[
            "reimport-changed",
            "--project",
            "kit",
            "--apply",
            p["token"].as_str().unwrap(),
        ])
    };
    let source = fs::read_to_string(&file)?;
    fs::remove_file(&file)?;
    let missing = preview()?;
    assert_eq!(missing["missing"], serde_json::json!([sidecar]));
    assert!(!apply(&missing)?.status.success());
    fs::write(&file, format!("{source}\n# first revision\n"))?;
    let plan = preview()?;
    assert_eq!(plan["changed"], serde_json::json!([sidecar]));
    assert_eq!(
        plan["affected"]["beacon.obj"],
        row["revision"].as_u64().unwrap() + 1
    );
    assert!(plan["scenes"]["beacon.obj"].is_object(), "{plan}");
    fs::write(&file, format!("{source}\n# second revision\n"))?;
    assert!(!apply(&plan)?.status.success());
    assert_eq!(prior, fs::read(&index)?);
    let updated = preview()?;
    let out = apply(&updated)?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(preview()?["affected"], serde_json::json!({}));
    let current: serde_json::Value = serde_json::from_slice(&fs::read(index)?)?;
    assert_eq!(
        current["assets"]["beacon.obj"]["revision"],
        updated["affected"]["beacon.obj"]
    );
    Ok(())
}
