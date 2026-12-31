use dynamic_columns_ui::DynamicColumnsDemo;
use xrack_interpreter::{HostValue, Program};
use xrack_layout::Size;
use xrack_runtime::{Component, Node};
use xrack_testing::UiDriver;

const SOURCE: &str = include_str!("dynamic_columns.xr");

fn headers(scene: &Node) -> Result<Vec<&str>, &'static str> {
    let table = scene.find("report").ok_or("missing report table")?;
    let columns = &table
        .table_view()
        .header
        .as_ref()
        .ok_or("missing table header")?
        .columns;
    table
        .table_columns()
        .order
        .iter(columns.len())
        .map(|index| &columns[index])
        .filter(|column| column.is_visible())
        .map(|column| column.text("title").ok_or("missing table column title"))
        .collect()
}

#[test]
fn model_controls_columns_without_changing_edit_and_selection_identity() -> Result<(), &'static str>
{
    let prepared =
        xrack_compiler::prepare_preview(SOURCE, "dynamic_columns.xr", Default::default()).unwrap();
    let program = Program::from_module(&prepared.module).unwrap();
    let interpreted = program.create("DynamicColumnsDemo").unwrap();
    let mut compiled = DynamicColumnsDemo::new();

    assert_eq!(headers(&compiled.render_shared())?, ["Region", "Quantity"]);
    assert_eq!(
        headers(&interpreted.try_render().unwrap())?,
        ["Region", "Quantity"]
    );

    compiled.invoke_select_quantity();
    interpreted.invoke("select-quantity", &[]).unwrap();
    compiled.invoke_sort_quantity();
    interpreted.invoke("sort-quantity", &[]).unwrap();

    compiled.invoke_financial_view();
    interpreted.invoke("financial-view", &[]).unwrap();
    assert_eq!(
        headers(&compiled.render_shared())?,
        ["Amount", "Sales region", "Paid", "Orders"]
    );
    assert_eq!(
        headers(&interpreted.try_render().unwrap())?,
        ["Amount", "Sales region", "Paid", "Orders"]
    );
    assert_eq!(
        compiled.table_selection("report").unwrap().current_column(),
        Some(1)
    );
    assert_eq!(
        interpreted
            .table_selection("report")
            .unwrap()
            .current_column(),
        Some(1)
    );

    let size = Size::new(570.0, 258.0);
    let mut compiled = UiDriver::headless(compiled, size);
    let mut interpreted = UiDriver::headless(interpreted, size);
    compiled.update(|ui| ui.invoke_apply_orders());
    interpreted.update(|ui| {
        ui.invoke("apply-orders", &[]).unwrap();
    });
    compiled.fill_focused("42");
    interpreted.fill_focused("42");
    compiled.finish_table_edit();
    interpreted.finish_table_edit();
    let row = compiled.component().model_rows().row(2).unwrap();
    assert_eq!(row.totals.quantity, 42);
    let HostValue::RecordList(rows) = interpreted.component().get("rows").unwrap() else {
        panic!("expected record model");
    };
    let row = rows.model().row(2).unwrap();
    assert_eq!(
        row.field_path(&["totals".to_owned(), "quantity".to_owned()]),
        Some(&HostValue::Int(42))
    );

    compiled.update(|ui| ui.invoke_move_first());
    interpreted.update(|ui| {
        ui.invoke("move-first", &[]).unwrap();
    });
    assert_eq!(
        headers(compiled.scene())?,
        ["Sales region", "Paid", "Orders", "Amount"]
    );
    assert_eq!(headers(compiled.scene())?, headers(interpreted.scene())?);
    compiled.update(|ui| ui.invoke_hide_quantity());
    interpreted.update(|ui| {
        ui.invoke("hide-quantity", &[]).unwrap();
    });
    assert_eq!(
        headers(compiled.scene())?,
        ["Sales region", "Paid", "Amount"]
    );
    assert_eq!(headers(compiled.scene())?, headers(interpreted.scene())?);

    compiled.update(|ui| ui.model_columns().clear());
    interpreted.update(|ui| ui.record_model("columns").unwrap().model().clear());
    assert!(headers(compiled.scene())?.is_empty());
    assert!(headers(interpreted.scene())?.is_empty());
    compiled.update(|ui| ui.invoke_financial_view());
    interpreted.update(|ui| {
        ui.invoke("financial-view", &[]).unwrap();
    });
    assert_eq!(
        headers(compiled.scene())?,
        ["Amount", "Sales region", "Paid", "Orders"]
    );
    assert_eq!(headers(compiled.scene())?, headers(interpreted.scene())?);
    Ok(())
}

#[test]
fn descriptor_schema_is_checked() {
    let source = SOURCE.replace("title: string,", "title: int,");
    // A reachable column variable with a wrong role type must fail independently of widgets.
    let source = source
        .replace(r#"title: "Region""#, "title: 1")
        .replace(r#"title: "Quantity""#, "title: 2")
        .replace(r#"title: "Amount""#, "title: 3")
        .replace(r#"title: "Sales region""#, "title: 4")
        .replace(r#"title: "Paid""#, "title: 5")
        .replace(r#"title: "Orders""#, "title: 6");
    let error = xrack_compiler::prepare_preview(&source, "invalid_columns.xr", Default::default())
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("columns-model requires a string field named `title`"),
        "{error}"
    );
}
