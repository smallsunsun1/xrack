//! Intrinsic pickers.
use super::*;

builtin_item!(
    CALENDAR => CalendarSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, DATE, SURFACE_CONTROL],
    [Focusable],
    properties {
        "weekday-labels": StringList => Binding,
    }
    events {
        "changed"(Date),
        "month-changed"(Date),
    }
);

builtin_item!(
    COLOR_PICKER_POPUP => ColorPickerPopup,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, PICKER],
    [],
    properties {
        "color": Color => TwoWay,
        "show-alpha": Bool => Binding,
        "show-color-plane": Bool => Binding,
    }
    events {
        "accepted"(Color),
        "canceled"(),
    }
);

builtin_item!(
    DATE_PICKER_POPUP => DatePickerPopup,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, PICKER],
    [],
    properties {
        "date": Date => TwoWay,
        "disabled-dates": DateList => Binding,
        "disabled-weekdays": IntList => Binding,
        "maximum-date": Date => Binding,
        "minimum-date": Date => Binding,
        "week-start": Int => Binding,
        "weekday-labels": StringList => Binding,
    }
    events {
        "accepted"(Date),
        "canceled"(),
    }
);

builtin_item!(
    DAY_CELL => Part,
    [PART_GEOMETRY, BORDER],
    [],
    properties {
        "accessible-description": String => Binding affects Accessibility,
        "background": Brush => Binding,
        "layout-direction": LayoutDirection => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
    }
    events {}
);

builtin_item!(
    DAY_OF_WEEK_ROW => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "week-start": Int => Binding,
        "weekday-labels": StringList => Binding,
    }
    events {}
);

builtin_item!(
    FONT_PICKER_POPUP => FontPickerPopup,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, PICKER],
    [],
    properties {
        "font": Font => TwoWay,
        "preview-text": String => Binding,
    }
    events {
        "accepted"(Font),
        "canceled"(),
    }
);

builtin_item!(
    MONTH_GRID => CalendarSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, DATE],
    [Focusable],
    properties {
        "fixed-month": Bool => Binding,
        "today": Date => Binding,
    }
    events {
        "activated"(Date),
        "changed"(Date),
        "month-changed"(Date),
    }
);

builtin_item!(
    TIME_PICKER => TimePicker,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, PANEL, TIME],
    [],
    properties {}
    events {
        "changed"(Time),
    }
);

builtin_item!(
    TIME_PICKER_POPUP => TimePickerPopup,
    [ANCHORS, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, PICKER, TIME],
    [],
    properties {
        "maximum-time": Time => Binding,
        "minimum-time": Time => Binding,
    }
    events {
        "accepted"(Time),
        "canceled"(),
    }
);

builtin_item!(
    WEEK_NUMBER_COLUMN => Display,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "display-month": Date => Binding,
        "week-start": Int => Binding,
    }
    events {}
);
