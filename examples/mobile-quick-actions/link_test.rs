#![cfg(test)]

mod orders;

use quick_actions_ui::AppLinksConsumer;
use xrack_interpreter::{HostValue, load_mlir};
use xrack_runtime::Component;
use xrack_testing::{Rect, Size, UiDriver};

#[test]
fn shortcuts_and_external_urls_share_the_same_order_route() {
    let url = orders::link("42", "review & 1+2 ✓").unwrap();
    assert_eq!(
        url,
        "dev.xrack.orders://orders/42?note=review%20%26%201%2B2%20%E2%9C%93"
    );
    assert_eq!(
        orders::destination(&url).map(|link| link.title).as_deref(),
        Some("Order 42: review & 1+2 ✓")
    );
    assert_eq!(
        orders::destination("dev.xrack.orders://orders/43?note=next+order")
            .map(|link| link.title)
            .as_deref(),
        Some("Order 43: next order")
    );
    for id in ["", ".", "..", "x/y", "a\\b", "\0"] {
        assert!(orders::link(id, "ok").is_err());
    }
    for invalid in [
        "dev.xrack.orders.live://orders/42",
        "dev.xrack.orders://orders/../orders/42",
        "dev.xrack.orders://orders/0",
        "dev.xrack.orders://orders/01",
        "dev.xrack.orders://orders/42/99",
        "dev.xrack.orders://orders/42?note=first&%6eote=second",
        "dev.xrack.orders://orders/42?note=%FE",
        "dev.xrack.orders://orders/42?note=%1",
        "dev.xrack.orders://orders/42?note=bad%0dvalue",
        "dev.xrack.orders://orders/42?other=1",
        "dev.xrack.orders://inbox?note=ignored",
    ] {
        assert_eq!(orders::destination(invalid), None, "{invalid}");
    }
}

fn exercise<C: Component>(component: C, apply: impl Fn(&mut C, orders::Destination)) {
    let mut ui = UiDriver::headless(component, Size::new(390.0, 820.0));
    for (url, expected, count) in [
        ("dev.xrack.orders://other/1", "No link opened", 0),
        (
            "dev.xrack.orders://orders/57?note=%E5%BE%85%E5%A4%84%E7%90%86",
            "Order 57: 待处理",
            1,
        ),
        ("dev.xrack.orders://orders/5%2F7", "Order 57: 待处理", 1),
        ("dev.xrack.orders://inbox", "All orders", 2),
        ("dev.xrack.orders://orders/43", "Order 43", 3),
    ] {
        if let Some(target) = orders::destination(url) {
            ui.update(|page| apply(page, target));
        }
        assert_eq!(ui.node("route-label").text("text"), Some(expected));
        let label = format!("Link deliveries: {count}");
        assert_eq!(ui.node("delivery-label").text("text"), Some(label.as_str()));
    }
    let order = || orders::destination("dev.xrack.orders://orders/81").unwrap();
    assert_eq!(ui.node("order-number").text("text"), Some("Order #43"));
    ui.click("note");
    ui.fill_focused("first draft");
    ui.set_window_geometry(
        Size::new(844.0, 390.0),
        [59.0, 0.0, 59.0, 21.0],
        Some(Rect::new(0.0, 180.0, 844.0, 210.0)),
    )
    .unwrap();
    assert_eq!(ui.focused(), Some("note"));
    let field = ui.layout_at(&ui.path("note")).unwrap();
    let visible = field.visible_window_bounds(field.bounds);
    assert!(visible.height >= 44.0 && visible.y + visible.height <= 180.0);
    assert_eq!(ui.node("note").text("text"), Some("first draft"));
    assert!(ui.submit_editor());
    ui.set_window_geometry(Size::new(390.0, 820.0), [0.0; 4], None)
        .unwrap();
    ui.click("related");
    assert_eq!(ui.node("order-number").text("text"), Some("Order #81"));
    assert_eq!(ui.node("note").text("text"), Some(""));
    ui.click("note");
    ui.fill_focused("second draft");
    let stack = ui.node("navigation").stack_view().snapshot.clone().unwrap();
    assert_eq!(stack.routes(), ["inbox", "order", "order"]);
    assert_eq!(stack.arguments(), ["", "43", "81"]);
    let back = ui.node("navigation").swipe_preview_handle().unwrap();
    ui.update(|_| back.request_back(stack.revision()));
    let (_, previous) = ui
        .node("navigation")
        .stack_view()
        .swipe_preview
        .as_ref()
        .unwrap()
        .page
        .as_ref()
        .unwrap();
    assert_eq!(
        previous.find("order-number").unwrap().text("text"),
        Some("Order #43")
    );
    assert_eq!(
        previous.find("note").unwrap().text("text"),
        Some("first draft")
    );
    assert_eq!(ui.node("order-number").text("text"), Some("Order #81"));
    assert_eq!(ui.node("note").text("text"), Some("second draft"));
    ui.update(|_| back.clear());
    assert_eq!(ui.node("note").text("text"), Some("second draft"));
    assert!(ui.system_back());
    assert_eq!(ui.node("note").text("text"), Some("first draft"));
    ui.click("related");
    assert_eq!(ui.node("note").text("text"), Some(""));
    ui.click("related");
    assert_eq!(ui.node("note").text("text"), Some("first draft"));
    ui.click("lock-order");
    ui.update(|page| apply(page, order()));
    assert_eq!(
        ui.node("guard-message").text("text"),
        Some("Unlock to leave this order")
    );
    assert_eq!(
        ui.node("delivery-label").text("text"),
        Some("Link deliveries: 3")
    );
    assert_eq!(ui.node("order-number").text("text"), Some("Order #43"));
    ui.click("lock-order");
    ui.update(|page| apply(page, order()));
    assert_eq!(ui.node("order-number").text("text"), Some("Order #81"));
    ui.click("shipment-button");
    assert_eq!(
        ui.node("shipment-number").text("text"),
        Some("Shipment S-81")
    );
    assert_eq!(ui.node("parent-number").text("text"), Some("For order #81"));
    ui.click("previous");
    assert_eq!(ui.node("order-number").text("text"), Some("Order #81"));
    ui.click("shipment-button");
    ui.update(|page| {
        apply(
            page,
            orders::destination("dev.xrack.orders://orders/99").unwrap(),
        )
    });
    assert_eq!(ui.node("order-number").text("text"), Some("Order #99"));
    ui.click("orders-button");
    assert_eq!(ui.node("route-label").text("text"), Some("All orders"));
    ui.click("sample");
    assert_eq!(ui.node("order-number").text("text"), Some("Order #42"));
    assert_eq!(ui.node("route-label").text("text"), Some("Order 42"));
    assert_eq!(
        ui.node("delivery-label").text("text"),
        Some("Link deliveries: 5")
    );
    ui.click("orders-button");
    assert_eq!(ui.node("route-label").text("text"), Some("All orders"));
}

#[test]
fn links_produce_the_same_labels_in_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let mut generated = AppLinksConsumer::new();
    generated.set_show_orders(true);
    generated.set_show_shortcuts(true);
    generated.set_show_link_actions(false);
    exercise(generated, |page, target| {
        page.invoke_visit(target.order, target.title);
    });
    let source = include_str!("app_links.xr");
    let compiled = xrack_compiler::compile(source, "app_links.xr")?;
    let page = load_mlir(&compiled.mlir)?.create("AppLinksConsumer")?;
    page.set("show-orders", HostValue::Bool(true))?;
    page.set("show-shortcuts", HostValue::Bool(true))?;
    page.set("show-link-actions", HostValue::Bool(false))?;
    exercise(page, |page, target| {
        page.invoke(
            "visit",
            &[
                HostValue::String(target.order),
                HostValue::String(target.title),
            ],
        )
        .unwrap();
    });
    Ok(())
}
