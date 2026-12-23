//! Intrinsic windows.
use super::*;

builtin_item!(
    ACTION => Action,
    [],
    [],
    properties {
        "checkable": Bool => Binding,
        "checked": Bool => TwoWay,
        "enabled": Bool => Binding,
        "group": String => Binding with Target(ActionGroup),
        "icon": Image => Binding,
        "shortcut": String => Binding,
        "text": String => Binding,
        "value": String => Binding with Target(GroupValue),
    }
    events {
        "activated"(),
    }
);

builtin_item!(
    ACTION_GROUP => ActionGroup,
    [],
    [],
    properties {
        "current-value": String => TwoWay as ReadOnly,
        "enabled": Bool => Binding,
        "exclusive": Bool => Binding,
    }
    events {
        "activated"(String),
    }
);

builtin_item!(
    APPLICATION_WINDOW => Window,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, WINDOW],
    [Window],
    properties {
        "available-height": Length => ReadOnly,
        "available-width": Length => ReadOnly,
    }
    events {
        "application-state-changed"(ApplicationState),
        "close-requested"() -> Bool,
        "gamepad-changed"("device": Int, "connected": Bool, "left-stick": Vector3D, "right-stick": Vector3D, "buttons": Int, "left-trigger": Float, "right-trigger": Float),
    }
);

builtin_item!(
    CONTEXT_MENU_AREA => Pointer,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "enabled": Bool => Binding,
    }
    events {}
);

builtin_item!(
    DIALOG => Dialog,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, BORDER_CORNERS, BORDER, FONT, SURFACE_CONTROL],
    [],
    properties {
        "close-on-escape": Bool => Binding,
        "close-on-outside": Bool => Binding,
        "color": Color => Binding,
        "open": Bool => TwoWay,
        "title": String => Binding,
    }
    events {
        "accepted"(),
        "applied"(),
        "discarded"(),
        "help-requested"(),
        "rejected"(),
        "reset"(),
    }
);

builtin_item!(
    DIALOG_BUTTON => DialogButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, SURFACE_CONTROL],
    [Focusable],
    properties {
        "color": Color => Binding,
        "flat": Bool => Binding affects Paint,
        "padding": Length => Binding,
        "primary": Bool => Binding,
        "role": DialogRole => Binding,
        "text": String => Binding,
    }
    events {}
);

builtin_item!(
    DIALOG_BUTTON_BOX => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {
        "enabled": Bool => Binding,
        "wrap": Bool => Binding,
    }
    events {}
);

builtin_item!(
    DRAWER => Drawer,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, BORDER_CORNERS, BORDER, FONT, SURFACE_CONTROL],
    [],
    properties {
        "close-on-escape": Bool => Binding,
        "close-on-outside": Bool => Binding,
        "color": Color => Binding,
        "drag-margin": Length => Binding,
        "edge": DrawerEdge => Binding,
        "open": Bool => TwoWay,
        "title": String => Binding,
    }
    events {
        "closed"(),
        "opened"(),
    }
);

builtin_item!(
    FILE_DIALOG => Platform,
    [],
    [],
    properties {
        "directory": String => Binding,
        "enabled": Bool => Binding,
        "export-source": String => Binding,
        "file-name": String => Binding,
        "mode": FileDialogMode => Binding,
        "name-filters": StringList => Binding,
        "pending": Bool => Output,
        "selected-file": String => Output,
        "selected-files": StringList => Output,
        "title": String => Binding,
    }
    events {
        "accepted"(StringList),
        "canceled"(),
        "exported"(),
        "failed"(String),
    }
    methods methods::FILE_DIALOG
);

builtin_item!(
    FOCUS_SCOPE => FocusScope,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, SURFACE_CONTROL],
    [Focusable, GameActions],
    properties {
        "focus-on-click": Bool => Binding,
        "focus-on-tab-navigation": Bool => Binding,
        "focus-within": Bool => ReadOnly,
        "game-actions": RecordList("GameKey") => Binding via GameActions,
        "game-enabled": Bool => Binding,
        "game-key-capture": Bool => Binding,
        "initial-focus": String => Binding,
        "restore-focus": Bool => Binding,
    }
    events {
        "capture-key-pressed"(KeyEvent) -> EventResult,
        "capture-key-released"(KeyEvent) -> EventResult,
        "focus-changed-event"(FocusReason),
        "focus-gained"(FocusReason),
        "focus-lost"(FocusReason),
        "focus-within-changed"(Bool, FocusReason),
        "key-pressed"(KeyEvent) -> EventResult,
        "key-released"(KeyEvent) -> EventResult,
    }
);

builtin_item!(
    MENU => Menu,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT],
    [],
    properties {
        "enabled": Bool => Binding,
        "title": String => Binding,
    }
    events {}
);

builtin_item!(
    MENU_BAR => Menu,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, SURFACE_CONTROL],
    [],
    properties {}
    events {}
);

builtin_item!(
    MENU_ITEM => MenuItem,
    [ANCHORS, GEOMETRY, GRID_CELL, ACCESSIBILITY, FONT, MENU],
    [],
    properties {
        "action": String => Binding with Target(Action),
        "checkable": Bool => Binding,
        "checked": Bool => TwoWay,
        "enabled": Bool => Binding,
        "icon": Image => Binding,
        "shortcut": String => Binding,
        "text": String => Binding,
    }
    events {
        "activated"(),
    }
);

builtin_item!(
    MENU_SEPARATOR => Menu,
    [ANCHORS, GEOMETRY, GRID_CELL, ACCESSIBILITY, MENU],
    [],
    properties {}
    events {}
);

builtin_item!(
    MESSAGE_DIALOG => Platform,
    [],
    [],
    properties {
        "buttons": MessageButtons => Binding,
        "enabled": Bool => Binding,
        "informative-text": String => Binding,
        "level": MessageLevel => Binding,
        "pending": Bool => Output,
        "text": String => Binding,
        "title": String => Binding,
    }
    events {
        "accepted"(),
        "failed"(String),
        "finished"(StandardButtonKind),
        "rejected"(),
    }
    methods methods::FILE_DIALOG
);

builtin_item!(
    POPUP_WINDOW => Popup,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, PANEL],
    [],
    properties {
        "anchor-gap": Length => Binding,
        "close-on-escape": Bool => Binding,
        "close-on-outside": Bool => Binding,
        "dim": Bool => Binding,
        "focus": Bool => Binding,
        "modal": Bool => Binding,
        "open": Bool => TwoWay,
        "placement": PopupPlacement => Binding,
    }
    events {
        "closed"(),
        "opened"(),
    }
    methods methods::POPUP_WINDOW
);

builtin_item!(
    SECONDARY_WINDOW => SecondaryWindow,
    [],
    [],
    properties {
        "visible": Bool => TwoWay,
    }
    events {}
    methods methods::SECONDARY_WINDOW
);

builtin_item!(
    SHORTCUT => Shortcut,
    [GEOMETRY],
    [],
    properties {
        "action": String => Binding with Target(Action),
        "auto-repeat": Bool => Binding,
        "enabled": Bool => Binding,
        "focus-within": Bool => Binding,
        "layout-direction": LayoutDirection => Binding,
        "sequence": String => Binding,
        "sequences": StringList => Binding,
        "visible": Bool => Binding,
    }
    events {
        "activated"(),
        "activated-ambiguously"(),
    }
);

builtin_item!(
    SYSTEM_TRAY_ICON => Platform,
    [],
    [],
    properties {
        "icon": Image => Binding,
        "icon-template": Bool => Binding,
        "title": String => Binding,
        "tooltip": String => Binding,
        "visible": Bool => Binding,
    }
    events {
        "clicked"(),
    }
);

builtin_item!(
    WINDOW => Window,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, WINDOW],
    [Window],
    properties {}
    events {
        "application-state-changed"(ApplicationState),
        "close-requested"() -> Bool,
        "gamepad-changed"("device": Int, "connected": Bool, "left-stick": Vector3D, "right-stick": Vector3D, "buttons": Int, "left-trigger": Float, "right-trigger": Float),
    }
);

builtin_item!(
    WINDOW_MOVE_AREA => Pointer,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "enabled": Bool => Binding,
    }
    events {}
);
