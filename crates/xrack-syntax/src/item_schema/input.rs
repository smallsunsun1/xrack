//! Intrinsic input.
use super::*;

builtin_item!(
    CHECK_BOX => CheckBox,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, TOGGLE],
    [Focusable],
    properties {
        "check-state": CheckState => TwoWay as Effective,
        "tristate": Bool => Binding,
    }
    events {
        "check-state-changed"(CheckState),
        "toggled"(),
    }
);

builtin_item!(
    CHECK_DELEGATE => Delegate,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, TOGGLE],
    [Focusable],
    properties {
        "check-state": CheckState => TwoWay as Effective,
        "highlighted": Bool => Binding,
        "tristate": Bool => Binding,
    }
    events {
        "check-state-changed"(CheckState),
        "toggled"(),
    }
);

builtin_item!(
    COMBO_BOX => ComboBox,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, EDGE_PADDING, SELECTION, TEXT_METRICS, TEXT_EDITOR],
    [Focusable, ComboPopup, TextEditing],
    properties {
        "auto-complete": Bool => Binding,
        "count": Int => Output as Effective,
        "current-index": Int => TwoWay as Effective default Integer(0),
        "current-text": String => Output as Effective,
        "current-value": String => TwoWay as Effective with ValueRole default Context,
        "decimal-separator": String => Binding,
        "decimals": Int => Binding,
        "edit-text": String => TwoWay as Effective default Context,
        "editable": Bool => Binding default Bool(false),
        "enabled-role": String => Binding,
        "highlighted-index": Int => ReadOnly,
        "input-mask": String => Binding,
        "input-purpose": InputPurpose => Binding,
        "input-type": InputType => Binding,
        "maximum-value": Float => Binding,
        "minimum-value": Float => Binding,
        "model": StringList => Binding with ChoiceModel via Combo,
        "password-character": String => Binding,
        "password-mask-delay": Int => Binding,
        "popup-open": Bool => ReadOnly,
        "return-key": ReturnKey => Binding,
        "text-role": String => Binding,
        "value-role": String => Binding,
    }
    events {
        "accepted"(String),
        "edited"(String),
        "editing-finished"(String, Bool),
        "selected"(String),
        "value-selected"() with ChoiceValue,
    }
);

builtin_item!(
    COMBO_CONTENT => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    COMBO_INDICATOR => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    COMBO_OPTION => Part,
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
    COMBO_POPUP => ComboPopup,
    [BORDER],
    [],
    properties {
        "height": Length => Binding,
        "spacing": Length => Binding,
        "close-on-escape": Bool => Binding,
        "close-on-outside": Bool => Binding,
        "background": Brush => Binding,
        "max-height": Length => Binding,
        "padding": Length => Binding,
        "row-height": Length => Binding,
        "scroll-indicator": Bool => Binding,
        "width": Length => Binding,
    }
    events {}
);

builtin_item!(
    DIAL => Dial,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, RANGE],
    [Focusable],
    properties {
        "end-angle": Float => Binding,
        "input-mode": DialInputMode => Binding,
        "start-angle": Float => Binding,
        "wrap": Bool => Binding,
    }
    events {
        "changed"(Float),
        "released"(Float),
    }
);

builtin_item!(
    DOUBLE_SPIN_BOX => DoubleSpinBox,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, SPIN],
    [Focusable],
    properties {
        "decimal-separator": String => Binding,
        "decimals": Int => Binding,
        "maximum": Float => Binding,
        "minimum": Float => Binding,
        "step-size": Float => Binding,
        "value": Float => TwoWay as Committed,
    }
    events {
        "edited"(Float),
    }
);

builtin_item!(
    LINE_EDIT => TextEntry,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, EDGE_PADDING, SELECTION, TEXT_METRICS, TEXT_EDITOR, TEXT_INPUT],
    [Focusable, TextEditing],
    properties {
        "decimal-separator": String => Binding,
        "decimals": Int => Binding,
        "input-mask": String => Binding,
        "input-purpose": InputPurpose => Binding,
        "input-type": InputType => Binding,
        "maximum-value": Float => Binding,
        "minimum-value": Float => Binding,
        "password-character": String => Binding,
        "password-mask-delay": Int => Binding,
        "password-visible": Bool => Binding,
        "return-key": ReturnKey => Binding,
    }
    events {
        "accepted"(),
        "edited"(),
        "editing-finished"(String, Bool),
    }
);

builtin_item!(
    PATH_VIEW => WheelSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, WHEEL],
    [Focusable, WheelChoice],
    properties {
        "item-height": Length => Binding,
        "item-width": Length => Binding,
        "orientation": Orientation => Binding,
        "path": String => Binding,
    }
    events {
        "changed"(Int),
        "value-selected"() with ChoiceValue,
    }
);

builtin_item!(
    PATH_VIEW_OPTION => Part,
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
    RADIO_BUTTON => RadioButton,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT],
    [Focusable],
    properties {
        "checked": Bool => Output as Effective,
        "color": Color => Binding,
        "enabled": Bool => Binding,
        "group": String => Binding,
        "text": String => Binding,
        "value": String => Binding,
    }
    events {}
);

builtin_item!(
    RADIO_DELEGATE => Delegate,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT],
    [Focusable],
    properties {
        "checked": Bool => Output as Effective,
        "color": Color => Binding,
        "enabled": Bool => Binding,
        "group": String => Binding,
        "highlighted": Bool => Binding,
        "text": String => Binding,
        "value": String => Binding,
    }
    events {}
);

builtin_item!(
    RADIO_GROUP => RadioGroup,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, LAYOUT, FONT, GROUP_SELECTION],
    [Focusable],
    properties {
        "orientation": Orientation => Binding,
        "title": String => Binding,
    }
    events {
        "selected"(String),
    }
);

builtin_item!(
    RANGE_LOWER_HANDLE => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    RANGE_SLIDER => RangeSlider,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY],
    [],
    properties {
        "enabled": Bool => Binding,
        "live": Bool => Binding default Bool(true),
        "lower-position": Float => Output,
        "lower-value": Float => TwoWay as Committed,
        "lower-visual-position": Float => Output,
        "maximum": Float => Binding,
        "minimum": Float => Binding,
        "orientation": Orientation => Binding,
        "snap-mode": ScrollSnapMode => Binding,
        "step": Float => Binding,
        "upper-position": Float => Output,
        "upper-value": Float => TwoWay as Committed,
        "upper-visual-position": Float => Output,
        "wheel-enabled": Bool => Binding,
    }
    events {
        "changed"(Float, Float),
        "released"(Float, Float),
    }
);

builtin_item!(
    RANGE_UPPER_HANDLE => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    SEARCH_FIELD => SearchField,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, EDGE_PADDING, SELECTION, TEXT_METRICS, TEXT_INPUT],
    [Focusable, TextEditing],
    properties {
        "auto-correct": Bool => Binding,
        "context-menu-enabled": Bool => Binding,
        "keyboard-capitalization": KeyboardCapitalization => Binding,
        "keyboard-navigation": Bool => Binding,
        "live": Bool => Binding,
        "overwrite-mode": Bool => Binding,
        "padding": Length => Binding,
        "placeholder-text": String => Binding,
        "placeholder-text-color": Color => Binding,
        "spell-check": Bool => Binding,
        "suggestions": StringList => Binding,
        "suggestions-for": String => Binding,
    }
    events {
        "accepted"(String),
        "edited"(String),
        "search-triggered"(String),
        "selected"(String),
    }
);

builtin_item!(
    SELECTION_END_HANDLE => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {
        "height": Length => Binding,
        "max-height": Length => Binding,
        "max-width": Length => Binding,
        "min-height": Length => Binding,
        "min-width": Length => Binding,
        "width": Length => Binding,
        "z": Float => Binding,
    }
    events {}
);

builtin_item!(
    SELECTION_START_HANDLE => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {
        "height": Length => Binding,
        "max-height": Length => Binding,
        "max-width": Length => Binding,
        "min-height": Length => Binding,
        "min-width": Length => Binding,
        "width": Length => Binding,
        "z": Float => Binding,
    }
    events {}
);

builtin_item!(
    SLIDER => Slider,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, RANGE],
    [Focusable],
    properties {
        "live": Bool => Binding default Bool(true),
        "orientation": Orientation => Binding,
        "snap-mode": ScrollSnapMode => Binding,
        "visual-position": Float => Output,
    }
    events {
        "changed"(Float),
        "released"(Float),
    }
);

builtin_item!(
    SLIDER_HANDLE => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    SPIN_BOX => SpinBox,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, SPIN],
    [Focusable],
    properties {
        "maximum": Int => Binding,
        "minimum": Int => Binding,
        "step-size": Int => Binding,
        "value": Int => TwoWay as Committed,
    }
    events {
        "edited"(Int),
    }
);

builtin_item!(
    SPIN_DOWN_INDICATOR => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    SPIN_UP_INDICATOR => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    SWITCH => Switch,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, TOGGLE],
    [Focusable],
    properties {}
    events {
        "toggled"(),
    }
);

builtin_item!(
    SWITCH_DELEGATE => Delegate,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, TOGGLE],
    [Focusable],
    properties {
        "highlighted": Bool => Binding,
    }
    events {
        "toggled"(),
    }
);

builtin_item!(
    SWITCH_THUMB => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    TEXT_AREA => MultilineEntry,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, EDGE_PADDING, SELECTION, TEXT_METRICS, TEXT_EDITOR, TEXT_INPUT, WRAP, RICH_TEXT],
    [Focusable, TextEditing, RichTextEditing],
    properties {
        "styled-content": StyledText => TwoWay,
        "paste-with-formatting": Bool => Binding,
    }
    events {
        "link-activated"(String),
        "link-hovered"(String),
        "styled-edited"(StyledText),
        "edited"(String),
        "editing-finished"(String, Bool),
    }
);

builtin_item!(
    TEXT_EDIT => MultilineEntry,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, EDGE_PADDING, SELECTION, TEXT_METRICS, TEXT_EDITOR, TEXT_INPUT, WRAP, RICH_TEXT],
    [Focusable, TextEditing, RichTextEditing],
    properties {
        "styled-content": StyledText => TwoWay,
        "paste-with-formatting": Bool => Binding,
    }
    events {
        "link-activated"(String),
        "link-hovered"(String),
        "styled-edited"(StyledText),
        "edited"(String),
        "editing-finished"(String, Bool),
    }
);

builtin_item!(
    TEXT_INPUT => TextEntry,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, FONT, EDGE_PADDING, SELECTION, TEXT_METRICS, TEXT_EDITOR, TEXT_INPUT],
    [Focusable, TextEditing],
    properties {
        "decimal-separator": String => Binding,
        "decimals": Int => Binding,
        "input-mask": String => Binding,
        "input-purpose": InputPurpose => Binding,
        "input-type": InputType => Binding,
        "maximum-value": Float => Binding,
        "minimum-value": Float => Binding,
        "password-character": String => Binding,
        "password-mask-delay": Int => Binding,
        "password-visible": Bool => Binding,
        "return-key": ReturnKey => Binding,
    }
    events {
        "accepted"(),
        "edited"(),
        "editing-finished"(String, Bool),
    }
);

builtin_item!(
    TOGGLE_INDICATOR => Part,
    [CANVAS, ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, SURFACE, ITEM, ACCESSIBILITY, BORDER_CORNERS, BORDER, CONTROL_PART],
    [],
    properties {}
    events {}
);

builtin_item!(
    TUMBLER => WheelSelection,
    [ANCHORS, TRANSFORM, GEOMETRY, PLACEMENT, GRID_CELL, ITEM, ACCESSIBILITY, FONT, WHEEL],
    [Focusable, WheelChoice],
    properties {}
    events {
        "changed"(Int),
        "value-selected"() with ChoiceValue,
    }
);

builtin_item!(
    TUMBLER_OPTION => Part,
    [PART_GEOMETRY, BORDER],
    [],
    properties {
        "background": Brush => Binding,
        "opacity": Float => Binding,
        "visible": Bool => Binding,
    }
    events {}
);
