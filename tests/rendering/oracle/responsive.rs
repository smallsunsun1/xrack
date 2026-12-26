use frame_cases::Result;
use xrack_layout::Size;
use xrack_runtime::{Component, Value};
use xrack_testing::UiDriver;

const SOURCE: &str = include_str!("responsive.xr");

fn mounted_id<C: Component>(ui: &UiDriver<C>, item: &str) -> Result<xrack_runtime::MountedItemId> {
    ui.node(item)
        .mounted_item()
        .map(|mount| mount.id())
        .ok_or_else(|| format!("missing mount for {item}").into())
}

fn interact<C: Component>(
    component: C,
    wide: impl Fn(&mut C, bool),
    tools: impl Fn(&mut C, bool),
    saves: impl Fn(&C) -> i64,
) -> Result {
    let mut ui = UiDriver::headless(component, Size::new(360., 160.));
    let original = ui.find_path("editor")?;
    let id = mounted_id(&ui, "editor")?;
    assert_eq!(ui.bounds("editor").width, 220.);
    ui.click("editor");
    ui.fill_focused("keep this edit");
    assert_eq!(ui.node("editor").text("text"), Some("keep this edit"));
    ui.update(|app| wide(app, false));
    assert_ne!(ui.find_path("editor")?, original);
    assert_eq!(mounted_id(&ui, "editor")?, id);
    assert_eq!(ui.focused(), Some("editor"));
    assert_eq!(ui.bounds("editor").width, 180.);
    assert!(ui.keyboard_context_menu());
    assert!(ui.click_menu_row("Undo"));
    assert_eq!(ui.node("editor").text("text"), Some("first"));
    ui.update(|app| wide(app, true));
    assert!(ui.keyboard_context_menu());
    assert!(ui.click_menu_row("Redo"));
    assert_eq!(ui.node("editor").text("text"), Some("keep this edit"));
    ui.click("save");
    ui.update(|app| wide(app, false));
    ui.click("save");
    assert_eq!(saves(ui.component()), 2);
    ui.update(|app| tools(app, false));
    assert!(ui.find_path("save").is_err());
    ui.update(|app| tools(app, true));
    ui.click("save");
    assert_eq!(saves(ui.component()), 3);
    ui.click("editor");
    ui.edit_focused(xrack_layout::EditAction::SelectAll);
    assert_eq!(
        ui.input()
            .editor
            .as_ref()
            .ok_or("missing editor selection")?
            .selection("keep this edit"),
        0.."keep this edit".len()
    );
    assert!(ui.begin_composition(42));
    assert!(ui.update_composition(42, "pin"));
    ui.update(|app| wide(app, true));
    assert_eq!(ui.focused(), Some("editor"));
    assert!(ui.finish_composition(42, "拼"));
    assert_eq!(ui.node("editor").text("text"), Some("拼"));
    assert!(!ui.finish_composition(42, "duplicate"));
    Ok(())
}

#[test]
fn editor_keeps_identity_history_and_event_routes_across_layouts() -> Result {
    let compiled = xrack_compiler::compile(SOURCE, "responsive.xr")?;
    let instance = xrack_interpreter::load_mlir(&compiled.mlir)?.create("ResponsiveEditor")?;
    interact(
        responsive_layout_ui::ResponsiveEditor::new(),
        |ui, v| ui.set_wide(v),
        |ui, v| ui.set_show_tools(v),
        |ui| ui.get_saves(),
    )?;
    interact(
        instance,
        |ui, v| ui.set("wide", Value::Bool(v)).unwrap(),
        |ui, v| ui.set("show-tools", Value::Bool(v)).unwrap(),
        |ui| match ui.get("saves").unwrap() {
            Value::Int(v) => v,
            _ => panic!("unexpected counter"),
        },
    )
}

#[test]
fn compiled_constraints_reach_both_renderers_and_expire_after_mutation() -> Result {
    use xrack_runtime::LayoutDependencies as Dep;
    let compiled = xrack_compiler::compile(SOURCE, "responsive.xr")?;
    let live = xrack_interpreter::load_mlir(&compiled.mlir)?.create("ConstraintGrid")?;
    let a = responsive_layout_ui::ConstraintGrid::new().render();
    let b = live.try_render()?;
    for scene in [&a, b.as_ref()] {
        let mut grid = scene.find("grid").unwrap().clone();
        let plan = grid
            .layout_dependencies()
            .ok_or("missing grid dependencies")?;
        assert_eq!(
            plan.local() & (Dep::CHILD_METRICS | Dep::SIBLING_PLACEMENT),
            24
        );
        assert!(plan.depends_on(Dep::HEIGHT_FOR_WIDTH));
        assert!(plan.depends_on(Dep::PARENT_WIDTH));
        grid.children[0]
            .properties
            .insert("height", xrack_runtime::Percent(0.5).into());
        assert!(grid.layout_dependencies().is_none());
    }
    assert_eq!(
        a.find("grid").unwrap().layout_dependencies(),
        b.find("grid").unwrap().layout_dependencies()
    );
    Ok(())
}

#[test]
fn rejects_invalid_proxy_targets() {
    for (body, needle) in [
        ("LayoutItemProxy {}", "requires target"),
        (
            "LayoutItemProxy { target: missing; }",
            "unknown layout target",
        ),
        (
            "entry := LineEdit {} LayoutItemProxy {target: \"entry\";}",
            "item id",
        ),
        (
            "region := Rectangle { LayoutItemProxy {target: region;} }",
            "ancestor",
        ),
    ] {
        let source = format!("export component Demo inherits Window {{ {body} }}");
        let message = xrack_compiler::compile(&source, "invalid.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(message.contains(needle), "{source}: {message}");
    }
}

fn exercise_panel<C: Component>(
    app: C,
    set: impl Fn(&mut C, bool, bool),
    count: impl Fn(&C) -> i64,
) -> Result {
    let mut ui = UiDriver::headless(app, Size::new(360., 180.));
    assert_eq!(ui.bounds("apply").x, 0.);
    let id = mounted_id(&ui, "apply")?;
    ui.click("apply");
    assert_eq!(count(ui.component()), 1);
    ui.update(|app| set(app, false, true));
    assert_eq!(ui.bounds("apply").x, 160.);
    assert_eq!(mounted_id(&ui, "apply")?, id);
    ui.click("apply");
    assert_eq!(count(ui.component()), 2);
    ui.update(|app| set(app, false, false));
    assert!(ui.find_path("apply").is_err());
    ui.update(|app| set(app, true, false));
    assert_eq!(mounted_id(&ui, "apply")?, id);
    ui.click("apply");
    assert_eq!(count(ui.component()), 3);
    Ok(())
}
#[test]
fn nested_component_moves_once_and_survives_a_gap_without_active_slots() -> Result {
    let compiled = xrack_compiler::compile(SOURCE, "responsive.xr")?;
    let live = xrack_interpreter::load_mlir(&compiled.mlir)?.create("PlacementDemo")?;
    exercise_panel(
        responsive_layout_ui::PlacementDemo::new(),
        |app, x, y| {
            app.set_primary(x);
            app.set_secondary(y);
        },
        |app| app.get_count(),
    )?;
    exercise_panel(
        live,
        |app, x, y| {
            app.set("primary", Value::Bool(x)).unwrap();
            app.set("secondary", Value::Bool(y)).unwrap();
        },
        |app| match app.get("count").unwrap() {
            Value::Int(n) => n,
            _ => panic!("missing count"),
        },
    )
}
