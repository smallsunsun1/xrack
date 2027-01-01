//! Component mounting, navigation, game input, sound and text commands.

use super::*;

pub(super) const COMPONENT_IS_MOUNTED: BuiltinSignature = BuiltinSignature {
    name: "is-mounted",
    parameters: &["handle"],
    result: Some("bool"),
    documentation: "Checks whether the original component is ready in this container.",
};

pub(super) const COMPONENT_GET: BuiltinSignature = BuiltinSignature {
    name: "get",
    parameters: &["handle", "property: string", "fallback"],
    result: Some("property type"),
    documentation: "Reads a public property while the handle is mounted.",
};

pub(super) const COMPONENT_SET: BuiltinSignature = BuiltinSignature {
    name: "set",
    parameters: &["handle", "property: string", "value"],
    result: Some("bool"),
    documentation: "Writes a public input on the mounted component.",
};

pub(super) const COMPONENT_CALL: BuiltinSignature = BuiltinSignature {
    name: "call",
    parameters: &["handle", "callback: string", "arguments..."],
    result: Some("callback result"),
    documentation: "Invokes the mounted component; a returning callback also takes a fallback before its arguments.",
};

pub const DYNAMIC_CONTAINER_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "mount",
        parameters: &["component initializer"],
        result: Some("component handle"),
        documentation: "Creates a typed component and appends it to this container.",
    },
    BuiltinSignature {
        name: "mount-async",
        parameters: &["component initializer"],
        result: Some("component handle"),
        documentation: "Queues component construction and returns a pending handle.",
    },
    BuiltinSignature {
        name: "mount-url",
        parameters: &["source: string"],
        result: Some("ExternalComponentHandle"),
        documentation: "Loads a component file or URL into this container.",
    },
    BuiltinSignature {
        name: "status",
        parameters: &["handle"],
        result: Some("string"),
        documentation: "Returns null, loading, ready, or error for this handle.",
    },
    COMPONENT_IS_MOUNTED,
    COMPONENT_GET,
    COMPONENT_SET,
    COMPONENT_CALL,
    BuiltinSignature {
        name: "remove",
        parameters: &["handle"],
        result: Some("bool"),
        documentation: "Unmounts the child and invalidates its handle.",
    },
    BuiltinSignature {
        name: "move",
        parameters: &["handle", "index: int"],
        result: Some("bool"),
        documentation: "Moves the child to a zero-based index and retains its state.",
    },
];

pub const CAMERA_2D_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "map-to-world",
        parameters: &["point: point2d", "fallback?: point2d"],
        result: Some("point2d"),
        documentation: "Converts a viewport-local point to the game world using the camera's committed layout.",
    },
    BuiltinSignature {
        name: "map-from-world",
        parameters: &["point: point2d", "fallback?: point2d"],
        result: Some("point2d"),
        documentation: "Projects a game-world point to local viewport coordinates. The result can be outside the viewport.",
    },
];

pub const GAME_ACTION_FIELDS: &[(&str, Type)] = &[("action", Type::String), ("key", Type::String)];

pub const GAMEPAD_CHANGED: &str = "gamepad-changed";
pub const APPLICATION_STATE_PROPERTY: &str = "application-state";
pub const APPLICATION_STATE_CHANGED: &str = "application-state-changed";
pub const VIEWPORT_MOVE_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "scroll-to",
        parameters: &["x: length", "y: length"],
        result: None,
        documentation: "Moves to a logical position on each axis after layout.",
    },
    BuiltinSignature {
        name: "scroll-by",
        parameters: &["dx: length", "dy: length"],
        result: None,
        documentation: "Moves by a signed logical distance on each axis. Multiple requests apply in order after layout.",
    },
];

pub const MOVE_NAVIGATION_ITEM: BuiltinSignature = BuiltinSignature {
    name: "move-item",
    parameters: &["from: int", "to: int"],
    result: None,
    documentation: "Moves the original row in the writable navigation model. Indices are zero-based. Selection follows the moved records.",
};

pub fn navigation_move_event(kind: &str) -> Option<&'static str> {
    ItemKind::from_name(kind).and_then(item_navigation_move_event)
}

pub fn item_navigation_move_event(kind: ItemKind) -> Option<&'static str> {
    match kind {
        ItemKind::TabBar | ItemKind::TabWidget => Some("tab-moved"),
        ItemKind::SwipeView => Some("page-moved"),
        _ => None,
    }
}

pub const POSITION_CHILD_METHOD: BuiltinSignature = BuiltinSignature {
    name: "position-view-at-child",
    parameters: &[
        "child: element",
        "horizontal: ScrollAlignment",
        "vertical: ScrollAlignment",
    ],
    result: None,
    documentation: "Positions the view at a named descendant after layout. The two alignments use logical directions.",
};

pub const SOUND_SPATIAL_FIELDS: &[(&str, Type)] = &[
    ("spatial-mode", Type::String),
    ("position-2d", Type::Point2D),
    ("listener-position-2d", Type::Point2D),
    ("listener-right-2d", Type::Vector2D),
    ("emitter-forward-2d", Type::Vector2D),
    ("reference-distance-2d", Type::Length),
    ("distance-cutoff-2d", Type::Length),
    ("position", Type::Point3D),
    ("listener-position", Type::Point3D),
    ("listener-right", Type::Vector3D),
    ("emitter-forward", Type::Vector3D),
    ("reference-distance", Type::Float),
    ("distance-cutoff", Type::Float),
    ("distance-model", Type::String),
    ("manual-attenuation", Type::Float),
    ("directivity", Type::Float),
    ("directivity-order", Type::Float),
    ("occlusion-attenuation", Type::Float),
];

pub const SOUND_SPATIAL_MODES: &[(&str, &str)] = &[
    ("2d", "Planar positions and distances in logical pixels"),
    ("3d", "World positions and distances in scene units"),
];

pub const SOUND_DISTANCE_MODELS: &[(&str, &str)] = &[
    (
        "logarithmic",
        "Inverse-distance gain with a smooth falloff to the cutoff",
    ),
    (
        "linear",
        "Linear gain between the reference distance and cutoff",
    ),
    ("manual", "Use manual-attenuation independently of distance"),
];

pub const TEXT_SELECTION_PROPERTIES: &[&str] = &[
    "cursor-offset",
    "selection-start-offset",
    "selection-end-offset",
    "selected-text",
];

pub const VIEW_COUNT_PROPERTIES: &[&str] = &["row-count", "source-row-count"];

pub const TEXT_COMMAND_PROPERTIES: &[&str] = &["can-undo", "can-redo", "can-cut", "can-copy"];

pub fn text_editor(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_editor)
}

pub fn item_text_editor(kind: ItemKind) -> bool {
    kind.declaration()
        .has(crate::item_schema::Capability::TextEditing)
}

pub fn text_selection_kind(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_selection_kind)
}

pub fn item_text_selection_kind(kind: ItemKind) -> bool {
    item_text_editor(kind)
        || kind
            .declaration()
            .has(crate::item_schema::Capability::SelectableText)
}

/// Bindings used by a text editor's final submission status.
pub const TEXT_SUBMISSION_INPUTS: &[&str] = &[
    "text",
    "input-type",
    "decimal-separator",
    "maximum-length",
    "input-mask",
    "input-pattern",
    "minimum-length",
    "minimum-value",
    "maximum-value",
    "decimals",
    "submit-when",
];

pub fn text_submission_editor(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_submission_editor)
}

pub fn item_text_submission_editor(kind: ItemKind) -> bool {
    item_text_submission_single_line(kind) || matches!(kind.behavior(), B::MultilineEntry)
}

pub fn text_submission_single_line(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_submission_single_line)
}

pub fn item_text_submission_single_line(kind: ItemKind) -> bool {
    matches!(kind.behavior(), B::TextEntry | B::ComboBox)
}

pub fn editing_finished_editor(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_editing_finished_editor)
}

pub fn item_editing_finished_editor(kind: ItemKind) -> bool {
    item_text_submission_editor(kind)
}

pub fn text_mask_editor(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_mask_editor)
}

pub fn item_text_mask_editor(kind: ItemKind) -> bool {
    item_text_submission_single_line(kind)
}

/// Rules that are evaluated when checking the final value rather than rendering an editor.
pub fn text_submission_rule(kind: &str, name: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(|kind| item_text_submission_rule(kind, name))
}

pub fn item_text_submission_rule(kind: ItemKind, name: &str) -> bool {
    let single_line = matches!(
        kind,
        ItemKind::TextInput | ItemKind::LineEdit | ItemKind::ComboBox
    );
    (single_line || matches!(kind.behavior(), B::MultilineEntry))
        && matches!(name, "minimum-length" | "submit-when")
        || single_line && matches!(name, "minimum-value" | "maximum-value" | "decimals")
}
