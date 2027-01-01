use app_ui::App;
use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::{
    Color, ColorScheme, Component, ComponentExt, SystemAppearance, SystemAppearanceContext,
};
use xrack_testing::{Size, UiDriver};

#[test]
fn profile_theme_follows_device_changes_and_resets_a_local_override()
-> Result<(), Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string("tools/profile/main.xr")?;
    let compiled = xrack_compiler::compile(&source, "main.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("App")?;
    let generated = App::new();
    let appearance = SystemAppearanceContext::default();
    generated.set_system_appearance_context(appearance.clone());
    interpreted.set_system_appearance_context(appearance.clone());
    let set_device = |color_scheme| {
        appearance.update(SystemAppearance {
            color_scheme,
            ..Default::default()
        });
    };
    let check = |canvas: Color| {
        assert_eq!(generated.render().color("background"), Some(canvas));
        assert_eq!(interpreted.render().color("background"), Some(canvas));
    };
    let mut theme = generated.global_ProfileTheme();
    let dynamic = interpreted.global("ProfileTheme")?;
    set_device(ColorScheme::Light);
    check(Color(0xeef3faff));
    set_device(ColorScheme::Dark);
    check(Color(0x0c182aff));
    theme.set_scheme(ColorScheme::Light);
    dynamic.set("scheme", HostValue::ColorScheme(ColorScheme::Light))?;
    check(Color(0xeef3faff));
    theme.set_scheme(ColorScheme::System);
    dynamic.set("scheme", HostValue::ColorScheme(ColorScheme::System))?;
    check(Color(0x0c182aff));
    Ok(())
}

fn check_conflict<C: Component>(
    page: C,
    writes: &RefCell<Vec<String>>,
    report: impl Fn(&mut C, Option<&str>, bool),
) {
    let mut ui = UiDriver::headless(page, Size::new(390.0, 844.0));
    ui.click("edit");
    ui.fill_focused("  My draft  ");
    ui.click("save");
    assert_eq!(writes.take(), ["My draft"]);
    ui.update(|page| report(page, Some("Other editor"), false));
    assert_eq!(
        ui.node("summary").text("text"),
        Some("Your draft: My draft")
    );
    assert_eq!(
        ui.node("saved").text("text"),
        Some("On device: Other editor")
    );
    ui.click("keep-mine");
    assert_eq!(writes.take(), ["My draft"]);
    ui.update(|page| report(page, Some("Updated again"), true));
    for action in ["keep-mine", "use-device"] {
        assert!(!ui.node(action).boolean("enabled", true));
    }
    ui.update(|page| report(page, Some("Updated again"), false));
    assert_eq!(
        ui.node("saved").text("text"),
        Some("On device: Updated again")
    );
    ui.click("use-device");
    assert_eq!(ui.node("summary").text("text"), Some("Updated again"));
    assert!(writes.take().is_empty());
    ui.click("edit");
    assert_eq!(ui.node("name-field").text("text"), Some("Updated again"));
    ui.fill_focused("Another draft");
    ui.click("save");
    assert_eq!(writes.take(), ["Another draft"]);
    ui.update(|page| report(page, None, false));
    assert_eq!(
        ui.node("saved").text("text"),
        Some("Profile deleted on device")
    );
    ui.click("use-device");
    assert_eq!(ui.node("summary").text("text"), Some("Your profile"));
    assert!(writes.take().is_empty());
}

#[test]
fn profile_keeps_local_edits_until_the_user_resolves_each_conflict()
-> Result<(), Box<dyn std::error::Error>> {
    let writes = Rc::new(RefCell::new(Vec::new()));
    let mut page = App::new();
    let output = writes.clone();
    page.on_persist(move |name| output.borrow_mut().push(name));
    check_conflict(page, &writes, |page, saved, busy| {
        page.set_saved_exists(saved.is_some());
        page.set_saved_name(saved.unwrap_or_default().into());
        page.set_busy(busy);
        page.set_conflict(true);
    });
    let source = std::fs::read_to_string("tools/profile/main.xr")?;
    let compiled = xrack_compiler::compile(&source, "main.xr")?;
    let page = load_mlir(&compiled.mlir)?.create("App")?;
    let output = writes.clone();
    page.on(
        "persist",
        Rc::new(move |args| {
            let [HostValue::String(name)] = args else {
                panic!("expected one name")
            };
            output.borrow_mut().push(name.clone());
            Ok(None)
        }),
    )?;
    check_conflict(page, &writes, |page, saved, busy| {
        page.set("saved-exists", HostValue::Bool(saved.is_some()))
            .unwrap();
        page.set(
            "saved-name",
            HostValue::String(saved.unwrap_or_default().into()),
        )
        .unwrap();
        page.set("busy", HostValue::Bool(busy)).unwrap();
        page.set("conflict", HostValue::Bool(true)).unwrap();
    });
    Ok(())
}
