mod orders;
mod session;

use quick_actions_ui::AppLinksConsumer;
use xrack_runtime::StackNavigation;
use xrack_testing::{Size, UiDriver};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[cfg(feature = "xrack-mobile-live")]
fn live_page() -> Result<(AppLinksConsumer, xrack_interpreter::ReloadableInstance)> {
    use xrack_interpreter::{LiveComponent, LiveUi, ReloadableInstance};
    let instance = program()?.create("AppLinksConsumer")?;
    let live = ReloadableInstance::new(instance);
    Ok((
        AppLinksConsumer::from_live(LiveComponent::with_session(live.clone(), ())),
        live,
    ))
}

#[cfg(feature = "xrack-mobile-live")]
fn program() -> Result<xrack_interpreter::Program> {
    let source = include_str!("../../bindings/mobile/consumer/app_links.xr");
    let compiled = xrack_compiler::compile(source, "app_links.xr")?;
    Ok(xrack_interpreter::load_mlir(&compiled.mlir)?)
}

fn new_page() -> Result<AppLinksConsumer> {
    #[cfg(feature = "xrack-mobile-live")]
    let page = live_page()?.0;
    #[cfg(not(feature = "xrack-mobile-live"))]
    let page = AppLinksConsumer::new();
    Ok(page)
}

fn show(mut page: AppLinksConsumer) -> UiDriver<AppLinksConsumer> {
    page.set_show_orders(true);
    page.set_show_link_actions(false);
    UiDriver::headless(page, Size::new(390.0, 820.0))
}

fn edit_two_orders(page: AppLinksConsumer) -> Result<UiDriver<AppLinksConsumer>> {
    let mut ui = show(page);
    let link =
        orders::destination(&orders::link("81", "test + review")?).ok_or("Invalid test link")?;
    ui.update(|page| {
        page.invoke_visit(link.order, link.title);
    });
    for (number, text) in [("81", "未完成🚀"), ("57", "second draft")] {
        if number == "57" {
            ui.click("related");
        }
        ui.click("note");
        ui.fill_focused(text);
        assert!(ui.submit_editor());
        let drafts = ui.component().get_drafts();
        assert!(
            drafts
                .iter()
                .any(|row| row.number == number && row.text == text),
            "{drafts:?}"
        );
    }
    Ok(ui)
}

fn check_two_orders(ui: &mut UiDriver<AppLinksConsumer>) {
    assert_eq!(ui.component().get_deliveries(), 1);
    assert_eq!(ui.node("note").text("text"), Some("second draft"));
    assert!(ui.system_back());
    assert_eq!(ui.node("note").text("text"), Some("未完成🚀"));
    assert_eq!(
        ui.node("route-label").text("text"),
        Some("Order 81: test + review")
    );
    assert_eq!(ui.component().get_drafts().len(), 1);
    ui.click("related");
    assert_eq!(ui.node("note").text("text"), Some(""));
    ui.click("orders-button");
    assert!(ui.component().get_drafts().is_empty());
    assert!(
        ui.component()
            .stack_snapshot("navigation")
            .is_some_and(|stack| stack.current() == Some("inbox") && !stack.can_go_back())
    );
}

#[test]
fn a_new_instance_recovers_both_notes_under_a_shipment() -> Result<()> {
    let mut ui = edit_two_orders(new_page()?)?;
    ui.click("shipment-button");
    let saved = session::save(ui.component())?;
    drop(ui);
    let mut next = new_page()?;
    session::restore(&mut next, &saved)?;
    let mut ui = show(next);
    assert_eq!(
        ui.node("shipment-number").text("text"),
        Some("Shipment S-57")
    );
    assert!(ui.system_back());
    check_two_orders(&mut ui);
    Ok(())
}

#[test]
fn restoring_accepts_the_same_user_perceived_length_as_the_editor() -> Result<()> {
    let mut ui = show(new_page()?);
    ui.click("sample");
    let value = "e\u{301}".repeat(2048);
    ui.click("note");
    ui.fill_focused(&value);
    let saved = session::save(ui.component())?;
    let mut next = new_page()?;
    session::restore(&mut next, &saved)?;
    assert_eq!(show(next).node("note").text("text"), Some(value.as_str()));
    Ok(())
}

#[test]
fn invalid_snapshots_and_late_restore_leave_the_running_session_intact() -> Result<()> {
    let mut ui = edit_two_orders(new_page()?)?;
    let snapshot = session::save(ui.component())?;
    let valid: serde_json::Value = serde_json::from_slice(&snapshot)?;
    let mut next = new_page()?;
    assert!(next.stack_snapshot("missing").is_none());
    assert!(!next.navigate_stack("missing", StackNavigation::Pop));
    let original = session::save(&next)?;
    for (field, replacement) in [
        ("/version", serde_json::json!(99)),
        ("/orders/1/number", serde_json::json!("81")),
        ("/orders/1/number", serde_json::json!("000")),
        ("/orders/1/draft", serde_json::json!("a".repeat(2049))),
        ("/deliveries", serde_json::json!(-1)),
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(field).ok_or("Missing fixture field")? = replacement;
        assert!(session::restore(&mut next, &serde_json::to_vec(&bad)?).is_err());
        assert_eq!(session::save(&next)?, original);
    }
    assert!(session::restore(&mut next, &snapshot[..snapshot.len() - 1]).is_err());
    ui.click("lock-order");
    let locked = session::save(ui.component())?;
    session::restore(&mut next, &locked)?;
    next.invoke_visit("81".into(), "Order 81".into());
    assert!(session::restore(&mut next, &original).is_err());
    assert_eq!(session::save(&next)?, locked);
    let mut next = show(next);
    next.click("lock-order");
    next.update(|page| page.invoke_visit("81".into(), "Order 81".into()));
    assert_eq!(next.node("note").text("text"), Some("未完成🚀"));
    assert_eq!(next.component().get_deliveries(), 2);
    Ok(())
}

#[cfg(feature = "xrack-mobile-live")]
#[test]
fn live_replacement_keeps_typed_navigation_on_the_current_instance() -> Result<()> {
    let (page, live) = live_page()?;
    let mut ui = edit_two_orders(page)?;
    let before = session::save(ui.component())?;
    let stale = live.current();
    let revision = ui
        .component()
        .stack_snapshot("navigation")
        .ok_or("Missing navigation")?
        .revision();
    let replacement = program()?;
    ui.batch(|batch| batch.update(|_| live.reload(&replacement)))?;
    let stack = ui
        .component()
        .stack_snapshot("navigation")
        .ok_or("Missing navigation")?;
    assert_ne!(stack.revision(), revision);
    assert_eq!(session::save(ui.component())?, before);
    ui.update(|page| {
        assert!(page.navigate_stack(
            "navigation",
            StackNavigation::PushWithArgument("shipment", "S-57")
        ));
    });
    assert_eq!(stale.stack_snapshot("navigation")?.current(), Some("order"));
    assert!(ui.system_back());
    check_two_orders(&mut ui);
    Ok(())
}
