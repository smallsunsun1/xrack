//! Run the real file watcher against a private source tree. Never edit runfiles.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};
use xrack_runtime::{Component, EventLoopError, EventLoopRegistration};
use xrack_testing::{Size, UiDriver};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[test]
fn a_saved_layout_edit_keeps_the_match_and_signal_connections() -> Result {
    const CHILD: &str = "IRONWOOD_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let root = PathBuf::from(
            std::env::var_os("TEST_TMPDIR").unwrap_or_else(|| std::env::temp_dir().into()),
        )
        .join(format!("ironwood-live-{}", std::process::id()));
        fs::create_dir_all(root.join("assets"))?;
        for file in fs::read_dir("examples/ironwood/bundle/assets")? {
            let file = file?;
            if file.path().is_file() {
                fs::write(
                    root.join("assets").join(file.file_name()),
                    fs::read(file.path())?,
                )?;
            }
        }
        fs::create_dir(root.join("i18n"))?;
        for name in ["catalog.toml", "en-US.ftl", "zh-CN.ftl"] {
            fs::copy(
                PathBuf::from("examples/ironwood/bundle/i18n").join(name),
                root.join("i18n").join(name),
            )?;
        }
        let path = root.join("ironwood.xr");
        fs::write(&path, fs::read("examples/ironwood/bundle/ironwood.xr")?)?;
        let status = Command::new(std::env::current_exe()?)
            .env(CHILD, "1")
            .env("XRACK_LIVE_FILE", path)
            .env_remove("XRACK_LIVE_PROJECT")
            .arg("--nocapture")
            .status()?;
        assert!(status.success());
        return Ok(());
    }
    let path = PathBuf::from(std::env::var_os("XRACK_LIVE_FILE").ok_or("missing live entry")?);
    let (tx, rx) = mpsc::channel();
    let _events = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let (game, _session) = ironwood_game::launch(false);
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    ui.click("key-base");
    ui.dispatch_focus_key(
        &xrack_runtime::KeyEvent {
            key: "w".into(),
            ..Default::default()
        },
        true,
    );
    assert_eq!(ui.component().get_gold(), 160);
    let generation = ui.component().source_generation();
    let original = fs::read_to_string(&path)?;
    let original_x = ui.bounds("key-base").x;
    let edit = original.replace(
        "key-base := CouncilKey { x: 128px;",
        "key-base := CouncilKey { x: 125px;",
    );
    assert_ne!(original, edit);
    let start = Instant::now();
    fs::write(&path, edit)?;
    while ui.component().source_generation() == generation {
        let remaining = Duration::from_secs(15)
            .checked_sub(start.elapsed())
            .ok_or("watcher timed out")?;
        let job = rx.recv_timeout(remaining)?;
        ui.update(|_| job());
    }
    eprintln!("Ironwood saved edit applied in {:?}", start.elapsed());
    assert_eq!(ui.component().get_gold(), 160);
    assert!(!ui.component().get_figures().is_empty());
    ui.advance_frame(Duration::from_millis(50));
    assert_eq!(ui.bounds("key-base").x, original_x - 3.);
    ui.click("key-base");
    ui.dispatch_focus_key(
        &xrack_runtime::KeyEvent {
            key: "w".into(),
            ..Default::default()
        },
        true,
    );
    assert_eq!(ui.component().get_gold(), 135);
    assert_eq!(ui.component().get_last_order(), "w");
    // Change only an image. Binary resources must not be read as .xr sources.
    let icon = path.with_file_name("assets").join("chassis.svg");
    let mut svg = fs::read_to_string(&icon)?;
    svg.push('\n');
    let generation = ui.component().source_generation();
    fs::write(icon, svg)?;
    let start = Instant::now();
    while ui.component().source_generation() == generation {
        let remaining = Duration::from_secs(15)
            .checked_sub(start.elapsed())
            .ok_or("asset watcher timed out")?;
        let job = rx.recv_timeout(remaining)?;
        ui.update(|_| job());
    }
    assert_eq!(ui.component().get_gold(), 135);
    Ok(())
}
