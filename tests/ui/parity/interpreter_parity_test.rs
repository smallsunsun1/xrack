#![cfg(test)]

mod cases;

mod parity_navigation;

mod interpreter_examples;
#[allow(dead_code)]
use xrack_runtime::ItemKind;
use xrack_testing as ui_driver;

use counter_ui::Counter;
use parity_support::assert_same_scene;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{Component, ComponentExt, Node, Value};

fn assert_same_counter(interpreted: &Instance, generated: &Counter) {
    assert_eq!(
        interpreted.get("doubled").unwrap(),
        Value::Int(generated.get_doubled())
    );
    assert_same_scene(&interpreted.try_render().unwrap(), &generated.render());
}

fn direct_dispatch_fixture() -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create("DirectDispatchScene")
        .unwrap()
}

fn standalone_fixture(path: &str, name: &str, resources: &[&str]) -> std::path::PathBuf {
    use std::{fs, path::Path};

    let directory = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join(format!("xrack-mlir-{}-{name}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let base = Path::new(path).parent().unwrap();
    for resource in resources {
        let copy = directory.join(resource);
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::copy(base.join(resource), copy).unwrap();
    }
    let source = fs::read_to_string(path).unwrap();
    let module = xrack_compiler::prepare_preview(&source, path, Default::default())
        .unwrap()
        .module;
    let file = directory.join("standalone.mlir");
    fs::write(&file, module.to_mlir()).unwrap();
    file
}

fn standalone_media_module(name: &str) -> std::path::PathBuf {
    standalone_fixture(
        "examples/media/media.xr",
        name,
        &[
            "assets/color-mask.png",
            "assets/landscape.png",
            "assets/nine-slice.svg",
            "assets/orbit.svg",
            "assets/pulse.gif",
            "assets/sprite-atlas.png",
        ],
    )
}

struct FixedText;

impl xrack_layout::TextMeasurer for FixedText {
    fn measure(&mut self, text: &str, font_size: f32, width: f32) -> xrack_layout::Size {
        xrack_layout::Size::new(
            (text.chars().count() as f32 * font_size * 0.55).min(width),
            font_size * 1.4,
        )
    }
}

fn interpret_list_fixture(name: &str) -> Instance {
    let source = include_str!("../../../examples/list/list.xr");
    let preview = xrack_compiler::prepare_preview(source, "list.xr", Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn prepare_list(
    component: &impl Component,
    input: &xrack_layout::Interaction,
    size: xrack_layout::Size,
) -> (std::rc::Rc<Node>, xrack_layout::LayoutNode) {
    xrack_layout::prepare_scene_with_input(
        component,
        component.render_shared(),
        size,
        &mut FixedText,
        input,
    )
}

fn interpret_table_fixture(name: &str) -> Instance {
    let source = include_str!("../../../examples/table/table.xr");
    let preview = xrack_compiler::prepare_preview(source, "table.xr", Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn table_row_selection_fixture() -> (Instance, expressions_ui::TableRowSelectionParity) {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TableRowSelectionParity")
        .unwrap();
    (actual, expressions_ui::TableRowSelectionParity::new())
}

fn interpret_paste_bounds_fixture() -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create("PasteBoundsParity")
        .unwrap()
}

fn interpret_stateful_paste_fixture() -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create("StatefulPasteParity")
        .unwrap()
}

fn interpret_stepper_fixture(name: &str) -> Instance {
    let source = include_str!("../../../examples/stepper/stepper.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "stepper.xr", Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn callback_replacement_fixture() -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create("CallbackReplacementParity")
        .unwrap()
}

fn interpret_tree_fixture(name: &str) -> Instance {
    let source = include_str!("../../../examples/tree/tree.xr");
    let preview = xrack_compiler::prepare_preview(source, "tree.xr", Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn tree_keys(scene: &Node, path: &[usize]) -> Vec<i64> {
    scene
        .at_path(path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.key)
        .collect()
}

fn tree_disclosure(
    scene: &Node,
    path: &[usize],
    key: i64,
    expanded: bool,
) -> xrack_runtime::ControlAction {
    let tree = scene
        .at_path(path)
        .unwrap()
        .tree_view()
        .snapshot
        .as_ref()
        .unwrap();
    let row = tree.rows()[tree.visible_index(key).unwrap()].row;
    xrack_runtime::ControlAction::Tree(xrack_runtime::TreeAction::SetExpanded {
        key,
        row,
        expanded,
    })
}

fn tree_input_fixture() -> (Instance, expressions_ui::TreeInputParity) {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("TreeInputParity")
        .unwrap();
    (actual, expressions_ui::TreeInputParity::new())
}

fn interpret_split_fixture(name: &str) -> Instance {
    let source = include_str!("../../../examples/split/split.xr");
    let preview = xrack_compiler::prepare_preview(source, "split.xr", Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn split_widths(layout: &xrack_layout::LayoutNode) -> [f32; 3] {
    let split = layout.at_path(&[0, 2]).unwrap();
    std::array::from_fn(|index| split.children[index].bounds.width)
}

fn interpret_controls_fixture(name: &str) -> Instance {
    let source = include_str!("../../../examples/controls/controls.xr");
    let preview =
        xrack_compiler::prepare_preview(source, "controls.xr", Default::default()).unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn sync_test_timers(
    queue: &mut xrack_runtime::TimerQueue,
    component: &impl Component,
    now: std::time::Instant,
) {
    let input = xrack_layout::Interaction::default();
    let mut cache = xrack_layout::FrameCache::default();
    let size = xrack_layout::Size::new(460.0, 240.0);
    let frame = cache.prepare(component.render_shared(), size, &input, |scene| {
        xrack_layout::prepare_scene_with_input(
            component,
            scene,
            size,
            &mut ui_driver::FixedText,
            &input,
        )
    });
    queue.sync(now, frame.window_effects().timers());
}

fn interpret_menu_fixture(component: &str) -> Instance {
    let file = "examples/menu/menu.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../examples/menu/menu.xr"),
        file,
        Default::default(),
    )
    .unwrap();
    let assets = xrack_compiler::load_preview_assets(&preview.module, file).unwrap();
    Program::from_module_with_assets(
        &preview.module,
        None,
        None,
        assets
            .images
            .into_iter()
            .map(|(name, image)| (name, image.into_image_asset()))
            .collect(),
    )
    .unwrap()
    .create(component)
    .unwrap()
}

fn deliver_shortcut(
    ui: &mut impl Component,
    input: &mut xrack_layout::Interaction,
    key: &str,
    repeat: bool,
    size: xrack_layout::Size,
    now: std::time::Instant,
) -> xrack_layout::ShortcutOutcome {
    use xrack_layout::ShortcutOutcome;

    let (scene, layout) = prepare_list(ui, input, size);
    input.reconcile(&scene, &layout);
    let outcome = input.shortcut_press(&scene, &layout, key.parse().unwrap(), repeat, now);
    let deliveries = match &outcome {
        ShortcutOutcome::Activate(action) => std::slice::from_ref(action),
        ShortcutOutcome::Ambiguous(actions) => actions,
        _ => &[],
    };
    for action in deliveries {
        assert!(ui.control_at(&scene, &action.path, action.action));
    }
    outcome
}

fn interpret_form_fixture(component: &str) -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../examples/form/form.xr"),
        "examples/form/form.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(component)
        .unwrap()
}

fn search_input_fixture() -> (Instance, expressions_ui::SearchInputParity) {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../language/expressions.xr"),
        "expressions.xr",
        Default::default(),
    )
    .unwrap();
    let actual = Program::from_module(&preview.module)
        .unwrap()
        .create("SearchInputParity")
        .unwrap();
    (actual, expressions_ui::SearchInputParity::new())
}

fn navigation_fixture_shortcut(
    ui: &mut dyn Component,
    input: &mut xrack_layout::Interaction,
    scene: &Node,
    frame: &xrack_layout::LayoutNode,
    sequence: &str,
) {
    let xrack_layout::ShortcutOutcome::Activate(event) = input.shortcut_press(
        scene,
        frame,
        sequence.parse().unwrap(),
        false,
        std::time::Instant::now(),
    ) else {
        panic!("the {sequence} shortcut should be active");
    };
    assert!(ui.control_at(scene, &event.path, event.action));
}

fn interpret_navigation_fixture(name: &str) -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../examples/navigation/navigation.xr"),
        "navigation.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}

fn rename_mlir_view_key(text: &str, component: &str, id: &str, key: &str) -> String {
    let symbol = format!("sym_name = \"{component}\"");
    let declaration = text.find(&symbol).unwrap();
    let start = text[..declaration].rfind('\n').unwrap() + 1;
    let end = declaration + text[declaration..].find("\n  })").unwrap();
    let body = &text[start..end];
    let renamed = body.replace(
        &format!("id = \"{id}\", key = \"{id}\""),
        &format!("id = \"{id}\", key = \"{key}\""),
    );
    assert_ne!(renamed, body);
    let renamed = renamed.replace(&format!("owner = \"{id}\""), &format!("owner = \"{key}\""));
    format!("{}{renamed}{}", &text[..start], &text[end..])
}

fn interpret_layout_fixture(name: &str) -> Instance {
    let preview = xrack_compiler::prepare_preview(
        include_str!("../../../examples/layout/layout.xr"),
        "layout.xr",
        Default::default(),
    )
    .unwrap();
    Program::from_module(&preview.module)
        .unwrap()
        .create(name)
        .unwrap()
}
