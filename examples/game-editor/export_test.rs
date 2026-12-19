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
    fs::remove_file(moved.join("content.xrgame/scene.tmj"))?;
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
    assert!(project.join("arena.tmj").is_file());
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
    let mut changed = fs::read(project.join("scene.tmj"))?;
    changed.push(b' ');
    fs::write(project.join("scene.tmj"), &changed)?;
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
    assert_eq!(fs::read(updated.join("scene.tmj"))?, changed);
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
    fs::write(moved.join("content.xrgame/scene.tmj"), "bad")?;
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
    let source = fs::read_to_string(root.join("base/scene.tmj"))?;
    let edited = source.replace("\"x\": 512", "\"x\": 612");
    assert_ne!(source, edited);
    fs::write(root.join("their.tmj"), edited)?;
    let args = [
        "--ancestor",
        "base/scene.tmj",
        "--map",
        "base/scene.tmj",
        "--merge",
        "their.tmj",
        "--export",
        "next.tmj",
    ];
    let output = run(&args)?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(fs::read_to_string(root.join("next.tmj"))?.contains("\"x\": 612"));
    assert!(!run(&args)?.status.success());
    assert_eq!(fs::read_to_string(root.join("base/scene.tmj"))?, source);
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
    let scene = fs::read(project.join("scene.tmj"))?;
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
    assert_eq!(fs::read(project.join("scene.tmj"))?, scene);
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
    let file = root.join("project/scene.tmj");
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
        let map = WorldMap::from_tiled(&fs::read(root.join(folder).join("scene.tmj"))?)?;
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
    assert!(project.join("scene.tmj").is_file());
    assert!(!project.join("arena.tmj").exists());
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
    assert!(
        Command::new(
            out.join("xrack-player")
                .with_extension(std::env::consts::EXE_EXTENSION)
        )
        .args(["--check", "60"])
        .status()?
        .success()
    );
    fs::rename(project.join("scene.tmj"), project.join("renamed.tmj"))?;
    let missing = inspect(&project)?;
    assert_eq!(missing["compatible"], false);
    assert_eq!(missing["missing_scenes"][0], "scene.tmj");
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
