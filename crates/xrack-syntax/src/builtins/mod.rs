//! Shared names and signatures for the XR UI standard library.

use crate::ast::Type;
use crate::item_schema::ControlBehavior as B;

/// Prefix for live GPU texture sources registered by the host.
pub const NATIVE_TEXTURE_PREFIX: &str = "native:";
/// Prefix for a window texture sourced from an existing scene capture attachment.
pub const CAPTURE_TEXTURE_PREFIX: &str = "capture:";

mod canvas;
mod controls;
mod functions;
mod operations;
mod scene;
mod spatial;

pub use canvas::*;
pub use controls::*;
pub use functions::*;
pub use operations::*;
pub use scene::*;
pub use spatial::*;

pub fn indexed_selector(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(ItemKind::is_indexed_selector)
}

pub fn push_button(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(ItemKind::is_push_button)
}

pub fn button_group_member(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_button_group_member)
}

pub fn item_button_group_member(kind: ItemKind) -> bool {
    kind.is_push_button()
        || matches!(
            kind,
            ItemKind::RadioButton | ItemKind::CheckBox | ItemKind::Switch
        )
}

// Used by the compiler, interpreter, and runtime. Internal scene nodes
// are intentionally excluded from the language's built-in vocabulary.
macro_rules! item_kinds {
    (@delegate $internal:ident $base:ident) => {Self::$internal};
    (builtins [$($builtin:ident = $id:literal => $decl:ident),+ $(,)?], internal [$($internal:ident $(=> $base:ident : $alias:ident)?),+ $(,)?] $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ItemKind {
            $($builtin,)+
            $($internal,)+
            /// A name supplied by a caller constructing a scene node directly.
            Other(&'static str),
        }

        impl ItemKind {
            pub const BUILTINS: &'static [Self] = &[$(Self::$builtin,)+];

            pub const DELEGATES: &'static [Self] = &[$($(item_kinds!(@delegate $internal $base),)?)+];

            pub fn language_items() -> impl Iterator<Item=Self> {
                Self::BUILTINS.iter().chain(Self::DELEGATES).copied()
            }

            pub const fn delegate_base(self) -> Option<Self> {
                match self {
                    $($(Self::$internal => Some(Self::$base),)?)+
                    _ => None,
                }
            }

            pub const fn declaration(self) -> &'static crate::item_schema::Declaration {
                match self {
                    $(Self::$builtin => &crate::item_schema::$decl,)+
                    $($(Self::$internal => &crate::item_schema::$alias,)?)+
                    _ => &crate::item_schema::INTERNAL,
                }
            }

            /// Stable ID used by the XR dialect. New built-ins get a new ID.
            pub const fn builtin_id(self) -> Option<u32> {
                match self {
                    $(Self::$builtin => Some($id),)+
                    _ => None,
                }
            }

            pub const fn from_builtin_id(id: u32) -> Option<Self> {
                match id {
                    $($id => Some(Self::$builtin),)+
                    _ => None,
                }
            }

            pub fn from_builtin_name(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($builtin) => Some(Self::$builtin),)+
                    _ => None,
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($internal) => Some(Self::$internal),)+
                    name => Self::from_builtin_name(name),
                }
            }

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$builtin => stringify!($builtin),)+
                    $(Self::$internal => stringify!($internal),)+
                    Self::Other(name) => name,
                }
            }
        }
    };
}

item_kinds! {
    builtins [
        Action = 1 => ACTION,
        ActionGroup = 2 => ACTION_GROUP,
        AnimatedImage = 3 => ANIMATED_IMAGE,
        ApplicationWindow = 4 => APPLICATION_WINDOW,
        BusyIndicator = 5 => BUSY_INDICATOR,
        Button = 6 => BUTTON,
        ButtonContent = 7 => BUTTON_CONTENT,
        ButtonGroup = 8 => BUTTON_GROUP,
        Calendar = 9 => CALENDAR,
        CheckBox = 10 => CHECK_BOX,
        ColorPickerPopup = 11 => COLOR_PICKER_POPUP,
        CustomRender = 12 => CUSTOM_RENDER,
        CustomItem = 13 => CUSTOM_ITEM,
        SceneView3D = 14 => SCENE_VIEW_3D,
        MeshLoader3D = 15 => MESH_LOADER_3D,
        ComboBox = 16 => COMBO_BOX,
        ComboContent = 17 => COMBO_CONTENT,
        ComboIndicator = 18 => COMBO_INDICATOR,
        ComboOption = 19 => COMBO_OPTION,
        ComboPopup = 20 => COMBO_POPUP,
        ContextMenuArea = 21 => CONTEXT_MENU_AREA,
        ControlFrame = 22 => CONTROL_FRAME,
        DatePickerPopup = 23 => DATE_PICKER_POPUP,
        DayCell = 24 => DAY_CELL,
        DayOfWeekRow = 25 => DAY_OF_WEEK_ROW,
        DelayButton = 26 => DELAY_BUTTON,
        Dial = 27 => DIAL,
        Dialog = 28 => DIALOG,
        DialogButton = 29 => DIALOG_BUTTON,
        DialogButtonBox = 30 => DIALOG_BUTTON_BOX,
        DoubleSpinBox = 31 => DOUBLE_SPIN_BOX,
        DragArea = 32 => DRAG_AREA,
        Drawer = 33 => DRAWER,
        DropArea = 34 => DROP_AREA,
        FileDialog = 35 => FILE_DIALOG,
        FlexboxLayout = 36 => FLEXBOX_LAYOUT,
        EmptyState = 37 => EMPTY_STATE,
        Expander = 38 => EXPANDER,
        Flickable = 39 => FLICKABLE,
        FlowLayout = 40 => FLOW_LAYOUT,
        FocusScope = 41 => FOCUS_SCOPE,
        FontPickerPopup = 42 => FONT_PICKER_POPUP,
        GridLayout = 43 => GRID_LAYOUT,
        GridView = 44 => GRID_VIEW,
        GroupBox = 45 => GROUP_BOX,
        HorizontalBox = 46 => HORIZONTAL_BOX,
        HorizontalLayout = 47 => HORIZONTAL_LAYOUT,
        HoverHandler = 48 => HOVER_HANDLER,
        Image = 49 => IMAGE,
        Label = 50 => LABEL,
        LineEdit = 51 => LINE_EDIT,
        ListView = 52 => LIST_VIEW,
        Loader = 53 => LOADER,
        MediaPlayer = 54 => MEDIA_PLAYER,
        SoundEffect = 55 => SOUND_EFFECT,
        Menu = 56 => MENU,
        MenuBar = 57 => MENU_BAR,
        MenuItem = 58 => MENU_ITEM,
        MenuSeparator = 59 => MENU_SEPARATOR,
        MessageDialog = 60 => MESSAGE_DIALOG,
        MonthGrid = 61 => MONTH_GRID,
        Page = 62 => PAGE,
        PageFooter = 63 => PAGE_FOOTER,
        PageHeader = 64 => PAGE_HEADER,
        PageIndicator = 65 => PAGE_INDICATOR,
        Pane = 66 => PANE,
        Path = 67 => PATH,
        PathView = 68 => PATH_VIEW,
        PathViewOption = 69 => PATH_VIEW_OPTION,
        PopupWindow = 70 => POPUP_WINDOW,
        ProgressFill = 71 => PROGRESS_FILL,
        ProgressIndicator = 72 => PROGRESS_INDICATOR,
        ProgressTrack = 73 => PROGRESS_TRACK,
        RadioButton = 74 => RADIO_BUTTON,
        RadioGroup = 75 => RADIO_GROUP,
        RangeLowerHandle = 76 => RANGE_LOWER_HANDLE,
        RangeSlider = 77 => RANGE_SLIDER,
        RangeUpperHandle = 78 => RANGE_UPPER_HANDLE,
        Rectangle = 79 => RECTANGLE,
        RoundButton = 80 => ROUND_BUTTON,
        Row = 81 => ROW,
        ScaleRotateGestureHandler = 82 => SCALE_ROTATE_GESTURE_HANDLER,
        ScrollBar = 83 => SCROLL_BAR,
        ScrollIndicator = 84 => SCROLL_INDICATOR,
        ScrollTrack = 85 => SCROLL_TRACK,
        ScrollThumb = 86 => SCROLL_THUMB,
        ScrollView = 87 => SCROLL_VIEW,
        SearchField = 88 => SEARCH_FIELD,
        SelectionEndHandle = 89 => SELECTION_END_HANDLE,
        SelectionStartHandle = 90 => SELECTION_START_HANDLE,
        SecondaryWindow = 91 => SECONDARY_WINDOW,
        SectionHeader = 92 => SECTION_HEADER,
        Shortcut = 93 => SHORTCUT,
        Slider = 94 => SLIDER,
        SliderHandle = 95 => SLIDER_HANDLE,
        SpinBox = 96 => SPIN_BOX,
        SpinDownIndicator = 97 => SPIN_DOWN_INDICATOR,
        SpinUpIndicator = 98 => SPIN_UP_INDICATOR,
        Spinner = 99 => SPINNER,
        SplitHandle = 100 => SPLIT_HANDLE,
        SplitView = 101 => SPLIT_VIEW,
        StackItem = 102 => STACK_ITEM,
        StackLayout = 103 => STACK_LAYOUT,
        StackPage = 104 => STACK_PAGE,
        StackView = 105 => STACK_VIEW,
        StandardButton = 106 => STANDARD_BUTTON,
        StandardListView = 107 => STANDARD_LIST_VIEW,
        StandardTableView = 108 => STANDARD_TABLE_VIEW,
        StyledText = 109 => STYLED_TEXT,
        SwipeContent = 110 => SWIPE_CONTENT,
        SwipeDelegate = 111 => SWIPE_DELEGATE,
        SwipeGestureHandler = 112 => SWIPE_GESTURE_HANDLER,
        SwipeLeft = 113 => SWIPE_LEFT,
        SwipePage = 114 => SWIPE_PAGE,
        SwipeRight = 115 => SWIPE_RIGHT,
        SwipeView = 116 => SWIPE_VIEW,
        Switch = 117 => SWITCH,
        SwitchThumb = 118 => SWITCH_THUMB,
        SystemTrayIcon = 119 => SYSTEM_TRAY_ICON,
        Tab = 120 => TAB,
        TabBar = 121 => TAB_BAR,
        TabButton = 122 => TAB_BUTTON,
        TabWidget = 123 => TAB_WIDGET,
        TableCell = 124 => TABLE_CELL,
        TableColumn = 125 => TABLE_COLUMN,
        TableRow = 126 => TABLE_ROW,
        TableView = 127 => TABLE_VIEW,
        Text = 128 => TEXT,
        TextArea = 129 => TEXT_AREA,
        TextEdit = 130 => TEXT_EDIT,
        TextInput = 131 => TEXT_INPUT,
        TimePicker = 132 => TIME_PICKER,
        TimePickerPopup = 133 => TIME_PICKER_POPUP,
        Timer = 134 => TIMER,
        FrameAnimation = 135 => FRAME_ANIMATION,
        ToggleIndicator = 136 => TOGGLE_INDICATOR,
        ToolBar = 137 => TOOL_BAR,
        ToolButton = 138 => TOOL_BUTTON,
        ToolSeparator = 139 => TOOL_SEPARATOR,
        Tooltip = 140 => TOOLTIP,
        TouchArea = 141 => TOUCH_AREA,
        TreeCell = 142 => TREE_CELL,
        TreeDisclosure = 143 => TREE_DISCLOSURE,
        TreeRow = 144 => TREE_ROW,
        TreeView = 145 => TREE_VIEW,
        Tumbler = 146 => TUMBLER,
        TumblerOption = 147 => TUMBLER_OPTION,
        VerticalBox = 148 => VERTICAL_BOX,
        DynamicContainer = 149 => DYNAMIC_CONTAINER,
        VerticalLayout = 150 => VERTICAL_LAYOUT,
        WeekNumberColumn = 151 => WEEK_NUMBER_COLUMN,
        WheelHandler = 152 => WHEEL_HANDLER,
        Window = 153 => WINDOW,
        WindowMoveArea = 154 => WINDOW_MOVE_AREA,
        Repeater3D = 155 => REPEATER_3D,
        Loader3D = 156 => LOADER_3D,
        Node3D = 157 => NODE_3D,
        Model3D = 158 => MODEL_3D,
        Camera3D = 159 => CAMERA_3D,
        Item2D = 160 => ITEM_2D,
        Light3D = 161 => LIGHT_3D,
        ReflectionProbe3D = 162 => REFLECTION_PROBE_3D,
        RigidBody3D = 163 => RIGID_BODY_3D,
        CollisionShape3D = 164 => COLLISION_SHAPE_3D,
        PhysicsJoint3D = 165 => PHYSICS_JOINT_3D,
        ParticleSystem3D = 166 => PARTICLE_SYSTEM_3D,
        ParticleEmitter3D = 167 => PARTICLE_EMITTER_3D,
        ParticleAffector3D = 168 => PARTICLE_AFFECTOR_3D,
        CharacterController3D = 169 => CHARACTER_CONTROLLER_3D,
        Trigger3D = 170 => TRIGGER_3D,
        FogVolume3D = 171 => FOG_VOLUME_3D,
        SectionPlane3D = 172 => SECTION_PLANE_3D,
        Path3D = 173 => PATH_3D,
        PathFollower3D = 174 => PATH_FOLLOWER_3D,
        Decal3D = 175 => DECAL_3D,
        PlanarReflection3D = 176 => PLANAR_REFLECTION_3D,
        GameClock = 177 => GAME_CLOCK,
        Sprite2D = 178 => SPRITE_2D,
        TileMap2D = 179 => TILE_MAP_2D,
        Camera2D = 180 => CAMERA_2D,
        Area2D = 181 => AREA_2D,
        ControlBackground = 182 => CONTROL_BACKGROUND,
        LayoutItemProxy = 183 => LAYOUT_ITEM_PROXY,
    ],
    internal [
        CalendarCells,
        Column,
        ItemDelegate => Button : ITEM_DELEGATE,
        CheckDelegate => CheckBox : CHECK_DELEGATE,
        RadioDelegate => RadioButton : RADIO_DELEGATE,
        SwitchDelegate => Switch : SWITCH_DELEGATE,
        ScrollBarTrack,
        ScrollBarThumb,
        ColorPlane,
        ColorPreview,
        Empty,
        ListRow,
        LoaderCandidate,
        RangeThumb,
        StandardListItem,
    ],
}

pub const SPRITE_FRAME_PROPERTIES: &[(&str, Type)] = &[
    ("frame-index", Type::Int),
    ("frame-columns", Type::Int),
    ("frame-rows", Type::Int),
    ("frame-spacing-x", Type::Int),
    ("frame-spacing-y", Type::Int),
    ("flip-x", Type::Bool),
    ("flip-y", Type::Bool),
];

impl ItemKind {
    pub const fn is_timer(self) -> bool {
        matches!(self.behavior(), B::Clock)
    }

    pub const fn is_frame_clock(self) -> bool {
        matches!(self, Self::FrameAnimation | Self::GameClock)
    }

    pub const fn is_spatial(self) -> bool {
        matches!(
            self,
            Self::Node3D
                | Self::Model3D
                | Self::Camera3D
                | Self::Item2D
                | Self::Light3D
                | Self::ReflectionProbe3D
                | Self::FogVolume3D
                | Self::SectionPlane3D
                | Self::Path3D
                | Self::PathFollower3D
                | Self::Decal3D
                | Self::PlanarReflection3D
                | Self::RigidBody3D
                | Self::CharacterController3D
                | Self::Trigger3D
                | Self::CollisionShape3D
                | Self::PhysicsJoint3D
                | Self::ParticleSystem3D
                | Self::ParticleEmitter3D
                | Self::ParticleAffector3D
        )
    }

    pub const fn is_spatial_visual(self) -> bool {
        matches!(
            self,
            Self::Node3D
                | Self::Model3D
                | Self::Camera3D
                | Self::Item2D
                | Self::Light3D
                | Self::ReflectionProbe3D
                | Self::FogVolume3D
                | Self::SectionPlane3D
                | Self::Path3D
                | Self::PathFollower3D
                | Self::Decal3D
                | Self::PlanarReflection3D
                | Self::ParticleSystem3D
        )
    }

    pub const fn is_particle_system_member(self) -> bool {
        matches!(self, Self::ParticleEmitter3D | Self::ParticleAffector3D)
    }

    pub const fn is_component_loader(self) -> bool {
        matches!(self, Self::Loader | Self::Loader3D)
    }

    pub const fn is_indexed_selector(self) -> bool {
        matches!(self.behavior(), B::IndexedSelection)
    }

    pub const fn is_push_button(self) -> bool {
        matches!(self.behavior(), B::PushButton)
    }

    pub const fn is_navigation_group(self) -> bool {
        matches!(self.behavior(), B::TabGroup | B::SwipeView | B::StackLayout)
    }

    pub const fn is_navigation_option(self) -> bool {
        matches!(
            self,
            Self::TabButton | Self::Tab | Self::SwipePage | Self::StackItem
        )
    }
}

impl From<&'static str> for ItemKind {
    fn from(name: &'static str) -> Self {
        Self::from_name(name).unwrap_or(Self::Other(name))
    }
}

impl PartialEq<&str> for ItemKind {
    fn eq(&self, name: &&str) -> bool {
        self.name() == *name
    }
}

impl PartialEq<ItemKind> for &str {
    fn eq(&self, kind: &ItemKind) -> bool {
        kind == self
    }
}

impl std::fmt::Display for ItemKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

/// Canonical spellings of built-in elements, including the base of each delegate.
pub fn builtin_element(name: &str) -> Option<&'static str> {
    ItemKind::from_builtin_name(name).map(ItemKind::name)
}

/// Logical start and end artwork slots for a table's selection range.
pub const TABLE_SELECTION_PARTS: [ItemKind; 2] =
    [ItemKind::SelectionStartHandle, ItemKind::SelectionEndHandle];

/// Return the scene node kind and whether it uses application window layout.
pub fn scene_element(kind: ItemKind) -> (ItemKind, bool) {
    match kind {
        ItemKind::ApplicationWindow => (ItemKind::Window, true),
        ItemKind::StandardTableView => (ItemKind::TableView, false),
        ItemKind::StandardButton => (ItemKind::Button, false),
        ItemKind::DayCell
        | ItemKind::SplitHandle
        | ItemKind::ComboOption
        | ItemKind::TumblerOption
        | ItemKind::PathViewOption => (ItemKind::Rectangle, false),
        ItemKind::TimePickerPopup
        | ItemKind::DatePickerPopup
        | ItemKind::ColorPickerPopup
        | ItemKind::FontPickerPopup => (ItemKind::Dialog, false),
        kind => (kind, false),
    }
}

pub fn navigation_group(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(ItemKind::is_navigation_group)
}

pub fn navigation_option(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(ItemKind::is_navigation_option)
}

pub struct BuiltinSignature {
    pub name: &'static str,
    pub parameters: &'static [&'static str],
    pub result: Option<&'static str>,
    pub documentation: &'static str,
}

/// Higher-order Model overloads. Row and numeric types are resolved from the arguments.
pub const MODEL_LAMBDAS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "filter",
        parameters: &["rows: [T]", "row => bool"],
        result: Some("[T]"),
        documentation: "Select matching rows in source order and retain their row keys.",
    },
    BuiltinSignature {
        name: "find",
        parameters: &["rows: [T]", "row => bool"],
        result: Some("T"),
        documentation: "Return the first matching row or the row type's default value.",
    },
    BuiltinSignature {
        name: "find-index",
        parameters: &["rows: [T]", "row => bool"],
        result: Some("int"),
        documentation: "Return the first matching index, or -1 for no match.",
    },
    BuiltinSignature {
        name: "any",
        parameters: &["rows: [T]", "row => bool"],
        result: Some("bool"),
        documentation: "Stop at the first matching row. An empty model returns false.",
    },
    BuiltinSignature {
        name: "all",
        parameters: &["rows: [T]", "row => bool"],
        result: Some("bool"),
        documentation: "Stop at the first rejected row. An empty model returns true.",
    },
    BuiltinSignature {
        name: "sum",
        parameters: &["rows: [T]", "row => number"],
        result: Some("number"),
        documentation: "Sum int, float, or length values in source order.",
    },
];

impl BuiltinSignature {
    pub fn signature(&self) -> String {
        let mut label = format!("{}({})", self.name, self.parameters.join(", "));
        if let Some(result) = self.result {
            label.push_str(" -> ");
            label.push_str(result);
        }
        label
    }
}
