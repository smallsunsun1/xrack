use shared_selection_ui::SharedSelectionDemo;
use xrack_interpreter::Program;
use xrack_layout::Size;
use xrack_runtime::{Component, Value};
use xrack_testing::UiDriver;

#[test]
fn changes_from_either_view_publish_one_key_snapshot() {
    fn exercise<C: Component>(
        component: C,
        read: impl Fn(&C) -> (Vec<i64>, bool, bool, i64),
        replace: impl Fn(&mut C, Vec<i64>),
    ) {
        let mut ui = UiDriver::headless(component, Size::new(620.0, 318.0));
        let check = |ui: &UiDriver<C>, keys: &[i64], updates| {
            assert_eq!(
                read(ui.component()),
                (keys.to_vec(), true, keys.contains(&20), updates)
            );
        };
        check(&ui, &[], 0);
        ui.click("toggle");
        check(&ui, &[20], 1);
        ui.update(|c| replace(c, vec![10, 10, 30]));
        check(&ui, &[10, 30], 2);
        for invalid in [vec![30, 10], vec![-1, 10], vec![10, 30]] {
            ui.update(|c| replace(c, invalid));
            check(&ui, &[10, 30], 2);
        }
        ui.click("toggle");
        check(&ui, &[10, 20, 30], 3);
        ui.click("clear");
        check(&ui, &[], 4);
        for (view, text, key, count) in [
            ("source", "Implementation", 30, 5),
            ("report", "Design", 10, 6),
        ] {
            let row = ui
                .node(view)
                .children
                .iter()
                .find(|row| row.at_path(&[0, 0]).and_then(|cell| cell.text("text")) == Some(text))
                .and_then(|row| row.row_key)
                .unwrap();
            let path = ui.find_table_cell_path(view, row, 0).unwrap();
            ui.click_at_path(&path);
            check(&ui, &[key], count);
        }
        ui.click("filter");
        ui.fill_focused("Review");
        check(&ui, &[10], 6);
        ui.fill_focused("");
        check(&ui, &[10], 6);
    }

    exercise(
        SharedSelectionDemo::new(),
        |ui| {
            (
                ui.get_chosen(),
                ui.get_synchronized(),
                ui.get_review(),
                ui.get_updates(),
            )
        },
        |ui, keys| ui.invoke_replace(keys),
    );
    let preview = xrack_compiler::prepare_preview(
        include_str!("shared_selection.xr"),
        "examples/table/shared_selection.xr",
        Default::default(),
    )
    .unwrap();
    let interpreted = Program::from_module(&preview.module)
        .unwrap()
        .create("SharedSelectionDemo")
        .unwrap();
    assert!(interpreted.try_render().unwrap().find("toggle").is_some());
    exercise(
        interpreted,
        |ui| {
            let Value::IntList(keys) = ui.get("chosen").unwrap() else {
                panic!()
            };
            let Value::Int(updates) = ui.get("updates").unwrap() else {
                panic!()
            };
            (
                keys,
                ui.get("synchronized").unwrap() == Value::Bool(true),
                ui.get("review").unwrap() == Value::Bool(true),
                updates,
            )
        },
        |ui, keys| {
            ui.invoke("replace", &[Value::IntList(keys)]).unwrap();
        },
    );
}
