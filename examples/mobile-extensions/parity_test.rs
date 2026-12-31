#![cfg(test)]

use orders_ui::{MotionCards, MotionDrag, MotionList, OrderWorkspace};
use std::time::{Duration, Instant};
use xrack_interpreter::{HostValue, load_mlir_file};
use xrack_runtime::{Component, PointerEvent, PointerEventKind, SceneTransition};
use xrack_testing::{EditAction, FixedText, Point, Size, UiDriver};

const VIEWPORT: Size = Size {
    width: 390.0,
    height: 720.0,
};

fn check_scroll(component: impl Component) -> Vec<usize> {
    let mut ui = UiDriver::headless(component, VIEWPORT);
    let mut positions = vec![];
    for y in [380.0, 2400.0, 50000.0, -60000.0] {
        assert!(ui.scroll("feed", Point { x: 0.0, y }));
        let feed = ui.node("feed");
        let list = feed.list_view().metrics.unwrap();
        assert_eq!(list.row_count, 10000);
        assert!(feed.children.len() < 50);
        positions.push(list.first_row);
    }
    assert!(positions[2] > 500 && positions[3] == 0);
    positions
}

fn check_cards<C: Component>(mut component: C, start: impl FnOnce(&mut C)) -> Vec<f32> {
    let before = component.render_shared();
    start(&mut component);
    let target = component.render_shared();
    let animation = SceneTransition::between(&before, &target);
    let half = animation.frame(&target, Duration::from_millis(1800));
    fn collect(item: &xrack_runtime::Node, end: &xrack_runtime::Node, positions: &mut Vec<f32>) {
        if end.common.animation("x").is_some() {
            let x = item.length("x").unwrap();
            assert!(x > 16.0 && x < end.length("x").unwrap());
            positions.push(x);
        }
        for (child, goal) in item.children.iter().zip(&end.children) {
            collect(child, goal, positions);
        }
    }
    let mut positions = vec![];
    collect(&half, &target, &mut positions);
    assert_eq!(positions.len(), 18);
    positions
}

fn check_drag(mut component: impl Component) {
    use xrack_layout::{Interaction, prepare_scene_with_input};
    let input = Interaction::default();
    let (scene, layout) = prepare_scene_with_input(
        &component,
        component.render_shared(),
        VIEWPORT,
        &mut FixedText,
        &input,
    );
    let point = |x| Point { x, y: 310.0 };
    let (mut gesture, down) = input
        .begin_pointer_sequence(
            &scene,
            &layout,
            point(50.0),
            PointerEvent::default(),
            Instant::now(),
        )
        .unwrap();
    down.apply(&mut component, &scene);
    for (kind, x) in [
        (PointerEventKind::Move, 225.0),
        (PointerEventKind::Move, 73.0),
        (PointerEventKind::Up, 73.0),
    ] {
        gesture
            .sample(&input, &scene, &layout, point(x), kind, Default::default())
            .unwrap()
            .apply(&mut component, &scene);
        let current = component.render_shared();
        let marker = current
            .children
            .iter()
            .find(|n| n.element_id() == Some("marker"))
            .unwrap();
        assert_eq!(marker.length("x"), Some(x));
    }
}

#[test]
fn motion_scenes_keep_visible_rows_interpolation_and_gesture_state() {
    let module = load_mlir_file("examples/mobile-extensions/assets/orders.mlir").unwrap();
    assert_eq!(
        check_scroll(MotionList::new()),
        check_scroll(module.create("MotionList").unwrap())
    );
    assert_eq!(
        check_cards(MotionCards::new(), |ui| ui.invoke_start()),
        check_cards(module.create("MotionCards").unwrap(), |ui| {
            ui.invoke("start", &[]).unwrap();
        })
    );
    check_drag(MotionDrag::new());
    check_drag(module.create("MotionDrag").unwrap());
}

fn check_idle<C: Component>(page: C, open: impl Fn(&mut C)) {
    let mut driver = UiDriver::headless(page, Size::new(390.0, 640.0));
    let update = xrack_runtime::update_profile::measure(|| driver.update(open)).unwrap();
    let mut stable = false;
    driver.update(|component| {
        let initial = component.render_shared();
        let dirty = component.scene_dirty();
        let next = component.render_shared();
        stable = !dirty && std::rc::Rc::ptr_eq(&initial, &next);
    });
    eprintln!(
        "{}: layouts={}, reuses={}, evaluations={}, stable={stable}",
        std::any::type_name::<C>(),
        update.layout_runs,
        update.layout_reuses,
        update.property_evaluations
    );
    assert!(stable, "navigation left the component continuously dirty");
    assert!(
        update.layout_runs + update.layout_reuses <= 3,
        "navigation exhausted the layout pass budget"
    );
}

#[test]
fn unchanged_order_settles_aot() {
    check_idle(OrderWorkspace::new(), |view| {
        view.invoke_open_order("57".into())
    });
}

#[test]
fn unchanged_order_settles_interpreter() {
    let module = load_mlir_file("examples/mobile-extensions/assets/orders.mlir").unwrap();
    check_idle(module.create("OrderWorkspace").unwrap(), |view| {
        view.invoke("open-order", &[HostValue::String("57".into())])
            .unwrap();
    });
}

fn exercise<C: Component>(page: C, invoke: impl Fn(&mut C, &str, &str)) {
    let mut ui = UiDriver::headless(page, Size::new(390.0, 640.0));
    assert!(!ui.node("back").boolean("enabled", true));
    ui.click("editor");
    assert!(ui.edit_focused(EditAction::Insert("original")));
    assert_eq!(ui.node("preview").text("text"), Some("Draft: original"));
    ui.update(|page| invoke(page, "open-order", "57"));
    assert_eq!(ui.node("title").text("text"), Some("Order 57"));
    assert_eq!(ui.node("preview").text("text"), Some("Draft: "));
    ui.click("editor");
    assert!(ui.edit_focused(EditAction::Insert("second")));
    assert_eq!(ui.node("preview").text("text"), Some("Draft: second"));
    ui.click("next");
    assert_eq!(ui.node("title").text("text"), Some("Order 81"));
    ui.resize(Size::new(740.0, 440.0));
    ui.resize(Size::new(390.0, 640.0));
    ui.click("back");
    assert_eq!(ui.node("preview").text("text"), Some("Draft: second"));
    ui.click("back");
    assert_eq!(ui.node("preview").text("text"), Some("Draft: original"));
    assert_eq!(ui.node("editor").text("text"), Some("original"));
    ui.update(|page| invoke(page, "open-order", ""));
    assert!(!ui.node("back").boolean("enabled", true));
    ui.click("toggle");
    assert!(!ui.node("portal").boolean("visible", true));
    ui.click("toggle");
    assert!(ui.node("portal").boolean("visible", false));
}

#[test]
fn repeated_visits_keep_separate_drafts() -> Result<(), Box<dyn std::error::Error>> {
    exercise(OrderWorkspace::new(), |ui, name, input| match name {
        "open-order" => ui.invoke_open_order(input.into()),
        "edit-note" => ui.invoke_edit_note(input.into()),
        _ => unreachable!(),
    });
    let module = load_mlir_file("examples/mobile-extensions/assets/orders.mlir")?;
    exercise(module.create("OrderWorkspace")?, |ui, name, input| {
        ui.invoke(name, &[HostValue::String(input.into())]).unwrap();
    });
    Ok(())
}
