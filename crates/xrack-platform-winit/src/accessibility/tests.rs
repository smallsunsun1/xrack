use super::*;
use xrack_layout::{ChoiceKey, Size, TextMeasurer, layout};
use xrack_runtime::{Length, ListMetrics, VecModel};

struct Text;
impl TextMeasurer for Text {
    fn measure(&mut self, text: &str, _font_size: f32, width: f32) -> Size {
        Size::new((text.chars().count() as f32 * 8.0).min(width), 16.0)
    }
}

fn length(node: &mut Node, name: &'static str, value: f64) {
    node.write_input(name, Length(value));
}

fn button(id: &'static str, label: &str, x: f64) -> Node {
    let mut node = Node::new("Button", Some(id));
    length(&mut node, "x", x);
    length(&mut node, "width", 100.0);
    length(&mut node, "height", 32.0);
    node.write_input("text", String::from(label));
    node
}

fn named<'a>(update: &'a TreeUpdate, label: &str) -> (NodeId, &'a AccessibleNode) {
    update
        .nodes
        .iter()
        .find_map(|(id, node)| (node.label() == Some(label)).then_some((*id, node)))
        .unwrap()
}

#[test]
fn ios_focus_scope_exposes_its_focusable_children() {
    let mut window = Node::new("Window", None);
    let mut scope = Node::new("FocusScope", Some("commands"));
    scope.write_input("accessible-name", "Commands".to_owned());
    length(&mut scope, "width", 160.0);
    length(&mut scope, "height", 60.0);
    scope.push_child(button("refresh", "Refresh", 0.0));
    window.push_child(scope);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(180.0, 80.0), &mut Text));
    for ios in [true, false] {
        let tree = Projection::default()
            .update_tree(&scene, &frame, &Interaction::default(), 1.0, None, ios)
            .unwrap();
        let (_, scope) = named(&tree, "Commands");
        let (button, node) = named(&tree, "Refresh");
        assert_eq!(scope.children(), &[button]);
        assert_eq!(scope.supports_action(Action::Focus), !ios);
        assert!(node.supports_action(Action::Focus));
        assert!(node.supports_action(Action::Click));
    }
}

#[test]
fn ios_projects_activation_only_for_writable_enabled_editors() {
    for (kind, enabled, read_only, editable, activates) in [
        ("TextInput", true, false, true, true),
        ("LineEdit", true, false, true, true),
        ("TextEdit", true, false, true, true),
        ("TextArea", true, false, true, true),
        ("SearchField", true, false, true, true),
        ("SpinBox", true, false, true, true),
        ("DoubleSpinBox", true, false, true, true),
        ("TextArea", true, true, true, false),
        ("LineEdit", false, false, true, false),
        ("DoubleSpinBox", true, false, false, false),
    ] {
        let mut window = Node::new("Window", None);
        let mut field = Node::new(kind, Some("editor"));
        field.write_input("accessible-name", "Draft".to_owned());
        field.write_input("enabled", enabled);
        field.write_input("read-only", read_only);
        field.write_input("editable", editable);
        length(&mut field, "width", 180.0);
        length(&mut field, "height", 44.0);
        window.push_child(field);
        let scene = Rc::new(window);
        let frame = Rc::new(layout(&scene, Size::new(200.0, 60.0), &mut Text));
        for ios in [true, false] {
            let tree = Projection::default()
                .update_tree(&scene, &frame, &Interaction::default(), 1.0, None, ios)
                .unwrap();
            let (_, editor) = named(&tree, "Draft");
            assert_eq!(
                editor.supports_action(Action::Click),
                ios && activates,
                "{kind}, enabled={enabled}, read-only={read_only}, editable={editable}, iOS={ios}"
            );
        }
    }
}

#[test]
fn ios_uses_a_visible_tooltip_as_a_hint_on_the_existing_element() {
    for (ios, text, visible, explicit, expected) in [
        (
            true,
            "  Check the current reading  ",
            true,
            None,
            Some("Check the current reading"),
        ),
        (true, "Check the current reading", false, None, None),
        (
            true,
            "Check the current reading",
            true,
            Some("Start a reading"),
            Some("Start a reading"),
        ),
        (true, "Inspect", true, None, None),
        (false, "Check the current reading", true, None, None),
    ] {
        let mut trigger = button("inspect", "Inspect", 0.0);
        if let Some(description) = explicit {
            trigger.write_input("accessible-description", description.to_owned());
        }
        let mut tip = Node::new("Tooltip", None);
        tip.write_input("text", text.to_owned());
        tip.write_input("visible", visible);
        trigger.push_child(tip);

        let mut scene = Node::new("Window", None);
        scene.push_child(trigger);
        let scene = Rc::new(scene);
        let frame = Rc::new(layout(&scene, Size::new(160.0, 80.0), &mut Text));
        let update = Projection::default()
            .update_tree(&scene, &frame, &Interaction::default(), 1.0, None, ios)
            .unwrap();
        let (_, node) = named(&update, "Inspect");
        assert_eq!(node.description(), expected);
        assert!(node.supports_action(Action::Click));
        assert_eq!(update.nodes.len(), 2);
    }
}

#[test]
fn text_view_label_relations_resolve_forward_references_only_in_the_exposed_tree() {
    let mut window = Node::new("Window", None);
    let target = xrack_runtime::GeometryHandle::default();
    let mut field = Node::new("TextArea", Some("field"));
    length(&mut field, "width", 190.);
    length(&mut field, "height", 52.);
    field.set_accessible_label(&target);
    let mut label = Node::new("Label", Some("title"));
    label.set_geometry_handle(&target);
    length(&mut label, "y", 56.);
    length(&mut label, "width", 190.);
    length(&mut label, "height", 32.);
    window.extend_children([field, label]);
    let mut projection = Projection::default();
    let mut previous = None;
    for (ignored, visible, title, explicit, linked) in [
        (false, true, "Message", "", true),
        (false, true, "留言", "", true),
        (true, true, "Message", "", false),
        (false, true, "Message", "Note", false),
        (false, false, "Message", "", false),
        (false, true, "", "", false),
        (false, true, "Message", "", true),
    ] {
        window.children_mut()[0].write_input("accessible-name", explicit.to_owned());
        let label = &mut window.children_mut()[1];
        label.write_input("text", title.to_owned());
        label.write_input("visible", visible);
        label.write_input("accessible-ignored", ignored);
        let scene = Rc::new(window.clone());
        let frame = Rc::new(layout(&scene, Size::new(200., 120.), &mut Text));
        let input = Interaction::default();
        let tree = projection
            .update_tree(&scene, &frame, &input, 1., None, false)
            .unwrap();
        let (id, editor) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::MultilineTextInput)
            .unwrap();
        assert_eq!(*previous.get_or_insert(*id), *id);
        let source = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Label);
        if linked {
            let (label, text) = source.unwrap();
            assert_eq!(text.value(), Some(title));
            assert_eq!(editor.labelled_by(), &[*label]);
        } else {
            assert!(editor.labelled_by().is_empty());
        }
        if ignored || !visible {
            assert!(source.is_none());
        }
        if !explicit.is_empty() {
            assert_eq!(editor.label(), Some(explicit));
        }
    }
}

#[test]
fn text_heading_projects_its_level_and_live_label_with_a_stable_id() {
    let mut window = Node::new("Window", None);
    let mut heading = Node::new("Label", Some("heading"));
    length(&mut heading, "width", 180.0);
    length(&mut heading, "height", 32.0);
    heading.write_input("accessible-live", AccessibleLive::Polite);
    window.push_child(heading);
    let size = Size::new(200.0, 100.0);
    let input = Interaction::default();
    let mut projection = Projection::default();
    let mut previous_id = None;
    for (level, text, name, expected_level, expected_live) in [
        (0_i64, "Ready", "", None, Some(Live::Polite)),
        (1, "Inspection", "  ", Some(0), Some(Live::Polite)),
        (
            6,
            "Summary",
            "Inspection summary",
            Some(5),
            Some(Live::Polite),
        ),
        (7, "Done", "", None, Some(Live::Polite)),
        (-1, "Again", "", None, Some(Live::Polite)),
        (2, "  ", "", None, None),
    ] {
        let target_node = &mut window.children_mut()[0];
        target_node.write_input("text", text.to_owned());
        target_node.write_input("accessible-name", name.to_owned());
        target_node.write_input("accessible-heading-level", level);
        let scene = Rc::new(window.clone());
        let frame = Rc::new(layout(&scene, size, &mut Text));
        let update = projection
            .update_tree(&scene, &frame, &input, 1.0, None, true)
            .unwrap();
        let (id, node) = if expected_level.is_some() {
            let label = if name.trim().is_empty() { text } else { name };
            let (id, node) = named(&update, label);
            assert_eq!(node.role(), Role::Heading);
            assert_eq!(node.value(), None);
            (id, node)
        } else {
            let (id, node) = update
                .nodes
                .iter()
                .find(|(_, node)| node.value() == Some(text))
                .unwrap();
            assert_eq!(node.role(), Role::Label);
            (*id, node)
        };
        assert_eq!(node.level(), expected_level);
        assert_eq!(node.live(), expected_live);
        assert!(!node.supports_action(Action::Focus));
        if let Some(previous_id) = previous_id.replace(id) {
            assert_eq!(id, previous_id);
        }
    }
}

#[test]
fn live_text_keeps_its_accessibility_identity_and_skips_empty_announcements() {
    let mut window = Node::new("Window", None);
    let mut status = Node::new("Label", Some("status"));
    length(&mut status, "width", 180.0);
    length(&mut status, "height", 32.0);
    window.push_child(status);
    let size = Size::new(200.0, 100.0);
    let input = Interaction::default();
    let mut projection = Projection::default();
    let mut previous_id = None;
    for (priority, message, live) in [
        (AccessibleLive::Off, "Ready", None),
        (
            AccessibleLive::Polite,
            "Upload complete",
            Some(Live::Polite),
        ),
        (
            AccessibleLive::Assertive,
            "Connection lost",
            Some(Live::Assertive),
        ),
        (AccessibleLive::Assertive, "  ", None),
    ] {
        let target_node = &mut window.children_mut()[0];
        target_node.write_input("text", message.to_owned());
        target_node.write_input("accessible-live", priority);
        let scene = Rc::new(window.clone());
        let frame = Rc::new(layout(&scene, size, &mut Text));
        let update = projection
            .update_tree(&scene, &frame, &input, 1.0, None, true)
            .unwrap();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.value() == Some(message))
            .unwrap();
        assert_eq!(node.role(), Role::Label);
        assert_eq!(node.live(), live);
        assert_ne!(update.focus, *id);
        if let Some(previous_id) = previous_id.replace(*id) {
            assert_eq!(*id, previous_id);
        }
        assert!(
            projection
                .update_tree(&scene, &frame, &input, 1.0, None, true)
                .is_none()
        );
    }
}

#[test]
fn empty_view_content_exposes_its_button_without_creating_an_accessible_row() {
    let mut window = Node::new("Window", None);
    let mut view = Node::new("StandardListView", Some("results"));
    view.write_input("accessible-name", "Results".to_owned());
    length(&mut view, "width", 180.0);
    length(&mut view, "height", 100.0);
    view.list_view_mut().metrics = Some(ListMetrics::default());
    let mut empty = Node::new("EmptyState", None);
    empty.push_child(button("retry", "Retry", 10.0));
    view.push_child(empty);
    window.push_child(view);

    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 120.0), &mut Text));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (id, retry) = named(&update, "Retry");
    assert_eq!(retry.role(), Role::Button);
    assert!(retry.supports_action(Action::Click));
    assert!(
        matches!(projection.route(id), Some(Route::Element { target, .. })
        if target.path == [0, 0, 0])
    );
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::ListBoxOption)
    );

    let mut restored = (*scene).clone();
    restored.children_mut()[0]
        .list_view_mut()
        .metrics
        .as_mut()
        .unwrap()
        .row_count = 1;
    restored.children_mut()[0].truncate_children(0);
    let restored = Rc::new(restored);
    let frame = Rc::new(layout(&restored, Size::new(200.0, 120.0), &mut Text));
    projection
        .update(&restored, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    assert!(projection.route(id).is_none());
}

#[test]
fn sparse_table_cells_keep_accessible_routes_when_dense_positions_change() {
    use xrack_runtime::{TableColumnWindow, TableHeader};

    let model = VecModel::from(vec![0]);
    let mut table = Node::new("TableView", None);
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    let mut column = Node::new("TableColumn", None);
    length(&mut column, "width", 48.0);
    table.table_view_mut().header = Some(TableHeader {
        columns: vec![column; 12].into(),
        sort: None,
        column_widths: Default::default(),
    });
    let (_, order) = table.table_columns().order.moved(12, 11, 1).unwrap();
    table.set_table_column_order(&order);
    let mut row = Node::new("ListRow", None);
    row.set_row_key(model.row_key(0));
    let mut cells = Node::new("TableRow", None);
    cells.set_table_column_order(&order);
    let cell = |label: &'static str| {
        let mut cell = Node::new("TableCell", None);
        cell.write_input("text", label.to_owned());
        cell
    };
    let project = |cells: &mut Node, visible: &[usize]| {
        cells.project_table_cells(
            TableColumnWindow::from_indices(12, visible.to_vec()),
            12,
            |col| match col {
                0 => cell("First value"),
                1 => cell("New visible value"),
                11 => cell("Last value"),
                _ => unreachable!(),
            },
        );
    };
    project(&mut cells, &[0, 11]);
    row.push_child(cells);
    table.push_child(row);
    let mut scene = Rc::new(table);
    let viewport = Size::new(210.0, 100.0);
    let input = Interaction::default();
    let mut projection = Projection::default();
    let frame = Rc::new(layout(&scene, viewport, &mut Text));
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (last, last_cell) = named(&update, "Last value");
    assert_eq!(last_cell.column_index(), Some(1));
    assert!(
        matches!(projection.route(last), Some(Route::Element { target, .. })
        if target.path == [0, 0, 11])
    );
    let cells = &mut Rc::make_mut(&mut scene).children_mut()[0].children_mut()[0];
    project(cells, &[0, 1, 11]);
    let frame = Rc::new(layout(&scene, viewport, &mut Text));
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert_eq!(named(&update, "Last value").0, last);
    assert!(
        matches!(projection.route(last), Some(Route::Element { target, .. })
        if target.path == [0, 0, 11])
    );
    let table = Rc::make_mut(&mut scene);
    table
        .table_view_mut()
        .header
        .as_mut()
        .unwrap()
        .columns_mut()[0]
        .write_input("visible", false);
    let cells = &mut table.children_mut()[0].children_mut()[0];
    project(cells, &[1, 11]);
    let frame = Rc::new(layout(&scene, viewport, &mut Text));
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (id, cell) = named(&update, "Last value");
    assert_eq!(id, last);
    assert_eq!(cell.column_index(), Some(0));
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Table && node.column_count() == Some(11))
    );
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("First value"))
    );
}

#[test]
fn nested_rows_of_a_shared_model_keep_distinct_ids_when_outer_slots_swap() {
    let model = VecModel::from(vec!["shared".to_owned()]);
    let shared = model.row_key(0).unwrap();
    let outer = VecModel::from(vec![0, 1]);
    let mut view = Node::new("ListView", None);
    view.list_view_mut().metrics = Some(ListMetrics {
        row_count: 2,
        first_row: 0,
    });
    length(&mut view, "row-height", 64.0);
    for (index, label) in ["Left scope", "Right scope"].into_iter().enumerate() {
        let mut nested = Node::new("ListView", None);
        length(&mut nested, "height", 48.0);
        nested.list_view_mut().metrics = Some(ListMetrics {
            row_count: 1,
            first_row: 0,
        });
        let mut row = Node::new("ListRow", None);
        row.set_row_key(Some(shared));
        row.set_row_scope(xrack_runtime::ListRowRenderer::new(|_| Vec::new()).scope());
        row.push_child(button("shared", label, 0.0));
        nested.push_child(row);
        let mut group = Node::new("ListRow", None);
        group.set_row_key(outer.row_key(index));
        group.push_child(nested);
        view.push_child(group);
    }
    let mut scene = Rc::new(view);
    let viewport = Size::new(180.0, 128.0);
    let input = Interaction::default();
    let mut projection = Projection::default();
    let frame = Rc::new(layout(&scene, viewport, &mut Text));
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let left = named(&update, "Left scope").0;
    let right = named(&update, "Right scope").0;
    assert_ne!(left, right);
    Rc::make_mut(&mut scene).children_mut().swap(0, 1);
    let frame = Rc::new(layout(&scene, viewport, &mut Text));
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert_eq!(named(&update, "Left scope").0, left);
    assert_eq!(named(&update, "Right scope").0, right);
    assert!(
        matches!(projection.route(left), Some(Route::Element { target, .. })
        if target.path == [1, 0, 0, 0])
    );
}

#[test]
fn ios_splitter_publishes_an_adjustable_range_only_when_the_panes_can_move() {
    let mut view = Node::new("SplitView", None);
    for width in [120.0, 180.0] {
        let mut pane = Node::new("Rectangle", None);
        length(&mut pane, "min-width", 80.0);
        length(&mut pane, "preferred-width", width);
        view.push_child(pane);
    }
    view.add_split_handles();
    for (width, role) in [(308.0, Role::Slider), (168.0, Role::Splitter)] {
        let scene = Rc::new(view.clone());
        let layout = Rc::new(layout(&scene, Size::new(width, 180.0), &mut Text));
        let mut projection = Projection::default();
        let update = projection
            .update_tree(&scene, &layout, &Interaction::default(), 1.0, None, true)
            .unwrap();
        let (id, handle) = named(&update, "Pane divider 1");
        assert_eq!(handle.role(), role);
        if role == Role::Slider {
            assert_eq!(handle.numeric_value(), Some(120.0));
            assert_eq!(handle.numeric_value_step(), Some(SplitHandleRange::STEP));
            assert!(handle.supports_action(Action::Increment));
            assert!(handle.supports_action(Action::Decrement));
            assert!(matches!(
                projection.route(id),
                Some(Route::SplitHandle { .. })
            ));
        } else {
            assert!(!handle.supports_action(Action::Increment));
            assert!(!handle.supports_action(Action::Decrement));
        }
    }
}

#[test]
fn a_constrained_vertical_splitter_reports_its_horizontal_orientation_and_fixed_value() {
    let mut view = Node::new("SplitView", None);
    view.write_input("orientation", Orientation::Vertical);
    for height in [80.0, 112.0] {
        let mut pane = Node::new("Rectangle", None);
        length(&mut pane, "min-height", height);
        length(&mut pane, "max-height", height);
        view.push_child(pane);
    }
    view.add_split_handles();
    let scene = Rc::new(view);
    let layout = Rc::new(layout(&scene, Size::new(160.0, 200.0), &mut Text));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &layout, &Interaction::default(), 1.0, None)
        .unwrap();
    let (id, splitter) = named(&update, "Pane divider 1");
    assert_eq!(
        splitter.orientation(),
        Some(accesskit::Orientation::Horizontal)
    );
    assert_eq!(splitter.numeric_value(), Some(80.0));
    assert_eq!(splitter.min_numeric_value(), Some(80.0));
    assert_eq!(splitter.max_numeric_value(), Some(80.0));
    assert!(splitter.is_disabled());
    assert!(splitter.is_read_only());
    assert!(!splitter.supports_action(Action::Focus));
    assert!(!splitter.supports_action(Action::SetValue));
    assert!(projection.route(id).is_none());
}

#[test]
fn identical_text_in_a_new_document_retires_accessible_edit_actions() {
    let build = |rev: i64| {
        let mut root = Node::new("Window", None);
        let mut field = Node::new("TextArea", Some("draft"));
        field.write_input("document-revision", rev);
        field.write_input("accessible-name", "Workspace".to_owned());
        field.write_input("text", "文档".to_owned());
        length(&mut field, "width", 200.);
        length(&mut field, "height", 60.);
        root.push_child(field);
        let scene = Rc::new(root);
        let frame = Rc::new(layout(&scene, Size::new(240., 90.), &mut Text));
        (scene, frame)
    };
    let mut tree = Projection::default();
    let mut input = Interaction::default();
    let (first, layout) = build(1);
    input.accessibility_focus(input.accessibility_target(&first, &layout, &[0]).unwrap());
    input.sync_editor(&first);
    let initial = tree.update(&first, &layout, &input, 1., None).unwrap();
    let (id, node) = named(&initial, "Workspace");
    let selection = *node.text_selection().unwrap();
    assert!(tree.text_selection(id, selection, "文档").is_some());
    let (second, frame) = build(2);
    input.sync_editor(&second);
    let changed = tree.update(&second, &frame, &input, 1., None).unwrap();
    assert_ne!(id, named(&changed, "Workspace").0);
    assert!(tree.route(id).is_none());
    assert!(tree.text_selection(id, selection, "文档").is_none());
}

#[test]
fn native_editor_exposes_accessible_text_and_selection() {
    struct Editor;
    impl xrack_runtime::CustomItem for Editor {
        fn text_input(
            &self,
            _: xrack_runtime::CustomItemData<'_>,
        ) -> Option<xrack_runtime::TextClient> {
            Some(xrack_runtime::TextClient {
                revision: 0,
                text: "你好\nXRack".into(),
                anchor: 0,
                focus: 6,
                caret: xrack_runtime::CustomItemRect::new(32., 4., 1., 20.),
                multiline: true,
                read_only: false,
                composing: false,
            })
        }
    }
    let _guard = xrack_runtime::register_custom_item("text-projection", Editor).unwrap();
    let mut root = Node::new("Window", None);
    let mut item = Node::new("CustomItem", Some("source"));
    item.write_input("implementation", "text-projection".to_owned());
    length(&mut item, "width", 180.);
    length(&mut item, "height", 88.);
    root.push_child(item);
    let scene = Rc::new(root);
    let layout = Rc::new(layout(&scene, Size::new(200., 100.), &mut Text));
    let update = Projection::default()
        .update(&scene, &layout, &Interaction::default(), 1., None)
        .unwrap();
    let (_, editor) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::MultilineTextInput)
        .unwrap();
    assert_eq!(editor.value(), Some("你好\nXRack"));
    assert!(editor.text_selection().is_some());
    assert!(editor.supports_action(Action::SetTextSelection));
}

#[test]
fn native_items_project_their_registered_accessibility_role() {
    use xrack_runtime::{CustomItem, CustomItemData, CustomItemRole, register_custom_item};
    struct Native(CustomItemRole);
    impl CustomItem for Native {
        fn role(&self, _: CustomItemData<'_>) -> CustomItemRole {
            self.0
        }
    }

    let _button =
        register_custom_item("native-a11y-button", Native(CustomItemRole::Button)).unwrap();
    let _image = register_custom_item("native-a11y-image", Native(CustomItemRole::Image)).unwrap();
    let _slider = register_custom_item(
        "native-a11y-slider",
        Native(CustomItemRole::Slider(SliderRange::linear(
            10.0, 80.0, 10.0, 2.5,
        ))),
    )
    .unwrap();
    let mut window = Node::new("Window", None);
    for (index, name) in [
        "native-a11y-button",
        "native-a11y-image",
        "native-a11y-slider",
    ]
    .into_iter()
    .enumerate()
    {
        let mut node = Node::new("CustomItem", None);
        node.write_input("implementation", name.to_owned());
        node.write_input("accessible-name", name.to_owned());
        length(&mut node, "x", 60.0 * index as f64);
        length(&mut node, "width", 48.0);
        length(&mut node, "height", 48.0);
        window.push_child(node);
    }
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 100.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, button) = named(&update, "native-a11y-button");
    assert_eq!(button.role(), Role::Button);
    assert!(button.supports_action(Action::Focus));
    assert!(button.supports_action(Action::Click));
    let (_, image) = named(&update, "native-a11y-image");
    assert_eq!(image.role(), Role::Image);
    assert!(!image.supports_action(Action::Click));
    let (_, slider) = named(&update, "native-a11y-slider");
    assert_eq!(slider.role(), Role::Slider);
    assert_eq!(slider.min_numeric_value(), Some(10.0));
    assert_eq!(slider.max_numeric_value(), Some(80.0));
    assert_eq!(slider.numeric_value_step(), Some(2.5));
    assert_eq!(slider.numeric_value(), Some(10.0));
    assert!(slider.supports_action(Action::SetValue));
    assert!(slider.supports_action(Action::Increment));
    assert!(!slider.supports_action(Action::Decrement));
    assert!(!slider.supports_action(Action::Click));
}

#[test]
fn round_button_exposes_button_actions_and_skips_decorative_separators() {
    let mut window = Node::new("Window", None);
    let mut round = Node::new("RoundButton", Some("round"));
    round.write_input("accessible-name", "Toggle grid".to_owned());
    length(&mut round, "width", 48.0);
    length(&mut round, "height", 48.0);
    let mut separator = Node::new("ToolSeparator", Some("separator"));
    length(&mut separator, "x", 54.0);
    window.extend_children([round, separator]);
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
    let input = Interaction::default();
    let update = Projection::default()
        .update(&scene, &layout, &input, 1.0, None)
        .unwrap();
    let (_, round) = named(&update, "Toggle grid");
    assert_eq!(round.role(), Role::Button);
    assert!(round.supports_action(Action::Focus));
    assert!(round.supports_action(Action::Click));
    assert_eq!(update.nodes.len(), 2);
}

#[test]
fn checkable_push_buttons_keep_the_button_role_and_publish_their_state() {
    let mut window = Node::new("Window", None);
    for (index, kind) in ["Button", "ToolButton", "RoundButton"]
        .into_iter()
        .enumerate()
    {
        let mut node = Node::new(kind, None);
        node.write_input("text", kind.to_owned());
        node.write_input("checkable", true);
        node.write_input("checked", index == 1);
        length(&mut node, "y", index as f64 * 40.0);
        length(&mut node, "width", 130.0);
        length(&mut node, "height", 32.0);
        window.push_child(node);
    }
    let input = Interaction::default();
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(160.0, 140.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &layout, &input, 1.0, None)
        .unwrap();
    for (kind, state) in [
        ("Button", Toggled::False),
        ("ToolButton", Toggled::True),
        ("RoundButton", Toggled::False),
    ] {
        let (_, button) = named(&update, kind);
        assert_eq!(button.role(), Role::Button);
        assert_eq!(button.toggled(), Some(state));
        assert!(button.supports_action(Action::Click));
    }
}

#[test]
fn expander_header_exposes_expansion_and_hides_collapsed_content() {
    let mut panel = Node::new("Expander", Some("panel"));
    panel.write_input("title", "More options".to_owned());
    panel.push_child(button("save", "Save preferences", 0.0));
    let mut projection = Projection::default();
    let size = Size::new(220.0, 140.0);
    let check = |panel: Node, expanded: bool, projection: &mut Projection| {
        let scene = Rc::new(panel);
        let frame = Rc::new(layout(&scene, size, &mut Text));
        let update = projection
            .update(&scene, &frame, &Interaction::default(), 1.0, None)
            .unwrap();
        let (id, header) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Button && node.label() == Some("More options"))
            .unwrap();
        assert_eq!(header.is_expanded(), Some(expanded));
        assert_eq!(header.supports_action(Action::Expand), !expanded);
        assert_eq!(header.supports_action(Action::Collapse), expanded);
        assert!(matches!(
            projection.route(*id),
            Some(Route::Element {
                kind: ItemKind::Expander,
                ..
            })
        ));
        assert_eq!(
            update
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Save preferences")),
            expanded
        );
    };
    check(panel.clone(), false, &mut projection);
    panel.write_input("expanded", true);
    check(panel, true, &mut projection);
}

#[test]
fn frame_groups_accessible_children_and_inherits_disabled_state() {
    let mut window = Node::new("Window", None);
    let mut frame = Node::new("ControlFrame", Some("group"));
    frame.write_input("accessible-name", "Actions".to_owned());
    frame.push_child(button("child", "Apply", 0.0));
    window.push_child(frame);
    let input = Interaction::default();
    let mut projection = Projection::default();
    for enabled in [true, false] {
        window.children_mut()[0].write_input("enabled", enabled);
        let scene = Rc::new(window.clone());
        let layout = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
        let update = projection
            .update(&scene, &layout, &input, 1.0, None)
            .unwrap();
        let (_, frame) = named(&update, "Actions");
        let (child_id, child) = named(&update, "Apply");
        assert_eq!(frame.role(), Role::Group);
        assert!(frame.children().contains(&child_id));
        assert_eq!(frame.is_disabled(), !enabled);
        assert_eq!(child.supports_action(Action::Click), enabled);
    }
}

#[test]
fn replacement_visuals_keep_the_control_accessibility_role_actions_and_focus() {
    let mut window = Node::new("Window", None);
    let mut apply = button("apply", "Apply settings", 0.0);
    let mut content = Node::new("ButtonContent", None);
    content.push_child(button("decoration", "Decoration", 0.0));
    apply.push_child(content);

    let mut slider = Node::new("Slider", Some("volume"));
    length(&mut slider, "x", 110.0);
    length(&mut slider, "width", 100.0);
    length(&mut slider, "height", 30.0);
    slider.write_input("accessible-name", "Volume".to_owned());
    slider.write_input("value", 40.0);
    slider.write_input("maximum", 100.0);
    slider.push_child(Node::new("SliderHandle", None));
    let mut checkbox = Node::new("CheckBox", Some("master"));
    length(&mut checkbox, "y", 42.0);
    length(&mut checkbox, "width", 100.0);
    length(&mut checkbox, "height", 34.0);
    checkbox.write_input("text", "Include settings".to_owned());
    checkbox.write_input("check-state", CheckState::PartiallyChecked);
    let mut indicator = Node::new("ToggleIndicator", None);
    indicator.push_child(button("mark", "Decorative checkbox mark", 0.0));
    checkbox.push_child(indicator);
    let mut switch = Node::new("Switch", Some("network"));
    length(&mut switch, "x", 110.0);
    length(&mut switch, "y", 42.0);
    length(&mut switch, "width", 100.0);
    length(&mut switch, "height", 34.0);
    switch.write_input("text", "Network".to_owned());
    switch.write_input("checked", true);
    let mut thumb = Node::new("SwitchThumb", None);
    thumb.push_child(button("ornament", "Thumb decoration", 0.0));
    switch.push_child(thumb);
    window.extend_children([apply, slider, checkbox, switch]);

    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(220.0, 100.0), &mut Text));
    let mut input = Interaction::default();
    input.focus_next(&scene, &frame, false);
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (button_id, apply) = named(&update, "Apply settings");
    assert_eq!(apply.role(), Role::Button);
    assert!(apply.supports_action(Action::Click));
    assert_eq!(update.focus, button_id);
    assert!(apply.children().is_empty());
    let (slider_id, slider) = named(&update, "Volume");
    assert_eq!(slider.role(), Role::Slider);
    assert_eq!(slider.numeric_value(), Some(40.0));
    assert!(slider.supports_action(Action::SetValue));
    assert!(slider.children().is_empty());
    input.focus_next(&scene, &frame, false);
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert_eq!(update.focus, slider_id);
    let (check_id, checkbox) = named(&update, "Include settings");
    assert_eq!(checkbox.role(), Role::CheckBox);
    assert!(checkbox.supports_action(Action::Click));
    assert_eq!(checkbox.toggled(), Some(Toggled::Mixed));
    assert!(checkbox.children().is_empty());
    input.focus_next(&scene, &frame, false);
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert_eq!(update.focus, check_id);
    let (switch_id, switch) = named(&update, "Network");
    assert_eq!(switch.role(), Role::Switch);
    assert!(switch.supports_action(Action::Click));
    assert_eq!(switch.toggled(), Some(Toggled::True));
    assert!(switch.children().is_empty());
    input.focus_next(&scene, &frame, false);
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert_eq!(update.focus, switch_id);
}

fn accessibility_test_text_system() -> TextSystem {
    // Use the repository's small demo font for deterministic test geometry.
    TextSystem::from_fonts([(
        include_bytes!("../../test-data/accessibility.ttc").to_vec(),
        0,
    )])
    .unwrap_or_else(|error| panic!("could not load the accessibility test font: {error}"))
}

#[test]
fn single_line_drag_scroll_moves_accessible_text_without_a_caret_change() {
    let mut node = Node::new("LineEdit", Some("input"));
    length(&mut node, "width", 140.0);
    length(&mut node, "height", 32.0);
    node.write_input("text", "long text ".repeat(16));
    let scene = Rc::new(node);
    let frame = Rc::new(layout(&scene, Size::new(140.0, 32.0), &mut Text));
    let text = accessibility_test_text_system();
    let mut input = Interaction::default();
    input.accessibility_focus(input.accessibility_target(&scene, &frame, &[]).unwrap());
    input.editor = Some(Default::default());
    let mut projection = Projection::default();
    let first_run_x = |update: TreeUpdate| {
        update
            .nodes
            .into_iter()
            .find(|(_, node)| node.role() == Role::TextRun)
            .unwrap()
            .1
            .bounds()
            .unwrap()
            .x0
    };
    let initial = first_run_x(
        projection
            .update(&scene, &frame, &input, 1.0, Some(&text))
            .unwrap(),
    );
    input
        .editor
        .as_mut()
        .unwrap()
        .set_horizontal_drag_scroll(Some(24.0));
    let scrolled = first_run_x(
        projection
            .update(&scene, &frame, &input, 1.0, Some(&text))
            .unwrap(),
    );
    assert!(
        (initial - scrolled - 24.0).abs() < 0.01,
        "{initial} -> {scrolled}"
    );
}

#[test]
fn search_buttons_and_editor_text_follow_the_rtl_layout() {
    let mut search = Node::new("SearchField", Some("query"));
    length(&mut search, "width", 220.0);
    length(&mut search, "height", 36.0);
    search.write_input("accessible-name", "Query".to_owned());
    search.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    search.write_input("text", "report".to_owned());
    let scene = Rc::new(search);
    let frame = Rc::new(layout(&scene, Size::new(220.0, 36.0), &mut Text));
    let geometry = SearchGeometry::for_layout(&frame);
    let input = Interaction::default();
    let text = accessibility_test_text_system();
    let update = Projection::default()
        .update(&scene, &frame, &input, 1.0, Some(&text))
        .unwrap();
    let (_, submit) = named(&update, "Search");
    let (_, clear) = named(&update, "Clear search");
    assert_eq!(clear.bounds().unwrap().x0, f64::from(geometry.clear.x));
    assert_eq!(submit.bounds().unwrap().x0, f64::from(geometry.submit.x));
    assert!(clear.supports_action(Action::Click));
    assert!(submit.supports_action(Action::Click));
    let run = update
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.role() == Role::TextRun && node.value() == Some("report")).then_some(node)
        })
        .unwrap()
        .bounds()
        .unwrap();
    assert!(run.x0 > f64::from(geometry.entry.x + geometry.entry.width * 0.5));
    assert!(run.x1 < f64::from(geometry.submit.x));
}

#[test]
fn ios_search_field_exposes_actions_beside_the_editable_text() {
    let mut search = Node::new("SearchField", Some("query"));
    length(&mut search, "width", 220.0);
    length(&mut search, "height", 36.0);
    search.write_input("accessible-name", "Query".to_owned());
    search.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    search.write_input("text", "report".to_owned());
    let mut projection = Projection::default();
    let mut stable_field_id = None;
    for (read_only, text, has_clear) in [
        (false, "report", true),
        (false, "", false),
        (true, "report", false),
    ] {
        search.write_input("read-only", read_only);
        search.write_input("text", text.to_owned());
        let scene = Rc::new(search.clone());
        let frame = Rc::new(layout(&scene, Size::new(220.0, 36.0), &mut Text));
        let geometry = SearchGeometry::for_layout(&frame);
        let mut input = Interaction::default();
        input.accessibility_focus(input.accessibility_target(&scene, &frame, &[]).unwrap());
        let update = projection
            .update_tree(&scene, &frame, &input, 2.0, None, true)
            .unwrap();
        let (field_id, field) = named(&update, "Query");
        let (submit_id, submit) = named(&update, "Submit search");
        assert_eq!(*stable_field_id.get_or_insert(field_id), field_id);
        assert_eq!(field.role(), Role::SearchInput);
        assert_eq!(field.value(), Some(text));
        assert_eq!(update.focus, field_id);
        assert_eq!(field.bounds(), Some(bounds(geometry.entry, 2.0)));
        assert_eq!(submit.bounds(), Some(bounds(geometry.submit, 2.0)));
        let (_, root) = update.nodes.iter().find(|(id, _)| *id == ROOT).unwrap();
        let group_id = root.children()[0];
        let (_, group) = update.nodes.iter().find(|(id, _)| *id == group_id).unwrap();
        assert_eq!(group.role(), Role::Group);
        assert_eq!(&group.children()[..2], &[field_id, submit_id]);
        assert!(!field.children().contains(&submit_id));
        assert!(matches!(
            projection.route(submit_id),
            Some(Route::ControlPart {
                action: ControlAction::SubmitSearch,
                ..
            })
        ));
        if has_clear {
            let (clear_id, clear) = named(&update, "Clear search");
            assert_eq!(group.children(), &[field_id, submit_id, clear_id]);
            assert_eq!(clear.bounds(), Some(bounds(geometry.clear, 2.0)));
            assert!(matches!(
                projection.route(clear_id),
                Some(Route::ControlPart {
                    action: ControlAction::ClearSearch,
                    ..
                })
            ));
        } else {
            assert_eq!(group.children(), &[field_id, submit_id]);
        }
    }
}

#[test]
fn spin_indicator_art_keeps_numeric_accessibility_on_the_parent() {
    let mut window = Node::new("Window", None);
    window.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    let mut spin = Node::new("DoubleSpinBox", Some("price"));
    length(&mut spin, "width", 180.0);
    length(&mut spin, "height", 48.0);
    spin.write_input("accessible-name", "Price".to_owned());
    spin.write_input("value", 1.25_f64);
    spin.write_input("step-size", 0.25_f64);
    let mut up = Node::new("SpinUpIndicator", None);
    length(&mut up, "width", 64.0);
    up.push_child(button("decoration", "Decorative up arrow", 0.0));
    spin.push_child(up);
    window.push_child(spin);

    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(220.0, 100.0), &mut Text));
    let item = frame.child_at(0).unwrap();
    let parts = xrack_layout::SpinGeometry::for_layout(item, scene.child_at(0).unwrap());
    assert_eq!(parts.up.x, item.bounds.x);
    assert_eq!(item.child_at(0).unwrap().bounds, parts.up);
    let mut input = Interaction::default();
    input.focus_next(&scene, &frame, false);
    let update = Projection::default()
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (parent, spin) = named(&update, "Price");
    assert_eq!(update.focus, parent);
    assert_eq!(spin.role(), Role::SpinButton);
    assert_eq!(spin.numeric_value(), Some(1.25));
    assert_eq!(spin.numeric_value_step(), Some(0.25));
    assert!(spin.supports_action(Action::Increment));
    assert!(spin.supports_action(Action::Decrement));
    assert!(spin.children().is_empty());
}

#[test]
fn range_handle_art_preserves_two_independent_accessible_sliders() {
    let mut window = Node::new("Window", None);
    let mut range = Node::new("RangeSlider", Some("budget"));
    length(&mut range, "width", 200.0);
    length(&mut range, "height", 40.0);
    range.write_input("lower-value", 20.0_f64);
    range.write_input("upper-value", 80.0_f64);
    range.add_range_thumbs();
    let mut part = Node::new("RangeLowerHandle", None);
    length(&mut part, "width", 40.0);
    part.push_child(button("decoration", "Decorative grip", 0.0));
    range.push_child(part);
    window.push_child(range);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(220.0, 90.0), &mut Text));
    let mut input = Interaction::default();
    input.focus_next(&scene, &frame, false);
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (lower_id, lower) = named(&update, "Lower value");
    let (upper_id, upper) = named(&update, "Upper value");
    assert_eq!(update.focus, lower_id);
    for (node, value) in [(lower, 20.0), (upper, 80.0)] {
        assert_eq!(node.role(), Role::Slider);
        assert_eq!(node.numeric_value(), Some(value));
        assert!(node.supports_action(Action::SetValue));
        assert!(node.children().is_empty());
    }
    assert_eq!(frame.at_path(&[0, 0]).unwrap().bounds.width, 40.0);
    input.focus_next(&scene, &frame, false);
    assert_eq!(
        projection
            .update(&scene, &frame, &input, 1.0, None)
            .unwrap()
            .focus,
        upper_id,
    );
}

#[test]
fn numeric_action_matrix_respects_limits_wrap_and_step_on_both_projections() {
    for kind in [
        ItemKind::Slider,
        ItemKind::Dial,
        ItemKind::SpinBox,
        ItemKind::DoubleSpinBox,
    ] {
        for (value, step, wrap, enabled, up, down) in [
            (0, 1, false, true, true, false),
            (5, 1, false, true, true, true),
            (10, 1, false, true, false, true),
            (10, 1, true, true, true, true),
            (5, 0, false, true, false, false),
            (5, 1, false, false, false, false),
        ] {
            if kind == ItemKind::Slider && wrap {
                continue;
            }
            let mut control = Node::new(kind, Some("value"));
            length(&mut control, "width", 150.);
            length(&mut control, "height", 48.);
            control.write_input("accessible-name", "Value".to_owned());
            control.write_input("enabled", enabled);
            control.write_input("wrap", wrap);
            let number = |n: i32| {
                if kind == ItemKind::SpinBox {
                    xrack_runtime::PropertyValue::Int(n.into())
                } else {
                    xrack_runtime::PropertyValue::Float(n.into())
                }
            };
            control.write_input("minimum", number(0));
            control.write_input("maximum", number(10));
            control.write_input("value", number(value));
            control.write_input(
                if is_spin_box(kind) {
                    "step-size"
                } else {
                    "step"
                },
                number(step),
            );
            let mut scene = Node::new("Window", None);
            scene.push_child(control);
            let scene = Rc::new(scene);
            let frame = Rc::new(layout(&scene, Size::new(220., 80.), &mut Text));
            for ios in [false, true] {
                let update = Projection::default()
                    .update_tree(&scene, &frame, &Interaction::default(), 1., None, ios)
                    .unwrap();
                let (_, node) = named(&update, "Value");
                assert_eq!(
                    [
                        node.supports_action(Action::Increment),
                        node.supports_action(Action::Decrement)
                    ],
                    [up, down],
                    "{kind} value={value} step={step} wrap={wrap} enabled={enabled} ios={ios}"
                );
                assert_eq!(node.supports_action(Action::SetValue), enabled);
            }
        }
    }
}

#[test]
fn spin_set_value_checks_format_and_editability_before_dispatch() {
    use xrack_runtime::SpinDecimal;
    let mut node = Node::new("DoubleSpinBox", None);
    node.write_input("decimal-separator", ",".to_string());
    let commit = SpinAction::CommitDecimal(SpinDecimal::new(1.25).unwrap());
    let parse =
        |node: &Node, value: &str| spin_set_value(node, Some(&ActionData::Value(value.into())));
    assert_eq!(parse(&node, "1,25"), Some(commit));
    assert_eq!(parse(&node, "1.25"), None);
    assert_eq!(
        spin_set_value(&node, Some(&ActionData::NumericValue(1.25))),
        Some(commit)
    );
    for kind in [ItemKind::SpinBox, ItemKind::DoubleSpinBox] {
        for (key, value) in [("enabled", false), ("editable", false), ("read-only", true)] {
            let mut node = Node::new(kind, None);
            node.write_input(key, value);
            assert_eq!(parse(&node, "5"), None);
            assert_eq!(
                spin_set_value(&node, Some(&ActionData::NumericValue(5.))),
                None
            );
        }
    }
}

#[test]
fn numeric_actions_follow_bounds_and_refresh_with_the_edit_draft() {
    for ios in [false, true] {
        check_numeric_actions(ios);
    }
}

fn check_numeric_actions(ios: bool) {
    let mut window = Node::new("Window", None);
    let mut band = Node::new("RangeSlider", Some("band"));
    length(&mut band, "width", 180.0);
    length(&mut band, "height", 32.0);
    band.write_input("lower-value", 50.0_f64);
    band.write_input("upper-value", 50.0_f64);
    band.add_range_thumbs();
    let mut offset = Node::new("DoubleSpinBox", Some("offset"));
    length(&mut offset, "width", 150.0);
    length(&mut offset, "height", 32.0);
    length(&mut offset, "y", 40.0);
    offset.write_input("accessible-name", "Offset".to_owned());
    offset.write_input("value", 1.25_f64);
    offset.write_input("maximum", 1.25_f64);
    offset.write_input("step-size", 0.25_f64);
    offset.write_input("decimal-separator", ",".to_owned());
    window.extend_children([band, offset]);
    let mut input = Interaction::default();
    let size = Size::new(220.0, 110.0);
    let mut projection = Projection::default();
    let original = Rc::new(window.clone());
    let frame = Rc::new(layout(&original, size, &mut Text));
    let update = projection
        .update_tree(&original, &frame, &input, 1.0, None, ios)
        .unwrap();
    let (_, lower) = named(&update, "Lower value");
    let (_, upper) = named(&update, "Upper value");
    for (thumb, increase) in [(lower, false), (upper, true)] {
        assert_eq!(thumb.role(), Role::Slider);
        assert_eq!(thumb.supports_action(Action::Increment), increase);
        assert_eq!(thumb.supports_action(Action::Decrement), !increase);
    }
    let (offset_id, offset) = named(&update, "Offset");
    assert_eq!(offset.value(), ios.then_some("1,25"));
    assert_eq!(offset.numeric_value(), Some(1.25));
    assert!(!offset.supports_action(Action::Increment));
    assert!(offset.supports_action(Action::Decrement));

    let target = input.accessibility_target(&original, &frame, &[1]).unwrap();
    input.focus_target(&original, &frame, target);
    let editor = original.child_at(1).unwrap();
    input.edit_spin(editor, xrack_layout::EditAction::ReplaceAll("1,25"));
    let focused = projection
        .update_tree(&original, &frame, &input, 1.0, None, ios)
        .unwrap();
    assert_eq!(focused.focus, offset_id);
    input.edit_spin(editor, xrack_layout::EditAction::ReplaceAll("0,75"));
    let draft = projection
        .update_tree(&original, &frame, &input, 1.0, None, ios)
        .unwrap();
    assert_eq!(draft.focus, offset_id);
    let (id, offset) = named(&draft, "Offset");
    assert_eq!(id, offset_id);
    assert_eq!(offset.value(), Some("0,75"));
    assert!(offset.supports_action(Action::Increment));

    window.children_mut()[1].write_input("read-only", true);
    let read_only = Rc::new(window);
    let frame = Rc::new(layout(&read_only, size, &mut Text));
    let update = projection
        .update_tree(&read_only, &frame, &input, 1.0, None, ios)
        .unwrap();
    let (id, offset) = named(&update, "Offset");
    assert_eq!(id, offset_id);
    assert_eq!(
        offset.role(),
        if ios { Role::Group } else { Role::SpinButton }
    );
    assert_eq!(offset.value(), ios.then_some("1,25"));
    assert!(!offset.supports_action(Action::Increment));
    assert!(!offset.supports_action(Action::Decrement));
}

#[test]
fn ios_wheel_keeps_the_committed_label_during_a_drag_preview() {
    use std::time::{Duration, Instant};
    use xrack_layout::{Point, ScrollGestureKind, layout_with_input};

    let mut window = Node::new("Window", None);
    let mut wheel = Node::new("Tumbler", Some("channel"));
    length(&mut wheel, "width", 100.0);
    length(&mut wheel, "height", 50.0);
    length(&mut wheel, "y", 60.0);
    wheel.write_input("accessible-name", "Channel".to_owned());
    wheel.write_input("visible-item-count", 1_i64);
    wheel.set_tumbler_source(Some(xrack_runtime::TumblerItems::new(VecModel::from(
        vec![
            "One".to_owned(),
            "Two".to_owned(),
            "Three".to_owned(),
            "Four".to_owned(),
        ],
    ))));
    window.push_child(wheel);

    let scene = Rc::new(window);
    let size = Size::new(180.0, 180.0);
    let mut input = Interaction::default();
    let before = layout_with_input(&scene, size, &mut Text, &input);
    let now = Instant::now();
    let start = Point { x: 50.0, y: 85.0 };
    let end = Point { x: 50.0, y: 12.0 };
    assert!(input.begin_scroll_gesture(&scene, &before, start, now, ScrollGestureKind::Touch));
    assert!(input.move_scroll_gesture(&scene, &before, end, now + Duration::from_millis(300)));
    let frame = Rc::new(layout_with_input(&scene, size, &mut Text, &input));
    let wheel = frame.child_at(0).unwrap().tumbler.as_ref().unwrap();
    assert!(
        wheel
            .rows
            .iter()
            .all(|row| Some(row.index) != wheel.selected)
    );
    let update = Projection::default()
        .update_tree(&scene, &frame, &input, 1.0, None, true)
        .unwrap();
    assert_eq!(named(&update, "Channel").1.value(), Some("One"));
}

#[test]
fn disabled_touch_area_keeps_child_accessibility_actions() {
    let mut window = Node::new("Window", None);
    let mut area = Node::new("TouchArea", Some("area"));
    length(&mut area, "width", 160.0);
    length(&mut area, "height", 80.0);
    area.write_input("accessible-name", "Overlay".to_owned());
    area.write_input("enabled", false);
    area.push_child(button("child", "Child", 8.0));
    window.push_child(area);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
    let input = Interaction::default();
    let update = Projection::default()
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (_, area) = named(&update, "Overlay");
    let (child_id, child) = named(&update, "Child");
    assert!(area.is_disabled());
    assert!(!area.supports_action(Action::Click));
    assert!(area.children().contains(&child_id));
    assert!(!child.is_disabled());
    assert!(child.supports_action(Action::Click));
}

#[test]
fn standalone_scroll_bar_uses_normalized_accessibility_values_at_any_scale() {
    let mut window = Node::new("Window", None);
    let mut bar = Node::new("ScrollBar", Some("position"));
    length(&mut bar, "width", 12.0);
    length(&mut bar, "height", 120.0);
    bar.write_input("accessible-name", "Position".to_owned());
    bar.write_input("position", 0.25_f64);
    bar.write_input("size", 0.25_f64);
    bar.write_input("step-size", 0.125_f64);
    let mut thumb = Node::new("ScrollThumb", Some("bar-artwork"));
    let mut label = Node::new("Label", None);
    label.write_input("text", "artwork decoration".to_owned());
    thumb.push_child(label);
    bar.push_child(thumb);
    window.push_child(bar);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
    let input = Interaction::default();
    let update = Projection::default()
        .update(&scene, &frame, &input, 2.0, None)
        .unwrap();
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.label() != Some("artwork decoration"))
    );
    let (_, bar) = named(&update, "Position");
    assert_eq!(bar.role(), Role::ScrollBar);
    assert_eq!(bar.numeric_value(), Some(0.25));
    assert_eq!(bar.max_numeric_value(), Some(0.75));
    assert_eq!(bar.numeric_value_step(), Some(0.125));
    assert!(bar.supports_action(Action::SetValue));
    assert!(!bar.supports_action(Action::SetScrollOffset));
    let node = &scene.children[0];
    let range = ScrollBarRange::from_node(node);
    let set =
        requested_standalone_scroll(Action::SetValue, Some(&ActionData::NumericValue(0.5)), node)
            .unwrap();
    assert_eq!(range.apply(set), Some(0.5));
    let increment = requested_standalone_scroll(Action::Increment, None, node).unwrap();
    assert_eq!(range.apply(increment), Some(0.375));
}

#[test]
fn standalone_scroll_bar_adjustments_follow_range_and_interactivity() {
    for ios in [false, true] {
        check_scroll_bar_actions(ios);
    }
}

fn check_scroll_bar_actions(ios: bool) {
    let input = Interaction::default();
    for (position, size, step, interactive, enabled, increment, decrement) in [
        (0.0, 0.25, 0.125, true, true, true, false),
        (0.375, 0.25, 0.125, true, true, true, true),
        (0.75, 0.25, 0.125, true, true, false, true),
        (0.375, 0.25, 0.125, false, true, false, false),
        (0.375, 0.25, 0.125, true, false, false, false),
        (0.375, 0.25, 0.0, true, true, false, false),
        (0.0, 1.0, 0.125, true, true, false, false),
    ] {
        let mut window = Node::new("Window", None);
        let mut bar = Node::new("ScrollBar", Some("position"));
        length(&mut bar, "width", 14.0);
        length(&mut bar, "height", 120.0);
        bar.write_input("position", position);
        bar.write_input("size", size);
        bar.write_input("step-size", step);
        bar.write_input("interactive", interactive);
        bar.write_input("enabled", enabled);
        bar.write_input("policy", xrack_runtime::ScrollBarPolicy::AlwaysOn);
        window.push_child(bar);
        let scene = Rc::new(window);
        let frame = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
        let mut projection = Projection::default();
        let update = projection
            .update_tree(&scene, &frame, &input, 3.0, None, ios)
            .unwrap();
        let (id, bar) = named(&update, "Scroll bar");
        assert_eq!(
            bar.role(),
            if ios && (increment || decrement) {
                Role::Slider
            } else {
                Role::ScrollBar
            }
        );
        assert_eq!(bar.numeric_value(), Some(position));
        assert_eq!(bar.max_numeric_value(), Some(1.0 - size));
        assert_eq!(bar.numeric_value_step(), Some(step));
        assert_eq!(bar.is_disabled(), !enabled);
        assert_eq!(bar.supports_action(Action::Increment), increment);
        assert_eq!(bar.supports_action(Action::Decrement), decrement);
        assert_eq!(
            bar.supports_action(Action::SetValue),
            interactive && enabled && size < 1.0
        );
        if increment || decrement {
            assert!(matches!(
                projection.route(id),
                Some(Route::Element {
                    kind: ItemKind::ScrollBar,
                    ..
                })
            ));
        }
    }
}

#[test]
fn viewport_accessibility_page_uses_the_height_excluding_scrollbar_gutters() {
    let mut view = Node::new("ScrollView", Some("view"));
    length(&mut view, "content-height", 420.0);
    view.write_input("reserve-scroll-bar-space", true);
    view.write_input(
        "horizontal-scroll-bar-policy",
        xrack_runtime::ScrollBarPolicy::AlwaysOn,
    );
    let frame = layout(&view, Size::new(190.0, 120.0), &mut Text);
    let offset = requested_scroll(Action::ScrollDown, None, &view, &frame, 1.0);
    assert_eq!(offset, [None, Some(110.0)]);
}

#[test]
fn external_scroll_bar_projects_its_range_and_routes_to_the_viewport() {
    let mut window = Node::new("Window", None);
    let handle = xrack_runtime::ViewportHandle::default();
    let mut view = Node::new("ScrollView", Some("view"));
    view.set_viewport_handle(&handle);
    length(&mut view, "width", 100.0);
    length(&mut view, "height", 100.0);
    length(&mut view, "content-height", 300.0);
    window.push_child(view);
    for (kind, label, x) in [
        ("ScrollBar", "Bar", 120.0),
        ("ScrollIndicator", "Indicator", 140.0),
    ] {
        let mut control = Node::new(kind, Some(label));
        control.set_scroll_target(&handle);
        if kind == "ScrollBar" {
            control.write_input("step-size", 0.25_f64);
        }
        control.write_input("accessible-name", label.to_owned());
        length(&mut control, "x", x);
        length(&mut control, "width", 12.0);
        length(&mut control, "height", 100.0);
        window.push_child(control);
    }
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
    let mut input = Interaction::default();
    let update = Projection::default()
        .update(&scene, &frame, &input, 2.0, None)
        .unwrap();
    let (_, bar) = named(&update, "Bar");
    assert_eq!(bar.role(), Role::ScrollBar);
    assert_eq!(bar.orientation(), Some(accesskit::Orientation::Vertical));
    assert_eq!(bar.max_numeric_value(), Some(200.0));
    assert_eq!(bar.numeric_value_step(), Some(75.0));
    assert_eq!(bar.scroll_y_max(), Some(400.0));
    assert!(bar.supports_action(Action::Focus));
    assert!(bar.supports_action(Action::SetValue));
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Indicator"))
    );
    let offsets = requested_scroll(
        Action::SetValue,
        Some(&ActionData::NumericValue(140.0)),
        &scene.children[1],
        &frame.children[1],
        2.0,
    );
    assert_eq!(offsets, [None, Some(140.0)]);
    assert_eq!(
        requested_scroll(
            Action::Increment,
            None,
            &scene.children[1],
            &frame.children[1],
            2.0
        ),
        [None, Some(75.0)]
    );
    assert!(input.accessibility_scroll_to(
        &frame,
        &[1],
        Orientation::Vertical,
        offsets[1].unwrap()
    ));
    assert_eq!(input.scroll_offsets().get(&[0][..]), Some(&140.0));

    let ios = Projection::default()
        .update_tree(&scene, &frame, &input, 2.0, None, true)
        .unwrap();
    let (_, bar) = named(&ios, "Bar");
    assert_eq!(bar.role(), Role::Slider);
    assert_eq!(bar.orientation(), Some(accesskit::Orientation::Vertical));
    assert_eq!(bar.numeric_value(), Some(0.0));
    assert_eq!(bar.max_numeric_value(), Some(200.0));
    assert_eq!(bar.numeric_value_step(), Some(75.0));
    assert!(bar.supports_action(Action::Increment));
    assert!(!bar.supports_action(Action::Decrement));
    assert!(bar.supports_action(Action::ScrollDown));
    assert!(bar.supports_action(Action::SetScrollOffset));
}

#[test]
fn native_accessibility_projects_transformed_bounds_and_skips_singular_items() {
    let mut window = Node::new("Window", None);
    let mut tile = Node::new("Rectangle", Some("tile"));
    for (name, value) in [
        ("x", 70.0),
        ("y", 30.0),
        ("width", 100.0),
        ("height", 60.0),
        ("transform-origin-x", 0.0),
        ("transform-origin-y", 0.0),
    ] {
        length(&mut tile, name, value);
    }
    tile.write_input("transform-rotation", 90.0_f64);
    let mut action = button("action", "Rotated action", 20.0);
    length(&mut action, "y", 10.0);
    length(&mut action, "width", 30.0);
    length(&mut action, "height", 20.0);
    tile.push_child(action);
    window.push_child(tile);

    let project = |node: &Node| {
        let scene = Rc::new(node.clone());
        let frame = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
        let mut input = Interaction::default();
        input.focus_next(&scene, &frame, false);
        Projection::default()
            .update(&scene, &frame, &input, 2.0, None)
            .unwrap()
    };
    let visible = project(&window);
    let (id, action) = named(&visible, "Rotated action");
    assert_eq!(visible.focus, id);
    assert_eq!(
        action.bounds(),
        Some(accesskit::Rect::new(80.0, 100.0, 120.0, 160.0))
    );
    window.children_mut()[0].write_input("transform-scale", 0.0_f64);
    assert!(
        !project(&window)
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Rotated action"))
    );
}

#[test]
fn rounded_clips_hide_occluded_buttons_and_bound_visible_overflow() {
    let mut window = Node::new("Window", None);
    let mut mask = Node::new("Rectangle", Some("mask"));
    length(&mut mask, "width", 100.0);
    length(&mut mask, "height", 100.0);
    length(&mut mask, "border-radius", 40.0);
    mask.write_input("clip", true);
    let mut corner = button("corner", "Corner", 2.0);
    length(&mut corner, "y", 2.0);
    length(&mut corner, "width", 6.0);
    length(&mut corner, "height", 6.0);
    let mut spill = button("spill", "Spill", 70.0);
    length(&mut spill, "y", 42.0);
    length(&mut spill, "width", 70.0);
    mask.extend_children([corner, spill]);
    window.push_child(mask);
    let project = |node: &Node| {
        let scene = Rc::new(node.clone());
        let frame = Rc::new(layout(&scene, Size::new(160.0, 120.0), &mut Text));
        let mut input = Interaction::default();
        input.focus_next(&scene, &frame, false);
        Projection::default()
            .update(&scene, &frame, &input, 1.0, None)
            .unwrap()
    };
    let clipped = project(&window);
    assert!(
        !clipped
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Corner"))
    );
    let (spill_id, spill) = named(&clipped, "Spill");
    assert_eq!(clipped.focus, spill_id);
    assert_eq!(spill.bounds().unwrap().x1, 100.0);

    window.children_mut()[0].write_input("clip", false);
    let open = project(&window);
    assert_eq!(open.focus, named(&open, "Corner").0);
    assert_eq!(named(&open, "Spill").1.bounds().unwrap().x1, 140.0);

    // An overflow-only group has no own visible bounds.
    length(&mut window.children_mut()[0], "x", -120.0);
    let overflow = project(&window);
    assert_eq!(named(&overflow, "Spill").1.bounds().unwrap().x1, 20.0);
}

#[test]
fn z_and_opacity_preserve_accessibility_order_and_actions() {
    let mut window = Node::new("Window", None);
    window.extend_children([
        button("first", "First", 0.0),
        button("second", "Second", 0.0),
    ]);
    let mut projection = Projection::default();
    let mut input = Interaction::default();
    let snapshot = |node: &Node| {
        let scene = Rc::new(node.clone());
        let frame = Rc::new(layout(&scene, Size::new(160.0, 90.0), &mut Text));
        (scene, frame)
    };
    let (scene, frame) = snapshot(&window);
    input.focus_next(&scene, &frame, false);
    let first = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (first_id, _) = named(&first, "First");
    let (second_id, _) = named(&first, "Second");

    window.children_mut()[0].write_input("z", 2.0_f64);
    window.children_mut()[0].write_input("opacity", 0.0_f64);
    let (scene, frame) = snapshot(&window);
    input.reconcile(&scene, &frame);
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (id, item) = named(&update, "First");
    assert_eq!(id, first_id);
    assert_eq!(update.focus, first_id);
    assert!(item.supports_action(Action::Click));
    let root = update.nodes.iter().find(|(id, _)| *id == ROOT).unwrap();
    assert_eq!(root.1.children(), &[first_id, second_id]);
}

#[test]
fn popup_accessibility_exposes_background_only_when_nonmodal() {
    let mut window = Node::new("Window", None);
    let mut anchor = button("trigger", "Trigger", 130.0);
    let mut popup = Node::new("PopupWindow", Some("popup"));
    popup.write_input("open", true);
    popup.write_input("accessible-name", "Options".to_owned());
    popup.push_child(button("finish", "Finish", 0.0));
    anchor.push_child(popup);
    window.extend_children([button("background", "Background", 0.0), anchor]);
    let project = |node| {
        let scene = Rc::new(node);
        let frame = Rc::new(layout(&scene, Size::new(320.0, 180.0), &mut Text));
        Projection::default()
            .update(&scene, &frame, &Interaction::default(), 1.0, None)
            .unwrap()
    };
    let nonmodal = project(window.clone());
    assert!(!named(&nonmodal, "Options").1.is_modal());
    assert_eq!(
        nonmodal
            .nodes
            .iter()
            .filter(|(_, node)| node.label() == Some("Options"))
            .count(),
        1
    );
    assert!(
        named(&nonmodal, "Background")
            .1
            .supports_action(Action::Click)
    );
    window.children_mut()[1].children_mut()[0].write_input("modal", true);
    let modal = project(window);
    assert!(named(&modal, "Options").1.is_modal());
    assert!(
        !modal
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Background"))
    );
}

#[test]
fn a_fixed_label_refreshes_accessible_text_with_a_reused_layout() {
    use crate::frame::FrameCache;

    let make_scene = |value: &str| {
        let mut window = Node::new("Window", None);
        let mut label = Node::new("Label", Some("status"));
        label.mark_paint_only("text");
        length(&mut label, "width", 120.0);
        length(&mut label, "height", 24.0);
        label.write_input("text", value.to_owned());
        window.push_child(label);
        Rc::new(window)
    };
    let input = Interaction::default();
    let viewport = Size::new(180.0, 100.0);
    let mut cache = FrameCache::default();
    let mut projection = Projection::default();
    let mut resolves = 0;
    let mut prepare = |scene| {
        cache.prepare(scene, viewport, &input, |scene| {
            resolves += 1;
            let frame = layout(&scene, viewport, &mut Text);
            (scene, frame)
        })
    };
    let before = prepare(make_scene("Ready"));
    let (before, original) = before.parts();
    let first = projection
        .update(before, original, &input, 1.0, None)
        .unwrap();
    let (id, _) = first
        .nodes
        .iter()
        .find(|(_, node)| node.value() == Some("Ready"))
        .unwrap();

    let after = prepare(make_scene("Downloading an update"));
    let (after, reused) = after.parts();
    assert!(Rc::ptr_eq(original, reused));
    let update = projection.update(after, reused, &input, 1.0, None).unwrap();
    assert!(
        update.nodes.iter().any(|(updated, node)| {
            updated == id && node.value() == Some("Downloading an update")
        })
    );
    assert_eq!(resolves, 1);
}

#[test]
fn an_elided_label_exposes_its_complete_text_to_assistive_technology() {
    let value = "Long label with a tail that is outside its visible width";
    let mut window = Node::new("Window", None);
    let mut label = Node::new("Label", Some("summary"));
    length(&mut label, "width", 30.0);
    label.write_input("overflow", xrack_runtime::TextOverflow::Elide);
    label.write_input("text", value.to_owned());
    window.push_child(label);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 100.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Label && node.value() == Some(value))
    );
}

#[test]
fn named_images_have_an_image_role_and_decorative_images_are_omitted() {
    let mut icon = Node::new("Image", Some("named"));
    length(&mut icon, "width", 32.0);
    length(&mut icon, "height", 32.0);
    let mut decorative = icon.clone();
    length(&mut decorative, "x", 40.0);
    icon.write_input("accessible-name", "Map preview".to_owned());
    let mut window = Node::new("Window", None);
    window.extend_children([icon, decorative]);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(100.0, 60.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    assert_eq!(named(&update, "Map preview").1.role(), Role::Image);
    assert_eq!(update.nodes.len(), 2);
}

#[test]
fn selectable_styled_text_exposes_read_only_ranges_and_link_actions() {
    let mut label = Node::new("StyledText", Some("document"));
    let styled =
        xrack_runtime::StyledText::from_markdown("**Alpha** [link](#a) é.\n\nمرحبا").unwrap();
    let plain = styled.text().to_owned();
    label.write_input("text", styled);
    label.write_input("selectable", true);
    label.write_input("accessible-name", "Document".to_owned());
    let scene = Rc::new(label);
    let mut text = accessibility_test_text_system();
    let frame = Rc::new(layout(&scene, Size::new(280.0, 120.0), &mut text));
    let mut input = Interaction::default();
    input.accessibility_focus(input.accessibility_target(&scene, &frame, &[]).unwrap());
    input.sync_editor(&scene);
    input.apply_text_selection(&scene, xrack_runtime::TextCommand::SelectAll);
    let mut tree = Projection::default();
    let update = tree
        .update(&scene, &frame, &input, 1.0, Some(&text))
        .unwrap();
    let (id, node) = named(&update, "Document");
    assert!(node.is_read_only());
    assert!(node.supports_action(Action::SetTextSelection));
    assert!(!node.supports_action(Action::SetValue));
    let (anchor, focus) = tree
        .text_selection(id, *node.text_selection().unwrap(), &plain)
        .unwrap();
    assert_eq!((anchor, focus.offset), (0, plain.len()));
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, run)| run.role() == Role::TextRun
                && run.value() == Some("Alpha")
                && run.font_weight() == Some(700.0))
    );
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, run)| run.role() == Role::TextRun
                && run.value() == Some("link")
                && run.url() == Some("#a")
                && run.underline().is_none())
    );
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Link && node.supports_action(Action::Click))
    );
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::TextRun && node.bounds().is_some())
    );
}

#[test]
fn styled_text_exposes_full_plain_text_through_the_label_role() {
    let mut label = Node::new("StyledText", Some("rich"));
    length(&mut label, "width", 30.0);
    label.write_input("overflow", xrack_runtime::TextOverflow::Elide);
    let text = xrack_runtime::StyledText::from_markdown("**Full** `text`").unwrap();
    label.write_input("text", text);
    let mut window = Node::new("Window", None);
    window.push_child(label);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 100.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| { node.role() == Role::Label && node.value() == Some("Full text") })
    );
}

#[test]
fn rich_text_editor_links_follow_scroll_composition_and_retired_destinations() {
    let mut field = Node::new("TextArea", Some("note"));
    for (key, value) in [
        ("width", 190.),
        ("height", 31.),
        ("font-size", 15.),
        ("padding", 5.),
    ] {
        length(&mut field, key, value);
    }
    let rich = xrack_runtime::StyledText::from_markdown("[first](#a)\n\n[second](#b)").unwrap();
    field.write_input("text", rich.text().to_owned());
    field.write_input("styled-content", rich);
    let mut window = Node::new("Window", None);
    window.push_child(field);
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(220., 100.), &mut Text));
    let mut input = Interaction::default();
    input.focus_next(&scene, &layout, false);
    input.sync_editor(&scene);
    let field = input.focused.clone().unwrap();
    let mut projection = Projection::default();
    let tree = projection
        .update(&scene, &layout, &input, 1., None)
        .unwrap();
    let (first, link) = named(&tree, "first");
    assert_eq!(link.role(), Role::Link);
    assert_eq!(link.url(), Some("#a"));
    assert!(link.supports_action(Action::Click));
    assert!(!link.supports_action(Action::Focus));
    // Text runs preserve URLs for range queries even off screen.
    // Only visible links should get independent activation targets.
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Link && n.url() == Some("#b"))
    );
    let Some(Route::TextLink(old)) = projection.route(first) else {
        panic!("missing editor link")
    };
    input.set_text_scroll(&field, xrack_layout::Point { x: 0., y: 42. });
    assert!(input.text_link_activation(&scene, &layout, &old).is_none());
    let tree = projection
        .update(&scene, &layout, &input, 1., None)
        .unwrap();
    assert_eq!(named(&tree, "second").1.url(), Some("#b"));
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Link && n.url() == Some("#a"))
    );
    assert!(input.begin_text_composition(&scene, 9));
    assert!(input.update_text_composition(&scene, 9, "bei".into()));
    let tree = projection
        .update(&scene, &layout, &input, 1., None)
        .unwrap();
    assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::Link));
}

#[test]
fn styled_text_projects_only_visible_links_with_independent_focus_routes() {
    let mut label = Node::new("StyledText", Some("links"));
    length(&mut label, "width", 210.0);
    label.write_input(
        "text",
        xrack_runtime::StyledText::from_markdown("[first](#a) [second](#b)\n\n[hidden](#c)")
            .unwrap(),
    );
    label.write_input("max-lines", 1_i64);
    label.write_input("overflow", xrack_runtime::TextOverflow::Elide);
    let mut scene = Node::new("Window", None);
    scene.push_child(label);
    let scene = Rc::new(scene);
    let frame = Rc::new(layout(&scene, Size::new(240.0, 120.0), &mut Text));
    let mut input = Interaction::default();
    input.focus_next(&scene, &frame, false);
    input.focus_next(&scene, &frame, false);
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let links: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Link)
        .collect();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].1.url(), Some("#a"));
    assert_eq!(links[1].1.url(), Some("#b"));
    assert_eq!(update.focus, links[1].0);
    assert!(links[1].1.supports_action(Action::Click));
    assert!(links[1].1.supports_action(Action::Focus));
    assert!(
        matches!(projection.route(update.focus), Some(Route::TextLink(target))
        if target.text_link_index() == Some(1))
    );
}

#[test]
fn rotated_viewport_projects_and_focuses_the_visible_text_link() {
    let mut label = Node::new("StyledText", Some("links"));
    length(&mut label, "width", 180.0);
    label.write_input(
        "text",
        // Keep the inactive link wholly outside the 32px viewport
        // without relying on a synthetic empty paragraph.
        xrack_runtime::StyledText::from_markdown("[first](#a)\n\nBetween\n\n[last](#b)").unwrap(),
    );
    let mut viewport = Node::new("ScrollView", Some("viewport"));
    length(&mut viewport, "width", 200.0);
    length(&mut viewport, "height", 32.0);
    length(&mut viewport, "x", 12.0);
    length(&mut viewport, "y", 16.0);
    viewport.write_input("transform-rotation", 7.0_f64);
    viewport.push_child(label);
    let mut window = Node::new("Window", None);
    window.push_child(viewport);
    let scene = Rc::new(window);
    let size = Size::new(240.0, 120.0);
    let initial = layout(&scene, size, &mut Text);

    for (at_end, index, url) in [(false, 0, "#a"), (true, 1, "#b")] {
        let mut input = Interaction::default();
        if at_end {
            let end = initial.children[0]
                .scroll_on(Orientation::Vertical)
                .unwrap()
                .max_offset;
            assert!(input.accessibility_scroll_to(&initial, &[0], Orientation::Vertical, end));
        }
        let frame = Rc::new(xrack_layout::layout_with_input(
            &scene, size, &mut Text, &input,
        ));
        input.focus_next(&scene, &frame, false);
        assert_eq!(
            input.focused.as_ref().and_then(Target::text_link_index),
            Some(index)
        );
        let mut projection = Projection::default();
        let update = projection
            .update(&scene, &frame, &input, 1.0, None)
            .unwrap();
        let links: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Link)
            .collect();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].1.url(), Some(url));
        assert_eq!(update.focus, links[0].0);
    }
}

#[test]
fn swipe_delegate_projects_only_revealed_actions() {
    let mut row = Node::new("SwipeDelegate", Some("row"));
    row.write_input("accessible-name", "Message".to_owned());
    let mut actions = Node::new("SwipeRight", None);
    actions.push_child(button("archive", "Archive", 0.0));
    row.extend_children([Node::new("SwipeContent", None), actions]);
    let input = Interaction::default();
    let project = |node: Node| {
        let scene = Rc::new(node);
        let frame = Rc::new(layout(&scene, Size::new(300.0, 50.0), &mut Text));
        Projection::default()
            .update(&scene, &frame, &input, 1.0, None)
            .unwrap()
    };
    let closed = project(row.clone());
    let (_, delegate) = named(&closed, "Message");
    assert!(delegate.supports_action(Action::Expand));
    assert!(
        named(&closed, "Show actions")
            .1
            .supports_action(Action::Click)
    );
    assert!(
        !closed
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Archive"))
    );
    row.write_input("open-side", SwipeSide::Right);
    let open = project(row);
    let (_, delegate) = named(&open, "Message");
    assert!(delegate.supports_action(Action::Collapse));
    assert!(
        named(&open, "Hide actions")
            .1
            .supports_action(Action::Click)
    );
    assert!(named(&open, "Archive").1.supports_action(Action::Click));
}

#[test]
fn ios_swipe_row_actions_are_accessible_siblings_of_the_row() {
    let mut row = Node::new("SwipeDelegate", Some("row"));
    row.write_input("accessible-name", "Task".to_owned());
    let mut left = Node::new("SwipeLeft", None);
    left.push_child(button("pin", "Pin task", 0.0));
    let mut right = Node::new("SwipeRight", None);
    right.push_child(button("complete", "Complete task", 0.0));
    row.extend_children([Node::new("SwipeContent", None), left, right]);
    for (side, actions, shown, hidden) in [
        (
            SwipeSide::Closed,
            ["Show left actions", "Show right actions"],
            None,
            &["Pin task", "Complete task"][..],
        ),
        (
            SwipeSide::Left,
            ["Show right actions", "Hide swipe actions"],
            Some("Pin task"),
            &["Complete task"][..],
        ),
        (
            SwipeSide::Right,
            ["Show left actions", "Hide swipe actions"],
            Some("Complete task"),
            &["Pin task"][..],
        ),
    ] {
        row.write_input("open-side", side);
        let scene = Rc::new(row.clone());
        let layout = Rc::new(layout(&scene, Size::new(300.0, 66.0), &mut Text));
        let mut projection = Projection::default();
        let update = projection
            .update_tree(&scene, &layout, &Interaction::default(), 1.0, None, true)
            .unwrap();
        let (row_id, delegate) = named(&update, "Task");
        let root = update.nodes.iter().find(|(id, _)| *id == ROOT).unwrap();
        let (_, group) = update
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == Role::Group && node.children().first() == Some(&row_id)
            })
            .unwrap();
        let (toggle, _) = named(
            &update,
            if side == SwipeSide::Closed {
                "Show actions"
            } else {
                "Hide actions"
            },
        );
        assert_eq!(root.1.children().len(), 1);
        assert_eq!(group.children().last(), Some(&toggle));
        assert!(!delegate.children().contains(&toggle));
        assert_eq!(
            delegate
                .custom_actions()
                .iter()
                .map(|action| action.description.as_str())
                .collect::<Vec<_>>(),
            actions
        );
        if let Some(shown) = shown {
            let (button, _) = named(&update, shown);
            assert!(matches!(
                projection.route(button),
                Some(Route::Element {
                    kind: ItemKind::Button,
                    ..
                })
            ));
            let panel = group.children()[1];
            assert!(
                update
                    .nodes
                    .iter()
                    .any(|(id, node)| *id == panel && node.children().contains(&button))
            );
        }
        assert!(
            update
                .nodes
                .iter()
                .all(|(_, node)| node.label().is_none_or(|label| !hidden.contains(&label)))
        );
    }
}

#[test]
fn accessibility_button_identity_changes_when_its_standard_action_changes() {
    let mut window = Node::new("Window", None);
    let mut button = Node::new("Button", Some("current-action"));
    button.write_input("kind", StandardButtonKind::Save);
    window.push_child(button);
    let input = Interaction::default();
    let mut projection = Projection::default();
    let mut project = |window: Node| {
        let frame = Rc::new(layout(&window, Size::new(200.0, 100.0), &mut Text));
        projection
            .update(&Rc::new(window), &frame, &input, 1.0, None)
            .unwrap()
    };
    let old = project(window.clone());
    let (save, _) = named(&old, "Save");
    window.children_mut()[0].write_input("kind", StandardButtonKind::Discard);
    let new = project(window);
    let (discard, _) = named(&new, "Discard");
    assert_ne!(save, discard);
    assert!(projection.route(save).is_none());
    assert!(matches!(
        projection.route(discard),
        Some(Route::Element {
            standard_kind: Some(StandardButtonKind::Discard),
            ..
        })
    ));
}

#[test]
fn month_grid_exposes_date_actions_and_calendar_headings() {
    use xrack_runtime::{Date, Length};
    let date = |year, month, day| Date::new(year, month, day).unwrap();
    let mut scene = Node::new("Window", None);
    let part = |kind, x, y, width, height| {
        let mut part = Node::new(kind, None);
        for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
            part.write_input(name, Length(value));
        }
        part.write_input("week-start", 7_i64);
        part
    };
    let mut grid = part("MonthGrid", 44.0, 28.0, 280.0, 216.0);
    grid.write_input("display-month", date(2021, 1, 1));
    grid.write_input("date", date(2021, 1, 8));
    grid.write_input("today", date(2021, 1, 8));
    grid.write_input("highlight-start", date(2021, 1, 7));
    grid.write_input("highlight-end", date(2021, 1, 11));
    grid.write_input("minimum-date", date(2020, 12, 28));
    grid.write_input("disabled-weekdays", vec![6_i64, 7]);
    grid.write_input("disabled-dates", vec![date(2021, 1, 11)]);
    let cells = xrack_runtime::CalendarCells::default().render(&grid, |day| {
        if [date(2021, 1, 9), date(2021, 1, 11)].contains(&day.date) {
            assert!(!day.enabled);
        }
        let mut cell = Node::new("Rectangle", None);
        if day.today {
            cell.write_input("accessible-description", "Release review".to_owned());
            let mut text = Node::new("Text", None);
            text.write_input("text", "Template label".to_owned());
            cell.push_child(text);
        }
        cell
    });
    grid.push_child(cells);
    let weekdays = part("DayOfWeekRow", 44.0, 0.0, 280.0, 28.0);
    let mut weeks = part("WeekNumberColumn", 0.0, 28.0, 44.0, 216.0);
    weeks.write_input("display-month", date(2021, 1, 1));
    scene.extend_children([grid, weekdays, weeks]);
    let scene = Rc::new(scene);
    let frame = Rc::new(layout(&scene, Size::new(324.0, 244.0), &mut Text));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (id, selected) = named(&update, "2021-01-08");
    let selected_id = id;
    assert_eq!(selected.toggled(), Some(Toggled::True));
    assert_eq!(
        selected.description(),
        Some("Today. In range. Release review")
    );
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some("Template label"))
    );
    assert!(matches!(
        projection.route(id),
        Some(Route::ControlPart {
            action: ControlAction::Calendar(CalendarAction::Activate(day)),
            ..
        }) if day == date(2021, 1, 8)
    ));
    let (id, disabled) = named(&update, "2020-12-27");
    assert!(disabled.is_disabled());
    assert!(projection.route(id).is_none());
    assert_eq!(
        named(&update, "2021-01-07").1.description(),
        Some("Range start")
    );
    for (label, description) in [("2021-01-09", "In range"), ("2021-01-11", "Range end")] {
        let (id, closed) = named(&update, label);
        assert!(closed.is_disabled());
        assert_eq!(closed.description(), Some(description));
        assert!(!closed.supports_action(Action::Click));
        assert!(projection.route(id).is_none());
    }
    for value in ["Sun", "Week 53 of 2020", "Week 1 of 2021"] {
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::Label && node.value() == Some(value))
        );
    }

    let mut rtl = scene.as_ref().clone();
    rtl.children_mut()[0].write_input("fixed-month", true);
    rtl.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    let scene = Rc::new(rtl);
    let frame = Rc::new(layout(&scene, Size::new(324.0, 244.0), &mut Text));
    let update = projection
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (id, selected) = named(&update, "2021-01-08");
    assert_eq!(id, selected_id);
    let (adjacent, day) = named(&update, "2020-12-28");
    assert!(day.is_disabled());
    assert!(projection.route(adjacent).is_none());
    let geometry =
        CalendarGeometry::for_layout(scene.child_at(0).unwrap(), frame.child_at(0).unwrap());
    let day = geometry.days().find(|day| day.selected).unwrap();
    assert_eq!(frame.at_path(&[0, 0, day.slot]).unwrap().bounds, day.bounds);
    assert_eq!(selected.bounds().unwrap().x0, f64::from(day.bounds.x));
    let x = |label| {
        update
            .nodes
            .iter()
            .find_map(|(_, node)| (node.value() == Some(label)).then(|| node.bounds().unwrap().x0))
            .unwrap()
    };
    assert!(x("Sun") > x("Mon"));
    assert_eq!(
        selected.description(),
        Some("Today. In range. Release review")
    );
}

#[test]
fn ios_date_picker_focus_tracks_the_displayed_month_and_returns_to_the_trigger() {
    use xrack_runtime::{Date, DateBounds, DatePopupState};

    let date = |month, day| Date::new(2024, month, day).unwrap();
    let popup = DatePopupState::default();
    let mut dialog = Node::new("Dialog", Some("picker"));
    dialog.write_input("minimum-date", date(2, 1));
    dialog.write_input("maximum-date", date(4, 30));
    dialog.write_input("disabled-weekdays", vec![1_i64, 6, 7]);
    let bounds = DateBounds::new(date(2, 1), date(4, 30)).with_disabled_weekdays(
        xrack_runtime::calendar_weekday_mask(&VecModel::from(vec![1, 6, 7])),
    );
    let chosen = date(2, 29);
    let prepare = |open: bool| {
        let mut window = Node::new("Window", None);
        window.push_child(button("choose", "Choose date", 0.0));
        let mut dialog = dialog.clone();
        dialog.write_input("open", open);
        popup.populate(&mut dialog, || chosen);
        window.push_child(dialog);
        let scene = Rc::new(window);
        let layout = Rc::new(layout(&scene, Size::new(402.0, 812.0), &mut Text));
        (scene, layout)
    };
    let (scene, layout) = prepare(false);
    let mut input = Interaction::default();
    input.accessibility_focus(input.accessibility_target(&scene, &layout, &[0]).unwrap());
    let mut projection = Projection::default();
    let (mut scene, mut layout) = prepare(true);
    for (month, expected_day) in [(2, 29), (3, 1), (4, 2)] {
        if month != 2 {
            assert!(popup.edit(
                bounds.clone(),
                scene.at_path(&[1, 0]).unwrap(),
                ControlAction::Calendar(CalendarAction::Browse(date(month, 1)))
            ));
            (scene, layout) = prepare(true);
        }
        input.reconcile(&scene, &layout);
        let update = projection
            .update_tree(&scene, &layout, &input, 1.0, None, true)
            .unwrap();
        let (active, day) = named(&update, &date(month, expected_day).to_string());
        assert_eq!(update.focus, active, "accessibility focus in month {month}");
        assert!(day.supports_action(Action::Click));
        assert_eq!(
            day.toggled(),
            Some(if month == 2 {
                Toggled::True
            } else {
                Toggled::False
            })
        );
        assert_eq!(scene.at_path(&[1, 0]).unwrap().date("date"), Some(chosen));
    }
    let focused = input.focused.as_ref().unwrap();
    assert_eq!(
        input
            .calendar_activate(&scene, &layout, focused)
            .unwrap()
            .action,
        ControlAction::Calendar(CalendarAction::Select(date(4, 2)))
    );
    let (scene, layout) = prepare(false);
    input.reconcile(&scene, &layout);
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    assert_eq!(update.focus, named(&update, "Choose date").0);
}

#[test]
fn ios_date_picker_projects_an_available_day_without_moving_its_draft() {
    use xrack_layout::NavigationKey;
    use xrack_runtime::{Date, DatePopupState};

    let date = |day| Date::new(2024, 3, day).unwrap();
    let popup = DatePopupState::default();
    let mut dialog = Node::new("Dialog", Some("picker"));
    dialog.write_input("open", true);
    dialog.write_input("disabled-dates", vec![date(5)]);
    dialog.write_input("accept-text", "Save date".to_owned());
    popup.populate(&mut dialog, || date(5));
    let mut window = Node::new("Window", None);
    window.push_child(dialog);
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(402.0, 812.0), &mut Text));
    let mut input = Interaction::default();
    input.reconcile(&scene, &layout);
    let update = Projection::default()
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let (_, excluded) = named(&update, "2024-03-05");
    let (next, day) = named(&update, "2024-03-06");
    assert!(excluded.is_disabled());
    assert!(!excluded.supports_action(Action::Click));
    assert_eq!(update.focus, next);
    assert_eq!(day.toggled(), Some(Toggled::False));
    assert!(named(&update, "Save date").1.is_disabled());
    assert_eq!(scene.at_path(&[0, 0]).unwrap().date("date"), Some(date(5)));
    let action = input
        .focused_item_key(&scene, &layout, NavigationKey::Right)
        .unwrap();
    assert_eq!(action.path, [0, 0]);
    assert_eq!(
        action.action,
        ControlAction::Calendar(CalendarAction::Select(date(6)))
    );
}

#[test]
fn ios_date_picker_focus_stays_inside_the_modal_when_every_date_is_disabled() {
    use xrack_runtime::{Date, DatePopupState};
    let mut popup = Node::new("Dialog", Some("picker"));
    let day = |day| Date::new(2024, 2, day).unwrap();
    popup.write_input("open", true);
    popup.write_input("minimum-date", day(1));
    popup.write_input("disabled-weekdays", (1..=7).collect::<Vec<i64>>());
    popup.write_input("cancel-text", "Cancel".to_owned());
    for (maximum, expected) in [
        (day(29), "Cancel"),
        (Date::new(2024, 3, 31).unwrap(), "Next month"),
    ] {
        let mut popup = popup.clone();
        popup.write_input("maximum-date", maximum);
        DatePopupState::default().populate(&mut popup, || day(29));
        let mut scene = Node::new("Window", None);
        scene.push_child(popup);
        let scene = Rc::new(scene);
        let layout = Rc::new(layout(&scene, Size::new(402.0, 812.0), &mut Text));
        let mut input = Interaction::default();
        input.reconcile(&scene, &layout);
        assert!(input.is_focused(&[0, 0]));
        let update = Projection::default()
            .update_tree(&scene, &layout, &input, 1.0, None, true)
            .unwrap();
        let (id, node) = named(&update, expected);
        assert!(node.supports_action(Action::Click));
        assert_eq!(update.focus, id);
    }
}

#[test]
fn page_indicator_reports_the_current_page_and_available_adjustments() {
    for ios in [false, true] {
        check_page_indicator(ios);
    }
}

fn check_page_indicator(ios: bool) {
    for (count, index, interactive, enabled, value, increase, decrease) in [
        (3, 0, true, true, "Page 1 of 3", true, false),
        (3, 2, true, true, "Page 3 of 3", false, true),
        (3, -1, true, true, "No page selected", true, true),
        (1, 0, true, true, "Page 1 of 1", false, false),
        (3, 1, false, true, "Page 2 of 3", false, false),
        (3, 1, true, false, "Page 2 of 3", false, false),
        (0, 0, true, true, "", false, false),
    ] {
        let mut indicator = Node::new("PageIndicator", Some("report-pages"));
        indicator.write_input("accessible-name", "Report pages".to_owned());
        indicator.write_input("count", i64::from(count));
        indicator.write_input("current-index", i64::from(index));
        indicator.write_input("interactive", interactive);
        indicator.write_input("enabled", enabled);
        length(&mut indicator, "width", 120.0);
        length(&mut indicator, "height", 32.0);
        let mut window = Node::new("Window", None);
        window.push_child(indicator);
        let scene = Rc::new(window);
        let frame = Rc::new(layout(&scene, Size::new(200.0, 100.0), &mut Text));
        let mut projection = Projection::default();
        let tree = projection
            .update_tree(&scene, &frame, &Interaction::default(), 1.0, None, ios)
            .unwrap();
        if count == 0 {
            assert!(
                !tree
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("Report pages"))
            );
            continue;
        }
        let (id, node) = named(&tree, "Report pages");
        assert_eq!(
            node.role(),
            if increase || decrease {
                Role::SpinButton
            } else {
                Role::Group
            }
        );
        assert_eq!(node.value(), Some(value));
        assert_eq!(node.is_disabled(), !enabled);
        assert_eq!(node.supports_action(Action::Increment), increase);
        assert_eq!(node.supports_action(Action::Decrement), decrease);
        if increase || decrease {
            assert_eq!(node.min_numeric_value(), Some(1.0));
            assert_eq!(node.max_numeric_value(), Some(f64::from(count)));
            assert!(matches!(
                projection.route(id),
                Some(Route::Element {
                    kind: ItemKind::PageIndicator,
                    ..
                })
            ));
        }
    }
}

#[test]
fn ios_picker_dialogs_expose_days_and_adjustable_time_wheels() {
    use xrack_runtime::{Date, DatePopupState, Time, TimePopupState};

    let mut date = Node::new("Dialog", Some("date"));
    date.write_input("open", true);
    date.write_input("title", "Inspection date".to_owned());
    date.write_input("accept-text", "Save date".to_owned());
    let leap_day = Date::new(2024, 2, 29).unwrap();
    DatePopupState::default().populate(&mut date, || leap_day);
    let mut window = Node::new("Window", None);
    window.push_child(date);

    let scene = Rc::new(window);
    let layout = Rc::new(xrack_layout::layout(
        &scene,
        Size::new(320.0, 520.0),
        &mut Text,
    ));
    let mut input = Interaction::default();
    input.reconcile(&scene, &layout);
    let mut projection = Projection::default();
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let (title_id, heading) = named(&update, "Inspection date");
    assert_eq!(heading.role(), Role::Heading);
    let (_, dialog) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Dialog)
        .unwrap();
    let (calendar_id, calendar) = named(&update, "Calendar");
    let (day_id, day) = named(&update, "2024-02-29");
    let (_, save) = named(&update, "Save date");
    assert!(dialog.children().contains(&calendar_id));
    assert_eq!(dialog.children().first(), Some(&title_id));
    assert!(!dialog.supports_action(Action::Focus));
    assert!(!calendar.supports_action(Action::Focus));
    assert!(calendar.value().is_none());
    assert!(calendar.children().contains(&day_id));
    assert!(day.supports_action(Action::Click));
    assert_eq!(day.toggled(), Some(Toggled::True));
    assert_eq!(update.focus, day_id);
    assert!(save.supports_action(Action::Click));

    let mut time = Node::new("Dialog", Some("time"));
    time.write_input("open", true);
    time.write_input("title", "Inspection time".to_owned());
    TimePopupState::default().populate(&mut time, || Time::new(12, 30, 0).unwrap());
    let mut window = Node::new("Window", None);
    window.push_child(time);
    let scene = Rc::new(window);
    let layout = Rc::new(xrack_layout::layout(
        &scene,
        Size::new(320.0, 520.0),
        &mut Text,
    ));
    let update = projection
        .update_tree(&scene, &layout, &Interaction::default(), 1.0, None, true)
        .unwrap();
    let (minute, wheel) = named(&update, "Minute");
    assert_eq!(wheel.role(), Role::SpinButton);
    assert_eq!(wheel.value(), Some("30"));
    assert!(wheel.supports_action(Action::Increment));
    assert!(wheel.supports_action(Action::Decrement));
    assert!(matches!(
        projection.route(minute),
        Some(Route::Element {
            kind: ItemKind::Tumbler,
            ..
        })
    ));
}

#[test]
fn ios_path_view_exposes_one_adjustable_selection_with_directional_steps() {
    let mut window = Node::new("Window", None);
    let mut cards = Node::new("PathView", Some("cards"));
    length(&mut cards, "width", 240.0);
    length(&mut cards, "height", 90.0);
    cards.write_input("accessible-name", "Route cards".to_owned());
    cards.write_input("current-index", 1_i64);
    cards.write_input("wrap", false);
    cards.set_tumbler_source(Some(xrack_runtime::TumblerItems::new(VecModel::from(
        vec!["Port".to_owned(), "Buoy".to_owned(), "Reef".to_owned()],
    ))));
    window.push_child(cards);

    let input = Interaction::default();
    let mut projection = Projection::default();
    let mut card_id = None;
    for (index, enabled, value, increment, decrement) in [
        (1, true, "Buoy", true, true),
        (0, true, "Port", true, false),
        (2, true, "Reef", false, true),
        (2, false, "Reef", false, false),
    ] {
        let mut current = window.clone();
        current.children_mut()[0].write_input("current-index", i64::from(index));
        current.children_mut()[0].write_input("enabled", enabled);
        let scene = Rc::new(current);
        let frame = Rc::new(layout(&scene, Size::new(300.0, 150.0), &mut Text));
        let update = projection
            .update_tree(&scene, &frame, &input, 1.0, None, true)
            .unwrap();
        let (id, picker) = named(&update, "Route cards");
        assert_eq!(*card_id.get_or_insert(id), id);
        assert_eq!(
            picker.role(),
            if enabled {
                Role::SpinButton
            } else {
                Role::Group
            }
        );
        assert_eq!(picker.value(), Some(value));
        assert_eq!(picker.is_disabled(), !enabled);
        assert_eq!(picker.supports_action(Action::Increment), increment);
        assert_eq!(picker.supports_action(Action::Decrement), decrement);
        assert!(picker.children().is_empty());
        if enabled {
            assert!(matches!(
                projection.route_for_action(id, Action::Focus),
                Some(Route::Element {
                    kind: ItemKind::PathView,
                    ..
                })
            ));
        }
    }

    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(300.0, 150.0), &mut Text));
    let desktop = Projection::default()
        .update_tree(&scene, &frame, &input, 1.0, None, false)
        .unwrap();
    let (_, list) = named(&desktop, "Route cards");
    let (selected_id, selected) = named(&desktop, "Buoy");
    assert_eq!(list.role(), Role::ListBox);
    assert!(list.children().contains(&selected_id));
    assert_eq!(selected.is_selected(), Some(true));
    assert!(selected.supports_action(Action::Click));
}

#[test]
fn section_headings_keep_order_and_identity_when_pinned() {
    use xrack_runtime::{Component, ListRowRenderer, ListSectionProjection, ListSectionRenderer};

    struct View;
    impl Component for View {
        fn render(&self) -> Node {
            unreachable!("the test supplies the base scene")
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let model = VecModel::from(vec![
        ("A", "First"),
        ("A", "Second"),
        ("B", "Third"),
        ("B", "Fourth"),
    ]);
    let mut window = Node::new("Window", None);
    let mut view = Node::new("StandardListView", Some("agenda"));
    view.write_input("accessible-name", "Agenda".to_owned());
    view.write_input("sticky-section-headers", true);
    length(&mut view, "width", 180.0);
    length(&mut view, "height", 110.0);
    length(&mut view, "row-height", 30.0);
    length(&mut view, "section-height", 26.0);
    view.list_view_mut().metrics = Some(ListMetrics {
        row_count: model.len(),
        first_row: 0,
    });
    view.list_view_mut().sections =
        Some(ListSectionProjection::default().snapshot(&model, None, |row| row.0));
    view.set_list_section_renderer(ListSectionRenderer::new(|input| {
        let mut header = Node::new("SectionHeader", None);
        let prefix = if input.pinned { "Pinned " } else { "" };
        header.write_input(
            "accessible-name",
            format!("{prefix}{} · {}", input.label, input.count),
        );
        let mut text = Node::new("Text", None);
        text.write_input("text", "Decorative content".to_owned());
        header.push_child(text);
        Some(header)
    }));
    let rows: Vec<_> = model
        .snapshot()
        .into_iter()
        .enumerate()
        .map(|(index, (_, label))| {
            let mut row = Node::new("StandardListItem", None);
            row.set_row_key(model.row_key(index));
            row.write_input("text", label.to_owned());
            row
        })
        .collect();
    view.set_list_row_renderer(ListRowRenderer::new(move |range| rows[range].to_vec()));
    window.push_child(view);
    let base = Rc::new(window);
    let size = Size::new(220.0, 120.0);
    let mut input = Interaction::default();
    let render = |input: &Interaction| {
        let (scene, layout) =
            xrack_layout::prepare_scene_with_input(&View, base.clone(), size, &mut Text, input);
        (scene, Rc::new(layout))
    };
    let (scene, frame) = render(&input);
    let mut projection = Projection::default();
    let before = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (_, list) = named(&before, "Agenda");
    let (a, heading) = named(&before, "A · 2");
    let (first, _) = named(&before, "First");
    let (b, _) = named(&before, "B · 2");
    assert_eq!(heading.role(), Role::Heading);
    assert_eq!(list.children()[..2], [a, first]);
    assert_eq!(list.size_of_set(), Some(4));

    assert!(input.accessibility_scroll_to(&frame, &[0], Orientation::Vertical, 42.0));
    let (scene, frame) = render(&input);
    let after = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (new_a, a_heading) = named(&after, "Pinned A · 2");
    let (new_b, _) = named(&after, "B · 2");
    let (_, list) = named(&after, "Agenda");
    assert_eq!((new_a, new_b), (a, b));
    assert_eq!(list.children().first(), Some(&a));
    assert_eq!(a_heading.bounds().unwrap().y0, 0.0);
    assert!(
        !after
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Decorative content"))
    );
    assert!(
        !after
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("First"))
    );
}

#[test]
fn rtl_scroll_view_and_attached_bar_translate_native_physical_actions() {
    use xrack_runtime::{LayoutDirection, ViewportHandle};

    let mut window = Node::new("Window", None);
    window.write_input("layout-direction", LayoutDirection::RightToLeft);
    let mut view = Node::new("ScrollView", Some("canvas"));
    let handle = ViewportHandle::with_scroll_notifications();
    view.set_viewport_handle(&handle);
    view.write_input("accessible-name", "Canvas".to_owned());
    length(&mut view, "width", 120.0);
    length(&mut view, "height", 80.0);
    length(&mut view, "content-width", 360.0);
    let mut bar = Node::new("ScrollBar", Some("bar"));
    bar.set_scroll_target(&handle);
    bar.write_input("accessible-name", "Position".to_owned());
    bar.write_input("orientation", Orientation::Horizontal);
    bar.write_input("layout-direction", LayoutDirection::LeftToRight);
    length(&mut bar, "y", 90.0);
    length(&mut bar, "width", 120.0);
    length(&mut bar, "height", 12.0);
    window.extend_children([view, bar]);

    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(160.0, 120.0), &mut Text));
    let scale = 2.0;
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), scale, None)
        .unwrap();
    for (index, label) in [(0, "Canvas"), (1, "Position")] {
        let (_, accessible) = named(&update, label);
        assert_eq!(accessible.scroll_x(), Some(480.0));
        assert!(accessible.supports_action(Action::ScrollLeft));
        assert!(!accessible.supports_action(Action::ScrollRight));
        let left = requested_scroll(
            Action::ScrollLeft,
            Some(&ActionData::ScrollUnit(ScrollUnit::Item)),
            &scene.children[index],
            &frame.children[index],
            scale,
        );
        assert!(left[0].is_some_and(|offset| offset > 0.0));
        let set = requested_scroll(
            Action::SetScrollOffset,
            Some(&ActionData::SetScrollOffset(accesskit::Point::new(
                300.0, 0.0,
            ))),
            &scene.children[index],
            &frame.children[index],
            scale,
        );
        assert_eq!(set[0], Some(90.0));
    }
}

#[test]
fn rtl_table_reports_physical_scroll_position_and_left_scroll_action() {
    let mut table = Node::new("TableView", None);
    table.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    let columns = (0..2)
        .map(|_| {
            let mut column = Node::new("TableColumn", None);
            length(&mut column, "width", 160.0);
            column
        })
        .collect();
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns,
        sort: None,
        column_widths: Default::default(),
    });
    let item = layout(&table, Size::new(200.0, 120.0), &mut Text);
    let mut accessible = AccessibleNode::new(Role::Table);
    scroll_actions(&mut accessible, &item, 1.0);
    assert_eq!(accessible.scroll_x(), Some(120.0));
    assert!(accessible.supports_action(Action::ScrollLeft));
    assert!(!accessible.supports_action(Action::ScrollRight));
    let offset = requested_scroll(
        Action::ScrollLeft,
        Some(&ActionData::ScrollUnit(ScrollUnit::Item)),
        &table,
        &item,
        1.0,
    );
    assert_eq!(offset, [Some(28.0), None]);
}

#[test]
fn rtl_tree_keeps_accessible_row_identity_and_routes_expand_and_collapse() {
    use xrack_runtime::{LayoutDirection, TreeAction, TreeState};

    let model = Rc::new(VecModel::from(vec![(1_i64, -1_i64), (2, 1)]));
    let state = TreeState::default();
    let scene = |direction| {
        let mut window = Node::new("Window", None);
        window.write_input("layout-direction", direction);
        let mut view = Node::new("TreeView", Some("directory"));
        let snapshot = state.snapshot(|| model.clone(), |row| *row);
        view.list_view_mut().metrics = Some(ListMetrics {
            row_count: snapshot.rows().len(),
            first_row: 0,
        });
        for branch in snapshot.rows() {
            let mut row = Node::new("ListRow", None);
            row.set_row_key(Some(branch.row));
            row.write_input("tree-depth", branch.depth as i64);
            row.write_input("tree-has-children", branch.has_children);
            row.write_input("tree-expanded", branch.expanded);
            let mut cell = Node::new("TreeCell", None);
            cell.write_input("accessible-name", format!("Branch {}", branch.key));
            let mut glyph = Node::new("Text", None);
            glyph.write_input("text", "Decorative glyph".to_owned());
            let mut disclosure = Node::new("TreeDisclosure", None);
            disclosure.push_child(glyph);
            let mut delegate = Node::new("TreeRow", None);
            delegate.extend_children([disclosure, cell]);
            row.push_child(delegate);
            view.push_child(row);
        }
        view.tree_view_mut().snapshot = Some(snapshot);
        window.push_child(view);
        Rc::new(window)
    };
    let mut projection = Projection::default();
    let input = Interaction::default();
    let size = Size::new(220.0, 110.0);
    let rtl = scene(LayoutDirection::RightToLeft);
    let frame = Rc::new(layout(&rtl, size, &mut Text));
    let update = projection.update(&rtl, &frame, &input, 1.0, None).unwrap();
    let (row_id, row) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TreeItem)
        .unwrap();
    let row_id = *row_id;
    assert_eq!(row.is_expanded(), Some(false));
    assert!(row.supports_action(Action::Expand));
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.label() != Some("Decorative glyph"))
    );
    let (cell_id, cell) = named(&update, "Branch 1");
    let rtl_bounds = cell.bounds().unwrap();
    let Some(Route::Element { target, .. }) = projection.route(row_id) else {
        panic!("branch has no action route");
    };
    let expand = input
        .tree_row_expansion(&rtl, &frame, &target, true)
        .unwrap();
    let ControlAction::Tree(TreeAction::SetExpanded { key, row, expanded }) = expand.action else {
        panic!("wrong tree action");
    };
    assert!(state.set_expanded(
        rtl.children[0].tree_view().snapshot.as_ref().unwrap(),
        key,
        row,
        expanded
    ));

    let ltr = scene(LayoutDirection::LeftToRight);
    let frame = Rc::new(layout(&ltr, size, &mut Text));
    let update = projection.update(&ltr, &frame, &input, 1.0, None).unwrap();
    let row = update
        .nodes
        .iter()
        .find(|(id, _)| *id == row_id)
        .unwrap()
        .1
        .clone();
    assert_eq!(row.is_expanded(), Some(true));
    assert!(row.supports_action(Action::Collapse));
    let (updated_cell, cell) = named(&update, "Branch 1");
    assert_eq!(cell_id, updated_cell);
    assert!(cell.bounds().unwrap().x0 > rtl_bounds.x0);
    let collapse = input
        .tree_row_expansion(&ltr, &frame, &target, false)
        .unwrap();
    assert_eq!(
        collapse.action,
        ControlAction::Tree(TreeAction::SetExpanded {
            key,
            row: target.row_key.unwrap(),
            expanded: false
        })
    );
}

#[test]
fn ios_cell_editor_projects_each_draft_and_preserves_the_unheaded_row() {
    use xrack_layout::{EditAction, EditSource};
    use xrack_runtime::{Component, ListModel, TableCellEditor};

    struct View;
    impl Component for View {
        fn render(&self) -> Node {
            unreachable!("the accessibility projection uses the supplied scene")
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }

    let mut table = Node::new("TableView", None);
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    let mut column = Node::new("TableColumn", None);
    column.write_input("title", "Quantity".to_owned());
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: vec![column].into(),
        sort: None,
        column_widths: Default::default(),
    });
    let mut row = Node::new("ListRow", None);
    row.set_row_key(Some(1_i64.row_key(0)));
    let mut record = Node::new("TableRow", None);
    let mut cell = Node::new("TableCell", None);
    cell.write_input("text", "12".to_owned());
    cell.write_input("editable", true);
    cell.cell_view_mut().editor = Some(TableCellEditor::Int);
    record.push_child(cell);
    row.push_child(record);
    table.push_child(row);

    let scene = Rc::new(table);
    let frame = Rc::new(layout(&scene, Size::new(260.0, 140.0), &mut Text));
    let mut input = Interaction::default();
    let mut projection = Projection::default();
    let original = projection
        .update_tree(&scene, &frame, &input, 1.0, None, true)
        .unwrap();
    let (id, original_cell) = named(&original, "12");
    assert_eq!(original_cell.custom_actions()[0].id, EDIT_CELL_ACTION);
    let (_, row) = original
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Row)
        .unwrap();
    assert!(row.children().is_empty());

    let path = [0, 0, 0];
    let target = input.accessibility_target(&scene, &frame, &path).unwrap();
    assert!(input.begin_accessible_table_edit(&scene, &frame, target));
    for (text, invalid) in [("15", None), ("no", Some(Invalid::True))] {
        assert!(input.edit_text(
            &mut View,
            &scene,
            EditAction::ReplaceAll(text),
            EditSource::Atomic,
            std::time::Instant::now(),
        ));
        let update = projection
            .update_tree(&scene, &frame, &input, 1.0, None, true)
            .unwrap();
        let (editor_id, editor) = named(&update, "Quantity editor");
        assert_eq!(editor_id, id);
        assert_eq!(update.focus, id);
        assert_eq!(editor.role(), Role::TextInput);
        assert_eq!(editor.value(), Some(text));
        assert_eq!(editor.invalid(), invalid);
        assert_eq!(
            editor.description(),
            invalid.map(|_| "Enter a whole number.")
        );
        assert!(editor.text_selection().is_some());
    }
    assert!(input.cancel_table_edit());
    let cancelled = projection
        .update_tree(&scene, &frame, &input, 1.0, None, true)
        .unwrap();
    assert_eq!(cancelled.focus, id);
    assert_eq!(named(&cancelled, "12").0, id);
}

#[test]
fn ios_sortable_column_reports_order_and_the_next_action() {
    let mut table = Node::new("TableView", Some("inventory"));
    let mut instrument = Node::new("TableColumn", None);
    instrument.write_input("title", "Instrument".to_owned());
    let mut location = Node::new("TableColumn", None);
    location.write_input("title", "Location".to_owned());
    location.write_input("sortable", false);
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: vec![instrument, location].into(),
        sort: None,
        column_widths: Default::default(),
    });

    let mut projection = Projection::default();
    let mut instrument_id = None;
    for (descending, enabled, value, hint) in [
        (None, true, "Unsorted", Some("Sort ascending")),
        (
            Some(false),
            true,
            "Sorted ascending",
            Some("Sort descending"),
        ),
        (
            Some(true),
            true,
            "Sorted descending",
            Some("Sort ascending"),
        ),
        (Some(true), false, "Sorted descending", None),
    ] {
        let mut current = table.clone();
        current.write_input("enabled", enabled);
        current.table_view_mut().header.as_mut().unwrap().sort =
            descending.map(|descending| xrack_runtime::TableSort {
                column: 0,
                descending,
            });
        let scene = Rc::new(current);
        let frame = Rc::new(layout(&scene, Size::new(360.0, 160.0), &mut Text));
        let update = projection
            .update_tree(&scene, &frame, &Interaction::default(), 1.0, None, true)
            .unwrap();
        let (id, header) = named(&update, "Instrument");
        assert_eq!(*instrument_id.get_or_insert(id), id);
        assert_eq!(header.role(), Role::Button);
        assert_eq!(header.value(), Some(value));
        assert_eq!(header.description().as_deref(), hint);
        assert_eq!(header.supports_action(Action::Click), enabled);
        assert_eq!(header.is_disabled(), !enabled);
        assert_eq!(
            header.sort_direction(),
            descending.map(|descending| if descending {
                SortDirection::Descending
            } else {
                SortDirection::Ascending
            })
        );
        let (_, other) = named(&update, "Location");
        assert_eq!(other.role(), Role::ColumnHeader);
        assert!(other.value().is_none());
        assert!(!other.supports_action(Action::Click));
    }
}

#[test]
fn ios_column_moves_follow_physical_directions_and_reveal_the_same_header() {
    for (direction, forward, backward) in [
        (
            xrack_runtime::LayoutDirection::LeftToRight,
            NavigationKey::Right,
            "Move column left",
        ),
        (
            xrack_runtime::LayoutDirection::RightToLeft,
            NavigationKey::Left,
            "Move column right",
        ),
    ] {
        let mut view = Node::new("TableView", Some("inventory"));
        view.write_input("movable-columns", true);
        view.write_input("layout-direction", direction);
        let columns = [
            ("Instrument", 72.0, true),
            ("Internal name", 60.0, false),
            ("Location", 200.0, true),
        ]
        .map(|(title, width, visible)| {
            let mut column = Node::new("TableColumn", None);
            column.write_input("title", title.to_owned());
            column.write_input("visible", visible);
            length(&mut column, "width", width);
            column
        });
        view.table_view_mut().header = Some(xrack_runtime::TableHeader {
            columns: columns.into(),
            sort: None,
            column_widths: Default::default(),
        });

        let size = Size::new(150.0, 110.0);
        let mut input = Interaction::default();
        let mut projection = Projection::default();
        let scene = Rc::new(view.clone());
        let frame = Rc::new(xrack_layout::layout_with_input(
            &scene, size, &mut Text, &input,
        ));
        let update = projection
            .update_tree(&scene, &frame, &input, 1.0, None, true)
            .unwrap();
        let (id, instrument) = named(&update, "Instrument");
        let expected = TABLE_COLUMN_MOVE_ACTIONS
            .iter()
            .find(|action| action.1 == forward)
            .unwrap();
        assert_eq!(instrument.custom_actions().len(), 1);
        assert_eq!(
            instrument.custom_actions()[0].description.as_str(),
            expected.2
        );
        let Some(Route::TableColumnHeader { target, column: 0 }) = projection.route(id) else {
            panic!("missing column header route");
        };
        let action = input
            .table_column_header_move(&scene, &frame, &target, 0, forward)
            .unwrap();
        let ControlAction::MoveColumn { from, to } = action.action else {
            panic!("expected a table column move");
        };
        assert_eq!((from, to), (0, 2));
        view.set_table_column_order(&view.table_columns().order.moved(3, from, to).unwrap().1);
        let moved = Rc::new(view);
        let frame = xrack_layout::layout_with_input(&moved, size, &mut Text, &input);
        let table = frame.table.as_ref().unwrap();
        assert!(table.header_cell_bounds(0, frame.clip).is_none());
        assert!(input.reveal_table_column(&[], &frame, 0));
        let frame = Rc::new(xrack_layout::layout_with_input(
            &moved, size, &mut Text, &input,
        ));
        let update = projection
            .update_tree(&moved, &frame, &input, 1.0, None, true)
            .unwrap();
        let (moved_id, instrument) = named(&update, "Instrument");
        assert_eq!(moved_id, id);
        assert_eq!(instrument.column_index(), Some(1));
        assert_eq!(instrument.custom_actions().len(), 1);
        assert_eq!(
            instrument.custom_actions()[0].description.as_str(),
            backward
        );
    }
}

#[test]
fn frozen_rows_and_scrolled_cells_report_absolute_accessible_indices() {
    use xrack_runtime::ListModel;
    let mut table = Node::new("TableView", Some("stock"));
    table.write_input("frozen-rows", 1_i64);
    table.write_input("row-height", xrack_runtime::Length(32.));
    table.list_view_mut().frozen_row_count = 1;
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 50000,
        first_row: 200,
    });
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: vec![Node::new("TableColumn", None)].into(),
        sort: None,
        column_widths: Default::default(),
    });
    for (i, title) in [(0, "Pinned"), (200, "Scrolling")] {
        let mut cell = Node::new("TableCell", None);
        cell.write_input("text", title.to_string());
        let mut inner = Node::new("TableRow", None);
        inner.push_child(cell);
        let mut row = Node::new("ListRow", None);
        row.set_row_key(Some(50000_i64.row_key(i)));
        row.push_child(inner);
        table.push_child(row);
    }
    let scene = Rc::new(table);
    let frame = Rc::new(xrack_layout::layout_with_scroll(
        &scene,
        Size::new(280., 140.),
        &mut Text,
        &BTreeMap::from([(Vec::new(), 6368.)]),
    ));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &Interaction::default(), 1., None)
        .unwrap();
    assert_eq!(named(&update, "Pinned").1.row_index(), Some(0));
    assert_eq!(named(&update, "Scrolling").1.row_index(), Some(200));
}

#[test]
fn virtual_table_exposes_absolute_cell_positions_and_sortable_headers() {
    let mut table = Node::new("TableView", Some("inventory"));
    table.write_input("accessible-name", "Inventory".to_owned());
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 50_000,
        first_row: 200,
    });
    table.write_input("row-header-width", xrack_runtime::Length(64.0));
    table.write_input("movable-rows", true);
    table.set_model_stamp(Some((0, 1)));
    let model = 50_000_i64;
    table.list_view_mut().selection = Some(::std::rc::Rc::new(
        xrack_runtime::TableSelection::default().snapshot(
            &model,
            Some(200),
            xrack_runtime::SelectionTarget::Rows,
            1,
            true,
        ),
    ));
    let mut column = Node::new("TableColumn", None);
    column.write_input("title", "Quantity".to_owned());
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: vec![column].into(),
        sort: Some(xrack_runtime::TableSort {
            column: 0,
            descending: true,
        }),
        column_widths: Default::default(),
    });
    let mut row = Node::new("ListRow", None);
    row.set_row_key(Some(xrack_runtime::ListModel::row_key(&model, 200)));
    row.write_input("row-header-text", "Device 200".to_owned());
    let mut record = Node::new("TableRow", None);
    let mut cell = Node::new("TableCell", None);
    cell.write_input("text", "47 units".to_owned());
    record.push_child(cell);
    row.push_child(record);
    table.push_child(row);
    let scene = Rc::new(table);
    let offsets = BTreeMap::from([(Vec::new(), 6_400.0)]);
    let frame = Rc::new(xrack_layout::layout_with_scroll(
        &scene,
        Size::new(240.0, 120.0),
        &mut Text,
        &offsets,
    ));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, table) = named(&update, "Inventory");
    assert_eq!(table.row_count(), Some(50_000));
    assert_eq!(table.column_count(), Some(1));
    let (id, header) = named(&update, "Quantity");
    assert_eq!(table.children()[0], id);
    assert_eq!(header.role(), Role::ColumnHeader);
    assert_eq!(header.sort_direction(), Some(SortDirection::Descending));
    assert!(matches!(
        projection.route(id),
        Some(Route::TableColumnHeader { column: 0, .. })
    ));
    let (_, cell) = named(&update, "47 units");
    assert_eq!(cell.row_index(), Some(200));
    assert_eq!(cell.column_index(), Some(0));
    let (id, header) = named(&update, "Device 200");
    assert_eq!(header.role(), Role::RowHeader);
    assert_eq!(header.row_index(), Some(200));
    assert_eq!(header.is_selected(), Some(true));
    assert!(header.supports_action(Action::Click));
    assert!(header.supports_action(Action::CustomAction));
    assert_eq!(
        header.custom_actions(),
        [
            CustomAction {
                id: 0,
                description: "Move row up".into()
            },
            CustomAction {
                id: 1,
                description: "Move row down".into()
            },
        ]
    );
    let Some(Route::TableRowHeader(target)) = projection.route(id) else {
        panic!("expected a row header action");
    };
    assert_eq!(target.row_key, scene.children[0].row_key);
    let action = Interaction::default()
        .table_row_header_selection(
            &scene,
            &frame,
            &target,
            xrack_runtime::RowSelection::Replace,
        )
        .unwrap();
    assert_eq!(
        action.action,
        ControlAction::TableSelection(xrack_runtime::TableSelectionAction::Row {
            index: 200,
            operation: xrack_runtime::RowSelection::Replace,
        })
    );
}

#[test]
fn component_table_cell_exposes_coordinates_and_keeps_its_editor_role() {
    let mut table = Node::new("TableView", None);
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: vec![Node::new("TableColumn", None)].into(),
        sort: None,
        column_widths: Default::default(),
    });
    let mut row = Node::new("ListRow", None);
    let mut record = Node::new("TableRow", None);
    let mut cell = Node::new("HorizontalLayout", None);
    cell.write_input("table-delegate-cell", true);
    cell.write_input("table-selected", true);
    let mut editor = Node::new("LineEdit", Some("entry"));
    editor.write_input("accessible-name", "Delegate editor".to_owned());
    cell.push_child(editor);
    record.push_child(cell);
    row.push_child(record);
    table.push_child(row);
    let scene = Rc::new(table);
    let frame = Rc::new(xrack_layout::layout(
        &scene,
        Size::new(240.0, 120.0),
        &mut Text,
    ));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, cell) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Cell)
        .unwrap();
    assert_eq!(cell.row_index(), Some(0));
    assert_eq!(cell.column_index(), Some(0));
    assert_eq!(cell.is_selected(), Some(true));
    let (id, editor) = named(&update, "Delegate editor");
    assert_eq!(editor.role(), Role::TextInput);
    assert!(matches!(projection.route(id), Some(Route::Element { .. })));
}

#[test]
fn frozen_columns_hide_scrolled_cells_under_their_pane_from_accessibility() {
    let mut table = Node::new("TableView", Some("table"));
    table.write_input("frozen-columns", 2_i64);
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    let mut record = Node::new("TableRow", None);
    let columns = ["A", "B", "C", "D"].map(|label| {
        let mut column = Node::new("TableColumn", None);
        length(&mut column, "width", 100.0);
        column.write_input("title", label.to_owned());
        let mut cell = Node::new("TableCell", None);
        cell.write_input("text", format!("Cell {label}"));
        if label == "B" {
            cell.write_input("editable", true);
            cell.cell_view_mut().editor = Some(xrack_runtime::TableCellEditor::String);
        }
        record.push_child(cell);
        column
    });
    let mut row = Node::new("ListRow", None);
    row.push_child(record);
    table.push_child(row);
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: columns.into(),
        sort: None,
        column_widths: Default::default(),
    });
    let scene = Rc::new(table);
    let size = Size::new(300.0, 130.0);
    let mut input = Interaction::default();
    let mut projection = Projection::default();
    let frame = Rc::new(xrack_layout::layout_with_input(
        &scene, size, &mut Text, &input,
    ));
    let first = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (id, frozen) = named(&first, "Cell B");
    assert_eq!(frozen.value(), Some("Cell B"));
    assert!(frozen.supports_action(Action::SetValue));
    assert!(!named(&first, "Cell A").1.supports_action(Action::SetValue));
    let bounds = frozen.bounds();
    assert!(input.accessibility_scroll_to(&frame, &[], Orientation::Horizontal, 100.0));
    let frame = Rc::new(xrack_layout::layout_with_input(
        &scene, size, &mut Text, &input,
    ));
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (after_id, after) = named(&update, "Cell B");
    assert_eq!(after_id, id);
    assert_eq!(after.bounds(), bounds);
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| matches!(node.label(), Some("C" | "Cell C")))
    );
    assert_eq!(named(&update, "D").1.bounds().unwrap().x0, 200.0);
    assert_eq!(named(&update, "Cell D").1.column_index(), Some(3));
}

#[test]
fn moved_table_columns_keep_accessible_identity_and_report_visual_indices() {
    let mut table = Node::new("TableView", Some("table"));
    table.write_input("accessible-name", "Moved table".to_owned());
    table.list_view_mut().metrics = Some(ListMetrics {
        row_count: 1,
        first_row: 0,
    });
    let mut record = Node::new("TableRow", None);
    let columns = ["Name", "Quantity", "Owner"].map(|title| {
        let mut column = Node::new("TableColumn", None);
        column.write_input("title", title.to_owned());
        let mut cell = Node::new("TableCell", None);
        cell.write_input("text", format!("{title} value"));
        record.push_child(cell);
        column
    });
    let mut row = Node::new("ListRow", None);
    row.push_child(record);
    table.push_child(row);
    table.table_view_mut().header = Some(xrack_runtime::TableHeader {
        columns: columns.into(),
        sort: None,
        column_widths: Default::default(),
    });
    let layout = |scene: &Node| {
        Rc::new(xrack_layout::layout(
            scene,
            Size::new(300.0, 120.0),
            &mut Text,
        ))
    };
    let input = Interaction::default();
    let mut projection = Projection::default();
    let scene = Rc::new(table.clone());
    let first = projection
        .update(&scene, &layout(&scene), &input, 1.0, None)
        .unwrap();
    let name = named(&first, "Name").0;
    let cell = named(&first, "Name value").0;

    let (_, order) = table.table_columns().order.moved(3, 0, 2).unwrap();
    table.set_table_column_order(&order);
    table.children_mut()[0].children_mut()[0].set_table_column_order(&order);
    let scene = Rc::new(table);
    let update = projection
        .update(&scene, &layout(&scene), &input, 1.0, None)
        .unwrap();
    let (_, table) = named(&update, "Moved table");
    let (header_id, header) = named(&update, "Name");
    assert_eq!(header_id, name);
    assert_eq!(table.children()[2], name);
    assert_eq!(header.column_index(), Some(2));
    let (cell_id, value) = named(&update, "Name value");
    assert_eq!(cell_id, cell);
    assert_eq!(value.column_index(), Some(2));
    assert!(matches!(
        projection.route(name),
        Some(Route::TableColumnHeader { column: 0, .. })
    ));
}

#[test]
fn ios_list_items_keep_visible_row_identity_and_forward_scrolling() {
    let model = VecModel::from(vec![0_i32, 1, 2, 3, 4]);
    let titles = ["Pump", "Valve", "Cabinet", "Meter", "Seal"];
    let project = |first: usize| {
        let mut list = Node::new("ListView", Some("tasks"));
        list.write_input("accessible-name", "Tasks".to_owned());
        length(&mut list, "row-height", 32.0);
        length(&mut list, "y", 32.0);
        length(&mut list, "width", 200.0);
        length(&mut list, "height", 64.0);
        list.list_view_mut().metrics = Some(ListMetrics {
            row_count: titles.len(),
            first_row: first,
        });
        for (slot, title) in titles.iter().enumerate().skip(first).take(3) {
            let mut row = Node::new("ListRow", None);
            row.set_row_key(model.row_key(slot));
            let mut content = Node::new("Rectangle", None);
            content.push_child(button("task", title, 0.0));
            row.push_child(content);
            list.push_child(row);
        }
        let mut footer = button("footer", "After tasks", 0.0);
        length(&mut footer, "y", 102.0);
        let mut group = Node::new("Rectangle", None);
        length(&mut group, "width", 200.0);
        length(&mut group, "height", 140.0);
        group.extend_children([button("header", "Before tasks", 0.0), list, footer]);
        let mut root = Node::new("Window", None);
        root.push_child(group);
        let scene = Rc::new(root);
        let bounds = Size::new(200.0, 140.0);
        let offsets = BTreeMap::from([(vec![0, 1], first as f32 * 32.0)]);
        let layout = Rc::new(xrack_layout::layout_with_scroll(
            &scene, bounds, &mut Text, &offsets,
        ));
        (scene, layout)
    };
    let mut projection = Projection::default();
    let mut input = Interaction::default();
    let (scene, layout) = project(0);
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let (list, list_node) = named(&update, "Tasks");
    let (pump, _) = named(&update, "Pump");
    let (valve, item) = named(&update, "Valve");
    let window = &update.nodes.iter().find(|(id, _)| *id == ROOT).unwrap().1;
    assert_eq!(
        window.children(),
        &[
            named(&update, "Before tasks").0,
            pump,
            valve,
            list,
            named(&update, "After tasks").0
        ],
    );
    assert!(list_node.children().is_empty());
    assert_eq!(list_node.controls(), &[pump, valve]);
    assert_eq!(item.position_in_set(), Some(1));
    assert_eq!(item.size_of_set(), Some(5));
    assert!(item.supports_action(Action::Click));
    assert!(item.supports_action(Action::ScrollDown));
    assert!(matches!(
        projection.route_for_action(valve, Action::Click),
        Some(Route::Element { target, kind: ItemKind::Button, .. }) if target.row_key == model.row_key(1)
    ));
    assert!(matches!(
        projection.route_for_action(valve, Action::ScrollDown),
        Some(Route::Element {
            kind: ItemKind::ListView,
            ..
        })
    ));

    projection.follow_ios_list_scroll(valve, Action::ScrollDown, layout.at_path(&[0, 1]).unwrap());
    let (scene, layout) = project(1);
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    assert_eq!(named(&update, "Valve").0, valve);
    assert_eq!(named(&update, "Cabinet").1.position_in_set(), Some(2));
    assert_eq!(update.focus, valve);
    assert!(input.focused.is_none());
    assert!(projection.route_for_action(pump, Action::Click).is_none());
    assert!(
        projection
            .route_for_action(pump, Action::ScrollDown)
            .is_none()
    );

    projection.follow_ios_list_scroll(valve, Action::ScrollDown, layout.at_path(&[0, 1]).unwrap());
    let (scene, layout) = project(3);
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let meter = named(&update, "Meter").0;
    assert_eq!(update.focus, meter);
    projection.follow_ios_list_scroll(meter, Action::ScrollUp, layout.at_path(&[0, 1]).unwrap());
    let (scene, layout) = project(1);
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let cabinet = named(&update, "Cabinet").0;
    assert_eq!(update.focus, cabinet);
    let update = projection
        .update_tree(&scene, &layout, &input, 2.0, None, true)
        .unwrap();
    assert_eq!(update.focus, cabinet);
    let footer = input
        .accessibility_target(&scene, &layout, &[0, 2])
        .unwrap();
    input.focus_target(&scene, &layout, footer);
    let update = projection
        .update_tree(&scene, &layout, &input, 2.0, None, true)
        .unwrap();
    assert_eq!(update.focus, named(&update, "After tasks").0);
}

#[test]
fn grid_exposes_absolute_item_positions_and_keeps_delegate_controls() {
    let mut grid = Node::new("GridView", Some("grid"));
    grid.write_input("accessible-name", "Tiles".to_owned());
    length(&mut grid, "cell-width", 100.0);
    length(&mut grid, "cell-height", 60.0);
    grid.list_view_mut().metrics = Some(ListMetrics {
        row_count: 50_000,
        first_row: 300,
    });
    grid.write_input("multi-select", true);
    grid.write_input("current-index", 300_i64);
    xrack_runtime::TableSelection::default().populate_list_scene(&mut grid, &50_000_i64);
    let mut row = Node::new("ListRow", None);
    row.write_input("selected", true);
    let mut card = Node::new("Rectangle", None);
    card.write_input("accessible-name", "Tile 300".to_owned());
    card.push_child(button("pin", "Pin", 0.0));
    row.push_child(card);
    grid.push_child(row);
    let scene = Rc::new(grid);
    let offsets = BTreeMap::from([(Vec::new(), 6_000.0)]);
    let frame = Rc::new(xrack_layout::layout_with_scroll(
        &scene,
        Size::new(300.0, 60.0),
        &mut Text,
        &offsets,
    ));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, grid) = named(&update, "Tiles");
    assert_eq!(grid.role(), Role::List);
    assert!(grid.is_multiselectable());
    assert_eq!(grid.size_of_set(), Some(50_000));
    let tile = update
        .nodes
        .iter()
        .find_map(|(_, node)| (node.role() == Role::ListItem).then_some(node))
        .unwrap();
    assert_eq!(tile.label(), Some("Tile 300"));
    assert_eq!(tile.position_in_set(), Some(300));
    assert_eq!(tile.is_selected(), Some(true));
    assert_eq!(named(&update, "Pin").1.role(), Role::Button);
}

#[test]
fn application_window_accessibility_uses_the_visual_band_order() {
    let mut window = Node::new("Window", None);
    window.set_application_window(true);
    window.write_input("title", "Editor".to_owned());
    let mut footer = Node::new("PageFooter", None);
    footer.write_input("accessible-name", "Footer".to_owned());
    footer.push_child(button("save", "Save", 0.0));
    let mut header = Node::new("PageHeader", None);
    header.write_input("accessible-name", "Header".to_owned());
    header.push_child(button("back", "Back", 0.0));
    let mut menu = Node::new("MenuBar", None);
    menu.write_input("accessible-name", "Menu".to_owned());
    let mut file = Node::new("Menu", None);
    file.write_input("title", "File".to_owned());
    menu.push_child(file);
    window.set_children(vec![footer, button("body", "Content", 0.0), menu, header]);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(240.0, 180.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, root) = named(&update, "Editor");
    assert_eq!(
        root.children(),
        &["Menu", "Header", "Content", "Footer"].map(|label| named(&update, label).0)
    );
}

#[test]
fn page_accessibility_reads_header_then_body_then_footer() {
    let mut page = Node::new("Page", None);
    page.write_input("title", "Settings".to_owned());
    let mut header = Node::new("PageHeader", None);
    header.push_child(button("back", "Back", 0.0));
    let mut footer = Node::new("PageFooter", None);
    footer.push_child(button("save", "Save", 0.0));
    page.set_children(vec![footer, button("edit", "Edit", 0.0), header]);
    let mut window = Node::new("Window", None);
    window.push_child(page);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(180.0, 120.0), &mut Text));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, page) = named(&update, "Settings");
    let [header, body, footer] = page.children() else {
        panic!("expected three accessible page regions")
    };
    let by_id = |id| {
        update
            .nodes
            .iter()
            .find(|(node_id, _)| *node_id == id)
            .map(|(_, node)| node)
            .unwrap()
    };
    assert_eq!(by_id(*header).children(), &[named(&update, "Back").0]);
    assert_eq!(*body, named(&update, "Edit").0);
    assert_eq!(by_id(*footer).children(), &[named(&update, "Save").0]);
}

#[test]
fn standard_list_exposes_absolute_positions_for_virtualized_options() {
    let mut view = Node::new("StandardListView", Some("records"));
    view.write_input("accessible-name", "Records".to_owned());
    view.list_view_mut().metrics = Some(ListMetrics {
        row_count: 50_000,
        first_row: 123,
    });
    let mut row = Node::new("ListRow", None);
    row.write_input("selected", true);
    let mut label = Node::new("StandardListItem", None);
    label.write_input("text", "Row 123".to_owned());
    row.push_child(label);
    view.push_child(row);
    let scene = Rc::new(view);
    let offsets = BTreeMap::from([(Vec::new(), 123.0 * ListMetrics::row_height(&scene))]);
    let frame = Rc::new(xrack_layout::layout_with_scroll(
        &scene,
        Size::new(180.0, 72.0),
        &mut Text,
        &offsets,
    ));
    let update = Projection::default()
        .update(&scene, &frame, &Interaction::default(), 1.0, None)
        .unwrap();
    let (_, list) = named(&update, "Records");
    assert_eq!(list.role(), Role::ListBox);
    assert_eq!(list.size_of_set(), Some(50_000));
    let (_, option) = named(&update, "Row 123");
    assert_eq!(option.role(), Role::ListBoxOption);
    assert_eq!(option.position_in_set(), Some(123));
    assert_eq!(option.is_selected(), Some(true));
    assert!(option.supports_action(Action::Click));
}

#[test]
fn indicators_project_numeric_progress_and_only_active_busy_status() {
    let mut busy = Node::new("BusyIndicator", Some("busy"));
    busy.write_input("animated", false);
    let mut spinner = Node::new("Spinner", Some("ring"));
    length(&mut spinner, "x", 50.0);
    spinner.write_input("progress", 1.5_f64);
    let mut bar = Node::new("ProgressIndicator", None);
    length(&mut bar, "x", 102.0);
    length(&mut bar, "width", 60.0);
    length(&mut bar, "height", 24.0);
    bar.write_input("accessible-name", "Transfer".to_owned());
    bar.write_input("minimum", 100.0_f64);
    bar.write_input("maximum", 900.0_f64);
    bar.write_input("progress", 380.0_f64);
    let mut track = Node::new("ProgressTrack", None);
    let mut decoration = Node::new("Label", None);
    decoration.write_input("text", "Artwork".to_owned());
    track.push_child(decoration);
    bar.push_child(track);
    let mut root = Node::new("Window", None);
    root.set_children(vec![busy, spinner, bar]);
    let scene = Rc::new(root);
    let size = Size::new(180.0, 70.0);
    let frame = Rc::new(layout(&scene, size, &mut Text));
    let mut projection = Projection::default();
    let input = Interaction::default();
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (_, loading) = named(&update, "Loading");
    assert_eq!(loading.role(), Role::ProgressIndicator);
    assert!(loading.is_busy());
    assert_eq!(loading.numeric_value(), None);
    let (_, progress) = named(&update, "Progress");
    assert_eq!(progress.numeric_value(), Some(1.0));
    assert!(!progress.is_busy());
    let (_, bar) = named(&update, "Transfer");
    assert_eq!(bar.role(), Role::ProgressIndicator);
    assert_eq!(bar.min_numeric_value(), Some(100.0));
    assert_eq!(bar.max_numeric_value(), Some(900.0));
    assert_eq!(bar.numeric_value(), Some(380.0));
    assert_eq!(bar.value(), None);
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some("Artwork"))
    );

    let ios = Projection::default()
        .update_tree(&scene, &frame, &input, 1.0, None, true)
        .unwrap();
    assert_eq!(named(&ios, "Transfer").1.value(), Some("35%"));
    assert_eq!(named(&ios, "Transfer").1.numeric_value(), Some(380.0));
    assert_eq!(named(&ios, "Progress").1.value(), Some("100%"));
    assert_eq!(named(&ios, "Loading").1.value(), None);

    let mut stopped = (*scene).clone();
    stopped.children_mut()[0].write_input("running", false);
    let stopped = Rc::new(stopped);
    let stopped_frame = Rc::new(layout(&stopped, size, &mut Text));
    assert_eq!(stopped_frame.children[0].bounds, frame.children[0].bounds);
    assert!(!stopped_frame.children[0].visible);
    let update = projection
        .update(&stopped, &stopped_frame, &input, 1.0, None)
        .unwrap();
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Loading"))
    );
}

#[test]
fn delay_button_accessibility_requires_confirmation_after_the_deadline() {
    use std::time::{Duration, Instant};
    use xrack_runtime::ControlAction;

    let mut confirm = Node::builder(ItemKind::DelayButton, Some("confirm"))
        .inputs_from(&button("confirm", "Confirm", 10.0))
        .build();
    confirm.write_input("delay", 200_i64);
    let mut root = Node::new("Window", None);
    root.push_child(confirm);
    let scene = Rc::new(root);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 90.0), &mut Text));
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
    let mut projection = Projection::default();
    let now = Instant::now();
    let click = |input: &mut Interaction, millis| {
        input.accessibility_delay_click(
            &scene,
            &frame,
            target.clone(),
            now + Duration::from_millis(millis),
        )
    };
    assert!(click(&mut input, 0).is_none());
    let armed = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert!(
        named(&armed, "Confirm")
            .1
            .description()
            .unwrap()
            .contains("Waiting")
    );
    assert!(click(&mut input, 50).is_none());
    assert!(input.delay_deadline().is_none());
    assert!(click(&mut input, 100).is_none());
    assert!(
        input
            .advance_delay(&scene, &frame, now + Duration::from_millis(300))
            .is_none()
    );
    assert!(input.delay_deadline().is_none());
    let ready = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (_, node) = named(&ready, "Confirm");
    assert!(node.description().unwrap().starts_with("Ready."));
    assert_eq!(node.toggled(), Some(Toggled::False));
    assert!(ready.nodes.iter().any(|(_, status)| {
        status.role() == Role::Status
            && status.live() == Some(Live::Polite)
            && status
                .label()
                .is_some_and(|label| label.starts_with("Ready."))
    }));
    assert_eq!(
        click(&mut input, 301).unwrap().action,
        ControlAction::DelayButton(true)
    );
}

#[test]
fn password_projection_publishes_only_masked_text_and_maps_utf8_selection() {
    use xrack_runtime::InputType;

    let secret = "e\u{301}👩‍💻";
    for (kind, text, role, revealed, marker) in [
        ("LineEdit", "text", Role::PasswordInput, false, "•"),
        ("LineEdit", "text", Role::PasswordInput, true, "x"),
        ("ComboBox", "edit-text", Role::EditableComboBox, false, "🇨🇳"),
    ] {
        let mut field = Node::new(kind, Some("passphrase"));
        field.write_input("input-type", InputType::Password);
        field.write_input(text, secret.to_owned());
        if kind == "ComboBox" {
            field.write_input("editable", true);
        }
        field.write_input("password-visible", revealed);
        field.write_input("password-character", marker.to_owned());
        let scene = Rc::new(field);
        let frame = Rc::new(layout(&scene, Size::new(240.0, 40.0), &mut Text));
        let mut input = Interaction::default();
        input.accessibility_focus(input.accessibility_target(&scene, &frame, &[]).unwrap());
        input.sync_editor(&scene);
        let mut tree = Projection::default();
        let update = tree.update(&scene, &frame, &input, 1.0, None).unwrap();
        let (id, field) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == role)
            .unwrap();
        assert!(field.value().is_none());
        assert!(field.supports_action(Action::SetTextSelection));
        let run = &update
            .nodes
            .iter()
            .find(|(id, _)| field.children().contains(id))
            .unwrap()
            .1;
        assert_eq!(run.value(), Some(marker.repeat(2).as_str()));
        assert_eq!(run.character_lengths(), &[marker.len() as u8; 2]);
        assert!(run.word_starts().is_empty());
        assert!(!format!("{update:?}").contains(secret));

        let mut selection = *field.text_selection().unwrap();
        selection.anchor.character_index = 1;
        let (anchor, focus) = tree.text_selection(*id, selection, secret).unwrap();
        assert_eq!(anchor, "e\u{301}".len());
        assert_eq!(focus.offset, secret.len());
        assert!(tree.text_selection(*id, selection, "changed").is_none());
    }
}

#[test]
fn text_run_bounds_follow_the_editors_asymmetric_insets() {
    use xrack_runtime::Length;
    let text_system = xrack_renderer_wgpu::TextSystem::bundled_only();
    let mut editor = Node::new("LineEdit", Some("entry"));
    editor.write_input("text", "WW".to_owned());
    let text_bounds = |node: Node| {
        let scene = Rc::new(node);
        let frame = Rc::new(layout(&scene, Size::new(240.0, 80.0), &mut Text));
        let update = Projection::default()
            .update(
                &scene,
                &frame,
                &Interaction::default(),
                1.0,
                Some(&text_system),
            )
            .unwrap();
        update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::TextRun)
            .and_then(|(_, node)| node.bounds())
            .unwrap()
    };
    let uniform = text_bounds(editor.clone());
    editor.write_input("padding-top", Length(26.0));
    editor.write_input("padding-left", Length(28.0));
    let asymmetric = text_bounds(editor);
    assert_eq!(asymmetric.x0 - uniform.x0, 22.0);
    assert_eq!(asymmetric.y0 - uniform.y0, 10.0);
}

#[test]
fn password_projection_stays_masked_during_timed_echo() {
    use xrack_layout::{EditAction, EditSource, PasswordMask};
    use xrack_runtime::{Component, InputType};

    struct Editor(Node);
    impl Component for Editor {
        xrack_runtime::component_capabilities!(InputRouter);

        fn render(&self) -> Node {
            self.0.clone()
        }

        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
    }
    impl xrack_runtime::capabilities::InputRouter for Editor {
        fn edit_at(&mut self, _: &Node, _: &[usize], value: String) -> bool {
            self.0.write_input("text", value);
            true
        }
    }

    let mut field = Node::new("LineEdit", Some("passphrase"));
    field.write_input("input-type", InputType::Password);
    field.write_input("password-mask-delay", 1000_i64);
    let mut editor = Editor(field);
    let old_scene = editor.render();
    let size = Size::new(240.0, 40.0);
    let old_frame = layout(&old_scene, size, &mut Text);
    let mut input = Interaction::default();
    input.accessibility_focus(
        input
            .accessibility_target(&old_scene, &old_frame, &[])
            .unwrap(),
    );
    input.sync_editor(&old_scene);
    assert!(input.edit_text(
        &mut editor,
        &old_scene,
        EditAction::Insert("🔒"),
        EditSource::Keyboard,
        std::time::Instant::now()
    ));
    let scene = Rc::new(editor.render());
    let frame = Rc::new(layout(&scene, size, &mut Text));
    let visual = PasswordMask::for_editor(&scene, "🔒", input.displayed_editor(&scene, &[]));
    assert_eq!(visual.display(), "🔒");
    let update = Projection::default()
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    assert!(!format!("{update:?}").contains("🔒"));
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::TextRun && node.value() == Some("•"))
    );
}

#[test]
fn tab_widget_keeps_selected_page_children_when_its_header_scrolls_offscreen() {
    let mut tabs = Node::new("TabWidget", Some("tabs"));
    tabs.write_input("accessible-name", "Pages".to_owned());
    for index in 0..6 {
        let mut tab = Node::new("Tab", None);
        tab.write_input("title", format!("Page {index}"));
        if index == 0 {
            tab.push_child(button("editor", "Page editor", 0.0));
        }
        tabs.push_child(tab);
    }
    let scene = Rc::new(tabs);
    let size = Size::new(166.0, 160.0);
    let mut input = Interaction::default();
    let initial = xrack_layout::layout_with_input(&scene, size, &mut Text, &input);
    let scroll = initial.scroll_on(Orientation::Horizontal).unwrap();
    assert!(input.accessibility_scroll_to(
        &initial,
        &[],
        Orientation::Horizontal,
        scroll.max_offset
    ));
    let frame = Rc::new(xrack_layout::layout_with_input(
        &scene, size, &mut Text, &input,
    ));
    let header = frame.children[0].tab_header.unwrap();
    assert_eq!(frame.children[0].visible_window_bounds(header).width, 0.0);
    let tree = Projection::default()
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (_, tabs) = named(&tree, "Pages");
    assert_eq!(tabs.scroll_x_max(), Some(f64::from(scroll.max_offset)));
    assert!(tabs.supports_action(Action::ScrollLeft));
    let (_, editor) = named(&tree, "Page editor");
    assert_eq!(editor.role(), Role::Button);
    assert!(editor.bounds().unwrap().y0 >= 34.0);
}

#[test]
fn tab_close_affordances_are_named_and_route_to_their_own_tab() {
    let mut bar = Node::new("TabBar", Some("tab-strip"));
    bar.write_input("tabs-closable", true);
    for (name, enabled, closable) in [
        ("Pinned", true, false),
        ("Notes", true, true),
        ("Disabled", false, true),
    ] {
        let mut tab = Node::new("TabButton", None);
        tab.write_input("text", name.to_owned());
        tab.write_input("value", name.to_lowercase());
        tab.write_input("enabled", enabled);
        tab.write_input("closable", closable);
        bar.push_child(tab);
    }
    let scene = Rc::new(bar);
    let frame = Rc::new(layout(&scene, Size::new(400.0, 42.0), &mut Text));
    let input = Interaction::default();
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (id, close) = named(&update, "Close Notes");
    assert_eq!(close.role(), Role::Button);
    assert!(close.supports_action(Action::Click));
    let Some(Route::TabClose(target)) = projection.route(id) else {
        panic!("missing close route");
    };
    assert_eq!(target.path, [1]);
    let close = input.tab_close_action(&scene, &frame, &target).unwrap();
    assert_eq!(
        close.action,
        ControlAction::CloseTab(scene.tab_close(1).unwrap())
    );
    assert!(close.path.is_empty());

    let mut replaced = scene.as_ref().clone();
    replaced.children_mut()[1].write_input("value", "replacement".to_owned());
    let replacement_frame = layout(&replaced, Size::new(400.0, 42.0), &mut Text);
    assert!(
        input
            .tab_close_action(&replaced, &replacement_frame, &target)
            .is_none()
    );
    assert!(
        !named(&update, "Close Disabled")
            .1
            .supports_action(Action::Click)
    );
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.label() != Some("Close Pinned"))
    );
}

#[test]
fn ios_refresh_actions_keep_viewport_children_and_target_the_nearest_viewport() {
    let make_viewport = |id, label: &str, y, width, height, handle: &ViewportHandle| {
        let mut node = Node::new("ScrollView", Some(id));
        length(&mut node, "y", y);
        length(&mut node, "width", width);
        length(&mut node, "height", height);
        node.write_input("accessible-name", label.to_owned());
        node.write_input("pull-to-refresh", true);
        node.set_viewport_handle(handle);
        node
    };
    let outer_handle = ViewportHandle::default();
    let mut outer = make_viewport("outer", "Outer list", 0.0, 240.0, 190.0, &outer_handle);
    outer.push_child(button("outer-row", "Outer row", 0.0));
    let inner_handle = ViewportHandle::default();
    let mut inner = make_viewport("inner", "Inner list", 48.0, 200.0, 70.0, &inner_handle);
    inner.push_child(button("inner-row", "Inner row", 0.0));
    outer.push_child(inner);
    let mut root = Node::new("Window", None);
    root.push_child(outer);
    root.push_child(button("other", "Outside both lists", 242.0));
    let size = Size::new(420.0, 220.0);
    let input = Interaction::default();
    let mut projection = Projection::default();

    let expect_action = |projection: &Projection,
                         update: &TreeUpdate,
                         label: &str,
                         viewport: Option<&ViewportHandle>| {
        let (id, node) = named(update, label);
        assert_eq!(
            node.custom_actions()
                .iter()
                .any(|action| action.id == REFRESH_VIEWPORT_ACTION),
            viewport.is_some()
        );
        assert!(projection.refresh_owner(id) == viewport);
    };

    let idle = Rc::new(root.clone());
    let frame = Rc::new(layout(&idle, size, &mut Text));
    let update = projection
        .update_tree(&idle, &frame, &input, 1.0, None, true)
        .unwrap();
    expect_action(&projection, &update, "Outer list", None);
    expect_action(
        &projection,
        &update,
        "Outer row",
        idle.children[0].viewport_handle().as_ref(),
    );
    expect_action(
        &projection,
        &update,
        "Inner row",
        idle.children[0].children[1].viewport_handle().as_ref(),
    );
    expect_action(&projection, &update, "Outside both lists", None);
    assert_eq!(named(&update, "Outer list").1.children().len(), 2);

    root.children_mut()[0].children_mut()[1].write_input("refreshing", true);
    let busy = Rc::new(root);
    let frame = Rc::new(layout(&busy, size, &mut Text));
    let update = projection
        .update_tree(&busy, &frame, &input, 1.0, None, true)
        .unwrap();
    expect_action(
        &projection,
        &update,
        "Outer row",
        busy.children[0].viewport_handle().as_ref(),
    );
    expect_action(&projection, &update, "Inner row", None);
    assert!(named(&update, "Inner list").1.is_busy());
}

#[test]
fn ios_static_content_inherits_only_its_own_viewport_directions() {
    let mut window = Node::new("Window", None);
    let mut viewport = Node::new("ScrollView", Some("log"));
    length(&mut viewport, "width", 240.0);
    length(&mut viewport, "height", 100.0);
    length(&mut viewport, "content-height", 260.0);
    let mut heading = Node::new("Text", Some("log-heading"));
    heading.write_input("text", "Service notes".to_owned());
    let mut sibling = Node::new("Text", Some("outside"));
    length(&mut sibling, "y", 120.0);
    sibling.write_input("text", "Outside the viewport".to_owned());
    viewport.push_child(heading);
    window.extend_children([viewport, sibling]);
    let scene = Rc::new(window);
    let frame = Rc::new(layout(&scene, Size::new(280.0, 160.0), &mut Text));
    let mut projection = Projection::default();
    let tree = projection
        .update_tree(&scene, &frame, &Interaction::default(), 1.0, None, true)
        .unwrap();
    let static_text = |value| {
        tree.nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Label && node.value() == Some(value))
            .unwrap()
    };
    let (heading_id, heading) = static_text("Service notes");
    assert!(heading.supports_action(Action::ScrollDown));
    assert!(!heading.supports_action(Action::ScrollUp));
    assert!(!heading.supports_action(Action::Click));
    assert!(matches!(
        projection.route_for_action(*heading_id, Action::ScrollDown),
        Some(Route::Element {
            kind: ItemKind::ScrollView,
            ..
        })
    ));
    assert!(
        !static_text("Outside the viewport")
            .1
            .supports_action(Action::ScrollDown)
    );
}

#[test]
fn ios_pager_routes_each_direction_to_the_closest_available_owner() {
    let mut window = Node::new("Window", None);
    let mut pager = Node::new("SwipeView", Some("pager"));
    length(&mut pager, "width", 240.0);
    length(&mut pager, "height", 120.0);
    pager.write_input("accessible-name", "Inspection pages".to_owned());
    let mut viewport = Node::new("ScrollView", Some("viewport"));
    length(&mut viewport, "width", 240.0);
    length(&mut viewport, "height", 120.0);
    length(&mut viewport, "content-height", 240.0);
    viewport.push_child(button("details", "Details", 0.0));
    let mut end = button("end", "End of details", 0.0);
    length(&mut end, "y", 188.0);
    viewport.push_child(end);
    let mut first = Node::new("SwipePage", None);
    first.push_child(viewport);
    let mut hidden = Node::new("SwipePage", None);
    hidden.write_input("visible", false);
    let mut last = Node::new("SwipePage", None);
    last.push_child(button("done", "Done", 0.0));
    pager.extend_children([first, hidden, last]);
    window.push_child(pager);

    let check = |scene: Rc<Node>, forward| {
        let mut input = Interaction::default();
        let frame = |input: &Interaction| {
            Rc::new(xrack_layout::layout_with_input(
                &scene,
                Size::new(280.0, 160.0),
                &mut Text,
                input,
            ))
        };
        let initial = frame(&input);
        let mut projection = Projection::default();
        let update = projection
            .update_tree(&scene, &initial, &input, 1.0, None, true)
            .unwrap();
        let (_, pager) = named(&update, "Inspection pages");
        assert!(!pager.supports_action(Action::Focus));
        let (details, element) = named(&update, "Details");
        assert!(element.supports_action(Action::Click));
        assert!(element.supports_action(Action::ScrollDown));
        assert!(!element.supports_action(Action::ScrollUp));
        assert!(matches!(
            projection.route_for_action(details, Action::ScrollDown),
            Some(Route::Element {
                kind: ItemKind::ScrollView,
                ..
            })
        ));
        if forward != Action::ScrollDown {
            assert!(element.supports_action(forward));
            assert!(matches!(
                projection.route_for_action(details, forward),
                Some(Route::Element {
                    kind: ItemKind::SwipeView,
                    ..
                })
            ));
        }
        assert!(input.accessibility_scroll_to(&initial, &[0, 0, 0], Orientation::Vertical, 120.0,));
        let end = frame(&input);
        let update = projection
            .update_tree(&scene, &end, &input, 1.0, None, true)
            .unwrap();
        let (details, element) = named(&update, "End of details");
        assert!(element.supports_action(Action::ScrollUp));
        assert!(element.supports_action(forward));
        assert!(matches!(
            projection.route_for_action(details, forward),
            Some(Route::Element {
                kind: ItemKind::SwipeView,
                ..
            })
        ));
        assert_eq!(
            swipe_scroll_selection(forward, &scene.children[0], end.child_at(0).unwrap()),
            Some(2)
        );
    };

    check(Rc::new(window.clone()), Action::ScrollRight);
    let mut locked = window.clone();
    locked.children_mut()[0].write_input("interactive", false);
    let locked = Rc::new(locked);
    let frame = Rc::new(layout(&locked, Size::new(280.0, 160.0), &mut Text));
    let update = Projection::default()
        .update_tree(&locked, &frame, &Interaction::default(), 1.0, None, true)
        .unwrap();
    let (_, details) = named(&update, "Details");
    assert!(!details.supports_action(Action::ScrollRight));
    assert!(details.supports_action(Action::ScrollDown));

    let mut rtl = window.clone();
    rtl.children_mut()[0].write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    check(Rc::new(rtl), Action::ScrollLeft);
    window.children_mut()[0].write_input("orientation", Orientation::Vertical);
    check(Rc::new(window), Action::ScrollDown);
}

#[test]
fn ios_tab_headers_follow_the_display_direction_for_scrolling_and_moves() {
    use xrack_runtime::LayoutDirection;

    for (kind, axis, direction, forward, backward, movement) in [
        (
            "TabBar",
            Orientation::Horizontal,
            LayoutDirection::LeftToRight,
            Action::ScrollRight,
            Action::ScrollLeft,
            NavigationKey::Right,
        ),
        (
            "TabBar",
            Orientation::Horizontal,
            LayoutDirection::RightToLeft,
            Action::ScrollLeft,
            Action::ScrollRight,
            NavigationKey::Left,
        ),
        (
            "TabWidget",
            Orientation::Vertical,
            LayoutDirection::LeftToRight,
            Action::ScrollDown,
            Action::ScrollUp,
            NavigationKey::Down,
        ),
    ] {
        let mut strip = Node::new(kind, Some("pages"));
        strip.write_input("orientation", axis);
        strip.write_input("layout-direction", direction);
        strip.write_input("tabs-closable", true);
        strip.write_input("reorderable", true);
        let model = VecModel::from(vec![0_i64, 1, 2, 3, 4]);
        strip.snapshot_group_options(&model);
        for index in 0..5 {
            let widget = kind == "TabWidget";
            let mut tab = Node::new(if widget { "Tab" } else { "TabButton" }, None);
            length(&mut tab, "width", 84.0);
            tab.set_row_key(model.row_key(index));
            if index == 1 {
                tab.write_input("enabled", false);
            }
            tab.write_input(
                if widget { "title" } else { "text" },
                format!("Page {index}"),
            );
            if index == 0 && widget {
                tab.push_child(button("page", "Page action", 0.0));
            }
            strip.push_child(tab);
        }
        let scene = Rc::new(strip);
        let mut input = Interaction::default();
        let size = Size::new(178.0, 98.0);
        let frame = Rc::new(xrack_layout::layout_with_input(
            &scene, size, &mut Text, &input,
        ));
        let mut projection = Projection::default();
        let tree = projection
            .update_tree(&scene, &frame, &input, 2.0, None, true)
            .unwrap();
        let (tab_id, tab) = named(&tree, "Page 0");
        let (close_id, close) = named(&tree, "Close Page 0");
        let expected = TAB_MOVE_ACTIONS
            .iter()
            .find(|action| action.1 == movement)
            .unwrap();
        assert_eq!(tab.custom_actions().len(), 1);
        assert_eq!(tab.custom_actions()[0].description.as_str(), expected.2);
        assert!(close.custom_actions().is_empty());
        let Some(Route::Element { target, .. }) = projection.route(tab_id) else {
            panic!("missing tab route");
        };
        let action = input
            .tab_move_target(&scene, &frame, &target, movement)
            .flatten()
            .unwrap();
        let ControlAction::MoveTab(movement) = action.action else {
            panic!("expected move to an enabled tab");
        };
        assert_eq!((movement.from, movement.to), (0, 2));
        for (id, node) in [(tab_id, tab), (close_id, close)] {
            assert!(node.supports_action(forward));
            assert!(!node.supports_action(backward));
            assert!(matches!(projection.route_for_action(id, forward),
                Some(Route::Element { target, .. }) if target.path.is_empty()));
        }
        assert!(
            matches!(projection.route_for_action(close_id, Action::Click),
            Some(Route::TabClose(target)) if target.path == [0])
        );
        let scroll = frame.scroll_on(axis).unwrap();
        let view = frame.scroll_viewport(axis).intersect(frame.clip);
        let page = match axis {
            Orientation::Horizontal => view.width,
            Orientation::Vertical => view.height,
        };
        let (expected, end) =
            if axis == Orientation::Horizontal && direction == LayoutDirection::RightToLeft {
                ((scroll.offset - page).max(0.0), 0.0)
            } else {
                (
                    (scroll.offset + page).min(scroll.max_offset),
                    scroll.max_offset,
                )
            };
        assert_eq!(
            requested_scroll(forward, None, &scene, &frame, 2.0)
                [usize::from(axis == Orientation::Vertical)],
            Some(expected)
        );

        assert!(input.accessibility_scroll_to(&frame, &[], axis, end));
        let frame = Rc::new(xrack_layout::layout_with_input(
            &scene, size, &mut Text, &input,
        ));
        let tree = projection
            .update_tree(&scene, &frame, &input, 2.0, None, true)
            .unwrap();
        let (_, last) = named(&tree, "Page 4");
        assert!(last.supports_action(backward));
        assert!(!last.supports_action(forward));
        if kind == "TabWidget" {
            let (_, button) = named(&tree, "Page action");
            assert!(button.supports_action(Action::Click));
            assert!(!button.supports_action(backward));
        }
    }
}

#[test]
fn tab_bar_reports_the_selected_tab_and_the_overflow_range() {
    let mut bar = Node::new("TabBar", Some("tabs"));
    bar.write_input("accessible-name", "Pages".to_owned());
    for (name, enabled) in [("Overview", true), ("Disabled", false), ("Details", true)] {
        let mut tab = Node::new("TabButton", None);
        length(&mut tab, "width", 80.0);
        tab.write_input("text", name.to_owned());
        tab.write_input("enabled", enabled);
        let mut content = Node::new("ButtonContent", None);
        content.push_child(button("decoration", "Decorative badge", 0.0));
        tab.push_child(content);
        bar.push_child(tab);
    }
    let scene = Rc::new(bar);
    let frame = Rc::new(layout(&scene, Size::new(160.0, 40.0), &mut Text));
    let input = Interaction::default();
    let update = Projection::default()
        .update(&scene, &frame, &input, 1.0, None)
        .unwrap();
    let (_, tabs) = named(&update, "Pages");
    assert_eq!(tabs.role(), Role::TabList);
    assert_eq!(tabs.children().len(), 2);
    assert_eq!(tabs.scroll_x_max(), Some(80.0));
    assert!(tabs.supports_action(Action::ScrollRight));
    let (_, overview) = named(&update, "Overview");
    assert_eq!(overview.role(), Role::Tab);
    assert_eq!(overview.is_selected(), Some(true));
    assert!(overview.supports_action(Action::Click));
    assert!(overview.children().is_empty());
    let (_, disabled) = named(&update, "Disabled");
    assert_eq!(disabled.is_selected(), Some(false));
    assert!(!disabled.supports_action(Action::Click));

    let mut mirrored = scene.as_ref().clone();
    mirrored.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    let mirrored = Rc::new(mirrored);
    let frame = Rc::new(layout(&mirrored, Size::new(160.0, 40.0), &mut Text));
    let update = Projection::default()
        .update(&mirrored, &frame, &input, 1.0, None)
        .unwrap();
    let (_, tabs) = named(&update, "Pages");
    assert_eq!(tabs.scroll_x(), Some(80.0));
    assert!(tabs.supports_action(Action::ScrollLeft));
    let (_, overview) = named(&update, "Overview");
    assert_eq!(overview.is_selected(), Some(true));
    assert_eq!(overview.bounds().unwrap().x0, 80.0);
    assert_eq!(overview.bounds().unwrap().x1, 160.0);
}

#[test]
fn accessibility_keeps_the_opted_in_selection_on_an_unfocused_editor() {
    let text = "e\u{301}clair";
    let mut editor = Node::new("TextArea", Some("editor"));
    length(&mut editor, "width", 170.0);
    length(&mut editor, "height", 60.0);
    editor.write_input("accessible-name", "Editor".to_owned());
    editor.write_input("text", text.to_owned());
    editor.write_input("persistent-selection", true);
    let mut button = Node::new("Button", Some("toolbar"));
    length(&mut button, "y", 72.0);
    button.write_input("text", "Toolbar".to_owned());
    let mut root = Node::new("Window", None);
    root.set_children(vec![editor, button]);
    let scene = Rc::new(root);
    let frame = Rc::new(layout(&scene, Size::new(200.0, 150.0), &mut Text));
    let mut input = Interaction::default();
    for path in [[0], [1]] {
        input.accessibility_focus(input.accessibility_target(&scene, &frame, &path).unwrap());
        input.sync_editor(&scene);
        if path == [0] {
            input
                .editor
                .as_mut()
                .unwrap()
                .set_selection(text, 3, TextPosition::default());
        }
    }
    let mut tree = Projection::default();
    let update = tree.update(&scene, &frame, &input, 1.0, None).unwrap();
    let (editor_id, editor) = named(&update, "Editor");
    let (button_id, _) = named(&update, "Toolbar");
    assert_eq!(update.focus, button_id);
    let selection = editor.text_selection().unwrap();
    assert_eq!(
        tree.text_selection(editor_id, *selection, text),
        Some((3, TextPosition::default()))
    );
}

#[test]
fn publishes_directional_selection_and_rejects_foreign_or_stale_text_ranges() {
    let value = "A👩🏽‍💻\r\n中e\u{301}\n";
    let mut editor = Node::new("TextEdit", Some("notes"));
    length(&mut editor, "width", 140.0);
    length(&mut editor, "height", 80.0);
    editor.write_input("accessible-name", "Notes".to_owned());
    editor.write_input("text", value.to_owned());
    editor.write_input("read-only", true);
    let mut other = Node::new("LineEdit", Some("other"));
    length(&mut other, "y", 88.0);
    other.write_input("accessible-name", "Other".to_owned());
    other.write_input("placeholder-text", "Placeholder".to_owned());
    let mut root = Node::new("Window", None);
    root.set_children(vec![editor, other]);
    let scene = Rc::new(root);
    let frame = Rc::new(layout(&scene, Size::new(180.0, 150.0), &mut Text));
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &frame, &[0]).unwrap();
    input.accessibility_focus(target);
    input.sync_editor(&scene);
    let mut tree = Projection::default();
    let update = tree.update(&scene, &frame, &input, 1.0, None).unwrap();
    let (field, node) = named(&update, "Notes");
    let [first, second, last] = node.children() else {
        panic!("expected three text lines")
    };
    let [first, second, last] = [*first, *second, *last];
    let (_, other) = named(&update, "Other");
    let other_run = other.children()[0];
    let run = |id| {
        &update
            .nodes
            .iter()
            .find(|(node_id, _)| *node_id == id)
            .unwrap()
            .1
    };
    assert_eq!(run(first).value(), Some("A👩🏽‍💻\r\n"));
    assert_eq!(run(first).character_lengths(), &[1, "👩🏽‍💻".len() as u8, 2]);
    assert_eq!(run(second).character_lengths(), &[3, 3, 1]);
    assert_eq!(run(last).value(), Some(""));
    assert_eq!(run(other_run).value(), Some(""));
    assert!(node.supports_action(Action::SetTextSelection));
    assert!(!node.supports_action(Action::SetValue));

    let anchor = value.len();
    let focus = TextPosition {
        offset: 1,
        trailing: false,
    };
    input
        .editor
        .as_mut()
        .unwrap()
        .set_selection(value, anchor, focus);
    let changed = tree.update(&scene, &frame, &input, 1.0, None).unwrap();
    let (_, updated) = named(&changed, "Notes");
    let selection = *updated.text_selection().unwrap();
    assert_eq!(selection.anchor.node, last);
    assert_eq!(selection.focus.node, first);
    assert_eq!(
        tree.text_selection(field, selection, value),
        Some((anchor, focus))
    );
    assert!(tree.text_selection(field, selection, "changed").is_none());
    let mut invalid = selection;
    invalid.focus.character_index = 4;
    assert!(tree.text_selection(field, invalid, value).is_none());
    invalid.focus.node = other_run;
    invalid.focus.character_index = 0;
    assert!(tree.text_selection(field, invalid, value).is_none());
    assert!(tree.update(&scene, &frame, &input, 1.0, None).is_none());

    input
        .editor
        .as_mut()
        .unwrap()
        .set_preedit("输入中".into(), None);
    let composing = tree.update(&scene, &frame, &input, 1.0, None).unwrap();
    let (_, node) = named(&composing, "Notes");
    assert_eq!(node.value(), Some(value));
    assert!(!node.supports_action(Action::SetTextSelection));
}

#[test]
fn changing_monitor_scale_only_reprojects_the_moved_window() {
    let mut root = Node::new("Window", None);
    root.push_child(button("main", "Save", 10.0));
    let scene = Rc::new(root);
    let frame = Rc::new(layout(&scene, Size::new(400., 260.), &mut Text));
    let input = Interaction::default();
    let mut moved = Projection::default();
    let mut other = Projection::default();
    let first = moved.update(&scene, &frame, &input, 1., None).unwrap();
    let (id, _) = named(&first, "Save");
    other.update(&scene, &frame, &input, 2., None).unwrap();
    for scale in [1.25, 2., 1.5, 1.] {
        let update = moved.update(&scene, &frame, &input, scale, None).unwrap();
        let (now, button) = named(&update, "Save");
        assert_eq!(id, now);
        assert_eq!(
            button.bounds(),
            Some(accesskit::Rect::new(
                10. * scale,
                0.,
                110. * scale,
                32. * scale
            ))
        );
        assert!(other.update(&scene, &frame, &input, 2., None).is_none());
    }
}

#[test]
fn projects_physical_bounds_and_focus_and_excludes_modal_background() {
    let viewport = Size::new(400.0, 260.0);
    let mut root = Node::new("Window", None);
    let main = button("main", "Save", 10.0);
    let mut disabled = button("disabled", "Disabled", 130.0);
    disabled.write_input("enabled", false);
    root.set_children(vec![main, disabled]);
    let mut scene = Rc::new(root);
    let first_layout = Rc::new(layout(&scene, viewport, &mut Text));
    let mut input = Interaction::default();
    let mut tree = Projection::default();
    let update = tree
        .update(&scene, &first_layout, &input, 2.0, None)
        .unwrap();
    let (save, node) = named(&update, "Save");
    assert_eq!(node.role(), Role::Button);
    assert_eq!(
        node.bounds(),
        Some(accesskit::Rect::new(20.0, 0.0, 220.0, 64.0))
    );
    assert!(node.supports_action(Action::Click));
    let (_, disabled) = named(&update, "Disabled");
    assert!(disabled.is_disabled());
    assert!(!disabled.supports_action(Action::Click));
    assert!(
        tree.update(&scene, &first_layout, &input, 2.0, None)
            .is_none()
    );

    let target = input
        .accessibility_target(&scene, &first_layout, &[0])
        .unwrap();
    input.accessibility_focus(target);
    assert_eq!(
        tree.update(&scene, &first_layout, &input, 2.0, None)
            .unwrap()
            .focus,
        save
    );

    let mut modal = Node::new("Dialog", Some("modal"));
    modal.write_input("open", true);
    modal.write_input("title", "Confirm");
    modal.push_child(button("ok", "OK", 0.0));
    Rc::make_mut(&mut scene).push_child(modal);
    let new_layout = Rc::new(layout(&scene, viewport, &mut Text));
    input.reconcile(&scene, &new_layout);
    let update = tree.update(&scene, &new_layout, &input, 2.0, None).unwrap();
    assert!(named(&update, "Confirm").1.is_modal());
    assert_eq!(update.focus, named(&update, "OK").0);
    assert!(tree.route(save).is_none());
    assert!(
        input
            .accessibility_target(&scene, &new_layout, &[0])
            .is_none()
    );
}

#[test]
fn visible_model_rows_keep_identity_when_reordered() {
    let model = VecModel::from(vec!["Alpha", "Beta"]);
    let make_row = |index, label| {
        let mut row = Node::new("ListRow", None);
        row.set_row_key(model.row_key(index));
        row.push_child(button("row-button", label, 0.0));
        row
    };
    let mut view = Node::new("ListView", Some("list"));
    length(&mut view, "row-height", 42.0);
    view.list_view_mut().metrics = Some(ListMetrics {
        row_count: 2,
        first_row: 0,
    });
    view.set_children(vec![make_row(0, "Alpha"), make_row(1, "Beta")]);
    let mut scene = Rc::new(view);
    let viewport = Size::new(200.0, 130.0);
    let initial_layout = Rc::new(layout(&scene, viewport, &mut Text));
    let input = Interaction::default();
    let mut tree = Projection::default();
    let update = tree
        .update(&scene, &initial_layout, &input, 1.0, None)
        .unwrap();
    let first = named(&update, "Alpha").0;
    let second = named(&update, "Beta").0;
    Rc::make_mut(&mut scene).children_mut().swap(0, 1);
    let current_layout = Rc::new(layout(&scene, viewport, &mut Text));
    let update = tree
        .update(&scene, &current_layout, &input, 1.0, None)
        .unwrap();
    assert_eq!(named(&update, "Alpha").0, first);
    assert_eq!(named(&update, "Beta").0, second);
    assert!(
        matches!(tree.route(first), Some(Route::Element { target, .. }) if target.path == [1, 0])
    );
}

#[test]
fn nonexclusive_group_members_and_a_mixed_master_keep_their_accessible_roles() {
    let mut scene = Node::new("Window", None);
    for (index, name, kind) in [
        (0, "All options", "CheckBox"),
        (1, "Assets", "CheckBox"),
        (2, "Background", "Switch"),
    ] {
        let mut node = Node::new(kind, None);
        length(&mut node, "y", f64::from(index) * 40.0);
        length(&mut node, "height", 34.0);
        node.write_input("text", name.to_owned());
        if index == 0 {
            node.write_input("check-state", CheckState::PartiallyChecked);
        } else {
            node.write_input("checked", index == 1);
        }
        scene.push_child(node);
    }
    xrack_runtime::bind_check_group(
        &mut scene,
        "options",
        "Export options".into(),
        &[&[1], &[2]],
        true,
    );
    let scene = Rc::new(scene);
    let layout = Rc::new(layout(&scene, Size::new(350.0, 140.0), &mut Text));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &layout, &Interaction::default(), 1.0, None)
        .unwrap();
    let (group, group_node) = named(&update, "Export options");
    assert_eq!(group_node.role(), Role::Group);
    let (_, master) = named(&update, "All options");
    assert_eq!(master.role(), Role::CheckBox);
    assert_eq!(master.toggled(), Some(Toggled::Mixed));
    assert_eq!(master.member_of(), None);
    let (_, assets) = named(&update, "Assets");
    let (_, background) = named(&update, "Background");
    assert_eq!(assets.member_of(), Some(group));
    assert_eq!(background.member_of(), Some(group));
    assert_eq!(assets.toggled(), Some(Toggled::True));
    assert_eq!(background.toggled(), Some(Toggled::False));
}

#[test]
fn radio_group_announces_its_title_and_keeps_an_explicit_accessible_name() {
    let mut root = Node::new("Window", None);
    let mut group = Node::new("RadioGroup", Some("options"));
    group.write_input("title", "Rendering quality".to_owned());
    let mut option = Node::new("RadioButton", None);
    option.write_input("text", "High".to_owned());
    group.push_child(option);
    root.push_child(group);
    let input = Interaction::default();
    let mut projection = Projection::default();
    for accessible_name in [None, Some("Graphics quality")] {
        if let Some(name) = accessible_name {
            root.children_mut()[0].write_input("accessible-name", name.to_owned());
        }
        let scene = Rc::new(root.clone());
        let layout = Rc::new(layout(&scene, Size::new(200.0, 130.0), &mut Text));
        let update = projection
            .update(&scene, &layout, &input, 1.0, None)
            .unwrap();
        let (_, group) = named(&update, accessible_name.unwrap_or("Rendering quality"));
        assert_eq!(group.role(), Role::RadioGroup);
        let (id, radio) = named(&update, "High");
        assert!(group.children().contains(&id));
        assert_eq!(radio.role(), Role::RadioButton);
        assert!(radio.supports_action(Action::Click));
    }
}

#[test]
fn attached_radio_groups_publish_membership_without_reparenting_controls() {
    use xrack_runtime::{ButtonGroupSelection, bind_button_group};

    let mut root = Node::new("Window", None);
    for (index, name) in ["Left group", "Right group"].into_iter().enumerate() {
        let mut component = Node::new("Rectangle", None);
        length(&mut component, "x", (index * 160) as f64);
        length(&mut component, "width", 150.0);
        length(&mut component, "height", 100.0);
        for (row, label) in ["One", "Two"].into_iter().enumerate() {
            let kind = if row == 0 {
                "RadioButton"
            } else {
                "ToolButton"
            };
            let mut radio = Node::new(kind, None);
            length(&mut radio, "y", (row * 40) as f64);
            length(&mut radio, "height", 34.0);
            radio.write_input("text", format!("{name} {label}"));
            component.push_child(radio);
        }
        bind_button_group(
            &mut component,
            "options",
            name.into(),
            &[&[0], &[1]],
            ButtonGroupSelection::Index(index as i64),
            index == 0,
        );
        root.push_child(component);
    }
    let scene = Rc::new(root);
    let layout = Rc::new(layout(&scene, Size::new(350.0, 130.0), &mut Text));
    let mut projection = Projection::default();
    let update = projection
        .update(&scene, &layout, &Interaction::default(), 1.0, None)
        .unwrap();
    let (left, group) = named(&update, "Left group");
    let (right, disabled) = named(&update, "Right group");
    assert_eq!(group.role(), Role::RadioGroup);
    assert_ne!(left, right);
    assert!(disabled.is_disabled());
    assert_eq!(named(&update, "Left group One").1.member_of(), Some(left));
    assert_eq!(named(&update, "Left group Two").1.member_of(), Some(left));
    assert_eq!(named(&update, "Left group Two").1.role(), Role::RadioButton);
    assert_eq!(named(&update, "Right group Two").1.member_of(), Some(right));
    assert_eq!(
        named(&update, "Left group One").1.toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        named(&update, "Right group One").1.toggled(),
        Some(Toggled::False)
    );
}

#[test]
fn combo_accessibility_keeps_identity_when_a_row_becomes_disabled() {
    let source = VecModel::from(vec![
        ("Online".to_owned(), true),
        ("Archive".to_owned(), true),
    ]);
    let items = xrack_runtime::ComboItems::with_enabled(
        source.clone(),
        |row| &row.0,
        |row| row.0.clone().into(),
        |row| row.1,
    );
    let scene = || {
        let mut root = Node::new("Window", None);
        let mut combo = Node::new("ComboBox", Some("choice"));
        length(&mut combo, "width", 150.0);
        length(&mut combo, "height", 36.0);
        combo.set_choice_snapshot(items.snapshot(0, None));
        root.push_child(combo);
        Rc::new(root)
    };
    let before = scene();
    let layout = Rc::new(layout(&before, Size::new(240.0, 160.0), &mut Text));
    let mut input = Interaction::default();
    let target = input.accessibility_target(&before, &layout, &[0]).unwrap();
    assert!(input.open_choice(&before, &layout, target));
    input.choice_key(&before, &layout, ChoiceKey::End);
    let mut tree = Projection::default();
    let update = tree.update(&before, &layout, &input, 1.0, None).unwrap();
    let (id, option) = named(&update, "Archive");
    assert_eq!(update.focus, id);
    assert!(option.supports_action(Action::Click));
    assert!(source.set_row(1, ("Archive".to_owned(), false)));
    let after = scene();
    input.reconcile(&after, &layout);
    let update = tree.update(&after, &layout, &input, 1.0, None).unwrap();
    let (current, option) = named(&update, "Archive");
    assert_eq!(id, current);
    assert_ne!(update.focus, id);
    assert!(option.is_disabled());
    assert!(!option.supports_action(Action::Click));
    assert!(tree.route(id).is_none());
}

#[test]
fn ios_choice_paging_keeps_reading_focus_and_rejects_old_popup_ids() {
    let rows = VecModel::from(
        (0..9)
            .map(|index| (format!("Option {index}"), !(3..6).contains(&index)))
            .collect::<Vec<_>>(),
    );
    let model = xrack_runtime::ComboItems::with_enabled(
        rows,
        |row| &row.0,
        |row| row.0.clone().into(),
        |row| row.1,
    );
    let mut window = Node::new("Window", None);
    let mut choice = Node::new("ComboBox", Some("choice"));
    length(&mut choice, "width", 150.0);
    length(&mut choice, "height", 36.0);
    choice.set_choice_snapshot(model.snapshot(0, None));
    let mut style = Node::new("ComboPopup", None);
    length(&mut style, "row-height", 32.0);
    length(&mut style, "max-height", 96.0);
    choice.push_child(style);
    window.push_child(choice);
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(240.0, 220.0), &mut Text));
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &layout, &[0]).unwrap();
    assert!(input.open_choice(&scene, &layout, target.clone()));
    let mut tree = Projection::default();
    let update = |tree: &mut Projection, input: &Interaction| {
        tree.update_tree(&scene, &layout, input, 1.0, None, true)
            .unwrap()
    };
    let first_page = update(&mut tree, &input);
    let (first, option) = named(&first_page, "Option 0");
    assert_eq!(first_page.focus, first);
    assert!(!option.supports_action(Action::ScrollUp));
    assert!(option.supports_action(Action::ScrollDown));

    assert!(input.choice_page(&scene, &layout, false));
    let locked_page = update(&mut tree, &input);
    let (locked, option) = named(&locked_page, "Option 3");
    assert_eq!(locked_page.focus, locked);
    assert!(option.is_disabled());
    assert!(option.supports_action(Action::ScrollUp));
    assert!(option.supports_action(Action::ScrollDown));
    assert!(!option.supports_action(Action::Click));
    assert_eq!(option.position_in_set(), Some(3));
    assert_eq!(option.size_of_set(), Some(9));
    assert_eq!(input.focused.as_ref(), Some(&target));
    assert!(
        input
            .choice_key(&scene, &layout, ChoiceKey::Accept)
            .is_none()
    );

    assert!(input.choice_page(&scene, &layout, false));
    let last_page = update(&mut tree, &input);
    let (next, option) = named(&last_page, "Option 6");
    assert_eq!(last_page.focus, next);
    assert!(option.supports_action(Action::Click));
    assert!(!option.supports_action(Action::ScrollDown));

    assert!(input.open_choice(&scene, &layout, target.clone()));
    let reopened = update(&mut tree, &input);
    let (old, _) = named(&reopened, "Option 0");
    assert!(input.open_choice(&scene, &layout, target));
    let reopened = update(&mut tree, &input);
    let (current, _) = named(&reopened, "Option 0");
    assert_ne!(old, current);
    assert!(tree.route(old).is_none());
}

#[test]
fn combo_popup_exposes_visible_options_and_highlighted_focus() {
    let mut root = Node::new("Window", None);
    let mut combo = Node::new("ComboBox", Some("choice"));
    length(&mut combo, "width", 150.0);
    length(&mut combo, "height", 36.0);
    combo.write_input("accessible-name", "Workspace");
    combo.write_input("model", vec!["Alpha".to_owned(), "Beta".to_owned()]);
    let mut indicator = Node::new("ComboIndicator", None);
    length(&mut indicator, "width", 44.0);
    let mut artwork = Node::new("Label", None);
    artwork.write_input("text", "Dropdown artwork".to_owned());
    indicator.push_child(artwork);
    combo.push_child(indicator);
    let mut content = Node::new("ComboContent", None);
    let mut heading = Node::new("Label", None);
    heading.write_input("text", "Custom selection label".to_owned());
    content.push_child(heading);
    combo.push_child(content);
    let mut style = Node::new("ComboPopup", None);
    length(&mut style, "row-height", 36.0);
    length(&mut style, "padding", 6.0);
    combo.push_child(style);
    root.push_child(combo);
    let scene = Rc::new(root);
    let layout = Rc::new(layout(&scene, Size::new(240.0, 160.0), &mut Text));
    let mut input = Interaction::default();
    let target = input.accessibility_target(&scene, &layout, &[0]).unwrap();
    assert!(input.open_choice(&scene, &layout, target));
    let mut tree = Projection::default();
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    let (_, combo) = named(&update, "Workspace");
    assert_eq!(combo.role(), Role::ComboBox);
    assert_eq!(combo.value(), Some("Alpha"));
    assert_eq!(combo.controls().len(), 1);
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.label() != Some("Dropdown artwork")
                && node.value() != Some("Custom selection label"))
    );
    let (alpha, option) = named(&update, "Alpha");
    assert_eq!(option.role(), Role::ListBoxOption);
    let accessible = option.bounds().unwrap();
    assert_eq!(
        (accessible.x0, accessible.y0, accessible.y1),
        (6.0, 42.0, 78.0)
    );
    assert_eq!(update.focus, alpha);
    assert!(
        matches!(tree.route(alpha), Some(Route::Choice { index: 0, value, .. }) if value == "Alpha")
    );
    input.choice_key(&scene, &layout, ChoiceKey::Down);
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    assert_eq!(update.focus, named(&update, "Beta").0);
}

#[test]
fn ios_text_edit_actions_follow_focus_selection_and_composition() {
    let mut window = Node::new("Window", None);
    for (index, label) in ["Document", "Read only", "Passcode"]
        .into_iter()
        .enumerate()
    {
        let mut entry = Node::new("LineEdit", None);
        length(&mut entry, "y", index as f64 * 48.0);
        length(&mut entry, "width", 180.0);
        length(&mut entry, "height", 36.0);
        entry.write_input("accessible-name", label.to_owned());
        entry.write_input("text", "A🧪B".to_owned());
        if index == 1 {
            entry.write_input("read-only", true);
        }
        if index == 2 {
            entry.write_input("input-type", InputType::Password);
        }
        window.push_child(entry);
    }
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(240.0, 200.0), &mut Text));
    let mut input = Interaction::default();
    let mut tree = Projection::default();
    let actions = |tree: &mut Projection, input: &Interaction, label| {
        let update = tree
            .update_tree(&scene, &layout, input, 1.0, None, true)
            .unwrap();
        named(&update, label)
            .1
            .custom_actions()
            .iter()
            .map(|action| action.description.clone())
            .collect::<Vec<_>>()
    };
    assert!(actions(&mut tree, &input, "Document").is_empty());
    let target = input.accessibility_target(&scene, &layout, &[0]).unwrap();
    input.focus_target(&scene, &layout, target);
    input.sync_editor(&scene);
    assert_eq!(
        actions(&mut tree, &input, "Document"),
        ["Select All", "Paste"]
    );
    input.apply_text_selection(&scene, TextCommand::SelectAll);
    assert_eq!(
        actions(&mut tree, &input, "Document"),
        ["Copy", "Cut", "Paste"]
    );
    assert!(input.begin_text_composition(&scene, 1));
    assert!(input.editor.as_ref().unwrap().preedit.is_empty());
    assert!(actions(&mut tree, &input, "Document").is_empty());

    let target = input.accessibility_target(&scene, &layout, &[1]).unwrap();
    input.focus_target(&scene, &layout, target);
    input.sync_editor(&scene);
    input.apply_text_selection(&scene, TextCommand::SelectAll);
    assert_eq!(actions(&mut tree, &input, "Read only"), ["Copy"]);

    let target = input.accessibility_target(&scene, &layout, &[2]).unwrap();
    input.focus_target(&scene, &layout, target);
    input.sync_editor(&scene);
    input.apply_text_selection(&scene, TextCommand::SelectAll);
    assert_eq!(actions(&mut tree, &input, "Passcode"), ["Paste"]);
}

#[test]
fn editor_context_menu_publishes_actions_and_expires_its_accessibility_session() {
    let mut root = Node::new("Window", None);
    let mut entry = Node::new("LineEdit", Some("entry"));
    length(&mut entry, "width", 180.0);
    length(&mut entry, "height", 36.0);
    entry.write_input("accessible-name", "Document");
    entry.write_input("text", "initial value");
    root.push_child(entry);
    let scene = Rc::new(root);
    let layout = Rc::new(layout(&scene, Size::new(420.0, 280.0), &mut Text));
    let mut input = Interaction::default();
    let trigger = input.accessibility_target(&scene, &layout, &[0]).unwrap();
    input.accessibility_focus(trigger.clone());
    let mut tree = Projection::default();
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    assert!(
        named(&update, "Document")
            .1
            .supports_action(Action::ShowContextMenu)
    );
    assert!(input.open_context_menu(&scene, &layout, true));
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    assert_eq!(named(&update, "Text editing").1.role(), Role::Menu);
    assert!(named(&update, "Copy").1.is_disabled());
    let old_id = named(&update, "Select All").0;
    let Some(Route::MenuEntry { entry, .. }) = tree.route(old_id) else {
        panic!("editor menu action");
    };
    let action = input
        .accessibility_menu_entry(&scene, &layout, &trigger, &entry, true)
        .unwrap();
    assert_eq!(action.path, [0]);
    assert_eq!(
        action.action,
        ControlAction::TextCommand(xrack_runtime::TextCommand::SelectAll)
    );
    input.apply_text_selection(&scene, xrack_runtime::TextCommand::SelectAll);
    assert!(input.open_context_menu(&scene, &layout, true));
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    assert!(named(&update, "Copy").1.supports_action(Action::Click));
    assert_ne!(named(&update, "Select All").0, old_id);
    assert!(tree.route(old_id).is_none());
    assert!(
        input
            .accessibility_menu_entry(&scene, &layout, &trigger, &entry, true)
            .is_none()
    );
}

#[test]
fn ios_menu_paging_routes_disabled_rows_and_keeps_the_visible_page() {
    let mut menu = Node::new("Menu", None);
    menu.write_input("title", "Commands".to_owned());
    for index in 0..12 {
        let mut row = Node::new("MenuItem", None);
        row.write_input("text", format!("Row {index}"));
        row.write_input("enabled", index == 0 || index == 11);
        menu.push_child(row);
    }
    let mut bar = Node::new("MenuBar", None);
    length(&mut bar, "width", 280.0);
    length(&mut bar, "height", 30.0);
    bar.push_child(menu);
    let mut window = Node::new("Window", None);
    window.push_child(bar);
    let scene = Rc::new(window);
    let layout = Rc::new(layout(&scene, Size::new(300.0, 120.0), &mut Text));
    let mut input = Interaction::default();
    let trigger = input
        .accessibility_target(&scene, &layout, &[0, 0])
        .unwrap();
    assert!(input.open_menu_bar(&scene, &layout, trigger.clone()));
    let mut projection = Projection::default();
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let (disabled, row) = named(&update, "Row 1");
    assert!(row.is_disabled());
    assert!(!row.supports_action(Action::Click));
    assert!(row.supports_action(Action::ScrollDown));
    assert!(!row.supports_action(Action::ScrollUp));
    let Some(Route::MenuPanel { path, session, .. }) =
        projection.route_for_action(disabled, Action::ScrollDown)
    else {
        panic!("missing menu page route");
    };
    assert!(input.accessibility_menu_page(&scene, &layout, &trigger, &path, session, false));
    input.reconcile(&scene, &layout);
    let menus = input.menu_panels(&scene, &layout);
    assert_eq!(menus[0].visible_range(), 4..8);
    assert!(menus[0].highlighted.is_none());
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    assert!(
        projection
            .route_for_action(disabled, Action::ScrollDown)
            .is_none()
    );
    let (middle, _) = named(&update, "Row 4");
    assert!(matches!(
        projection.route_for_action(middle, Action::ScrollDown),
        Some(Route::MenuPanel { .. })
    ));

    assert!(input.accessibility_menu_page(&scene, &layout, &trigger, &path, session, false));
    let update = projection
        .update_tree(&scene, &layout, &input, 1.0, None, true)
        .unwrap();
    let (last, row) = named(&update, "Row 11");
    assert_eq!(update.focus, last);
    assert!(!row.supports_action(Action::ScrollDown));
    assert!(row.supports_action(Action::ScrollUp));
}

#[test]
fn menu_popup_exposes_nested_items_and_rejects_replaced_rows() {
    let mut root = Node::new("Window", None);
    root.write_input(
        "layout-direction",
        xrack_runtime::LayoutDirection::RightToLeft,
    );
    let mut bar = Node::new("MenuBar", None);
    length(&mut bar, "width", 420.0);
    let mut file = Node::new("Menu", Some("file"));
    file.write_input("title", "File");
    let mut disabled = Node::new("MenuItem", None);
    disabled.write_input("text", "Import");
    disabled.write_input("enabled", false);
    let mut export = Node::new("Menu", None);
    export.write_input("title", "Export");
    let mut png = Node::new("MenuItem", None);
    png.write_input("text", "PNG");
    export.push_child(png);
    file.set_children(vec![disabled, export]);
    bar.push_child(file);
    root.push_child(bar);
    let mut scene = Rc::new(root);
    let layout = Rc::new(layout(&scene, Size::new(420.0, 260.0), &mut Text));
    let mut input = Interaction::default();
    let trigger = input
        .accessibility_target(&scene, &layout, &[0, 0])
        .unwrap();
    assert!(input.open_menu_bar(&scene, &layout, trigger.clone()));
    let mut tree = Projection::default();
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    let (disabled, item) = named(&update, "Import");
    assert!(item.is_disabled());
    assert!(tree.route(disabled).is_none());
    let (export, item) = named(&update, "Export");
    assert_eq!(update.focus, export);
    assert!(item.supports_action(Action::Expand));
    let Some(Route::MenuEntry { entry, .. }) = tree.route(export) else {
        panic!("submenu route");
    };
    assert!(
        input
            .accessibility_menu_entry(&scene, &layout, &trigger, &entry, true)
            .is_none()
    );
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    let (png, item) = named(&update, "PNG");
    assert_eq!(update.focus, png);
    assert!(item.supports_action(Action::Click));
    let (_, export_item) = update.nodes.iter().find(|(id, _)| *id == export).unwrap();
    assert_eq!(export_item.label(), Some("Export"));
    assert!(item.bounds().unwrap().x1 <= export_item.bounds().unwrap().x0);
    assert_eq!(export_item.children().len(), 1);

    let Some(Route::MenuEntry { entry, .. }) = tree.route(png) else {
        panic!("command route");
    };
    let replacement = &mut Rc::make_mut(&mut scene).children_mut()[0].children_mut()[0]
        .children_mut()[1]
        .children_mut()[0];
    replacement.write_input("text", "JPEG");
    assert!(
        input
            .accessibility_menu_entry(&scene, &layout, &trigger, &entry, true)
            .is_none()
    );
    let update = tree.update(&scene, &layout, &input, 1.0, None).unwrap();
    assert!(tree.route(png).is_none());
    let (jpeg, _) = named(&update, "JPEG");
    let Some(Route::MenuEntry { entry, .. }) = tree.route(jpeg) else {
        panic!("replacement route");
    };
    let action = input
        .accessibility_menu_entry(&scene, &layout, &trigger, &entry, true)
        .unwrap();
    assert_eq!(action.path, [0, 0, 1, 0]);
    assert!(!input.menu_open());
}
