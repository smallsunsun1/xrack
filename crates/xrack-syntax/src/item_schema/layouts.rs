//! Intrinsic layouts.
use super::*;

builtin_item!(
    FLEXBOX_LAYOUT => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {
        "cross-axis-line-alignment": LayoutAlignment => Binding,
        "flex-direction": FlexboxLayoutDirection => Binding,
        "flex-wrap": FlexboxLayoutWrap => Binding,
        "spacing-horizontal": Length => Binding,
        "spacing-vertical": Length => Binding,
    }
    events {}
);

builtin_item!(
    FLICKABLE => Viewport,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT],
    [Viewport, ContentViewport],
    properties {
        "auto-reveal-focus": Bool => Binding,
        "bounds-behavior": FlickBoundsBehavior => Binding,
        "bounds-movement": FlickBoundsMovement => Binding,
        "clip": Bool => Binding,
        "content-height": Length => Binding,
        "content-width": Length => Binding,
        "content-x": Length => TwoWay as Offset,
        "dragging": Bool => ReadOnly,
        "flick-direction": FlickDirection => Binding,
        "flicking": Bool => ReadOnly,
        "horizontal-overshoot": Length => ReadOnly,
        "interactive": Bool => Binding,
        "moving": Bool => ReadOnly,
        "rebound-duration": Int => Binding,
        "rebounding": Bool => ReadOnly,
        "vertical-overshoot": Length => ReadOnly,
    }
    events {
        "flicked"(),
        "refresh-requested"(),
    }
    methods methods::FLICKABLE
);

builtin_item!(
    FLOW_LAYOUT => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {
        "horizontal-spacing": Length => Binding,
        "orientation": Orientation => Binding,
        "vertical-spacing": Length => Binding,
    }
    events {}
);

builtin_item!(
    LAYOUT_ITEM_PROXY => Layout,
    [ANCHORS, PLACEMENT, GRID_CELL],
    [],
    properties {
        "target": String => Binding with Target(LayoutItem),
        "visible": Bool => Binding,
        "enabled": Bool => Binding,
        "horizontal-stretch": Float => Binding,
        "vertical-stretch": Float => Binding,
        "preferred-height": Length => Binding,
        "preferred-width": Length => Binding,
    }
    events {}
);

builtin_item!(
    GRID_LAYOUT => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT],
    [],
    properties {
        "horizontal-spacing": Length => Binding,
        "vertical-spacing": Length => Binding,
    }
    events {}
);

builtin_item!(
    HORIZONTAL_BOX => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {}
    events {}
);

builtin_item!(
    HORIZONTAL_LAYOUT => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {}
    events {}
);

builtin_item!(
    PAGE => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, SURFACE_CONTROL],
    [],
    properties {
        "title": String => Binding,
    }
    events {}
);

builtin_item!(
    PAGE_FOOTER => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, PANEL],
    [],
    properties {}
    events {}
);

builtin_item!(
    PAGE_HEADER => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, PANEL],
    [],
    properties {}
    events {}
);

builtin_item!(
    PANE => Layout,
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
    ROW => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {}
    events {}
);

builtin_item!(
    SCROLL_BAR => ScrollBar,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, SCROLL],
    [Focusable, ScrollBar],
    properties {
        "hovered": Bool => ReadOnly,
        "interactive": Bool => Binding default Bool(true),
        "position": Float => TwoWay as Effective,
        "pressed": Bool => ReadOnly,
        "snap-mode": ScrollSnapMode => Binding,
        "step-size": Float => Binding,
    }
    events {
        "changed"(Float),
    }
);

builtin_item!(
    SCROLL_INDICATOR => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, SCROLL],
    [],
    properties {
        "position": Float => Binding as Effective,
    }
    events {}
);

builtin_item!(
    SCROLL_THUMB => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, SURFACE, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {
        "cache-rendering-hint": Bool => Binding,
        "layout-direction": LayoutDirection => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
        "z": Float => Binding,
    }
    events {}
);

builtin_item!(
    SCROLL_TRACK => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, SURFACE, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {
        "cache-rendering-hint": Bool => Binding,
        "layout-direction": LayoutDirection => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
        "z": Float => Binding,
    }
    events {}
);

builtin_item!(
    SCROLL_VIEW => Viewport,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT],
    [Viewport, ContentViewport],
    properties {
        "auto-reveal-focus": Bool => Binding,
        "content-height": Length => Binding,
        "content-width": Length => Binding,
        "content-x": Length => TwoWay as Offset,
        "effective-scroll-bar-height": Length => ReadOnly,
        "effective-scroll-bar-width": Length => ReadOnly,
        "horizontal-scroll-bar-policy": ScrollBarPolicy => Binding,
        "reserve-scroll-bar-space": Bool => Binding,
        "vertical-scroll-bar-policy": ScrollBarPolicy => Binding,
        "viewport-height": Length => Binding,
    }
    events {
        "refresh-requested"(),
        "scrolled"(),
    }
);

builtin_item!(
    SPLIT_HANDLE => Part,
    [PART_GEOMETRY, BORDER],
    [],
    properties {
        "background": Brush => Binding,
        "layout-direction": LayoutDirection => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
    }
    events {}
);

builtin_item!(
    SPLIT_VIEW => SplitView,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, SURFACE_CONTROL],
    [],
    properties {
        "fill-pane": String => Binding with Target(Pane),
        "handle-color": Color => Binding,
        "handle-hit-size": Length => Binding,
        "handle-size": Length => Binding,
        "orientation": Orientation => Binding,
        "resizing": Bool => ReadOnly,
    }
    events {
        "resized"(),
    }
    methods methods::SPLIT_VIEW
);

builtin_item!(
    STACK_ITEM => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "active": Bool => Output,
        "enabled": Bool => Binding,
        "value": String => Binding,
    }
    events {}
);

builtin_item!(
    STACK_LAYOUT => StackLayout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, EDGE_PADDING, GROUP_SELECTION],
    [],
    properties {
        "active-index": Int => ReadOnly,
        "count": Int => ReadOnly,
        "padding": Length => Binding,
    }
    events {}
);

builtin_item!(
    STACK_PAGE => StackPage,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ACCESSIBILITY],
    [],
    properties {
        "active": Bool => ReadOnly,
        "argument": String => ReadOnly,
        "entries": StringList => ReadOnly,
        "entry-index": Int => ReadOnly,
        "cache-rendering-hint": Bool => Binding,
        "cross-axis-self-alignment": CrossAxisAlignment => Binding,
        "enabled": Bool => Binding,
        "horizontal-stretch": Float => Binding,
        "layout-direction": LayoutDirection => Binding,
        "layout-order": Int => Binding,
        "opacity": Float => Binding,
        "preferred-height": Length => Binding,
        "preferred-width": Length => Binding,
        "stack-index": Int => ReadOnly,
        "vertical-stretch": Float => Binding,
        "visible": Bool => Internal,
    }
    events {
        "activated"(),
        "deactivated"(),
        "leave-requested"("page": String, "back": Bool) -> Bool,
        "removed"(),
    }
);

builtin_item!(
    STACK_VIEW => StackView,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Focusable],
    properties {
        "can-go-back": Bool => ReadOnly,
        "current-argument": String => ReadOnly,
        "current-page": String => ReadOnly,
        "depth": Int => ReadOnly,
        "enabled": Bool => Binding,
        "initial-page": String => Binding,
        "route-arguments": StringList => ReadOnly,
        "route-path": StringList => ReadOnly,
        "transition-duration": Int => Binding,
    }
    events {
        "changed"("page": String, "depth": Int),
    }
    methods methods::STACK_VIEW
);

builtin_item!(
    SWIPE_PAGE => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "active": Bool => Output,
        "enabled": Bool => Binding,
        "value": String => Binding,
    }
    events {}
);

builtin_item!(
    SWIPE_VIEW => SwipeView,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, NAVIGATION],
    [Focusable, Navigation],
    properties {
        "enabled": Bool => Binding,
        "interactive": Bool => Binding default Bool(true),
        "transition-duration": Int => Binding,
    }
    events {
        "changed"(Int),
        "page-moved"(Int, Int),
    }
);

builtin_item!(
    TAB => TabOption,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Focusable],
    properties {
        "active": Bool => Output,
        "closable": Bool => Binding,
        "enabled": Bool => Binding,
        "title": String => Binding,
        "value": String => Binding,
    }
    events {}
);

builtin_item!(
    TAB_BAR => TabGroup,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, SURFACE_CONTROL, NAVIGATION],
    [Navigation],
    properties {
        "horizontal-scroll-bar-policy": ScrollBarPolicy => Binding,
        "reorderable": Bool => Binding,
        "spacing": Length => Binding,
        "tabs-closable": Bool => Binding,
        "vertical-scroll-bar-policy": ScrollBarPolicy => Binding,
    }
    events {
        "changed"(Int),
        "tab-close-requested"(Int, String),
        "tab-moved"(Int, Int),
        "tab-reselected"(Int),
    }
);

builtin_item!(
    TAB_BUTTON => TabOption,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [Focusable],
    properties {
        "checked": Bool => Output,
        "closable": Bool => Binding,
        "enabled": Bool => Binding,
        "text": String => Binding,
        "value": String => Binding,
    }
    events {}
);

builtin_item!(
    TAB_WIDGET => TabGroup,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, NAVIGATION],
    [Navigation],
    properties {
        "enabled": Bool => Binding,
        "reorderable": Bool => Binding,
        "tabs-closable": Bool => Binding,
    }
    events {
        "changed"(Int),
        "tab-close-requested"(Int, String),
        "tab-moved"(Int, Int),
        "tab-reselected"(Int),
    }
);

builtin_item!(
    TOOL_BAR => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, PANEL],
    [],
    properties {
        "horizontal-spacing": Length => Binding,
        "orientation": Orientation => Binding,
        "vertical-spacing": Length => Binding,
        "wrap": Bool => Binding,
    }
    events {}
);

builtin_item!(
    VERTICAL_BOX => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {}
    events {}
);

builtin_item!(
    VERTICAL_LAYOUT => Layout,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, LINEAR],
    [],
    properties {}
    events {}
);
