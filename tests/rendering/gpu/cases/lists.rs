use crate::*;

#[test]
fn repeated_tab_content_paints_the_revealed_selection_identically_in_both_backends() {
    use xrack_runtime::{Component, Value};

    let mut renderer = test_renderer().unwrap();
    let size = Size::new(432.0, 246.0);
    let input = Interaction::default();
    let mut aot = slots_ui::TabContentDemo::new();
    let interpreter = interpret_example("examples/slots/slots.xr")
        .create("TabContentDemo")
        .unwrap();
    for (requested, selected) in [(2, 2), (1, 0)] {
        aot.set_selected(requested);
        interpreter.set("selected", Value::Int(requested)).unwrap();
        let (scene, layout) = renderer.prepare_scene(&aot, aot.render_shared(), size, &input);
        let bar = layout.at_path(&[0]).unwrap();
        let art = layout.at_path(&[0, selected, 0, 0]).unwrap().bounds;
        assert_eq!(art.intersect(bar.bounds), art);
        assert_eq!(art.width, 100.0);
        let compiled = renderer
            .snapshot_prepared(&scene, layout, 432, 246, 1.0, &input)
            .unwrap();
        assert_eq!(
            compiled.pixel((art.x + 9.0) as u32, (art.y + art.height * 0.5) as u32),
            Some([0x20, 0x8c, 0x78, 0xff]),
        );
        let (scene, layout) =
            renderer.prepare_scene(&interpreter, interpreter.render_shared(), size, &input);
        let interpreted = renderer
            .snapshot_prepared(&scene, layout, 432, 246, 1.0, &input)
            .unwrap();
        assert_same_pixels(&interpreted, &compiled);
        assert_eq!(aot.get_selected(), requested);
        assert_eq!(interpreter.get("selected"), Ok(Value::Int(requested)));
    }
}

#[test]
fn idle_focus_does_not_repeat_the_layout_retry_budget() {
    use std::{cell::Cell, rc::Rc};
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::Component;

    struct DirtyWindow(Rc<Cell<usize>>);
    impl Component for DirtyWindow {
        fn render(&self) -> Node {
            self.0.set(self.0.get() + 1);
            let mut window = Node::new("Window", None);
            window.write_input("width", Length(160.0));
            window.write_input("height", Length(100.0));
            window
        }
        fn scene_dirty(&self) -> bool {
            true
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let mut renderer = test_renderer().unwrap();
    let calls = Rc::new(Cell::new(0));
    let mut preview = PreviewScene::new(Box::new(DirtyWindow(calls.clone())));
    preview.advance(&mut renderer);
    calls.set(0);
    preview.advance(&mut renderer);
    // Eight layout retries plus the initial scene and callback snapshots.
    assert!((1..=16).contains(&calls.get()), "{} renders", calls.get());
}

#[test]
fn expander_reflows_the_group_preserves_drafts_and_rejects_stale_child_input() {
    use controls_ui::ExpanderDemo;
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::KeyEvent;

    fn exercise(
        renderer: &mut Renderer,
        mut ui: Box<dyn Component>,
        mut programmatic: impl FnMut(bool),
    ) {
        let group = [1, 1];
        let collapsed = ui.render_shared();
        assert!(ui.control_at(&collapsed, &group, ControlAction::Expander(true)));
        let stale = ui.render_shared();
        assert!(!ui.control_at(&stale, &group, ControlAction::Expander(true)));
        assert!(stale.at_path(&[1, 1, 0, 1]).is_some());
        programmatic(false);
        assert!(!ui.dispatch_at(&stale, &[1, 1, 0, 1], "clicked"));

        let mut preview = PreviewScene::new(ui);
        preview.render_animated(renderer).unwrap();
        let after_y = |preview: &PreviewScene| {
            preview
                .inspect_frame()
                .unwrap()
                .1
                .at_path(&[1, 2])
                .unwrap()
                .bounds
                .y
        };
        let draft = |preview: &PreviewScene| {
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("after-details")
                .unwrap()
                .text("text")
                .unwrap()
                .to_owned()
        };
        let collapsed_y = after_y(&preview);
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert!(scene.find("endpoint").is_none());
        let header = layout
            .at_path(&group)
            .unwrap()
            .group_header(scene.at_path(&group).unwrap());
        preview.click(Point {
            x: header.x + 10.0,
            y: header.y + 10.0,
        });
        preview.render_animated(renderer).unwrap();
        assert!(after_y(&preview) > collapsed_y);
        let area = preview
            .inspect_frame()
            .unwrap()
            .1
            .at_path(&[1, 1, 0, 0])
            .unwrap()
            .bounds;
        preview.click(Point {
            x: area.x + 20.0,
            y: area.y + 10.0,
        });
        preview.render_animated(renderer).unwrap();
        preview.edit(EditAction::SelectAll);
        preview.paste("draft.example");
        preview.render_animated(renderer).unwrap();
        let key = |preview: &mut PreviewScene, renderer: &mut Renderer, name: &str| {
            let event = KeyEvent {
                key: name.into(),
                ..Default::default()
            };
            preview.keyboard(renderer, &event, true);
            preview.keyboard(renderer, &event, false);
            preview.render_animated(renderer).unwrap();
        };
        key(&mut preview, renderer, "F8");
        let (scene, _, focus) = preview.inspect_frame().unwrap();
        assert_eq!(focus, Some(group.as_slice()));
        assert!(scene.find("endpoint").is_none());
        assert_eq!(after_y(&preview), collapsed_y);
        assert_eq!(draft(&preview), "Draft · draft.example");
        key(&mut preview, renderer, "Enter");
        assert_eq!(
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("endpoint")
                .unwrap()
                .text("text"),
            Some("draft.example")
        );
        key(&mut preview, renderer, " ");
        assert!(
            preview
                .inspect_frame()
                .unwrap()
                .0
                .find("endpoint")
                .is_none()
        );
    }

    let mut renderer = test_renderer().unwrap();
    let aot = ExpanderDemo::new();
    let mut handle = aot.as_weak().upgrade().unwrap();
    exercise(&mut renderer, Box::new(aot), |value| {
        handle.set_details_open(value)
    });
    assert_eq!(handle.get_expansion_changes(), 4);
    assert_eq!(handle.get_saves(), 0);
    let interpreter = interpret_example("examples/controls/controls.xr")
        .create("ExpanderDemo")
        .unwrap();
    let handle = interpreter.clone();
    exercise(&mut renderer, Box::new(interpreter), |value| {
        handle.set("details-open", value.into()).unwrap()
    });
    assert_eq!(
        handle.get("expansion-changes").unwrap(),
        xrack_runtime::Value::Int(4)
    );
    assert_eq!(handle.get("saves").unwrap(), xrack_runtime::Value::Int(0));
}

#[test]
fn calendar_browser_virtualizes_months_and_keeps_each_grid_fixed() {
    use controls_ui::CalendarBrowserDemo;
    use xrack_layout::{CalendarGeometry, LayoutNode};
    use xrack_renderer_wgpu::preview::PreviewScene;
    use xrack_runtime::{Date, Node};

    fn visible_months(node: &Node, layout: &LayoutNode) -> Vec<Date> {
        if !layout.visible {
            return Vec::new();
        }
        node.date("display-month")
            .filter(|_| node.kind == ItemKind::MonthGrid)
            .into_iter()
            .chain(node.materialized_children().flat_map(|(index, child)| {
                layout
                    .child_at(index)
                    .map_or_else(Vec::new, |item| visible_months(child, item))
            }))
            .collect()
    }

    fn grid_at<'a>(
        node: &'a Node,
        layout: &'a LayoutNode,
        month: Date,
    ) -> Option<(&'a Node, &'a LayoutNode)> {
        if node.kind == ItemKind::MonthGrid && node.date("display-month") == Some(month) {
            return Some((node, layout));
        }
        node.materialized_children()
            .find_map(|(index, child)| grid_at(child, layout.child_at(index)?, month))
    }

    fn exercise(renderer: &mut Renderer, component: Box<dyn Component>, reverse: impl FnOnce()) {
        let date = |year, month, day| Date::new(year, month, day).unwrap();
        let february = date(2024, 2, 1);
        let march = date(2024, 3, 1);
        let mut preview = PreviewScene::new(component);
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert_eq!(
            scene
                .find("months-view")
                .unwrap()
                .list_view()
                .metrics
                .unwrap()
                .row_count,
            1200
        );
        let before = visible_months(scene, layout);
        assert!(before.contains(&february) && before.contains(&march));
        assert!(before.len() <= 3, "{before:?}");
        let (grid, layout) = grid_at(scene, layout, february).unwrap();
        let geometry = CalendarGeometry::for_layout(grid, layout);
        assert!(
            !geometry
                .days()
                .find(|day| day.date == march)
                .unwrap()
                .enabled
        );
        assert!(
            !geometry
                .days()
                .find(|day| day.date == date(2024, 2, 29))
                .unwrap()
                .enabled
        );
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let (grid, layout) = grid_at(scene, layout, march).unwrap();
        let geometry = CalendarGeometry::for_layout(grid, layout);
        let friday = geometry.days().find(|day| day.date == march).unwrap();
        assert!(friday.enabled);
        preview.click(Point {
            x: friday.bounds.x + 4.0,
            y: friday.bounds.y + 4.0,
        });
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert_eq!(
            grid_at(scene, layout, february).unwrap().0.date("date"),
            Some(march)
        );
        assert_eq!(
            grid_at(scene, layout, march).unwrap().0.date("date"),
            Some(march)
        );
        let initial_row = scene.find("months-view").unwrap().int("current-index");
        let april = date(2024, 4, 1);
        let key = |preview: &mut PreviewScene, renderer: &mut Renderer, name: &str| {
            let event = xrack_runtime::KeyEvent {
                key: name.into(),
                ..Default::default()
            };
            assert!(preview.keyboard(renderer, &event, true));
            preview.keyboard(renderer, &event, false);
            preview.render_animated(renderer).unwrap();
        };
        let focused_month = |preview: &PreviewScene| {
            let (scene, _, focus) = preview.inspect_frame().unwrap();
            focus
                .and_then(|path| scene.at_path(path))
                .and_then(|node| node.date("display-month"))
        };
        key(&mut preview, renderer, "PageDown");
        assert_eq!(focused_month(&preview), Some(april));
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert_eq!(
            grid_at(scene, layout, april).unwrap().0.date("date"),
            Some(march)
        );
        assert_eq!(
            scene.find("months-view").unwrap().int("current-index"),
            initial_row
        );
        key(&mut preview, renderer, "Enter");
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert_eq!(
            grid_at(scene, layout, april).unwrap().0.date("date"),
            Some(april)
        );
        key(&mut preview, renderer, "PageUp");
        assert_eq!(focused_month(&preview), Some(march));
        key(&mut preview, renderer, "PageUp");
        assert_eq!(focused_month(&preview), Some(february));
        key(&mut preview, renderer, "PageUp");
        assert_eq!(focused_month(&preview), Some(february));
        preview.click(Point { x: 155.0, y: 62.0 });
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let (grid, item) = grid_at(scene, layout, march).unwrap();
        let geometry = CalendarGeometry::for_layout(grid, item);
        let monday = geometry
            .days()
            .find(|day| day.date == date(2024, 3, 4))
            .unwrap();
        preview.click(Point {
            x: monday.bounds.x + 4.0,
            y: monday.bounds.y + 4.0,
        });
        preview.render_animated(renderer).unwrap();
        let label = |preview: &PreviewScene| {
            preview
                .inspect_frame()
                .unwrap()
                .0
                .child_at(0)
                .unwrap()
                .text("text")
                .unwrap()
                .to_owned()
        };
        assert_eq!(label(&preview), "Choose destination · 2024-03-04");
        key(&mut preview, renderer, "PageUp");
        key(&mut preview, renderer, "End");
        assert_eq!(label(&preview), "Choose destination · 2024-03-04");
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let (grid, item) = grid_at(scene, layout, february).unwrap();
        let geometry = CalendarGeometry::for_layout(grid, item);
        let leap_day = geometry
            .days()
            .find(|day| day.date == date(2024, 2, 29))
            .unwrap();
        assert!(leap_day.highlight.in_range);
        assert!(!leap_day.enabled);
        key(&mut preview, renderer, "Enter");
        assert_eq!(label(&preview), "Range · 2024-02-28 → 2024-03-04");
        preview.click(Point { x: 280.0, y: 62.0 });
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        let after = visible_months(scene, layout);
        assert_eq!(after.first(), Some(&date(2080, 2, 1)), "{after:?}");
        assert!(after.len() <= 3);
        reverse();
        preview.render_animated(renderer).unwrap();
        let (scene, layout, _) = preview.inspect_frame().unwrap();
        assert!(visible_months(scene, layout).is_empty());
        assert!(!scene.find("jump-month").unwrap().boolean("enabled", true));
    }

    let mut renderer = test_renderer().unwrap();
    let reversed = Date::new(2020, 1, 1).unwrap();
    let aot = CalendarBrowserDemo::new();
    assert_eq!(aot.get_jump_index(), 672);
    let weak = aot.as_weak();
    exercise(&mut renderer, Box::new(aot), || {
        weak.upgrade().unwrap().set_range_end(reversed)
    });
    let interpreter = interpret_example("examples/controls/controls.xr")
        .create("CalendarBrowserDemo")
        .unwrap();
    let host = interpreter.clone();
    exercise(&mut renderer, Box::new(interpreter), || {
        host.set("range-end", reversed.into()).unwrap()
    });
}

#[test]
fn item_delegates_paint_selection_and_trailing_check_indicators() {
    let mut renderer = test_renderer().unwrap();
    let mut ui = UiDriver::new(
        ItemDelegatesDemo::new(),
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(644.0, 398.0),
    );
    let before = renderer
        .snapshot(ui.scene(), 644, 398, 1.0, ui.input())
        .unwrap();
    let path = [0, 1, 0, 1, 0, 0];
    let bounds = before.layout.at_path(&path).unwrap().bounds;
    ui.click_at_path(&path);
    let after = renderer
        .snapshot(ui.scene(), 644, 398, 1.0, ui.input())
        .unwrap();
    let y = (bounds.y + bounds.height * 0.5) as u32;
    let indicator = (bounds.x + bounds.width - 21.0) as u32;
    let background = (bounds.x + bounds.width * 0.5) as u32;
    assert_ne!(before.pixel(indicator, y), after.pixel(indicator, y));
    assert_ne!(before.pixel(background, y), after.pixel(background, y));
    assert_ne!(after.pixel(indicator, y), after.pixel(background, y));
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        after
            .save_png(std::path::Path::new(&path).join("item-delegates.png"))
            .unwrap();
    }
}

#[test]
fn standard_list_reads_only_visible_labels_and_paints_model_row_updates() {
    use std::rc::Rc;
    use xrack_runtime::Property;

    let mut renderer = test_renderer().unwrap();
    let mut ui = StandardListDemo::new();
    ui.set_records(
        (0..50_000)
            .map(|index| DirectoryItem {
                label: format!("Row {index}"),
                rank: index,
            })
            .collect(),
    );
    let input = Interaction::default();
    let viewport = Size::new(584.0, 355.0);
    let prepared = Property::default();
    let prepare = |renderer: &mut Renderer| {
        prepared.get(|| Rc::new(renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input)))
    };
    let first = prepare(&mut renderer);
    let before = renderer.snapshot(&first.0, 584, 355, 1.0, &input).unwrap();
    let records = ui.model_records();
    assert!(records.set_row(
        49_999,
        DirectoryItem {
            label: "Offscreen edit".into(),
            rank: 49_999
        }
    ));
    assert!(Rc::ptr_eq(&first, &prepare(&mut renderer)));
    assert!(records.set_row(
        0,
        DirectoryItem {
            label: "Visible edit".into(),
            rank: 0
        }
    ));
    let update = prepare(&mut renderer);
    assert!(!Rc::ptr_eq(&first, &update));
    let after = renderer.snapshot(&update.0, 584, 355, 1.0, &input).unwrap();
    let list = update.0.find("records-view").unwrap();
    assert!(list.children.len() <= 8);
    assert_eq!(
        list.children[0].children[0].text("text"),
        Some("Visible edit")
    );
    assert_ne!(before.rgba, after.rgba);
}

#[test]
fn hidden_tree_subtrees_release_their_gpu_row_slots() {
    use tree_ui::VisibilityTreeDemo;

    let mut renderer = test_renderer().unwrap();
    let mut ui = VisibilityTreeDemo::new();
    ui.invoke_initialize();
    let viewport = Size::new(540.0, 312.0);
    let input = Interaction::default();
    let model = ui.model_records();
    let (initial, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&initial, 540, 312, 1.0, &input).unwrap();
    assert_eq!(initial.at_path(&[1, 1]).unwrap().row_key, model.row_key(1));
    let mut branch = model.row(1).unwrap();
    branch.visibility.shown = false;
    model.set_row(1, branch);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let after = renderer.snapshot(&scene, 540, 312, 1.0, &input).unwrap();
    assert_eq!(
        scene
            .at_path(&[1])
            .unwrap()
            .list_view()
            .metrics
            .unwrap()
            .row_count,
        3
    );
    assert_eq!(scene.at_path(&[1, 1]).unwrap().row_key, model.row_key(3));
    let bounds = layout.at_path(&[1, 1, 0, 0]).unwrap().bounds;
    assert!(
        (bounds.y as u32..(bounds.y + bounds.height) as u32).any(|y| {
            (bounds.x as u32..(bounds.x + bounds.width) as u32)
                .any(|x| before.pixel(x, y) != after.pixel(x, y))
        })
    );
}

#[test]
fn programmatic_tree_expansion_paints_the_requested_deep_node() {
    use xrack_runtime::{ScrollRequests, TreeCommand};

    let mut renderer = test_renderer().unwrap();
    let mut ui = TreeCommandsDemo::new();
    let mut input = Interaction::default();
    let viewport = Size::new(610.0, 440.0);
    let path = [0, 2];
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let before = renderer.snapshot(&scene, 610, 440, 1.0, &input).unwrap();
    assert_eq!(scene.at_path(&path).unwrap().children.len(), 2);
    let scroll = ScrollRequests::default();
    {
        let _context = scroll.enter();
        ui.invoke_reveal(103);
    }
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    input.apply_scroll_requests(&scene, &layout, scroll.drain());
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let frame = renderer.snapshot(&scene, 610, 440, 1.0, &input).unwrap();
    assert_eq!(scene.at_path(&path).unwrap().children.len(), 7);
    assert_eq!(ui.get_current(), 103);
    let tree = frame.layout.at_path(&path).unwrap();
    let left = tree.children[0].children[0].bounds.x;
    let target = tree.children[3].children[0].bounds.x;
    assert!((target - left - 48.0).abs() < 0.1);
    assert_ne!(before.rgba, frame.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("tree-commands.png"))
            .unwrap();
    }
    assert!(ui.command_tree("directory", TreeCommand::CollapseRecursively(-1)));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let collapsed = renderer.snapshot(&scene, 610, 440, 1.0, &input).unwrap();
    assert_eq!(scene.at_path(&path).unwrap().children.len(), 2);
    assert_eq!(ui.get_current(), 1);
    assert_ne!(frame.rgba, collapsed.rgba);
}

#[test]
fn rooted_tree_views_paint_shared_rows_with_relative_indentation() {
    use xrack_runtime::TreeCommand;

    let mut renderer = test_renderer().unwrap();
    let mut ui = TreeBranchesDemo::new();
    ui.invoke_initialize();
    assert!(ui.command_tree("branch", TreeCommand::ExpandTo(103)));
    ui.set_folder(10);
    let input = Interaction::default();
    let viewport = Size::new(760.0, 430.0);
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let frame = renderer.snapshot(&scene, 760, 430, 1.0, &input).unwrap();
    let overview = [0, 2, 0, 1];
    let branch = [0, 2, 1, 1];
    let global = scene.at_path(&overview).unwrap();
    let scoped = scene.at_path(&branch).unwrap();
    assert_eq!(scoped.children.len(), 3);
    assert_eq!(scoped.children[1].row_key, global.children[3].row_key);
    let area = frame.layout.at_path(&branch).unwrap();
    let first = area.children[0].children[0].bounds.x;
    let child = area.children[1].children[0].bounds.x;
    assert!((child - first - 16.0).abs() < 0.1);
    assert_eq!(
        scoped.tree_view().snapshot.as_ref().unwrap().rows()[1].depth,
        1
    );
    ui.set_query("WINDOW".into());
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    assert_eq!(
        scene.at_path(&overview).unwrap().children.len(),
        global.children.len()
    );
    assert_eq!(scene.at_path(&branch).unwrap().children.len(), 2);
    let filtered = renderer.snapshot(&scene, 760, 430, 1.0, &input).unwrap();
    assert_ne!(filtered.rgba, frame.rgba);
    if let Ok(path) = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR") {
        frame
            .save_png(std::path::Path::new(&path).join("tree-branches.png"))
            .unwrap();
        filtered
            .save_png(std::path::Path::new(&path).join("tree-filter.png"))
            .unwrap();
    }
}

#[test]
fn swipe_delegate_paints_only_the_exposed_part_of_the_action_panel() {
    use std::time::{Duration, Instant};
    use xrack_layout::ScrollGestureKind;
    use xrack_runtime::SwipeSide;

    let mut renderer = test_renderer().unwrap();
    let mut ui = SwipeDemo::new();
    ui.set_messages(vec!["Mail preview".into()]);
    let viewport = Size::new(560.0, 370.0);
    let mut input = Interaction::default();
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let path = [0, 2, 0, 0];
    let panel = [0, 2, 0, 0, 2];
    let bounds = layout.at_path(&path).unwrap().bounds;
    let start = Point {
        x: bounds.x + 180.0,
        y: bounds.y + 18.0,
    };
    let now = Instant::now();
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    let moved = Point {
        x: start.x - 52.0,
        ..start
    };
    assert!(input.move_scroll_gesture(&scene, &layout, moved, now + Duration::from_millis(20)));
    let preview = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(preview.layout.at_path(&panel).unwrap().clip.width, 52.0);
    let y = bounds.y as u32 + 5;
    let right = (bounds.x + bounds.width) as u32;
    assert_eq!(preview.pixel(right - 60, y), Some([0x26, 0x37, 0x50, 255]));
    assert_ne!(preview.pixel(right - 20, y), preview.pixel(right - 60, y));
    let action = input
        .end_scroll_gesture(
            &scene,
            &preview.layout,
            moved,
            now + Duration::from_millis(40),
        )
        .control
        .unwrap();
    assert_eq!(
        action.action,
        ControlAction::SwipeDelegate(SwipeSide::Right)
    );
    assert!(ui.control_at(&scene, &action.path, action.action));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let settled = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(settled.pixel(right - 60, y), Some([0x35, 0x5b, 0x50, 255]));
    assert!(settled.layout.at_path(&panel).unwrap().enabled);

    assert!(ui.control_at(
        &scene,
        &path,
        ControlAction::SwipeDelegate(SwipeSide::Closed)
    ));
    ui.set_full_swipe_enabled(true);
    let (scene, layout) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let start = Point {
        x: bounds.x + bounds.width - 36.0,
        ..start
    };
    let moved = Point {
        x: start.x - bounds.width * 0.84,
        ..start
    };
    let now = now + Duration::from_millis(100);
    assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&scene, &layout, moved, now + Duration::from_millis(20)));
    let preview = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(preview.pixel(right - 200, y), Some([0x35, 0x5b, 0x50, 255]));
    assert!(!preview.layout.at_path(&panel).unwrap().enabled);
    let full = input
        .end_scroll_gesture(
            &scene,
            &preview.layout,
            moved,
            now + Duration::from_millis(40),
        )
        .control
        .unwrap();
    assert_eq!(
        full.action,
        ControlAction::FullSwipe {
            side: SwipeSide::Right,
            from: SwipeSide::Closed
        }
    );
    assert!(ui.control_at(&scene, &full.path, full.action));
    let (scene, _) = renderer.prepare_scene(&ui, ui.render_shared(), viewport, &input);
    let settled = renderer.snapshot(&scene, 560, 370, 1.0, &input).unwrap();
    assert_eq!(settled.pixel(right - 200, y), Some([0x26, 0x37, 0x50, 255]));
}

#[test]
fn record_height_changes_move_the_painted_boundary_of_a_virtual_list() {
    use table_ui::{LogRow, ProjectedRowsDemo};
    use xrack_runtime::Length;

    let mut ui = ProjectedRowsDemo::new();
    ui.set_entries(vec![
        LogRow {
            message: "Warning".into(),
            severity: "warn".into(),
            height: Length(60.0),
        },
        LogRow {
            message: "Info".into(),
            severity: "info".into(),
            height: Length(0.0),
        },
    ]);
    let model = ui.model_entries();
    let mut renderer = test_renderer().unwrap();
    let mut driver = UiDriver::new(
        ui,
        xrack_renderer_wgpu::TextSystem::system().unwrap(),
        Size::new(660.0, 310.0),
    );
    let before = renderer
        .snapshot(driver.scene(), 660, 310, 1.0, driver.input())
        .unwrap();
    driver.update(|_| {
        let mut row = model.row(0).unwrap();
        row.height = Length(20.0);
        assert!(model.set_row(0, row));
    });
    let after = renderer
        .snapshot(driver.scene(), 660, 310, 1.0, driver.input())
        .unwrap();
    assert_eq!(before.pixel(603, 84), Some([0x40, 0x59, 0x71, 0xff]));
    assert_eq!(after.pixel(603, 84), Some([0x26, 0x37, 0x50, 0xff]));
}

#[test]
fn repeated_vector_contours_match_an_unshared_outline() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{
        Brush, Color, GradientStop, Length, LoadedVectorPath, Node, VectorSegment,
    };

    let mut renderer = test_renderer()?;
    renderer.set_vector_mask_cache_enabled(false);
    let input = Interaction::default();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0xffff_ffff));
    let mut path = Node::new("Path", None);
    for (property, value) in [
        ("x", 7.25),
        ("y", 6.75),
        ("width", 48.0),
        ("height", 40.0),
        ("stroke-width", 2.0),
    ] {
        path.write_input(property, Length(value));
    }
    path.write_input("viewbox-width", 32.0_f64);
    path.write_input("viewbox-height", 32.0_f64);
    path.write_input("stroke", Color(0x1f40_98ad));
    path.write_input(
        "fill",
        Brush::Linear {
            angle_degrees: 35.0,
            stops: [
                GradientStop {
                    color: Color(0x328a_47ad),
                    offset: 0.0,
                },
                GradientStop {
                    color: Color(0xeabd_678b),
                    offset: 1.0,
                },
            ]
            .into(),
        },
    );
    path.write_input("commands", "outline".to_owned());
    scene.push_child(path);

    for closed in [true, false] {
        let mut contour = vec![
            VectorSegment::MoveTo([4.0, 3.0]),
            VectorSegment::CubicTo([14.125, 1.0], [22.0, 2.25], [26.0, 9.0]),
            VectorSegment::LineTo([17.0, 15.0]),
            VectorSegment::CubicTo([31.25, 29.0], [8.0, 29.0], [4.0, 18.0]),
        ];
        if closed {
            contour.push(VectorSegment::Close);
        }
        let repeated = contour.repeat(4);
        let mut unshared = repeated.clone();
        // A solitary point is discarded by the tessellator, but it makes
        // the encoded stream aperiodic.
        unshared.push(VectorSegment::MoveTo([30.0, 31.0]));
        for scale in [1.0, 1.25, 2.0] {
            let [width, height] = [72, 60].map(|extent| (extent as f32 * scale) as u32);
            let render = |renderer: &mut Renderer, scene: &mut Node, segments| {
                scene.children_mut()[0].set_loaded_vector_path(LoadedVectorPath::new(
                    "outline".into(),
                    [0.0, 0.0, 32.0, 32.0],
                    segments,
                ));
                renderer.snapshot(scene, width, height, scale, &input)
            };
            let expected = render(&mut renderer, &mut scene, unshared.clone())?;
            let actual = render(&mut renderer, &mut scene, repeated.clone())?;
            assert!(expected.rgba.chunks_exact(4).any(|pixel| pixel != [255; 4]));
            assert_same_pixels(&actual, &expected);
        }
    }
    Ok(())
}

#[test]
fn faded_pngs_share_mixed_display_lists_in_paint_order() {
    use xrack_runtime::{Color, Image, ImageFormat, Length, LoadedImage, Node};

    let gpu = test_device().unwrap();
    let mut renderer = Renderer::with_device(gpu.clone()).unwrap();
    let mut scene = Node::new("Window", None);
    scene.write_input("background", Color(0x241e_34ff));
    for (x, bytes) in [
        (3.0, ALPHA_TEST_RED_PNG),
        (8.0, ALPHA_TEST_BLUE_PNG),
        (16.0, ALPHA_TEST_RED_PNG),
    ] {
        let mut image = Node::new("Image", None);
        let asset = Image::Loaded(LoadedImage::new(ImageFormat::Png, bytes.to_vec(), [3, 5]));
        image.write_input("source", asset);
        image.write_input("x", Length(x));
        image.write_input("y", Length(2.0));
        image.write_input("width", Length(9.0));
        image.write_input("height", Length(15.0));
        scene.push_child(image);
    }

    let mut direct = Renderer::with_device(gpu).unwrap();
    direct.set_display_batching_enabled(false);
    direct.set_opacity_atlas_enabled(false);
    let templates = scene.take_children().unwrap();
    let input = Interaction::default();
    for (scale, shift, spacing) in [
        (2.0_f32, 0.0, 12.0),
        (1.0, 0.31, 12.0),
        (2.0, 0.27, 12.0),
        (2.0, 0.18, 8.0),
    ] {
        scene.set_children(
            (0..80)
                .map(|index| {
                    let mut panel = Node::new("Rectangle", None);
                    let dx = shift * (1 + index % 2) as f64;
                    for (name, value) in [
                        ("x", 3.0 + (index % 10) as f64 * spacing + dx),
                        ("y", 3.0 + (index / 10) as f64 * 17.0 + shift),
                        ("width", 9.0),
                        ("height", 15.0),
                    ] {
                        panel.write_input(name, Length(value));
                    }
                    let mut background = Node::new("Rectangle", None);
                    background.write_input("width", Length(9.0));
                    background.write_input("height", Length(15.0));
                    background.write_input("background", Color(0x5269_89bb));
                    let mut image = templates[index % 2].clone();
                    image.write_input("x", Length(0.0));
                    image.write_input("y", Length(0.0));
                    image.write_input("opacity", [0.35, 0.59, 0.81][index % 3]);
                    let mut label = Node::new("Label", None);
                    label.write_input("text", (index % 10).to_string());
                    label.write_input("font-size", Length(6.0));
                    label.write_input("color", Color(0x1929_5aff));
                    label.write_input("x", Length(1.0));
                    label.write_input("y", Length(7.0));
                    label.write_input("width", Length(7.0));
                    label.write_input("height", Length(7.0));
                    panel.extend_children([background, image, label]);
                    panel
                })
                .collect(),
        );
        let width = (128.0 * scale) as u32;
        let height = (140.0 * scale) as u32;
        let before = renderer.display_batch_stats();
        let actual = renderer
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        let after = renderer.display_batch_stats();
        if spacing > 9.0 {
            assert_eq!(
                after.images - before.images,
                80,
                "scale={scale}, shift={shift}"
            );
            assert!(
                after.image_batches - before.image_batches < 4,
                "scale={scale}, shift={shift}"
            );
        }
        let expected = direct
            .snapshot(&scene, width, height, scale, &input)
            .unwrap();
        assert_eq!(actual.layout, expected.layout);
        for (index, (actual, expected)) in actual.rgba.iter().zip(&expected.rgba).enumerate() {
            assert!(
                actual.abs_diff(*expected) <= 2,
                "scale={scale}, shift={shift}, spacing={spacing}, pixel ({}, {}), channel {}: {actual} vs {expected}",
                index / 4 % width as usize,
                index / 4 / width as usize,
                index % 4
            );
        }
    }
}

#[test]
fn rtl_tree_paints_the_collapsed_arrow_toward_its_children() {
    fn snapshot(renderer: &mut Renderer, ui: &impl Component) -> xrack_renderer_wgpu::Snapshot {
        let input = Interaction::default();
        let size = Size::new(380.0, 220.0);
        let (scene, layout) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
        let row = [1, 0, 0];
        let item = layout.at_path(&row).unwrap();
        let geometry =
            xrack_layout::TreeRowGeometry::for_layout(scene.at_path(&row).unwrap(), item).unwrap();
        assert_eq!(
            geometry.indicator.x + geometry.indicator.width,
            item.bounds.x + item.bounds.width - 4.0
        );
        let center = (
            (geometry.indicator.x + geometry.indicator.width * 0.5) as u32,
            (geometry.indicator.y + geometry.indicator.height * 0.5) as u32,
        );
        let frame = renderer
            .snapshot_prepared(&scene, layout, 380, 220, 1.0, &input)
            .unwrap();
        // Above the tip, the filled side of the left-facing triangle is on the right.
        let tint = Some([0xc0, 0xd1, 0xea, 255]);
        assert_eq!(frame.pixel(center.0 + 1, center.1 - 3), tint);
        assert_ne!(frame.pixel(center.0 - 2, center.1 - 3), tint);
        frame
    }

    let mut renderer = test_renderer().unwrap();
    let native = tree_ui::DirectionalTreeDemo::new();
    let interpreted = interpret_example("examples/tree/tree.xr")
        .create("DirectionalTreeDemo")
        .unwrap();
    let native = snapshot(&mut renderer, &native);
    let interpreted = snapshot(&mut renderer, &interpreted);
    assert_same_pixels(&interpreted, &native);
}

#[test]
fn sectioned_list_paints_a_pinned_heading_above_virtual_rows_in_both_backends() {
    fn snapshot(renderer: &mut Renderer, ui: &impl Component) -> xrack_renderer_wgpu::Snapshot {
        let size = Size::new(530.0, 246.0);
        let mut input = Interaction::default();
        let (scene, frame) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
        input.pointer_move(&scene, &frame, Point { x: 350.0, y: 104.0 });
        assert!(input.scroll_y(&frame, 50.0));
        input.pointer_leave();
        let (scene, frame) = renderer.prepare_scene(ui, ui.render_shared(), size, &input);
        let header = &frame.at_path(&[3]).unwrap().list_section_headers()[0];
        assert!(header.pinned);
        assert_eq!(header.bounds.y, 62.0);
        let capture = renderer
            .snapshot_prepared(&scene, frame, 530, 246, 1.0, &input)
            .unwrap();
        assert_eq!(capture.pixel(492, 68), Some([0x81, 0x53, 0x29, 255]));
        assert_eq!(capture.pixel(225, 68), Some([0x25, 0x33, 0x4b, 255]));
        assert_eq!(capture.pixel(492, 94), Some([0x29, 0x43, 0x64, 255]));
        capture
    }

    let mut renderer = test_renderer().unwrap();
    let native = list_ui::SectionedListDemo::new();
    let interpreted = interpret_example("examples/list/list.xr")
        .create("SectionedListDemo")
        .unwrap();
    let native = snapshot(&mut renderer, &native);
    let interpreted = snapshot(&mut renderer, &interpreted);
    assert_same_pixels(&interpreted, &native);
}
