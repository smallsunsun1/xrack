//! The local binary installs typed panels before constructing the AOT window.
use studio_host::studio_ui;
use xrack_runtime::{Component, ComponentExt, LocaleContext};
use xrack_testing::{Size, UiDriver};

#[test]
fn panel_events_and_window_lifetimes_follow_the_owner() -> Result<(), Box<dyn std::error::Error>> {
    studio_ui_mounts::install()?;
    studio_ui::install_aot_values(studio_ui_values::VALUES)?;
    let mut app = studio_ui::Studio::new();
    app.set_can_connect_host(true);
    let launched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let trace = launched.clone();
    let _launch = app
        .launch_document()
        .connect(move |(verb, path)| trace.borrow_mut().push((verb.clone(), path.clone())));
    let locale = LocaleContext::default();
    app.set_locale_context(locale.clone());
    app.on_select_language(move |tag| locale.set_locale(&tag).unwrap());
    let mut driver = UiDriver::headless(app, Size::new(1200., 740.));
    driver.click("language-zh");
    assert_eq!(driver.component().get_ui_language(), "zh-CN");
    driver.click("language-en");
    assert_eq!(driver.component().get_ui_language(), "en-US");
    assert_eq!(driver.node("undo").text("text"), Some("Undo"));
    driver.click("save");
    assert_eq!(driver.component().get_command(), "save");
    driver.click("files");
    assert!(driver.component().get_hub());
    driver.click("art-hub");
    assert_eq!(*launched.borrow(), [("atelier".to_string(), String::new())]);
    assert!(driver.component().get_hub());
    driver.click("hub-close");
    assert!(!driver.component().get_hub());
    driver.update(|app| {
        app.set_profiles(vec![studio_ui::WorkspaceProfile {
            key: 42,
            label: "Review".into(),
            ..Default::default()
        }])
    });
    driver.click("layouts");
    assert!(driver.component().get_layout_menu());
    driver.click("panel-outline");
    assert!(driver.component().get_hide_outline());
    driver.click("rename-profile");
    assert_eq!(driver.component().get_layout_edit(), 42);
    assert_eq!(driver.component().get_layout_name(), "Review");
    driver.click("close-layout");
    assert!(!driver.component().get_layout_menu());
    driver.update(|app| app.set_lab_open(true));
    let windows = driver
        .component()
        .secondary_windows()
        .ok_or("Missing secondary window")?;
    assert_eq!(windows.len(), 1);
    let child = windows[0].mount().ok_or("Unregistered panel window")?;
    let _scene = child.render();
    windows[0].closed();
    assert!(!driver.component().get_lab_open());
    drop(child);
    drop(driver);
    assert!(windows[0].mount().is_none());
    Ok(())
}
