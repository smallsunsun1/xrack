use super::*;
use xrack_runtime::{ControlAction, StackNavigation, StackState};

fn stack(id: &'static str, child: Node) -> Node {
    let state = StackState::default();
    let pages = ["home", "detail"];
    assert!(state.navigate(
        &pages,
        || "home".into(),
        None,
        StackNavigation::Push("detail"),
        |_| {}
    ));
    let mut view = node("StackView", id);
    view.stack_view_mut().snapshot = Some(state.snapshot(&pages, || "home".into()));
    length(&mut view, "width", 220.0);
    length(&mut view, "height", 130.0);
    let mut detail = node("StackPage", "detail");
    detail.children.push(child);
    view.children.extend([node("StackPage", "home"), detail]);
    view
}

fn frame(scene: &Node) -> LayoutNode {
    layout(scene, Size::new(640.0, 400.0), &mut Text)
}

#[test]
fn replacing_an_argument_transitions_even_when_the_page_id_is_unchanged() {
    let pages = ["home", "detail"];
    let state = StackState::default();
    let render = |action| {
        assert!(state.navigate(&pages, String::new, None, action, |_| {}));
        let mut view = node("StackView", "history");
        view.properties
            .insert("transition-duration", 200_i64.into());
        state.attach(&mut view, state.snapshot(&pages, String::new));
        view.children.extend(pages.map(|id| node("StackPage", id)));
        view
    };
    let old = render(StackNavigation::PushWithArgument("detail", "57"));
    let new = render(StackNavigation::ReplaceWithArgument("detail", "81"));
    let mut transitions = StackTransitions::default();
    transitions.update_with_input(
        (&old, &frame(&old)),
        (&new, &frame(&new)),
        std::time::Instant::now(),
        None,
    );
    assert!(transitions.at(&[]).is_some());
}

#[test]
fn system_back_lazily_prepares_the_predecessor_and_resumes_from_either_edge() {
    use std::time::{Duration, Instant};
    let pages = ["detail", "unvisited", "home"];
    for sign in [1.0, -1.0] {
        let state = StackState::default();
        let render = || {
            let mut view = node("StackView", "history");
            view.properties
                .insert("transition-duration", 200_i64.into());
            state.attach(&mut view, state.snapshot(&pages, || "home".into()));
            view.children.extend(pages.map(|id| node("StackPage", id)));
            view.mount_swipe_pages(|index, page| page.children.push(button(pages[index])));
            view
        };
        assert!(state.navigate(
            &pages,
            || "home".into(),
            None,
            StackNavigation::Push("detail"),
            |_| {}
        ));
        let mut input = Interaction::default();
        let at_rest = render();
        assert!(at_rest.stack_view().swipe_preview.is_none());
        input.set_reduce_motion(true);
        assert!(!input.follow_system_back(&at_rest, &[], 160.0 * sign));
        assert!(render().stack_view().swipe_preview.is_none());
        input.set_reduce_motion(false);
        assert!(input.follow_system_back(&at_rest, &[], 160.0 * sign));
        let dragging = render();
        let (index, previous) = dragging
            .stack_view()
            .swipe_preview
            .as_ref()
            .unwrap()
            .page
            .as_ref()
            .unwrap();
        assert_eq!(*index, 2);
        assert_eq!(previous.children.len(), 1);
        assert!(
            dragging.children[1].children.is_empty() && dragging.children[2].children.is_empty()
        );
        let before = frame(&dragging);
        assert!(
            input
                .accessibility_target(&dragging, &before, &[2, 0])
                .is_none()
        );
        assert!(input.finish_system_back(true));
        assert!(state.navigate(&pages, || "home".into(), None, StackNavigation::Pop, |_| {}));
        let popped = render();
        assert!(popped.stack_view().swipe_preview.is_none());
        let after = frame(&popped);
        let mut transitions = StackTransitions::default();
        let now = Instant::now();
        transitions.update_with_input((&dragging, &before), (&popped, &after), now, Some(&input));
        let slide = transitions.at(&[]).unwrap();
        assert_eq!(slide.incoming_offset(), -0.75 * sign);
        assert_eq!(slide.outgoing().next().unwrap().2, 0.25 * sign);
        transitions.advance(now + Duration::from_millis(150));
        assert!(!transitions.is_active());
    }
}

#[test]
fn back_return_starts_at_the_drag_offset_and_scales_with_distance() {
    use std::time::{Duration, Instant};
    let routes = ["detail", "home"];
    for (commit, sign) in [(false, 1.0), (false, -1.0), (true, 1.0), (true, -1.0)] {
        let state = StackState::default();
        assert!(state.navigate(
            &routes,
            || "home".into(),
            None,
            StackNavigation::Push("detail"),
            |_| {}
        ));
        let render = || {
            let mut view = node("StackView", "history");
            view.properties
                .insert("transition-duration", 200_i64.into());
            state.attach(&mut view, state.snapshot(&routes, || "home".into()));
            view.children.extend(routes.map(|id| node("StackPage", id)));
            view.mount_swipe_pages(|index, page| page.children.push(button(routes[index])));
            view
        };
        let mut input = Interaction::default();
        assert!(input.follow_system_back(&render(), &[], 160.0 * sign));
        let dragging = render();
        let before = frame(&dragging);
        assert!(input.finish_system_back(commit));
        let current = render();
        let after = frame(&current);
        assert!(current.stack_view().swipe_preview.is_none());
        let mut transitions = StackTransitions::default();
        let now = Instant::now();
        transitions.update_with_input((&dragging, &before), (&current, &after), now, Some(&input));
        assert!(input.sync_stack_transitions(&transitions));
        let slide = transitions.at(&[]).unwrap();
        assert_eq!(slide.incoming_offset(), 0.25 * sign);
        let (outgoing, _, offset, clip) = slide.outgoing().next().unwrap();
        assert_eq!(outgoing.element_id(), Some("home"));
        assert_eq!(offset, -0.75 * sign);
        assert_eq!(clip, if sign > 0.0 { 0.0..0.25 } else { 0.75..1.0 });
        let point = Point { x: 10.0, y: 10.0 };
        assert!(input.target_at(&current, &after, point).is_none());
        assert!(
            input
                .accessibility_target(&current, &after, &[1, 0])
                .is_none()
        );
        transitions.advance(now + Duration::from_millis(25));
        assert_eq!(
            transitions.at(&[]).unwrap().incoming_offset(),
            0.03125 * sign
        );
        transitions.advance(now + Duration::from_millis(50));
        assert!(!transitions.is_active());
        assert!(input.sync_stack_transitions(&transitions));
        assert!(input.target_at(&current, &after, point).is_some());
        transitions.update_with_input((&dragging, &before), (&current, &after), now, Some(&input));
        assert!(
            !transitions.is_active(),
            "a release can be consumed only once"
        );
    }
}

#[test]
fn back_return_discards_stale_targets_geometry_changes_and_disabled_motion() {
    let routes = ["home", "detail"];
    let build = || {
        let state = StackState::default();
        assert!(state.navigate(
            &routes,
            || "home".into(),
            None,
            StackNavigation::Push("detail"),
            |_| {}
        ));
        state
    };
    let render = |state: &StackState, duration: i64| {
        let mut view = node("StackView", "history");
        view.properties
            .insert("transition-duration", duration.into());
        state.attach(&mut view, state.snapshot(&routes, || "home".into()));
        view.children.extend(routes.map(|id| node("StackPage", id)));
        view.mount_swipe_pages(|index, page| page.children.push(button(routes[index])));
        view
    };
    let state = build();
    let mut input = Interaction::default();
    assert!(input.follow_system_back(&render(&state, 200), &[], -500.0));
    let old = render(&state, 200);
    let before = frame(&old);
    assert!(input.finish_system_back(false));
    let check = |node: &Node, item: &LayoutNode, input: &Interaction| {
        let mut transitions = StackTransitions::default();
        transitions.update_with_input(
            (&old, &before),
            (node, item),
            std::time::Instant::now(),
            Some(input),
        );
        assert!(!transitions.is_active());
    };
    let current = render(&state, 200);
    let mut resized = frame(&current);
    resized.bounds.width -= 1.0;
    check(&current, &resized, &input);
    let replaced = render(&build(), 200);
    check(&replaced, &frame(&replaced), &input);
    let now = std::time::Instant::now();
    let mut returning = StackTransitions::default();
    let layout = frame(&current);
    returning.update_with_input((&old, &before), (&current, &layout), now, Some(&input));
    assert!(returning.is_active());
    returning.update((&current, &layout), (&current, &layout), now);
    assert!(returning.is_active());
    returning.update((&current, &layout), (&replaced, &frame(&replaced)), now);
    assert!(!returning.is_active());
    let mut holding = Interaction::default();
    assert!(holding.follow_system_back(&current, &[], 80.0));
    holding.reconcile(&replaced, &frame(&replaced));
    assert!(!holding.has_system_back_offset());
    let instant = render(&state, 0);
    check(&instant, &frame(&instant), &input);
    input.set_reduce_motion(true);
    input.set_reduce_motion(false);
    check(&current, &frame(&current), &input);
    assert!(input.follow_system_back(&current, &[], 80.0));
    assert!(input.discard_system_back());
    check(&current, &frame(&current), &input);
}

#[test]
fn stack_scroll_returns_to_the_same_viewport_and_drops_replaced_or_removed_pages() {
    use xrack_runtime::{ItemMounts, Orientation};

    let pages = ["home", "detail"];
    let state = StackState::default();
    let initial = || "home".to_owned();
    let mounts = ItemMounts::default();
    let replacement = ItemMounts::default();
    let render = |owner: &ItemMounts, input: &mut Interaction| {
        let mut scene = node("Window", "root");
        let mut view = node("StackView", "nav");
        view.stack_view_mut().snapshot = Some(state.snapshot(&pages, initial));
        length(&mut view, "width", 220.0);
        length(&mut view, "height", 130.0);
        let mut home = node("StackPage", "home");
        if view.stack_view().snapshot.as_ref().unwrap().current() == Some("home") {
            let mut viewport = node("ScrollView", "reader");
            viewport.set_item_mount(owner, "reader");
            length(&mut viewport, "width", 200.0);
            length(&mut viewport, "height", 100.0);
            length(&mut viewport, "content-width", 800.0);
            length(&mut viewport, "content-height", 1200.0);
            home.children.push(viewport);
        }
        view.children.extend([home, node("StackPage", "detail")]);
        scene.children.push(view);
        let frame = layout_with_input(&scene, Size::new(640.0, 400.0), &mut Text, input);
        input.reconcile(&scene, &frame);
        frame
    };
    let mut input = Interaction::default();
    let path = [0, 0, 0];
    let frame = render(&mounts, &mut input);
    for (axis, offset) in [
        (Orientation::Vertical, 256.0),
        (Orientation::Horizontal, 90.0),
    ] {
        assert!(input.accessibility_scroll_to(&frame, &path, axis, offset));
    }
    render(&mounts, &mut input);
    let go = |action| assert!(state.navigate(&pages, initial, None, action, |_| {}));
    go(StackNavigation::Push("detail"));
    render(&mounts, &mut input);
    render(&mounts, &mut input);
    go(StackNavigation::Pop);
    let frame = render(&mounts, &mut input);
    let reader = frame.at_path(&path).unwrap();
    assert_eq!(reader.scroll.unwrap().offset, 256.0);
    assert_eq!(
        reader.scroll_on(Orientation::Horizontal).unwrap().offset,
        90.0
    );

    go(StackNavigation::Push("detail"));
    render(&mounts, &mut input);
    go(StackNavigation::Pop);
    let frame = render(&replacement, &mut input);
    assert_eq!(frame.at_path(&path).unwrap().scroll.unwrap().offset, 0.0);
    assert!(input.accessibility_scroll_to(&frame, &path, Orientation::Vertical, 100.0));
    render(&replacement, &mut input);
    go(StackNavigation::Reset("detail"));
    render(&replacement, &mut input);
    go(StackNavigation::Reset("home"));
    let frame = render(&replacement, &mut input);
    assert_eq!(frame.at_path(&path).unwrap().scroll.unwrap().offset, 0.0);
    go(StackNavigation::ReplaceWithArgument("home", "order-57"));
    let frame = render(&replacement, &mut input);
    assert!(input.accessibility_scroll_to(&frame, &path, Orientation::Vertical, 120.0));
    render(&replacement, &mut input);
    go(StackNavigation::PushWithArgument("detail", "S-57"));
    render(&replacement, &mut input);
    go(StackNavigation::Pop);
    let frame = render(&replacement, &mut input);
    assert_eq!(frame.at_path(&path).unwrap().scroll.unwrap().offset, 120.0);
    go(StackNavigation::ReplaceWithArgument("home", "order-81"));
    for _ in 0..2 {
        let frame = render(&replacement, &mut input);
        assert_eq!(frame.at_path(&path).unwrap().scroll.unwrap().offset, 0.0);
    }
}

#[test]
fn repeated_stack_entries_keep_their_own_keyed_scroll_positions() {
    use xrack_runtime::{ItemMounts, Orientation};
    let state = StackState::default();
    let pages = ["order"];
    let go = |action| assert!(state.navigate(&pages, String::new, None, action, |_| {}));
    let mounts = [ItemMounts::default(), ItemMounts::default()];
    let render = |input: &mut Interaction| {
        let stack = state.snapshot(&pages, String::new);
        let rows = state.page_entries(&stack, "order");
        let selected = stack.page_entry_index("order");
        let mut scene = node("StackView", "nav");
        state.attach(&mut scene, stack);
        let mut page = node("StackPage", "order");
        let mut items = node("StackLayout", "layers");
        length(&mut items, "width", 240.0);
        length(&mut items, "height", 180.0);
        items.properties.insert("current-index", selected.into());
        for (index, owner) in mounts.iter().enumerate().take(rows.len()) {
            let mut item = node("StackItem", "entry");
            item.set_row_key(rows.row_key(index));
            if index as i64 == selected {
                let mut viewport = node("ScrollView", "reader");
                viewport.set_item_mount(owner, "reader");
                length(&mut viewport, "width", 200.0);
                length(&mut viewport, "height", 100.0);
                length(&mut viewport, "content-height", 1200.0);
                item.children.push(viewport);
            }
            items.children.push(item);
        }
        page.children.push(items);
        scene.children.push(page);
        let layout = layout_with_input(&scene, Size::new(240.0, 180.0), &mut Text, input);
        input.reconcile(&scene, &layout);
        layout
    };
    let first = [0, 0, 0, 0];
    let second = [0, 0, 1, 0];
    let mut input = Interaction::default();
    go(StackNavigation::ResetWithArgument("order", "57"));
    let frame = render(&mut input);
    assert!(input.accessibility_scroll_to(&frame, &first, Orientation::Vertical, 120.0));
    render(&mut input);
    go(StackNavigation::PushWithArgument("order", "81"));
    let frame = render(&mut input);
    assert_eq!(frame.at_path(&second).unwrap().scroll.unwrap().offset, 0.0);
    assert!(input.accessibility_scroll_to(&frame, &second, Orientation::Vertical, 240.0));
    render(&mut input);
    go(StackNavigation::Pop);
    assert_eq!(
        render(&mut input)
            .at_path(&first)
            .unwrap()
            .scroll
            .unwrap()
            .offset,
        120.0
    );
    go(StackNavigation::PushWithArgument("order", "81"));
    assert_eq!(
        render(&mut input)
            .at_path(&second)
            .unwrap()
            .scroll
            .unwrap()
            .offset,
        0.0
    );
}

#[test]
fn outside_focus_finds_a_single_stack_and_keeps_its_revision() {
    let mut scene = node("Window", "root");
    let mut view = stack("route", button("detail-action"));
    length(&mut view, "y", 40.0);
    let revision = view.stack_view().snapshot.as_ref().unwrap().revision();
    scene.children.extend([button("toolbar"), view]);
    let frame = frame(&scene);
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
    input.focus_target(&scene, &frame, target);
    assert!(input.stack_back(&scene, &frame).is_none());
    let action = input.stack_back_in_window(&scene, &frame).unwrap();
    assert_eq!(action.path, [1]);
    assert_eq!(action.action, ControlAction::StackBack { revision });
}

#[test]
fn sibling_stacks_require_focus_instead_of_choosing_by_declaration_order() {
    let mut scene = node("Window", "root");
    let first = stack("first", button("first-action"));
    let mut second = stack("second", button("second-action"));
    length(&mut second, "x", 280.0);
    scene.children.extend([first, second]);
    let frame = frame(&scene);
    let mut input = Interaction::default();
    assert!(input.stack_back_in_window(&scene, &frame).is_none());
    assert_eq!(
        input.window_stack_back(&scene, &frame),
        WindowStackBack::Ambiguous
    );
    let target = input
        .accessibility_target(&scene, &frame, &[1, 1, 0])
        .unwrap();
    input.focus_target(&scene, &frame, target);
    assert_eq!(
        input.stack_back_in_window(&scene, &frame).unwrap().path,
        [1]
    );
}

#[test]
fn nested_stacks_choose_the_inner_active_page() {
    let inner = stack("inner", button("inner-action"));
    let outer = stack("outer", inner);
    let mut scene = node("Window", "root");
    scene.children.push(outer);
    let frame = frame(&scene);
    let input = Interaction::default();
    assert_eq!(
        input.stack_back_in_window(&scene, &frame).unwrap().path,
        [0, 1, 0]
    );
}

#[test]
fn hidden_disabled_and_offscreen_stacks_do_not_capture_window_back() {
    let mut hidden = stack("hidden", button("hidden-action"));
    boolean(&mut hidden, "visible", false);
    let mut disabled = stack("disabled", button("disabled-action"));
    boolean(&mut disabled, "enabled", false);
    let mut offscreen = stack("offscreen", button("offscreen-action"));
    length(&mut offscreen, "x", 900.0);
    for excluded in [hidden, disabled, offscreen] {
        let mut scene = node("Window", "root");
        scene.children.push(excluded);
        let frame = frame(&scene);
        assert!(
            Interaction::default()
                .stack_back_in_window(&scene, &frame)
                .is_none()
        );
    }
}

#[test]
fn a_stack_inside_an_inactive_page_does_not_hide_the_outer_stack() {
    let inner = stack("inner", button("inactive-action"));
    let mut outer = stack("outer", button("active-action"));
    outer.children[0].children.push(inner);
    let mut scene = node("Window", "root");
    scene.children.push(outer);
    let frame = frame(&scene);
    assert_eq!(
        Interaction::default()
            .stack_back_in_window(&scene, &frame)
            .unwrap()
            .path,
        [0]
    );
}

#[test]
fn an_open_dialog_prevents_back_from_reaching_background_stacks() {
    let mut scene = node("Window", "root");
    scene
        .children
        .push(stack("background", button("background-action")));
    let mut dialog = node("Dialog", "dialog");
    boolean(&mut dialog, "open", true);
    length(&mut dialog, "width", 300.0);
    length(&mut dialog, "height", 200.0);
    dialog.children.push(button("dialog-action"));
    scene.children.push(dialog);
    let frame = frame(&scene);
    let mut input = Interaction::default();
    input.reconcile(&scene, &frame);
    assert!(input.stack_back_in_window(&scene, &frame).is_none());
}
