use crate::{
    Animation, Easing, EmbeddedFonts, FocusHandle, ItemKind, ItemViewState, ListMetrics,
    MediaFrame, Node, NodeChanges, PaintComparison, SceneFeature, SelectionTarget, StackState,
    TableCellEditor, TableColumnOrder, TableHeader, TableSelection, TableSort,
};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};

fn table() -> Node {
    let mut node = Node::new(ItemKind::TableView, None);
    node.table_view_mut().header = Some(TableHeader {
        columns: vec![Node::new(ItemKind::TableColumn, None); 4].into(),
        sort: None,
        column_widths: Default::default(),
    });
    node.list_view_mut().metrics = Some(ListMetrics {
        first_row: 0,
        row_count: 100,
    });
    node
}

#[test]
fn table_and_tree_compose_list_geometry_without_changing_variant() {
    for kind in [ItemKind::ListView, ItemKind::TableView, ItemKind::TreeView] {
        let mut node = Node::new(kind, None);
        assert!(matches!(node.item_view_state(), ItemViewState::Empty));
        assert!(!node.contains_scene_feature(SceneFeature::VirtualList));
        node.list_view_mut().metrics = Some(ListMetrics {
            first_row: 1,
            row_count: 40,
        });
        node.set_model_stamp(Some((123, 7)));
        let old = node.clone();
        assert!(node.contains_scene_feature(SceneFeature::ListPreparation));
        let list: &crate::ListViewState = match (kind, node.item_view_state()) {
            (ItemKind::ListView, ItemViewState::List(view)) => view,
            (ItemKind::TableView, ItemViewState::Table(view)) => &view.list,
            (ItemKind::TreeView, ItemViewState::Tree(view)) => &view.list,
            _ => panic!("unexpected view for {kind:?}"),
        };
        assert!(std::ptr::eq(node.list_view(), list));
        assert_eq!(list.model.stamp, Some((123, 7)));
        node.set_model_stamp(Some((123, 8)));
        let delta = old.changes_to(&node);
        assert!(delta.input && !delta.measure && !delta.paint);
        assert!(
            old.same_frame_inputs(&node) && old.same_paint_inputs(&node, PaintComparison::Item)
        );
        assert_eq!(old.model_stamp(), Some((123, 7)));
        node.list_view_mut().metrics = None;
        assert!(!node.contains_scene_feature(SceneFeature::VirtualList));
        assert!(old.contains_scene_feature(SceneFeature::VirtualList));
        assert!(old.changes_to(&node).measure);
    }
}

#[test]
fn selection_and_sort_indicators_keep_track_geometry() {
    let mut node = table();
    let old = node.clone();
    let selection =
        TableSelection::default().snapshot(&100_i64, Some(2), SelectionTarget::Rows, 4, true);
    node.list_view_mut().selection = Some(Rc::new(selection));
    let selection_delta = old.changes_to(&node);
    assert_eq!(
        selection_delta,
        NodeChanges {
            paint: true,
            input: true,
            accessibility: true,
            ..Default::default()
        }
    );
    assert!(old.same_frame_inputs(&node));
    assert!(!old.same_paint_inputs(&node, PaintComparison::Item));
    assert!(Rc::ptr_eq(
        &node.table_view().header.as_ref().unwrap().columns,
        &old.table_view().header.as_ref().unwrap().columns
    ));
    let selected = node.clone();
    node.table_view_mut().header.as_mut().unwrap().sort = Some(TableSort {
        column: 1,
        descending: false,
    });
    assert!(selected.same_frame_inputs(&node));
    assert!(!selected.same_paint_inputs(&node, PaintComparison::Item));
    assert!(
        selected
            .table_view()
            .header
            .as_ref()
            .unwrap()
            .sort
            .is_none()
    );
    assert!(Rc::ptr_eq(
        selected.list_view().selection.as_ref().unwrap(),
        node.list_view().selection.as_ref().unwrap()
    ));
    let before = selected.table_view().header.as_ref().unwrap();
    let after = node.table_view().header.as_ref().unwrap();
    assert!(Rc::ptr_eq(&before.columns, &after.columns));
    assert!(
        before
            .column_widths
            .shares_storage_with(&after.column_widths)
    );
    let sorted = node.clone();
    node.table_view_mut().header.as_mut().unwrap().column_widths = vec![Some(150)].into();
    assert!(sorted.changes_to(&node).measure);
    let previous = sorted.table_view().header.as_ref().unwrap();
    let current = node.table_view().header.as_ref().unwrap();
    assert!(Rc::ptr_eq(&previous.columns, &current.columns));
    assert!(
        !previous
            .column_widths
            .shares_storage_with(&current.column_widths)
    );
    assert!(!sorted.same_frame_inputs(&node));
    let resized = node.clone();
    node.set_table_column_order(&TableColumnOrder::default().moved(4, 0, 2).unwrap().1);
    assert!(!resized.same_frame_inputs(&node));
}

#[test]
fn independent_states_stay_independent_on_both_sides_of_a_clone() {
    let mut table = table();
    let focus = FocusHandle::default();
    table.set_focus_handle(&focus);
    let initial = table.clone();
    table.set_animation("opacity", Animation::new(160, 0, Easing::default()));
    assert!(table.metadata.item.shared_with(&initial.metadata.item));
    assert!(initial.same_frame_inputs(&table));
    let animated = table.clone();
    table.list_view_mut().frozen_row_count = 1;
    assert!(table.common.shared_with(&animated.common));
    assert!(!table.metadata.item.shared_with(&animated.metadata.item));
    assert_eq!(table.focus_handle(), Some(focus));
    assert_eq!(animated.list_view().frozen_row_count, 0);
    static FONTS: EmbeddedFonts = EmbeddedFonts::new(&[]);
    let before = table.clone();
    table.set_embedded_fonts(Some(&FONTS));
    assert!(before.changes_to(&table).measure);
    assert!(before.metadata.item.shared_with(&table.metadata.item));
    let with_fonts = table.clone();
    table.set_embedded_fonts(Some(&FONTS));
    assert!(with_fonts.shares_storage_with(&table));
    table.set_embedded_fonts(None);
    assert!(with_fonts.changes_to(&table).measure);
    assert!(with_fonts.common.fonts.is_some());
    assert_eq!(table.common, before.common);
    assert!(table.metadata.item.shared_with(&with_fonts.metadata.item));
    assert!(matches!(table.item_view_state(), ItemViewState::Table(_)));
}

#[test]
fn view_owners_apply_distinct_update_rules() {
    let mut tree = Node::new(ItemKind::TreeView, None);
    let old = tree.clone();
    tree.tree_view_mut().selection = Some(Arc::new(BTreeMap::new()));
    assert_eq!(
        old.changes_to(&tree),
        NodeChanges {
            paint: true,
            input: true,
            accessibility: true,
            ..Default::default()
        }
    );
    let mut split = Node::new(ItemKind::SplitView, None);
    let old = split.clone();
    split.split_view_mut().weights = Some(Arc::from([Some(0.4), Some(0.6)]));
    assert!(old.changes_to(&split).measure);
    assert!(matches!(split.item_view_state(), ItemViewState::Split(_)));
    let mut cell = Node::new(ItemKind::TableCell, None);
    let old = cell.clone();
    cell.cell_view_mut().editor = Some(TableCellEditor::Int);
    assert!(old.same_frame_inputs(&cell));
    assert!(old.changes_to(&cell).input);
    let mut media = Node::new(ItemKind::MediaPlayer, None);
    let old = media.clone();
    media.media_view_mut().frame = MediaFrame::new([1, 1], vec![0, 1, 2, 255]);
    assert_eq!(
        old.changes_to(&media),
        NodeChanges {
            paint: true,
            ..Default::default()
        }
    );
    assert!(!old.same_paint_inputs(&media, PaintComparison::Item));
}

#[test]
fn a_stack_revision_retains_geometry_only_for_the_same_page() {
    let snapshot =
        |page: &'static str| StackState::default().snapshot(&["home", "more"], || page.to_owned());
    let mut stack = Node::new(ItemKind::StackView, None);
    stack.stack_view_mut().snapshot = Some(snapshot("home"));
    let old = stack.clone();
    stack.stack_view_mut().snapshot = Some(snapshot("home"));
    assert!(old.same_frame_inputs(&stack));
    assert!(old.changes_to(&stack).input);
    stack.stack_view_mut().snapshot = Some(snapshot("more"));
    assert!(old.changes_to(&stack).measure);
    assert!(matches!(stack.item_view_state(), ItemViewState::Stack(_)));
}

#[test]
fn unchanged_view_windows_and_columns_do_not_detach() {
    let mut source = table();
    let original = source.clone();
    source.set_visible_rows(
        ListMetrics {
            first_row: 0,
            row_count: 100,
        },
        0,
    );
    assert!(source.shares_storage_with(&original));
    let mut row = Node::new(ItemKind::TableRow, None);
    let start = row.clone();
    row.set_table_column_order(&TableColumnOrder::default());
    assert!(row.shares_storage_with(&start));
    assert!(matches!(row.item_view_state(), ItemViewState::Empty));
    source.set_visible_rows(
        ListMetrics {
            first_row: 10,
            row_count: 100,
        },
        0,
    );
    assert!(source.changes_to(&original).measure);
    assert!(Rc::ptr_eq(
        &source.table_view().header.as_ref().unwrap().columns,
        &original.table_view().header.as_ref().unwrap().columns
    ));
}

#[test]
fn cold_nodes_pay_only_for_an_item_handle() {
    assert!(size_of::<ItemViewState>() <= 2 * size_of::<usize>());
    assert!(size_of::<crate::NodeViewState>() <= 64);
    let node = Node::new(ItemKind::ListView, None);
    assert!(matches!(node.item_view_state(), ItemViewState::Empty));
    assert!(node.list_view().metrics.is_none());
    assert!(matches!(node.item_view_state(), ItemViewState::Empty));
}

#[test]
fn changing_a_route_argument_and_a_swipe_projection_invalidates_the_right_state() {
    let pages = ["home", "order"];
    let state = StackState::default();
    let mut stack = Node::new(ItemKind::StackView, None);
    for id in ["42", "43"] {
        assert!(state.navigate(
            &pages,
            String::new,
            None,
            crate::StackNavigation::ReplaceWithArgument("order", id),
            |_| {}
        ));
        let previous = stack.clone();
        stack.stack_view_mut().snapshot = Some(state.snapshot(&pages, String::new));
        assert!(previous.changes_to(&stack).measure);
    }

    let mut swipe = Node::new(ItemKind::SwipeView, None).into_shared();
    assert!(!swipe.contains_scene_feature(SceneFeature::VirtualList));
    swipe.stack_view_mut().swipe_preview = Some(Box::new(crate::SwipePreview {
        page: Some((1, table())),
    }));
    let old = swipe.clone();
    assert!(old.contains_scene_feature(SceneFeature::VirtualList));
    assert!(old.contains_scene_feature(SceneFeature::ListPreparation));
    swipe.set_model_stamp(Some((2, 3)));
    assert!(swipe.contains_scene_feature(SceneFeature::VirtualList));
    assert!(!old.changes_to(&swipe).measure);
    swipe.swipe_preview_mut().unwrap().page = None;
    assert!(old.changes_to(&swipe).measure);
    assert!(!swipe.contains_scene_feature(SceneFeature::ListPreparation));
    assert!(old.contains_scene_feature(SceneFeature::VirtualList));
}

#[test]
fn table_row_heights_and_position_animation_change_placement_but_timing_does_not() {
    let mut view = table();
    let heights = crate::RowHeightOverrides::default();
    assert!(heights.set(&100_i64, 3, None, 55.0));
    let initial = view.clone();
    view.list_view_mut().row_heights = heights.snapshot(&100_i64, 30.0);
    assert!(initial.changes_to(&view).measure);
    let sized = view.clone();
    view.set_animation("y", Animation::new(160, 0, Easing::default()));
    assert!(sized.changes_to(&view).measure);
    let moving = view.clone();
    view.set_animation("y", Animation::new(90, 1, Easing::default()));
    assert!(moving.same_frame_inputs(&view));
    assert!(!moving.same_paint_inputs(&view, PaintComparison::Item));
    assert_eq!(
        view.list_view().row_heights.as_ref().unwrap().height(3),
        55.
    );
}

#[test]
fn interaction_only_edits_preserve_geometry_and_cached_pixels() {
    for kind in [ItemKind::TabBar, ItemKind::SwipeView] {
        let mut node = Node::new(kind, None);
        let previous = node.clone();
        node.set_model_stamp(Some((1, 2)));
        assert!(previous.changes_to(&node).input);
        assert!(previous.same_frame_inputs(&node));
        assert!(previous.same_paint_inputs(&node, PaintComparison::Item));
        assert!(matches!(node.item_view_state(), ItemViewState::Stack(_)));
    }
    let mut combo = Node::new(ItemKind::ComboBox, None);
    combo.set_string_combo_model(crate::VecModel::from(vec![String::from("A")]));
    let previous = combo.clone();
    combo.set_string_combo_model(crate::VecModel::from(vec![String::from("A")]));
    assert!(previous.changes_to(&combo).input);
    assert!(previous.same_frame_inputs(&combo));
    assert!(previous.same_paint_inputs(&combo, PaintComparison::Item));
    assert!(matches!(combo.item_view_state(), ItemViewState::Empty));
    let mut radio = Node::new(ItemKind::RadioGroup, None);
    let previous = radio.clone();
    radio.record_radio_option_block();
    assert_eq!(
        previous.changes_to(&radio),
        NodeChanges {
            input: true,
            ..Default::default()
        }
    );
    let mut button = Node::new(ItemKind::Button, None);
    let plain = button.clone();
    button.button_view_mut().action = Some(crate::ActionKey::default());
    assert!(plain.changes_to(&button).measure);
    let presented = button.clone();
    button.button_view_mut().action = Some(crate::ActionKey::default());
    let change = presented.changes_to(&button);
    assert!(change.input && change.accessibility && !change.paint && !change.measure);
    assert!(presented.same_paint_inputs(&button, PaintComparison::Item));
}

#[test]
fn single_and_multiple_animation_declarations_are_sorted_and_detach_on_write() {
    let mut view = table();
    let timing = |ms| Animation::new(ms, 0, Easing::default());
    view.set_animation("width", timing(100));
    let previous = view.clone();
    view.set_animation("width", timing(100));
    assert!(previous.shares_storage_with(&view));
    view.set_animation("width", timing(200));
    assert_eq!(view.common.animations(), [("width", timing(200))]);
    assert_eq!(previous.common.animations(), [("width", timing(100))]);
    assert!(previous.same_frame_inputs(&view));
    view.set_animation("opacity", timing(60));
    view.set_animation("x", timing(120));
    view.set_animation("height", timing(80));
    view.set_animation("opacity", timing(40));
    assert_eq!(
        view.common.animations(),
        [
            ("height", timing(80)),
            ("opacity", timing(40)),
            ("width", timing(200)),
            ("x", timing(120))
        ]
    );
    assert!(!previous.same_frame_inputs(&view));
    assert_eq!(view.common.animation("opacity"), Some(&timing(40)));
    assert_eq!(view.common.animation("missing"), None);
    let animated = view.clone();
    view.set_loaded_fonts(Some(crate::LoadedFonts::new(vec![vec![42]])));
    assert!(animated.changes_to(&view).measure);
    assert_eq!(
        animated.common.animations().as_ptr(),
        view.common.animations().as_ptr()
    );
    assert!(view.metadata.item.shared_with(&animated.metadata.item));
    assert!(animated.common.loaded_fonts.is_none());
    assert_eq!(
        view.common.loaded_fonts.as_ref().unwrap().sources().len(),
        1
    );
    let same = view.clone();
    view.set_loaded_fonts(same.common.loaded_fonts.clone());
    assert!(same.shares_storage_with(&view));
}

#[test]
fn element_ids_remain_valid_across_static_shared_and_anonymous_snapshots() {
    let mut node = Node::new(ItemKind::Button, Some("open"));
    let generated = node.clone();
    node.set_static_id(Some("open"));
    assert!(node.shares_storage_with(&generated));
    let id: Arc<str> = Arc::from("documents");
    node.set_owned_id(Some(id.clone()));
    assert!(node.static_element_id().is_none());
    assert!(Arc::ptr_eq(&node.shared_element_id().unwrap(), &id));
    let loaded = node.clone();
    node.set_owned_id(Some(id));
    assert!(node.shares_storage_with(&loaded));
    node.set_static_id(Some("documents"));
    assert!(node.shared_element_id().is_none());
    assert_eq!(node.static_element_id(), Some("documents"));
    assert_eq!(crate::ElementId::of(&node), crate::ElementId::of(&loaded));
    node.set_static_id(None);
    assert!(node.element_id().is_none());
    assert_eq!(loaded.element_id(), Some("documents"));
    assert_eq!(generated.element_id(), Some("open"));
}
