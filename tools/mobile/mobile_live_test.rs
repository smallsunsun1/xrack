use app_ui::App;
use std::{cell::RefCell, fs, path::Path, rc::Rc, sync::mpsc, time::Duration};
use xrack_runtime::{Component, EventLoopError, EventLoopRegistration};
use xrack_testing::{Size, UiDriver};

fn stage(directory: &Path, id: u32, source: &str, initial: bool) -> String {
    let token = format!("{id:032x}");
    let root = directory.join(&token);
    fs::create_dir_all(&root).unwrap();
    let compiled = xrack_compiler::compile(source, "main.xr").unwrap();
    fs::write(root.join("ui.mlir"), compiled.mlir).unwrap();
    fs::write(
        directory.join(if initial { "current" } else { "request" }),
        &token,
    )
    .unwrap();
    token
}

#[test]
fn generated_host_keeps_draft_focus_navigation_and_rust_callbacks() {
    let tmp = tempfile::tempdir().unwrap();
    let directory = tmp.path().join("xrack-live");
    let (post, events) = mpsc::channel();
    let _registration = EventLoopRegistration::new(move |callback| {
        post.send(callback).map_err(|_| EventLoopError::NotRunning)
    })
    .unwrap();
    let source = fs::read_to_string("tools/profile/main.xr").unwrap();
    let original = stage(&directory, 1, &source, true);
    xrack_preview::initialize(tmp.path().to_path_buf()).unwrap();
    let mut app = App::try_new().unwrap();
    let owner = app.as_weak();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let receiver = saved.clone();
    app.on_persist(move |text| receiver.borrow_mut().push(text));
    let mut ui = UiDriver::headless(app, Size::new(390.0, 844.0));
    ui.click("edit");
    ui.fill_focused("Still typing");
    assert_eq!(ui.focused(), Some("name-field"));
    assert_eq!(ui.component().get_page(), "editor");
    assert_eq!(ui.component().get_draft(), "Still typing");

    let update = |ui: &mut UiDriver<App>, id, source: &str| {
        let token = stage(&directory, id, source, false);
        let callback = events.recv_timeout(Duration::from_secs(5)).unwrap();
        ui.update(|_| callback());
        for _ in 0..200 {
            if let Ok(reply) = fs::read_to_string(directory.join("response"))
                && let Some(status) = reply.strip_prefix(&format!("{token}\n"))
            {
                return status.to_owned();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("missing acknowledgement for {token}");
    };
    let incompatible = source.replace(
        "callback persist(name: string);",
        "callback persist(name: string); callback extra();",
    );
    assert!(update(&mut ui, 2, &incompatible).contains("public interface"));
    assert!(!directory.join(format!("{:032x}", 2)).exists());
    assert_eq!(
        fs::read_to_string(directory.join("current")).unwrap(),
        original
    );
    assert_eq!(ui.component().source_generation(), 0);
    assert_eq!(
        update(&mut ui, 3, &source.replace("\"Save\"", "\"Apply\"")),
        "ok"
    );
    assert_eq!(ui.component().source_generation(), 1);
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
    assert_eq!(update(&mut ui, 4, &disabled), "ok");
    assert_ne!(ui.focused(), Some("name-field"));
    assert_eq!(ui.component().get_draft(), "New draft");
    assert!(!directory.join(original).exists());
    assert!(directory.join(format!("{:032x}", 3)).exists());
    drop(ui);
    assert!(owner.upgrade().is_none());
}
