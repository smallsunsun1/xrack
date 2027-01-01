#![cfg(test)]

mod cases;

pub use xrack_testing as ui_driver;

use async_ui::AsyncDemo;
use controls_ui::{
    CalendarAgendaDemo, CalendarDemo, CheckGroupDemo, CheckStateDemo, ColorDemo, DecimalPrice,
    DecimalSpinDemo, DelayDemo, FontPickerDemo, GroupBoxDemo, MonthGridDemo, ReviewRow,
    SnapSlidersDemo, TimeDemo, TimerDemo, TumblerDemo,
};
use counter_ui::Counter;
use delegates_ui::SwipeDemo;
use dialog_ui::{DialogDemo, PopupDemo, StandardDialogDemo};
use form_ui::{
    CloseGuardDemo, DragDropDemo, EditorCommandsDemo, EditorMenuDemo, FileDialogDemo, FileDropDemo,
    MessageDialogDemo, ValidationDemo, VirtualDragDemo,
};
use layout_ui::{
    ComponentStatesDemo, FocusScopesDemo, FramelessDemo, GeometryDemo, ScopedKeysDemo, StatesDemo,
};
use list_ui::{DirectoryItem, GridDemo, ItemDelegatesDemo, ScrollPositionDemo, StandardListDemo};
use menu_ui::{ActionGroupDemo, MenuDemo, ShortcutDemo};
use navigation_ui::{PageDemo, StackDemo, StackGuardDemo, TabBarDemo};
use records_ui::{DelegateTableDemo, NestedRecordsDemo, QuantityPaste, RecordTableDemo, StockRow};
use selection_ui::{EditableChoiceDemo, GroupedRadiosDemo, RecordComboDemo, SelectionDemo};
use split_ui::SplitDemo;
use std::time::{Duration, Instant};
use table_ui::{InventoryRow, StandardTableDemo, TableDemo, TableSortViewsDemo};
use tooltip_ui::TooltipDemo;
use tree_ui::{
    DelegateTreeDemo, SizedBranch, TreeBranchesDemo, TreeCommandsDemo, TreeDemo, TreeRecord,
};
use ui_driver::UiDriver;
use xrack_layout::{
    ActivationKey, CalendarGeometry, ChoiceKey, EditAction, EditSource, Interaction, MenuKey,
    NavigationKey, Point, Rect, ScrollGestureKind, ShortcutOutcome, Size, SliderKey, SpinGeometry,
    TableGeometry, TableSelectionKey, TextMeasurer, TreeRowGeometry, layout_tooltip, prepare_scene,
    prepare_scene_with_input,
};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    CalendarAction, CheckState, Color, Component, ComponentExt, ControlAction, Date, DialogRole,
    Orientation, Property, RangeAction, RowSelection, SelectionTarget, SpinAction,
    StandardButtonKind, SwipeSide, TableSelectionAction, TableSort, Time, TreeAction,
    TreeSelectionAction,
};

struct FixedText;

impl TextMeasurer for FixedText {
    fn measure(&mut self, text: &str, font_size: f32, width: f32) -> Size {
        Size::new(
            (text.chars().count() as f32 * font_size * 0.55).min(width),
            font_size * 1.4,
        )
    }
}

fn table_selection_across_panes(touch: bool) {
    let mut ui = StandardTableDemo::new();
    ui.set_target(SelectionTarget::Cells);
    ui.set_pinned(1);
    ui.set_inventory(
        (0..1_000)
            .map(|units| InventoryRow {
                units,
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_move_visible_column(3, 0);
    let path = [0, 1];
    let viewport = Size::new(470.0, 330.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    let (mut scene, mut layout) = prepare(&ui, &input);
    let item = layout.at_path(&path).unwrap();
    let table = item.table.as_ref().unwrap();
    assert!(table.is_frozen(3));
    let body_top = table.body.y;
    let start = Point {
        x: table.columns[3].x + 24.0,
        y: table.body.y + 16.0,
    };
    let edge = Point {
        x: table.body.x + table.body.width - 16.0,
        y: table.body.y + table.body.height - 6.0,
    };
    let now = Instant::now();
    let drag_started = if touch {
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
        let hold = input.table_touch_hold_deadline().unwrap();
        assert_eq!(hold.duration_since(now), Duration::from_millis(500));
        assert!(!input.advance_table_touch_hold(&scene, &layout, hold - Duration::from_millis(1)));
        assert!(input.advance_table_touch_hold(&scene, &layout, hold));
        assert!(input.move_scroll_gesture(&scene, &layout, edge, hold));
        hold
    } else {
        input.pointer_move(&scene, &layout, start);
        input.pointer_press_in_scene(&scene, &layout);
        assert!(input.arm_table_drag_selection(&scene, &layout, false));
        input.pointer_move(&scene, &layout, edge);
        assert!(input.move_table_drag_selection(&layout, now));
        now
    };
    assert!(
        input
            .table_drag_selection_deadline(&scene, &layout)
            .is_some()
    );
    let mut advanced_x = false;
    let mut frame_time = drag_started;
    for frame in 1..20 {
        frame_time = drag_started + Duration::from_millis(frame * 20);
        if input.advance_table_drag_selection(&scene, &layout, frame_time) {
            (scene, layout) = prepare(&ui, &input);
            advanced_x |= layout
                .at_path(&path)
                .unwrap()
                .table
                .as_ref()
                .unwrap()
                .horizontal
                .offset
                > 0.0;
        }
    }
    let node = scene.at_path(&path).unwrap();
    assert!(advanced_x);
    assert!(node.list_view().metrics.unwrap().first_row > 0);
    assert!(node.list_view().selection.as_ref().unwrap().is_empty());
    let previews = input.table_drag_preview(&path, node, layout.at_path(&path).unwrap());
    assert_eq!(previews.len(), 2);
    assert!(previews.iter().all(|rect| rect.y >= body_top));
    let released = if touch {
        let outcome = input.end_scroll_gesture(&scene, &layout, edge, frame_time);
        assert!(!outcome.tap && !outcome.scrolled);
        assert!(!input.touch_table_selection_claimed());
        outcome.control.unwrap()
    } else {
        input.finish_table_drag_selection(&scene, &layout).unwrap()
    };
    let ControlAction::TableSelection(TableSelectionAction::DragRange {
        anchor,
        end,
        additive: false,
    }) = released.action
    else {
        panic!("expected a table range");
    };
    assert_eq!(anchor, (0, 3));
    assert!(end.0 >= node.list_view().metrics.unwrap().first_row && end.1 == 2);
    assert!(ui.control_at(&scene, &released.path, released.action));
    let (scene, _) = prepare(&ui, &input);
    let selection = scene
        .at_path(&path)
        .unwrap()
        .list_view()
        .selection
        .as_ref()
        .unwrap();
    assert_eq!(selection.len(), (end.0 + 1) * 4);
    assert_eq!(ui.get_current(), end.0 as i64);
    assert_eq!(ui.get_selections(), 1);
}

fn move_table_row_across_virtual_rows(touch: bool) {
    let mut ui = StandardTableDemo::new();
    ui.set_row_header_size(xrack_runtime::Length(88.0));
    ui.set_move_rows(true);
    ui.set_pinned(1);
    ui.set_inventory(
        (0..1_000)
            .map(|units| InventoryRow {
                units,
                name: format!("Device {units}"),
                ..InventoryRow::default()
            })
            .collect(),
    );
    ui.invoke_set_height(0, xrack_runtime::Length(60.0));
    let path = [0, 1];
    let viewport = Size::new(510.0, 330.0);
    let prepare = |ui: &StandardTableDemo, input: &Interaction| {
        prepare_scene_with_input(ui, ui.render_shared(), viewport, &mut FixedText, input)
    };
    let mut input = Interaction::default();
    assert!(ui.control_at(&ui.render_shared(), &path, ControlAction::Select(0)));
    let (mut scene, mut layout) = prepare(&ui, &input);
    let model = ui.model_inventory();
    let first = model.row_key(0).unwrap();
    let item = layout.at_path(&path).unwrap();
    let gutter = item.table.as_ref().unwrap().row_header;
    let start = Point {
        x: gutter.x + 20.0,
        y: item.children[0].bounds.y + 16.0,
    };
    let edge = Point {
        y: gutter.y + gutter.height - 6.0,
        ..start
    };
    let now = Instant::now();
    let now = if touch {
        assert!(input.begin_scroll_gesture(&scene, &layout, start, now, ScrollGestureKind::Touch));
        let hold = input.table_touch_hold_deadline().unwrap();
        assert_eq!(hold.duration_since(now), Duration::from_millis(500));
        assert!(!input.advance_table_touch_hold(&scene, &layout, hold - Duration::from_millis(1)));
        assert!(input.advance_table_touch_hold(&scene, &layout, hold));
        assert!(input.touch_table_drag_claimed());
        assert!(!input.touch_table_selection_claimed());
        assert!(input.table_row_move_deadline(&scene, &layout).is_none());
        assert!(input.move_scroll_gesture(&scene, &layout, edge, hold));
        hold
    } else {
        input.pointer_move(&scene, &layout, start);
        input.pointer_press_in_scene(&scene, &layout);
        assert!(!input.table_row_move_claimed());
        input.pointer_move(&scene, &layout, edge);
        assert!(input.table_row_move_drag(&layout, now));
        now
    };
    for frame in 1..20 {
        if input.advance_table_row_move(&scene, &layout, now + Duration::from_millis(frame * 20)) {
            (scene, layout) = prepare(&ui, &input);
        }
    }
    let node = scene.at_path(&path).unwrap();
    assert!(node.list_view().metrics.unwrap().first_row > 0);
    assert!(node.children.len() < 12);
    let marker = input
        .table_row_move_marker(&path, node, layout.at_path(&path).unwrap())
        .unwrap();
    assert_eq!(marker.x, gutter.x);
    assert!(marker.width > gutter.width);
    assert_eq!(ui.get_current(), 0);
    assert_eq!(ui.get_moved_row_to(), -1);
    let action = if touch {
        let release =
            input.end_scroll_gesture(&scene, &layout, edge, now + Duration::from_millis(400));
        assert!(!release.tap && !release.scrolled);
        assert!(!input.touch_table_drag_claimed());
        assert!(input.pointer_position().is_none());
        release.control.unwrap()
    } else {
        input.finish_table_row_move(&scene, &layout).unwrap()
    };
    let ControlAction::MoveRow {
        from: 0, to, row, ..
    } = action.action
    else {
        panic!("expected a row move")
    };
    assert_eq!(row, first);
    assert!(to >= node.list_view().metrics.unwrap().first_row);
    assert!(ui.control_at(&scene, &path, action.action));
    assert_eq!(model.row_key(0), Some(first));
    assert_eq!(ui.get_current(), to as i64);
    assert_eq!(
        (
            ui.get_moved_model_row(),
            ui.get_moved_row_from(),
            ui.get_moved_row_to()
        ),
        (0, 0, to as i64)
    );
    let (scene, _) = prepare(&ui, &input);
    let table = scene.at_path(&path).unwrap();
    assert_eq!(xrack_runtime::ListMetrics::row_height_at(table, to), 60.0);
    assert!(
        table
            .list_view()
            .selection
            .as_ref()
            .unwrap()
            .keys()
            .contains(&first)
    );
    assert_eq!(ui.list_rows(&path, to..to + 1)[0].row_key, Some(first));
    assert!(!ui.control_at(&scene, &path, action.action));
    assert_eq!(ui.list_rows(&path, 0..1)[0].row_key, model.row_key(1));
    model.push(InventoryRow::default());
    assert_eq!(ui.list_rows(&path, 0..1)[0].row_key, Some(first));
}
