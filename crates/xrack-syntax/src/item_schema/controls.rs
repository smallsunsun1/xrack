//! Intrinsic controls.
use super::*;

builtin_item!(
    BUSY_INDICATOR => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "animated": Bool => Binding,
        "color": Color => Binding,
        "enabled": Bool => Binding,
        "running": Bool => Binding,
        "stroke-width": Length => Binding,
        "track-color": Color => Binding,
    }
    events {}
);

builtin_item!(
    BUTTON => PushButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, BUTTON],
    [Focusable, Clickable],
    properties {
        "checked": Bool => TwoWay as Effective,
    }
    events {
        "canceled"(),
        "clicked"(),
        "double-clicked"(),
        "press-and-hold"(),
        "pressed"(),
        "released"(),
        "toggled"(),
    }
);

builtin_item!(
    CONTROL_BACKGROUND => Part,
    [BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {
        "opacity": Float => Binding,
        "visible": Bool => Binding,
    }
    events {}
);

builtin_item!(
    BUTTON_CONTENT => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    BUTTON_GROUP => ButtonGroup,
    [GROUP_SELECTION],
    [],
    properties {
        "accessible-name": String => Binding affects Accessibility,
        "check-state": CheckState => ReadOnly,
        "exclusive": Bool => Binding,
    }
    events {
        "selected"(String),
    }
    methods methods::BUTTON_GROUP
);

builtin_item!(
    CONTROL_FRAME => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, EDGE_PADDING, SURFACE_CONTROL],
    [],
    properties {
        "available-height": Length => ReadOnly,
        "available-width": Length => ReadOnly,
        "clip": Bool => Binding,
        "content-height": Length => Binding,
        "content-width": Length => Binding,
        "padding": Length => Binding,
    }
    events {}
);

builtin_item!(
    DELAY_BUTTON => DelayButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, PRESSABLE],
    [Focusable],
    properties {
        "checked": Bool => TwoWay,
        "delay": Int => Binding,
        "progress-color": Color => Binding,
    }
    events {
        "activated"(),
    }
);

builtin_item!(
    DYNAMIC_CONTAINER => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [Dynamic],
    properties {}
    events {
        "mounted"(),
    }
);

builtin_item!(
    EXPANDER => Expander,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, FONT, PANEL],
    [Focusable],
    properties {
        "color": Color => Binding,
        "content-padding": Length => Binding,
        "expanded": Bool => TwoWay,
        "title": String => Binding,
    }
    events {
        "expanded-changed"(Bool),
    }
);

builtin_item!(
    GROUP_BOX => GroupBox,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, FONT, PANEL],
    [Focusable],
    properties {
        "checkable": Bool => Binding,
        "checked": Bool => TwoWay,
        "color": Color => Binding,
        "content-padding": Length => Binding,
        "title": String => Binding,
    }
    events {
        "toggled"(Bool),
    }
);

builtin_item!(
    ITEM_DELEGATE => Delegate,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, BUTTON],
    [Focusable],
    properties {
        "checked": Bool => TwoWay,
        "highlighted": Bool => Binding,
    }
    events {
        "canceled"(),
        "clicked"(),
        "double-clicked"(),
        "press-and-hold"(),
        "pressed"(),
        "released"(),
        "toggled"(),
    }
);

builtin_item!(
    LABEL => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, WRAP, TEXT, TEXT_METRICS],
    [],
    properties {}
    events {}
);

builtin_item!(
    LOADER => Loader,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR, LOADER],
    [ForwardFocus],
    properties {
        "has-focus": Bool => Output,
    }
    events {
        "loaded"(),
        "unloaded"(),
    }
);

builtin_item!(
    PAGE_INDICATOR => IndexedSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Focusable],
    properties {
        "color": Color => Binding,
        "count": Int => Binding,
        "current-color": Color => Binding,
        "current-index": Int => TwoWay,
        "dot-size": Length => Binding,
        "enabled": Bool => Binding,
        "interactive": Bool => Binding,
        "orientation": Orientation => Binding,
        "spacing": Length => Binding,
    }
    events {
        "changed"("index": Int),
    }
);

builtin_item!(
    PROGRESS_FILL => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    PROGRESS_INDICATOR => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "animated": Bool => Binding,
        "color": Color => Binding,
        "enabled": Bool => Binding,
        "indeterminate": Bool => Binding,
        "maximum": Float => Binding,
        "minimum": Float => Binding,
        "position": Float => ReadOnly,
        "progress": Float => Binding,
        "track-color": Color => Binding,
        "visual-position": Float => ReadOnly,
    }
    events {}
);

builtin_item!(
    PROGRESS_TRACK => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    ROUND_BUTTON => PushButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, BUTTON],
    [Focusable, Clickable],
    properties {
        "checked": Bool => TwoWay as Effective,
        "radius": Length => Binding,
    }
    events {
        "canceled"(),
        "clicked"(),
        "double-clicked"(),
        "press-and-hold"(),
        "pressed"(),
        "released"(),
        "toggled"(),
    }
);

builtin_item!(
    SPINNER => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "animated": Bool => Binding,
        "color": Color => Binding,
        "enabled": Bool => Binding,
        "indeterminate": Bool => Binding,
        "progress": Float => Binding,
        "stroke-width": Length => Binding,
        "track-color": Color => Binding,
    }
    events {}
);

builtin_item!(
    STANDARD_BUTTON => StandardButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, PRESSABLE],
    [Focusable],
    properties {
        "auto-repeat": Bool => Binding,
        "auto-repeat-delay": Int => Binding,
        "auto-repeat-interval": Int => Binding,
        "checkable": Bool => Binding,
        "checked": Bool => Binding,
        "focus-on-click": Bool => Binding,
        "group": String => Binding,
        "kind": StandardButtonKind => Binding,
        "press-and-hold-interval": Int => Binding,
        "pressed": Bool => Binding,
        "value": String => Binding,
    }
    events {
        "clicked"() via Pointer,
    }
);

builtin_item!(
    STYLED_TEXT => StyledText,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, SELECTION, WRAP, TEXT_METRICS],
    [Focusable, SelectableText],
    properties {
        "accessible-ignored": Bool => Binding affects Accessibility,
        "horizontal-alignment": TextHorizontalAlignment => Binding,
        "hovered-link": String => ReadOnly,
        "link-color": Color => Binding affects Paint,
        "max-lines": Int => Binding,
        "overflow": TextOverflow => Binding,
        "selectable": Bool => Binding,
        "truncated": Bool => ReadOnly,
        "text": StyledText => Binding,
        "vertical-alignment": TextVerticalAlignment => Binding,
    }
    events {
        "link-activated"(String),
        "link-hovered"(String),
    }
);

builtin_item!(
    SWIPE_CONTENT => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {
        "background": Brush => Binding,
    }
    events {}
);

builtin_item!(
    SWIPE_DELEGATE => SwipeDelegate,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Focusable],
    properties {
        "enabled": Bool => Binding,
        "full-swipe-left": Bool => Binding,
        "full-swipe-right": Bool => Binding,
        "open-side": SwipeSide => TwoWay,
    }
    events {
        "changed"(SwipeSide),
        "clicked"(),
        "full-swiped"(SwipeSide),
    }
);

builtin_item!(
    SWIPE_GESTURE_HANDLER => Gesture,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "current-x": Length => Output,
        "current-y": Length => Output,
        "enabled": Bool => Binding,
        "gesture-revision": Int => Binding,
        "handle-swipe-down": Bool => Binding,
        "handle-swipe-left": Bool => Binding,
        "handle-swipe-right": Bool => Binding,
        "handle-swipe-up": Bool => Binding,
        "pressed-x": Length => Output,
        "pressed-y": Length => Output,
        "swipe-priority": Int => Binding,
        "swiping": Bool => Output,
    }
    events {
        "cancelled"(),
        "moved"(),
        "swiped"(),
    }
    methods methods::SWIPE_GESTURE_HANDLER
);

builtin_item!(
    SWIPE_LEFT => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {
        "background": Brush => Binding,
    }
    events {}
);

builtin_item!(
    SWIPE_RIGHT => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {
        "background": Brush => Binding,
    }
    events {}
);

builtin_item!(
    TEXT => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, WRAP, TEXT, TEXT_METRICS],
    [],
    properties {}
    events {}
);

builtin_item!(
    TOOL_BUTTON => PushButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, BUTTON],
    [Focusable, Clickable],
    properties {
        "checked": Bool => TwoWay as Effective,
    }
    events {
        "canceled"(),
        "clicked"(),
        "double-clicked"(),
        "press-and-hold"(),
        "pressed"(),
        "released"(),
        "toggled"(),
    }
);

builtin_item!(
    TOOL_SEPARATOR => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "color": Color => Binding,
        "orientation": Orientation => Binding,
        "padding": Length => Binding,
        "stroke-width": Length => Binding,
    }
    events {}
);

builtin_item!(
    TOOLTIP => Display,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT],
    [],
    properties {
        "background": Brush => Binding,
        "color": Color => Binding,
        "delay": Int => Binding,
        "padding": Length => Binding,
        "text": String => Binding,
        "timeout": Int => Binding,
    }
    events {}
);
