use composition_host_aot::{CompositionHost, CompositionKeyboardForm};
use consumer_aot::{EmbeddedSizingConsumer, StoredSettingsConsumer};
use xrack_interpreter::{HostValue, load_mlir};
use xrack_layout::measure_embedded_content;
use xrack_runtime::Component;
use xrack_testing::{FixedText, Size, UiDriver};

#[test]
fn native_binding_card_shares_the_same_count_and_favorite_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use binding_card_aot::BindingCard;
    let source = include_str!("android/compose/src/main/xr/main.xr");
    let compiled = xrack_compiler::compile(source, "main.xr")?;
    let program = load_mlir(&compiled.mlir)?;
    let size = Size::new(340.0, 200.0);
    let mut aot = UiDriver::headless(BindingCard::new(), size);
    let mut dynamic = UiDriver::headless(program.create("BindingCard")?, size);
    aot.update(|page| page.set_count(1));
    dynamic.component().set("count", 1.into())?;
    for (id, expected) in [
        ("increment", "XRack 2 · Regular"),
        ("star", "XRack 2 · Starred"),
    ] {
        aot.click(id);
        dynamic.click(id);
        assert_eq!(aot.node("status").text("text"), Some(expected));
        assert_eq!(dynamic.node("status").text("text"), Some(expected));
    }
    assert_eq!(aot.component().get_doubled(), 4);
    assert_eq!(dynamic.component().get("doubled")?, HostValue::Int(4));
    assert!(dynamic.component().set("doubled", 15.into()).is_err());
    assert!(aot.component().global_Favorites().get_starred());
    assert_eq!(
        dynamic.component().global("Favorites")?.get("starred")?,
        HostValue::Bool(true)
    );
    assert!(!BindingCard::new().global_Favorites().get_starred());
    let fresh = program.create("BindingCard")?;
    assert_eq!(
        fresh.global("Favorites")?.get("starred")?,
        HostValue::Bool(false)
    );
    Ok(())
}

#[test]
fn preferences_save_and_clear_are_delivered_in_source_order()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    let actions = Rc::new(RefCell::new(Vec::new()));
    let save = actions.clone();
    let clear = actions.clone();
    let mut generated = StoredSettingsConsumer::new();
    generated.on_save_preferences(move || save.borrow_mut().push("save-preferences"));
    generated.on_clear_preferences(move || clear.borrow_mut().push("clear-preferences"));
    let compiled = xrack_compiler::compile(
        include_str!("../../examples/mobile-shared/consumer.xr"),
        "consumer.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    let interpreted = program.create("StoredSettingsConsumer")?;
    let expected = ["save-preferences", "clear-preferences"];
    for name in expected {
        let actions = actions.clone();
        interpreted.on(
            name,
            Rc::new(move |_| {
                actions.borrow_mut().push(name);
                Ok(None)
            }),
        )?;
    }
    let viewport = Size::new(390.0, 600.0);
    UiDriver::headless(generated, viewport).click("save-then-forget");
    assert_eq!(actions.take(), expected);
    UiDriver::headless(interpreted, viewport).click("save-then-forget");
    assert_eq!(actions.take(), expected);
    Ok(())
}

#[test]
fn auto_save_keeps_both_versions_until_the_user_chooses() -> Result<(), Box<dyn std::error::Error>>
{
    use std::{cell::Cell, rc::Rc};
    fn check<C: Component>(page: C, writes: &Cell<usize>, conflict: impl Fn(&mut C, bool)) {
        let mut ui = UiDriver::headless(page, Size::new(390.0, 700.0));
        ui.click("autosave");
        ui.click("edit");
        assert_eq!(writes.get(), 1);
        ui.update(|page| conflict(page, true));
        assert_eq!(ui.node("count").text("text"), Some("Preferences count: 11"));
        assert_eq!(ui.node("saved").text("text"), Some("On device: 8 / light"));
        assert!(ui.try_click("edit").is_err());
        assert!(ui.try_click("forget").is_err());
        assert!(ui.try_click("keep-mine").is_err());
        assert!(ui.try_click("use-device").is_err());
        ui.update(|page| conflict(page, false));
        ui.click("use-device");
        assert_eq!(writes.get(), 1);
        assert_eq!(ui.node("count").text("text"), Some("Preferences count: 8"));
        assert_eq!(
            ui.node("theme").text("text"),
            Some("Preferences theme: light")
        );
        ui.click("edit");
        assert_eq!(writes.get(), 2);
        ui.update(|page| conflict(page, false));
        ui.click("keep-mine");
        assert_eq!(writes.replace(0), 3);
        assert_eq!(ui.node("count").text("text"), Some("Preferences count: 12"));
        assert_eq!(
            ui.node("theme").text("text"),
            Some("Preferences theme: dark")
        );
    }
    let writes = Rc::new(Cell::new(0));
    let mut page = StoredSettingsConsumer::new();
    let counter = writes.clone();
    page.on_save_preferences(move || counter.set(counter.get() + 1));
    check(page, &writes, |page, busy| {
        page.set_saved_count(8);
        page.set_saved_theme("light".into());
        page.set_saved_exists(true);
        page.set_conflict(true);
        page.set_writing(busy);
    });
    let compiled = xrack_compiler::compile(
        include_str!("../../examples/mobile-shared/consumer.xr"),
        "consumer.xr",
    )?;
    let page = load_mlir(&compiled.mlir)?.create("StoredSettingsConsumer")?;
    let counter = writes.clone();
    page.on(
        "save-preferences",
        Rc::new(move |_| {
            counter.set(counter.get() + 1);
            Ok(None)
        }),
    )?;
    check(page, &writes, |page, busy| {
        page.set("saved-count", HostValue::Int(8)).unwrap();
        page.set("saved-theme", HostValue::String("light".into()))
            .unwrap();
        page.set("saved-exists", HostValue::Bool(true)).unwrap();
        page.set("conflict", HostValue::Bool(true)).unwrap();
        page.set("writing", HostValue::Bool(busy)).unwrap();
    });
    Ok(())
}

fn check_host_update<C: Component>(component: C, update: impl FnOnce(&mut C)) {
    let mut ui = UiDriver::headless(component, Size::new(340.0, 210.0));
    assert_eq!(ui.node("counter").text("text"), Some("XRack count: 0"));
    ui.click("increment");
    assert_eq!(ui.node("counter").text("text"), Some("XRack count: 1"));
    ui.update(update);
    assert_eq!(ui.node("label").text("text"), Some("Host label B"));
    assert_eq!(ui.node("counter").text("text"), Some("XRack count: 1"));
}

fn check_keyboard_form_resize(component: impl Component) {
    let mut ui = UiDriver::headless(component, Size::new(340.0, 440.0));
    ui.click("editor");
    ui.fill_focused("Mei");
    ui.resize(Size::new(340.0, 215.0));
    assert_eq!(ui.focused(), Some("editor"));
    let submit = ui.bounds("submit");
    assert_eq!(submit.y + submit.height, 199.0);
    ui.click("submit");
    assert_eq!(ui.node("result").text("text"), Some("Saved draft: Mei"));
}

#[test]
fn host_resize_keeps_the_editor_and_bottom_action_live() -> Result<(), Box<dyn std::error::Error>> {
    check_keyboard_form_resize(CompositionKeyboardForm::new());
    let compiled = xrack_compiler::compile(
        include_str!("fixtures/composition_host.xr"),
        "composition_host.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    check_keyboard_form_resize(program.create("CompositionKeyboardForm")?);
    Ok(())
}

#[test]
fn host_updates_keep_component_state_until_the_instance_is_replaced()
-> Result<(), Box<dyn std::error::Error>> {
    let viewport = Size::new(340.0, 210.0);
    check_host_update(CompositionHost::new(), |component| {
        component.set_host_label("Host label B".into());
    });
    let replacement = UiDriver::headless(CompositionHost::new(), viewport);
    assert_eq!(
        replacement.node("counter").text("text"),
        Some("XRack count: 0")
    );

    let compiled = xrack_compiler::compile(
        include_str!("fixtures/composition_host.xr"),
        "composition_host.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    check_host_update(program.create("CompositionHost")?, |component| {
        component
            .set("host-label", HostValue::String("Host label B".into()))
            .unwrap();
    });
    let replacement = UiDriver::headless(program.create("CompositionHost")?, viewport);
    assert_eq!(
        replacement.node("counter").text("text"),
        Some("XRack count: 0")
    );
    Ok(())
}

fn embedded_sizes(component: impl Component) -> [Size; 3] {
    let measure = |scene: &xrack_runtime::Node| {
        measure_embedded_content(scene, [Some(280.0), None], [false; 2], &mut FixedText)
    };
    let collapsed = measure(&component.render());
    let mut ui = UiDriver::headless(component, collapsed);
    ui.click("sizing-toggle");
    let expanded = measure(ui.scene());
    ui.resize(expanded);
    ui.click("sizing-toggle");
    let collapsed_again = measure(ui.scene());
    assert_eq!(collapsed.width, 240.0);
    assert_eq!(expanded.width, collapsed.width);
    assert!(expanded.height > collapsed.height);
    assert_eq!(collapsed_again, collapsed);
    [collapsed, expanded, collapsed_again]
}

#[test]
fn embedded_content_size_changes_match_rust_aot() -> Result<(), Box<dyn std::error::Error>> {
    let compiled = xrack_compiler::compile(
        include_str!("../../examples/mobile-shared/consumer.xr"),
        "consumer.xr",
    )?;
    let program = load_mlir(&compiled.mlir)?;
    assert_eq!(
        embedded_sizes(program.create("EmbeddedSizingConsumer")?),
        embedded_sizes(EmbeddedSizingConsumer::new())
    );
    Ok(())
}
