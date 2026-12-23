use super::*;

#[test]
fn groups_keep_exclusive_selection_and_lazy_pages() {
    use std::{cell::Cell, rc::Rc};

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut ui = NavigationDemo::new();
    let visits = Rc::new(Cell::new([0, 0]));
    let observed = visits.clone();
    ui.on_visit_page(move |index| {
        let mut counts = observed.get();
        counts[index as usize] += 1;
        observed.set(counts);
        if index == 0 {
            "After switching tabs, Count is preserved".into()
        } else {
            "Only the current page is evaluated".into()
        }
    });
    let mut input = Interaction::default();
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 632, 358, 1.0, &input).unwrap();
    assert_eq!(visits.get(), [1, 0]);
    let group = [2, 0];
    let pages = [3, 0];
    let add = [3, 0, 0, 0, 1];
    let layout = &before.layout;
    assert_eq!(scene.at_path(&group).unwrap().children.len(), 3);
    assert!(!layout.at_path(&[3, 0, 1]).unwrap().visible);
    assert!(layout.at_path(&[3, 0, 1]).unwrap().tab_header.is_some());

    input.focus_next(&scene, layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, [2, 0, 0]);
    let selection = input
        .group_key(&scene, layout, NavigationKey::Down)
        .unwrap();
    assert_eq!(selection.path, group);
    assert!(ui.control_at(&scene, &selection.path, selection.action));
    assert_eq!(ui.get_profile(), 1);
    assert_eq!(ui.get_profile_label(), "Performance");
    let selected = ui.render_shared();
    let options = &selected.at_path(&group).unwrap().children;
    assert!(!options[0].boolean("checked", false));
    assert!(options[1].boolean("checked", false));

    assert!(ui.dispatch_at(&selected, &add, "clicked"));
    let changed = ui.render_shared();
    input.focus_next(&changed, layout, false);
    assert_eq!(input.focused.as_ref().unwrap().path, [3, 0, 0]);
    let header = layout.at_path(&[3, 0, 1]).unwrap().tab_header.unwrap();
    input.pointer_move(
        &changed,
        layout,
        Point {
            x: header.x + 12.0,
            y: header.y + 10.0,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, [3, 0, 1]);
    let next = input
        .select_group_option(&changed, layout, &target)
        .unwrap();
    assert_eq!(next.path, pages);
    assert!(ui.control_at(&changed, &next.path, next.action));
    let settings = ui.render_shared();
    assert_eq!(ui.get_page(), 1);
    assert_eq!(ui.get_changes(), 1);
    assert_eq!(visits.get(), [1, 1]);
    assert!(settings.at_path(&add).is_none());
    assert!(!ui.dispatch_at(&settings, &add, "clicked"));
    let settings_frame = renderer.snapshot(&settings, 632, 358, 1.0, &input).unwrap();
    assert_ne!(settings_frame.rgba, before.rgba);
    assert!(!ui.control_at(&settings, &pages, ControlAction::Select(2)));
    let next = input
        .group_key(&settings, &settings_frame.layout, NavigationKey::Right)
        .unwrap();
    assert_eq!(next.action, ControlAction::Select(0));
    assert!(ui.control_at(&settings, &next.path, next.action));
    let overview = ui.render_shared();
    assert_eq!(
        overview.find("counter").unwrap().children[0].text("text"),
        Some("Page count:1")
    );
    assert_eq!(visits.get(), [1, 1]);

    let area = layout.at_path(&add).unwrap().bounds;
    input.pointer_move(
        &overview,
        layout,
        Point {
            x: area.x + 8.0,
            y: area.y + 8.0,
        },
    );
    input.pointer_press();
    assert_eq!(input.focused.as_ref().unwrap().path, add);
    ui.set_page(1);
    ui.set_vertical_tabs(true);
    let scene = ui.render_shared();
    let after = renderer.snapshot(&scene, 632, 358, 1.0, &input).unwrap();
    input.reconcile(&scene, &after.layout);
    assert_eq!(input.focused.as_ref().unwrap().path, [3, 0, 1]);
    let page = after.layout.at_path(&[3, 0, 1]).unwrap();
    let header = page.tab_header.unwrap();
    assert_eq!(page.bounds.x, header.x + header.width);

    let item = after.layout.at_path(&[2, 0, 0]).unwrap().bounds;
    input.pointer_move(
        &scene,
        &after.layout,
        Point {
            x: item.x + 8.0,
            y: item.y + 8.0,
        },
    );
    input.pointer_press();
    ui.set_profiles(vec!["新选项".into(), "Performance".into()]);
    let changed_model = ui.render_shared();
    let updated_layout = renderer.layout(&changed_model, xrack_layout::Size::new(632.0, 358.0));
    input.reconcile(&changed_model, &updated_layout);
    assert!(input.pointer_release_target().is_none());
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        before
            .save_png(std::path::Path::new(&path).join("navigation-demo.png"))
            .unwrap();
    }
}

#[test]
fn tab_bar_clips_overflow_and_paints_selection_after_a_bound_index_change() {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut ui = TabBarDemo::new();
    let input = Interaction::default();
    let before = renderer
        .snapshot(&ui.render(), 536, 318, 1.0, &input)
        .unwrap();
    let selected = before.pixel(38, 61);
    assert_ne!(selected, before.pixel(164, 61));
    assert_eq!(before.pixel(513, 65), before.pixel(519, 65));

    ui.set_page(5);
    let after = renderer
        .snapshot(&ui.render(), 536, 318, 1.0, &input)
        .unwrap();
    let bar = after.layout.at_path(&[1]).unwrap();
    assert!(
        bar.scroll_on(xrack_runtime::Orientation::Horizontal)
            .unwrap()
            .offset
            > 0.0
    );
    let last = bar.children[5].bounds;
    assert_eq!(last.intersect(bar.bounds), last);
    assert_eq!(after.pixel(last.x as u32 + 14, 61), selected);
    assert_eq!(after.pixel(513, 65), after.pixel(519, 65));
}

#[test]
fn swipe_view_switches_lazily_and_restores_page_component_state() {
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };
    use xrack_layout::ScrollGestureKind;

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut ui = NavigationDemo::new();
    let calls = Rc::new([Cell::new(0), Cell::new(0), Cell::new(0)]);
    let capture = calls.clone();
    ui.on_visit_swipe_page(move |index| {
        let counter = &capture[index as usize];
        counter.set(counter.get() + 1);
        format!("当前页绑定 {index}")
    });
    let mut input = Interaction::default();
    let viewport = Size::new(632.0, 568.0);
    let view = [7, 0];
    let scene = ui.render_shared();
    let before = renderer.snapshot(&scene, 632, 568, 1.0, &input).unwrap();
    assert_eq!(calls[0].get(), 1);
    assert_eq!(calls[1].get(), 0);
    assert_eq!(calls[2].get(), 0);
    assert!(scene.at_path(&[7, 0, 1]).unwrap().children.is_empty());
    let button = [7, 0, 0, 0, 1];
    let bounds = before.layout.at_path(&button).unwrap().bounds;
    input.pointer_move(
        &scene,
        &before.layout,
        Point {
            x: bounds.x + 12.0,
            y: bounds.y + 12.0,
        },
    );
    input.pointer_press();
    let target = input.pointer_release_target().unwrap();
    assert_eq!(target.path, button);
    assert!(ui.dispatch_at(&scene, &target.path, "clicked"));

    let scene = ui.render_shared();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    let bounds = layout.at_path(&view).unwrap().bounds;
    let start = Point {
        x: bounds.x + 490.0,
        y: bounds.y + 98.0,
    };
    let end = Point {
        x: start.x - 180.0,
        y: start.y,
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::MousePan));
    let swipe = input
        .end_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(65))
        .control
        .unwrap();
    assert_eq!(swipe.path, view);
    assert!(ui.control_at(&scene, &swipe.path, swipe.action));
    assert_eq!(ui.get_swipe_page(), 1);
    assert_eq!(ui.get_swipe_changes(), 1);
    let scene = ui.render_shared();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    input.reconcile(&scene, &layout);
    assert_eq!(input.focused.as_ref().unwrap().path, view);
    assert!(scene.at_path(&[7, 0, 0]).unwrap().children.is_empty());
    assert_eq!(calls[1].get(), 1);
    assert_eq!(calls[2].get(), 0);
    let frame = renderer.snapshot(&scene, 632, 568, 1.0, &input).unwrap();
    assert_ne!(before.rgba, frame.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("swipe-view.png"))
            .unwrap();
    }

    ui.set_show_middle(false);
    ui.set_vertical_swipes(true);
    let scene = ui.render_shared();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    assert_eq!(
        xrack_runtime::group_index(scene.at_path(&view).unwrap()),
        Some(0)
    );
    assert_eq!(
        scene.at_path(&[7, 0, 0, 0, 0]).unwrap().text("text"),
        Some("Page count:1")
    );
    assert!(
        input
            .swipe_key(&scene, &layout, NavigationKey::Right)
            .is_none()
    );
    let down = input
        .swipe_key(&scene, &layout, NavigationKey::Down)
        .unwrap();
    assert_eq!(down.action, ControlAction::Select(2));
    assert!(ui.control_at(&scene, &down.path, down.action));
    assert_eq!(ui.get_swipe_changes(), 2);
    assert_eq!(ui.get_swipe_page(), 2);
    assert_eq!(calls[2].get(), 0);
    let final_page = ui.render_shared();
    assert!(final_page.at_path(&[7, 0, 0]).unwrap().children.is_empty());
    assert_eq!(calls[2].get(), 1);
    let layout = renderer.layout_with_input(&final_page, viewport, &input);
    let bounds = layout.at_path(&view).unwrap().bounds;
    let start = Point {
        x: bounds.x + 390.0,
        y: bounds.y + 24.0,
    };
    let end = Point {
        x: start.x,
        y: start.y + 74.0,
    };
    assert!(input.begin_scroll_gesture(&final_page, &layout, start, now, ScrollGestureKind::Touch));
    let up = input
        .end_scroll_gesture(&final_page, &layout, end, now + Duration::from_millis(45))
        .control
        .unwrap();
    assert_eq!(up.action, ControlAction::Select(0));
    assert!(ui.control_at(&final_page, &up.path, up.action));

    ui.set_swipe_interactive(false);
    let scene = ui.render_shared();
    let layout = renderer.layout_with_input(&scene, viewport, &input);
    assert!(
        input
            .swipe_key(&scene, &layout, NavigationKey::Down)
            .is_none()
    );
    assert!(!input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::MousePan));
    ui.set_swipe_page(2);
    assert_eq!(
        xrack_runtime::group_index(ui.render().at_path(&view).unwrap()),
        Some(2)
    );
}

#[test]
fn page_indicator_and_swipe_view_share_the_current_page() {
    use std::time::{Duration, Instant};
    use xrack_layout::{PageIndicatorGeometry, ScrollGestureKind};

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();
    let mut ui = NavigationDemo::new();
    let viewport = Size::new(632.0, 598.0);
    let mut input = Interaction::default();
    let indicator = [7, 1];
    let view = [7, 0];
    let scene = ui.render_shared();
    let initial = renderer.snapshot(&scene, 632, 598, 1.0, &input).unwrap();
    let geometry = |scene: &Node, layout: &xrack_layout::LayoutNode| {
        PageIndicatorGeometry::new(
            scene.at_path(&indicator).unwrap(),
            layout.at_path(&indicator).unwrap().bounds,
        )
        .unwrap()
    };
    let markers: Vec<_> = geometry(&scene, &initial.layout).markers().collect();
    let pixel = |frame: &xrack_renderer_wgpu::Snapshot, point: Point| {
        frame.pixel(point.x as u32, point.y as u32)
    };
    assert_eq!(
        pixel(&initial, markers[0].center),
        Some([0x53, 0x6d, 0xfe, 255])
    );
    assert_eq!(
        pixel(&initial, markers[1].center),
        Some([0x75, 0x85, 0x9a, 255])
    );

    input.pointer_move(&scene, &initial.layout, markers[1].center);
    input.pointer_press();
    let clicked = input.control_part_release(&scene, &initial.layout).unwrap();
    assert_eq!(clicked.path, indicator);
    assert!(ui.control_at(&scene, &clicked.path, clicked.action));
    assert!(!ui.control_at(&scene, &clicked.path, clicked.action));
    assert_eq!(ui.get_indicator_changes(), 1);
    assert_eq!(ui.get_swipe_page(), 1);
    let scene = ui.render_shared();
    assert_eq!(
        xrack_runtime::group_index(scene.at_path(&view).unwrap()),
        Some(1)
    );
    assert!(!ui.control_at(&scene, &indicator, ControlAction::Select(3)));
    ui.set_indicator_count(1);
    assert!(!ui.control_at(&scene, &indicator, ControlAction::Select(2)));
    ui.set_indicator_count(3);

    let layout = renderer.layout_with_input(&scene, viewport, &input);
    input.reconcile(&scene, &layout);
    let bounds = layout.at_path(&view).unwrap().bounds;
    let start = Point {
        x: bounds.x + 520.0,
        y: bounds.y + 90.0,
    };
    let end = Point {
        x: start.x - 180.0,
        y: start.y,
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::MousePan));
    let swipe = input
        .end_scroll_gesture(&scene, &layout, end, now + Duration::from_millis(50))
        .control
        .unwrap();
    assert_eq!(swipe.path, view);
    assert!(ui.control_at(&scene, &swipe.path, swipe.action));
    assert_eq!(ui.get_swipe_changes(), 1);
    assert_eq!(ui.get_indicator_changes(), 1);
    let scene = ui.render_shared();
    let current = renderer.snapshot(&scene, 632, 598, 1.0, &input).unwrap();
    let marker = geometry(&scene, &current.layout)
        .markers()
        .find(|marker| marker.selected)
        .unwrap();
    assert_eq!(marker.index, 2);
    assert_eq!(
        pixel(&current, marker.center),
        Some([0x53, 0x6d, 0xfe, 255])
    );
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        current
            .save_png(std::path::Path::new(&path).join("page-indicator.png"))
            .unwrap();
    }
    let home = input
        .focused_item_key(&scene, &current.layout, NavigationKey::Home)
        .unwrap();
    assert_eq!(home.path, indicator);
    assert!(ui.control_at(&scene, &home.path, home.action));
    assert_eq!(ui.get_swipe_page(), 0);
    assert_eq!(ui.get_indicator_changes(), 2);
}

#[test]
fn swipe_page_slides_follow_the_axis_and_right_to_left_direction() {
    use std::time::{Duration, Instant};
    use xrack_layout::{ScrollGestureKind, StackTransitions};
    use xrack_runtime::{Color, LayoutDirection, Length, Node, Orientation, SwipePreviewHandle};

    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .unwrap();

    let viewport = Size::new(160.0, 124.0);
    let outgoing = [0xff, 0x00, 0x00, 0xff];
    let incoming = [0x00, 0x00, 0xff, 0xff];
    for (axis, direction, physical, start, end) in [
        (
            Orientation::Horizontal,
            LayoutDirection::LeftToRight,
            1.0,
            (31, 50),
            (128, 50),
        ),
        (
            Orientation::Horizontal,
            LayoutDirection::RightToLeft,
            -1.0,
            (128, 50),
            (31, 50),
        ),
        (
            Orientation::Vertical,
            LayoutDirection::LeftToRight,
            1.0,
            (80, 25),
            (80, 98),
        ),
    ] {
        let mut before = Node::new("Window", None);
        before
            .properties
            .insert("background", Color(0xffffffff).into());
        let mut view = Node::new("SwipeView", Some("pages"));
        view.properties.extend([
            ("layout-direction", direction.into()),
            ("orientation", axis.into()),
            ("transition-duration", 100_i64.into()),
            ("x", Length(20.0).into()),
            ("y", Length(16.0).into()),
            ("width", Length(120.0).into()),
            ("height", Length(90.0).into()),
        ]);
        for (id, color) in [("first", outgoing), ("second", incoming)] {
            let mut page = Node::new("SwipePage", Some(id));
            let mut face = Node::new("Rectangle", None);
            face.properties
                .insert("background", Color(u32::from_be_bytes(color)).into());
            face.properties.insert("width", Length(120.0).into());
            face.properties.insert("height", Length(90.0).into());
            page.children.push(face);
            view.children.push(page);
        }
        view.enable_swipe_preview(SwipePreviewHandle::default());
        before.children.push(view);
        let mut input = Interaction::default();
        let before_layout = renderer.layout_with_input(&before, viewport, &input);
        let touch = match axis {
            Orientation::Horizontal => Point {
                x: 80.0 + 40.0 * physical,
                y: 50.0,
            },
            Orientation::Vertical => Point { x: 80.0, y: 88.0 },
        };
        let dragged = match axis {
            Orientation::Horizontal => Point {
                x: touch.x - 60.0 * physical,
                y: touch.y,
            },
            Orientation::Vertical => Point {
                x: touch.x,
                y: touch.y - 45.0,
            },
        };
        let gesture = Instant::now();
        assert!(input.begin_scroll_gesture(
            &before,
            &before_layout,
            touch,
            gesture,
            ScrollGestureKind::Touch
        ));
        assert!(input.move_scroll_gesture(
            &before,
            &before_layout,
            dragged,
            gesture + Duration::from_millis(20)
        ));
        before.children[0].mount_swipe_pages(|_, _| {});
        let during = renderer.snapshot(&before, 160, 124, 1.0, &input).unwrap();
        assert_eq!(during.pixel(start.0, start.1), Some(outgoing));
        assert_eq!(during.pixel(end.0, end.1), Some(incoming));
        assert_eq!(during.pixel(19, 15), Some([255; 4]));
        assert_eq!(xrack_runtime::group_index(&before.children[0]), Some(0));
        let release = input.end_scroll_gesture(
            &before,
            &before_layout,
            dragged,
            gesture + Duration::from_millis(45),
        );
        assert!(release.control.is_some());
        let mut after = before.clone();
        after.children[0]
            .properties
            .insert("current-index", 1_i64.into());
        after.children[0].mount_swipe_pages(|_, _| {});
        let after_layout = renderer.layout_with_input(&after, viewport, &input);
        let mut transitions = StackTransitions::default();
        let now = Instant::now();
        transitions.update_with_input(
            (&before, &before_layout),
            (&after, &after_layout),
            now,
            Some(&input),
        );
        assert_eq!(
            transitions.at(&[0]).unwrap().incoming_offset(),
            physical * 0.5
        );
        let continued = renderer
            .snapshot_with_transitions(&after, 160, 124, 1.0, &input, &transitions)
            .unwrap();
        assert_eq!(
            continued.pixel(start.0, start.1),
            during.pixel(start.0, start.1)
        );
        assert_eq!(continued.pixel(end.0, end.1), during.pixel(end.0, end.1));

        transitions = StackTransitions::default();
        transitions.update((&before, &before_layout), (&after, &after_layout), now);
        assert_eq!(transitions.at(&[0]).unwrap().incoming_offset(), physical);

        let midpoint = now + Duration::from_millis(20);
        transitions.advance(midpoint);
        let frame = renderer
            .snapshot_with_transitions(&after, 160, 124, 1.0, &input, &transitions)
            .unwrap();
        assert_eq!(
            frame.pixel(start.0, start.1),
            Some(outgoing),
            "{axis:?} {direction:?}"
        );
        assert_eq!(
            frame.pixel(end.0, end.1),
            Some(incoming),
            "{axis:?} {direction:?}"
        );
        assert_eq!(frame.pixel(19, 15), Some([255; 4]));

        transitions.update((&after, &after_layout), (&before, &before_layout), midpoint);
        let interrupted = renderer
            .snapshot_with_transitions(&before, 160, 124, 1.0, &input, &transitions)
            .unwrap();
        assert_eq!(interrupted.pixel(start.0, start.1), Some(outgoing));
        assert_eq!(interrupted.pixel(end.0, end.1), Some(incoming));
        transitions.advance(midpoint + Duration::from_millis(100));
        assert!(!transitions.is_active());
    }
}
