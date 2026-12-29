//! Exercise the installed layout independently of the source and runfiles.
use std::{fs, path::PathBuf, process::Command};

#[test]
fn single_link_requires_the_three_declared_art_packs() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(std::env::var_os("TEST_TMPDIR").ok_or("missing test directory")?);
    let install = root.join("Render Lab");
    let content = install.join("content");
    fs::create_dir_all(&content)?;
    let player = install.join(format!("xrack_render_lab{}", std::env::consts::EXE_SUFFIX));
    fs::copy(std::env::var("LAB_PLAYER")?, &player)?;
    let inventory = install.join("xrack_render_lab.xrassets");
    fs::copy(std::env::var("LAB_MANIFEST")?, &inventory)?;
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(&inventory)?)?;
    let names = [
        "animation_cues_ui.xra",
        "lantern_relay_ui.xra",
        "particle_trails_ui.xra",
    ];
    assert_eq!(manifest, serde_json::json!({"version":1,"files":names}));
    let verify = || {
        Command::new(&player)
            .arg("--verify-assets")
            .current_dir(&root)
            .env_remove("RUNFILES_DIR")
            .env_remove("TEST_SRCDIR")
            .env_remove("RUNFILES_MANIFEST_FILE")
            .env_remove("XRACK_CARGO_ASSET_DIR")
            .output()
    };
    for (env, name) in ["LAB_CUES", "LAB_RELAY", "LAB_TRAILS"]
        .into_iter()
        .zip(names)
    {
        let failure = verify()?;
        assert!(!failure.status.success());
        let diagnostic = String::from_utf8_lossy(&failure.stderr);
        assert!(diagnostic.contains(name), "missing {name}: {diagnostic}");
        fs::copy(std::env::var(env)?, content.join(name))?;
    }
    let complete = verify()?;
    assert!(
        complete.status.success(),
        "{}",
        String::from_utf8_lossy(&complete.stderr)
    );
    Ok(())
}
