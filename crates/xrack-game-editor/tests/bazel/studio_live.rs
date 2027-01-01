//! Exercise a real source watcher without ever editing shared runfiles.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};
use xrack_runtime::{ComponentExt, EventLoopError, EventLoopRegistration};
use xrack_testing::{Size, UiDriver};

#[test]
fn imported_control_reloads_without_losing_the_document() -> Result<(), Box<dyn std::error::Error>>
{
    const CHILD: &str = "XRACK_STUDIO_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let src = PathBuf::from("crates/xrack-game-editor/ui");
        for dir in ["studio", "i18n"] {
            fs::create_dir(root.join(dir))?;
            for entry in fs::read_dir(src.join(dir))? {
                let entry = entry?;
                if entry.path().is_file() {
                    fs::write(
                        root.join(dir).join(entry.file_name()),
                        fs::read(entry.path())?,
                    )?;
                }
            }
        }
        fs::write(root.join("studio.xr"), fs::read(src.join("studio.xr"))?)?;
        let status = Command::new(std::env::current_exe()?)
            .env(CHILD, root)
            .env("XRACK_LIVE_FILE", root.join("studio.xr"))
            .env_remove("XRACK_LIVE_PROJECT")
            .arg("--nocapture")
            .status()?;
        assert!(status.success());
        return Ok(());
    }
    let root = PathBuf::from(std::env::var_os(CHILD).ok_or("missing fixture")?);
    let (tx, rx) = mpsc::channel();
    let _registration = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let (mut app, _scope) = xrack_game_editor::open(&root.join("world.xrscene"), &[])?;
    app.invoke_action("model".into());
    app.invoke_edit_transform(1, "enable-3d".into(), "".into());
    app.invoke_edit_transform(1, "x".into(), "-3.125".into());
    assert_eq!(app.get_axes_input()[0].value, "-3.125");
    app.set_can_connect_host(true);
    let launched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let trace = launched.clone();
    let _launch = app
        .launch_document()
        .connect(move |(verb, path)| trace.borrow_mut().push((verb.clone(), path.clone())));
    let mut ui = UiDriver::headless(app, Size::new(1600., 960.));
    ui.click("files");
    assert!(ui.component().get_hub());
    ui.click("art-hub");
    assert_eq!(*launched.borrow(), [("atelier".to_string(), String::new())]);
    assert!(ui.component().get_hub());
    ui.click("hub-close");
    assert_eq!(ui.component().get_axes_input()[0].value, "-3.125");
    let width = ui.bounds("undo").width;
    let reload = |ui: &mut UiDriver<xrack_game_editor::Studio>,
                  file: &str,
                  original: &str,
                  edited: &str|
     -> Result<(), Box<dyn std::error::Error>> {
        let generation = ui.component().source_generation();
        let path = root.join("studio").join(file);
        let content = fs::read_to_string(&path)?;
        let edit = content.replacen(original, edited, 1);
        assert_ne!(edit, content, "Missing edit in {file}");
        let start = Instant::now();
        fs::write(path, edit)?;
        while ui.component().source_generation() == generation {
            let remaining = Duration::from_secs(20)
                .checked_sub(start.elapsed())
                .ok_or("watcher timeout")?;
            let job = rx.recv_timeout(remaining)?;
            ui.update(|_| job());
        }
        eprintln!("Studio {file} reloaded in {:?}", start.elapsed());
        assert_eq!(ui.component().source_generation(), generation + 1);
        assert_eq!(ui.component().get_axes_input()[0].value, "-3.125");
        Ok(())
    };
    reload(
        &mut ui,
        "controls.xr",
        "width: 36px; height: 34px;",
        "width: 33px; height: 34px;",
    )?;
    assert_eq!(ui.bounds("undo").width, width - 3.);
    let background = |ui: &UiDriver<xrack_game_editor::Studio>| {
        ui.node("view")
            .find("lens")
            .and_then(|node| node.color("scene-background"))
    };
    let initial = background(&ui).ok_or("Missing viewport background")?;
    reload(&mut ui, "viewport.xr", "#1a2532", "#1a2633")?;
    assert_eq!(background(&ui), Some(xrack_runtime::Color(0x1a2633ff)));
    assert_ne!(background(&ui), Some(initial));
    assert_eq!(ui.bounds("undo").width, width - 3.);
    ui.click("undo");
    assert_ne!(ui.component().get_axes_input()[0].value, "-3.125");
    Ok(())
}
