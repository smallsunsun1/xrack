//! Intrinsic views.
use super::*;

builtin_item!(
    EMPTY_STATE => Display,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    GRID_VIEW => ListSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT, LIST],
    [Focusable, Viewport, IndexedView, RowSelection, KeyedView, BatchSelection],
    properties {
        "cell-height": Length => Binding,
        "cell-width": Length => Binding,
        "content-x": Length => ReadOnly,
        "current-index": Int => TwoWay,
        "current-key": Int => TwoWay,
        "drag-auto-scroll": Bool => Binding,
        "follow-current": Bool => Binding,
        "row-key-field": String => Binding,
        "selected-view-index": Int => ReadOnly,
        "spacing": Length => Binding,
        "typeahead-enabled": Bool => Binding,
        "typeahead-field": String => Binding,
    }
    events {
        "changed"(Int),
        "refresh-requested"(),
        "scrolled"(),
        "selection-changed"(Int),
    }
);

builtin_item!(
    LIST_VIEW => ListSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT, LIST],
    [Focusable, Viewport, IndexedView, RowSelection, KeyedView, BatchSelection],
    properties {
        "content-x": Length => ReadOnly,
        "current-index": Int => TwoWay,
        "current-key": Int => TwoWay,
        "drag-auto-scroll": Bool => Binding,
        "row-height": Length => Binding,
        "row-height-field": String => Binding,
        "row-key-field": String => Binding,
        "section-field": String => Binding,
        "section-height": Length => Binding,
        "selected-view-index": Int => ReadOnly,
        "sticky-section-headers": Bool => Binding,
        "typeahead-enabled": Bool => Binding,
        "typeahead-field": String => Binding,
    }
    events {
        "changed"(Int),
        "refresh-requested"(),
        "scrolled"(),
        "selection-changed"(Int),
    }
);

builtin_item!(
    SECTION_HEADER => Part,
    [PART_GEOMETRY, BORDER],
    [],
    properties {
        "accessible-name": String => Binding affects Accessibility,
        "background": Brush => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
    }
    events {}
);

builtin_item!(
    STANDARD_LIST_VIEW => ListSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT, LIST],
    [Focusable, Viewport, IndexedView, RowSelection, KeyedView, BatchSelection],
    properties {
        "content-x": Length => ReadOnly,
        "current-index": Int => TwoWay,
        "current-key": Int => TwoWay,
        "drag-auto-scroll": Bool => Binding,
        "follow-current": Bool => Binding,
        "model": StringList => Binding,
        "row-height": Length => Binding,
        "row-height-field": String => Binding,
        "row-key-field": String => Binding,
        "section-field": String => Binding,
        "section-height": Length => Binding,
        "selected-view-index": Int => ReadOnly,
        "sticky-section-headers": Bool => Binding,
        "text-role": String => Binding,
        "typeahead-enabled": Bool => Binding,
        "typeahead-field": String => Binding,
    }
    events {
        "changed"(Int),
        "refresh-requested"(),
        "scrolled"(),
        "selection-changed"(Int),
    }
);

builtin_item!(
    STANDARD_TABLE_VIEW => TableSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT, LIST, TABLE],
    [Focusable, Viewport, IndexedView, KeyedView, BatchSelection, Table],
    properties {
        "auto-sort": Bool => Binding,
        "columns-model": RecordList("Record") => Binding,
        "filter-field": String => Binding,
        "filter-text": String => Binding,
        "follow-current": Bool => Binding,
        "model": RecordList("Record") => Binding,
        "row-header-field": String => Binding,
    }
    events {
        "column-moved"(Int, Int),
        "current-cell-changed"(Int, Int),
        "current-row-changed"(Int),
        "refresh-requested"(),
        "row-moved"(Int, Int, Int),
        "scrolled"(),
        "selection-changed"(Int),
        "sort-ascending"(Int),
        "sort-descending"(Int),
    }
    methods methods::STANDARD_TABLE_VIEW
);

builtin_item!(
    TABLE_CELL => TableCell,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, SURFACE_CONTROL],
    [],
    properties {
        "color": Color => Binding,
        "context-menu-enabled": Bool => Binding,
        "padding": Length => Binding,
        "read-only": Bool => Binding,
        "text": String => Binding,
    }
    events {}
);

builtin_item!(
    TABLE_COLUMN => Part,
    [GRID_CELL, ACCESSIBILITY, MENU],
    [],
    properties {
        "__column-rank": Int => Internal,
        "editable": Bool => Binding,
        "field": String => Binding,
        "resizable": Bool => Binding,
        "sortable": Bool => Binding,
        "title": String => Binding,
    }
    events {}
);

builtin_item!(
    TABLE_ROW => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "row-header-text": String => Binding,
    }
    events {}
);

builtin_item!(
    TABLE_VIEW => TableSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT, LIST, TABLE],
    [Focusable, Viewport, IndexedView, KeyedView, BatchSelection, Table],
    properties {}
    events {
        "column-moved"(Int, Int),
        "current-cell-changed"(Int, Int),
        "current-row-changed"(Int),
        "refresh-requested"(),
        "row-moved"(Int, Int, Int),
        "scrolled"(),
        "selection-changed"(Int),
        "sort-ascending"(Int),
        "sort-descending"(Int),
    }
);

builtin_item!(
    TREE_CELL => TreeCell,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, SURFACE_CONTROL],
    [],
    properties {
        "color": Color => Binding,
        "context-menu-enabled": Bool => Binding,
        "padding": Length => Binding,
        "read-only": Bool => Binding,
        "text": String => Binding,
    }
    events {}
);

builtin_item!(
    TREE_DISCLOSURE => Part,
    [PART_GEOMETRY, BORDER],
    [],
    properties {
        "background": Brush => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
    }
    events {}
);

builtin_item!(
    TREE_ROW => Part,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "key": Int => Binding,
        "parent-key": Int => Binding,
    }
    events {}
);

builtin_item!(
    TREE_VIEW => TreeView,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, VIEWPORT, LIST],
    [Focusable, Viewport, IndexedView, RowSelection, BatchSelection, TreeSelection],
    properties {
        "content-x": Length => ReadOnly,
        "current-key": Int => TwoWay,
        "filter-field": String => Binding,
        "filter-text": String => Binding,
        "indentation": Length => Binding,
        "root-key": Int => Binding,
        "row-height": Length => Binding,
        "row-height-field": String => Binding,
    }
    events {
        "changed"(Int),
        "collapsed"(Int),
        "expanded"(Int),
        "refresh-requested"(),
        "scrolled"(),
        "selection-changed"(Int),
    }
    methods methods::TREE_VIEW
);
