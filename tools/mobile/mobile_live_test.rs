use app_ui::App;
use std::{cell::RefCell, fs, path::Path, rc::Rc, sync::mpsc, time::Duration};
use xrack_runtime::{Color, ColorScheme, ComponentExt, EventLoopError, EventLoopRegistration};
use xrack_testing::{Size, UiDriver};

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

fn stage(directory: &Path, id: u32, source: &str, initial: bool) -> TestResult<String> {
    let token = format!("{id:032x}");
    let root = directory.join(&token);
    // Use the same module, schema and resource paths as an unpacked device bundle.
    let staging = tempfile::tempdir()?;
    let entry = staging.path().join("main.xr");
    fs::write(&entry, source)?;
    xrack_compiler::pack_runtime_bundle(&entry, None, &root, None, None)?;
    fs::write(
        directory.join(if initial { "current" } else { "request" }),
        &token,
    )?;
    Ok(token)
}

// The process has one native UI event loop. Each test has its own cache.
static LIVE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn update_session<'a>(
    directory: &'a Path,
    events: &'a mpsc::Receiver<Box<dyn FnOnce() + Send>>,
) -> impl Fn(&mut UiDriver<App>, u32, &str) -> TestResult<String> + 'a {
    move |ui: &mut UiDriver<App>, id, source: &str| {
        let token = stage(directory, id, source, false)?;
        let callback = events.recv_timeout(Duration::from_secs(5))?;
        ui.update(|_| callback());
        for _ in 0..200 {
            if let Ok(reply) = fs::read_to_string(directory.join("response"))
                && let Some(status) = reply.strip_prefix(&format!("{token}\n"))
            {
                return Ok(status.to_owned());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("missing acknowledgement for {token}");
    }
}

#[test]
fn generated_host_keeps_draft_focus_navigation_and_rust_callbacks() -> TestResult<()> {
    let _guard = LIVE_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let directory = tmp.path().join("xrack-live");
    let (post, events) = mpsc::channel();
    let _registration = EventLoopRegistration::new(move |callback| {
        post.send(callback).map_err(|_| EventLoopError::NotRunning)
    })
    .unwrap();
    let source = fs::read_to_string("tools/profile/main.xr").unwrap();
    let original = stage(&directory, 1, &source, true)?;
    xrack_preview::initialize(tmp.path().to_path_buf()).unwrap();
    let mut app = App::try_new().unwrap();
    let owner = app.as_weak();
    let mut theme = app.global_ProfileTheme();
    theme.set_scheme(ColorScheme::Dark);
    let weak_theme = theme.as_weak();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let receiver = saved.clone();
    app.on_persist(move |text| receiver.borrow_mut().push(text));
    let mut ui = UiDriver::headless(app, Size::new(390.0, 844.0));
    assert_eq!(ui.node("summary").color("color"), Some(Color(0xecf4ffff)));
    ui.click("edit");
    ui.fill_focused("Still typing");
    assert_eq!(ui.focused(), Some("name-field"));
    assert_eq!(ui.component().get_page(), "editor");
    assert_eq!(ui.component().get_draft(), "Still typing");

    let update = update_session(&directory, &events);
    let incompatible = source.replace(
        "callback persist(name: string);",
        "callback persist(name: string); callback extra();",
    );
    assert!(update(&mut ui, 2, &incompatible)?.contains("public interface"));
    assert!(!directory.join(format!("{:032x}", 2)).exists());
    let incompatible_theme = source.replace(
        "in property <ColorScheme> scheme:",
        "out property <ColorScheme> scheme:",
    );
    let error = update(&mut ui, 20, &incompatible_theme)?;
    assert!(
        error.contains("ProfileTheme") && error.contains("property scheme"),
        "{error}"
    );
    assert_eq!(ui.component().get_draft(), "Still typing");
    assert_eq!(theme.get_scheme(), ColorScheme::Dark);
    assert_eq!(
        fs::read_to_string(directory.join("current")).unwrap(),
        original
    );
    assert_eq!(ui.component().source_generation(), 0);
    assert_eq!(
        update(
            &mut ui,
            3,
            &source
                .replace(
                    "export global ProfileTheme {",
                    r#"export global ProfileTheme { in property <string> action: "Apply";"#
                )
                .replace(r#"text: "Save";"#, "text <- ProfileTheme.action;")
                .replace("#0c182a", "#203950")
        )?,
        "ok"
    );
    assert_eq!(ui.component().source_generation(), 1);
    assert_eq!(theme.get_scheme(), ColorScheme::Dark);
    assert_eq!(
        weak_theme.upgrade().unwrap().get_canvas(),
        Color(0x203950ff)
    );
    assert_eq!(ui.scene().color("background"), Some(Color(0x203950ff)));
    assert_eq!(ui.component().get_page(), "editor");
    assert_eq!(ui.focused(), Some("name-field"));
    assert_eq!(ui.node("save").text("text"), Some("Apply"));
    assert_eq!(owner.upgrade().unwrap().get_draft(), "Still typing");
    ui.click("save");
    assert_eq!(saved.borrow().as_slice(), &["Still typing"]);
    assert_eq!(owner.upgrade().unwrap().get_page(), "profile");
    ui.click("edit");
    ui.fill_focused("New draft");
    // A reused name on an unavailable field must not steal focus.
    let disabled = source.replace(
        "name-field := LineEdit {",
        "name-field := LineEdit { enabled: false;",
    );
    assert_eq!(update(&mut ui, 4, &disabled)?, "ok");
    assert_ne!(ui.focused(), Some("name-field"));
    assert_eq!(ui.component().get_draft(), "New draft");
    assert!(!directory.join(original).exists());
    assert!(directory.join(format!("{:032x}", 3)).exists());
    drop(ui);
    assert!(owner.upgrade().is_none());
    assert_eq!(theme.get_scheme(), ColorScheme::Dark);
    drop(theme);
    assert!(weak_theme.upgrade().is_none());
    Ok(())
}

#[test]
fn generated_contract_survives_extra_exports_and_properties_across_a_cold_start() -> TestResult<()>
{
    let _guard = LIVE_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let tmp = tempfile::tempdir()?;
    let directory = tmp.path().join("xrack-live");
    let (post, events) = mpsc::channel();
    let _registration = EventLoopRegistration::new(move |callback| {
        post.send(callback).map_err(|_| EventLoopError::NotRunning)
    })?;
    xrack_preview::initialize(tmp.path().to_path_buf())?;
    let source = fs::read_to_string("tools/profile/main.xr")?;
    let extended = format!(
        "export enum Mode {{ First, Second }}\nexport component Other inherits Window {{ callback added(); }}\n{}",
        source
            .replace(
                "callback persist(name: string);",
                r#"
            in-out property <string> caption: "Apply";
            in-out property <Mode> mode: Mode::First;
            callback persist(name: string);"#
            )
            .replace(
                "name-field := LineEdit {",
                r#"name-field := LineEdit {
                edited => { root.caption = "Typed"; root.mode = Mode::Second; }"#
            )
            .replace(
                r#"text: "Save";"#,
                r#"text <- root.caption + (root.mode == Mode::Second ? "!" : "");"#
            )
    );
    let viewport = Size::new(390.0, 844.0);
    let update = update_session(&directory, &events);
    stage(&directory, 1, &source, true)?;
    let mut ui = UiDriver::headless(App::try_new()?, viewport);
    ui.click("edit");
    ui.fill_focused("draft");
    assert_eq!(update(&mut ui, 2, &extended)?, "ok");
    assert_eq!(ui.node("save").text("text"), Some("Apply"));
    assert_eq!(ui.focused(), Some("name-field"));
    assert_eq!(ui.component().get_draft(), "draft");
    drop(ui);

    // The runner persists the accepted generation. Opening that generation
    // with the original executable validates the compiled window and globals.
    let mut ui = UiDriver::headless(App::try_new()?, viewport);
    ui.click("edit");
    ui.fill_focused("second draft");
    assert_eq!(ui.node("save").text("text"), Some("Typed!"));
    assert_eq!(
        update(&mut ui, 3, &extended.replace("Apply", "Default"))?,
        "ok"
    );
    assert_eq!(ui.node("save").text("text"), Some("Typed!"));
    let reordered = extended.replace("First, Second", "Second, First");
    assert_eq!(update(&mut ui, 4, &reordered)?, "ok");
    assert_eq!(ui.node("save").text("text"), Some("Typed"));
    let bad = source.replace("in property <bool> busy:", "out property <bool> busy:");
    let error = update(&mut ui, 5, &bad)?;
    assert!(error.contains("property busy"), "{error}");
    assert_eq!(ui.component().source_generation(), 2);
    assert_eq!(ui.component().get_draft(), "second draft");
    drop(ui);
    let mut ui = UiDriver::headless(App::try_new()?, viewport);
    ui.click("edit");
    // A previously rejected request must never be retried on a new process.
    assert!(matches!(
        events.recv_timeout(Duration::from_millis(360)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    ui.fill_focused("third draft");
    assert_eq!(update(&mut ui, 6, &source)?, "ok");
    assert_eq!(ui.node("save").text("text"), Some("Save"));
    assert_eq!(ui.component().get_draft(), "third draft");
    drop(ui);
    stage(&directory, 7, &bad, true)?;
    assert!(
        App::try_new()
            .err()
            .is_some_and(|error| error.contains("property busy"))
    );
    Ok(())
}
