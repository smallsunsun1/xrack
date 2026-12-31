//! Drive the same prepared table, including its virtual rows, in both backends.
use control_states_ui::BatchCells;
use parity_support::ParityHarness;
use xrack_runtime::{Component, KeyModifiers, Value};
use xrack_testing::{NavigationKey as Key, Size, UiDriver};

type Pair = ParityHarness<BatchCells>;

fn grid() -> Pair {
    let mut p = ParityHarness::new(
        BatchCells::new(),
        include_str!("control_states.xr"),
        "control_states.xr",
        "BatchCells",
        Size::new(460., 200.),
    );
    p.aot.tab();
    p.interpreter.tab();
    assert_eq!(p.aot.focused(), Some("grid"));
    assert_eq!(p.interpreter.focused(), Some("grid"));
    p
}

fn select(p: &mut Pair, [a, b, c, d]: [i64; 4]) {
    p.aot.update(|ui| ui.invoke_select_block(a, b, c, d));
    p.interpreter.update(|ui| {
        ui.invoke("select-block", &[a, b, c, d].map(Value::Int))
            .unwrap();
    });
    p.assert_property(
        "selected-count",
        BatchCells::get_selected_count,
        (1 + (a - c).abs()) * (1 + (b - d).abs()),
    );
}

fn read<C: Component>(ui: &UiDriver<C>) -> String {
    let (path, columns) = ui
        .input()
        .table_copy_target(ui.scene(), ui.layout())
        .unwrap();
    ui.component()
        .copy_table_at(ui.scene(), &path, &columns)
        .unwrap()
}

#[track_caller]
fn check(p: &Pair, expected: &str) {
    assert_eq!(read(&p.aot), expected);
    assert_eq!(read(&p.interpreter), expected);
    parity_support::assert_same_scene(p.interpreter.scene(), p.aot.scene());
    assert_eq!(p.interpreter.component().take_error(), None);
}

#[track_caller]
fn paste(p: &mut Pair, text: &str, ok: bool) {
    assert_eq!(p.aot.paste_table(text), ok, "AOT paste {text:?}");
    assert_eq!(
        p.interpreter.paste_table(text),
        ok,
        "interpreted paste {text:?}"
    );
}

fn replay(p: &mut Pair, redo: bool, success: bool) {
    assert_eq!(p.aot.replay_table_edit(redo), success);
    assert_eq!(p.interpreter.replay_table_edit(redo), success);
}

fn shortcut(p: &mut Pair, key: &str, mac: bool, ok: bool) {
    let mods = KeyModifiers {
        control: !mac,
        meta: mac,
        primary: true,
        ..Default::default()
    };
    assert_eq!(p.aot.selection_key(key, mods), ok);
    assert_eq!(p.interpreter.selection_key(key, mods), ok);
}

const ORIGINAL: &str = "A\tB\nC\tD\nE\tF\nG\tH";

#[test]
fn reversed_selection_tiles_across_virtual_rows_as_one_transaction() {
    let mut p = grid();
    select(&mut p, [3, 1, 0, 0]);
    check(&p, ORIGINAL);
    paste(&mut p, "左\t右\r\n一\t二", true);
    check(&p, "左\t右\n一\t二\n左\t右\n一\t二");
    replay(&mut p, false, true);
    check(&p, ORIGINAL);
    replay(&mut p, false, false);
    replay(&mut p, true, true);
    check(&p, "左\t右\n一\t二\n左\t右\n一\t二");
    paste(&mut p, "copy", true);
    check(&p, "copy\tcopy\ncopy\tcopy\ncopy\tcopy\ncopy\tcopy");
}

#[test]
fn block_rejects_holes_read_only_and_incompatible_dimensions_without_partial_edits() {
    let mut p = grid();
    select(&mut p, [0, 0, 3, 1]);
    for bad in ["a\nb\nc", "x\ty\tz", "a\tb\nc", "\"open"] {
        paste(&mut p, bad, false);
    }
    p.set("locked", true, |ui| ui.set_locked(true));
    paste(&mut p, "no", false);
    shortcut(&mut p, "d", false, false);
    check(&p, ORIGINAL);
    p.set("locked", false, |ui| ui.set_locked(false));
    p.aot.update(|ui| ui.invoke_punch_hole());
    p.interpreter.update(|ui| {
        ui.invoke("punch-hole", &[]).unwrap();
    });
    p.assert_property("selected-count", BatchCells::get_selected_count, 7);
    paste(&mut p, "no", false);
    select(&mut p, [0, 0, 3, 1]);
    check(&p, ORIGINAL);
    replay(&mut p, false, false);
}

#[test]
fn fill_shortcuts_respect_display_order_and_write_only_destination_cells() {
    let mut p = grid();
    select(&mut p, [0, 0, 3, 1]);
    shortcut(&mut p, "d", false, true);
    check(&p, "A\tB\nA\tB\nA\tB\nA\tB");
    replay(&mut p, false, true);
    check(&p, ORIGINAL);
    p.aot.update(|ui| ui.invoke_reorder());
    p.interpreter.update(|ui| {
        ui.invoke("reorder", &[]).unwrap();
    });
    select(&mut p, [0, 1, 3, 0]);
    check(&p, "B\tA\nD\tC\nF\tE\nH\tG");
    p.set("locked", true, |ui| ui.set_locked(true));
    shortcut(&mut p, "r", true, true);
    check(&p, "B\tB\nD\tD\nF\tF\nH\tH");
    p.set("can-copy", false, |ui| ui.set_can_copy(false));
    shortcut(&mut p, "D", true, false);
    p.set("can-copy", true, |ui| ui.set_can_copy(true));
    p.set("can-paste", false, |ui| ui.set_can_paste(false));
    paste(&mut p, "no", false);
    check(&p, "B\tB\nD\tD\nF\tF\nH\tH");
}

#[test]
fn typed_paste_rejects_a_late_invalid_quantity_and_keeps_anchor_paste() {
    let mut p = grid();
    select(&mut p, [0, 1, 3, 2]);
    paste(&mut p, "draft\t12\nother\t100", false);
    check(&p, "B\t1\nD\t2\nF\t3\nH\t4");
    paste(&mut p, "ok\t12", true);
    check(&p, "ok\t12\nok\t12\nok\t12\nok\t12");
    select(&mut p, [0, 0, 0, 0]);
    paste(&mut p, "one\ttwo\nthree\tfour", true);
    select(&mut p, [0, 0, 1, 1]);
    check(&p, "one\ttwo\nthree\tfour");
}

#[test]
fn primary_home_and_shift_end_reach_both_grid_corners() {
    let mut p = grid();
    select(&mut p, [1, 1, 2, 1]);
    for (key, shift, row, column, count) in [
        (Key::Home, false, 0, 0, 1),
        (Key::End, true, 3, 2, 12),
        (Key::End, false, 3, 2, 1),
        (Key::Home, true, 0, 0, 12),
    ] {
        let modifiers = KeyModifiers {
            primary: true,
            control: true,
            shift,
            ..Default::default()
        };
        assert!(p.aot.navigate_with(key, modifiers));
        assert!(p.interpreter.navigate_with(key, modifiers));
        p.assert_property("current", BatchCells::get_current, row);
        p.assert_property("column", BatchCells::get_column, column);
        p.assert_property("selected-count", BatchCells::get_selected_count, count);
    }
}

#[test]
fn select_all_can_paste_without_a_previously_focused_cell() {
    let mut p = grid();
    p.set("current", -1_i64, |ui| ui.set_current(-1));
    shortcut(&mut p, "a", false, true);
    p.assert_property("selected-count", BatchCells::get_selected_count, 12);
    paste(&mut p, "5", true);
    check(&p, "5\t5\t5\n5\t5\t5\n5\t5\t5\n5\t5\t5");
    replay(&mut p, false, true);
    check(&p, "A\tB\t1\nC\tD\t2\nE\tF\t3\nG\tH\t4");
}

#[test]
fn a_late_composition_cannot_write_to_a_different_table_row() {
    fn exercise<C: Component>(driver: &mut UiDriver<C>) {
        driver.click_at_path(&[0, 0, 0, 0]);
        assert!(driver.begin_table_edit());
        let first = driver.input().focused.as_ref().unwrap().row_key;
        assert!(driver.begin_composition(40));
        assert!(driver.update_composition(40, "zhong"));
        driver.click_at_path(&[0, 1, 0, 0]);
        let second = driver.input().focused.as_ref().unwrap().row_key;
        assert_ne!(first, second);
        assert!(driver.begin_table_edit());
        assert!(!driver.finish_composition(40, "误写"));
        assert!(driver.begin_composition(41));
        assert!(driver.update_composition(41, "新行🙂"));
        assert!(driver.finish_composition(41, "新行🙂"));
        assert_eq!(
            driver.finish_table_edit(),
            xrack_testing::TableEditCommit::Changed
        );
    }
    let mut p = grid();
    exercise(&mut p.aot);
    exercise(&mut p.interpreter);
    select(&mut p, [0, 0, 1, 0]);
    check(&p, "A\n新行🙂");
}

#[test]
fn frozen_and_scrolling_rows_keep_independent_identities_during_edits() {
    let mut p = grid();
    p.set("pinned-rows", 1_i64, |ui| ui.set_pinned_rows(1));
    p.set("pinned-columns", 1_i64, |ui| ui.set_pinned_columns(1));
    let before = p.aot.layout_at(&[0, 0]).unwrap().bounds;
    let delta = xrack_testing::Point { x: 0., y: 900. };
    assert!(p.aot.scroll("grid", delta));
    assert!(p.interpreter.scroll("grid", delta));
    let table = p.aot.node("grid");
    assert_eq!(table.list_view().frozen_row_count, 1);
    assert_eq!(table.row_for_slot(0), Some(0));
    assert!(table.slot_for_row(1).is_none());
    assert_eq!(before, p.aot.layout_at(&[0, 0]).unwrap().bounds);
    let slot = table.slot_for_row(3).unwrap();
    assert_eq!(table.row_for_slot(slot), Some(3));
    let body = p.aot.layout_at(&[0, slot]).unwrap();
    assert!(body.clip_rect(body.bounds).y >= before.y + before.height);
    for (index, slot, name) in [(3, slot, "Last"), (0, 0, "First")] {
        let path = [0, slot, 0, 0];
        p.aot.click_at_path(&path);
        p.interpreter.click_at_path(&path);
        p.assert_property("current", BatchCells::get_current, index);
        assert!(p.aot.begin_table_edit() && p.interpreter.begin_table_edit());
        p.aot.fill_focused(name);
        p.interpreter.fill_focused(name);
        assert_eq!(
            p.aot.finish_table_edit(),
            xrack_testing::TableEditCommit::Changed
        );
        assert_eq!(
            p.interpreter.finish_table_edit(),
            xrack_testing::TableEditCommit::Changed
        );
    }
    select(&mut p, [0, 0, 3, 0]);
    check(&p, "First\nC\nE\nLast");
    p.set("pinned-rows", 0_i64, |ui| ui.set_pinned_rows(0));
    assert_eq!(p.aot.node("grid").list_view().frozen_row_count, 0);
    assert_eq!(p.interpreter.node("grid").list_view().frozen_row_count, 0);
}
