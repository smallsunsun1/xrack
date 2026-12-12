//! Receiver methods shared by completion, hover, signature help and reference pages.
use super::MethodSpec;
use xrack_syntax::builtins::{self, ItemKind};
use xrack_syntax::builtins::{
    BuiltinSignature as BuiltinFunction, POSITION_CHILD_METHOD, VIEWPORT_MOVE_METHODS,
    camera_2d_methods, camera_viewport_methods, media_methods, navigation_move_methods,
    scene_view_methods, scroll_bar_methods, spatial_pose_methods, text_editor_methods,
};

fn viewport_move_methods(kind: &str) -> &'static [BuiltinFunction] {
    if crate::semantic::viewport_kind(kind) {
        VIEWPORT_MOVE_METHODS
    } else {
        &[]
    }
}

pub(crate) fn window_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !crate::semantic::is_window(kind) {
        return &[];
    }
    const fn command(name: &'static str, documentation: &'static str) -> BuiltinFunction {
        BuiltinFunction {
            name,
            parameters: &[],
            result: None,
            documentation,
        }
    }
    const METHODS: &[BuiltinFunction] = &[
        command(
            "scroll-to-top",
            "Returns the main vertical viewport of the active page or dialog to the top after layout. Other pages keep their positions.",
        ),
        command(
            "minimize",
            "Asks the window manager to minimize this window.",
        ),
        command(
            "maximize",
            "Asks the window manager to maximize this window.",
        ),
        command(
            "restore",
            "Restores this window to its normal presentation.",
        ),
        command("toggle-maximized", "Toggles maximization of this window."),
        command("toggle-full-screen", "Toggles full-screen presentation."),
        BuiltinFunction {
            name: "set-full-screen",
            parameters: &["enabled: bool"],
            result: None,
            documentation: "Requests or exits full-screen presentation.",
        },
    ];
    METHODS
}

fn child_position_methods(kind: &str) -> &'static [BuiltinFunction] {
    if crate::semantic::content_viewport(kind) {
        &[POSITION_CHILD_METHOD]
    } else {
        &[]
    }
}

fn row_key_methods(kind: &str) -> &'static [BuiltinFunction] {
    if crate::semantic::row_key_view(kind) {
        &[
            BuiltinFunction {
                name: "view-index-for-key",
                parameters: &["key: int"],
                result: Some("int"),
                documentation: "Returns the displayed index for a unique row key, or -1 if it is hidden or unavailable. Requires row-key-field.",
            },
            BuiltinFunction {
                name: "select-key",
                parameters: &["key: int"],
                result: None,
                documentation: "Selects a visible record by business key. Requires row-key-field.",
            },
            BuiltinFunction {
                name: "position-view-at-key",
                parameters: &["key: int", "alignment: ScrollAlignment"],
                result: None,
                documentation: "Positions a visible record by business key in the current model. Requires row-key-field.",
            },
        ]
    } else {
        &[]
    }
}

fn row_selection_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !crate::semantic::row_selection_view(kind) {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "is-row-selected",
            parameters: &["row: int"],
            result: Some("bool"),
            documentation: "Tests selection at a displayed row index, including rows outside the viewport.",
        },
        BuiltinFunction {
            name: "select-row",
            parameters: &["row: int"],
            result: None,
            documentation: "Replaces the selection with the record at this displayed index and moves the cursor.",
        },
        BuiltinFunction {
            name: "toggle-row",
            parameters: &["row: int"],
            result: None,
            documentation: "Toggles the record at this displayed index when multi-select is enabled.",
        },
        BuiltinFunction {
            name: "select-all",
            parameters: &[],
            result: None,
            documentation: "Selects the current filtered projection when multi-select is enabled.",
        },
        BuiltinFunction {
            name: "clear-selection",
            parameters: &[],
            result: None,
            documentation: "Clears the multi-selection and preserves the cursor.",
        },
    ]
}

fn batch_selection_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !crate::semantic::row_key_view(kind) && kind != "TreeView" {
        return &[];
    }
    &[BuiltinFunction {
        name: "select-keys",
        parameters: &["keys: [int]"],
        result: None,
        documentation: "Atomically replaces the multi-selection by model key, including hidden rows, and preserves the current item. Lists, grids, and tables require row-key-field. Tables require row selection.",
    }]
}

fn tree_selection_methods(kind: &str) -> &'static [BuiltinFunction] {
    if kind != "TreeView" {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "is-key-selected",
            parameters: &["key: int"],
            result: Some("bool"),
            documentation: "Checks whether the record with this key is selected, including retained selections in collapsed or filtered branches.",
        },
        BuiltinFunction {
            name: "select-key",
            parameters: &["key: int"],
            result: None,
            documentation: "Selects the displayed node with this key and replaces any existing multi-selection.",
        },
    ]
}

fn dynamic_methods(kind: &str) -> &'static [BuiltinFunction] {
    xrack_syntax::builtins::dynamic_component_methods(kind)
}

fn focus_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !crate::semantic::focus_property(kind, "has-focus") {
        return &[];
    }
    const METHODS: &[BuiltinFunction] = &[
        BuiltinFunction {
            name: "focus",
            parameters: &[],
            result: None,
            documentation: "Requests keyboard focus. RadioGroup targets its selected available option, or its first available option.",
        },
        BuiltinFunction {
            name: "clear-focus",
            parameters: &[],
            result: None,
            documentation: "Clears keyboard focus held by the receiver. On a RadioGroup, clears focus held by any of its options.",
        },
        BuiltinFunction {
            name: "open-popup",
            parameters: &[],
            result: None,
            documentation: "Requests the window to open this ComboBox popup and focus the control.",
        },
        BuiltinFunction {
            name: "close-popup",
            parameters: &[],
            result: None,
            documentation: "Requests the window to dismiss this ComboBox popup.",
        },
    ];
    if kind == "ComboBox" {
        METHODS
    } else {
        &METHODS[..2]
    }
}

use xrack_syntax::builtins::{game_action_methods, timer_methods};

fn button_methods(kind: &str) -> &'static [BuiltinFunction] {
    if !xrack_syntax::builtins::push_button(kind) {
        return &[];
    }
    &[
        BuiltinFunction {
            name: "click",
            parameters: &[],
            result: None,
            documentation: "Synchronously presses, releases, and activates a mounted, enabled button.",
        },
        BuiltinFunction {
            name: "animate-click",
            parameters: &[],
            result: None,
            documentation: "Presses the button and schedules activation after 100 ms. Calling again restarts the release timer.",
        },
        BuiltinFunction {
            name: "toggle",
            parameters: &[],
            result: None,
            documentation: "Changes checked state without activating the command. A repeated button uses the state of its current model row.",
        },
    ]
}

macro_rules! signature {
    ($name:literal, [$($p:literal),*], $result:expr) => {
        BuiltinFunction {name:$name, parameters:&[$($p),*],result:$result,documentation:""}
    };
}
fn commands(kind: ItemKind) -> &'static [BuiltinFunction] {
    match kind {
        ItemKind::ButtonGroup => &[signature!("set-check-state", ["state: CheckState"], None)],
        ItemKind::SwipeGestureHandler => &[signature!("cancel", [], None)],
        ItemKind::StandardTableView => &[signature!(
            "column-index-for-field",
            ["field: string"],
            Some("int")
        )],
        ItemKind::SplitView => &[
            signature!("save-state", [], Some("string")),
            signature!("restore-state", ["state: string"], None),
        ],
        ItemKind::TreeView => &[
            signature!("is-expanded", ["key: int"], Some("bool")),
            signature!("depth", ["key: int"], Some("int")),
            signature!("row-for-key", ["key: int"], Some("int")),
            signature!("expand", ["key: int"], None),
            signature!("collapse", ["key: int"], None),
            signature!("toggle-expanded", ["key: int"], None),
            signature!("expand-to", ["key: int"], None),
            signature!(
                "expand-recursively",
                ["key: int = -1", "depth: int = -1"],
                None
            ),
            signature!("collapse-recursively", ["key: int = -1"], None),
        ],
        ItemKind::Flickable => &[
            signature!("cancel-flick", [], None),
            signature!("return-to-bounds", [], None),
        ],
        _ => &[],
    }
}
const TABLE_METHODS: &[BuiltinFunction] = &[
    signature!("select-cell", ["row: int", "column: int"], None),
    signature!("set-current-cell", ["row: int", "column: int"], None),
    signature!("toggle-cell", ["row: int", "column: int"], None),
    signature!("edit-cell", ["row: int", "column: int"], None),
    signature!("select-row", ["row: int"], None),
    signature!("select-column", ["column: int"], None),
    signature!(
        "select-range",
        [
            "first-row: int",
            "first-column: int",
            "last-row: int",
            "last-column: int"
        ],
        None
    ),
    signature!("select-all", [], None),
    signature!("clear-selection", [], None),
    signature!("clear-sort", [], None),
    signature!("cancel-edit", [], None),
    signature!("undo", [], None),
    signature!("redo", [], None),
    signature!("sort-by", ["column: int", "descending: bool"], None),
    signature!("select-source-cell", ["source: int", "column: int"], None),
    signature!(
        "position-view-at-row",
        ["row: int", "alignment: ScrollAlignment"],
        None
    ),
    signature!(
        "position-view-at-column",
        ["column: int", "alignment: ScrollAlignment"],
        None
    ),
    signature!(
        "position-view-at-cell",
        [
            "row: int",
            "column: int",
            "horizontal: ScrollAlignment",
            "vertical: ScrollAlignment"
        ],
        None
    ),
    signature!(
        "position-view-at-source-cell",
        [
            "source: int",
            "column: int",
            "horizontal: ScrollAlignment",
            "vertical: ScrollAlignment"
        ],
        None
    ),
    signature!("move-column", ["from: int", "to: int"], None),
    signature!("move-row", ["from: int", "to: int"], None),
    signature!("set-row-height", ["row: int", "height: length"], None),
];
const INDEXED_METHODS: &[BuiltinFunction] = &[
    signature!("view-index-for-source", ["source: int"], Some("int")),
    signature!("source-index-for-view", ["index: int"], Some("int")),
    signature!("select-source-index", ["source: int"], None),
    signature!(
        "position-view-at-index",
        ["index: int", "alignment: ScrollAlignment"],
        None
    ),
    signature!(
        "position-view-at-source-index",
        ["source: int", "alignment: ScrollAlignment"],
        None
    ),
];

pub(super) fn for_item(item: ItemKind) -> Vec<MethodSpec> {
    use crate::semantic::{content_viewport, viewport_kind};
    let kind = item.name();
    let mut result = Vec::new();
    let mut add = |signature: &'static BuiltinFunction,
                   handler_only: bool,
                   repeated: bool,
                   inherited: bool| {
        result.push(MethodSpec {
            signature,
            handler_only,
            repeated,
            inherited,
        });
    };
    for method in item.declaration().methods.iter().chain(commands(item)) {
        add(method, method.result.is_none(), true, false);
    }
    if matches!(item, ItemKind::TableView | ItemKind::StandardTableView) {
        for method in TABLE_METHODS {
            add(method, true, true, false);
        }
    }
    if viewport_kind(kind) && !content_viewport(kind) {
        for method in INDEXED_METHODS {
            add(method, method.result.is_none(), true, false);
        }
    }
    for method in dynamic_methods(kind) {
        add(
            method,
            !matches!(
                method.name,
                "get" | "status" | "is-mounted" | "object-at" | "item"
            ),
            true,
            false,
        );
    }
    for method in media_methods(kind)
        .iter()
        .chain(game_action_methods(kind))
        .chain(scene_view_methods(kind))
    {
        add(method, false, true, false);
    }
    for method in spatial_pose_methods(builtins::scene_node_pose_owner(item))
        .chain(camera_2d_methods(item == ItemKind::Camera2D))
        .chain(camera_viewport_methods(item == ItemKind::Camera3D))
    {
        add(method, false, true, true);
    }
    for method in focus_methods(kind)
        .iter()
        .chain(text_editor_methods(kind))
        .chain(timer_methods(kind))
        .chain(window_methods(kind))
        .chain(scroll_bar_methods(kind))
        .chain(navigation_move_methods(kind))
        .chain(viewport_move_methods(kind))
        .chain(child_position_methods(kind))
    {
        add(method, true, true, false);
    }
    for method in button_methods(kind) {
        add(method, true, method.name == "toggle", false);
    }
    for method in row_selection_methods(kind)
        .iter()
        .chain(tree_selection_methods(kind))
        .chain(row_key_methods(kind))
        .chain(batch_selection_methods(kind))
    {
        add(method, method.result.is_none(), true, false);
    }
    result
}
