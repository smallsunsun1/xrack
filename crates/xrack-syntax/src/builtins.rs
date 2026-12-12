//! Shared names and signatures for the XR UI standard library.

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
    (builtins [$($builtin:ident = $id:literal $(=> $decl:ident)?),+ $(,)?], internal [$($internal:ident $(=> $base:ident)?),+ $(,)?] $(,)?) => {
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
                    $($(Self::$builtin => &crate::item_schema::$decl,)?)+
                    _ => &crate::item_schema::DEFAULT,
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
        Action = 1,
        ActionGroup = 2,
        AnimatedImage = 3,
        ApplicationWindow = 4,
        BusyIndicator = 5,
        Button = 6,
        ButtonContent = 7,
        ButtonGroup = 8,
        Calendar = 9,
        CheckBox = 10,
        ColorPickerPopup = 11,
        CustomRender = 12,
        CustomItem = 13,
        SceneView3D = 14,
        MeshLoader3D = 15,
        ComboBox = 16,
        ComboContent = 17,
        ComboIndicator = 18,
        ComboOption = 19,
        ComboPopup = 20,
        ContextMenuArea = 21,
        ControlFrame = 22,
        DatePickerPopup = 23,
        DayCell = 24,
        DayOfWeekRow = 25,
        DelayButton = 26,
        Dial = 27,
        Dialog = 28,
        DialogButton = 29,
        DialogButtonBox = 30,
        DoubleSpinBox = 31,
        DragArea = 32,
        Drawer = 33,
        DropArea = 34,
        FileDialog = 35,
        FlexboxLayout = 36,
        EmptyState = 37,
        Expander = 38,
        Flickable = 39,
        FlowLayout = 40,
        FocusScope = 41,
        FontPickerPopup = 42,
        GridLayout = 43,
        GridView = 44,
        GroupBox = 45,
        HorizontalBox = 46,
        HorizontalLayout = 47,
        HoverHandler = 48,
        Image = 49,
        Label = 50,
        LineEdit = 51,
        ListView = 52,
        Loader = 53,
        MediaPlayer = 54,
        SoundEffect = 55,
        Menu = 56,
        MenuBar = 57,
        MenuItem = 58,
        MenuSeparator = 59,
        MessageDialog = 60,
        MonthGrid = 61,
        Page = 62,
        PageFooter = 63,
        PageHeader = 64,
        PageIndicator = 65 => PAGE_INDICATOR,
        Pane = 66,
        Path = 67,
        PathView = 68,
        PathViewOption = 69,
        PopupWindow = 70,
        ProgressFill = 71,
        ProgressIndicator = 72,
        ProgressTrack = 73,
        RadioButton = 74,
        RadioGroup = 75,
        RangeLowerHandle = 76,
        RangeSlider = 77,
        RangeUpperHandle = 78,
        Rectangle = 79,
        RoundButton = 80,
        Row = 81,
        ScaleRotateGestureHandler = 82,
        ScrollBar = 83,
        ScrollIndicator = 84,
        ScrollTrack = 85,
        ScrollThumb = 86,
        ScrollView = 87,
        SearchField = 88,
        SelectionEndHandle = 89,
        SelectionStartHandle = 90,
        SecondaryWindow = 91,
        SectionHeader = 92,
        Shortcut = 93 => SHORTCUT,
        Slider = 94,
        SliderHandle = 95,
        SpinBox = 96,
        SpinDownIndicator = 97,
        SpinUpIndicator = 98,
        Spinner = 99,
        SplitHandle = 100,
        SplitView = 101,
        StackItem = 102,
        StackLayout = 103,
        StackPage = 104 => STACK_PAGE,
        StackView = 105 => STACK_VIEW,
        StandardButton = 106,
        StandardListView = 107,
        StandardTableView = 108,
        StyledText = 109,
        SwipeContent = 110,
        SwipeDelegate = 111,
        SwipeGestureHandler = 112,
        SwipeLeft = 113,
        SwipePage = 114,
        SwipeRight = 115,
        SwipeView = 116,
        Switch = 117,
        SwitchThumb = 118,
        SystemTrayIcon = 119,
        Tab = 120,
        TabBar = 121,
        TabButton = 122,
        TabWidget = 123,
        TableCell = 124,
        TableColumn = 125,
        TableRow = 126,
        TableView = 127,
        Text = 128,
        TextArea = 129,
        TextEdit = 130,
        TextInput = 131,
        TimePicker = 132,
        TimePickerPopup = 133,
        Timer = 134 => TIMER,
        FrameAnimation = 135 => FRAME_ANIMATION,
        ToggleIndicator = 136,
        ToolBar = 137,
        ToolButton = 138,
        ToolSeparator = 139,
        Tooltip = 140,
        TouchArea = 141,
        TreeCell = 142,
        TreeDisclosure = 143,
        TreeRow = 144,
        TreeView = 145,
        Tumbler = 146,
        TumblerOption = 147,
        VerticalBox = 148,
        DynamicContainer = 149,
        VerticalLayout = 150,
        WeekNumberColumn = 151,
        WheelHandler = 152,
        Window = 153,
        WindowMoveArea = 154,
        Repeater3D = 155,
        Loader3D = 156,
        Node3D = 157,
        Model3D = 158,
        Camera3D = 159,
        Item2D = 160,
        Light3D = 161,
        ReflectionProbe3D = 162,
        RigidBody3D = 163,
        CollisionShape3D = 164,
        PhysicsJoint3D = 165,
        ParticleSystem3D = 166,
        ParticleEmitter3D = 167,
        ParticleAffector3D = 168,
        CharacterController3D = 169,
        Trigger3D = 170,
        FogVolume3D = 171,
        SectionPlane3D = 172,
        Path3D = 173,
        PathFollower3D = 174,
        Decal3D = 175,
        PlanarReflection3D = 176,
        GameClock = 177 => GAME_CLOCK,
        Sprite2D = 178,
        TileMap2D = 179,
        Camera2D = 180,
        Area2D = 181,
    ],
    internal [
        CalendarCells,
        Column,
        ItemDelegate => Button,
        CheckDelegate => CheckBox,
        RadioDelegate => RadioButton,
        SwitchDelegate => Switch,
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
        let mut capabilities = self.declaration().capabilities;
        while let [cap, rest @ ..] = capabilities {
            if matches!(cap, crate::item_schema::Capability::Clock) {
                return true;
            }
            capabilities = rest;
        }
        false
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

    pub const fn is_push_button(self) -> bool {
        matches!(self, Self::Button | Self::ToolButton | Self::RoundButton)
    }

    pub const fn is_navigation_group(self) -> bool {
        matches!(
            self,
            Self::TabBar | Self::TabWidget | Self::SwipeView | Self::StackLayout
        )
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

pub struct SceneViewMethod {
    pub signature: BuiltinSignature,
    pub inputs: &'static [Type],
    pub output: Type,
}

const fn scene_view_method(
    name: &'static str,
    parameters: &'static [&'static str],
    inputs: &'static [Type],
    result: &'static str,
    output: Type,
    documentation: &'static str,
) -> SceneViewMethod {
    SceneViewMethod {
        signature: BuiltinSignature {
            name,
            parameters,
            result: Some(result),
            documentation,
        },
        inputs,
        output,
    }
}

pub fn scene_view_reads_item_sources(method: &str) -> bool {
    matches!(
        method,
        "hit-item"
            | "ray-hit-item"
            | "hit-scene"
            | "ray-hit-scene"
            | "hit-scene-all"
            | "ray-hit-scene-all"
            | "pick-scene-nodes-in-rect"
            | "pick-visible-scene-nodes-in-rect"
    )
}

pub const SCENE_VIEW_METHODS: &[SceneViewMethod] = &[
    scene_view_method(
        "prepared-model",
        &[],
        &[],
        "scenemodel3d",
        Type::SceneModel3D,
        "Returns the scene published by the latest viewport layout, including mounted subtrees and collision shapes. Before layout or while hidden, returns an empty scene.",
    ),
    scene_view_method(
        "render-stats",
        &[],
        &[],
        "renderstats3d",
        Type::RenderStats3D,
        "Returns the latest render sample requested by this viewport's render-stats-revision.",
    ),
    scene_view_method(
        "has-active-camera",
        &[],
        &[],
        "bool",
        Type::Bool,
        "Returns true when this laid-out viewport has a resolved camera, including its orbit camera.",
    ),
    scene_view_method(
        "active-camera",
        &[],
        &[],
        "string",
        Type::String,
        "Returns the resolved camera selector. Unnamed, orbit and unavailable cameras return an empty string.",
    ),
    scene_view_method(
        "active-camera-row",
        &[],
        &[],
        "int",
        Type::Int,
        "Returns the resolved camera's row in the viewport's prepared scene, or -1 for orbit or unavailable cameras.",
    ),
    scene_view_method(
        "active-camera-node",
        &[],
        &[],
        "int",
        Type::Int,
        "Returns the glTF source-node index of the resolved camera, or -1 when there is no glTF source node.",
    ),
    scene_view_method(
        "project",
        &["world: point3d"],
        &[Type::Point3D],
        "projectedpoint3d",
        Type::ProjectedPoint3D,
        "Projects a world point into this view's local logical pixels.",
    ),
    scene_view_method(
        "project-bounds",
        &["bounds: bounds3d"],
        &[Type::Bounds3D],
        "bounds2d",
        Type::Bounds2D,
        "Returns the logical-pixel rectangle of a world box clipped by the camera, viewport scissor and section planes.",
    ),
    scene_view_method(
        "surface-anchor",
        &["point: point2d"],
        &[Type::Point2D],
        "surfaceanchor3d",
        Type::SurfaceAnchor3D,
        "Captures an attachment to a mesh triangle through this view's input camera. A miss or unsupported surface returns an invalid anchor.",
    ),
    scene_view_method(
        "resolve-surface-anchor",
        &["anchor: surfaceanchor3d"],
        &[Type::SurfaceAnchor3D],
        "surfaceanchor3d",
        Type::SurfaceAnchor3D,
        "Resolves the anchor in the current posed input scene. The attachment is retained when the point is temporarily unavailable.",
    ),
    scene_view_method(
        "screen-ray",
        &["point: point2d"],
        &[Type::Point2D],
        "viewray3d",
        Type::ViewRay3D,
        "Returns a world ray at a logical viewport pixel using the primary camera and its scissor.",
    ),
    scene_view_method(
        "input-ray",
        &["point: point2d"],
        &[Type::Point2D],
        "viewray3d",
        Type::ViewRay3D,
        "Returns a world ray using the camera and raster rectangle selected by input-capture.",
    ),
    scene_view_method(
        "world-units-per-pixel",
        &["world: point3d"],
        &[Type::Point3D],
        "float",
        Type::Float,
        "Measures one horizontal logical pixel in world units at this point's depth using the primary view camera. Returns zero outside the camera's depth range.",
    ),
    scene_view_method(
        "input-world-units-per-pixel",
        &["world: point3d"],
        &[Type::Point3D],
        "float",
        Type::Float,
        "Measures one horizontal logical pixel in world units using the camera and raster rectangle selected by input-capture.",
    ),
    scene_view_method(
        "point-visible",
        &["world: point3d", "bias: float"],
        &[Type::Point3D, Type::Float],
        "bool",
        Type::Bool,
        "Tests whether a world point is in view and unobstructed by opaque scene geometry. Bias is a nonnegative distance along the ray in world units.",
    ),
    scene_view_method(
        "unproject",
        &["point: point2d", "depth: float", "fallback: point3d"],
        &[Type::Point2D, Type::Float, Type::Point3D],
        "point3d",
        Type::Point3D,
        "Maps a local point at a positive camera-space depth back to the scene.",
    ),
    scene_view_method(
        "pick",
        &["point: point2d"],
        &[Type::Point2D],
        "string",
        Type::String,
        "Returns the closest visible pickable object's ID.",
    ),
    scene_view_method(
        "pick-node",
        &["point: point2d"],
        &[Type::Point2D],
        "string",
        Type::String,
        "Picks a node and returns its stable reference. Use the reference to target later hit queries or select models in a capture.",
    ),
    scene_view_method(
        "hit",
        &["point: point2d"],
        &[Type::Point2D],
        "hit3d",
        Type::Hit3D,
        "Returns the closest geometric hit using this view's camera. Points and lines use their rendered size.",
    ),
    scene_view_method(
        "hit-item",
        &["point: point2d"],
        &[Type::Point2D],
        "hit3d",
        Type::Hit3D,
        "Picks a live texture source or a controller-enabled Item2D and returns its local logical-pixel position.",
    ),
    scene_view_method(
        "hit-scene",
        &["point: point2d"],
        &[Type::Point2D],
        "hit3d",
        Type::Hit3D,
        "Picks the nearest eligible model or 2D surface through the input camera. Check item-input before sending a touch to an item hit.",
    ),
    scene_view_method(
        "hit-scene-all",
        &["point: point2d"],
        &[Type::Point2D],
        "[hit3d]",
        Type::Hit3DList,
        "Returns models and 2D surfaces along the input ray, nearest first, including those behind other hits.",
    ),
    scene_view_method(
        "hit-all",
        &["point: point2d"],
        &[Type::Point2D],
        "[hit3d]",
        Type::Hit3DList,
        "Returns intersections in nearest-first order.",
    ),
    scene_view_method(
        "hit-row",
        &["point: point2d", "row: int"],
        &[Type::Point2D, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Returns the nearest intersection on the given scene record row.",
    ),
    scene_view_method(
        "hit-subset",
        &["point: point2d", "rows: [int]"],
        &[Type::Point2D, Type::IntList],
        "[hit3d]",
        Type::Hit3DList,
        "Returns intersections on the selected scene record rows.",
    ),
    scene_view_method(
        "hit-node",
        &["point: point2d", "node: string"],
        &[Type::Point2D, Type::String],
        "hit3d",
        Type::Hit3D,
        "Returns the nearest intersection on a node selected by its stable reference.",
    ),
    scene_view_method(
        "hit-node-subset",
        &["point: point2d", "nodes: [string]"],
        &[Type::Point2D, Type::StringList],
        "[hit3d]",
        Type::Hit3DList,
        "Returns nearest-first hits for the stable node references. Invalid and duplicate references are ignored.",
    ),
    scene_view_method(
        "hit-instance",
        &[
            "point: point2d",
            "row: int",
            "mesh-node: int",
            "instance: int",
        ],
        &[Type::Point2D, Type::Int, Type::Int, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Tests an individual scene instance addressed by its hit indices.",
    ),
    scene_view_method(
        "pick-instance-reference",
        &["point: point2d"],
        &[Type::Point2D],
        "string",
        Type::String,
        "Picks a mesh placement or GPU instance and returns its opaque reference.",
    ),
    scene_view_method(
        "resolve-instance-reference",
        &["reference: string"],
        &[Type::String],
        "instance3d",
        Type::Instance3D,
        "Resolves a saved instance reference to its current placement and indices.",
    ),
    scene_view_method(
        "hit-instance-reference",
        &["point: point2d", "reference: string"],
        &[Type::Point2D, Type::String],
        "hit3d",
        Type::Hit3D,
        "Intersects the exact mesh placement or GPU instance selected by its reference.",
    ),
    scene_view_method(
        "ray-pick-instance-reference",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "string",
        Type::String,
        "Picks a mesh placement or GPU instance by world ray and returns its opaque reference.",
    ),
    scene_view_method(
        "ray-hit-instance-reference",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "reference: string",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::String],
        "hit3d",
        Type::Hit3D,
        "Intersects only the mesh placement or GPU instance selected by its reference along a world ray.",
    ),
    scene_view_method(
        "ray-hit",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray using the view's layers and selected mesh detail.",
    ),
    scene_view_method(
        "ray-hit-item",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray to a live texture source or a controller-enabled Item2D and returns its local logical-pixel position.",
    ),
    scene_view_method(
        "ray-hit-scene",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Picks the nearest model or 2D surface on a world-space ray using the input viewport's layers and filters.",
    ),
    scene_view_method(
        "ray-hit-scene-all",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "[hit3d]",
        Type::Hit3DList,
        "Returns models and 2D surfaces on a world-space ray, nearest first, using the input viewport's layers and filters.",
    ),
    scene_view_method(
        "ray-hit-all",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float],
        "[hit3d]",
        Type::Hit3DList,
        "Returns the view's world-ray intersections in nearest-first order.",
    ),
    scene_view_method(
        "ray-hit-row",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "row: int",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Tests a single authored row using the view's selected mesh detail.",
    ),
    scene_view_method(
        "ray-hit-subset",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "rows: [int]",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::IntList],
        "[hit3d]",
        Type::Hit3DList,
        "Traces a world-space ray against a list of authored rows.",
    ),
    scene_view_method(
        "ray-hit-node",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "node: string",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::String],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray against the node selected by its stable reference.",
    ),
    scene_view_method(
        "ray-hit-node-subset",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "nodes: [string]",
        ],
        &[Type::Point3D, Type::Vector3D, Type::Float, Type::StringList],
        "[hit3d]",
        Type::Hit3DList,
        "Traces a world-space ray against stable node references and orders hits nearest first.",
    ),
    scene_view_method(
        "ray-hit-instance",
        &[
            "origin: point3d",
            "direction: vector3d",
            "max-distance: float",
            "row: int",
            "mesh-node: int",
            "instance: int",
        ],
        &[
            Type::Point3D,
            Type::Vector3D,
            Type::Float,
            Type::Int,
            Type::Int,
            Type::Int,
        ],
        "hit3d",
        Type::Hit3D,
        "Traces a world-space ray against an addressed instance in this view.",
    ),
    scene_view_method(
        "closest-point",
        &["origin: point3d", "radius: float"],
        &[Type::Point3D, Type::Float],
        "hit3d",
        Type::Hit3D,
        "Finds the nearest pickable triangle within a world-space radius, respecting the view's section plane and retaining the closest point on a cut edge.",
    ),
    scene_view_method(
        "closest-point-row",
        &["origin: point3d", "radius: float", "row: int"],
        &[Type::Point3D, Type::Float, Type::Int],
        "hit3d",
        Type::Hit3D,
        "Finds the nearest pickable triangle on the given scene row within a world-space radius, respecting the view's section plane.",
    ),
    scene_view_method(
        "closest-point-node",
        &["origin: point3d", "radius: float", "node: string"],
        &[Type::Point3D, Type::Float, Type::String],
        "hit3d",
        Type::Hit3D,
        "Finds the closest pickable point on a stable node within a world-space radius and the current section planes.",
    ),
    scene_view_method(
        "pick-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[int]",
        Type::IntList,
        "Returns rows whose triangles, points or lines intersect a rectangle in local logical pixels.",
    ),
    scene_view_method(
        "pick-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable node references for the same rectangle hits as pick-in-rect. Rows without stable references are omitted.",
    ),
    scene_view_method(
        "pick-visible-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[int]",
        Type::IntList,
        "Samples the frontmost selectable surfaces inside a rectangle in local logical pixels. Uses the displayed input camera and respects opaque occluders. The sampling grid is bounded for large rectangles.",
    ),
    scene_view_method(
        "pick-visible-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable node references for the visible rectangle hits from pick-visible-in-rect.",
    ),
    scene_view_method(
        "pick-scene-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable references to models and mounted Item2D panels intersecting the displayed input rectangle, including obscured surfaces.",
    ),
    scene_view_method(
        "pick-visible-scene-nodes-in-rect",
        &["start: point2d", "end: point2d"],
        &[Type::Point2D, Type::Point2D],
        "[string]",
        Type::StringList,
        "Returns stable references to frontmost models and mounted Item2D panels sampled within the displayed input rectangle.",
    ),
];

/// Read-only properties of nodes whose transforms are present in a prepared scene.
pub const SCENE_NODE_POSE_PROPERTIES: &[(&str, Type)] = &[
    ("node-reference", Type::String),
    ("world-pose-ready", Type::Bool),
    ("world-position", Type::Point3D),
    ("world-orientation", Type::Quaternion3D),
    ("world-transform", Type::Transform3D),
    ("world-scale", Type::Vector3D),
    ("world-basis-x", Type::Vector3D),
    ("world-basis-y", Type::Vector3D),
    ("world-basis-z", Type::Vector3D),
    ("bounds", Type::Bounds3D),
    ("world-bounds", Type::Bounds3D),
    ("forward", Type::Vector3D),
    ("right", Type::Vector3D),
    ("up", Type::Vector3D),
];

pub const CHARACTER_STATE_PROPERTIES: &[(&str, Type)] = &[
    ("body-handle", Type::Int),
    ("collisions", Type::Int),
    ("grounded", Type::Bool),
    ("support-body", Type::Int),
    ("carried-motion", Type::Vector3D),
    ("air-jumps-left", Type::Int),
    ("air-jump-count", Type::Int),
];

pub const TRIGGER_OCCUPANCY_PROPERTIES: &[(&str, Type)] = &[
    ("overlap-count", Type::Int),
    ("overlap-handles", Type::IntList),
];

pub fn trigger_occupancy_property(name: &str) -> Option<Type> {
    TRIGGER_OCCUPANCY_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

pub fn character_state_property(name: &str) -> Option<Type> {
    CHARACTER_STATE_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

pub const fn scene_node_pose_owner(kind: ItemKind) -> bool {
    kind.is_spatial() && !matches!(kind, ItemKind::CollisionShape3D | ItemKind::PhysicsJoint3D)
}

pub fn scene_node_pose_property(name: &str) -> Option<Type> {
    SCENE_NODE_POSE_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

pub fn scene_node_pose_property_for(kind: ItemKind, name: &str) -> Option<Type> {
    if scene_node_pose_owner(kind) && (name != "bounds" || kind == ItemKind::Model3D) {
        scene_node_pose_property(name).or_else(|| match kind {
            ItemKind::CharacterController3D => character_state_property(name),
            ItemKind::Trigger3D => trigger_occupancy_property(name),
            _ => None,
        })
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpatialBoundsProperty {
    Local,
    World,
}

impl SpatialBoundsProperty {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bounds" => Some(Self::Local),
            "world-bounds" => Some(Self::World),
            _ => None,
        }
    }
}

pub struct SpatialPoseMethod {
    pub signature: BuiltinSignature,
    pub ty: Type,
}

const fn spatial_pose_method(
    name: &'static str,
    ty: Type,
    documentation: &'static str,
) -> SpatialPoseMethod {
    let (parameters, result): (&[&str], &str) = match ty {
        Type::Point3D => (&["point: point3d", "fallback?: point3d"], "point3d"),
        _ => (&["vector: vector3d", "fallback?: vector3d"], "vector3d"),
    };
    SpatialPoseMethod {
        signature: BuiltinSignature {
            name,
            parameters,
            result: Some(result),
            documentation,
        },
        ty,
    }
}

pub const SCENE_NODE_POSE_METHODS: &[SpatialPoseMethod] = &[
    spatial_pose_method(
        "map-position-to-world",
        Type::Point3D,
        "Maps a local point into the prepared scene using the node's full affine transform. When unavailable, returns fallback or the original point.",
    ),
    spatial_pose_method(
        "map-position-from-world",
        Type::Point3D,
        "Maps a world point into this node using its inverse affine transform. When unavailable, returns fallback or the original point.",
    ),
    spatial_pose_method(
        "map-vector-to-world",
        Type::Vector3D,
        "Maps a local displacement using the full world basis, including scale, reflection and shear. When unavailable, returns fallback or the original vector.",
    ),
    spatial_pose_method(
        "map-vector-from-world",
        Type::Vector3D,
        "Maps a world displacement using the inverse basis. When unavailable, returns fallback or the original vector.",
    ),
    spatial_pose_method(
        "map-direction-to-world",
        Type::Vector3D,
        "Rotates a local direction by the world orientation and preserves its length. When unavailable, returns fallback or the original direction.",
    ),
    spatial_pose_method(
        "map-direction-from-world",
        Type::Vector3D,
        "Rotates a world direction by the inverse world orientation and preserves its length. When unavailable, returns fallback or the original direction.",
    ),
];

pub fn spatial_pose_methods(enabled: bool) -> impl Iterator<Item = &'static BuiltinSignature> {
    enabled
        .then_some(SCENE_NODE_POSE_METHODS)
        .into_iter()
        .flatten()
        .map(|method| &method.signature)
}

pub const CAMERA_VIEWPORT_METHODS: &[SpatialPoseMethod] = &[
    spatial_pose_method(
        "map-to-viewport",
        Type::Point3D,
        "Projects a world point through this camera into normalized viewport coordinates. X and Y are measured from the top-left. Z is signed distance from the near plane along the ray.",
    ),
    spatial_pose_method(
        "map-from-viewport",
        Type::Point3D,
        "Maps normalized viewport X and Y and signed near-plane ray distance Z back to a world point using this camera.",
    ),
];

pub fn camera_viewport_method(name: &str) -> Option<&'static SpatialPoseMethod> {
    CAMERA_VIEWPORT_METHODS
        .iter()
        .find(|method| method.signature.name == name)
}

pub fn camera_viewport_methods(enabled: bool) -> impl Iterator<Item = &'static BuiltinSignature> {
    enabled
        .then_some(CAMERA_VIEWPORT_METHODS)
        .into_iter()
        .flatten()
        .map(|method| &method.signature)
}

pub const SCENE_TEXTURE_SIZE_PROPERTIES: [&str; 2] =
    ["effective-texture-width", "effective-texture-height"];

pub fn scene_texture_size_axis(name: &str) -> Option<usize> {
    SCENE_TEXTURE_SIZE_PROPERTIES
        .iter()
        .position(|&axis| axis == name)
}

pub const SCENE_TOUCH_METHOD: BuiltinSignature = BuiltinSignature {
    name: "set-touchpoint",
    parameters: &[
        "source: string",
        "position: point2d",
        "id: int",
        "pressed: bool",
    ],
    result: None,
    documentation: "Sends a programmatic touch in source-panel logical pixels to a TouchArea, push button, CheckBox, RadioButton, Switch, Slider, RangeSlider, or Dial in an attached texture source or controller-enabled Item2D.",
};

pub const SCENE_HIT_TOUCH_METHOD: BuiltinSignature = BuiltinSignature {
    name: "set-hit-touchpoint",
    parameters: &["hit: hit3d", "id: int", "pressed: bool"],
    result: None,
    documentation: "Sends a programmatic touch to the 2D surface of a hit with item-input enabled. A hit without an input target cancels the contact. Release on another surface does not activate either control.",
};

pub fn scene_view_methods(kind: &str) -> impl Iterator<Item = &'static BuiltinSignature> {
    (kind == "SceneView3D")
        .then_some(SCENE_VIEW_METHODS)
        .into_iter()
        .flatten()
        .map(|method| &method.signature)
        .chain((kind == "SceneView3D").then_some(&SCENE_TOUCH_METHOD))
        .chain((kind == "SceneView3D").then_some(&SCENE_HIT_TOUCH_METHOD))
}

const COMPONENT_IS_MOUNTED: BuiltinSignature = BuiltinSignature {
    name: "is-mounted",
    parameters: &["handle"],
    result: Some("bool"),
    documentation: "Checks whether the original component is ready in this container.",
};

const COMPONENT_GET: BuiltinSignature = BuiltinSignature {
    name: "get",
    parameters: &["handle", "property: string", "fallback"],
    result: Some("property type"),
    documentation: "Reads a public property while the handle is mounted.",
};

const COMPONENT_SET: BuiltinSignature = BuiltinSignature {
    name: "set",
    parameters: &["handle", "property: string", "value"],
    result: Some("bool"),
    documentation: "Writes a public input on the mounted component.",
};

const COMPONENT_CALL: BuiltinSignature = BuiltinSignature {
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

/// Record layout consumed by the standard Canvas's shared primitive path.
pub const CANVAS_COMMAND_FIELDS: &[(&str, Type)] = &[
    ("x", Type::Length),
    ("y", Type::Length),
    ("width", Type::Length),
    ("height", Type::Length),
    ("end-x", Type::Length),
    ("end-y", Type::Length),
    ("radius", Type::Length),
    ("fill", Type::Brush),
    ("stroke", Type::Brush),
    ("stroke-width", Type::Length),
    ("miter-limit", Type::Float),
    ("dashes", Type::IntList),
    ("dash-offset", Type::Length),
    ("even-odd", Type::Bool),
    ("path", Type::String),
    ("text", Type::String),
    ("text-color", Type::Color),
    ("font-size", Type::Length),
    ("font-family", Type::String),
    ("font-weight", Type::Int),
    ("font-italic", Type::Bool),
    ("text-outline-color", Type::Color),
    ("source", Type::Image),
    ("pixel-data", Type::TextureData2D),
    ("pixel-region", Type::Bool),
    ("texture-input", Type::String),
    ("sampling", Type::ImageRendering),
    ("natural-image-size", Type::Bool),
    ("transform", Type::Transform2D),
    ("opacity", Type::Float),
    ("clip-paths", Type::StringList),
    ("shadow-color", Type::Color),
    ("shadow-blur", Type::Length),
    ("shadow-x", Type::Length),
    ("shadow-y", Type::Length),
];
pub const CANVAS_NESTED_FIELDS: &[(&str, Type)] = &[
    ("clip.enabled", Type::Bool),
    ("clip.x", Type::Length),
    ("clip.y", Type::Length),
    ("clip.width", Type::Length),
    ("clip.height", Type::Length),
    ("source-region.x", Type::Int),
    ("source-region.y", Type::Int),
    ("source-region.width", Type::Int),
    ("source-region.height", Type::Int),
    ("source-sample.enabled", Type::Bool),
    ("source-sample.x", Type::Float),
    ("source-sample.y", Type::Float),
    ("source-sample.width", Type::Float),
    ("source-sample.height", Type::Float),
];
pub const CANVAS_IMAGE_REQUEST_FIELDS: &[(&str, Type)] = &[
    ("id", Type::Int),
    ("source", Type::String),
    ("width", Type::Int),
    ("height", Type::Int),
];

pub const CANVAS_SNAPSHOT_SOURCE_FIELDS: &[(&str, Type)] = &[
    ("name", Type::String),
    ("width", Type::Length),
    ("height", Type::Length),
    ("content-width", Type::Length),
    ("content-height", Type::Length),
    ("view-x", Type::Length),
    ("view-y", Type::Length),
    ("background", Type::Brush),
    ("border-radius", Type::Length),
    ("no-antialias", Type::Bool),
];
pub const CANVAS_ENUM_FIELDS: &[(&str, &[&str])] = &[
    (
        "shape",
        &[
            "Rectangle",
            "Ellipse",
            "Line",
            "Path",
            "Text",
            "Image",
            "Pixels",
            "Bitmap",
            "StrokePath",
            "StrokeText",
        ],
    ),
    ("line-cap", &["Butt", "Round", "Square"]),
    ("line-join", &["Miter", "Round", "Bevel"]),
    ("text-align", &["Left", "Center", "Right", "Start", "End"]),
    (
        "text-baseline",
        &["Top", "Middle", "Alphabetic", "Bottom", "Hanging"],
    ),
    (
        "blend",
        &[
            "Inherit",
            "SourceOver",
            "SourceIn",
            "SourceOut",
            "SourceAtop",
            "DestinationOver",
            "DestinationIn",
            "DestinationOut",
            "DestinationAtop",
            "Lighter",
            "Copy",
            "Xor",
            "Multiply",
            "Screen",
            "Overlay",
            "Darken",
            "Lighten",
            "ColorDodge",
            "ColorBurn",
            "HardLight",
            "SoftLight",
            "Difference",
            "Exclusion",
            "Clear",
            "Destination",
        ],
    ),
];

pub const CANVAS_PAINT_FIELDS: &[(&str, Type)] = &[
    ("pixels", Type::TextureData2D),
    ("brush", Type::Brush),
    ("source", Type::Image),
    ("x", Type::Length),
    ("y", Type::Length),
    ("end-x", Type::Length),
    ("end-y", Type::Length),
    ("inner-radius", Type::Length),
    ("outer-radius", Type::Length),
    ("angle", Type::Float),
];
pub const CANVAS_PAINT_PROPERTIES: &[&str] = &["fill-paint", "stroke-paint"];
pub const CANVAS_PAINT_MODES: &[&str] = &[
    "Regular", "Conic", "NoRepeat", "RepeatX", "RepeatY", "Repeat", "Linear", "Radial", "Brush",
];
pub const CANVAS_HATCH_MODES: &[&str] = &[
    "None",
    "Solid",
    "Horizontal",
    "Vertical",
    "Cross",
    "ForwardDiagonal",
    "BackwardDiagonal",
    "DiagonalCross",
    "Dense1",
    "Dense2",
    "Dense3",
    "Dense4",
    "Dense5",
    "Dense6",
    "Dense7",
];

pub const SCENE_REPEATER_MODEL_ACCESS: &str = "delegate-model-access";
pub const SCENE_REPEATER_READ_WRITE: &str = "read-write";
pub const SCENE_REPEATER_ACCESS_MODES: &[(&str, &str)] = &[
    ("read-only", "Delegates can read linked model fields"),
    (
        SCENE_REPEATER_READ_WRITE,
        "Delegates can write through explicit two-way model links",
    ),
];

pub const SCENE_REPEATER_EVENTS: &[&str] = &["object-added", "object-removed"];

pub fn scene_repeater_event_types(delegate: &str) -> [Type; 2] {
    [Type::Int, Type::Record(format!("{delegate}Handle").into())]
}

pub const SCENE_REPEATER_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "object-at",
        parameters: &["index: int"],
        result: Some("delegate handle"),
        documentation: "Returns a handle to the published delegate at this zero-based index. The handle follows its row until removal.",
    },
    COMPONENT_IS_MOUNTED,
    COMPONENT_GET,
    COMPONENT_SET,
    COMPONENT_CALL,
];

pub const SCENE_LOADER_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "item",
        parameters: &["component?: string"],
        result: Some("component handle"),
        documentation: "Returns a handle to the currently mounted declared component of the requested type. A type is required if the declared candidates differ.",
    },
    COMPONENT_IS_MOUNTED,
    COMPONENT_GET,
    COMPONENT_SET,
    COMPONENT_CALL,
];

pub fn dynamic_component_methods(kind: &str) -> &'static [BuiltinSignature] {
    match kind {
        "DynamicContainer" => DYNAMIC_CONTAINER_METHODS,
        "Repeater3D" => SCENE_REPEATER_METHODS,
        "Loader3D" => SCENE_LOADER_METHODS,
        _ => &[],
    }
}

/// Public commands accepted by each media object.
pub fn timer_methods(kind: &str) -> &'static [BuiltinSignature] {
    if !ItemKind::from_name(kind).is_some_and(ItemKind::is_timer) {
        return &[];
    }
    &[
        BuiltinSignature {
            name: "start",
            parameters: &[],
            result: None,
            documentation: "Starts the clock if it is stopped.",
        },
        BuiltinSignature {
            name: "stop",
            parameters: &[],
            result: None,
            documentation: "Stops the clock.",
        },
        BuiltinSignature {
            name: "restart",
            parameters: &[],
            result: None,
            documentation: "Restarts the clock from its initial state.",
        },
    ]
}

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

pub fn camera_2d_methods(enabled: bool) -> &'static [BuiltinSignature] {
    if enabled { CAMERA_2D_METHODS } else { &[] }
}

pub const GAME_ACTION_FIELDS: &[(&str, Type)] = &[("action", Type::String), ("key", Type::String)];

pub const GAMEPAD_CHANGED: &str = "gamepad-changed";
pub const APPLICATION_STATE_PROPERTY: &str = "application-state";
pub const APPLICATION_STATE_CHANGED: &str = "application-state-changed";
pub const GAMEPAD_PARAMETER_NAMES: &[&str] = &[
    "device",
    "connected",
    "left-stick",
    "right-stick",
    "buttons",
    "left-trigger",
    "right-trigger",
];
pub const GAMEPAD_PARAMETER_TYPES: &[Type] = &[
    Type::Int,
    Type::Bool,
    Type::Vector3D,
    Type::Vector3D,
    Type::Int,
    Type::Float,
    Type::Float,
];

pub fn game_action_methods(kind: &str) -> &'static [BuiltinSignature] {
    if kind != "FocusScope" {
        return &[];
    }
    &[
        BuiltinSignature {
            name: "action-pressed",
            parameters: &["action: string"],
            result: Some("bool"),
            documentation: "Returns true while any key mapped to the game action is held.",
        },
        BuiltinSignature {
            name: "action-press-count",
            parameters: &["action: string"],
            result: Some("int"),
            documentation: "Counts transitions to pressed, including short taps between simulation ticks.",
        },
        BuiltinSignature {
            name: "action-release-count",
            parameters: &["action: string"],
            result: Some("int"),
            documentation: "Counts transitions to released, including release on losing game input focus.",
        },
        BuiltinSignature {
            name: "action-axis",
            parameters: &["negative: string", "positive: string"],
            result: Some("int"),
            documentation: "Returns −1, 0, or 1 from the two actions. Opposite inputs cancel out.",
        },
    ]
}

pub fn scroll_bar_methods(kind: &str) -> &'static [BuiltinSignature] {
    if kind != "ScrollBar" {
        return &[];
    }
    &[
        BuiltinSignature {
            name: "increase",
            parameters: &[],
            result: None,
            documentation: "Moves toward the logical end by one configured step.",
        },
        BuiltinSignature {
            name: "decrease",
            parameters: &[],
            result: None,
            documentation: "Moves toward the logical start by one configured step.",
        },
    ]
}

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

pub fn navigation_move_methods(kind: &str) -> &'static [BuiltinSignature] {
    if navigation_move_event(kind).is_some() {
        &[MOVE_NAVIGATION_ITEM]
    } else {
        &[]
    }
}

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

pub fn media_methods(kind: &str) -> &'static [BuiltinSignature] {
    match kind {
        "MediaPlayer" => MEDIA_METHODS,
        "SoundEffect" => &[
            BuiltinSignature {
                name: "play",
                parameters: &[],
                result: None,
                documentation: "Plays the WAV from the start for the configured number of loops, starting when preload is ready.",
            },
            BuiltinSignature {
                name: "stop",
                parameters: &[],
                result: None,
                documentation: "Stops the current playback or cancels a play requested during preload.",
            },
        ],
        _ => &[],
    }
}

const MEDIA_METHODS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "go-live",
        parameters: &[],
        result: None,
        documentation: "Jumps to the current HLS live edge and starts playback.",
    },
    BuiltinSignature {
        name: "stop",
        parameters: &[],
        result: None,
        documentation: "Stops playback and rewinds seekable media.",
    },
    BuiltinSignature {
        name: "play",
        parameters: &[],
        result: None,
        documentation: "Starts or resumes playback. After the end, starts again from the beginning.",
    },
    BuiltinSignature {
        name: "pause",
        parameters: &[],
        result: None,
        documentation: "Pauses audio and video at the current playback position.",
    },
    BuiltinSignature {
        name: "seek",
        parameters: &["position: float"],
        result: None,
        documentation: "Seeks to a position in seconds and preserves whether playback was paused.",
    },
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
    item_text_submission_editor(kind) || kind == ItemKind::SearchField
}

pub fn text_selection_kind(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_selection_kind)
}

pub fn item_text_selection_kind(kind: ItemKind) -> bool {
    item_text_editor(kind) || kind == ItemKind::StyledText
}

pub fn text_editor_methods(kind: &str) -> &'static [BuiltinSignature] {
    const METHODS: &[BuiltinSignature] = &[
        BuiltinSignature {
            name: "select-all",
            parameters: &[],
            result: None,
            documentation: "Selects all text in the focused editor.",
        },
        BuiltinSignature {
            name: "select-word",
            parameters: &[],
            result: None,
            documentation: "Selects the Unicode word segment at the caret. Password fields select the entire value.",
        },
        BuiltinSignature {
            name: "clear-selection",
            parameters: &[],
            result: None,
            documentation: "Collapses the selection at the caret.",
        },
        BuiltinSignature {
            name: "set-selection-offsets",
            parameters: &["anchor: int", "focus: int"],
            result: None,
            documentation: "Sets the anchor and caret in UTF-8 bytes, clamped to grapheme boundaries.",
        },
        BuiltinSignature {
            name: "copy",
            parameters: &[],
            result: None,
            documentation: "Copies selected text to the clipboard. Password fields do not copy text.",
        },
        BuiltinSignature {
            name: "undo",
            parameters: &[],
            result: None,
            documentation: "Undoes the last committed text edit.",
        },
        BuiltinSignature {
            name: "redo",
            parameters: &[],
            result: None,
            documentation: "Restores the last undone text edit.",
        },
        BuiltinSignature {
            name: "cut",
            parameters: &[],
            result: None,
            documentation: "Copies the selection to the clipboard and removes it from a writable field.",
        },
        BuiltinSignature {
            name: "paste",
            parameters: &[],
            result: None,
            documentation: "Inserts clipboard text, replacing any selection.",
        },
        BuiltinSignature {
            name: "insert-text",
            parameters: &["offset: int", "text: string"],
            result: None,
            documentation: "Queues an undoable insertion at a UTF-8 byte offset.",
        },
        BuiltinSignature {
            name: "replace-text",
            parameters: &["start: int", "end: int", "text: string"],
            result: None,
            documentation: "Queues an undoable replacement between two UTF-8 byte offsets.",
        },
        BuiltinSignature {
            name: "remove-text",
            parameters: &["start: int", "end: int"],
            result: None,
            documentation: "Queues an undoable removal between two UTF-8 byte offsets.",
        },
        BuiltinSignature {
            name: "append-text",
            parameters: &["text: string"],
            result: None,
            documentation: "Queues an undoable insertion at the end of the editor's current text.",
        },
        BuiltinSignature {
            name: "clear-text",
            parameters: &[],
            result: None,
            documentation: "Queues an undoable removal of all text.",
        },
    ];
    if kind == "StyledText" {
        &METHODS[..5]
    } else if text_editor(kind) {
        METHODS
    } else {
        &[]
    }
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
    item_text_submission_single_line(kind)
        || matches!(kind, ItemKind::TextEdit | ItemKind::TextArea)
}

pub fn text_submission_single_line(kind: &str) -> bool {
    ItemKind::from_name(kind).is_some_and(item_text_submission_single_line)
}

pub fn item_text_submission_single_line(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::TextInput | ItemKind::LineEdit | ItemKind::ComboBox
    )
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
    (single_line || matches!(kind, ItemKind::TextEdit | ItemKind::TextArea))
        && matches!(name, "minimum-length" | "submit-when")
        || single_line && matches!(name, "minimum-value" | "maximum-value" | "decimals")
}

pub const NAMESPACES: &[&str] = &[
    "Math",
    "Strings",
    "Model",
    "Colors",
    "Dates",
    "Times",
    "I18n",
    "System",
    "Log",
    "Point2D",
    "Point3D",
    "Vector3D",
    "Quaternion3D",
    "Vector2D",
    "Transform2D",
    "Transform3D",
    "PathGeometry",
    "CanvasText",
    "CanvasPixels",
    "CanvasFrames",
    "CanvasGradient",
    "TextureData2D",
    "Tiles2D",
    "Navigation3D",
    "TextureData3D",
    "Scene3D",
    "Physics3D",
];
pub const LOG_LEVELS: &[&str] = &["trace", "debug", "info", "warn", "error"];

#[derive(Clone, Copy)]
pub enum FunctionKind {
    Round,
    Math(MathFunction),
    Geometry(GeometryFunction),
    Physics(PhysicsFunction),
    String(StringFunction),
    ModelCount,
    ModelIsEmpty,
    ModelAt,
    ModelSumPrefix,
    ModelMinField,
    ModelMaxField,
    ModelNearestIndex,
    ModelIndexOf,
    ModelFilter,
    ModelLookup,
    ModelSortBy,
    SceneMeasurePath,
    ModelEdit(ModelEditKind),
    Color(ColorFunction),
    DateIsValid,
    DateAddDays,
    DateAddMonths,
    DateWeekday,
    DateMonths,
    DateMonthIndex,
    DateParseIso,
    DateIsSelectable,
    TimeParseIso,
    TimeIsValidIso,
    TimeFormatIso,
    TimeInRange,
    Locale,
    SystemAppearance(SystemAppearanceProperty),
    FormatNumber,
    ParseNumber,
    Format,
    Log,
    LogAt(&'static str),
}

macro_rules! operations {
    ($name:ident { $($variant:ident => $spelling:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $spelling),+ }
            }

            pub fn parse(name: &str) -> Option<Self> {
                match name { $($spelling => Some(Self::$variant)),+, _ => None }
            }
        }
    };
}

operations!(ModelEditKind {
    Append => "append",
    Insert => "insert",
    Set => "set",
    Remove => "remove",
    Move => "move",
    Clear => "clear",
});

operations!(SystemAppearanceProperty {
    ColorScheme => "color-scheme",
    LayoutDirection => "layout-direction",
    IncreasedContrast => "increased-contrast",
    ReduceMotion => "reduce-motion",
});

operations!(WindowGeometryProperty {
    ContentWidth => "content-width",
    ContentHeight => "content-height",
    SafeAreaLeft => "safe-area-left",
    SafeAreaTop => "safe-area-top",
    SafeAreaRight => "safe-area-right",
    SafeAreaBottom => "safe-area-bottom",
    KeyboardX => "keyboard-x",
    KeyboardY => "keyboard-y",
    KeyboardWidth => "keyboard-width",
    KeyboardHeight => "keyboard-height",
    KeyboardVisible => "keyboard-visible",
});

impl WindowGeometryProperty {
    pub const fn result(self) -> Type {
        match self {
            Self::KeyboardVisible => Type::Bool,
            _ => Type::Length,
        }
    }
}

impl SystemAppearanceProperty {
    pub const fn operation(self) -> &'static str {
        match self {
            Self::ColorScheme => "system_color_scheme",
            Self::LayoutDirection => "system_layout_direction",
            Self::IncreasedContrast => "system_increased_contrast",
            Self::ReduceMotion => "system_reduce_motion",
        }
    }

    pub fn from_operation(name: &str) -> Option<Self> {
        Self::from_operation_kind(crate::operation::OperationKind::parse(name))
    }

    pub fn from_operation_kind(operation: crate::operation::OperationKind) -> Option<Self> {
        use crate::operation::OperationKind;
        match operation {
            OperationKind::SystemColorScheme => Some(Self::ColorScheme),
            OperationKind::SystemLayoutDirection => Some(Self::LayoutDirection),
            OperationKind::SystemIncreasedContrast => Some(Self::IncreasedContrast),
            OperationKind::SystemReduceMotion => Some(Self::ReduceMotion),
            _ => None,
        }
    }

    pub const fn result(self) -> Type {
        match self {
            Self::ColorScheme => Type::ColorScheme,
            Self::LayoutDirection => Type::LayoutDirection,
            Self::IncreasedContrast | Self::ReduceMotion => Type::Bool,
        }
    }
}

operations!(GeometryFunction {
    Point => "point",
    Vector => "vector",
    Identity => "identity",
    Matrix2D => "matrix-2d",
    Translation => "translation",
    Rotation => "rotation",
    Scale => "scale",
    Compose => "compose",
    Around => "around",
    MapPoint => "map-point",
    Inverse2D => "inverse-2d",
    IsInvertible2D => "is-invertible-2d",
    IsNonsingular2D => "is-nonsingular-2d",
    UnmapDirection2D => "unmap-direction-2d",
    PathContains => "path-contains",
    PathTransform => "path-transform",
    PathArc => "path-arc",
    PathTangentArc => "path-tangent-arc",
    PathLastPoint => "path-last-point",
    CanvasGradientEmpty => "canvas-gradient-empty",
    CanvasGradientStop => "canvas-gradient-stop",
    CanvasPutImageRegion => "canvas-put-image-region",
    CanvasReadPixels => "canvas-read-pixels",
    CanvasReadViewportPixels => "canvas-read-viewport-pixels",
    CanvasDataUrl => "canvas-data-url",
    CanvasSave => "canvas-save",
    CanvasImageData => "canvas-image-data",
    CanvasImageUrl => "canvas-image-url",
    CanvasFrameHandle => "canvas-frame-handle",
    CanvasFrameTimestamp => "canvas-frame-timestamp",
    CanvasFrameCutoff => "canvas-frame-cutoff",
    CanvasPinSource => "canvas-pin-source",
    CanvasSourceItemSize => "canvas-source-item-size",
    TextureTransparent => "texture-transparent",
    CanvasTextWidth => "canvas-text-width",
    CanvasTextOutline => "canvas-text-outline",
    MapVector => "map-vector",
    Prepare3D => "prepare-3d",
    Combine3D => "combine-3d",
    NodeReference3D => "node-reference-3d",
    ResolveNode3D => "resolve-node-3d",
    ResolveSurfaceAnchor3D => "resolve-surface-anchor-3d",
    Fragment3D => "fragment-3d",
    Mount3D => "mount-3d",
    Attach3D => "attach-3d",
    Repeat3D => "repeat-3d",
    RepeatRows3D => "repeat-rows-3d",
    Bounds3D => "bounds-3d",
    PlaneHit3D => "plane-hit-3d",
    SubtreeBounds3D => "subtree-bounds-3d",
    GeometryStatus3D => "geometry-status-3d",
    GeometryError3D => "geometry-error-3d",
    MeshNode3D => "mesh-node-3d",
    SceneNode3D => "scene-node-3d",
    MeshNodeIndices3D => "mesh-node-indices-3d",
    GridIndices3D => "grid-indices-3d",
    MeshMaterialSlots3D => "mesh-material-slots-3d",
    MeshMaterial3D => "mesh-material-3d",
    MaterialMapNames3D => "material-maps-3d",
    MaterialMap3D => "material-map-3d",
    MaterialWithMap3D => "with-material-map-3d",
    MaterialWithoutMap3D => "without-material-map-3d",
    CreateMaterial3D => "material-3d",
    MaterialWithProperties3D => "with-material-3d",
    MeshMaterialVariants3D => "mesh-material-variants-3d",
    MeshAnimationClips3D => "mesh-animation-clips-3d",
    MeshAnimationDuration3D => "mesh-animation-duration-3d",
    MeshAnimationNode3D => "mesh-animation-node-3d",
    MeshTextureSelectors3D => "mesh-textures-3d",
    MeshTexture3D => "mesh-texture-3d",
    PrepareInstanceTable3D => "prepare-instance-table-3d",
    TextureRgba8 => "texture-rgba8",
    TileCell => "tile-cell",
    TileCellIndex => "tile-cell-index",
    TileVisibilityPath => "tile-visibility-path",
    TileVisibleCells => "tile-visible-cells",
    TileLineOfSight => "tile-line-of-sight",
    TileFogTexture => "tile-fog-texture",
    TileFindPath => "tile-find-path",
    TileFindLinkedPath => "tile-find-linked-path",
    TileCheckStageRoute => "tile-check-stage-route",
    TileFindStageRoute => "tile-find-stage-route",
    TileFlowField => "tile-flow-field",
    TilePlanTraffic => "tile-plan-traffic",
    TileReachCosts => "tile-reach-costs",
    FindNavigationPath3D => "find-navigation-path-3d",
    PlanNavigationTraffic3D => "plan-navigation-traffic-3d",
    NearestReachableWaypoint3D => "nearest-reachable-waypoint-3d",
    TileMoveBox => "tile-move-box",
    TileContactCell => "tile-contact-cell",
    TileBoxClear => "tile-box-clear",
    TexturePixel => "texture-pixel",
    TextureRgbaBytes => "texture-rgba-bytes",
    VolumeRgba8 => "volume-rgba8",
    RandomInstanceTable3D => "random-instance-table-3d",
    SliceInstanceTable3D => "slice-instance-table-3d",
    TableInstance3D => "table-instance-3d",
    Pick3D => "pick-3d",
    PickCamera3D => "pick-camera-3d",
    PickInRect3D => "pick-in-rect-3d",
    PickInRectCamera3D => "pick-in-rect-camera-3d",
    Point3D => "point-3d",
    Vector3D => "vector-3d",
    VectorDot3D => "vector-dot-3d",
    VectorCross3D => "vector-cross-3d",
    VectorAngle3D => "vector-angle-3d",
    VectorNormalized3D => "vector-normalized-3d",
    QuaternionIdentity => "quaternion-identity",
    QuaternionNew => "quaternion-new",
    QuaternionAxisAngle => "quaternion-axis-angle",
    QuaternionEuler => "quaternion-euler",
    QuaternionLookRotation => "quaternion-look-rotation",
    QuaternionLookAt => "quaternion-look-at",
    QuaternionCompose => "quaternion-compose",
    QuaternionInverse => "quaternion-inverse",
    QuaternionSlerp => "quaternion-slerp",
    QuaternionRotate => "quaternion-rotate",
    QuaternionTrack => "quaternion-track",
    QuaternionTrackKeys => "quaternion-track-keys",
    QuaternionSample => "quaternion-sample",
    Hit3D => "hit-3d",
    HitCamera3D => "hit-camera-3d",
    RayHit3D => "ray-hit-3d",
    HitAll3D => "hit-all-3d",
    HitAllCamera3D => "hit-all-camera-3d",
    RayHitAll3D => "ray-hit-all-3d",
    HitRow3D => "hit-row-3d",
    HitRowCamera3D => "hit-row-camera-3d",
    RayHitRow3D => "ray-hit-row-3d",
    HitInstance3D => "hit-instance-3d",
    HitInstanceCamera3D => "hit-instance-camera-3d",
    RayHitInstance3D => "ray-hit-instance-3d",
    HitSubset3D => "hit-subset-3d",
    HitSubsetCamera3D => "hit-subset-camera-3d",
    RayHitSubset3D => "ray-hit-subset-3d",
    ClosestPoint3D => "closest-point-3d",
    ClosestPointOn3D => "closest-point-on-3d",
    SphereCast3D => "sphere-cast-3d",
    CapsuleCast3D => "capsule-cast-3d",
    CapsuleSupports3D => "capsule-supports-3d",
    SphereOverlap3D => "sphere-overlap-3d",
    CapsuleOverlap3D => "capsule-overlap-3d",
    CapsuleTriggerOverlap3D => "capsule-trigger-overlap-3d",
    CapsuleTriggerCrossings3D => "capsule-trigger-crossings-3d",
    CapsuleWalkResult3D => "capsule-walk-result-3d",
    CapsuleWalkWithContacts3D => "capsule-walk-with-contacts-3d",
    SphereSlide3D => "sphere-slide-3d",
    CapsuleSlide3D => "capsule-slide-3d",
    SphereWalk3D => "sphere-walk-3d",
    CapsuleWalk3D => "capsule-walk-3d",
    Project3D => "project-3d",
    ProjectCamera3D => "project-camera-3d",
    Unproject3D => "unproject-3d",
    UnprojectCamera3D => "unproject-camera-3d",
    MapPosition3D => "map-position-3d",
    MapDirection3D => "map-direction-3d",
    MapVector3D => "map-vector-3d",
    NodePosition3D => "node-position-3d",
    NodeOrientation3D => "node-orientation-3d",
    NodeScale3D => "node-scale-3d",
    NodeTransform3D => "node-transform-3d",
    IdentityTransform3D => "identity-transform-3d",
    BasisTransform3D => "basis-transform-3d",
    TrsTransform3D => "trs-transform-3d",
    ComposeTransform3D => "compose-transform-3d",
    InverseTransform3D => "inverse-transform-3d",
    InvertibleTransform3D => "invertible-transform-3d",
    DeterminantTransform3D => "determinant-transform-3d",
    MapPointTransform3D => "map-point-transform-3d",
    MapVectorTransform3D => "map-vector-transform-3d",
    MapNormalTransform3D => "map-normal-transform-3d",
    PathLength3D => "path-length-3d",
    PathPosition3D => "path-position-3d",
    PathTangent3D => "path-tangent-3d",
    SceneInstance3D => "scene-instance-3d",
    SceneInstanceCamera3D => "scene-instance-camera-3d",
    SceneInstanceOrbit3D => "scene-instance-orbit-3d",
});

impl GeometryFunction {
    pub const fn result(self) -> Type {
        match self {
            Self::Point
            | Self::MapPoint
            | Self::PathLastPoint
            | Self::CanvasSourceItemSize
            | Self::TileMoveBox => Type::Point2D,
            Self::PathContains
            | Self::IsInvertible2D
            | Self::IsNonsingular2D
            | Self::InvertibleTransform3D
            | Self::CanvasSave
            | Self::TileLineOfSight
            | Self::TileBoxClear
            | Self::CanvasPinSource => Type::Bool,
            Self::CanvasGradientEmpty | Self::CanvasGradientStop => Type::Brush,
            Self::CanvasTextWidth => Type::Length,
            Self::PathTransform
            | Self::PathArc
            | Self::PathTangentArc
            | Self::TileVisibilityPath
            | Self::CanvasTextOutline
            | Self::CanvasDataUrl
            | Self::CanvasImageUrl => Type::String,
            Self::Vector | Self::MapVector | Self::UnmapDirection2D => Type::Vector2D,
            Self::Prepare3D
            | Self::Combine3D
            | Self::Fragment3D
            | Self::Mount3D
            | Self::Attach3D
            | Self::Repeat3D
            | Self::RepeatRows3D => Type::SceneModel3D,
            Self::Bounds3D | Self::SubtreeBounds3D => Type::Bounds3D,
            Self::GeometryStatus3D | Self::GeometryError3D | Self::NodeReference3D => Type::String,
            Self::ResolveNode3D
            | Self::TileCell
            | Self::TileContactCell
            | Self::TileCellIndex
            | Self::TileCheckStageRoute
            | Self::NearestReachableWaypoint3D
            | Self::CanvasFrameHandle
            | Self::CanvasFrameTimestamp
            | Self::CanvasFrameCutoff => Type::Int,
            Self::MeshNode3D | Self::SceneNode3D | Self::MeshAnimationNode3D => Type::MeshNode3D,
            Self::MeshMaterial3D
            | Self::MaterialWithMap3D
            | Self::MaterialWithoutMap3D
            | Self::CreateMaterial3D
            | Self::MaterialWithProperties3D => Type::MeshMaterial3D,
            Self::MeshNodeIndices3D
            | Self::GridIndices3D
            | Self::TileFindPath
            | Self::TileFindLinkedPath
            | Self::TileFindStageRoute
            | Self::TileFlowField
            | Self::TilePlanTraffic
            | Self::TileReachCosts
            | Self::TileVisibleCells
            | Self::PlanNavigationTraffic3D
            | Self::FindNavigationPath3D => Type::IntList,
            Self::MeshMaterialSlots3D
            | Self::MaterialMapNames3D
            | Self::MeshMaterialVariants3D
            | Self::MeshAnimationClips3D
            | Self::MeshTextureSelectors3D => Type::StringList,
            Self::MeshAnimationDuration3D
            | Self::PathLength3D
            | Self::VectorDot3D
            | Self::VectorAngle3D
            | Self::DeterminantTransform3D => Type::Float,
            Self::PrepareInstanceTable3D
            | Self::RandomInstanceTable3D
            | Self::SliceInstanceTable3D => Type::InstanceTable3D,
            Self::TextureRgba8
            | Self::MeshTexture3D
            | Self::MaterialMap3D
            | Self::CanvasReadPixels
            | Self::CanvasReadViewportPixels
            | Self::CanvasImageData
            | Self::TextureTransparent
            | Self::TileFogTexture
            | Self::CanvasPutImageRegion => Type::TextureData2D,
            Self::TexturePixel => Type::Color,
            Self::TextureRgbaBytes => Type::IntList,
            Self::VolumeRgba8 => Type::TextureData3D,
            Self::TableInstance3D
            | Self::SceneInstance3D
            | Self::SceneInstanceCamera3D
            | Self::SceneInstanceOrbit3D => Type::Instance3D,
            Self::Pick3D | Self::PickCamera3D => Type::String,
            Self::PickInRect3D | Self::PickInRectCamera3D => Type::IntList,
            Self::Point3D
            | Self::Unproject3D
            | Self::UnprojectCamera3D
            | Self::MapPosition3D
            | Self::MapPointTransform3D
            | Self::NodePosition3D
            | Self::PathPosition3D
            | Self::SphereSlide3D
            | Self::SphereWalk3D
            | Self::CapsuleSlide3D
            | Self::CapsuleWalk3D => Type::Point3D,
            Self::Project3D | Self::ProjectCamera3D => Type::ProjectedPoint3D,
            Self::ResolveSurfaceAnchor3D => Type::SurfaceAnchor3D,
            Self::CapsuleWalkResult3D | Self::CapsuleWalkWithContacts3D => Type::WalkResult3D,
            Self::Vector3D
            | Self::MapDirection3D
            | Self::MapVector3D
            | Self::NodeScale3D
            | Self::PathTangent3D
            | Self::VectorCross3D
            | Self::VectorNormalized3D
            | Self::MapVectorTransform3D
            | Self::MapNormalTransform3D => Type::Vector3D,
            Self::IdentityTransform3D
            | Self::BasisTransform3D
            | Self::TrsTransform3D
            | Self::ComposeTransform3D
            | Self::InverseTransform3D
            | Self::NodeTransform3D => Type::Transform3D,
            Self::QuaternionRotate => Type::Vector3D,
            Self::NodeOrientation3D
            | Self::QuaternionIdentity
            | Self::QuaternionNew
            | Self::QuaternionAxisAngle
            | Self::QuaternionEuler
            | Self::QuaternionLookRotation
            | Self::QuaternionLookAt
            | Self::QuaternionCompose
            | Self::QuaternionInverse
            | Self::QuaternionSlerp
            | Self::QuaternionSample => Type::Quaternion3D,
            Self::QuaternionTrack | Self::QuaternionTrackKeys => Type::RotationTrack3D,
            Self::PlaneHit3D
            | Self::Hit3D
            | Self::HitCamera3D
            | Self::RayHit3D
            | Self::HitRow3D
            | Self::HitRowCamera3D
            | Self::RayHitRow3D
            | Self::HitInstance3D
            | Self::HitInstanceCamera3D
            | Self::RayHitInstance3D
            | Self::ClosestPoint3D
            | Self::ClosestPointOn3D
            | Self::SphereCast3D
            | Self::CapsuleCast3D => Type::Hit3D,
            Self::HitAll3D
            | Self::HitAllCamera3D
            | Self::RayHitAll3D
            | Self::SphereOverlap3D
            | Self::CapsuleOverlap3D
            | Self::CapsuleSupports3D
            | Self::CapsuleTriggerOverlap3D
            | Self::CapsuleTriggerCrossings3D
            | Self::HitSubset3D
            | Self::HitSubsetCamera3D
            | Self::RayHitSubset3D => Type::Hit3DList,
            _ => Type::Transform2D,
        }
    }
    pub const fn uses_mesh_asset(self) -> bool {
        matches!(
            self,
            Self::MeshNode3D
                | Self::MeshNodeIndices3D
                | Self::MeshMaterialSlots3D
                | Self::MeshMaterial3D
                | Self::MeshMaterialVariants3D
                | Self::MeshAnimationClips3D
                | Self::MeshAnimationDuration3D
                | Self::MeshAnimationNode3D
                | Self::MeshTextureSelectors3D
                | Self::MeshTexture3D
        )
    }

    pub const fn uses_material_record(self) -> bool {
        matches!(
            self,
            Self::CreateMaterial3D | Self::MaterialWithProperties3D
        )
    }

    pub const fn uses_scene_model(self) -> bool {
        matches!(
            self,
            Self::Prepare3D
                | Self::Fragment3D
                | Self::Bounds3D
                | Self::SubtreeBounds3D
                | Self::GeometryStatus3D
                | Self::GeometryError3D
                | Self::SceneNode3D
                | Self::ResolveSurfaceAnchor3D
                | Self::Pick3D
                | Self::PickCamera3D
                | Self::PickInRect3D
                | Self::PickInRectCamera3D
                | Self::ProjectCamera3D
                | Self::UnprojectCamera3D
                | Self::MapPosition3D
                | Self::MapDirection3D
                | Self::MapVector3D
                | Self::NodePosition3D
                | Self::NodeTransform3D
                | Self::NodeOrientation3D
                | Self::NodeScale3D
                | Self::PathLength3D
                | Self::PathPosition3D
                | Self::PathTangent3D
                | Self::SceneInstance3D
                | Self::SceneInstanceCamera3D
                | Self::SceneInstanceOrbit3D
                | Self::Hit3D
                | Self::HitCamera3D
                | Self::RayHit3D
                | Self::HitAll3D
                | Self::HitAllCamera3D
                | Self::RayHitAll3D
                | Self::HitRow3D
                | Self::HitRowCamera3D
                | Self::RayHitRow3D
                | Self::HitInstance3D
                | Self::HitInstanceCamera3D
                | Self::RayHitInstance3D
                | Self::HitSubset3D
                | Self::HitSubsetCamera3D
                | Self::RayHitSubset3D
                | Self::ClosestPoint3D
                | Self::ClosestPointOn3D
                | Self::SphereCast3D
                | Self::SphereOverlap3D
                | Self::SphereSlide3D
                | Self::SphereWalk3D
                | Self::CapsuleCast3D
                | Self::CapsuleSupports3D
                | Self::CapsuleOverlap3D
                | Self::CapsuleTriggerOverlap3D
                | Self::CapsuleTriggerCrossings3D
                | Self::CapsuleWalkResult3D
                | Self::CapsuleWalkWithContacts3D
                | Self::CapsuleSlide3D
                | Self::CapsuleWalk3D
        )
    }
}

operations!(PhysicsFunction {
    New => "new",
    AddBox => "add-box",
    AddSphere => "add-sphere",
    AddKinematicBox => "add-kinematic-box",
    AddBoxTrigger => "add-box-trigger",
    AddBody => "add-body",
    AddKinematicBody => "add-kinematic-body",
    AddTrigger => "add-trigger",
    SyncBodies => "sync-bodies",
    SyncOwnedBodies => "sync-owned-bodies",
    BodyById => "body-by-id",
    SyncScene => "sync-scene",
    SyncOwnedScene => "sync-owned-scene",
    JointById => "joint-by-id",
    SetCollisionFilter => "set-collision-filter",
    SetContactReports => "set-contact-reports",
    SetKinematicContactReports => "set-kinematic-contact-reports",
    ReportStaticKinematicCollisions => "report-static-kinematic-collisions",
    ReportKinematicKinematicCollisions => "report-kinematic-kinematic-collisions",
    Contacts => "contacts",
    SetContactEvents => "set-contact-events",
    ContactBodies => "contact-bodies",
    ContactEntered => "contact-entered",
    ContactExited => "contact-exited",
    ContactEvents => "contact-events",
    AddFixedJoint => "add-fixed-joint",
    AddSphericalJoint => "add-spherical-joint",
    AddRevoluteJoint => "add-revolute-joint",
    AddPrismaticJoint => "add-prismatic-joint",
    AddDistanceJoint => "add-distance-joint",
    SetJointLimits => "set-joint-limits",
    SetJointMotor => "set-joint-motor",
    SetJointPositionMotor => "set-joint-position-motor",
    SetJointBreakImpulse => "set-joint-break-impulse",
    JointPosition => "joint-position",
    JointActive => "joint-active",
    JointAnchor => "joint-anchor",
    JointLinearImpulse => "joint-linear-impulse",
    JointAngularImpulse => "joint-angular-impulse",
    JointBroken => "joint-broken",
    BrokenJoints => "broken-joints",
    RemoveJoint => "remove-joint",
    TriggerCount => "trigger-count",
    TriggerBodies => "trigger-bodies",
    TriggerOverlaps => "trigger-overlaps",
    TriggerEntered => "trigger-entered",
    TriggerExited => "trigger-exited",
    TriggerEvents => "trigger-events",
    SetKinematicTarget => "set-kinematic-target",
    SetKinematicTargetWithPivot => "set-kinematic-target-with-pivot",
    SetKinematic => "set-kinematic",
    IsKinematic => "is-kinematic",
    Step => "step",
    Advance => "advance",
    AdvanceRealtime => "advance-realtime",
    SetRunning => "set-running",
    SetTimeScale => "set-time-scale",
    SetPoseInterpolation => "set-pose-interpolation",
    IsRunning => "is-running",
    TimeScale => "time-scale",
    SimulationTime => "simulation-time",
    Timestep => "timestep",
    StepCount => "step-count",
    StepBatchId => "step-batch-id",
    DroppedTime => "dropped-time",
    InterpolationAlpha => "interpolation-alpha",
    InterpolatedPosition => "interpolated-position",
    InterpolatedRotation => "interpolated-rotation",
    Position => "position",
    Rotation => "rotation",
    Orientation => "orientation",
    Velocity => "velocity",
    ApplyImpulse => "apply-impulse",
    ApplyForce => "apply-force",
    ApplyForceAt => "apply-force-at",
    ApplyBuoyancy => "apply-buoyancy",
    SetForceFields => "set-force-fields",
    ApplyTorque => "apply-torque",
    SetContinuousLoad => "set-continuous-load",
    ClearForces => "clear-forces",
    ApplyImpulseAt => "apply-impulse-at",
    ApplyTorqueImpulse => "apply-torque-impulse",
    SetLinearVelocity => "set-linear-velocity",
    SetAngularVelocity => "set-angular-velocity",
    ResetBody => "reset-body",
    RestoreMotion => "restore-motion",
    CaptureGroupMotion => "capture-group-motion",
    RestoreGroupMotion => "restore-group-motion",
    IsDynamic => "is-dynamic",
    WarpBody => "warp-body",
    SetGravityScale => "set-gravity-scale",
    SetDamping => "set-damping",
    SetMass => "set-mass",
    SetDensity => "set-density",
    UseDefaultDensity => "use-default-density",
    SetDefaultDensity => "set-default-density",
    SetMassProperties => "set-mass-properties",
    SetInertiaMatrix => "set-inertia-matrix",
    Mass => "mass",
    DefaultDensity => "default-density",
    CenterOfMass => "center-of-mass",
    LocalCenterOfMass => "local-center-of-mass",
    PrincipalInertia => "principal-inertia",
    InertiaColumn => "inertia-column",
    SetMaterial => "set-material",
    StaticFriction => "static-friction",
    DynamicFriction => "dynamic-friction",
    Restitution => "restitution",
    SetAxisLocks => "set-axis-locks",
    SetCcdSubsteps => "set-ccd-substeps",
    CcdSubsteps => "ccd-substeps",
    SetBodyCcd => "set-body-ccd",
    BodyCcd => "body-ccd",
    SetSoftCcd => "set-soft-ccd",
    SoftCcd => "soft-ccd",
    SetLengthUnit => "set-length-unit",
    LengthUnit => "length-unit",
    SetGravity => "set-gravity",
    Gravity => "gravity",
    UseCharacterWorldGravity => "use-character-world-gravity",
    CharacterGravity => "character-gravity",
    AngularVelocity => "angular-velocity",
    IsSleeping => "is-sleeping",
    AddCharacter => "add-character",
    SetCharacterMovement => "set-character-movement",
    SetCharacterGravity => "set-character-gravity",
    SetCharacterMidAirControl => "set-character-mid-air-control",
    SetCharacterInheritPlatformVelocity => "set-character-inherit-platform-velocity",
    SetCharacterShape => "set-character-shape",
    SetCharacterClimbing => "set-character-climbing",
    CharacterClimbing => "character-climbing",
    SetCharacterOptions => "set-character-options",
    SetCharacterWallOptions => "set-character-wall-options",
    JumpCharacter => "jump-character",
    RequestCharacterJump => "request-character-jump",
    SetCharacterAirJumps => "set-character-air-jumps",
    CharacterAirJumpsLeft => "character-air-jumps-left",
    CharacterAirJumpCount => "character-air-jump-count",
    ReleaseCharacterJump => "release-character-jump",
    TeleportCharacter => "teleport-character",
    CharacterGrounded => "character-grounded",
    CharacterHitWall => "character-hit-wall",
    CharacterHitCeiling => "character-hit-ceiling",
    CharacterCollisions => "character-collisions",
    CharacterSupport => "character-support",
    CharacterCarriedMotion => "character-carried-motion",
    CharacterJumpCount => "character-jump-count",
    CharacterWallNormal => "character-wall-normal",
    CharacterWallSliding => "character-wall-sliding",
    CharacterWallJumpCount => "character-wall-jump-count",
    SetCharacterHitReports => "set-character-hit-reports",
    CharacterHits => "character-hits",
    RayCast => "ray-cast",
    RayCastAll => "ray-cast-all",
    SightExposure => "sight-exposure",
    ShapeCast => "shape-cast",
    ShapeCastAll => "shape-cast-all",
    ShapeOverlap => "shape-overlap",
    Remove => "remove",
    Clear => "clear",
});

impl PhysicsFunction {
    pub const fn result(self) -> Type {
        match self {
            Self::New => Type::PhysicsWorld3D,
            Self::AddBox
            | Self::AddSphere
            | Self::AddKinematicBox
            | Self::AddBoxTrigger
            | Self::AddBody
            | Self::AddKinematicBody
            | Self::AddTrigger
            | Self::BodyById
            | Self::JointById
            | Self::AddFixedJoint
            | Self::AddSphericalJoint
            | Self::AddRevoluteJoint
            | Self::AddPrismaticJoint
            | Self::AddDistanceJoint
            | Self::AddCharacter
            | Self::CharacterCollisions
            | Self::CharacterSupport
            | Self::CharacterJumpCount
            | Self::CharacterAirJumpsLeft
            | Self::CharacterAirJumpCount
            | Self::CharacterWallJumpCount
            | Self::TriggerCount
            | Self::StepCount
            | Self::StepBatchId
            | Self::Advance
            | Self::AdvanceRealtime
            | Self::CcdSubsteps => Type::Int,
            Self::JointPosition
            | Self::JointLinearImpulse
            | Self::JointAngularImpulse
            | Self::StaticFriction
            | Self::DynamicFriction
            | Self::Restitution
            | Self::Mass
            | Self::DefaultDensity
            | Self::TimeScale
            | Self::SimulationTime
            | Self::Timestep
            | Self::DroppedTime
            | Self::InterpolationAlpha
            | Self::SightExposure
            | Self::ApplyBuoyancy
            | Self::SoftCcd
            | Self::LengthUnit => Type::Float,
            Self::Contacts | Self::CharacterHits => Type::PhysicsContact3DList,
            Self::CaptureGroupMotion => Type::StringList,
            Self::RayCast | Self::ShapeCast => Type::PhysicsHit3D,
            Self::RayCastAll | Self::ShapeCastAll => Type::PhysicsHit3DList,
            Self::TriggerBodies
            | Self::TriggerEntered
            | Self::TriggerExited
            | Self::TriggerEvents
            | Self::ShapeOverlap
            | Self::ContactBodies
            | Self::ContactEntered
            | Self::ContactEvents
            | Self::BrokenJoints
            | Self::ContactExited => Type::IntList,
            Self::Position
            | Self::JointAnchor
            | Self::CenterOfMass
            | Self::LocalCenterOfMass
            | Self::InterpolatedPosition => Type::Point3D,
            Self::Orientation => Type::Quaternion3D,
            Self::Rotation
            | Self::Velocity
            | Self::AngularVelocity
            | Self::PrincipalInertia
            | Self::InertiaColumn
            | Self::InterpolatedRotation
            | Self::Gravity
            | Self::CharacterWallNormal
            | Self::CharacterCarriedMotion
            | Self::CharacterGravity => Type::Vector3D,
            Self::TriggerOverlaps
            | Self::SyncBodies
            | Self::SyncOwnedBodies
            | Self::SyncScene
            | Self::SyncOwnedScene
            | Self::SetCollisionFilter
            | Self::SetContactReports
            | Self::SetContactEvents
            | Self::SetKinematicContactReports
            | Self::ReportStaticKinematicCollisions
            | Self::ReportKinematicKinematicCollisions
            | Self::SetCharacterHitReports
            | Self::SetJointLimits
            | Self::SetJointMotor
            | Self::SetJointPositionMotor
            | Self::SetJointBreakImpulse
            | Self::JointBroken
            | Self::JointActive
            | Self::RemoveJoint
            | Self::SetKinematicTarget
            | Self::SetKinematicTargetWithPivot
            | Self::SetKinematic
            | Self::IsKinematic
            | Self::Step
            | Self::SetRunning
            | Self::SetTimeScale
            | Self::SetPoseInterpolation
            | Self::IsRunning
            | Self::ApplyImpulse
            | Self::ApplyForce
            | Self::ApplyForceAt
            | Self::SetForceFields
            | Self::ApplyTorque
            | Self::SetContinuousLoad
            | Self::ClearForces
            | Self::ApplyImpulseAt
            | Self::ApplyTorqueImpulse
            | Self::SetLinearVelocity
            | Self::SetAngularVelocity
            | Self::ResetBody
            | Self::RestoreMotion
            | Self::RestoreGroupMotion
            | Self::IsDynamic
            | Self::WarpBody
            | Self::SetGravityScale
            | Self::SetDamping
            | Self::SetMass
            | Self::SetDensity
            | Self::UseDefaultDensity
            | Self::SetDefaultDensity
            | Self::SetMassProperties
            | Self::SetInertiaMatrix
            | Self::SetMaterial
            | Self::SetAxisLocks
            | Self::SetCcdSubsteps
            | Self::SetBodyCcd
            | Self::SetSoftCcd
            | Self::SetLengthUnit
            | Self::SetGravity
            | Self::UseCharacterWorldGravity
            | Self::BodyCcd
            | Self::IsSleeping
            | Self::SetCharacterMovement
            | Self::SetCharacterGravity
            | Self::SetCharacterMidAirControl
            | Self::SetCharacterInheritPlatformVelocity
            | Self::SetCharacterShape
            | Self::SetCharacterClimbing
            | Self::CharacterClimbing
            | Self::SetCharacterOptions
            | Self::SetCharacterWallOptions
            | Self::JumpCharacter
            | Self::RequestCharacterJump
            | Self::SetCharacterAirJumps
            | Self::ReleaseCharacterJump
            | Self::TeleportCharacter
            | Self::CharacterGrounded
            | Self::CharacterWallSliding
            | Self::CharacterHitWall
            | Self::CharacterHitCeiling
            | Self::Remove
            | Self::Clear => Type::Bool,
        }
    }

    pub const fn writes(self) -> bool {
        matches!(
            self,
            Self::AddBox
                | Self::AddSphere
                | Self::AddKinematicBox
                | Self::AddBoxTrigger
                | Self::AddBody
                | Self::AddKinematicBody
                | Self::AddTrigger
                | Self::SyncBodies
                | Self::SyncOwnedBodies
                | Self::SyncScene
                | Self::SyncOwnedScene
                | Self::SetCollisionFilter
                | Self::SetContactReports
                | Self::SetContactEvents
                | Self::SetKinematicContactReports
                | Self::SetCharacterHitReports
                | Self::AddFixedJoint
                | Self::AddSphericalJoint
                | Self::AddRevoluteJoint
                | Self::AddPrismaticJoint
                | Self::AddDistanceJoint
                | Self::SetJointLimits
                | Self::SetJointMotor
                | Self::SetJointPositionMotor
                | Self::SetJointBreakImpulse
                | Self::RemoveJoint
                | Self::SetKinematicTarget
                | Self::SetKinematicTargetWithPivot
                | Self::SetKinematic
                | Self::Step
                | Self::Advance
                | Self::AdvanceRealtime
                | Self::SetRunning
                | Self::SetTimeScale
                | Self::SetPoseInterpolation
                | Self::ApplyImpulse
                | Self::AddCharacter
                | Self::SetCharacterMovement
                | Self::SetCharacterGravity
                | Self::SetCharacterMidAirControl
                | Self::SetCharacterInheritPlatformVelocity
                | Self::SetCharacterShape
                | Self::SetCharacterClimbing
                | Self::SetCharacterOptions
                | Self::SetCharacterWallOptions
                | Self::JumpCharacter
                | Self::RequestCharacterJump
                | Self::SetCharacterAirJumps
                | Self::ReleaseCharacterJump
                | Self::TeleportCharacter
                | Self::ApplyForce
                | Self::ApplyForceAt
                | Self::ApplyBuoyancy
                | Self::SetForceFields
                | Self::ApplyTorque
                | Self::SetContinuousLoad
                | Self::ClearForces
                | Self::ApplyImpulseAt
                | Self::ApplyTorqueImpulse
                | Self::SetLinearVelocity
                | Self::SetAngularVelocity
                | Self::ResetBody
                | Self::RestoreMotion
                | Self::RestoreGroupMotion
                | Self::WarpBody
                | Self::SetGravityScale
                | Self::SetDamping
                | Self::SetMass
                | Self::SetDensity
                | Self::UseDefaultDensity
                | Self::SetDefaultDensity
                | Self::SetMassProperties
                | Self::SetInertiaMatrix
                | Self::SetMaterial
                | Self::SetAxisLocks
                | Self::SetCcdSubsteps
                | Self::SetBodyCcd
                | Self::SetSoftCcd
                | Self::SetLengthUnit
                | Self::SetGravity
                | Self::UseCharacterWorldGravity
                | Self::Remove
                | Self::Clear
        )
    }

    pub const fn syncs_body_declarations(self) -> bool {
        matches!(self, Self::SyncBodies | Self::SyncOwnedBodies) || self.syncs_joint_declarations()
    }

    pub const fn syncs_joint_declarations(self) -> bool {
        matches!(self, Self::SyncScene | Self::SyncOwnedScene)
    }

    pub const fn uses_shape_list(self) -> bool {
        matches!(
            self,
            Self::AddBody
                | Self::AddKinematicBody
                | Self::AddTrigger
                | Self::ShapeCast
                | Self::ShapeCastAll
                | Self::ShapeOverlap
        )
    }

    pub const fn query_filter_offset(self) -> Option<usize> {
        match self {
            Self::RayCast | Self::RayCastAll | Self::ShapeOverlap => Some(4),
            Self::ShapeCast | Self::ShapeCastAll => Some(6),
            _ => None,
        }
    }
}

operations!(MathFunction {
    Min => "min", Max => "max", Clamp => "clamp", Abs => "abs",
    Floor => "floor", Ceil => "ceil", Mod => "mod",
    BitAnd => "bit-and", BitOr => "bit-or",
    Sign => "sign", Sqrt => "sqrt", Pow => "pow", Exp => "exp", Ln => "ln", Log => "log",
    Sin => "sin", Cos => "cos", Tan => "tan", Asin => "asin", Acos => "acos",
    Atan => "atan", Atan2 => "atan2", Hypot => "hypot",
    ToRadians => "to-radians", ToDegrees => "to-degrees",
    IsFinite => "is-finite",
});

operations!(StringFunction {
    Trim => "trim", IsEmpty => "is-empty", Contains => "contains",
    StartsWith => "starts-with", EndsWith => "ends-with", CharacterCount => "character-count",
    ReplaceAll => "replace-all", Lowercase => "lowercase", Uppercase => "uppercase",
    Split => "split", Join => "join",
    IsInt => "is-int", IsFloat => "is-float", ToInt => "to-int", ToFloat => "to-float",
});

operations!(ColorFunction {
    Rgb => "rgb", Rgba => "rgba", WithAlpha => "with-alpha", Mix => "mix",
});

impl StringFunction {
    pub const fn result(self) -> crate::ast::Type {
        use crate::ast::Type;
        match self {
            Self::Trim | Self::ReplaceAll | Self::Lowercase | Self::Uppercase | Self::Join => {
                Type::String
            }
            Self::Split => Type::StringList,
            Self::CharacterCount | Self::ToInt => Type::Int,
            Self::ToFloat => Type::Float,
            _ => Type::Bool,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Parameter {
    pub label: &'static str,
    pub expected: Option<&'static crate::ast::Type>,
    optional: bool,
}

impl Parameter {
    pub const fn new(label: &'static str) -> Self {
        Self {
            label,
            expected: None,
            optional: false,
        }
    }

    pub const fn with_type(label: &'static str, ty: &'static crate::ast::Type) -> Self {
        Self {
            label,
            expected: Some(ty),
            optional: false,
        }
    }

    pub const fn optional(label: &'static str, ty: &'static crate::ast::Type) -> Self {
        Self {
            optional: true,
            ..Self::with_type(label, ty)
        }
    }
}

pub struct Function {
    pub namespace: &'static str,
    pub member: &'static str,
    pub kind: FunctionKind,
    pub parameters: &'static [Parameter],
    pub result: Option<&'static str>,
    pub documentation: &'static str,
}

impl Function {
    pub fn minimum_arguments(&self) -> usize {
        self.parameters
            .iter()
            .take_while(|arg| !arg.optional)
            .count()
    }

    pub fn signature(&self) -> String {
        let mut signature = format!(
            "{}.{}({})",
            self.namespace,
            self.member,
            self.parameters
                .iter()
                .map(|parameter| parameter.label)
                .collect::<Vec<_>>()
                .join(", ")
        );
        if let Some(result) = self.result {
            signature.push_str(" -> ");
            signature.push_str(result);
        }
        signature
    }
}

const LOG_MESSAGE: &[Parameter] = &[Parameter::with_type(
    "message: string",
    &crate::ast::Type::String,
)];

const fn log_at(member: &'static str, documentation: &'static str) -> Function {
    Function {
        namespace: "Log",
        member,
        kind: FunctionKind::LogAt(member),
        parameters: LOG_MESSAGE,
        result: None,
        documentation,
    }
}

const fn math(
    kind: MathFunction,
    labels: &'static [Parameter],
    result: &'static str,
    docs: &'static str,
) -> Function {
    Function {
        namespace: "Math",
        member: kind.name(),
        kind: FunctionKind::Math(kind),
        parameters: labels,
        result: Some(result),
        documentation: docs,
    }
}

use crate::ast::Type;

/// Prefix for live GPU texture sources registered by the host.
pub const NATIVE_TEXTURE_PREFIX: &str = "native:";
/// Prefix for a window texture sourced from an existing scene capture attachment.
pub const CAPTURE_TEXTURE_PREFIX: &str = "capture:";

const DATE: Parameter = Parameter::with_type("date: Date", &Type::Date);
const DATE_FALLBACK: Parameter = Parameter::with_type("fallback: Date", &Type::Date);
const TEXT: Parameter = Parameter::with_type("text: string", &Type::String);
const NUMBER: Parameter = Parameter::with_type("value: float", &Type::Float);
const MODEL: Parameter = Parameter::new("model: [int] | [string] | [Date] | [Record] | [hit3d]");
const WRITABLE_MODEL: Parameter = Parameter::new("model: writable [Row]");
const MODEL_ROW: Parameter = Parameter::new("value: Row");
const MODEL_INDEX: Parameter = Parameter::with_type("index: int", &Type::Int);

const fn model_edit(
    edit: ModelEditKind,
    parameters: &'static [Parameter],
    documentation: &'static str,
) -> Function {
    Function {
        namespace: "Model",
        member: edit.name(),
        kind: FunctionKind::ModelEdit(edit),
        parameters,
        result: None,
        documentation,
    }
}
const OPACITY: Parameter = Parameter::with_type("alpha: float", &Type::Float);
const RGB: &[Parameter] = &[
    Parameter::with_type("red: int", &Type::Int),
    Parameter::with_type("green: int", &Type::Int),
    Parameter::with_type("blue: int", &Type::Int),
];
const RGBA: &[Parameter] = &[RGB[0], RGB[1], RGB[2], OPACITY];
const COLOR: Parameter = Parameter::with_type("color: color", &Type::Color);

const fn color(
    kind: ColorFunction,
    parameters: &'static [Parameter],
    docs: &'static str,
) -> Function {
    Function {
        namespace: "Colors",
        member: kind.name(),
        kind: FunctionKind::Color(kind),
        parameters,
        result: Some("color"),
        documentation: docs,
    }
}

const fn string(
    kind: StringFunction,
    parameters: &'static [Parameter],
    result: &'static str,
    docs: &'static str,
) -> Function {
    Function {
        namespace: "Strings",
        member: kind.name(),
        kind: FunctionKind::String(kind),
        parameters,
        result: Some(result),
        documentation: docs,
    }
}

const XY: &[Parameter] = &[
    Parameter::with_type("x: length", &Type::Length),
    Parameter::with_type("y: length", &Type::Length),
];
const TRANSFORM: Parameter = Parameter::with_type("transform: transform2d", &Type::Transform2D);
const TRANSFORM_3D: Parameter = Parameter::with_type("transform: transform3d", &Type::Transform3D);
const TRANSFORM_3D_FALLBACK: Parameter =
    Parameter::with_type("fallback: transform3d", &Type::Transform3D);
const POINT: Parameter = Parameter::with_type("point: point2d", &Type::Point2D);
const VECTOR: Parameter = Parameter::with_type("vector: vector2d", &Type::Vector2D);

pub const SCENE_OBJECT_FIELDS: &[(&str, Type)] = &[
    ("id", Type::String),
    ("x", Type::Float),
    ("y", Type::Float),
    ("z", Type::Float),
    ("scale-x", Type::Float),
    ("scale-y", Type::Float),
    ("scale-z", Type::Float),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
    ("color", Type::Color),
];

/// Map properties that accept RGBA channel selectors. The boolean allows RGB.
pub const SCENE_MATERIAL_CHANNEL_FIELDS: &[(&str, bool)] = &[
    ("base-color-channel", true),
    ("emissive-channel", true),
    ("metalness-channel", false),
    ("roughness-channel", false),
    ("glossiness-channel", false),
    ("opacity-channel", false),
    ("height-channel", false),
    ("iridescence-channel", false),
    ("iridescence-thickness-channel", false),
    ("sheen-roughness-channel", false),
    ("diffuse-transmission-channel", false),
    ("occlusion-channel", false),
    ("specular-channel", false),
    ("specular-color-channel", true),
    ("transmission-channel", false),
    ("thickness-channel", false),
    ("clearcoat-channel", false),
    ("clearcoat-roughness-channel", false),
];

pub const SCALAR_TEXTURE_CHANNELS: &[(&str, &str)] = &[
    ("r", "Read the red channel"),
    ("g", "Read the green channel"),
    ("b", "Read the blue channel"),
    ("a", "Read the alpha channel"),
];

pub const COLOR_TEXTURE_CHANNELS: &[(&str, &str)] = &[
    ("rgb", "Use the texture color and alpha"),
    SCALAR_TEXTURE_CHANNELS[0],
    SCALAR_TEXTURE_CHANNELS[1],
    SCALAR_TEXTURE_CHANNELS[2],
    SCALAR_TEXTURE_CHANNELS[3],
];

pub const SCENE_VERTEX_MASK_FIELDS: &[&str] = &[
    "vertex-metalness-channel",
    "vertex-roughness-channel",
    "vertex-occlusion-channel",
    "vertex-specular-channel",
    "vertex-normal-channel",
    "vertex-clearcoat-channel",
    "vertex-clearcoat-roughness-channel",
    "vertex-clearcoat-normal-channel",
    "vertex-transmission-channel",
    "vertex-thickness-channel",
];

pub const SCENE_VERTEX_MASK_CHANNELS: &[(&str, &str)] = &[
    ("none", "Use the material factor without a vertex mask"),
    SCALAR_TEXTURE_CHANNELS[0],
    SCALAR_TEXTURE_CHANNELS[1],
    SCALAR_TEXTURE_CHANNELS[2],
    SCALAR_TEXTURE_CHANNELS[3],
];

pub const SCENE_MATERIAL_FIELDS: &[(&str, Type)] = &[
    ("source-material", Type::MeshMaterial3D),
    ("opacity", Type::Float),
    ("invert-opacity-map-value", Type::Bool),
    ("height-amount", Type::Float),
    ("sheen-color", Type::Color),
    ("sheen-roughness", Type::Float),
    ("diffuse-transmission", Type::Float),
    ("diffuse-transmission-color", Type::Color),
    ("iridescence-factor", Type::Float),
    ("iridescence-index-of-refraction", Type::Float),
    ("iridescence-thickness-minimum", Type::Float),
    ("iridescence-thickness-maximum", Type::Float),
    ("min-height-map-samples", Type::Int),
    ("max-height-map-samples", Type::Int),
    ("material-shader", Type::String),
    ("light-probe", Type::String),
    ("shader-parameters", Type::Vector3D),
    ("shader-displacement", Type::Float),
    ("material-workflow", Type::String),
    ("glossiness", Type::Float),
    ("point-size", Type::Float),
    ("line-width", Type::Float),
    ("normal-strength", Type::Float),
    ("clearcoat-normal-strength", Type::Float),
    ("enabled", Type::Bool),
    ("vertex-colors", Type::Bool),
    ("base-color", Type::Color),
    ("metalness", Type::Float),
    ("anisotropy-strength", Type::Float),
    ("anisotropy-rotation", Type::Float),
    ("roughness", Type::Float),
    ("emissive-color", Type::Color),
    ("emissive-factor", Type::Vector3D),
    ("emissive-strength", Type::Float),
    ("alpha-mode", Type::String),
    ("blend-mode", Type::String),
    ("depth-draw-mode", Type::String),
    ("cull-mode", Type::String),
    ("alpha-cutoff", Type::Float),
    ("unlit", Type::Bool),
    ("clearcoat", Type::Float),
    ("clearcoat-roughness", Type::Float),
    ("transmission", Type::Float),
    ("index-of-refraction", Type::Float),
    ("occlusion-amount", Type::Float),
    ("specular-amount", Type::Float),
    ("specular-tint", Type::Float),
    ("specular-color", Type::Color),
    ("thickness", Type::Float),
    ("attenuation-color", Type::Color),
    ("attenuation-distance", Type::Float),
    ("dispersion", Type::Float),
    ("fresnel-power", Type::Float),
    ("fresnel-scale", Type::Float),
    ("fresnel-bias", Type::Float),
    ("fresnel-scale-bias-enabled", Type::Bool),
    ("clearcoat-fresnel-power", Type::Float),
    ("clearcoat-fresnel-scale", Type::Float),
    ("clearcoat-fresnel-bias", Type::Float),
    ("clearcoat-fresnel-scale-bias-enabled", Type::Bool),
];

pub const SCENE_MATERIAL_MAP_FIELDS: &[&str] = &[
    "base-color-map",
    "opacity-map",
    "height-map",
    "iridescence-map",
    "iridescence-thickness-map",
    "sheen-color-map",
    "sheen-roughness-map",
    "diffuse-transmission-map",
    "diffuse-transmission-color-map",
    "metallic-roughness-map",
    "metalness-map",
    "roughness-map",
    "glossiness-map",
    "emissive-map",
    "occlusion-map",
    "normal-map",
    "clearcoat-map",
    "clearcoat-roughness-map",
    "clearcoat-normal-map",
    "transmission-map",
    "specular-map",
    "specular-color-map",
    "specular-reflection-map",
    "thickness-map",
    "anisotropy-map",
];

pub const SCENE_TEXTURE_UV_TRANSFORM_FIELDS: &[&str] = &[
    "uv-scale-u",
    "uv-scale-v",
    "uv-pivot-u",
    "uv-pivot-v",
    "uv-offset-u",
    "uv-offset-v",
    "uv-rotation",
    "uv-flip-u",
    "uv-flip-v",
];

pub const SCENE_TEXTURE_FIELDS: &[(&str, Type)] = &[
    ("source", Type::String),
    ("data", Type::TextureData2D),
    ("wrap-u", Type::String),
    ("wrap-v", Type::String),
    ("min-filter", Type::String),
    ("mag-filter", Type::String),
    ("mip-filter", Type::String),
    ("max-anisotropy", Type::Int),
    ("uv-set", Type::Int),
    ("uv-scale-u", Type::Float),
    ("uv-scale-v", Type::Float),
    ("uv-pivot-u", Type::Float),
    ("uv-pivot-v", Type::Float),
    ("uv-offset-u", Type::Float),
    ("uv-offset-v", Type::Float),
    ("uv-rotation", Type::Float),
    ("uv-flip-u", Type::Bool),
    ("uv-flip-v", Type::Bool),
];

pub const SCENE_SKY_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("shader", Type::String),
    ("shader-parameters", Type::Vector3D),
    ("ibl-samples", Type::Int),
    ("ibl-render-frames", Type::Int),
    ("skybox-mode", Type::String),
    ("sky-horizon-color", Type::Color),
    ("sky-top-color", Type::Color),
    ("sky-curve", Type::Float),
    ("sky-energy", Type::Float),
    ("ground-horizon-color", Type::Color),
    ("ground-bottom-color", Type::Color),
    ("ground-curve", Type::Float),
    ("ground-energy", Type::Float),
    ("sun-color", Type::Color),
    ("sun-curve", Type::Float),
    ("sun-energy", Type::Float),
    ("sun-latitude", Type::Float),
    ("sun-longitude", Type::Float),
    ("sun-angle-min", Type::Float),
    ("sun-angle-max", Type::Float),
    ("resolution", Type::Int),
];

pub const SHADER_EFFECT_TEXTURE_LIMIT: usize = 16;

pub const SHADER_UNIFORM_TYPES: &[Type] = &[
    Type::Bool,
    Type::Int,
    Type::Float,
    Type::Length,
    Type::Percent,
    Type::Point2D,
    Type::Vector2D,
    Type::Point3D,
    Type::Vector3D,
    Type::Color,
    Type::Quaternion3D,
    Type::Transform2D,
];

pub const SCENE_SKYBOX_MODES: &[(&str, &str)] = &[
    ("cubemap", "Sample the sky cubemap"),
    (
        "screen-space-full",
        "Evaluate the sky shader at the viewport raster resolution",
    ),
    (
        "screen-space-half",
        "Evaluate the sky shader at half resolution per axis",
    ),
    (
        "screen-space-quarter",
        "Evaluate the sky shader at quarter resolution per axis",
    ),
];

pub const SCENE_TEXTURE_WRAP: &[(&str, &str)] = &[
    ("repeat", "Tile at the UV boundary"),
    ("clamp", "Extend the edge texels"),
    ("mirror", "Mirror every other tile"),
];

pub const SCENE_TEXTURE_FILTER: &[(&str, &str)] = &[
    ("nearest", "Select the nearest texel"),
    ("linear", "Interpolate between neighboring texels"),
];

pub const SCENE_TEXTURE_MIPS: &[(&str, &str)] = &[
    ("none", "Use only the source level"),
    ("nearest", "Select the nearest mip level"),
    ("linear", "Interpolate between mip levels"),
];

pub const SCENE_MATERIAL_BLEND_MODES: &[(&str, &str)] = &[
    ("source-over", "Composite with source alpha"),
    ("screen", "Lighten using inverted multiplication"),
    ("multiply", "Darken by multiplying colors"),
];

pub const SCENE_DEPTH_DRAW_MODES: &[(&str, &str)] = &[
    (
        "opaque-only",
        "Write depth for opaque and alpha-cutout meshes",
    ),
    ("always", "Write depth for every surviving color fragment"),
    ("never", "Keep depth testing and disable depth writes"),
    (
        "opaque-prepass",
        "Write depth for opaque texels in a dedicated pass",
    ),
];

pub const SCENE_CULL_MODES: &[(&str, &str)] = &[
    ("back", "Discard back-facing triangles"),
    ("front", "Discard front-facing triangles"),
    ("none", "Render and pick both sides"),
];

pub const SCENE_MATERIAL_WORKFLOWS: &[(&str, &str)] = &[
    (
        "metallic-roughness",
        "Principled metallic and roughness factors",
    ),
    (
        "specular-glossiness",
        "Independent diffuse albedo, specular color, and glossiness",
    ),
];

pub const SCENE_ALPHA_MODES: &[(&str, &str)] = &[
    (
        "default",
        "Keep source alpha when other settings enable blending",
    ),
    ("opaque", "Opaque surface with depth writes"),
    ("mask", "Cut out surfaces below alpha-cutoff"),
    ("blend", "Composite partially transparent surfaces"),
];

pub const SCENE_PHYSICS_BODY_KINDS: &[(&str, &str)] = &[
    ("fixed", "Stationary rigid body"),
    ("dynamic", "Rigid body moved by the solver"),
    ("kinematic", "Rigid body moved by authored targets"),
    ("trigger", "Nonblocking overlap sensor"),
];

pub const SCENE_PHYSICS_MASS_MODES: &[(&str, &str)] = &[
    (
        "mass",
        "Derive inertia from the shapes at the specified total mass.",
    ),
    (
        "default-density",
        "Derive mass and inertia from the world's default density.",
    ),
    (
        "density",
        "Derive mass and inertia from the body's own density.",
    ),
    (
        "inertia-tensor",
        "Use the specified mass, center of mass and principal inertia.",
    ),
    (
        "inertia-matrix",
        "Diagonalize the specified body-local inertia matrix.",
    ),
];

pub const PHYSICS_INERTIA_MATRIX_FIELDS: &[(&str, Type)] = &[
    ("column-x", Type::Vector3D),
    ("column-y", Type::Vector3D),
    ("column-z", Type::Vector3D),
];

pub const PHYSICS_MATERIAL_FIELDS: &[(&str, Type)] = &[
    ("static-friction", Type::Float),
    ("dynamic-friction", Type::Float),
    ("restitution", Type::Float),
];

pub const SCENE_PHYSICS_BODY_FIELDS: &[(&str, Type)] = &[
    ("id", Type::String),
    ("body-kind", Type::String),
    ("position", Type::Point3D),
];

pub const SCENE_PHYSICS_BODY_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("rotation", Type::Vector3D),
    ("orientation", Type::Quaternion3D),
    ("collision-layer", Type::Int),
    ("collision-mask", Type::Int),
    ("linear-axis-lock", Type::Int),
    ("angular-axis-lock", Type::Int),
    ("mass", Type::Float),
    ("friction", Type::Float),
    ("restitution", Type::Float),
];

pub const SCENE_PHYSICS_JOINT_KINDS: &[(&str, &str)] = &[
    ("fixed", "Lock both local joint frames together"),
    ("spherical", "Join anchors and allow free rotation"),
    ("revolute", "Rotate around the local X axis"),
    ("prismatic", "Slide along the local X axis"),
    ("distance", "Constrain the distance between local anchors"),
];

pub const SCENE_PHYSICS_JOINT_FIELDS: &[(&str, Type)] = &[
    ("id", Type::String),
    ("joint-kind", Type::String),
    ("first", Type::String),
    ("second", Type::String),
    ("first-anchor", Type::Point3D),
    ("second-anchor", Type::Point3D),
];

pub const SCENE_PHYSICS_JOINT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("first-rotation", Type::Vector3D),
    ("second-rotation", Type::Vector3D),
    ("min", Type::Float),
    ("max", Type::Float),
];

pub const SCENE_ANIMATION_LAYER_FIELDS: &[(&str, Type)] = &[
    ("clip", Type::String),
    ("time", Type::Float),
    ("looping", Type::Bool),
    ("weight", Type::Float),
    ("root-node", Type::String),
    ("mode", Type::String),
];
pub const SCENE_ANIMATION_LAYER_MODES: &[&str] = &["override", "additive", "blend"];

pub const SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("camera-fov", Type::Float),
    ("camera-fov-axis", Type::String),
    ("camera-width", Type::Float),
    ("camera-height", Type::Float),
    ("camera-aspect-ratio", Type::Float),
    ("camera-near", Type::Float),
    ("camera-far", Type::Float),
    ("camera-reverse-depth", Type::Bool),
    ("camera-frustum-culling", Type::Bool),
];

pub const SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("constant-fade", Type::Float),
    ("linear-fade", Type::Float),
    ("quadratic-fade", Type::Float),
    ("enabled", Type::Bool),
    ("intensity-multiplier", Type::Float),
    ("tint", Type::Color),
    ("casts-shadow", Type::Bool),
];

pub const SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("translation", Type::Vector3D),
    ("rotation", Type::Quaternion3D),
    ("scale", Type::Vector3D),
    ("weight", Type::Float),
];

pub const SCENE_COLLISION_SHAPE_FIELDS: &[(&str, Type)] = &[
    ("shape", Type::String),
    ("mesh", Type::String),
    ("position", Type::Point3D),
    ("size", Type::Vector3D),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
];

pub const SCENE_COLLISION_SHAPES: &[(&str, &str)] = &[
    ("box", "Centered box collider"),
    ("sphere", "Centered sphere collider"),
    ("cylinder", "Capped cylinder collider centered along Y"),
    (
        "cone",
        "Capped cone collider with its base at the local origin",
    ),
    ("capsule", "Centered capsule along the local Y axis"),
    ("mesh", "Use the triangle surfaces of a mesh resource"),
];

pub const SCENE_INSTANCE_DATA_FIELDS: [&str; 4] = ["x", "y", "z", "w"];

pub const INSTANCE_TABLE_ROW_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("scale", Type::Vector3D),
    ("rotation", Type::Vector3D),
    ("orientation", Type::Quaternion3D),
    ("color", Type::Color),
    ("data-x", Type::Float),
    ("data-y", Type::Float),
    ("data-z", Type::Float),
    ("data-w", Type::Float),
];

pub const SCENE_REPEAT_POSITION_FIELDS: &[(&str, Type)] = &[("position", Type::Point3D)];
pub const SCENE_REPEAT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("scale", Type::Vector3D),
    ("rotation", Type::Vector3D),
    ("orientation", Type::Quaternion3D),
    ("key", Type::String),
    ("active", Type::Bool),
];

pub const SCENE_RANDOM_INSTANCE_FIELDS: &[(&str, Type)] = &[
    ("count", Type::Int),
    ("enabled", Type::Bool),
    ("seed", Type::Int),
    ("position-min", Type::Vector3D),
    ("position-max", Type::Vector3D),
    ("rotation-min", Type::Vector3D),
    ("rotation-max", Type::Vector3D),
    ("scale-min", Type::Vector3D),
    ("scale-max", Type::Vector3D),
    ("proportional-scale", Type::Bool),
    ("color-min", Type::Color),
    ("color-max", Type::Color),
    ("color-model", Type::String),
    ("proportional-color", Type::Bool),
    ("hue-min", Type::Float),
    ("hue-max", Type::Float),
    ("grid-spacing", Type::Vector3D),
];

pub const SCENE_RANDOM_COLOR_MODELS: &[(&str, &str)] = &[
    ("rgb", "Sample sRGB channels (default)"),
    ("hsv", "Sample hue, saturation and value"),
    ("hsl", "Sample hue, saturation and lightness"),
];

pub const ROTATION_KEY_FIELDS: &[(&str, Type)] =
    &[("time", Type::Float), ("orientation", Type::Quaternion3D)];

pub const SCENE_OBJECT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("model-blend-mode", Type::String),
    ("model-blend-order", Type::String),
    ("model-blend-end-node", Type::String),
    ("model-blend-activation-node", Type::String),
    ("model-blend-activation-speed", Type::Float),
    ("model-blend-time", Type::Float),
    ("model-blend-duration", Type::Float),
    ("model-blend-stagger", Type::Float),
    ("model-blend-arrival", Type::Float),
    ("model-blend-origin", Type::Point3D),
    ("model-blend-offset", Type::Vector3D),
    ("model-blend-orientation", Type::Quaternion3D),
    ("model-blend-scale", Type::Vector3D),
    ("model-blend-velocity", Type::Vector3D),
    ("model-blend-spread", Type::Vector3D),
    ("model-blend-gravity", Type::Vector3D),
    ("model-blend-spin", Type::Vector3D),
    ("model-blend-axis", Type::Vector3D),
    ("model-blend-seed", Type::Int),
    ("orientation", Type::Quaternion3D),
    ("depth-bias", Type::Float),
    ("motion-vector-enabled", Type::Bool),
    ("motion-vector-scale", Type::Float),
    ("instancing-lod-min", Type::Float),
    ("instancing-lod-max", Type::Float),
    ("instancing-lod-factor", Type::Float),
    ("physics-body", Type::String),
    ("mesh", Type::String),
    ("mesh-asset", Type::MeshAsset3D),
    ("material-variant", Type::String),
    ("instance-of", Type::String),
    ("instance-root", Type::String),
    ("instance-table", Type::InstanceTable3D),
    ("instance-start-index", Type::Int),
    ("instance-count-override", Type::Int),
    ("instance-has-transparency", Type::Bool),
    ("instance-depth-sorting", Type::Bool),
    ("instance-shadow-bounds-min", Type::Vector3D),
    ("instance-shadow-bounds-max", Type::Vector3D),
    ("instance-template", Type::Bool),
    ("animation", Type::String),
    ("animation-time", Type::Float),
    ("animation-loop", Type::Bool),
    ("animation-to", Type::String),
    ("animation-to-time", Type::Float),
    ("animation-to-loop", Type::Bool),
    ("animation-blend", Type::Float),
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("visible", Type::Bool),
    ("opacity", Type::Float),
    ("lod-switch", Type::Bool),
    ("lod-camera", Type::String),
    ("lod-fade-distance", Type::Float),
    ("lod-of", Type::String),
    ("lod-max-size", Type::Length),
    ("lod-min-distance", Type::Float),
    ("lod-bias", Type::Float),
    ("camera-lod-bias", Type::Float),
    ("pickable", Type::Bool),
    ("collidable", Type::Bool),
    ("trigger", Type::Bool),
    ("pivot-x", Type::Float),
    ("pivot-y", Type::Float),
    ("pivot-z", Type::Float),
    ("camera-kind", Type::String),
    ("camera-fov", Type::Float),
    ("camera-fov-axis", Type::String),
    ("camera-height", Type::Float),
    ("camera-width", Type::Float),
    ("camera-look-at", Type::String),
    ("look-at", Type::String),
    ("look-at-point", Type::Point3D),
    ("look-at-up", Type::Vector3D),
    ("camera-look-at-point", Type::Point3D),
    ("camera-up", Type::Vector3D),
    ("camera-clip-normal", Type::Vector3D),
    ("camera-clip-space", Type::String),
    ("camera-reverse-depth", Type::Bool),
    ("camera-frustum-culling", Type::Bool),
    ("camera-near", Type::Float),
    ("camera-far", Type::Float),
    ("camera-left", Type::Float),
    ("camera-right", Type::Float),
    ("camera-bottom", Type::Float),
    ("camera-top", Type::Float),
    ("casts-shadow", Type::Bool),
    ("receives-shadow", Type::Bool),
    ("receives-reflections", Type::Bool),
    ("casts-reflections", Type::Bool),
    ("layers", Type::Int),
    ("lightmap", Type::Image),
    ("lightmap-mode", Type::String),
    ("bake-role", Type::String),
    ("lightmap-size", Type::Int),
    ("lightmap-texels-per-unit", Type::Float),
    ("lightmap-intensity", Type::Float),
    ("lightmap-u", Type::Float),
    ("lightmap-v", Type::Float),
    ("lightmap-width", Type::Float),
    ("lightmap-height", Type::Float),
];

pub const MODEL_BLEND_MODES: &[(&str, &str)] = &[
    (
        "explode",
        "Release the model's triangles along particle trajectories",
    ),
    (
        "construct",
        "Assemble the model from triangles emitted at a local point",
    ),
    (
        "transfer",
        "Release and reassemble the model at a destination transform",
    ),
];

pub const MODEL_BLEND_ORDERS: &[(&str, &str)] = &[
    ("sequential", "Release triangles in mesh order"),
    ("random", "Use a reproducible per-triangle release time"),
    (
        "activation",
        "Sweep the release plane along the activation axis",
    ),
];

pub const SCENE_PARTICLE_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("color", Type::Color),
    ("size", Type::Float),
    ("lifetime", Type::Float),
];

pub const SCENE_CAPTURE_FIELDS: &[(&str, Type)] = &[("name", Type::String)];
pub const SCENE_CAPTURE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("camera", Type::String),
    ("reflection-plane", Type::String),
    ("color-source", Type::String),
    ("color-format", Type::String),
    ("mipmaps", Type::Bool),
    ("material-data-format", Type::String),
    ("material-data-1-format", Type::String),
    ("material-data-2-format", Type::String),
    ("augment-shader", Type::String),
    ("augment-parameters", Type::Vector3D),
    ("render-extensions", Type::StringList),
    ("render-extension-revision", Type::Int),
    ("combine-attachments", Type::Bool),
    ("skybox", Type::Bool),
    ("preserve-color", Type::Bool),
    ("preserve-depth-stencil", Type::Bool),
    ("discard-depth-stencil", Type::Bool),
    ("multisample-count", Type::Int),
    ("attachment-reset-revision", Type::Int),
    ("depth-source", Type::String),
    ("depth-clear", Type::Float),
    ("stencil-clear", Type::Int),
    ("stencil-source", Type::String),
    ("renderables", Type::String),
    ("layers", Type::Int),
    ("scale", Type::Float),
    ("background", Type::Color),
    ("enabled", Type::Bool),
];

pub const SCENE_SCISSOR_FIELDS: &[(&str, Type)] = &[
    ("x", Type::Length),
    ("y", Type::Length),
    ("width", Type::Length),
    ("height", Type::Length),
    ("enabled", Type::Bool),
];

pub const SCENE_CAPTURE_SUBPASS_FIELDS: &[(&str, Type)] = &[
    ("layers", Type::Int),
    ("renderables", Type::String),
    ("material-mode", Type::String),
    ("augment-shader", Type::String),
    ("augment-parameters", Type::Vector3D),
    ("enabled", Type::Bool),
];

pub const SCENE_CAPTURE_MATERIAL_MODES: &[(&str, &str)] = &[
    (
        "inherit",
        "Use the local override or inherit the capture material and augmentation",
    ),
    (
        "original",
        "Use the model's original material without capture augmentation",
    ),
    (
        "override",
        "Use the local override without inheriting the capture material or augmentation",
    ),
    (
        "augment",
        "Use the model's material with the subpass's own augment shader and inputs",
    ),
];

pub const SCENE_MODEL_SELECTION_FIELDS: &[(&str, Type)] = &[
    ("include", Type::StringList),
    ("exclude", Type::StringList),
    ("recursive", Type::Bool),
];

pub const SCENE_CAPTURE_RECT_FIELDS: &[&str] = &["x", "y", "width", "height"];

pub const SCENE_CAPTURE_PIPELINE_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("depth-test", Type::Bool),
    ("depth-write", Type::Bool),
    ("depth-compare", Type::String),
    ("color-write", Type::Bool),
    ("polygon-mode", Type::String),
    ("cull-mode", Type::String),
    ("blend-mode", Type::String),
    ("blend-constant", Type::Color),
];

pub const SCENE_CAPTURE_POLYGON_MODES: &[(&str, &str)] = &[
    ("fill", "Rasterize the complete triangle surface"),
    ("line", "Rasterize triangle edges as a wireframe"),
];

pub const SCENE_CAPTURE_STENCIL_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("reference", Type::Int),
    ("read-mask", Type::Int),
    ("write-mask", Type::Int),
    ("compare", Type::String),
    ("fail", Type::String),
    ("depth-fail", Type::String),
    ("pass", Type::String),
];

pub const SCENE_CAPTURE_STENCIL_OPS: &[(&str, &str)] = &[
    ("keep", "Preserve the existing stencil value"),
    ("zero", "Write zero"),
    ("replace", "Write the stencil reference"),
    ("invert", "Invert each selected bit"),
    ("increment-clamp", "Increment up to 255"),
    ("decrement-clamp", "Decrement down to zero"),
    ("increment-wrap", "Increment, wrapping from 255 to zero"),
    ("decrement-wrap", "Decrement, wrapping from zero to 255"),
];

pub const SCENE_CAPTURE_DEPTH_COMPARES: &[(&str, &str)] = &[
    ("material", "Use the material's depth comparison"),
    ("never", "Reject every fragment"),
    ("less", "Accept fragments nearer than the stored depth"),
    ("less-equal", "Accept nearer fragments and equal depth"),
    ("equal", "Accept fragments at the stored depth"),
    ("not-equal", "Reject fragments at the stored depth"),
    ("greater-equal", "Accept farther fragments and equal depth"),
    ("greater", "Accept fragments farther than the stored depth"),
    ("always", "Accept every fragment"),
];

pub const SCENE_CAPTURE_BLENDS: &[(&str, &str)] = &[
    ("material", "Use the material's blend mode"),
    ("replace", "Write incoming color directly"),
    (
        "source-over",
        "Composite premultiplied color over the existing color",
    ),
    ("additive", "Add incoming color to the existing color"),
    ("multiply", "Multiply existing color"),
    ("screen", "Screen blend with existing color"),
];

pub const SCENE_CAPTURE_TARGET_BLEND_ATTACHMENTS: &[(&str, &str)] = &[
    ("color", "Main scene color attachment"),
    ("normal-roughness", "World normal and surface roughness"),
    ("base-color-metalness", "Linear base color and metalness"),
    ("emissive-occlusion", "Linear emissive color and occlusion"),
    ("material-data", "First custom material output"),
    ("material-data-1", "Second custom material output"),
    ("material-data-2", "Third custom material output"),
];

pub const SCENE_CAPTURE_TARGET_BLEND_FIELDS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("blend-enabled", Type::Bool),
    ("write-mask", Type::Int),
    ("constant", Type::Color),
    ("source-color", Type::String),
    ("destination-color", Type::String),
    ("color-operation", Type::String),
    ("source-alpha", Type::String),
    ("destination-alpha", Type::String),
    ("alpha-operation", Type::String),
];

pub const SCENE_CAPTURE_BLEND_FACTORS: &[(&str, &str)] = &[
    ("zero", "Multiply by zero"),
    ("one", "Multiply by one"),
    ("src", "Multiply by the fragment channels"),
    (
        "one-minus-src",
        "Multiply by one minus the fragment channels",
    ),
    ("src-alpha", "Multiply by the fragment alpha"),
    (
        "one-minus-src-alpha",
        "Multiply by one minus the fragment alpha",
    ),
    ("dst", "Multiply by the attachment channels"),
    (
        "one-minus-dst",
        "Multiply by one minus the attachment channels",
    ),
    ("dst-alpha", "Multiply by the attachment alpha"),
    (
        "one-minus-dst-alpha",
        "Multiply by one minus the attachment alpha",
    ),
    (
        "src-alpha-saturated",
        "Multiply RGB by min(source alpha, 1 - destination alpha)",
    ),
    ("constant", "Multiply by the blend constant"),
    (
        "one-minus-constant",
        "Multiply by one minus the blend constant",
    ),
];

pub const SCENE_CAPTURE_BLEND_OPERATIONS: &[(&str, &str)] = &[
    ("add", "Add the scaled fragment and attachment values"),
    (
        "subtract",
        "Subtract the scaled attachment from the scaled fragment",
    ),
    (
        "reverse-subtract",
        "Subtract the scaled fragment from the scaled attachment",
    ),
    ("min", "Keep the lower unscaled channel value"),
    ("max", "Keep the higher unscaled channel value"),
];

pub const SCENE_CAPTURE_DEPTH_FORMATS: &[(&str, &str)] = &[
    (
        "auto",
        "Choose depth32 or depth24-stencil8 based on stencil use",
    ),
    ("depth16", "16-bit normalized hardware depth"),
    (
        "depth24",
        "Hardware depth with at least 24 bits of precision",
    ),
    ("depth32", "32-bit floating-point hardware depth"),
    (
        "depth24-stencil8",
        "Combined hardware depth with an 8-bit stencil",
    ),
];

pub const SCENE_CAPTURE_RENDERABLES: &[(&str, &str)] = &[
    (
        "all",
        "Render opaque and transparent geometry and Item2D panels",
    ),
    (
        "all-3d",
        "Render opaque and transparent 3D geometry and particles",
    ),
    ("opaque", "Render opaque and alpha-masked geometry"),
    (
        "transparent",
        "Render blended geometry, translucent particles and Item2D panels",
    ),
    (
        "transparent-3d",
        "Render blended 3D geometry and translucent particles",
    ),
    (
        "item2d",
        "Render only Item2D panels using the capture depth and stencil",
    ),
    (
        "skybox",
        "Draw only the skybox against the capture depth and stencil",
    ),
    (
        "none",
        "Compose capture inputs over the background without geometry",
    ),
];

pub const SCENE_EFFECT_FIELDS: &[(&str, Type)] = &[("shader", Type::String)];

pub const SCENE_EFFECT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("strength", Type::Float),
    ("depth", Type::Bool),
    ("scale", Type::Float),
    ("parameters", Type::Vector3D),
    ("output", Type::String),
    ("input", Type::String),
    ("history", Type::Bool),
    ("output-format", Type::String),
];

pub const SCENE_EFFECT_FORMATS: &[(&str, &str)] = &[
    (
        "rgba32f",
        "Four 32-bit float channels for high-precision linear color and alpha",
    ),
    (
        "rgba16f",
        "Four 16-bit float channels for HDR color and alpha",
    ),
    (
        "rgba8",
        "Four normalized 8-bit channels for linear color and alpha",
    ),
    ("rg32f", "Two 32-bit float data channels"),
    ("rg16f", "Two 16-bit float data channels"),
    ("rg8", "Two normalized 8-bit data channels"),
    ("r32f", "One 32-bit float data channel"),
    ("r16f", "One 16-bit float data channel"),
    ("r16", "One normalized 16-bit data channel"),
    ("r8", "One normalized 8-bit data channel"),
];

pub const SCENE_CAPTURE_ATTACHMENTS: &[(&str, &str)] = &[
    ("color", "Scene-linear HDR color"),
    ("depth", "Raw camera depth, sampled at the nearest pixel"),
    (
        "normal-roughness",
        "World-space normal and material roughness",
    ),
    (
        "base-color-metalness",
        "Linear base color and material metalness",
    ),
    (
        "emissive-occlusion",
        "Linear HDR emission and material occlusion",
    ),
    (
        "material-data",
        "First programmable material data attachment",
    ),
    (
        "material-data-1",
        "Second programmable material data attachment",
    ),
    (
        "material-data-2",
        "Third programmable material data attachment",
    ),
];

pub const SCENE_EFFECT_COLOR_SPACES: &[(&str, &str)] = &[
    ("srgb", "Decode a color texture from sRGB to linear RGB"),
    ("linear", "Read texture channels as linear data"),
];

pub const SCENE_PARTICLE_EMISSION_ANIMATION_FIELDS: &[(&str, Type)] = &[
    ("mesh", Type::String),
    ("mesh-asset", Type::MeshAsset3D),
    ("node", Type::String),
    ("clip", Type::String),
    ("sample-rate", Type::Float),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("scale", Type::Vector3D),
];

pub const SCENE_PARTICLE_EMISSION_KEY_FIELDS: &[(&str, Type)] = &[
    ("time", Type::Float),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
];

pub const SCENE_PARTICLE_BURST_FIELDS: &[(&str, Type)] =
    &[("time", Type::Float), ("count", Type::Int)];

pub const SCENE_PARTICLE_BURST_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("duration", Type::Float),
    ("count-variation", Type::Int),
    ("enabled", Type::Bool),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("seed", Type::Int),
];

pub const SCENE_PARTICLE_COLOR_VARIATION_FIELDS: &[(&str, Type)] = &[
    ("red", Type::Float),
    ("green", Type::Float),
    ("blue", Type::Float),
    ("alpha", Type::Float),
];

pub const SCENE_PARTICLE_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("emitter-id", Type::String),
    ("follow-emitter", Type::String),
    ("follow-burst-at", Type::String),
    ("emission-loop", Type::Bool),
    ("particle-group", Type::String),
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("lifetime-variation", Type::Float),
    ("reversed", Type::Bool),
    ("size-variation", Type::Float),
    ("end-size-variation", Type::Float),
    ("end-size", Type::Float),
    ("start-time", Type::Float),
    ("rate", Type::Float),
    ("max-particles", Type::Int),
    ("velocity", Type::Vector3D),
    ("velocity-spread", Type::Vector3D),
    ("gravity", Type::Vector3D),
    ("fade-in", Type::Float),
    ("fade-out", Type::Float),
    ("fade-in-effect", Type::String),
    ("fade-out-effect", Type::String),
    ("unified-color-variation", Type::Bool),
    ("intensity", Type::Float),
    ("seed", Type::Int),
    ("layers", Type::Int),
    ("enabled", Type::Bool),
    ("sprite", Type::Image),
    ("sprite-frames", Type::Int),
    ("sprite-frame", Type::Int),
    ("sprite-duration", Type::Float),
    ("sprite-duration-variation", Type::Float),
    ("sprite-playback", Type::String),
    ("sprite-interpolate", Type::Bool),
    ("sprite-random-start", Type::Bool),
    ("sprite-billboard", Type::Bool),
    ("sprite-offset-x", Type::Float),
    ("sprite-offset-y", Type::Float),
    ("color-table", Type::Image),
    ("particle-blend-mode", Type::String),
    ("particle-sort-mode", Type::String),
    ("depth-bias", Type::Float),
    ("depth-fade-distance", Type::Float),
    ("emitter-shape", Type::String),
    ("emitter-mesh", Type::String),
    ("emitter-point-source", Type::String),
    ("emitter-point-randomize", Type::Bool),
    ("emitter-point-scale", Type::Vector3D),
    ("emitter-scene-root", Type::String),
    ("emitter-scene-exclude", Type::StringList),
    ("emitter-scene-center", Type::Point3D),
    ("emitter-scene-extents", Type::Vector3D),
    ("emitter-mesh-scale", Type::Vector3D),
    ("emitter-extents", Type::Vector3D),
    ("emitter-fill", Type::Bool),
    ("emitter-yaw", Type::Float),
    ("emitter-pitch", Type::Float),
    ("emitter-roll", Type::Float),
    ("velocity-mode", Type::String),
    ("velocity-cone-angle", Type::Float),
    ("velocity-target", Type::Point3D),
    ("velocity-target-spread", Type::Vector3D),
    ("velocity-target-normalized", Type::Bool),
    ("velocity-target-magnitude", Type::Float),
    ("velocity-speed-variation", Type::Float),
    ("trail-segments", Type::Int),
    ("trail-duration", Type::Float),
    ("trail-end-scale", Type::Float),
    ("trail-fade", Type::Float),
    ("trail-eol-fade", Type::Float),
    ("trail-length", Type::Float),
    ("trail-length-variation", Type::Float),
    ("trail-length-delta-min", Type::Float),
    ("trail-scale-multiplier", Type::Float),
    ("trail-alpha-fade", Type::Float),
    ("trail-texcoord-mode", Type::String),
    ("trail-texcoord-multiplier", Type::Float),
    ("particle-instances-only", Type::Bool),
    ("particle-model", Type::String),
    ("particle-model-scene", Type::SceneModel3D),
    ("particle-align-mode", Type::String),
    ("particle-align-target", Type::Point3D),
    ("particle-rotation", Type::Vector3D),
    ("particle-rotation-variation", Type::Vector3D),
    ("particle-angular-velocity", Type::Vector3D),
    ("particle-angular-velocity-variation", Type::Vector3D),
    ("particle-casts-shadow", Type::Bool),
    ("particle-receives-shadow", Type::Bool),
    ("particle-casts-reflections", Type::Bool),
];

pub const SCENE_PARTICLE_AFFECTOR_FIELDS: &[(&str, Type)] = &[("affector-kind", Type::String)];
pub const SCENE_PARTICLE_INSTANCE_MODEL_FIELDS: &[(&str, Type)] =
    &[("emitter", Type::String), ("model", Type::SceneModel3D)];

pub const SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("particle-group", Type::String),
    ("position", Type::Point3D),
    ("position-variation", Type::Vector3D),
    ("attractor-shape", Type::String),
    ("attractor-extents", Type::Vector3D),
    ("attractor-fill", Type::Bool),
    ("attractor-yaw", Type::Float),
    ("attractor-pitch", Type::Float),
    ("attractor-roll", Type::Float),
    ("attractor-mesh", Type::String),
    ("attractor-point-source", Type::String),
    ("attractor-point-randomize", Type::Bool),
    ("attractor-point-scale", Type::Vector3D),
    ("attractor-scene-root", Type::String),
    ("attractor-scene-exclude", Type::StringList),
    ("attractor-scene-center", Type::Point3D),
    ("attractor-scene-extents", Type::Vector3D),
    ("attractor-mesh-scale", Type::Vector3D),
    ("attractor-samples", Type::Int),
    ("direction", Type::Vector3D),
    ("duration", Type::Float),
    ("duration-variation", Type::Float),
    ("start-age", Type::Float),
    ("hide-at-end", Type::Bool),
    ("radius", Type::Float),
    ("outer-radius", Type::Float),
    ("strength", Type::Float),
    ("angular-speed", Type::Float),
    ("global-amount", Type::Vector3D),
    ("global-pace", Type::Vector3D),
    ("global-pace-start", Type::Vector3D),
    ("unique-amount", Type::Vector3D),
    ("unique-pace", Type::Vector3D),
    ("unique-amount-variation", Type::Float),
    ("unique-pace-variation", Type::Float),
    ("fade-in-duration", Type::Float),
    ("fade-out-duration", Type::Float),
    ("min-size", Type::Float),
    ("max-size", Type::Float),
    ("scale-mode", Type::String),
    ("scale-easing", Type::String),
    ("seed", Type::Int),
    ("layers", Type::Int),
    ("enabled", Type::Bool),
];
pub const PARTICLE_AFFECTOR_KINDS: &[(&str, &str)] = &[
    (
        "attractor",
        "Pull particles toward a destination over a fixed duration",
    ),
    (
        "repeller",
        "Displace particles outward within a falloff region",
    ),
    ("gravity", "Add constant world-space acceleration"),
    (
        "point-rotator",
        "Rotate particles around a shared world-space pivot",
    ),
    (
        "wander",
        "Offset each particle with shared and seeded local waves",
    ),
    (
        "scale",
        "Multiply particle size by a repeating age-based curve",
    ),
];

pub const PARTICLE_SCALE_MODES: &[(&str, &str)] = &[
    ("linear", "Ramp from minimum to maximum each cycle"),
    ("triangle", "Ramp up and down each cycle"),
    ("sine", "Smooth sine wave across the size range"),
    ("abs-sine", "Two smooth positive pulses per cycle"),
    (
        "step",
        "Switch from minimum to maximum halfway through the cycle",
    ),
    (
        "smooth-step",
        "Smoothly interpolate between minimum and maximum",
    ),
];

pub const PARTICLE_SCALE_EASINGS: &[(&str, &str)] = &[
    ("linear", "Constant speed"),
    ("ease-in", "Cubic acceleration"),
    ("ease-out", "Cubic deceleration"),
    ("ease-in-out", "Cubic acceleration and deceleration"),
];

pub const PARTICLE_EMITTER_SHAPES: &[(&str, &str)] = &[
    (
        "points",
        "Emit from positions authored in a CBOR point cloud",
    ),
    ("point", "Emit from the origin"),
    ("mesh", "Emit from the surface of a glTF mesh"),
    (
        "scene",
        "Emit from the visible mesh surfaces in a scene subtree",
    ),
    ("box", "Emit from a box volume or its faces"),
    ("sphere", "Emit from an ellipsoid volume or its surface"),
    (
        "cylinder",
        "Emit from a Y-axis cylinder with an elliptical cross section",
    ),
];

pub const PARTICLE_ATTRACTOR_SHAPES: &[(&str, &str)] = &[
    (
        "points",
        "Attract to positions authored in a CBOR point cloud",
    ),
    (
        "scene",
        "Attract to visible mesh surfaces in a scene subtree",
    ),
    ("point", "Attract to a single point"),
    ("mesh", "Attract to points on a glTF mesh surface"),
    ("box", "Attract to points within a box or on its faces"),
    (
        "sphere",
        "Attract to points within an ellipsoid or on its surface",
    ),
    (
        "cylinder",
        "Attract to points within a cylinder or on its surface",
    ),
];

pub const PARTICLE_SORT_MODES: &[(&str, &str)] = &[
    ("none", "Use the regular particle draw order"),
    ("newest", "Draw the newest particles first"),
    ("oldest", "Draw the oldest particles first"),
    (
        "distance",
        "Draw particles from farthest to nearest in camera depth",
    ),
];

pub const FOLLOW_BURST_EVENTS: &[(&str, &str)] = &[
    (
        "birth",
        "Schedule bursts at the source particle's birth position",
    ),
    (
        "death",
        "Schedule bursts at the source particle's final position",
    ),
];

pub const TRAIL_TEXCOORD_MODES: &[(&str, &str)] = &[
    ("stretch", "Stretch once over the sampled time interval"),
    (
        "fill",
        "Map one texture over the visible world-space trail length",
    ),
    ("relative", "Repeat by world distance from the trail head"),
    ("absolute", "Repeat by world distance traveled since birth"),
];

pub const PARTICLE_FADE_EFFECTS: &[(&str, &str)] = &[
    (
        "opacity",
        "Ramp the particle's opacity across the fade duration",
    ),
    ("scale", "Ramp the particle's size across the fade duration"),
    (
        "none",
        "Keep the particle's opacity and size during the fade interval",
    ),
];

pub const PARTICLE_ALIGNMENT_MODES: &[(&str, &str)] = &[
    (
        "none",
        "Use the particle's authored rotation in world space",
    ),
    (
        "start-velocity",
        "Align local +Z with the particle's initial velocity",
    ),
    (
        "velocity",
        "Align local +Z with the particle's current trajectory, including affectors",
    ),
    (
        "target",
        "Align local +Z with the world-space particle-align-target",
    ),
];

pub const PARTICLE_VELOCITY_MODES: &[(&str, &str)] = &[
    (
        "surface-normal",
        "Emit along the sampled normal. A follower without its own surface uses the source particle's normal.",
    ),
    (
        "surface-reflected",
        "Reflect around the sampled world-space normal. A follower can use the source birth direction at its own speed.",
    ),
    (
        "vector",
        "Apply component-wise variation to the velocity vector",
    ),
    (
        "normalized-vector",
        "Apply direction variation while preserving the nominal speed",
    ),
    (
        "cone",
        "Sample directions within a solid angle around the velocity",
    ),
    (
        "target",
        "Aim at a world-space target with optional distance scaling and signed magnitude",
    ),
];

pub const PARTICLE_BLEND_MODES: &[(&str, &str)] = &[
    (
        "source-over",
        "Composite premultiplied color over the destination",
    ),
    ("additive", "Add emitted light to the destination"),
    ("screen", "Lighten the destination using screen blending"),
    ("multiply", "Darken the destination with a color filter"),
];

pub const PARTICLE_SPRITE_PLAYBACK: &[(&str, &str)] = &[
    ("loop", "Play frames from left to right and loop"),
    ("reverse", "Play frames from right to left and loop"),
    ("ping-pong", "Reverse each time the sequence reaches an end"),
    (
        "ping-pong-reverse",
        "Play a ping-pong sequence starting from the last frame",
    ),
    ("once", "Play once and hold the last frame"),
    (
        "single-frame",
        "Hold the initial frame for the particle lifetime",
    ),
];

pub const SECTION_PLANE_SCOPES: &[(&str, &str)] = &[
    ("scene", "Clip the entire scene."),
    ("parent", "Clip the parent branch and its attached scenes."),
];

pub const PATH3D_WAYPOINT_FIELDS: &[(&str, Type)] = &[("position", Type::Point3D)];
pub const SIGHT_SAMPLE3D_FIELDS: &[(&str, Type)] =
    &[("position", Type::Point3D), ("weight", Type::Float)];
pub const BUOYANCY_SAMPLE3D_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("height", Type::Float),
    ("volume", Type::Float),
];
pub const PHYSICS_BODY_MOTION3D_FIELDS: &[(&str, Type)] = &[
    ("body", Type::Int),
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("velocity", Type::Vector3D),
    ("angular-velocity", Type::Vector3D),
];
pub const PHYSICS_FORCE_FIELD3D_FIELDS: &[(&str, Type)] = &[
    ("center", Type::Point3D),
    ("size", Type::Vector3D),
    ("rotation", Type::Vector3D),
    ("radius", Type::Float),
    ("acceleration", Type::Vector3D),
    ("attraction", Type::Float),
    ("drag", Type::Float),
    ("group-mask", Type::Int),
    ("priority", Type::Int),
    ("replace-gravity", Type::Bool),
];
pub const NAVIGATION_LINK3D_FIELDS: &[(&str, Type)] =
    &[("from-node", Type::Int), ("to-node", Type::Int)];
pub const NAVIGATION_LINK3D_OPTIONS: &[(&str, Type)] = &[
    ("enabled", Type::Bool),
    ("two-way", Type::Bool),
    ("penalty", Type::Float),
];

pub const PATH3D_INTERPOLATION: &[(&str, &str)] = &[
    ("linear", "Straight segments between waypoints"),
    ("catmull-rom", "Smooth curve through each waypoint"),
];

pub const PATH3D_SWEEP_PROFILES: &[(&str, &str)] = &[
    ("none", "Keep the path as a centerline"),
    ("ribbon", "Sweep a flat, two-sided strip"),
    ("tube", "Sweep a circular section along the path"),
];

pub const SCENE_SECTION_PLANE_FIELDS: &[(&str, Type)] =
    &[("point", Type::Point3D), ("normal", Type::Vector3D)];
pub const SCENE_SECTION_PLANE_OPTIONAL_FIELDS: &[(&str, Type)] = &[("cap-color", Type::Color)];

pub const SCENE_FOG_VOLUME_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("size", Type::Vector3D),
    ("density", Type::Float),
    ("color", Type::Color),
];

pub const SCENE_FOG_VOLUME_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("fog-shape", Type::String),
    ("visible", Type::Bool),
    ("layers", Type::Int),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
    ("fog-height-enabled", Type::Bool),
    ("fog-height-start", Type::Float),
    ("fog-height-end", Type::Float),
    ("fog-noise-amount", Type::Float),
    ("fog-noise-scale", Type::Float),
    ("fog-noise-offset", Type::Vector3D),
];

pub const FOG_VOLUME_SHAPES: &[(&str, &str)] = &[
    ("box", "Box, optionally rotated by yaw, pitch and roll"),
    ("sphere", "Sphere or ellipsoid with the specified size"),
];

pub const SCENE_REFLECTION_FIELDS: &[(&str, Type)] =
    &[("position", Type::Point3D), ("box-size", Type::Vector3D)];

pub const SCENE_REFLECTION_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("clear-color", Type::Color),
    ("capture-skybox", Type::Bool),
    ("capture-sections", Type::Bool),
    ("parent", Type::String),
    ("parent-node", Type::String),
    ("source", Type::String),
    ("texture", Type::String),
    ("capture-size", Type::Int),
    ("capture-revision", Type::Int),
    ("refresh-mode", Type::String),
    ("time-slicing", Type::String),
    ("layers", Type::Int),
    ("box-offset", Type::Vector3D),
    ("visible", Type::Bool),
    ("yaw", Type::Float),
    ("pitch", Type::Float),
    ("roll", Type::Float),
    ("intensity", Type::Float),
    ("parallax-correction", Type::Bool),
    ("debug-view", Type::Bool),
];

pub const REFLECTION_REFRESH_MODES: &[(&str, &str)] = &[
    (
        "first-frame",
        "Capture once, then refresh when capture-revision changes",
    ),
    ("on-change", "Refresh after a change to the captured scene"),
    ("every-frame", "Capture each time the viewport renders"),
];

pub const HEIGHTFIELD_EXTENSION: &str = "png";
pub const MESH_LOADER_INPUTS: &[(&str, Type)] = &[
    ("source", Type::String),
    ("active", Type::Bool),
    ("revision", Type::Int),
    ("auto-lod", Type::Bool),
    ("lightmap-uv", Type::Bool),
    ("instance-table", Type::InstanceTable3D),
];

pub const MESH_LOADER_OUTPUTS: &[(&str, Type)] = &[
    ("asset", Type::MeshAsset3D),
    ("scene-model", Type::SceneModel3D),
    ("bounds", Type::Bounds3D),
    ("world-bounds", Type::Bounds3D),
    ("status", Type::String),
    ("error", Type::String),
    ("request-revision", Type::Int),
];

pub const LOADER_OUTPUTS: &[(&str, Type)] = &[
    ("status", Type::String),
    ("scene-model", Type::SceneModel3D),
];

const REPEATER_3D_OUTPUTS: &[(&str, Type)] =
    &[("scene-model", Type::SceneModel3D), ("count", Type::Int)];

/// Parent of each declarative physics item.
pub fn spatial_physics_parents(kind: &str) -> &'static [&'static str] {
    match kind {
        "RigidBody3D" | "PhysicsJoint3D" | "CharacterController3D" | "Trigger3D" => {
            &["SceneView3D"]
        }
        "CollisionShape3D" => &["Node3D", "Model3D", "RigidBody3D", "Trigger3D"],
        _ => &[],
    }
}

pub const PHYSICS_TRANSITION_EVENTS: &[&str] = &[
    "trigger-entered",
    "trigger-exited",
    "contact-entered",
    "contact-exited",
    "body-contact",
    "entered-trigger-body",
    "exited-trigger-body",
    "shape-hit",
];

pub const AREA_2D_EVENTS: &[&str] = &["area-entered", "area-exited", "area-crossed"];
pub const AREA_2D_CROSSING_PARAMETERS: &[Type] = &[Type::String, Type::Int, Type::Float];

pub fn area_2d_crossing_parameters(
    kind: &str,
    event: &str,
    arity: usize,
) -> Option<&'static [Type]> {
    (kind == "Area2D" && event == "area-crossed" && arity == AREA_2D_CROSSING_PARAMETERS.len())
        .then_some(AREA_2D_CROSSING_PARAMETERS)
}
pub const AREA_2D_OCCUPANCY_FIELDS: &[(&str, Type)] = &[
    ("overlap-count", Type::Int),
    ("overlap-handles", Type::IntList),
    ("overlap-tags", Type::StringList),
];

pub fn area_2d_occupancy_property(kind: &str, name: &str) -> Option<Type> {
    if kind != "Area2D" {
        return None;
    }
    AREA_2D_OCCUPANCY_FIELDS
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}
pub const AREA_2D_SHAPES: &[(&str, &str)] = &[
    ("rectangle", "Rectangle filling the area bounds"),
    (
        "ellipse",
        "Ellipse filling the bounds, or a circle for square bounds",
    ),
    ("capsule", "Capsule along the longer side of the bounds"),
];

pub fn area_2d_event(kind: ItemKind, name: &str) -> bool {
    kind == ItemKind::Area2D && AREA_2D_EVENTS.contains(&name)
}

pub fn spatial_physics_event(kind: ItemKind, event: &str) -> bool {
    match event {
        "shape-hit" => kind == ItemKind::CharacterController3D,
        "trigger-entered" | "trigger-exited" => {
            matches!(kind, ItemKind::RigidBody3D | ItemKind::Trigger3D)
        }
        "contact-entered"
        | "contact-exited"
        | "body-contact"
        | "entered-trigger-body"
        | "exited-trigger-body" => matches!(
            kind,
            ItemKind::RigidBody3D | ItemKind::CharacterController3D
        ),
        _ => false,
    }
}

pub const SPATIAL_PROPERTY_NAMES: &[&str] = &[
    "lod-switch",
    "lod-camera",
    "lod-fade-distance",
    "lod-min-distance",
    "lod-max-size",
    "lod-of",
    "lod-bias",
    "camera-lod-bias",
    "frustum-culling",
    "material-variant",
    "imported-camera-overrides",
    "imported-light-overrides",
    "animation-layers",
    "animation-node-overrides",
    "skin-joints",
    "parent-node",
    "look-at",
    "look-at-up",
    "look-at-point",
    "path-points",
    "closed",
    "interpolation",
    "path",
    "progress",
    "orient-to-path",
    "path-up",
    "sweep-profile",
    "sweep-width",
    "sweep-up",
    "sweep-sides",
    "sweep-capped",
    "decal-target",
    "reflection-clip-bias",
    "normal-angle",
    "surface-offset",
    "camera-kind",
    "camera-fov-axis",
    "orthographic-width",
    "camera-left",
    "camera-right",
    "camera-bottom",
    "camera-top",
    "camera-clip-normal",
    "camera-projection",
    "camera-clip-space",
    "camera-reverse-depth",
    "time",
    "body-kind",
    "target-position",
    "target-orientation",
    "target-pivot",
    "is-kinematic",
    "gravity-enabled",
    "gravity-scale",
    "linear-damping",
    "angular-damping",
    "linear-axis-lock",
    "angular-axis-lock",
    "segment-height",
    "movement",
    "gravity",
    "mid-air-control",
    "inherit-platform-velocity",
    "wall-slide-speed",
    "wall-jump-speed",
    "wall-jump-lock-seconds",
    "air-jumps",
    "air-jump-speed",
    "step-height",
    "snap-distance",
    "max-slope",
    "push-mass",
    "report-hits",
    "mass",
    "mass-mode",
    "physics-material",
    "filter-group",
    "filter-ignore-groups",
    "simulation-enabled",
    "send-contact-reports",
    "receive-contact-reports",
    "send-trigger-reports",
    "receive-trigger-reports",
    "center-of-mass-position",
    "center-of-mass-orientation",
    "inertia-tensor",
    "inertia-matrix",
    "friction",
    "restitution",
    "shape",
    "size",
    "normal",
    "cap-color",
    "joint-kind",
    "first",
    "second",
    "first-anchor",
    "second-anchor",
    "first-rotation",
    "second-rotation",
    "min",
    "max",
    "position",
    "pivot",
    "orientation",
    "scale",
    "visible",
    "opacity",
    "layers",
    "mesh",
    "mesh-asset",
    "scene-model",
    "color",
    "pickable",
    "casts-shadow",
    "receives-shadow",
    "collidable",
    "trigger",
    "field-of-view",
    "near-clip",
    "far-clip",
    "orthographic-height",
    "units-per-pixel",
    "billboard-mode",
    "panel-origin",
    "controller-input",
    "material",
    "material-slots",
    "kind",
    "intensity",
    "range",
    "inner-angle",
    "outer-angle",
    "box-size",
    "box-offset",
    "clear-color",
    "capture-skybox",
    "capture-sections",
    "capture-size",
    "density",
    "capture-revision",
    "time-slicing",
    "refresh-mode",
    "parallax-correction",
    "texture",
    "source",
    "debug-view",
    "casts-reflections",
    "receives-reflections",
    "geometry",
    "instance-table",
    "instance-start-index",
    "random-instances",
    "instance-of",
    "instance-root",
    "instance-template",
    "instance-data",
    "instance-shadow-bounds-min",
    "instance-shadow-bounds-max",
    "instancing-lod-min",
    "instancing-lod-max",
    "instancing-lod-factor",
    "instance-count-override",
    "instance-depth-sorting",
    "instance-has-transparency",
    "animation",
    "animation-time",
    "animation-loop",
    "animation-to",
    "animation-to-time",
    "animation-to-loop",
    "animation-blend",
    "morph-weights",
];

/// Viewport properties that can be supplied by a reusable environment.
pub const SCENE_ENVIRONMENT_FIELDS: &[(&str, Type)] = &[
    ("scene-background", Type::Color),
    ("depth-test", Type::Bool),
    ("ambient-color", Type::Color),
    ("ambient-intensity", Type::Float),
    ("environment", Type::String),
    ("environment-intensity", Type::Float),
    ("environment-yaw", Type::Float),
    ("environment-pitch", Type::Float),
    ("environment-roll", Type::Float),
    ("environment-skybox", Type::Bool),
    ("skybox-source", Type::String),
    ("skybox-texture", Type::String),
    ("skybox-yaw", Type::Float),
    ("skybox-intensity", Type::Float),
    ("skybox-blur", Type::Float),
    ("fog-color", Type::Color),
    ("fog-near", Type::Float),
    ("fog-far", Type::Float),
    ("fog-density", Type::Float),
    ("shadows", Type::Bool),
    ("shadow-map-size", Type::Int),
    ("shadow-cascades", Type::Int),
    ("shadow-distance", Type::Float),
    ("scene-hdr", Type::Bool),
    ("scene-exposure", Type::Float),
    ("scene-tone-map", Type::SceneToneMap),
];

fn spatial_model_render_property(name: &str) -> bool {
    matches!(
        name,
        "lightmap" | "bake-role" | "depth-bias" | "motion-vector-enabled" | "motion-vector-scale"
    ) || name.starts_with("lightmap-")
        || name.starts_with("model-blend-")
}

pub fn spatial_property_names() -> impl Iterator<Item = &'static str> {
    SPATIAL_PROPERTY_NAMES.iter().copied().chain(
        SCENE_PARTICLE_FIELDS
            .iter()
            .chain(SCENE_PARTICLE_OPTIONAL_FIELDS)
            .chain(SCENE_PARTICLE_AFFECTOR_FIELDS)
            .chain(SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS)
            .chain(
                SCENE_OBJECT_OPTIONAL_FIELDS
                    .iter()
                    .filter(|(name, _)| spatial_model_render_property(name)),
            )
            .chain(
                SCENE_LIGHT_OPTIONAL_FIELDS
                    .iter()
                    .filter(|(name, _)| *name != "parent"),
            )
            .chain(
                SCENE_FOG_VOLUME_OPTIONAL_FIELDS
                    .iter()
                    .filter(|(name, _)| name.starts_with("fog-")),
            )
            .map(|(name, _)| *name),
    )
}

pub fn spatial_property(kind: ItemKind, name: &str) -> Option<Type> {
    if matches!(
        kind,
        ItemKind::RigidBody3D | ItemKind::Trigger3D | ItemKind::CharacterController3D
    ) {
        match name {
            "simulation-enabled" => return Some(Type::Bool),
            "filter-group" | "filter-ignore-groups" => return Some(Type::Int),
            "physics-material" if kind != ItemKind::Trigger3D => {
                return Some(Type::Record("PhysicsMaterial3D".into()));
            }
            "send-contact-reports"
            | "receive-contact-reports"
            | "send-trigger-reports"
            | "receive-trigger-reports"
                if kind != ItemKind::Trigger3D =>
            {
                return Some(Type::Bool);
            }
            _ => {}
        }
    }
    if kind.is_spatial_visual() {
        match name {
            "parent-node" | "look-at" => return Some(Type::String),
            "lod-min-distance" => return Some(Type::Float),
            "look-at-point" => return Some(Type::Point3D),
            "look-at-up" => return Some(Type::Vector3D),
            _ => {}
        }
    }
    let transform = || match name {
        "position" | "pivot" => Some(Type::Point3D),
        "orientation" => Some(Type::Quaternion3D),
        "scale" => Some(Type::Vector3D),
        "visible" => Some(Type::Bool),
        "layers" => Some(Type::Int),
        _ => None,
    };
    match kind {
        ItemKind::ParticleSystem3D => {
            return match name {
                "time" => Some(Type::Float),
                "enabled" => Some(Type::Bool),
                "seed" => Some(Type::Int),
                "particle-emitters" => Some(Type::RecordList("ParticleEmitter3D".into())),
                "particle-affectors" => Some(Type::RecordList("ParticleAffector3D".into())),
                _ => transform(),
            };
        }
        ItemKind::ParticleEmitter3D | ItemKind::ParticleAffector3D => {
            let (required, optional) = if kind == ItemKind::ParticleEmitter3D {
                (SCENE_PARTICLE_FIELDS, SCENE_PARTICLE_OPTIONAL_FIELDS)
            } else {
                (
                    SCENE_PARTICLE_AFFECTOR_FIELDS,
                    SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS,
                )
            };
            return transform().or_else(|| {
                required
                    .iter()
                    .chain(optional)
                    .find_map(|(property, ty)| (*property == name).then(|| ty.clone()))
            });
        }
        ItemKind::RigidBody3D => {
            return Some(match name {
                "body-kind" | "mass-mode" => Type::String,
                "position" | "target-position" | "center-of-mass-position" => Type::Point3D,
                "orientation" | "target-orientation" | "center-of-mass-orientation" => {
                    Type::Quaternion3D
                }
                "inertia-tensor" | "target-pivot" => Type::Vector3D,
                "inertia-matrix" => Type::Record("PhysicsInertiaMatrix".into()),
                "visible" | "gravity-enabled" | "is-kinematic" => Type::Bool,
                "mass" | "density" | "friction" | "restitution" | "gravity-scale"
                | "linear-damping" | "angular-damping" => Type::Float,
                "linear-axis-lock" | "angular-axis-lock" => Type::Int,
                _ => return None,
            });
        }
        ItemKind::Trigger3D => {
            return Some(match name {
                "position" => Type::Point3D,
                "orientation" => Type::Quaternion3D,
                "visible" => Type::Bool,
                _ => return None,
            });
        }
        ItemKind::CharacterController3D => {
            return Some(match name {
                "position" => Type::Point3D,
                "air-jumps" => Type::Int,
                "movement" | "gravity" => Type::Vector3D,
                "visible" | "mid-air-control" | "inherit-platform-velocity" | "report-hits" => {
                    Type::Bool
                }
                "radius"
                | "segment-height"
                | "step-height"
                | "snap-distance"
                | "max-slope"
                | "push-mass"
                | "wall-slide-speed"
                | "wall-jump-speed"
                | "air-jump-speed"
                | "wall-jump-lock-seconds" => Type::Float,
                _ => return None,
            });
        }
        ItemKind::CollisionShape3D => {
            return Some(match name {
                "shape" | "mesh" => Type::String,
                "position" => Type::Point3D,
                "orientation" => Type::Quaternion3D,
                "size" => Type::Vector3D,
                "visible" => Type::Bool,
                _ => return None,
            });
        }
        ItemKind::PhysicsJoint3D => {
            return Some(match name {
                "joint-kind" | "first" | "second" => Type::String,
                "first-anchor" | "second-anchor" => Type::Point3D,
                "first-rotation" | "second-rotation" => Type::Vector3D,
                "min" | "max" => Type::Float,
                "visible" => Type::Bool,
                _ => return None,
            });
        }
        kind if !kind.is_spatial() => return None,
        _ => {}
    }
    Some(match name {
        "position" | "pivot" => Type::Point3D,
        "orientation" => Type::Quaternion3D,
        "scale" => Type::Vector3D,
        "visible" => Type::Bool,
        "opacity" => Type::Float,
        "layers" => Type::Int,
        "lod-switch" | "collidable" | "trigger"
            if matches!(kind, ItemKind::Node3D | ItemKind::Model3D) =>
        {
            Type::Bool
        }
        "lod-camera" if matches!(kind, ItemKind::Node3D | ItemKind::Model3D) => Type::String,
        "lod-fade-distance" | "lod-bias"
            if matches!(kind, ItemKind::Node3D | ItemKind::Model3D) =>
        {
            Type::Float
        }
        "lod-of" if kind == ItemKind::Model3D => Type::String,
        "lod-max-size" if kind == ItemKind::Model3D => Type::Length,
        "camera-lod-bias" if matches!(kind, ItemKind::Camera3D | ItemKind::Model3D) => Type::Float,
        "frustum-culling" if kind == ItemKind::Camera3D => Type::Bool,
        name if kind == ItemKind::Model3D && spatial_model_render_property(name) => {
            return SCENE_OBJECT_OPTIONAL_FIELDS
                .iter()
                .find_map(|(field, ty)| (*field == name).then(|| ty.clone()));
        }
        "scene-model" if matches!(kind, ItemKind::Node3D | ItemKind::Model3D) => Type::SceneModel3D,
        "mesh" if kind == ItemKind::Model3D => Type::String,
        "mesh-asset" if kind == ItemKind::Model3D => Type::MeshAsset3D,
        "material-variant" if kind == ItemKind::Model3D => Type::String,
        "imported-camera-overrides" if kind == ItemKind::Model3D => {
            Type::RecordList("ImportedCameraOverride3D".into())
        }
        "imported-light-overrides" if kind == ItemKind::Model3D => {
            Type::RecordList("ImportedLightOverride3D".into())
        }
        "geometry" if kind == ItemKind::Model3D => Type::Record("SceneGeometry3D".into()),
        "animation-layers" if kind == ItemKind::Model3D => {
            Type::RecordList("SceneAnimationLayer3D".into())
        }
        "animation-node-overrides" if kind == ItemKind::Model3D => {
            Type::RecordList("SceneAnimationNodeOverride3D".into())
        }
        "skin-joints" if kind == ItemKind::Model3D => Type::RecordList("SceneSkinJoint3D".into()),
        "morph-weights" if kind == ItemKind::Model3D => Type::Record("SceneMorphWeights3D".into()),
        "instance-of" | "instance-root" if kind == ItemKind::Model3D => Type::String,
        "instance-template" if kind == ItemKind::Model3D => Type::Bool,
        "instance-data" if kind == ItemKind::Model3D => Type::Record("SceneInstanceData3D".into()),
        "instance-shadow-bounds-min" | "instance-shadow-bounds-max"
            if kind == ItemKind::Model3D =>
        {
            Type::Vector3D
        }
        "instancing-lod-min" | "instancing-lod-max" | "instancing-lod-factor"
            if kind == ItemKind::Model3D =>
        {
            Type::Float
        }
        "random-instances" if kind == ItemKind::Model3D => {
            Type::Record("SceneRandomInstanceSettings3D".into())
        }
        "instance-table" if kind == ItemKind::Model3D => Type::InstanceTable3D,
        "instance-start-index" | "instance-count-override" if kind == ItemKind::Model3D => {
            Type::Int
        }
        "instance-depth-sorting"
        | "instance-has-transparency"
        | "animation-loop"
        | "animation-to-loop"
            if kind == ItemKind::Model3D =>
        {
            Type::Bool
        }
        "animation" | "animation-to" if kind == ItemKind::Model3D => Type::String,
        "animation-time" | "animation-to-time" | "animation-blend" if kind == ItemKind::Model3D => {
            Type::Float
        }
        "material" | "material-slots" if kind == ItemKind::Model3D => {
            Type::Record("SceneMaterial3D".into())
        }
        "color" if matches!(kind, ItemKind::Model3D | ItemKind::Light3D) => Type::Color,
        "pickable" | "receives-shadow" | "casts-reflections" | "receives-reflections"
            if kind == ItemKind::Model3D =>
        {
            Type::Bool
        }
        "casts-shadow" if matches!(kind, ItemKind::Model3D | ItemKind::Light3D) => Type::Bool,
        "kind" if kind == ItemKind::Light3D => Type::String,
        "range" | "inner-angle" | "outer-angle" if kind == ItemKind::Light3D => Type::Float,
        "intensity" if matches!(kind, ItemKind::Light3D | ItemKind::ReflectionProbe3D) => {
            Type::Float
        }
        "box-size" | "box-offset" if kind == ItemKind::ReflectionProbe3D => Type::Vector3D,
        "capture-size" | "capture-revision" if kind == ItemKind::ReflectionProbe3D => Type::Int,
        "clear-color" if kind == ItemKind::ReflectionProbe3D => Type::Color,
        "capture-skybox" | "capture-sections" | "parallax-correction" | "debug-view"
            if kind == ItemKind::ReflectionProbe3D =>
        {
            Type::Bool
        }
        "source" | "texture" | "refresh-mode" | "time-slicing"
            if kind == ItemKind::ReflectionProbe3D =>
        {
            Type::String
        }
        name if kind == ItemKind::Camera3D && SCENE_CAMERA_LENS_FLOATS.contains(&name) => {
            Type::Float
        }
        "camera-kind" | "camera-fov-axis" | "camera-clip-space" if kind == ItemKind::Camera3D => {
            Type::String
        }
        "camera-clip-normal" if kind == ItemKind::Camera3D => Type::Vector3D,
        "camera-reverse-depth" if kind == ItemKind::Camera3D => Type::Bool,
        "camera-projection" if kind == ItemKind::Camera3D => {
            Type::Record("CameraProjection3D".into())
        }
        "path-points" if kind == ItemKind::Path3D => Type::RecordList("PathWaypoint3D".into()),
        "closed" | "debug-view" | "sweep-capped" | "pickable" | "casts-shadow"
        | "receives-shadow"
            if kind == ItemKind::Path3D =>
        {
            Type::Bool
        }
        "sweep-profile" if kind == ItemKind::Path3D => Type::String,
        "sweep-width" if kind == ItemKind::Path3D => Type::Float,
        "sweep-up" if kind == ItemKind::Path3D => Type::Vector3D,
        "sweep-sides" if kind == ItemKind::Path3D => Type::Int,
        "material" if kind == ItemKind::Path3D => Type::Record("SceneMaterial3D".into()),
        "color" if kind == ItemKind::Path3D => Type::Color,
        "interpolation" if kind == ItemKind::Path3D => Type::String,
        "reflection-clip-bias" if kind == ItemKind::PlanarReflection3D => Type::Float,
        "decal-target" if kind == ItemKind::Decal3D => Type::String,
        "size" if kind == ItemKind::Decal3D => Type::Vector3D,
        "normal-angle" | "surface-offset" if kind == ItemKind::Decal3D => Type::Float,
        "color" if kind == ItemKind::Decal3D => Type::Color,
        "material" if kind == ItemKind::Decal3D => Type::Record("SceneMaterial3D".into()),
        "path" if kind == ItemKind::PathFollower3D => Type::String,
        "progress" if kind == ItemKind::PathFollower3D => Type::Float,
        "orient-to-path" if kind == ItemKind::PathFollower3D => Type::Bool,
        "path-up" if kind == ItemKind::PathFollower3D => Type::Vector3D,
        "scope" if kind == ItemKind::SectionPlane3D => Type::String,
        "normal" if kind == ItemKind::SectionPlane3D => Type::Vector3D,
        "cap-color" if kind == ItemKind::SectionPlane3D => Type::Color,
        "size" if kind == ItemKind::FogVolume3D => Type::Vector3D,
        "density" if kind == ItemKind::FogVolume3D => Type::Float,
        "color" if kind == ItemKind::FogVolume3D => Type::Color,
        name if kind == ItemKind::FogVolume3D && name.starts_with("fog-") => {
            return SCENE_FOG_VOLUME_OPTIONAL_FIELDS
                .iter()
                .find_map(|(field, ty)| (*field == name).then(|| ty.clone()));
        }
        "units-per-pixel" if kind == ItemKind::Item2D => Type::Float,
        "billboard-mode" if kind == ItemKind::Item2D => Type::String,
        "panel-origin" if kind == ItemKind::Item2D => Type::Point2D,
        "controller-input" | "pickable" if kind == ItemKind::Item2D => Type::Bool,
        name if kind == ItemKind::Light3D && name != "parent" => {
            return SCENE_LIGHT_OPTIONAL_FIELDS
                .iter()
                .find_map(|(field, ty)| (*field == name).then(|| ty.clone()));
        }
        _ => return None,
    })
}

pub const SCENE_MOUNT_PROPERTIES: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("orientation", Type::Quaternion3D),
    ("scale", Type::Vector3D),
    ("pivot", Type::Point3D),
    ("opacity", Type::Float),
    ("visible", Type::Bool),
];

pub fn scene_mount_property(name: &str) -> Option<Type> {
    SCENE_MOUNT_PROPERTIES
        .iter()
        .find_map(|(field, ty)| (*field == name).then(|| ty.clone()))
}

const LOADER3D_OUTPUTS: &[(&str, Type)] = &[
    ("status", Type::String),
    ("scene-model", Type::SceneModel3D),
    ("progress", Type::Float),
];

pub fn loader_outputs(kind: &str) -> &'static [(&'static str, Type)] {
    match kind {
        "Loader" => LOADER_OUTPUTS,
        "Loader3D" => LOADER3D_OUTPUTS,
        "Repeater3D" => REPEATER_3D_OUTPUTS,
        _ => &[],
    }
}

pub fn loader_output_type(kind: &str, property: &str) -> Option<Type> {
    loader_outputs(kind)
        .iter()
        .find(|(name, _)| *name == property)
        .map(|(_, ty)| ty.clone())
}

pub fn mesh_loader_output_type(kind: &str, property: &str) -> Option<Type> {
    if kind != "MeshLoader3D" {
        return None;
    }
    MESH_LOADER_OUTPUTS
        .iter()
        .find(|(name, _)| *name == property)
        .map(|(_, ty)| ty.clone())
}

pub fn animation_value_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Int
            | Type::Float
            | Type::Length
            | Type::Color
            | Type::Brush
            | Type::Point3D
            | Type::Vector3D
            | Type::Quaternion3D
    )
}

pub const OBJ_EXTENSION: &str = "obj";
pub const MESH_SOURCE_EXTENSIONS: &[&str] = &["glb", "gltf", OBJ_EXTENSION, HEIGHTFIELD_EXTENSION];

pub const TEXTURE_URL_OPTIONS: &[(&str, &str)] = &[(
    "generate-mipmaps",
    "Build filtered mip levels for a cubemap with only a base level",
)];

pub const MESH_URL_OPTIONS: &[(&str, &str)] = &[
    ("auto-lod", "Generate mesh levels of detail"),
    (
        "lightmap-uv",
        "Generate independent nonoverlapping UV charts for lightmap baking",
    ),
];

pub const SCENE_BAKE_ROLES: &[(&str, &str)] = &[
    (
        "auto",
        "Contribute and receive an atlas region when eligible (default)",
    ),
    (
        "receiver",
        "Require an atlas region and contribute to baking",
    ),
    (
        "contributor",
        "Contribute shadows and bounced light without an atlas region",
    ),
    ("excluded", "Keep the model outside the offline bake"),
];

pub const LIGHTMAP_MODES: &[(&str, &str)] = &[
    (
        "indirect",
        "Replace ambient diffuse lighting and keep real-time direct lighting",
    ),
    (
        "diffuse",
        "Replace all diffuse lighting and keep view-dependent specular",
    ),
    (
        "mixed",
        "Combine a mixed bake with the lights still evaluated in real time",
    ),
];

pub const SCENE_RENDER_MODES: &[(&str, &str)] = &[
    (
        "offscreen",
        "Render into a texture and compose it in paint order.",
    ),
    (
        "inline",
        "Draw eligible viewports directly into the window in paint order.",
    ),
    (
        "underlay",
        "Draw a window's direct child viewport behind ordinary window content.",
    ),
    (
        "overlay",
        "Draw a window's direct child viewport above ordinary window content.",
    ),
];

pub const SCENE_OIT_METHODS: &[(&str, &str)] = &[
    ("sorted", "Sort transparent submeshes by camera depth."),
    (
        "weighted",
        "Approximate order-independent blending with weighted accumulation.",
    ),
    (
        "linked-list",
        "Sort visible fragments per pixel, with weighted fallback when the fragment budget is exceeded.",
    ),
];

pub const SCENE_BLOOM_BLEND_MODES: &[(&str, &str)] = &[
    ("additive", "Add bloom radiance before tone mapping"),
    (
        "screen",
        "Lift dark scene colors and preserve existing highlights",
    ),
    ("soft-light", "Brighten midtones with a soft-light curve"),
    (
        "replace",
        "Display only the bloom contribution and lens flare",
    ),
];

pub const SCENE_MATERIAL_DEBUG_MODES: &[(&str, &str)] = &[
    ("none", "Show regular material shading"),
    ("base-color", "Show resolved base color without lighting"),
    ("roughness", "Show sampled material roughness"),
    ("metalness", "Show sampled material metalness"),
    ("emission", "Show emitted material radiance"),
    (
        "ambient-occlusion",
        "Show combined material and screen-space visibility",
    ),
    ("normals", "Encode the resolved world-space normal as RGB"),
    ("tangents", "Encode the world-space material tangent as RGB"),
    (
        "binormals",
        "Encode the world-space material binormal as RGB",
    ),
    ("f0", "Show reflectance at perpendicular incidence"),
    ("diffuse", "Show only the diffuse lighting contribution"),
    ("specular", "Show only the specular lighting contribution"),
    ("shadow-occlusion", "Show direct shadow visibility"),
];

pub const SCENE_SHADOW_PRECISIONS: &[(&str, &str)] = &[
    ("depth32", "Use 32-bit floating-point shadow depth"),
    ("depth16", "Use 16-bit normalized shadow depth"),
];

pub const SCENE_RENDER_FORMATS: &[(&str, &str)] = &[
    (
        "rgba8",
        "8-bit sRGB viewport output for ordinary composition",
    ),
    (
        "rgba16f",
        "16-bit float linear viewport output for materials and effects",
    ),
    (
        "rgba32f",
        "32-bit float linear viewport output on GPUs with float32 filtering",
    ),
];

pub const SCENE_RENDER_OVERRIDES: &[(&str, &str)] = &[
    ("none", "Render the default 3D viewport passes."),
    (
        "disable-internal-passes",
        "Produce the viewport from explicit scene captures and WGSL effects.",
    ),
];

pub const TEMPORAL_AA_MODES: &[(&str, &str)] = &[
    ("blend", "Blend the current and previous raw frames"),
    (
        "motion-vectors",
        "Reproject visible surfaces with motion and depth",
    ),
];

pub const REFLECTION_TIME_SLICING: &[(&str, &str)] = &[
    (
        "none",
        "Capture and prefilter the whole cubemap in one frame",
    ),
    (
        "individual-faces",
        "Capture one face per frame, then prefilter one face per frame",
    ),
    (
        "all-faces-at-once",
        "Capture all faces, then progressively publish each complete roughness mip",
    ),
];

pub const SCENE_MESH_VERTEX_FIELDS: &[(&str, Type)] = &[
    ("position", Type::Point3D),
    ("normal", Type::Vector3D),
    ("tangent", Type::Vector3D),
    ("tangent-sign", Type::Float),
    ("u", Type::Float),
    ("v", Type::Float),
    ("u1", Type::Float),
    ("v1", Type::Float),
    ("color", Type::Color),
];

pub const SCENE_SKIN_WEIGHT_FIELDS: &[(&str, Type)] = &[
    ("vertex", Type::Int),
    ("joint", Type::Int),
    ("weight", Type::Float),
];

pub const SCENE_MORPH_DELTA_FIELDS: &[(&str, Type)] =
    &[("target", Type::String), ("vertex", Type::Int)];

pub const SCENE_MORPH_DELTA_CHANNELS: &[(&str, Type)] = &[
    ("position", Type::Vector3D),
    ("normal", Type::Vector3D),
    ("tangent", Type::Vector3D),
    ("binormal", Type::Vector3D),
    ("u", Type::Float),
    ("v", Type::Float),
    ("u1", Type::Float),
    ("v1", Type::Float),
    ("color-r", Type::Float),
    ("color-g", Type::Float),
    ("color-b", Type::Float),
    ("color-a", Type::Float),
];

pub const SCENE_MESH_TOPOLOGIES: &[(&str, &str)] = &[
    (
        "triangles",
        "Independent groups of three vertices (default)",
    ),
    (
        "triangle-strip",
        "Connected triangles with alternating winding",
    ),
    ("triangle-fan", "Triangles sharing the first vertex"),
    ("points", "Draw each vertex as one point"),
    ("lines", "Independent pairs of vertices"),
    ("line-strip", "Connect neighboring vertices"),
    (
        "line-loop",
        "Connect neighboring vertices and close the contour",
    ),
];

pub const SCENE_MESH_SUBSET_FIELDS: &[(&str, Type)] = &[
    ("offset", Type::Int),
    ("count", Type::Int),
    ("name", Type::String),
];

pub const SCENE_PARAMETRIC_FIELDS: &[(&str, Type)] = &[
    ("shape", Type::String),
    ("width", Type::Float),
    ("height", Type::Float),
    ("depth", Type::Float),
    ("radius", Type::Float),
    ("top-radius", Type::Float),
    ("tube-radius", Type::Float),
    ("segments", Type::Int),
    ("rings", Type::Int),
    ("capped", Type::Bool),
    ("axis-lines", Type::Bool),
    ("grid-xy", Type::Bool),
    ("grid-xz", Type::Bool),
    ("grid-yz", Type::Bool),
    ("text", Type::String),
    ("font", Type::Font),
    ("text-scale", Type::Float),
    ("path", Type::String),
    ("path-scale", Type::Float),
    ("even-odd", Type::Bool),
    ("asynchronous", Type::Bool),
];

pub const SCENE_PARAMETRIC_SHAPES: &[(&str, &str)] = &[
    ("plane", "Subdivided XY plane"),
    (
        "axis-grid",
        "Local coordinate axes and optional XY, XZ, and YZ grid planes",
    ),
    ("box", "Box with six material slots"),
    (
        "sphere",
        "UV sphere with configurable radius and tessellation",
    ),
    ("cylinder", "Cylinder or frustum with optional end caps"),
    ("cone", "Cone with configurable top radius"),
    ("capsule", "Y-aligned capsule with hemispherical ends"),
    (
        "torus",
        "Ring in the XY plane with customizable tube radius",
    ),
    ("text", "Extruded text shaped with the selected font"),
    ("path", "Extruded SVG path with optional holes"),
];

pub const SCENE_PRIMITIVE_MESHES: &[(&str, &str)] = &[
    ("primitive:box", "Unit box centered at its origin"),
    ("primitive:sphere", "Unit-radius sphere"),
    (
        "primitive:rectangle",
        "Two-sided unit rectangle in the XY plane",
    ),
    ("primitive:cylinder", "Capped cylinder centered along Y"),
    ("primitive:cone", "Capped cone from Y = 0 to Y = 1"),
];

pub fn scene_primitive_slots(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "primitive:box" | "primitive:sphere" => Some(&[""]),
        "primitive:rectangle" => Some(&["surface"]),
        "primitive:cylinder" => Some(&["side", "top", "bottom"]),
        "primitive:cone" => Some(&["side", "base"]),
        _ => None,
    }
}

pub const ITEM_2D_BILLBOARD_MODES: &[(&str, &str)] = &[
    ("none", "Use the authored 3D orientation"),
    (
        "screen-aligned",
        "Face the drawing or picking camera and follow its roll",
    ),
    (
        "screen-pixels",
        "Face the camera with a fixed size in logical viewport pixels",
    ),
    (
        "screen-pixels-clamped",
        "Keep a fixed-size panel inside the active view while its anchor is visible",
    ),
    (
        "upright",
        "Face the camera around world Y and remain vertical",
    ),
];

pub const SCENE_CAMERA_LENS_BOUNDS: [&str; 4] =
    ["camera-left", "camera-right", "camera-bottom", "camera-top"];

pub const SCENE_CAMERA_LENS_FLOATS: &[&str] = &[
    "field-of-view",
    "near-clip",
    "far-clip",
    "orthographic-height",
    "orthographic-width",
    SCENE_CAMERA_LENS_BOUNDS[0],
    SCENE_CAMERA_LENS_BOUNDS[1],
    SCENE_CAMERA_LENS_BOUNDS[2],
    SCENE_CAMERA_LENS_BOUNDS[3],
];

pub const SCENE_CAMERA_KINDS: &[(&str, &str)] = &[
    ("custom", "Use the camera-projection matrix"),
    (
        "perspective",
        "Perspective camera with an angular field of view",
    ),
    (
        "orthographic",
        "Orthographic camera with a fixed world-space height",
    ),
    (
        "frustum",
        "Perspective camera with explicit near-plane bounds",
    ),
];

pub const SCENE_CAMERA_CLIP_SPACES: &[(&str, &str)] = &[
    ("webgpu", "Clip depth from zero to one"),
    ("opengl", "Clip depth from minus one to one"),
];

pub const SCENE_CAMERA_FOV_AXES: &[(&str, &str)] = &[
    (
        "vertical",
        "Hold the vertical field of view fixed as the viewport resizes",
    ),
    (
        "horizontal",
        "Hold the horizontal field of view fixed as the viewport resizes",
    ),
];

pub const SCENE_LIGHT_KINDS: &[(&str, &str)] = &[
    ("directional", "Illuminate uniformly with a parallel light"),
    (
        "point",
        "Illuminate from a position with distance attenuation",
    ),
    (
        "spot",
        "Illuminate through a cone with distance attenuation",
    ),
];

pub const SCENE_LIGHT_FALLOFF_FIELDS: [&str; 3] =
    ["constant-fade", "linear-fade", "quadratic-fade"];

pub const SCENE_LIGHT_OPTIONAL_FIELDS: &[(&str, Type)] = &[
    ("constant-fade", Type::Float),
    ("linear-fade", Type::Float),
    ("quadratic-fade", Type::Float),
    ("ambient-color", Type::Color),
    ("layers", Type::Int),
    ("casts-shadow", Type::Bool),
    ("shadow-filter", Type::String),
    ("shadow-sampling", Type::String),
    ("shadow-strength", Type::Float),
    ("shadow-radius", Type::Float),
    ("shadow-world-radius", Type::Float),
    ("shadow-bias", Type::Float),
    ("shadow-map-far", Type::Float),
    ("shadow-map-size", Type::Int),
    ("shadow-map-precision", Type::String),
    ("shadow-cascades", Type::Int),
    ("shadow-split-1", Type::Float),
    ("shadow-split-2", Type::Float),
    ("shadow-split-3", Type::Float),
    ("shadow-split-balance", Type::Float),
    ("shadow-cascade-blend", Type::Float),
    ("shadow-lock-texels", Type::Bool),
    ("bake-mode", Type::String),
    ("scope", Type::String),
    ("parent", Type::String),
    ("visible", Type::Bool),
];

pub const SCENE_LIGHT_BAKE_MODES: &[(&str, &str)] = &[
    (
        "disabled",
        "Keep the light entirely real-time in a mixed bake (default)",
    ),
    (
        "indirect",
        "Bake bounced light and keep the direct light real-time",
    ),
    ("all", "Bake direct diffuse light and bounces"),
];

pub const SCENE_SHADOW_FILTERS: &[(&str, &str)] = &[
    ("hard", "Compare one shadow texel"),
    (
        "bilinear",
        "Blend the four neighboring depth comparisons (default)",
    ),
    ("pcf4", "Soften the shadow with four filtered taps"),
    ("pcf8", "Soften the shadow with eight filtered taps"),
    ("pcf16", "Soften the shadow with sixteen filtered taps"),
    ("pcf32", "Soften the shadow with thirty-two disk samples"),
    ("pcf64", "Soften the shadow with sixty-four disk samples"),
];

pub const SCENE_SHADOW_SAMPLING: &[(&str, &str)] = &[
    (
        "fixed",
        "Use the same PCF kernel orientation at every texel (default)",
    ),
    (
        "blue-noise",
        "Rotate the PCF kernel with stable blue noise in light space",
    ),
];

pub const SCENE_LIGHT_FIELDS: &[(&str, Type)] = &[
    ("kind", Type::String),
    ("x", Type::Float),
    ("y", Type::Float),
    ("z", Type::Float),
    ("yaw", Type::Float),
    ("elevation", Type::Float),
    ("intensity", Type::Float),
    ("color", Type::Color),
    ("range", Type::Float),
    ("inner-angle", Type::Float),
    ("outer-angle", Type::Float),
];

const fn geometry(
    kind: GeometryFunction,
    parameters: &'static [Parameter],
    documentation: &'static str,
) -> Function {
    let (namespace, member, result) = match kind {
        GeometryFunction::Prepare3D => ("Scene3D", "prepare", "scenemodel3d"),
        GeometryFunction::Combine3D => ("Scene3D", "combine", "scenemodel3d"),
        GeometryFunction::NodeReference3D => ("Scene3D", "node-reference", "string"),
        GeometryFunction::ResolveNode3D => ("Scene3D", "resolve-node", "int"),
        GeometryFunction::ResolveSurfaceAnchor3D => {
            ("Scene3D", "resolve-surface-anchor", "surfaceanchor3d")
        }
        GeometryFunction::Fragment3D => ("Scene3D", "fragment", "scenemodel3d"),
        GeometryFunction::Mount3D => ("Scene3D", "mount", "scenemodel3d"),
        GeometryFunction::Attach3D => ("Scene3D", "attach", "scenemodel3d"),
        GeometryFunction::Repeat3D => ("Scene3D", "repeat", "scenemodel3d"),
        GeometryFunction::RepeatRows3D => ("Scene3D", "repeat-rows", "scenemodel3d"),
        GeometryFunction::Bounds3D => ("Scene3D", "bounds", "bounds3d"),
        GeometryFunction::PlaneHit3D => ("Scene3D", "plane-hit", "hit3d"),
        GeometryFunction::SubtreeBounds3D => ("Scene3D", "subtree-bounds", "bounds3d"),
        GeometryFunction::GeometryStatus3D => ("Scene3D", "geometry-status", "string"),
        GeometryFunction::GeometryError3D => ("Scene3D", "geometry-error", "string"),
        GeometryFunction::MeshNode3D => ("Scene3D", "mesh-node", "meshnode3d"),
        GeometryFunction::SceneNode3D => ("Scene3D", "scene-node", "meshnode3d"),
        GeometryFunction::MeshNodeIndices3D => ("Scene3D", "mesh-node-indices", "[int]"),
        GeometryFunction::GridIndices3D => ("Scene3D", "grid-indices", "[int]"),
        GeometryFunction::MeshMaterial3D => ("Scene3D", "mesh-material", "meshmaterial3d"),
        GeometryFunction::MaterialMapNames3D => ("Scene3D", "material-maps", "[string]"),
        GeometryFunction::MaterialMap3D => ("Scene3D", "material-map", "texturedata2d"),
        GeometryFunction::MaterialWithMap3D => ("Scene3D", "with-material-map", "meshmaterial3d"),
        GeometryFunction::MaterialWithoutMap3D => {
            ("Scene3D", "without-material-map", "meshmaterial3d")
        }
        GeometryFunction::CreateMaterial3D => ("Scene3D", "material", "meshmaterial3d"),
        GeometryFunction::MaterialWithProperties3D => {
            ("Scene3D", "with-material", "meshmaterial3d")
        }
        GeometryFunction::MeshMaterialSlots3D => ("Scene3D", "mesh-material-slots", "[string]"),
        GeometryFunction::MeshTextureSelectors3D => ("Scene3D", "mesh-textures", "[string]"),
        GeometryFunction::MeshTexture3D => ("Scene3D", "mesh-texture", "texturedata2d"),
        GeometryFunction::MeshMaterialVariants3D => {
            ("Scene3D", "mesh-material-variants", "[string]")
        }
        GeometryFunction::MeshAnimationClips3D => ("Scene3D", "mesh-animation-clips", "[string]"),
        GeometryFunction::MeshAnimationDuration3D => {
            ("Scene3D", "mesh-animation-duration", "float")
        }
        GeometryFunction::MeshAnimationNode3D => ("Scene3D", "mesh-animation-node", "meshnode3d"),
        GeometryFunction::VolumeRgba8 => ("TextureData3D", "rgba8", "texturedata3d"),
        GeometryFunction::TextureRgba8 => ("TextureData2D", "rgba8", "texturedata2d"),
        GeometryFunction::TileCell => ("Tiles2D", "cell", "int"),
        GeometryFunction::TileCellIndex => ("Tiles2D", "cell-index", "int"),
        GeometryFunction::TileVisibilityPath => ("Tiles2D", "visibility-path", "string"),
        GeometryFunction::TileVisibleCells => ("Tiles2D", "visible-cells", "[int]"),
        GeometryFunction::TileLineOfSight => ("Tiles2D", "line-of-sight", "bool"),
        GeometryFunction::TileFogTexture => ("Tiles2D", "fog-texture", "texturedata2d"),
        GeometryFunction::TileFindPath => ("Tiles2D", "find-path", "[int]"),
        GeometryFunction::TileFindLinkedPath => ("Tiles2D", "find-linked-path", "[int]"),
        GeometryFunction::TileCheckStageRoute => ("Tiles2D", "check-stage-route", "int"),
        GeometryFunction::TileFindStageRoute => ("Tiles2D", "find-stage-route", "[int]"),
        GeometryFunction::TileFlowField => ("Tiles2D", "flow-field", "[int]"),
        GeometryFunction::TilePlanTraffic => ("Tiles2D", "plan-traffic", "[int]"),
        GeometryFunction::TileReachCosts => ("Tiles2D", "reach-costs", "[int]"),
        GeometryFunction::FindNavigationPath3D => ("Navigation3D", "find-path", "[int]"),
        GeometryFunction::PlanNavigationTraffic3D => ("Navigation3D", "plan-traffic", "[int]"),
        GeometryFunction::NearestReachableWaypoint3D => {
            ("Navigation3D", "nearest-reachable", "int")
        }
        GeometryFunction::TileMoveBox => ("Tiles2D", "move-box", "point2d"),
        GeometryFunction::TileContactCell => ("Tiles2D", "contact-cell", "int"),
        GeometryFunction::TileBoxClear => ("Tiles2D", "box-clear", "bool"),
        GeometryFunction::TexturePixel => ("TextureData2D", "pixel", "color"),
        GeometryFunction::TextureRgbaBytes => ("TextureData2D", "rgba-bytes", "[int]"),
        GeometryFunction::PrepareInstanceTable3D => {
            ("Scene3D", "instance-table", "instancetable3d")
        }
        GeometryFunction::RandomInstanceTable3D => {
            ("Scene3D", "random-instance-table", "instancetable3d")
        }
        GeometryFunction::SliceInstanceTable3D => {
            ("Scene3D", "slice-instance-table", "instancetable3d")
        }
        GeometryFunction::TableInstance3D => ("Scene3D", "table-instance", "instance3d"),
        GeometryFunction::Point => ("Point2D", "new", "point2d"),
        GeometryFunction::Point3D => ("Point3D", "new", "point3d"),
        GeometryFunction::Vector3D => ("Vector3D", "new", "vector3d"),
        GeometryFunction::VectorDot3D => ("Vector3D", "dot", "float"),
        GeometryFunction::VectorCross3D => ("Vector3D", "cross", "vector3d"),
        GeometryFunction::VectorAngle3D => ("Vector3D", "angle-between", "float"),
        GeometryFunction::VectorNormalized3D => ("Vector3D", "normalized", "vector3d"),
        GeometryFunction::QuaternionIdentity => ("Quaternion3D", "identity", "quaternion3d"),
        GeometryFunction::QuaternionNew => ("Quaternion3D", "new", "quaternion3d"),
        GeometryFunction::QuaternionAxisAngle => {
            ("Quaternion3D", "from-axis-angle", "quaternion3d")
        }
        GeometryFunction::QuaternionEuler => ("Quaternion3D", "from-euler", "quaternion3d"),
        GeometryFunction::QuaternionLookRotation => {
            ("Quaternion3D", "look-rotation", "quaternion3d")
        }
        GeometryFunction::QuaternionLookAt => ("Quaternion3D", "look-at", "quaternion3d"),
        GeometryFunction::QuaternionCompose => ("Quaternion3D", "compose", "quaternion3d"),
        GeometryFunction::QuaternionInverse => ("Quaternion3D", "inverse", "quaternion3d"),
        GeometryFunction::QuaternionSlerp => ("Quaternion3D", "slerp", "quaternion3d"),
        GeometryFunction::QuaternionRotate => ("Quaternion3D", "rotate", "vector3d"),
        GeometryFunction::QuaternionTrack => ("Quaternion3D", "track", "rotationtrack3d"),
        GeometryFunction::QuaternionSample => ("Quaternion3D", "sample", "quaternion3d"),
        GeometryFunction::Hit3D => ("Scene3D", "hit", "hit3d"),
        GeometryFunction::HitCamera3D => ("Scene3D", "hit-camera", "hit3d"),
        GeometryFunction::RayHit3D => ("Scene3D", "ray-hit", "hit3d"),
        GeometryFunction::HitAll3D => ("Scene3D", "hit-all", "[hit3d]"),
        GeometryFunction::HitAllCamera3D => ("Scene3D", "hit-all-camera", "[hit3d]"),
        GeometryFunction::RayHitAll3D => ("Scene3D", "ray-hit-all", "[hit3d]"),
        GeometryFunction::HitRow3D => ("Scene3D", "hit-row", "hit3d"),
        GeometryFunction::HitRowCamera3D => ("Scene3D", "hit-row-camera", "hit3d"),
        GeometryFunction::RayHitRow3D => ("Scene3D", "ray-hit-row", "hit3d"),
        GeometryFunction::HitInstance3D => ("Scene3D", "hit-instance", "hit3d"),
        GeometryFunction::HitInstanceCamera3D => ("Scene3D", "hit-instance-camera", "hit3d"),
        GeometryFunction::RayHitInstance3D => ("Scene3D", "ray-hit-instance", "hit3d"),
        GeometryFunction::HitSubset3D => ("Scene3D", "hit-subset", "[hit3d]"),
        GeometryFunction::HitSubsetCamera3D => ("Scene3D", "hit-subset-camera", "[hit3d]"),
        GeometryFunction::RayHitSubset3D => ("Scene3D", "ray-hit-subset", "[hit3d]"),
        GeometryFunction::ClosestPoint3D => ("Scene3D", "closest-point", "hit3d"),
        GeometryFunction::ClosestPointOn3D => ("Scene3D", "closest-point-on", "hit3d"),
        GeometryFunction::SphereCast3D => ("Scene3D", "sphere-cast", "hit3d"),
        GeometryFunction::CapsuleCast3D => ("Scene3D", "capsule-cast", "hit3d"),
        GeometryFunction::CapsuleSupports3D => ("Scene3D", "capsule-supports", "[hit3d]"),
        GeometryFunction::SphereOverlap3D => ("Scene3D", "sphere-overlap", "[hit3d]"),
        GeometryFunction::CapsuleOverlap3D => ("Scene3D", "capsule-overlap", "[hit3d]"),
        GeometryFunction::CapsuleTriggerOverlap3D => {
            ("Scene3D", "capsule-trigger-overlap", "[hit3d]")
        }
        GeometryFunction::CapsuleTriggerCrossings3D => {
            ("Scene3D", "capsule-trigger-crossings", "[hit3d]")
        }
        GeometryFunction::CapsuleWalkResult3D => ("Scene3D", "capsule-walk-result", "walkresult3d"),
        GeometryFunction::CapsuleWalkWithContacts3D => {
            ("Scene3D", "capsule-walk-with-contacts", "walkresult3d")
        }
        GeometryFunction::SphereSlide3D => ("Scene3D", "sphere-slide", "point3d"),
        GeometryFunction::CapsuleSlide3D => ("Scene3D", "capsule-slide", "point3d"),
        GeometryFunction::SphereWalk3D => ("Scene3D", "sphere-walk", "point3d"),
        GeometryFunction::CapsuleWalk3D => ("Scene3D", "capsule-walk", "point3d"),
        GeometryFunction::Vector => ("Vector2D", "new", "vector2d"),
        GeometryFunction::MapPoint => ("Transform2D", kind.name(), "point2d"),
        GeometryFunction::Inverse2D => ("Transform2D", "inverse-or-identity", "transform2d"),
        GeometryFunction::IsInvertible2D => ("Transform2D", "is-invertible", "bool"),
        GeometryFunction::IsNonsingular2D => ("Transform2D", "is-nonsingular", "bool"),
        GeometryFunction::UnmapDirection2D => ("Transform2D", "unmap-direction", "vector2d"),
        GeometryFunction::PathContains => ("PathGeometry", "contains", "bool"),
        GeometryFunction::PathTransform => ("PathGeometry", "transform", "string"),
        GeometryFunction::CanvasGradientEmpty => ("CanvasGradient", "empty", "brush"),
        GeometryFunction::CanvasGradientStop => ("CanvasGradient", "with-stop", "brush"),
        GeometryFunction::Matrix2D => ("Transform2D", "matrix", "transform2d"),
        GeometryFunction::CanvasPutImageRegion => {
            ("CanvasPixels", "put-image-region", "texturedata2d")
        }
        GeometryFunction::CanvasReadPixels => ("CanvasPixels", "read", "texturedata2d"),
        GeometryFunction::CanvasReadViewportPixels => {
            ("CanvasPixels", "read-viewport", "texturedata2d")
        }
        GeometryFunction::CanvasDataUrl => ("CanvasPixels", "data-url", "string"),
        GeometryFunction::CanvasSave => ("CanvasPixels", "save", "bool"),
        GeometryFunction::CanvasImageData => ("CanvasPixels", "from-image", "texturedata2d"),
        GeometryFunction::CanvasImageUrl => ("CanvasPixels", "image-url", "string"),
        GeometryFunction::CanvasFrameHandle => ("CanvasFrames", "next-handle", "int"),
        GeometryFunction::CanvasFrameTimestamp => ("CanvasFrames", "timestamp-millis", "int"),
        GeometryFunction::CanvasFrameCutoff => ("CanvasFrames", "delivery-cutoff", "int"),
        GeometryFunction::CanvasPinSource => ("CanvasFrames", "pin-source", "bool"),
        GeometryFunction::CanvasSourceItemSize => ("CanvasFrames", "source-item-size", "point2d"),
        GeometryFunction::TextureTransparent => ("TextureData2D", "transparent", "texturedata2d"),
        GeometryFunction::CanvasTextWidth => ("CanvasText", "width", "length"),
        GeometryFunction::CanvasTextOutline => ("CanvasText", "outline", "string"),
        GeometryFunction::PathArc => ("PathGeometry", "arc", "string"),
        GeometryFunction::PathTangentArc => ("PathGeometry", "tangent-arc", "string"),
        GeometryFunction::PathLastPoint => ("PathGeometry", "last-point", "point2d"),
        GeometryFunction::MapVector => ("Transform2D", kind.name(), "vector2d"),
        GeometryFunction::Pick3D => ("Scene3D", "pick", "string"),
        GeometryFunction::PickCamera3D => ("Scene3D", "pick-camera", "string"),
        GeometryFunction::PickInRect3D => ("Scene3D", "pick-in-rect", "[int]"),
        GeometryFunction::PickInRectCamera3D => ("Scene3D", "pick-in-rect-camera", "[int]"),
        GeometryFunction::Project3D => ("Scene3D", "project", "projectedpoint3d"),
        GeometryFunction::ProjectCamera3D => ("Scene3D", "project-camera", "projectedpoint3d"),
        GeometryFunction::Unproject3D => ("Scene3D", "unproject", "point3d"),
        GeometryFunction::UnprojectCamera3D => ("Scene3D", "unproject-camera", "point3d"),
        GeometryFunction::MapPosition3D => ("Scene3D", "map-position", "point3d"),
        GeometryFunction::MapDirection3D => ("Scene3D", "map-direction", "vector3d"),
        GeometryFunction::MapVector3D => ("Scene3D", "map-vector", "vector3d"),
        GeometryFunction::NodePosition3D => ("Scene3D", "node-position", "point3d"),
        GeometryFunction::NodeOrientation3D => ("Scene3D", "node-orientation", "quaternion3d"),
        GeometryFunction::NodeScale3D => ("Scene3D", "node-scale", "vector3d"),
        GeometryFunction::NodeTransform3D => ("Scene3D", "node-transform", "transform3d"),
        GeometryFunction::IdentityTransform3D => ("Transform3D", "identity", "transform3d"),
        GeometryFunction::BasisTransform3D => ("Transform3D", "from-basis", "transform3d"),
        GeometryFunction::TrsTransform3D => ("Transform3D", "from-trs", "transform3d"),
        GeometryFunction::ComposeTransform3D => ("Transform3D", "then", "transform3d"),
        GeometryFunction::InverseTransform3D => ("Transform3D", "inverse", "transform3d"),
        GeometryFunction::InvertibleTransform3D => ("Transform3D", "is-invertible", "bool"),
        GeometryFunction::DeterminantTransform3D => ("Transform3D", "determinant", "float"),
        GeometryFunction::MapPointTransform3D => ("Transform3D", "map-point", "point3d"),
        GeometryFunction::MapVectorTransform3D => ("Transform3D", "map-vector", "vector3d"),
        GeometryFunction::MapNormalTransform3D => ("Transform3D", "map-normal", "vector3d"),
        GeometryFunction::PathLength3D => ("Scene3D", "path-length", "float"),
        GeometryFunction::PathPosition3D => ("Scene3D", "path-position", "point3d"),
        GeometryFunction::PathTangent3D => ("Scene3D", "path-tangent", "vector3d"),
        GeometryFunction::SceneInstance3D => ("Scene3D", "instance", "instance3d"),
        GeometryFunction::SceneInstanceCamera3D => ("Scene3D", "instance-camera", "instance3d"),
        GeometryFunction::SceneInstanceOrbit3D => ("Scene3D", "instance-orbit", "instance3d"),
        _ => ("Transform2D", kind.name(), "transform2d"),
    };
    Function {
        namespace,
        member,
        kind: FunctionKind::Geometry(kind),
        parameters,
        result: Some(result),
        documentation,
    }
}

const PHYSICS_WORLD: Parameter =
    Parameter::with_type("world: physicsworld3d", &Type::PhysicsWorld3D);
const PHYSICS_DIRECTION: Parameter = Parameter::with_type("direction: vector3d", &Type::Vector3D);
const PHYSICS_REACH: Parameter = Parameter::with_type("max-distance: float", &Type::Float);
const PHYSICS_QUERY_MASK: Parameter = Parameter::optional("group-mask?: int", &Type::Int);
const PHYSICS_QUERY_IGNORE: Parameter = Parameter::optional("ignore-body?: int", &Type::Int);
const PHYSICS_QUERY_SENSORS: Parameter = Parameter::optional("include-sensors?: bool", &Type::Bool);
const PHYSICS_RAY: &[Parameter] = &[
    PHYSICS_WORLD,
    Parameter::with_type("origin: point3d", &Type::Point3D),
    PHYSICS_DIRECTION,
    PHYSICS_REACH,
    PHYSICS_QUERY_MASK,
    PHYSICS_QUERY_IGNORE,
    PHYSICS_QUERY_SENSORS,
];
const PHYSICS_SHAPE_SWEEP: &[Parameter] = &[
    PHYSICS_WORLD,
    PHYSICS_CENTER,
    PHYSICS_ROTATION,
    PHYSICS_SHAPES,
    PHYSICS_DIRECTION,
    PHYSICS_REACH,
    PHYSICS_QUERY_MASK,
    PHYSICS_QUERY_IGNORE,
    PHYSICS_QUERY_SENSORS,
];
const PHYSICS_SHAPE_OVERLAP: &[Parameter] = &[
    PHYSICS_WORLD,
    PHYSICS_CENTER,
    PHYSICS_ROTATION,
    PHYSICS_SHAPES,
    PHYSICS_QUERY_MASK,
    PHYSICS_QUERY_IGNORE,
    PHYSICS_QUERY_SENSORS,
];
const PHYSICS_MAX_STEPS: Parameter = Parameter::with_type("max-steps: int", &Type::Int);
const PHYSICS_BODY: Parameter = Parameter::with_type("body: int", &Type::Int);
const PHYSICS_GROUP: Parameter = Parameter::optional("group?: string", &Type::String);
const PHYSICS_TRIGGER: Parameter = Parameter::with_type("trigger: int", &Type::Int);
const PHYSICS_JOINT: Parameter = Parameter::with_type("joint: int", &Type::Int);
const PHYSICS_FIRST: Parameter = Parameter::with_type("first: int", &Type::Int);
const PHYSICS_SECOND: Parameter = Parameter::with_type("second: int", &Type::Int);
const JOINT_ANCHOR: Parameter = Parameter::with_type("anchor: point3d", &Type::Point3D);
const JOINT_MIN: Parameter = Parameter::with_type("min: float", &Type::Float);
const JOINT_MAX: Parameter = Parameter::with_type("max: float", &Type::Float);
const JOINT_ANCHORED: &[Parameter] = &[PHYSICS_WORLD, PHYSICS_FIRST, PHYSICS_SECOND, JOINT_ANCHOR];
const JOINT_AXIAL: &[Parameter] = &[
    PHYSICS_WORLD,
    PHYSICS_FIRST,
    PHYSICS_SECOND,
    JOINT_ANCHOR,
    Parameter::with_type("axis: vector3d", &Type::Vector3D),
    JOINT_MIN,
    JOINT_MAX,
];
const PHYSICS_CENTER: Parameter = Parameter::with_type("center: point3d", &Type::Point3D);
const PHYSICS_MASS: Parameter = Parameter::with_type("mass: float", &Type::Float);
const PHYSICS_DENSITY: Parameter = Parameter::with_type("density: float", &Type::Float);
const PHYSICS_LOCAL_CENTER: Parameter =
    Parameter::with_type("local-center: point3d", &Type::Point3D);
const PHYSICS_SIZE: Parameter = Parameter::with_type("size: vector3d", &Type::Vector3D);
const PHYSICS_ROTATION: Parameter = Parameter::with_type("rotation: vector3d", &Type::Vector3D);
const PHYSICS_SHAPES: Parameter = Parameter::new("shapes: [record]");
const PHYSICS_FORCE: Parameter = Parameter::with_type("force: vector3d", &Type::Vector3D);
const PHYSICS_TORQUE: Parameter = Parameter::with_type("torque: vector3d", &Type::Vector3D);
const PHYSICS_IMPULSE: Parameter = Parameter::with_type("impulse: vector3d", &Type::Vector3D);
const PHYSICS_POINT: Parameter = Parameter::with_type("point: point3d", &Type::Point3D);
const PHYSICS_VELOCITY: Parameter = Parameter::with_type("velocity: vector3d", &Type::Vector3D);
const PHYSICS_FRICTION: Parameter = Parameter::with_type("friction: float", &Type::Float);
const PHYSICS_RESTITUTION: Parameter = Parameter::with_type("restitution: float", &Type::Float);

const fn physics(
    kind: PhysicsFunction,
    parameters: &'static [Parameter],
    documentation: &'static str,
) -> Function {
    let result = match kind {
        PhysicsFunction::New => "physicsworld3d",
        PhysicsFunction::AddBox
        | PhysicsFunction::AddSphere
        | PhysicsFunction::AddKinematicBox
        | PhysicsFunction::AddBoxTrigger
        | PhysicsFunction::AddBody
        | PhysicsFunction::AddKinematicBody
        | PhysicsFunction::AddTrigger
        | PhysicsFunction::BodyById
        | PhysicsFunction::JointById
        | PhysicsFunction::AddFixedJoint
        | PhysicsFunction::AddSphericalJoint
        | PhysicsFunction::AddRevoluteJoint
        | PhysicsFunction::AddPrismaticJoint
        | PhysicsFunction::AddDistanceJoint
        | PhysicsFunction::AddCharacter
        | PhysicsFunction::CharacterCollisions
        | PhysicsFunction::CharacterSupport
        | PhysicsFunction::CharacterJumpCount
        | PhysicsFunction::CharacterAirJumpsLeft
        | PhysicsFunction::CharacterAirJumpCount
        | PhysicsFunction::TriggerCount
        | PhysicsFunction::StepCount
        | PhysicsFunction::StepBatchId
        | PhysicsFunction::Advance
        | PhysicsFunction::AdvanceRealtime
        | PhysicsFunction::CcdSubsteps => "int",
        PhysicsFunction::JointPosition
        | PhysicsFunction::JointLinearImpulse
        | PhysicsFunction::JointAngularImpulse
        | PhysicsFunction::StaticFriction
        | PhysicsFunction::DynamicFriction
        | PhysicsFunction::Restitution
        | PhysicsFunction::Mass
        | PhysicsFunction::DefaultDensity
        | PhysicsFunction::TimeScale
        | PhysicsFunction::SimulationTime
        | PhysicsFunction::Timestep
        | PhysicsFunction::DroppedTime
        | PhysicsFunction::InterpolationAlpha
        | PhysicsFunction::SightExposure
        | PhysicsFunction::ApplyBuoyancy
        | PhysicsFunction::SoftCcd
        | PhysicsFunction::LengthUnit => "float",
        PhysicsFunction::Contacts | PhysicsFunction::CharacterHits => "[physicscontact3d]",
        PhysicsFunction::RayCast | PhysicsFunction::ShapeCast => "physicshit3d",
        PhysicsFunction::RayCastAll | PhysicsFunction::ShapeCastAll => "[physicshit3d]",
        PhysicsFunction::TriggerBodies
        | PhysicsFunction::TriggerEntered
        | PhysicsFunction::TriggerExited
        | PhysicsFunction::TriggerEvents
        | PhysicsFunction::ShapeOverlap
        | PhysicsFunction::ContactBodies
        | PhysicsFunction::ContactEntered
        | PhysicsFunction::ContactEvents
        | PhysicsFunction::BrokenJoints
        | PhysicsFunction::ContactExited => "[int]",
        PhysicsFunction::Position
        | PhysicsFunction::JointAnchor
        | PhysicsFunction::CenterOfMass
        | PhysicsFunction::LocalCenterOfMass
        | PhysicsFunction::InterpolatedPosition => "point3d",
        PhysicsFunction::Orientation => "quaternion3d",
        PhysicsFunction::Rotation
        | PhysicsFunction::Velocity
        | PhysicsFunction::AngularVelocity
        | PhysicsFunction::PrincipalInertia
        | PhysicsFunction::InertiaColumn
        | PhysicsFunction::InterpolatedRotation
        | PhysicsFunction::Gravity
        | PhysicsFunction::CharacterCarriedMotion
        | PhysicsFunction::CharacterGravity => "vector3d",
        _ => "bool",
    };
    Function {
        namespace: "Physics3D",
        member: kind.name(),
        kind: FunctionKind::Physics(kind),
        parameters,
        result: Some(result),
        documentation,
    }
}

const WORLD_POINT: Parameter = Parameter::with_type("world: point3d", &Type::Point3D);
const POINTER: Parameter = Parameter::with_type("pointer: point2d", &Type::Point2D);
const VIEWPORT: Parameter = Parameter::with_type("viewport: point2d", &Type::Point2D);
const VIEW_DEPTH: Parameter = Parameter::with_type("depth: float", &Type::Float);
const WORLD_FALLBACK: Parameter = Parameter::with_type("fallback: point3d", &Type::Point3D);
const LAYER_MASK: Parameter = Parameter::optional("layer-mask?: int", &Type::Int);
const ORBIT_VIEW: [Parameter; 4] = [
    Parameter::with_type("yaw: float", &Type::Float),
    Parameter::with_type("pitch: float", &Type::Float),
    Parameter::with_type("distance: float", &Type::Float),
    VIEWPORT,
];
const NAMED_VIEW: [Parameter; 3] = [
    Parameter::new("objects: [record] | scenemodel3d"),
    Parameter::with_type("camera: string", &Type::String),
    VIEWPORT,
];

const SCENE_PATH: [Parameter; 2] = [
    Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
    Parameter::with_type("path: string", &Type::String),
];
const PATH_PROGRESS: Parameter = Parameter::with_type("progress: float", &Type::Float);

const SCENE_ENDPOINTS: [Parameter; 3] = [
    NAMED_VIEW[0],
    Parameter::with_type("from: string", &Type::String),
    Parameter::with_type("to: string", &Type::String),
];
const XYZ: &[Parameter] = &[
    Parameter::with_type("x: float", &Type::Float),
    Parameter::with_type("y: float", &Type::Float),
    Parameter::with_type("z: float", &Type::Float),
];

const WORLD_RAY: &[Parameter] = &[
    NAMED_VIEW[0],
    Parameter::with_type("origin: point3d", &Type::Point3D),
    Parameter::with_type("direction: vector3d", &Type::Vector3D),
    Parameter::with_type("max-distance: float", &Type::Float),
    LAYER_MASK,
];
const SPHERE_RADIUS: Parameter = Parameter::with_type("radius: float", &Type::Float);
const WORLD_CLOSEST_POINT: &[Parameter] = &[WORLD_RAY[0], WORLD_RAY[1], SPHERE_RADIUS, LAYER_MASK];
const WORLD_CLOSEST_POINT_ON: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("object-id: string", &Type::String),
    WORLD_RAY[1],
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_CAST: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    WORLD_RAY[2],
    WORLD_RAY[3],
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_OVERLAP: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("center: point3d", &Type::Point3D),
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_SLIDE: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    Parameter::with_type("displacement: vector3d", &Type::Vector3D),
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_WALK: &[Parameter] = &[
    WORLD_SPHERE_SLIDE[0],
    WORLD_SPHERE_SLIDE[1],
    WORLD_SPHERE_SLIDE[2],
    SPHERE_RADIUS,
    Parameter::with_type("step-height: float", &Type::Float),
    Parameter::with_type("snap-distance: float", &Type::Float),
    Parameter::with_type("max-slope: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_CAST: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    WORLD_RAY[2],
    WORLD_RAY[3],
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_OVERLAP: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("center: point3d", &Type::Point3D),
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_SUPPORTS: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    Parameter::with_type("depth: float", &Type::Float),
    SPHERE_RADIUS,
    WORLD_CAPSULE_OVERLAP[3],
    Parameter::with_type("max-slope: float", &Type::Float),
    Parameter::with_type("limit: int", &Type::Int),
    LAYER_MASK,
];
const WORLD_TRIGGER_PATH: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("from: point3d", &Type::Point3D),
    Parameter::with_type("to: point3d", &Type::Point3D),
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_SLIDE: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    Parameter::with_type("displacement: vector3d", &Type::Vector3D),
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_WALK: &[Parameter] = &[
    WORLD_CAPSULE_SLIDE[0],
    WORLD_CAPSULE_SLIDE[1],
    WORLD_CAPSULE_SLIDE[2],
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    Parameter::with_type("step-height: float", &Type::Float),
    Parameter::with_type("snap-distance: float", &Type::Float),
    Parameter::with_type("max-slope: float", &Type::Float),
    LAYER_MASK,
];
const ORBIT_HIT: &[Parameter] = &[
    NAMED_VIEW[0],
    ORBIT_VIEW[0],
    ORBIT_VIEW[1],
    ORBIT_VIEW[2],
    VIEWPORT,
    POINTER,
    LAYER_MASK,
];
const CAMERA_HIT: &[Parameter] = &[NAMED_VIEW[0], NAMED_VIEW[1], VIEWPORT, POINTER, LAYER_MASK];
const HIT_ROW: Parameter = Parameter::with_type("row: int", &Type::Int);
const HIT_ROWS: Parameter = Parameter::with_type("rows: [int]", &Type::IntList);
const HIT_INSTANCE: &[Parameter] = &[
    Parameter::with_type("row-index: int", &Type::Int),
    Parameter::with_type("mesh-node-index: int", &Type::Int),
    Parameter::with_type("instance-index: int", &Type::Int),
];
const INSTANCE_QUERY: [Parameter; 4] = [
    NAMED_VIEW[0],
    HIT_INSTANCE[0],
    HIT_INSTANCE[1],
    HIT_INSTANCE[2],
];
const INSTANCE_CAMERA_QUERY: [Parameter; 6] = [
    NAMED_VIEW[0],
    NAMED_VIEW[1],
    VIEWPORT,
    HIT_INSTANCE[0],
    HIT_INSTANCE[1],
    HIT_INSTANCE[2],
];
const INSTANCE_ORBIT_QUERY: [Parameter; 8] = [
    NAMED_VIEW[0],
    ORBIT_VIEW[0],
    ORBIT_VIEW[1],
    ORBIT_VIEW[2],
    VIEWPORT,
    HIT_INSTANCE[0],
    HIT_INSTANCE[1],
    HIT_INSTANCE[2],
];
const fn restrict_pick<const N: usize>(
    parameters: &[Parameter],
    selectors: &[Parameter],
) -> [Parameter; N] {
    let mut result = [LAYER_MASK; N];
    let mut index = 0;
    while index + 1 < parameters.len() {
        result[index] = parameters[index];
        index += 1;
    }
    let mut selector = 0;
    while selector < selectors.len() {
        result[index] = selectors[selector];
        index += 1;
        selector += 1;
    }
    result
}
const RECT_START: Parameter = Parameter::with_type("start: point2d", &Type::Point2D);
const RECT_END: Parameter = Parameter::with_type("end: point2d", &Type::Point2D);
const ORBIT_RECT: &[Parameter] = &[
    NAMED_VIEW[0],
    ORBIT_VIEW[0],
    ORBIT_VIEW[1],
    ORBIT_VIEW[2],
    VIEWPORT,
    RECT_START,
    RECT_END,
    LAYER_MASK,
];
const CAMERA_RECT: &[Parameter] = &[
    NAMED_VIEW[0],
    NAMED_VIEW[1],
    VIEWPORT,
    RECT_START,
    RECT_END,
    LAYER_MASK,
];

pub const FUNCTIONS: &[Function] = &[
    physics(
        PhysicsFunction::New,
        &[
            Parameter::with_type("gravity: vector3d", &Type::Vector3D),
            Parameter::with_type("timestep: float", &Type::Float),
        ],
        "Create an independent physics world with a fixed timestep in seconds.",
    ),
    physics(
        PhysicsFunction::AddBox,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_SIZE,
            PHYSICS_MASS,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Insert a box with full extents. A zero mass creates a fixed body, and 0 is an invalid handle.",
    ),
    physics(
        PhysicsFunction::AddSphere,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            Parameter::with_type("radius: float", &Type::Float),
            PHYSICS_MASS,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Insert a sphere. A zero mass creates a fixed body, and 0 is an invalid handle.",
    ),
    physics(
        PhysicsFunction::AddKinematicBox,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_SIZE,
            PHYSICS_ROTATION,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Insert a script-driven box. Rotation contains yaw, pitch and roll in degrees.",
    ),
    physics(
        PhysicsFunction::SetKinematic,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Take over a dynamic body or release a kinematic body with its committed linear and angular velocities.",
    ),
    physics(
        PhysicsFunction::IsKinematic,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Check whether the body's pose is driven kinematically.",
    ),
    physics(
        PhysicsFunction::SetKinematicTargetWithPivot,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("position: point3d", &Type::Point3D),
            PHYSICS_ROTATION,
            Parameter::with_type("pivot: vector3d", &Type::Vector3D),
        ],
        "Queue a kinematic pose that rotates about a body-local pivot.",
    ),
    physics(
        PhysicsFunction::SetKinematicTarget,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
        ],
        "Queue the world pose for the next step. The last target wins if set more than once.",
    ),
    physics(
        PhysicsFunction::AddBoxTrigger,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_SIZE,
            PHYSICS_ROTATION,
        ],
        "Insert a fixed box sensor with full extents. It reports overlap without applying contact forces.",
    ),
    physics(
        PhysicsFunction::AddBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
            PHYSICS_SHAPES,
            PHYSICS_MASS,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Create a rigid body from local shape records. A mass of zero makes it fixed. A plane must be the only shape and use zero mass.",
    ),
    physics(
        PhysicsFunction::AddKinematicBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
            PHYSICS_SHAPES,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Create a kinematic body from local convex shapes. Move it with set-kinematic-target.",
    ),
    physics(
        PhysicsFunction::AddTrigger,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
            PHYSICS_SHAPES,
        ],
        "Create a nonblocking trigger from local convex shapes. Reports are shared by all of its parts.",
    ),
    physics(
        PhysicsFunction::SyncBodies,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            PHYSICS_GROUP,
        ],
        "Synchronize fixed, dynamic, kinematic and trigger bodies by ID. An optional group limits the update to its declarations.",
    ),
    physics(
        PhysicsFunction::SyncOwnedBodies,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            Parameter::with_type("group: string", &Type::String),
        ],
        "Reconcile a named body group owned by the calling component instance. An empty list releases its group. Disposal releases it automatically.",
    ),
    physics(
        PhysicsFunction::BodyById,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("id: string", &Type::String),
            PHYSICS_GROUP,
        ],
        "Return a declared body handle by ID, optionally scoped to a named group. Zero denotes a missing body.",
    ),
    physics(
        PhysicsFunction::SyncScene,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            Parameter::new("joints: [record]"),
            PHYSICS_GROUP,
        ],
        "Atomically synchronize named bodies and joints. Joint anchors and rotations are local to each endpoint. Unchanged constraints keep their handles and motors.",
    ),
    physics(
        PhysicsFunction::SyncOwnedScene,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            Parameter::new("joints: [record]"),
            Parameter::with_type("group: string", &Type::String),
        ],
        "Atomically synchronize a named body and joint group owned by the calling component. Unchanged constraints keep their motors. Disposal or two empty lists release the group.",
    ),
    physics(
        PhysicsFunction::CaptureGroupMotion,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("group: string", &Type::String),
        ],
        "Capture named dynamic body poses, velocities and joint settings. An empty list means the group has no snapshot.",
    ),
    physics(
        PhysicsFunction::RestoreGroupMotion,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("group: string", &Type::String),
            Parameter::with_type("tokens: [string]", &Type::StringList),
        ],
        "Atomically restore a snapshot to a compatible authored group. Rejected data leaves the current group intact.",
    ),
    physics(
        PhysicsFunction::JointById,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("id: string", &Type::String),
            PHYSICS_GROUP,
        ],
        "Return the handle of a declared joint by ID, or zero if it is absent.",
    ),
    physics(
        PhysicsFunction::SetCollisionFilter,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("group: int", &Type::Int),
            Parameter::with_type("ignore-groups: int", &Type::Int),
        ],
        "Set the body's group index (0–31) and the bitmask of groups it ignores on subsequent steps.",
    ),
    physics(
        PhysicsFunction::SetKinematicContactReports,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("static-kinematic: bool", &Type::Bool),
            Parameter::with_type("kinematic-kinematic: bool", &Type::Bool),
        ],
        "Select geometric contact reporting for static–kinematic and kinematic–kinematic pairs.",
    ),
    physics(
        PhysicsFunction::ReportStaticKinematicCollisions,
        &[PHYSICS_WORLD],
        "Read whether the world reports static–kinematic contacts.",
    ),
    physics(
        PhysicsFunction::ReportKinematicKinematicCollisions,
        &[PHYSICS_WORLD],
        "Read whether the world reports kinematic–kinematic contacts.",
    ),
    physics(
        PhysicsFunction::SetContactReports,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("send: bool", &Type::Bool),
            Parameter::with_type("receive: bool", &Type::Bool),
        ],
        "Enable sending or receiving solved contact points for this solid body on subsequent steps.",
    ),
    physics(
        PhysicsFunction::Contacts,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the contact points and normal impulses received during the latest completed step.",
    ),
    physics(
        PhysicsFunction::SetContactEvents,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Track solid-body contact transitions at fixed step boundaries, independently of impulse reporting.",
    ),
    physics(
        PhysicsFunction::ContactBodies,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the solid bodies touching this body after the last completed substep.",
    ),
    physics(
        PhysicsFunction::ContactEntered,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the solid bodies that began touching this body during the latest completed step batch.",
    ),
    physics(
        PhysicsFunction::ContactExited,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the solid bodies that separated from this body during the latest completed step batch.",
    ),
    physics(
        PhysicsFunction::ContactEvents,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read contact transitions in the latest step batch. Positive handles entered and negative handles exited.",
    ),
    physics(
        PhysicsFunction::AddFixedJoint,
        JOINT_ANCHORED,
        "Join two bodies at a world-space anchor and keep their initial relative pose.",
    ),
    physics(
        PhysicsFunction::AddSphericalJoint,
        JOINT_ANCHORED,
        "Keep the bodies joined at the world-space anchor and allow free rotation.",
    ),
    physics(
        PhysicsFunction::AddRevoluteJoint,
        JOINT_AXIAL,
        "Create a hinge around the world-space axis. Limits are relative degrees from −180 to 180.",
    ),
    physics(
        PhysicsFunction::AddPrismaticJoint,
        JOINT_AXIAL,
        "Allow translation along the world-space axis within the relative min and max travel.",
    ),
    physics(
        PhysicsFunction::AddDistanceJoint,
        &[
            PHYSICS_WORLD,
            PHYSICS_FIRST,
            PHYSICS_SECOND,
            Parameter::with_type("first-anchor: point3d", &Type::Point3D),
            Parameter::with_type("second-anchor: point3d", &Type::Point3D),
            JOINT_MIN,
            JOINT_MAX,
        ],
        "Keep the distance between two world-space anchors in the specified nonnegative range.",
    ),
    physics(
        PhysicsFunction::SetJointLimits,
        &[PHYSICS_WORLD, PHYSICS_JOINT, JOINT_MIN, JOINT_MAX],
        "Update the bounds of a revolute, prismatic, or distance joint on the next step.",
    ),
    physics(
        PhysicsFunction::SetJointMotor,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("velocity: float", &Type::Float),
            Parameter::with_type("max-force: float", &Type::Float),
        ],
        "Drive a hinge in degrees per second or a slider in world units per second. Zero maximum force disables the drive.",
    ),
    physics(
        PhysicsFunction::SetJointPositionMotor,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("target: float", &Type::Float),
            Parameter::with_type("stiffness: float", &Type::Float),
            Parameter::with_type("damping: float", &Type::Float),
            Parameter::with_type("max-force: float", &Type::Float),
        ],
        "Hold a hinge angle in degrees or a slider position in world units with a damped motor. The target is clamped to the joint limits. Zero maximum force disables the drive.",
    ),
    physics(
        PhysicsFunction::SetJointBreakImpulse,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("linear-limit: float", &Type::Float),
            Parameter::with_type("angular-limit: float", &Type::Float),
        ],
        "Detach a joint when the impulse written back at the end of a fixed step exceeds either limit. Zero disables that limit.",
    ),
    physics(
        PhysicsFunction::JointLinearImpulse,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Read the last linear solver impulse written back, including the load at a break in the latest batch.",
    ),
    physics(
        PhysicsFunction::JointAngularImpulse,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Read the last angular solver impulse written back, including the load at a break in the latest batch.",
    ),
    physics(
        PhysicsFunction::JointBroken,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Check whether a joint was detached by an impulse limit in the latest simulation batch.",
    ),
    physics(
        PhysicsFunction::BrokenJoints,
        &[PHYSICS_WORLD],
        "Return impulse-break handles from the latest simulation batch in step order.",
    ),
    physics(
        PhysicsFunction::JointPosition,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Read the relative hinge angle in degrees, slider travel, or distance between anchors.",
    ),
    physics(
        PhysicsFunction::JointActive,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Check whether a joint still connects two bodies in the world.",
    ),
    physics(
        PhysicsFunction::JointAnchor,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("endpoint: int", &Type::Int),
        ],
        "Read a world-space joint anchor. Endpoint 0 selects the first body, 1 selects the second.",
    ),
    physics(
        PhysicsFunction::RemoveJoint,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Remove a joint while keeping the connected bodies.",
    ),
    physics(
        PhysicsFunction::TriggerCount,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Count the solid bodies currently overlapping a trigger.",
    ),
    physics(
        PhysicsFunction::TriggerBodies,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Read the sorted, unique handles in the trigger's current reported overlap set.",
    ),
    physics(
        PhysicsFunction::TriggerOverlaps,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER, PHYSICS_BODY],
        "Test whether a particular solid body currently overlaps the trigger.",
    ),
    physics(
        PhysicsFunction::TriggerEntered,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Return the handles of bodies that entered a trigger during the latest completed step.",
    ),
    physics(
        PhysicsFunction::TriggerExited,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Return the handles of bodies that exited a trigger during the latest completed step.",
    ),
    physics(
        PhysicsFunction::TriggerEvents,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Return the latest trigger events in order, with a positive body handle for entry and a negative handle for exit.",
    ),
    physics(
        PhysicsFunction::Advance,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("elapsed: float", &Type::Float),
            PHYSICS_MAX_STEPS,
        ],
        "Consume elapsed seconds in fixed steps and return the number of steps executed.",
    ),
    physics(
        PhysicsFunction::AdvanceRealtime,
        &[PHYSICS_WORLD, PHYSICS_MAX_STEPS],
        "Advance the world by monotonic time elapsed since the previous call.",
    ),
    physics(
        PhysicsFunction::SetRunning,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("running: bool", &Type::Bool),
        ],
        "Pause or resume elapsed-time advancement of the world.",
    ),
    physics(
        PhysicsFunction::SetTimeScale,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("scale: float", &Type::Float),
        ],
        "Multiply elapsed time by the given nonnegative scale before scheduling fixed steps.",
    ),
    physics(
        PhysicsFunction::IsRunning,
        &[PHYSICS_WORLD],
        "Read whether elapsed time is advancing the world.",
    ),
    physics(
        PhysicsFunction::TimeScale,
        &[PHYSICS_WORLD],
        "Read the clock's elapsed-time multiplier.",
    ),
    physics(
        PhysicsFunction::SimulationTime,
        &[PHYSICS_WORLD],
        "Read the committed simulation time in seconds.",
    ),
    physics(
        PhysicsFunction::Timestep,
        &[PHYSICS_WORLD],
        "Read the world's fixed physics step in seconds.",
    ),
    physics(
        PhysicsFunction::StepCount,
        &[PHYSICS_WORLD],
        "Read the number of fixed steps committed since the world was created or cleared.",
    ),
    physics(
        PhysicsFunction::StepBatchId,
        &[PHYSICS_WORLD],
        "Read the latest physics batch ID. Each call that runs one or more steps advances it once. Clearing the world keeps the sequence.",
    ),
    physics(
        PhysicsFunction::DroppedTime,
        &[PHYSICS_WORLD],
        "Read the accumulated simulation time discarded by the fixed-step cap.",
    ),
    physics(
        PhysicsFunction::InterpolationAlpha,
        &[PHYSICS_WORLD],
        "Read the fraction used to interpolate between the two most recent fixed-step poses.",
    ),
    physics(
        PhysicsFunction::SetPoseInterpolation,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Enable or disable retaining the previous step's pose for this body.",
    ),
    physics(
        PhysicsFunction::InterpolatedPosition,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the render position of a body using its enabled pose interpolation.",
    ),
    physics(
        PhysicsFunction::InterpolatedRotation,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the interpolated yaw, pitch and roll in degrees.",
    ),
    physics(
        PhysicsFunction::Step,
        &[PHYSICS_WORLD],
        "Advance the world by its fixed timestep.",
    ),
    physics(
        PhysicsFunction::Position,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read a body's world position and observe later simulation steps.",
    ),
    physics(
        PhysicsFunction::Rotation,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read yaw, pitch and roll in degrees in SceneView3D field order.",
    ),
    physics(
        PhysicsFunction::Orientation,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's world orientation as a quaternion. Missing bodies yield identity.",
    ),
    physics(
        PhysicsFunction::IsDynamic,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Check whether the handle refers to a dynamic rigid body in this world.",
    ),
    physics(
        PhysicsFunction::Velocity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's linear velocity in world units per second.",
    ),
    physics(
        PhysicsFunction::ApplyImpulse,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_IMPULSE],
        "Apply an impulse at the center of mass of a dynamic body.",
    ),
    physics(
        PhysicsFunction::ApplyForce,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_FORCE],
        "Apply a force at a dynamic body's center of mass for the next step.",
    ),
    physics(
        PhysicsFunction::ApplyForceAt,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_FORCE, PHYSICS_POINT],
        "Apply a force at a world-space point for the next step, including torque about the center of mass.",
    ),
    physics(
        PhysicsFunction::ApplyBuoyancy,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("center: point3d", &Type::Point3D),
            Parameter::with_type("size: vector3d", &Type::Vector3D),
            Parameter::with_type("density: float", &Type::Float),
            Parameter::with_type("drag: float", &Type::Float),
            Parameter::with_type("flow: vector3d", &Type::Vector3D),
            Parameter::new("samples: [record]"),
        ],
        "Queue buoyancy, current drag, and torque for the next physics step. Returns the submerged fraction, or -1 for invalid input.",
    ),
    physics(
        PhysicsFunction::ApplyTorque,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_TORQUE],
        "Apply a world-space torque for the next step.",
    ),
    physics(
        PhysicsFunction::SetForceFields,
        &[PHYSICS_WORLD, Parameter::new("fields: [record]")],
        "Replace the local acceleration and drag fields evaluated at each physics substep. An invalid field list leaves the current configuration intact.",
    ),
    physics(
        PhysicsFunction::SetContinuousLoad,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_FORCE, PHYSICS_TORQUE],
        "Replace the persistent world-space force and torque used in subsequent steps.",
    ),
    physics(
        PhysicsFunction::ClearForces,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Clear both queued and continuous forces and torques.",
    ),
    physics(
        PhysicsFunction::ApplyImpulseAt,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_IMPULSE, PHYSICS_POINT],
        "Apply an immediate impulse at a world-space point.",
    ),
    physics(
        PhysicsFunction::ApplyTorqueImpulse,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_IMPULSE],
        "Apply an immediate angular impulse about the world XYZ axes.",
    ),
    physics(
        PhysicsFunction::SetLinearVelocity,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_VELOCITY],
        "Replace the linear velocity in world units per second.",
    ),
    physics(
        PhysicsFunction::SetAngularVelocity,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_VELOCITY],
        "Replace the angular velocity about the world XYZ axes in radians per second.",
    ),
    physics(
        PhysicsFunction::AngularVelocity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the world XYZ angular velocity in radians per second.",
    ),
    physics(
        PhysicsFunction::WarpBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("center: point3d", &Type::Point3D),
            Parameter::with_type("rotation-delta: quaternion3d", &Type::Quaternion3D),
            Parameter::optional("arrival?: point3d", &Type::Point3D),
        ],
        "Move a free dynamic body to a clear destination. With arrival, sweep the exit segment. Rotate the body's facing and velocities and keep its world-space forces.",
    ),
    physics(
        PhysicsFunction::ResetBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
        ],
        "Move a dynamic body directly to a pose and clear its velocities, forces and torques.",
    ),
    physics(
        PhysicsFunction::RestoreMotion,
        &[PHYSICS_WORLD, Parameter::new("bodies: [record]")],
        "Restore position, orientation and both velocities for all listed dynamic bodies. Invalid or duplicate handles reject the whole batch.",
    ),
    physics(
        PhysicsFunction::SetGravityScale,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("scale: float", &Type::Float),
        ],
        "Set a body's gravity multiplier. Zero disables gravity and negative values reverse it.",
    ),
    physics(
        PhysicsFunction::SetMass,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_MASS],
        "Assign a total mass and derive inertia from the shapes assuming uniform density.",
    ),
    physics(
        PhysicsFunction::SetDensity,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_DENSITY],
        "Derive mass and inertia at the given density, in mass per cubic world unit.",
    ),
    physics(
        PhysicsFunction::UseDefaultDensity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Use the world density and follow future changes to that density.",
    ),
    physics(
        PhysicsFunction::SetDefaultDensity,
        &[PHYSICS_WORLD, PHYSICS_DENSITY],
        "Change the world density and recompute it for bodies that follow the default.",
    ),
    physics(
        PhysicsFunction::SetMassProperties,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_MASS,
            PHYSICS_LOCAL_CENTER,
            Parameter::with_type("principal-inertia: vector3d", &Type::Vector3D),
            Parameter::with_type("principal-rotation: vector3d", &Type::Vector3D),
        ],
        "Set local center of mass, principal moments, and principal-axis yaw, pitch and roll in degrees.",
    ),
    physics(
        PhysicsFunction::SetInertiaMatrix,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_MASS,
            PHYSICS_LOCAL_CENTER,
            Parameter::with_type("column-x: vector3d", &Type::Vector3D),
            Parameter::with_type("column-y: vector3d", &Type::Vector3D),
            Parameter::with_type("column-z: vector3d", &Type::Vector3D),
        ],
        "Set the positive definite body-local inertia matrix about the center of mass.",
    ),
    physics(
        PhysicsFunction::Mass,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the current total mass of a dynamic body.",
    ),
    physics(
        PhysicsFunction::DefaultDensity,
        &[PHYSICS_WORLD],
        "Read the current default density of the world.",
    ),
    physics(
        PhysicsFunction::CenterOfMass,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the current center of mass in world coordinates.",
    ),
    physics(
        PhysicsFunction::LocalCenterOfMass,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the local center of mass of a dynamic body.",
    ),
    physics(
        PhysicsFunction::PrincipalInertia,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the moments of inertia about the body's principal axes.",
    ),
    physics(
        PhysicsFunction::InertiaColumn,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("column: int", &Type::Int),
        ],
        "Read a zero-based column of the body-local inertia matrix.",
    ),
    physics(
        PhysicsFunction::SetMaterial,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("static-friction: float", &Type::Float),
            Parameter::with_type("dynamic-friction: float", &Type::Float),
            PHYSICS_RESTITUTION,
        ],
        "Set the static friction, dynamic friction, and restitution of a solid body's colliders.",
    ),
    physics(
        PhysicsFunction::StaticFriction,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the friction coefficient when the contact is sticking.",
    ),
    physics(
        PhysicsFunction::DynamicFriction,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the friction coefficient when the contact slides.",
    ),
    physics(
        PhysicsFunction::Restitution,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's coefficient of restitution.",
    ),
    physics(
        PhysicsFunction::SetDamping,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("linear: float", &Type::Float),
            Parameter::with_type("angular: float", &Type::Float),
        ],
        "Set nonnegative linear and angular damping for this body.",
    ),
    physics(
        PhysicsFunction::SetCcdSubsteps,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("maximum: int", &Type::Int),
        ],
        "Set the world CCD substep budget from zero to 64. Zero disables CCD sweeps.",
    ),
    physics(
        PhysicsFunction::CcdSubsteps,
        &[PHYSICS_WORLD],
        "Read the world's CCD substep budget.",
    ),
    physics(
        PhysicsFunction::SetBodyCcd,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Select whether this solid body uses full CCD, including sweeps against dynamic targets.",
    ),
    physics(
        PhysicsFunction::BodyCcd,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's configured full CCD mode.",
    ),
    physics(
        PhysicsFunction::SetSoftCcd,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("distance: float", &Type::Float),
        ],
        "Set the speculative-contact prediction distance in world units.",
    ),
    physics(
        PhysicsFunction::SoftCcd,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the speculative-contact prediction distance.",
    ),
    physics(
        PhysicsFunction::SetLengthUnit,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("length: float", &Type::Float),
        ],
        "Set the scene length scale used by the solver's positional and velocity tolerances.",
    ),
    physics(
        PhysicsFunction::LengthUnit,
        &[PHYSICS_WORLD],
        "Read the solver's scene length scale.",
    ),
    physics(
        PhysicsFunction::SetGravity,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("gravity: vector3d", &Type::Vector3D),
        ],
        "Set world gravity and update characters that follow it.",
    ),
    physics(
        PhysicsFunction::Gravity,
        &[PHYSICS_WORLD],
        "Read world gravity in world units per second squared.",
    ),
    physics(
        PhysicsFunction::UseCharacterWorldGravity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Make a character follow world gravity and its future updates.",
    ),
    physics(
        PhysicsFunction::CharacterGravity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the effective gravity of a character.",
    ),
    physics(
        PhysicsFunction::SetAxisLocks,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("linear-mask: int", &Type::Int),
            Parameter::with_type("angular-mask: int", &Type::Int),
        ],
        "Lock world translation and rotation axes. Each mask uses X=1, Y=2, Z=4.",
    ),
    physics(
        PhysicsFunction::IsSleeping,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether a dynamic body is sleeping.",
    ),
    physics(
        PhysicsFunction::AddCharacter,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            Parameter::with_type("radius: float", &Type::Float),
            Parameter::with_type("segment-height: float", &Type::Float),
        ],
        "Create a capsule character with the world's gravity. Segment height excludes the two hemispheres.",
    ),
    physics(
        PhysicsFunction::SetCharacterMovement,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_VELOCITY],
        "Set the persistent desired velocity of the character in world units per second.",
    ),
    physics(
        PhysicsFunction::SetCharacterGravity,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("gravity: vector3d", &Type::Vector3D),
        ],
        "Replace the character's acceleration due to gravity. Zero also clears accumulated falling speed.",
    ),
    physics(
        PhysicsFunction::SetCharacterMidAirControl,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Choose whether to accept new movement input while airborne. This is enabled by default.",
    ),
    physics(
        PhysicsFunction::SetCharacterInheritPlatformVelocity,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Keep the horizontal and upward velocity of a moving kinematic platform when leaving it. Disabled by default. Landing clears the inherited velocity.",
    ),
    physics(
        PhysicsFunction::SetCharacterClimbing,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Control a character with collision-constrained climbing velocity. Leaving restores the configured gravity and ground movement.",
    ),
    physics(
        PhysicsFunction::CharacterClimbing,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Returns whether the character is in climbing mode.",
    ),
    physics(
        PhysicsFunction::SetCharacterShape,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("radius: float", &Type::Float),
            Parameter::with_type("segment-height: float", &Type::Float),
        ],
        "Resize a capsule character in place, keeping its feet at the same height. Returns false if the new shape is obstructed.",
    ),
    physics(
        PhysicsFunction::SetCharacterOptions,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("step-height: float", &Type::Float),
            Parameter::with_type("snap-distance: float", &Type::Float),
            Parameter::with_type("max-slope: float", &Type::Float),
            Parameter::with_type("push-mass: float", &Type::Float),
        ],
        "Set stair height, ground snap distance, maximum climb angle in degrees and effective pushing mass.",
    ),
    physics(
        PhysicsFunction::SetCharacterWallOptions,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("slide-speed: float", &Type::Float),
            Parameter::with_type("jump-speed: float", &Type::Float),
            Parameter::with_type("lock-seconds: float", &Type::Float),
        ],
        "Configure airborne wall descent speed, horizontal wall jump speed, and the movement input lock in simulated seconds. Zero speed disables the corresponding action.",
    ),
    physics(
        PhysicsFunction::JumpCharacter,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("speed: float", &Type::Float),
        ],
        "Start a jump along world Y from support, or jump away from a wall when wall jump is enabled.",
    ),
    physics(
        PhysicsFunction::RequestCharacterJump,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("speed: float", &Type::Float),
            Parameter::with_type("buffer-seconds: float", &Type::Float),
            Parameter::with_type("coyote-seconds: float", &Type::Float),
        ],
        "Jump immediately from support, within the grace window, or from a valid wall when enabled. A buffered request can wait for ground or an eligible wall.",
    ),
    physics(
        PhysicsFunction::ReleaseCharacterJump,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("factor: float", &Type::Float),
        ],
        "Keep a fraction of the newest jump's upward speed on release. A queued jump launches with reduced speed. Accepts a factor from zero up to, but excluding, one.",
    ),
    physics(
        PhysicsFunction::SetCharacterAirJumps,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("count: int", &Type::Int),
            Parameter::with_type("speed: float", &Type::Float),
        ],
        "Set the number of additional jumps between landings. Zero speed uses the requested jump speed.",
    ),
    physics(
        PhysicsFunction::CharacterAirJumpsLeft,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the number of extra jumps remaining before the next landing.",
    ),
    physics(
        PhysicsFunction::CharacterAirJumpCount,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Count extra jumps launched since creation or teleportation.",
    ),
    physics(
        PhysicsFunction::TeleportCharacter,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_CENTER],
        "Move the character directly to a center and clear falling speed and contact state.",
    ),
    physics(
        PhysicsFunction::CharacterGrounded,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether the character found walkable support.",
    ),
    physics(
        PhysicsFunction::CharacterHitWall,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether the character's last movement hit a side obstacle.",
    ),
    physics(
        PhysicsFunction::CharacterHitCeiling,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether the character's last movement hit a surface overhead.",
    ),
    physics(
        PhysicsFunction::CharacterCollisions,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the last move's collision flags. Side=1, above=2 and ground=4.",
    ),
    physics(
        PhysicsFunction::CharacterSupport,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body handle supporting the character, or zero when unsupported.",
    ),
    physics(
        PhysicsFunction::CharacterCarriedMotion,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the collision-resolved displacement applied by moving supports in the latest completed physics step batch.",
    ),
    physics(
        PhysicsFunction::CharacterJumpCount,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Count actual jump launches since creation or teleportation, including jumps released from the buffer.",
    ),
    physics(
        PhysicsFunction::CharacterWallNormal,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the horizontal outward normal of the last verified airborne wall contact. Returns zero without a wall contact.",
    ),
    physics(
        PhysicsFunction::CharacterWallSliding,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Returns whether the character is pressing into a wall and using the configured descent limit.",
    ),
    physics(
        PhysicsFunction::CharacterWallJumpCount,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Count jumps launched from walls since character creation or teleportation.",
    ),
    physics(
        PhysicsFunction::SetCharacterHitReports,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Enable shape-hit snapshots for a character. Reporting is disabled initially.",
    ),
    physics(
        PhysicsFunction::RayCast,
        PHYSICS_RAY,
        "Find the nearest collider surface in world space. Body zero means no hit.",
    ),
    physics(
        PhysicsFunction::RayCastAll,
        PHYSICS_RAY,
        "Find one collider surface per body in world space, sorted by distance and body handle.",
    ),
    physics(
        PhysicsFunction::SightExposure,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("origin: point3d", &Type::Point3D),
            Parameter::with_type("forward: vector3d", &Type::Vector3D),
            Parameter::with_type("field-of-view: float", &Type::Float),
            Parameter::with_type("max-distance: float", &Type::Float),
            Parameter::new("samples: [record]"),
            Parameter::with_type("group-mask: int", &Type::Int),
            Parameter::with_type("ignore-body: int", &Type::Int),
            Parameter::with_type("target-body: int", &Type::Int),
        ],
        "Return the visible fraction of up to 64 weighted sample positions. Each record has a point3d position and a float weight. Positive weights outside the cone count toward the total. A hit on the target body counts as visible.",
    ),
    physics(
        PhysicsFunction::ShapeCast,
        PHYSICS_SHAPE_SWEEP,
        "Sweep a convex or compound shape at constant rotation and return its nearest contact.",
    ),
    physics(
        PhysicsFunction::ShapeCastAll,
        PHYSICS_SHAPE_SWEEP,
        "Sweep a convex or compound shape and return one contact per body, ordered by travel distance.",
    ),
    physics(
        PhysicsFunction::ShapeOverlap,
        PHYSICS_SHAPE_OVERLAP,
        "Return the sorted handles of bodies that intersect a convex or compound shape.",
    ),
    physics(
        PhysicsFunction::CharacterHits,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the last move's world-space shape hits and net push impulses in sweep order.",
    ),
    physics(
        PhysicsFunction::Remove,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Remove a body and retire its handle.",
    ),
    physics(
        PhysicsFunction::Clear,
        &[PHYSICS_WORLD],
        "Remove every body and keep the world's gravity and timestep.",
    ),
    geometry(
        GeometryFunction::Point3D,
        XYZ,
        "Creates a point in 3D scene coordinates.",
    ),
    geometry(
        GeometryFunction::Vector3D,
        XYZ,
        "Creates a displacement or direction in 3D scene coordinates.",
    ),
    geometry(
        GeometryFunction::VectorDot3D,
        &[
            Parameter::with_type("left: vector3d", &Type::Vector3D),
            Parameter::with_type("right: vector3d", &Type::Vector3D),
        ],
        "Returns the dot product of two world vectors.",
    ),
    geometry(
        GeometryFunction::VectorCross3D,
        &[
            Parameter::with_type("left: vector3d", &Type::Vector3D),
            Parameter::with_type("right: vector3d", &Type::Vector3D),
        ],
        "Returns the right-handed cross product of two world vectors.",
    ),
    geometry(
        GeometryFunction::VectorNormalized3D,
        &[Parameter::with_type("vector: vector3d", &Type::Vector3D)],
        "Returns a unit vector in the given direction. Zero or non-finite input returns the zero vector.",
    ),
    geometry(
        GeometryFunction::VectorAngle3D,
        &[
            Parameter::with_type("left: vector3d", &Type::Vector3D),
            Parameter::with_type("right: vector3d", &Type::Vector3D),
        ],
        "Returns the unsigned angle in degrees from 0 to 180. Zero or non-finite input returns -1.",
    ),
    geometry(
        GeometryFunction::QuaternionIdentity,
        &[],
        "Returns the identity 3D rotation.",
    ),
    geometry(
        GeometryFunction::QuaternionNew,
        &[
            Parameter::with_type("x: float", &Type::Float),
            Parameter::with_type("y: float", &Type::Float),
            Parameter::with_type("z: float", &Type::Float),
            Parameter::with_type("w: float", &Type::Float),
        ],
        "Normalizes the (x, y, z, w) components. A zero or non-finite value returns identity.",
    ),
    geometry(
        GeometryFunction::QuaternionAxisAngle,
        &[
            Parameter::with_type("axis: vector3d", &Type::Vector3D),
            Parameter::with_type("degrees: float", &Type::Float),
        ],
        "Creates a rotation about an axis by an angle in degrees.",
    ),
    geometry(
        GeometryFunction::QuaternionEuler,
        &[Parameter::with_type("angles: vector3d", &Type::Vector3D)],
        "Creates a unit rotation using the scene Euler convention in degrees.",
    ),
    geometry(
        GeometryFunction::QuaternionLookRotation,
        &[
            Parameter::with_type("forward: vector3d", &Type::Vector3D),
            Parameter::optional("up?: vector3d", &Type::Vector3D),
        ],
        "Aim local -Z along forward and local +Y toward the projected up vector. Up defaults to +Y. A zero forward direction returns identity.",
    ),
    geometry(
        GeometryFunction::QuaternionLookAt,
        &[
            Parameter::with_type("from: point3d", &Type::Point3D),
            Parameter::with_type("target: point3d", &Type::Point3D),
            Parameter::optional("up?: vector3d", &Type::Vector3D),
        ],
        "Aim local -Z from a point toward a target. The points and up vector use the same coordinate space. Coincident points return identity.",
    ),
    geometry(
        GeometryFunction::QuaternionCompose,
        &[
            Parameter::with_type("first: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("next: quaternion3d", &Type::Quaternion3D),
        ],
        "Applies the first rotation, then the next rotation.",
    ),
    geometry(
        GeometryFunction::QuaternionInverse,
        &[Parameter::with_type(
            "rotation: quaternion3d",
            &Type::Quaternion3D,
        )],
        "Returns the inverse of a unit rotation.",
    ),
    geometry(
        GeometryFunction::QuaternionSlerp,
        &[
            Parameter::with_type("from: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("to: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("progress: float", &Type::Float),
        ],
        "Interpolates along the shortest rotational arc. Progress is clamped to [0, 1].",
    ),
    geometry(
        GeometryFunction::QuaternionRotate,
        &[
            Parameter::with_type("rotation: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("vector: vector3d", &Type::Vector3D),
        ],
        "Rotates a 3D vector using the unit quaternion.",
    ),
    geometry(
        GeometryFunction::QuaternionTrack,
        &[Parameter::new("keys: [record]")],
        "Prepares a rotation track from time (float seconds) and orientation (quaternion3d) fields. Times are finite, nonnegative and strictly increasing.",
    ),
    geometry(
        GeometryFunction::QuaternionSample,
        &[
            Parameter::with_type("track: rotationtrack3d", &Type::RotationTrack3D),
            Parameter::with_type("time: float", &Type::Float),
        ],
        "Samples the shortest arc between keys in seconds. Values outside the interval use the nearest key. An invalid track or NaN time returns identity.",
    ),
    geometry(
        GeometryFunction::MeshNode3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::new("selector: string | int"),
        ],
        "Looks up a glTF node by its unique name, absolute path, or original numeric index. The origin and axes use the asset's initial coordinate frame. Missing or ambiguous selectors return valid false.",
    ),
    geometry(
        GeometryFunction::MeshNodeIndices3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::optional("kind?: string", &Type::String),
        ],
        "Lists original glTF node indices in traversal order. Filter by all, mesh, camera, or light. Pass an index to Scene3D.mesh-node.",
    ),
    geometry(
        GeometryFunction::MeshMaterialSlots3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::optional("variant?: string", &Type::String),
        ],
        "Lists material slot selectors for the selected asset layout. An empty or missing variant selector uses the original layout.",
    ),
    geometry(
        GeometryFunction::MeshMaterial3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("slot: string", &Type::String),
            Parameter::optional("variant?: string", &Type::String),
        ],
        "Returns the source material selected by unique name, #index or #default. The optional variant selects the material layout. The returned slot can be used in material-slots. Missing or ambiguous material slots return valid false.",
    ),
    geometry(
        GeometryFunction::MeshMaterialVariants3D,
        &[Parameter::new("asset: meshasset3d | string")],
        "Lists selectable material variants in source order, using a numeric selector for a duplicate or reserved name.",
    ),
    geometry(
        GeometryFunction::MaterialMapNames3D,
        &[Parameter::with_type(
            "material: meshmaterial3d",
            &Type::MeshMaterial3D,
        )],
        "Lists texture roles present in the selected source material. Pass a role to Scene3D.material-map.",
    ),
    geometry(
        GeometryFunction::MaterialMap3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::with_type("role: string", &Type::String),
        ],
        "Returns the source image, sampler and prepared UV mapping for a material role such as normal-map. Unknown or missing roles return invalid texture data.",
    ),
    geometry(
        GeometryFunction::MaterialWithMap3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::with_type("role: string", &Type::String),
            Parameter::with_type("map: texturedata2d", &Type::TextureData2D),
        ],
        "Returns a material with one texture role replaced. The new texture carries its sampler and UV settings. Unknown roles and invalid textures leave the input material intact.",
    ),
    geometry(
        GeometryFunction::MaterialWithoutMap3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::with_type("role: string", &Type::String),
        ],
        "Returns a material with the named texture role removed. Its other texture roles and authored factors are inherited from the input.",
    ),
    geometry(
        GeometryFunction::MeshAnimationClips3D,
        &[Parameter::new("asset: meshasset3d | string")],
        "Lists animation clip selectors in source order, using original numeric indices for missing or ambiguous names.",
    ),
    geometry(
        GeometryFunction::CreateMaterial3D,
        &[Parameter::new("properties: record")],
        "Creates a reusable PBR material from a material property record. Bind the resulting meshmaterial3d directly to a model or a named material slot.",
    ),
    geometry(
        GeometryFunction::MaterialWithProperties3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::new("overrides: record"),
        ],
        "Returns a new copy of the material with the supplied fields applied. Unspecified fields inherit the source, and enabled: false returns the source material.",
    ),
    geometry(
        GeometryFunction::MeshAnimationDuration3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("clip: string", &Type::String),
        ],
        "Returns the duration of the selected animation in seconds. Missing assets and clips return zero.",
    ),
    geometry(
        GeometryFunction::MeshAnimationNode3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("clip: string", &Type::String),
            Parameter::with_type("time: float", &Type::Float),
            Parameter::with_type("selector: string", &Type::String),
        ],
        "Samples the node and its ancestors in one glTF clip at the specified time in seconds. Origin and axes are in asset space. Finite times clamp to the clip, and missing selectors, clips, or invalid times return valid false.",
    ),
    geometry(
        GeometryFunction::MeshTextureSelectors3D,
        &[Parameter::new("asset: meshasset3d | string")],
        "Lists texture selectors for resident glTF images in source order. Textures sharing an image retain distinct sampler settings.",
    ),
    geometry(
        GeometryFunction::MeshTexture3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("selector: string", &Type::String),
        ],
        "Returns a shared, immutable glTF texture by unique name or original #index. Materials inherit the original sampler unless overridden. Unavailable textures return invalid data.",
    ),
    geometry(
        GeometryFunction::SceneNode3D,
        &[
            NAMED_VIEW[0],
            Parameter::with_type("object: string", &Type::String),
            Parameter::new("selector: string | int"),
        ],
        "Looks up a glTF node on a uniquely named, visible scene object. The origin and axes use the current world pose, including animation and resolved physics. Use a node name, absolute path, or original index.",
    ),
    geometry(
        GeometryFunction::Bounds3D,
        &[NAMED_VIEW[0], LAYER_MASK],
        "Returns world-space bounds for the current prepared scene pose, before camera-dependent culling or LOD. The default layer mask is 1. Empty results have valid false.",
    ),
    geometry(
        GeometryFunction::PlaneHit3D,
        &[
            Parameter::with_type("ray: viewray3d", &Type::ViewRay3D),
            Parameter::with_type("plane-point: point3d", &Type::Point3D),
            Parameter::with_type("normal: vector3d", &Type::Vector3D),
        ],
        "Intersects a view ray with a world plane within its near and far distances. Parallel rays and intersections outside the segment return an invalid hit.",
    ),
    geometry(
        GeometryFunction::SubtreeBounds3D,
        &[
            NAMED_VIEW[0],
            Parameter::with_type("target: string", &Type::String),
            LAYER_MASK,
        ],
        "Returns the posed world bounds of a scene node and its descendants, including attached branches. The target is a node ID or stable reference, and the default layer mask is 1.",
    ),
    geometry(
        GeometryFunction::GeometryStatus3D,
        &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("object: string", &Type::String),
        ],
        "Reads the geometry status for a unique object ID in the prepared scene: empty, loading, ready or error.",
    ),
    geometry(
        GeometryFunction::GeometryError3D,
        &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("object: string", &Type::String),
        ],
        "Returns the error for a failed text geometry request. Returns an empty string in other states.",
    ),
    geometry(
        GeometryFunction::GridIndices3D,
        &[
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("vertex-count: int", &Type::Int),
        ],
        "Builds triangle indices for a row-major grid along +X and +Z, with faces pointing up. Returns an empty list for an incomplete or oversized grid.",
    ),
    geometry(
        GeometryFunction::Prepare3D,
        &[
            Parameter::new("objects: [record]"),
            Parameter::optional("world?: physicsworld3d", &Type::PhysicsWorld3D),
        ],
        "Prepares an immutable scene for views and spatial queries. An optional physics world resolves physics-body links at the current interpolated pose.",
    ),
    geometry(
        GeometryFunction::Combine3D,
        &[
            Parameter::with_type("shared: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("local: scenemodel3d", &Type::SceneModel3D),
        ],
        "Combines two prepared scenes in shared-then-local row order. The views and spatial queries share the result, and each input keeps its own resolved hierarchy.",
    ),
    geometry(
        GeometryFunction::NodeReference3D,
        &[
            Parameter::with_type("scene: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("row: int", &Type::Int),
        ],
        "Returns the stable reference for an authored row of a prepared scene. Use it in capture model selection to distinguish instances with the same ID. Returns an empty string if there is no stable source row.",
    ),
    geometry(
        GeometryFunction::ResolveNode3D,
        &[
            Parameter::with_type("scene: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("reference: string", &Type::String),
        ],
        "Resolves an opaque node reference against the current snapshot. Returns -1 if the node is gone or its placement is ambiguous.",
    ),
    geometry(
        GeometryFunction::ResolveSurfaceAnchor3D,
        &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("anchor: surfaceanchor3d", &Type::SurfaceAnchor3D),
        ],
        "Resolves a surface attachment in the prepared model's primary geometry without reading viewport layout.",
    ),
    Function {
        namespace: "Scene3D",
        member: "measure-path",
        kind: FunctionKind::SceneMeasurePath,
        parameters: &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::new("samples: [Record]"),
        ],
        result: Some("[Record]"),
        documentation: "Resolve fixed or surface-attached measurement points in one scene snapshot. Samples require position: point3d, follow: bool, anchor: surfaceanchor3d, valid: bool, segment: float and distance: float. An unavailable point breaks the adjacent segments and the cumulative distance.",
    },
    geometry(
        GeometryFunction::Fragment3D,
        &[Parameter::new("objects: [record]")],
        "Prepares a reusable scene fragment, preserving its authored hierarchy for mounting.",
    ),
    geometry(
        GeometryFunction::Mount3D,
        &[
            Parameter::with_type("fragment: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("key: string", &Type::String),
            Parameter::with_type("position: point3d", &Type::Point3D),
            Parameter::optional("active?: bool", &Type::Bool),
            Parameter::optional("orientation?: quaternion3d", &Type::Quaternion3D),
            Parameter::optional("scale?: vector3d", &Type::Vector3D),
        ],
        "Mounts a reusable scene in world space, including composed authored scenes. Existing subscene transforms, attachment parents, and node identities are preserved under the new instance key. The instance is empty when inactive.",
    ),
    geometry(
        GeometryFunction::Attach3D,
        &[
            Parameter::with_type("scene: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("parent: string", &Type::String),
            Parameter::with_type("child: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("key: string", &Type::String),
            Parameter::optional("active?: bool", &Type::Bool),
        ],
        "Places a fragment or a live Loader3D or Repeater3D scene in a visible parent node's local frame. Reordering composed parts preserves stable node references. Use distinct keys for copies of the same child scene in one output.",
    ),
    geometry(
        GeometryFunction::Repeat3D,
        &[
            Parameter::with_type("fragment: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("keys: [string]", &Type::StringList),
            Parameter::with_type("placements: instancetable3d", &Type::InstanceTable3D),
        ],
        "Creates one copy of a reusable scene per placement and nonempty unique key. A composed scene keeps its subscenes and their hierarchies in each copy.",
    ),
    geometry(
        GeometryFunction::RepeatRows3D,
        &[
            Parameter::with_type("fragment: scenemodel3d", &Type::SceneModel3D),
            Parameter::new("rows: [record]"),
        ],
        "Places a copy of a reusable scene, including a composed scene, for each active model row. Requires position (point3d). Optional fields are scale and rotation (vector3d), orientation (quaternion3d), active (bool), and key (string). Without a key field, each row's stable identity names its copy.",
    ),
    geometry(
        GeometryFunction::VolumeRgba8,
        &[
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
            Parameter::with_type("depth: int", &Type::Int),
            Parameter::with_type("voxels: [int]", &Type::IntList),
        ],
        "Prepares a 3D RGBA8 texture snapshot in X, Y, Z order with X changing fastest. Supply width × height × depth × 4 bytes, at most 16 MiB, with dimensions in 1..256. Invalid data returns an invalid texture. Bind it to the data field of a shader input.",
    ),
    geometry(
        GeometryFunction::PathContains,
        &[
            Parameter::with_type("path: string", &Type::String),
            Parameter::with_type("position: point2d", &Type::Point2D),
            Parameter::with_type("even-odd: bool", &Type::Bool),
        ],
        "Tests the filled area of an SVG path in its logical coordinate space.",
    ),
    geometry(
        GeometryFunction::TextureTransparent,
        &[
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
        ],
        "Creates a transparent RGBA8 image. Positive width and height must result in an RGBA8 byte count that fits in a signed 32-bit integer.",
    ),
    geometry(
        GeometryFunction::CanvasFrameHandle,
        &[],
        "Allocates a process-wide Canvas animation handle during an effectful callback.",
    ),
    geometry(
        GeometryFunction::CanvasFrameTimestamp,
        &[],
        "Reads the UTC clock in milliseconds since the Unix epoch during an effectful callback.",
    ),
    geometry(
        GeometryFunction::CanvasFrameCutoff,
        &[],
        "Returns the exclusive upper handle bound for Canvas animation delivery in the current host frame.",
    ),
    geometry(
        GeometryFunction::CanvasPinSource,
        &[Parameter::new("source: CanvasSnapshotSource")],
        "Keeps the last visible viewport with a queued offscreen Canvas source during a window callback.",
    ),
    geometry(
        GeometryFunction::CanvasSourceItemSize,
        &[Parameter::new("source: CanvasSnapshotSource")],
        "Reads the item size of a Canvas snapshot source in the current window callback, falling back to the recorded size.",
    ),
    geometry(
        GeometryFunction::CanvasImageUrl,
        &[
            Parameter::with_type("directory: string", &Type::String),
            Parameter::with_type("source: string", &Type::String),
        ],
        "Resolves a Canvas image source to the URL used for loading and image status lookups.",
    ),
    geometry(
        GeometryFunction::CanvasImageData,
        &[Parameter::with_type("source: image", &Type::Image)],
        "Decodes the first frame of an image to straight RGBA8 pixels during a Canvas callback.",
    ),
    geometry(
        GeometryFunction::CanvasGradientEmpty,
        &[],
        "Starts a Canvas gradient. Its default colors span black to white until the first explicit stop.",
    ),
    geometry(
        GeometryFunction::CanvasGradientStop,
        &[
            Parameter::with_type("gradient: brush", &Type::Brush),
            Parameter::with_type("offset: float", &Type::Float),
            Parameter::with_type("color: color", &Type::Color),
        ],
        "Returns a gradient with the specified stop added or replaced. Offsets must lie in 0..1.",
    ),
    geometry(
        GeometryFunction::Matrix2D,
        &[
            Parameter::with_type("a: float", &Type::Float),
            Parameter::with_type("b: float", &Type::Float),
            Parameter::with_type("c: float", &Type::Float),
            Parameter::with_type("d: float", &Type::Float),
            Parameter::with_type("x: length", &Type::Length),
            Parameter::with_type("y: length", &Type::Length),
        ],
        "Constructs an affine transform that maps (u,v) to (a*u+c*v+x,b*u+d*v+y).",
    ),
    geometry(
        GeometryFunction::CanvasPutImageRegion,
        &[
            Parameter::with_type("pixels: texturedata2d", &Type::TextureData2D),
            Parameter::with_type("source-x: float", &Type::Float),
            Parameter::with_type("source-y: float", &Type::Float),
            Parameter::with_type("width: float", &Type::Float),
            Parameter::with_type("height: float", &Type::Float),
        ],
        "Prepares a pixel region for Qt Quick Canvas compositing, including padding when the replayed crop extends outside the first copy.",
    ),
    geometry(
        GeometryFunction::CanvasReadPixels,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("x: int", &Type::Int),
            Parameter::with_type("y: int", &Type::Int),
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
            Parameter::with_type("content-coordinates: bool", &Type::Bool),
        ],
        "Synchronously captures Canvas content or viewport pixels at 1x in a window callback. Two zero dimensions capture the whole viewport when content-coordinates is false.",
    ),
    geometry(
        GeometryFunction::CanvasReadViewportPixels,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("x: int", &Type::Int),
            Parameter::with_type("y: int", &Type::Int),
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
        ],
        "Synchronously captures a rectangle in viewport device pixels. Two zero dimensions capture the complete viewport.",
    ),
    geometry(
        GeometryFunction::CanvasDataUrl,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("mime-type: string", &Type::String),
        ],
        "Exports a Canvas viewport to a data URL in the current window callback. Empty MIME type selects PNG. Failed exports return data:,.",
    ),
    geometry(
        GeometryFunction::CanvasSave,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("path: string", &Type::String),
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
        ],
        "Synchronously saves Canvas pixels to a native file. Positive dimensions specify a crop in device pixels. Nonpositive dimensions use the default viewport capture.",
    ),
    geometry(
        GeometryFunction::CanvasTextWidth,
        &[
            Parameter::with_type("text: string", &Type::String),
            Parameter::with_type("font: font", &Type::Font),
            Parameter::optional("small-caps?: bool", &Type::Bool),
            Parameter::optional("oblique?: bool", &Type::Bool),
        ],
        "Measures the text advance in the current window's font context. Use inside a UI callback.",
    ),
    geometry(
        GeometryFunction::CanvasTextOutline,
        &[
            Parameter::with_type("text: string", &Type::String),
            Parameter::with_type("font: font", &Type::Font),
            Parameter::optional("small-caps?: bool", &Type::Bool),
            Parameter::optional("oblique?: bool", &Type::Bool),
        ],
        "Returns the vector glyph outlines at the left alphabetic baseline. Use inside a UI callback.",
    ),
    geometry(
        GeometryFunction::PathTransform,
        &[
            Parameter::with_type("path: string", &Type::String),
            Parameter::with_type("transform: transform2d", &Type::Transform2D),
            Parameter::optional("continuation?: bool", &Type::Bool),
        ],
        "Applies an affine transform to an SVG path. With continuation enabled, transforms absolute segments without adding a move to the start of the fragment.",
    ),
    geometry(
        GeometryFunction::PathArc,
        &[
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
            Parameter::with_type("start: float", &Type::Float),
            Parameter::with_type("end: float", &Type::Float),
            Parameter::with_type("clockwise: bool", &Type::Bool),
            Parameter::with_type("join: bool", &Type::Bool),
        ],
        "Builds a circular SVG arc. Angles use degrees. Join connects the current point to the arc.",
    ),
    geometry(
        GeometryFunction::PathTangentArc,
        &[
            Parameter::with_type("current: point2d", &Type::Point2D),
            Parameter::with_type("corner: point2d", &Type::Point2D),
            Parameter::with_type("next: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
        ],
        "Connects the current point through a corner with a circular tangent arc.",
    ),
    geometry(
        GeometryFunction::PathLastPoint,
        &[Parameter::with_type("path: string", &Type::String)],
        "Returns the current point of an SVG path. Close returns to the start of its subpath.",
    ),
    geometry(
        GeometryFunction::TextureRgbaBytes,
        &[Parameter::with_type(
            "image: texturedata2d",
            &Type::TextureData2D,
        )],
        "Creates an editable model over packed top-to-bottom straight-alpha RGBA8 bytes. Edits preserve the original texture snapshot.",
    ),
    geometry(
        GeometryFunction::TexturePixel,
        &[
            Parameter::with_type("image: texturedata2d", &Type::TextureData2D),
            Parameter::with_type("x: int", &Type::Int),
            Parameter::with_type("y: int", &Type::Int),
        ],
        "Reads a straight-alpha pixel, or transparent black outside the image.",
    ),
    geometry(
        GeometryFunction::TileCell,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("column: int", &Type::Int),
            Parameter::with_type("row: int", &Type::Int),
        ],
        "Reads the zero-based tile index at a grid coordinate. Empty, missing, and out-of-map cells return −1.",
    ),
    geometry(
        GeometryFunction::TileCellIndex,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("position: point2d", &Type::Point2D),
        ],
        "Converts map-local logical pixels to a row-major cell index, or −1 for empty or out-of-map cells.",
    ),
    geometry(
        GeometryFunction::TileVisibilityPath,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("source: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
            Parameter::with_type("blocking: [int]", &Type::IntList),
        ],
        "Build a closed SVG path for the part of a map visible from a point. Tiles in blocking cast shadows. The square query extent is clipped to the map. An opaque origin or a region exceeding 4096 cells or 128 cells on either side returns an empty path.",
    ),
    geometry(
        GeometryFunction::TileVisibleCells,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("source: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
            Parameter::with_type("blocking: [int]", &Type::IntList),
        ],
        "List cells visible within a map-local radius, in row-major order. A ray can reveal its first opaque cell. The source cell is included when valid. Query limits match visibility-path.",
    ),
    geometry(
        GeometryFunction::TileLineOfSight,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("source: point2d", &Type::Point2D),
            Parameter::with_type("target: point2d", &Type::Point2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
        ],
        "Test the exact segment between two map-local positions. Blocking or absent cells obstruct sight, including at diagonal seams. Both endpoints must be in clear cells.",
    ),
    geometry(
        GeometryFunction::TileFogTexture,
        &[
            Parameter::with_type("states: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("hidden: color", &Type::Color),
            Parameter::with_type("remembered: color", &Type::Color),
        ],
        "Create a fog texture with one texel per cell. State 0 uses the hidden color, 1 the remembered color and 2 is clear. Missing cells use the hidden color.",
    ),
    geometry(
        GeometryFunction::TileFindPath,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("diagonal?: bool", &Type::Bool),
            Parameter::optional("costs?: [int]", &Type::IntList),
        ],
        "Finds a minimum-cost route between row-major cell indices, including both endpoints. Diagonal movement is optional and requires both neighboring cells to be clear. Supply one positive cost multiplier per cell to weight the cost of entering it. Empty costs use unit weights. An invalid cost grid or unreachable goal returns an empty list.",
    ),
    geometry(
        GeometryFunction::TileFindLinkedPath,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::with_type("links: [int]", &Type::IntList),
            Parameter::optional("costs?: [int]", &Type::IntList),
            Parameter::optional("enter-goal?: bool", &Type::Bool),
        ],
        "Find a minimum-cost orthogonal route through forced, directed portals. Links contain one landing index per tile, or -1 for ordinary tiles. An empty links model has no portals. Each transit is encoded as entrance, -1, landing. Walking charges the entered tile and landing is free. Set enter-goal to use a goal that is itself a portal entrance. Invalid or unreachable routes return an empty list.",
    ),
    geometry(
        GeometryFunction::TileCheckStageRoute,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("links: [int]", &Type::IntList),
            Parameter::with_type("doors: [int]", &Type::IntList),
            Parameter::with_type("switches: [int]", &Type::IntList),
        ],
        "Check if a standard stage can reach the goal from its entry with all doors initially closed. Tiles use 0 for floor and 1 for wall. Links contain portal landing cells or -1 per tile. Doors lists door cell indices, and switches contains pairs of switch and door cells. Returns 1 for reachable, 0 for unreachable, -1 if the search budget is exhausted, and -2 for invalid input.",
    ),
    geometry(
        GeometryFunction::TileFindStageRoute,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("links: [int]", &Type::IntList),
            Parameter::with_type("doors: [int]", &Type::IntList),
            Parameter::with_type("switches: [int]", &Type::IntList),
        ],
        "Plan an orthogonal route that uses switches to open doors. Tiles use 0 for floor and 1 for wall. Links are portal landing indices or -1 per tile. Doors lists the currently closed door cells, and switches contains switch and door cell pairs for those doors. Each transit is written as entrance, -1, landing. Returns an empty list when no route is found within the search budget.",
    ),
    geometry(
        GeometryFunction::TileFlowField,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("goals: [int]", &Type::IntList),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("diagonal?: bool", &Type::Bool),
            Parameter::optional("costs?: [int]", &Type::IntList),
        ],
        "Build a shared minimum-cost next-cell field toward any walkable goal. Goals point to themselves. Blocked or unreachable cells use -1. Invalid or blocked goals are ignored. Positive costs weight entering a cell, and diagonal steps require both adjacent cells to be clear.",
    ),
    geometry(
        GeometryFunction::TilePlanTraffic,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("starts: [int]", &Type::IntList),
            Parameter::with_type("goals: [int]", &Type::IntList),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::with_type("horizon: int", &Type::Int),
            Parameter::optional("budget?: int", &Type::Int),
        ],
        "Plan simultaneous grid moves and waits for up to 16 actors with distinct starts and distinct goals. Horizon is 1–64 ticks. Result starts with 1 and one row of horizon+1 cells per actor on success, 0 if no plan fits the horizon, -1 if the search budget is exhausted, or -2 for invalid input. Routes avoid shared cells and opposing edge swaps.",
    ),
    geometry(
        GeometryFunction::TileReachCosts,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("budget: int", &Type::Int),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("costs?: [int]", &Type::IntList),
            Parameter::optional("occupied?: [int]", &Type::IntList),
        ],
        "Return the cheapest orthogonal movement cost from start to each row-major cell within budget. Start costs 0, and blocked, occupied or out-of-range cells use -1. Costs are positive weights per cell, or 1 for empty costs. Occupied lists blocked cell indices. Invalid inputs or an unavailable start return an empty list.",
    ),
    geometry(
        GeometryFunction::TileMoveBox,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("half-size: vector2d", &Type::Vector2D),
            Parameter::with_type("motion: vector2d", &Type::Vector2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("one-way?: [int]", &Type::IntList),
            Parameter::optional("ignored-platform-row?: int", &Type::Int),
            Parameter::optional("rise-right?: [int]", &Type::IntList),
            Parameter::optional("rise-left?: [int]", &Type::IntList),
        ],
        "Sweeps an axis-aligned box in local tile coordinates and returns its new center. One-way tiles stop descent from above. With slope IDs supplied, the box can walk along triangle surfaces. The slope rises to the right or left in Y-down coordinates. Blocking IDs remain solid on every face.",
    ),
    geometry(
        GeometryFunction::PlanNavigationTraffic3D,
        &[
            Parameter::new("points: [record]"),
            Parameter::new("links: [record]"),
            Parameter::with_type("starts: [int]", &Type::IntList),
            Parameter::with_type("goals: [int]", &Type::IntList),
            Parameter::with_type("horizon: int", &Type::Int),
            Parameter::with_type("spacing: float", &Type::Float),
            Parameter::optional("budget?: int", &Type::Int),
        ],
        "Plan simultaneous moves for up to 16 actors on 3D links. Each wait or traversal takes one slot. Linear motion must maintain positive center spacing. Returns 1 and one row of horizon + 1 nodes per actor, 0 if unreachable, -1 on search exhaustion or -2 for invalid input.",
    ),
    geometry(
        GeometryFunction::FindNavigationPath3D,
        &[
            Parameter::new("points: [record]"),
            Parameter::new("links: [record]"),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
        ],
        "Finds a minimum-cost path through authored 3D links. Points require position: point3d. Links require from-node and to-node indices, and may set enabled, two-way and a nonnegative penalty. Returns both endpoints or an empty list.",
    ),
    geometry(
        GeometryFunction::NearestReachableWaypoint3D,
        &[
            Parameter::new("points: [record]"),
            Parameter::new("links: [record]"),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("target: point3d", &Type::Point3D),
            Parameter::with_type("max-distance: float", &Type::Float),
        ],
        "Finds the closest waypoint to a world-space target that is reachable from start. Limits the projection to max-distance and returns −1 when no waypoint qualifies. Ties use the lowest waypoint index.",
    ),
    geometry(
        GeometryFunction::TileContactCell,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("half-size: vector2d", &Type::Vector2D),
            Parameter::with_type("face: vector2d", &Type::Vector2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("one-way?: [int]", &Type::IntList),
            Parameter::optional("ignored-platform-row?: int", &Type::Int),
            Parameter::optional("rise-right?: [int]", &Type::IntList),
            Parameter::optional("rise-left?: [int]", &Type::IntList),
        ],
        "Returns a cell touching the selected cardinal face, or −1. A downward face detects sloped ground and one-way top surfaces. Solid contact takes priority and the optional ignored row only affects one-way surfaces.",
    ),
    geometry(
        GeometryFunction::TileBoxClear,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("half-size: vector2d", &Type::Vector2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("rise-right?: [int]", &Type::IntList),
            Parameter::optional("rise-left?: [int]", &Type::IntList),
        ],
        "Checks a box footprint against solid tiles and slopes. Touching a face is allowed. Empty and out-of-map cells are passable.",
    ),
    geometry(
        GeometryFunction::TextureRgba8,
        &[
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
            Parameter::with_type("pixels: [int]", &Type::IntList),
        ],
        "Prepares top-to-bottom RGBA8 pixels as a texture snapshot. Pass exactly width × height × 4 bytes, each in 0..255, with the total byte count fitting in a signed 32-bit integer. Invalid data returns an invalid texture with width and height 0. Pixel model edits produce a new snapshot. Material maps and shader input textures support sides up to 4096.",
    ),
    geometry(
        GeometryFunction::PrepareInstanceTable3D,
        &[Parameter::new("rows: [record]")],
        "Creates an immutable instancetable3d from model rows. Fields are optional: position (point3d), scale and rotation (vector3d), color, and data-x through data-w (float). Bind the table to one or more scene model rows. Rotation uses degrees with X pitch, Y yaw and Z roll.",
    ),
    geometry(
        GeometryFunction::RandomInstanceTable3D,
        &[Parameter::new("settings: record")],
        "Creates a seeded instancetable3d from the same settings as random-instances. Count must be an int. Bounds, grid spacing, tint and custom channels are sampled by index. A disabled generator returns an unloaded table.",
    ),
    geometry(
        GeometryFunction::Hit3D,
        ORBIT_HIT,
        "Returns the nearest visible surface along the pointer ray from the orbit camera. Read valid before using object-id, world and local position, normals, distance, or UV.",
    ),
    geometry(
        GeometryFunction::HitCamera3D,
        CAMERA_HIT,
        "Returns the nearest triangle, point or line under a logical-pixel position using the named camera and its clip planes.",
    ),
    geometry(
        GeometryFunction::RayHit3D,
        WORLD_RAY,
        "Traces a world-space ray with a nonzero direction up to max-distance world units. Returns a hit3d value with valid false when the ray misses.",
    ),
    geometry(
        GeometryFunction::HitAll3D,
        ORBIT_HIT,
        "Returns front-to-back hits along the pointer ray, preserving each imported glTF instance.",
    ),
    geometry(
        GeometryFunction::HitAllCamera3D,
        CAMERA_HIT,
        "Returns front-to-back hits under a pointer using a named camera. This includes points and lines at their rendered size, distinct instances and camera clipping.",
    ),
    geometry(
        GeometryFunction::RayHitAll3D,
        WORLD_RAY,
        "Returns front-to-back hits along a world-space ray, including distinct instances behind other surfaces.",
    ),
    geometry(
        GeometryFunction::HitRow3D,
        &restrict_pick::<8>(ORBIT_HIT, &[HIT_ROW]),
        "Returns the hit on a single scene row at a local logical-pixel point using the orbit camera. Rows outside the model or excluded by picking and clip planes return a miss.",
    ),
    geometry(
        GeometryFunction::HitRowCamera3D,
        &restrict_pick::<6>(CAMERA_HIT, &[HIT_ROW]),
        "Returns the hit on a single scene row under a pointer using the named camera.",
    ),
    geometry(
        GeometryFunction::RayHitRow3D,
        &restrict_pick::<6>(WORLD_RAY, &[HIT_ROW]),
        "Traces a world ray against the selected scene row, up to the given maximum distance.",
    ),
    geometry(
        GeometryFunction::HitInstance3D,
        &restrict_pick::<10>(ORBIT_HIT, HIT_INSTANCE),
        "Picks one glTF instance under a pointer using the orbit camera. Pass row-index, mesh-node-index and instance-index from a hit3d value.",
    ),
    geometry(
        GeometryFunction::HitInstanceCamera3D,
        &restrict_pick::<8>(CAMERA_HIT, HIT_INSTANCE),
        "Picks one glTF instance under a pointer using a named camera and its clip planes. All three address indices are zero-based.",
    ),
    geometry(
        GeometryFunction::RayHitInstance3D,
        &restrict_pick::<8>(WORLD_RAY, HIT_INSTANCE),
        "Traces a world ray against the glTF instance identified by row, source node and instance indices. Other geometry is skipped.",
    ),
    geometry(
        GeometryFunction::HitSubset3D,
        &restrict_pick::<8>(ORBIT_HIT, &[HIT_ROWS]),
        "Returns front-to-back pointer hits for the selected scene rows. The rows can come from pick-in-rect.",
    ),
    geometry(
        GeometryFunction::HitSubsetCamera3D,
        &restrict_pick::<6>(CAMERA_HIT, &[HIT_ROWS]),
        "Returns front-to-back pointer hits for the selected rows using the named camera.",
    ),
    geometry(
        GeometryFunction::RayHitSubset3D,
        &restrict_pick::<6>(WORLD_RAY, &[HIT_ROWS]),
        "Returns front-to-back hits along a world ray, restricted to the selected rows.",
    ),
    geometry(
        GeometryFunction::PickInRect3D,
        ORBIT_RECT,
        "Returns the zero-based scene row indices of pickable models intersecting a logical-pixel view rectangle. Uses the orbit camera and includes obscured models.",
    ),
    geometry(
        GeometryFunction::PickInRectCamera3D,
        CAMERA_RECT,
        "Returns scene row indices selected by a logical-pixel rectangle with the named camera. Respects camera clipping, letterboxing, and the layer mask.",
    ),
    geometry(
        GeometryFunction::ClosestPoint3D,
        WORLD_CLOSEST_POINT,
        "Finds the nearest point on a pickable posed triangle within a world-space radius. Read valid before using position, distance, object-id, normals or UV.",
    ),
    geometry(
        GeometryFunction::ClosestPointOn3D,
        WORLD_CLOSEST_POINT_ON,
        "Finds the nearest surface on pickable models with the specified object ID, within a world-space radius.",
    ),
    geometry(
        GeometryFunction::SphereCast3D,
        WORLD_SPHERE_CAST,
        "Sweeps a world-space sphere along a nonzero direction and returns the first contact. Distance is center travel; position is the contact on the collider.",
    ),
    geometry(
        GeometryFunction::SphereOverlap3D,
        WORLD_SPHERE_OVERLAP,
        "Returns one contact for each authored collider overlapping a world-space sphere, in model row order.",
    ),
    geometry(
        GeometryFunction::SphereSlide3D,
        WORLD_SPHERE_SLIDE,
        "Moves a world-space sphere, clips remaining displacement against blocking contacts, and returns its new center.",
    ),
    geometry(
        GeometryFunction::SphereWalk3D,
        WORLD_SPHERE_WALK,
        "Resolves a world-space sphere while walking. Limits uphill slopes in degrees, steps when grounded, and follows nearby walkable ground.",
    ),
    geometry(
        GeometryFunction::CapsuleCast3D,
        WORLD_CAPSULE_CAST,
        "Sweeps a upright world-space capsule along a nonzero direction and returns the first contact. Distance is center travel; position is the contact on the collider.",
    ),
    geometry(
        GeometryFunction::CapsuleSupports3D,
        WORLD_CAPSULE_SUPPORTS,
        "Finds standable capsule centers below an origin, highest first, including under decks. Each hit's distance measures the downward displacement to the standing center.",
    ),
    geometry(
        GeometryFunction::CapsuleOverlap3D,
        WORLD_CAPSULE_OVERLAP,
        "Returns one contact for each authored collider overlapping a upright world-space capsule, in model row order.",
    ),
    geometry(
        GeometryFunction::CapsuleTriggerOverlap3D,
        WORLD_CAPSULE_OVERLAP,
        "Returns non-blocking trigger volumes overlapping a vertical capsule.",
    ),
    geometry(
        GeometryFunction::CapsuleTriggerCrossings3D,
        WORLD_TRIGGER_PATH,
        "Reports both entries and exits along a straight capsule movement in travel order. Use each hit's entering field to distinguish the events.",
    ),
    geometry(
        GeometryFunction::CapsuleWalkResult3D,
        WORLD_CAPSULE_WALK,
        "Resolves one capsule walk. Returns the final position, grounded state, wall and ceiling flags, and ordered trigger crossings.",
    ),
    geometry(
        GeometryFunction::CapsuleWalkWithContacts3D,
        WORLD_CAPSULE_WALK,
        "Resolves one capsule walk with ordered blocking hits in contacts and the final ground contact in support. A stationary query can identify the supporting body.",
    ),
    geometry(
        GeometryFunction::CapsuleSlide3D,
        WORLD_CAPSULE_SLIDE,
        "Moves a upright world-space capsule, clips remaining displacement against blocking contacts, and returns its new center.",
    ),
    geometry(
        GeometryFunction::CapsuleWalk3D,
        WORLD_CAPSULE_WALK,
        "Resolves a upright world-space capsule while walking. Limits uphill slopes in degrees, steps when grounded, and follows nearby walkable ground.",
    ),
    geometry(
        GeometryFunction::Project3D,
        &[
            ORBIT_VIEW[0],
            ORBIT_VIEW[1],
            ORBIT_VIEW[2],
            ORBIT_VIEW[3],
            WORLD_POINT,
        ],
        "Maps a world point into logical pixels using the orbit camera. The result has point, depth, valid, and inside fields.",
    ),
    geometry(
        GeometryFunction::ProjectCamera3D,
        &[NAMED_VIEW[0], NAMED_VIEW[1], NAMED_VIEW[2], WORLD_POINT],
        "Maps a world point into logical pixels using a named scene camera. The result has point, depth, valid, and inside fields.",
    ),
    geometry(
        GeometryFunction::Unproject3D,
        &[
            ORBIT_VIEW[0],
            ORBIT_VIEW[1],
            ORBIT_VIEW[2],
            ORBIT_VIEW[3],
            POINTER,
            VIEW_DEPTH,
            WORLD_FALLBACK,
        ],
        "Maps a logical-pixel point at a positive forward-axis depth into world space. Returns fallback for an invalid viewport, point, or depth.",
    ),
    geometry(
        GeometryFunction::UnprojectCamera3D,
        &[
            NAMED_VIEW[0],
            NAMED_VIEW[1],
            NAMED_VIEW[2],
            POINTER,
            VIEW_DEPTH,
            WORLD_FALLBACK,
        ],
        "Maps a logical-pixel point at a positive forward-axis depth into world space using a named camera. Returns fallback if the camera or input is invalid.",
    ),
    geometry(
        GeometryFunction::MapPosition3D,
        &[
            SCENE_ENDPOINTS[0],
            SCENE_ENDPOINTS[1],
            SCENE_ENDPOINTS[2],
            Parameter::with_type("position: point3d", &Type::Point3D),
            WORLD_FALLBACK,
        ],
        "Converts a position between scene node IDs, including inherited scale and pivots. An empty ID denotes world space. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::MapDirection3D,
        &[
            SCENE_ENDPOINTS[0],
            SCENE_ENDPOINTS[1],
            SCENE_ENDPOINTS[2],
            Parameter::with_type("direction: vector3d", &Type::Vector3D),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Converts a direction between scene node IDs using inherited rotations and preserving length. An empty ID denotes world space. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::MapVector3D,
        &[
            SCENE_ENDPOINTS[0],
            SCENE_ENDPOINTS[1],
            SCENE_ENDPOINTS[2],
            Parameter::with_type("vector: vector3d", &Type::Vector3D),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Maps a displacement through the full affine basis, including inherited nonuniform scale, reflections and shear. An empty endpoint is world space. Accepts unique node names and stable references.",
    ),
    geometry(
        GeometryFunction::NodePosition3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            WORLD_FALLBACK,
        ],
        "Returns the world position of the node's local origin, including its pivot. Accepts a unique name or stable reference. Returns fallback if the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::NodeOrientation3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            Parameter::with_type("fallback: quaternion3d", &Type::Quaternion3D),
        ],
        "Returns the inherited world rotation used by map-direction. Accepts a unique name or stable reference. Returns fallback if the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::NodeScale3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Returns the lengths of the three world basis vectors. Use map-vector to retain reflection and shear. Returns fallback if the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::PathLength3D,
        &SCENE_PATH,
        "Returns the world-space length of a visible Path3D given its scene ID or stable node reference. Returns zero when the path is unavailable or degenerate.",
    ),
    geometry(
        GeometryFunction::PathPosition3D,
        &[SCENE_PATH[0], SCENE_PATH[1], PATH_PROGRESS, WORLD_FALLBACK],
        "Samples a visible Path3D in world space by normalized distance. Open paths clamp progress and closed paths wrap. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::PathTangent3D,
        &[
            SCENE_PATH[0],
            SCENE_PATH[1],
            PATH_PROGRESS,
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Returns the world-space unit tangent at a normalized distance along a visible Path3D. Accepts scene IDs and stable node references. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::SliceInstanceTable3D,
        &[
            Parameter::with_type("table: instancetable3d", &Type::InstanceTable3D),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("count: int", &Type::Int),
        ],
        "Takes a window of an instance table without copying placements. Start is a zero-based index in the input table and is clamped to its bounds. A negative count takes all remaining rows. Overlapping windows preserve source instance indices and Repeater3D delegate identities.",
    ),
    geometry(
        GeometryFunction::TableInstance3D,
        &[
            Parameter::with_type("table: instancetable3d", &Type::InstanceTable3D),
            Parameter::with_type("index: int", &Type::Int),
        ],
        "Reads a zero-based row in the current table window, keeping its original source instance-index. Returns origin, affine axes, color and data-x through data-w. An unloaded table or an index outside the table returns valid: false.",
    ),
    geometry(
        GeometryFunction::SceneInstance3D,
        &INSTANCE_QUERY,
        "Reads the resolved primary instance by the three source indices from a hit. Use -1 for a missing mesh node or instance-table index. Returns an immutable instance3d with valid, color, origin, world axes and data-x through data-w.",
    ),
    geometry(
        GeometryFunction::SceneInstanceCamera3D,
        &INSTANCE_CAMERA_QUERY,
        "Reads an instance using the LOD selected by a named camera, regardless of viewport culling. An invalid camera or address yields valid: false.",
    ),
    geometry(
        GeometryFunction::SceneInstanceOrbit3D,
        &INSTANCE_ORBIT_QUERY,
        "Reads an instance using the LOD selected by the orbit camera and viewport size.",
    ),
    geometry(
        GeometryFunction::Pick3D,
        ORBIT_HIT,
        "Uses the SceneView3D camera and local logical coordinates to return the nearest visible object ID, or an empty string. Parent transforms, pivots, and inherited visibility are shared with drawing.",
    ),
    geometry(
        GeometryFunction::PickCamera3D,
        CAMERA_HIT,
        "Picks the nearest visible object inside the named camera's clip planes. The camera ID, hierarchy and projection are the same as SceneView3D.camera.",
    ),
    geometry(
        GeometryFunction::Point,
        XY,
        "Creates a point in logical pixels.",
    ),
    geometry(
        GeometryFunction::Vector,
        XY,
        "Creates a displacement in logical pixels.",
    ),
    geometry(
        GeometryFunction::IdentityTransform3D,
        &[],
        "Returns the identity affine transform in scene units.",
    ),
    geometry(
        GeometryFunction::BasisTransform3D,
        &[
            Parameter::with_type("origin: point3d", &Type::Point3D),
            Parameter::with_type("basis-x: vector3d", &Type::Vector3D),
            Parameter::with_type("basis-y: vector3d", &Type::Vector3D),
            Parameter::with_type("basis-z: vector3d", &Type::Vector3D),
        ],
        "Constructs an affine map from the origin and three linear columns, including signed scale and shear.",
    ),
    geometry(
        GeometryFunction::TrsTransform3D,
        &[
            Parameter::with_type("position: point3d", &Type::Point3D),
            Parameter::with_type("orientation: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("scale: vector3d", &Type::Vector3D),
        ],
        "Constructs a transform that applies scale, orientation, and translation in that order.",
    ),
    geometry(
        GeometryFunction::ComposeTransform3D,
        &[
            Parameter::with_type("first: transform3d", &Type::Transform3D),
            Parameter::with_type("second: transform3d", &Type::Transform3D),
        ],
        "Applies first, then second, retaining the complete affine basis.",
    ),
    geometry(
        GeometryFunction::InverseTransform3D,
        &[TRANSFORM_3D, TRANSFORM_3D_FALLBACK],
        "Returns the inverse affine transform, or fallback if its inverse is unavailable.",
    ),
    geometry(
        GeometryFunction::InvertibleTransform3D,
        &[TRANSFORM_3D],
        "Tests whether this affine transform has a finite inverse.",
    ),
    geometry(
        GeometryFunction::DeterminantTransform3D,
        &[TRANSFORM_3D],
        "Returns the signed determinant of the linear part.",
    ),
    geometry(
        GeometryFunction::MapPointTransform3D,
        &[
            TRANSFORM_3D,
            Parameter::with_type("point: point3d", &Type::Point3D),
        ],
        "Maps a point by the affine transform.",
    ),
    geometry(
        GeometryFunction::MapVectorTransform3D,
        &[
            TRANSFORM_3D,
            Parameter::with_type("vector: vector3d", &Type::Vector3D),
        ],
        "Maps a displacement by the linear basis.",
    ),
    geometry(
        GeometryFunction::MapNormalTransform3D,
        &[
            TRANSFORM_3D,
            Parameter::with_type("normal: vector3d", &Type::Vector3D),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Maps a normal by the inverse transpose, normalizes it, and uses fallback if the result is undefined.",
    ),
    geometry(
        GeometryFunction::NodeTransform3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            TRANSFORM_3D_FALLBACK,
        ],
        "Returns the full affine world transform of a named node or stable reference. Uses fallback when the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::Identity,
        &[],
        "Returns the identity transform.",
    ),
    geometry(
        GeometryFunction::Translation,
        XY,
        "Moves points by a logical-pixel offset.",
    ),
    geometry(
        GeometryFunction::Rotation,
        &[Parameter::with_type("degrees: float", &Type::Float)],
        "Rotates clockwise by the given angle in degrees.",
    ),
    geometry(
        GeometryFunction::Scale,
        &[
            Parameter::with_type("x: float", &Type::Float),
            Parameter::with_type("y: float", &Type::Float),
        ],
        "Scales the two axes independently.",
    ),
    geometry(
        GeometryFunction::Compose,
        &[
            Parameter::with_type("first: transform2d", &Type::Transform2D),
            Parameter::with_type("second: transform2d", &Type::Transform2D),
        ],
        "Applies the first transform and then the second.",
    ),
    geometry(
        GeometryFunction::Around,
        &[TRANSFORM, POINT],
        "Applies a transform around a point in local coordinates.",
    ),
    geometry(
        GeometryFunction::MapPoint,
        &[TRANSFORM, POINT],
        "Maps a point including translation.",
    ),
    geometry(
        GeometryFunction::Inverse2D,
        &[TRANSFORM],
        "Returns the inverse affine map, or the identity for a singular or non-finite map.",
    ),
    geometry(
        GeometryFunction::IsInvertible2D,
        &[TRANSFORM],
        "Returns whether the affine map has a finite inverse.",
    ),
    geometry(
        GeometryFunction::IsNonsingular2D,
        &[TRANSFORM],
        "Returns whether a finite affine map preserves both dimensions, even when its inverse matrix would overflow.",
    ),
    geometry(
        GeometryFunction::UnmapDirection2D,
        &[TRANSFORM, VECTOR],
        "Returns a unit local direction for a displacement, including when the local magnitude would overflow. A zero displacement stays zero.",
    ),
    geometry(
        GeometryFunction::MapVector,
        &[TRANSFORM, VECTOR],
        "Maps a displacement by the linear part.",
    ),
    math(
        MathFunction::Min,
        &[Parameter::new("left: T"), Parameter::new("right: T")],
        "T",
        "Returns the smaller value. T can be int, float, length or percent. Int and float may be mixed.",
    ),
    math(
        MathFunction::Max,
        &[Parameter::new("left: T"), Parameter::new("right: T")],
        "T",
        "Returns the larger value. T can be int, float, length or percent. Int and float may be mixed.",
    ),
    math(
        MathFunction::Clamp,
        &[
            Parameter::new("value: T"),
            Parameter::new("min: T"),
            Parameter::new("max: T"),
        ],
        "T",
        "Limits a value to the interval formed by the bounds. Reversed bounds are swapped. Supports int, float, length and percent.",
    ),
    math(
        MathFunction::Abs,
        &[Parameter::new("value: T")],
        "T",
        "Returns the magnitude, preserving the unit. The most negative integer saturates to the largest integer.",
    ),
    math(
        MathFunction::Floor,
        &[Parameter::new("value: int | float")],
        "int",
        "Rounds down to an integer. Values outside the integer range saturate.",
    ),
    math(
        MathFunction::Ceil,
        &[Parameter::new("value: int | float")],
        "int",
        "Rounds up to an integer. Values outside the integer range saturate.",
    ),
    math(
        MathFunction::Mod,
        &[Parameter::new("value: T"), Parameter::new("divisor: T")],
        "T",
        "Returns the Euclidean remainder. T can be int, float, length or percent. For a zero divisor, returns 0 for integers and NaN otherwise.",
    ),
    math(
        MathFunction::BitAnd,
        &[
            Parameter::with_type("left: int", &Type::Int),
            Parameter::with_type("right: int", &Type::Int),
        ],
        "int",
        "Intersects the bits of two signed 64-bit integers.",
    ),
    math(
        MathFunction::BitOr,
        &[
            Parameter::with_type("left: int", &Type::Int),
            Parameter::with_type("right: int", &Type::Int),
        ],
        "int",
        "Combines the bits of two signed 64-bit integers.",
    ),
    math(
        MathFunction::Sign,
        &[NUMBER],
        "float",
        "Returns -1 for negative values, 1 for positive values, and 0 for either signed zero.",
    ),
    math(
        MathFunction::Sqrt,
        &[NUMBER],
        "float",
        "Returns the square root.",
    ),
    math(
        MathFunction::Pow,
        &[
            Parameter::with_type("base: float", &Type::Float),
            Parameter::with_type("exponent: float", &Type::Float),
        ],
        "float",
        "Raises the base to the exponent.",
    ),
    math(
        MathFunction::Exp,
        &[NUMBER],
        "float",
        "Raises e to the given power.",
    ),
    math(
        MathFunction::Ln,
        &[NUMBER],
        "float",
        "Returns the natural logarithm.",
    ),
    math(
        MathFunction::Log,
        &[NUMBER, Parameter::with_type("base: float", &Type::Float)],
        "float",
        "Returns the logarithm in the given base.",
    ),
    math(
        MathFunction::Sin,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Returns the sine of an angle in radians.",
    ),
    math(
        MathFunction::Cos,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Returns the cosine of an angle in radians.",
    ),
    math(
        MathFunction::Tan,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Returns the tangent of an angle in radians.",
    ),
    math(
        MathFunction::Asin,
        &[NUMBER],
        "float",
        "Returns the inverse sine in radians.",
    ),
    math(
        MathFunction::Acos,
        &[NUMBER],
        "float",
        "Returns the inverse cosine in radians.",
    ),
    math(
        MathFunction::Atan,
        &[NUMBER],
        "float",
        "Returns the inverse tangent in radians.",
    ),
    math(
        MathFunction::Atan2,
        &[
            Parameter::with_type("y: float", &Type::Float),
            Parameter::with_type("x: float", &Type::Float),
        ],
        "float",
        "Returns the angle from the positive x axis to (x, y), in radians.",
    ),
    math(
        MathFunction::Hypot,
        &[
            Parameter::with_type("x: float", &Type::Float),
            Parameter::with_type("y: float", &Type::Float),
        ],
        "float",
        "Returns the length of the hypotenuse.",
    ),
    math(
        MathFunction::ToRadians,
        &[Parameter::with_type("degrees: float", &Type::Float)],
        "float",
        "Converts degrees to radians.",
    ),
    math(
        MathFunction::ToDegrees,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Converts radians to degrees.",
    ),
    math(
        MathFunction::IsFinite,
        &[NUMBER],
        "bool",
        "Returns true for finite numbers, excluding infinities and NaN.",
    ),
    string(
        StringFunction::Trim,
        &[TEXT],
        "string",
        "Removes leading and trailing Unicode whitespace.",
    ),
    string(
        StringFunction::IsEmpty,
        &[TEXT],
        "bool",
        "Returns true if the string contains no characters.",
    ),
    string(
        StringFunction::Contains,
        &[
            TEXT,
            Parameter::with_type("substring: string", &crate::ast::Type::String),
        ],
        "bool",
        "Checks for a case-sensitive substring.",
    ),
    string(
        StringFunction::StartsWith,
        &[
            TEXT,
            Parameter::with_type("prefix: string", &crate::ast::Type::String),
        ],
        "bool",
        "Checks for a case-sensitive prefix.",
    ),
    string(
        StringFunction::CharacterCount,
        &[TEXT],
        "int",
        "Counts Unicode grapheme clusters, including combined emoji and letters with combining marks.",
    ),
    string(
        StringFunction::EndsWith,
        &[TEXT, Parameter::with_type("suffix: string", &Type::String)],
        "bool",
        "Checks for a case-sensitive suffix.",
    ),
    string(
        StringFunction::ReplaceAll,
        &[
            TEXT,
            Parameter::with_type("from: string", &Type::String),
            Parameter::with_type("to: string", &Type::String),
        ],
        "string",
        "Replaces every non-overlapping occurrence of from with to.",
    ),
    string(
        StringFunction::Split,
        &[
            TEXT,
            Parameter::with_type("separator: string", &Type::String),
        ],
        "[string]",
        "Splits on a literal separator, preserving empty fields. An empty separator returns the original text as one field.",
    ),
    string(
        StringFunction::Join,
        &[
            Parameter::with_type("fields: [string]", &Type::StringList),
            Parameter::with_type("separator: string", &Type::String),
        ],
        "string",
        "Concatenates the fields with the separator between them. Bindings update when the fields change.",
    ),
    string(
        StringFunction::Lowercase,
        &[TEXT],
        "string",
        "Converts to Unicode lowercase.",
    ),
    string(
        StringFunction::Uppercase,
        &[TEXT],
        "string",
        "Converts to Unicode uppercase.",
    ),
    string(
        StringFunction::IsInt,
        &[TEXT],
        "bool",
        "Checks whether the trimmed string is an integer within the XR int range.",
    ),
    string(
        StringFunction::IsFloat,
        &[TEXT],
        "bool",
        "Checks whether the trimmed string is a finite number using a dot as decimal separator.",
    ),
    string(
        StringFunction::ToInt,
        &[TEXT, Parameter::with_type("fallback: int", &Type::Int)],
        "int",
        "Parses a signed integer or returns the provided fallback.",
    ),
    string(
        StringFunction::ToFloat,
        &[TEXT, Parameter::with_type("fallback: float", &Type::Float)],
        "float",
        "Parses a finite number using a dot as decimal separator or returns the provided fallback.",
    ),
    Function {
        namespace: "Model",
        member: "count",
        kind: FunctionKind::ModelCount,
        parameters: &[MODEL],
        result: Some("int"),
        documentation: "Returns the number of rows. Bindings update when rows are inserted or removed.",
    },
    Function {
        namespace: "Model",
        member: "is-empty",
        kind: FunctionKind::ModelIsEmpty,
        parameters: &[MODEL],
        result: Some("bool"),
        documentation: "Returns true when the model has no rows.",
    },
    Function {
        namespace: "Model",
        member: "at",
        kind: FunctionKind::ModelAt,
        parameters: &[
            MODEL,
            Parameter::with_type("index: int", &Type::Int),
            Parameter::new("fallback: Row"),
        ],
        result: Some("Row"),
        documentation: "Reads a zero-based row. Evaluates the fallback only if the row does not exist.",
    },
    Function {
        namespace: "Model",
        member: "sum-prefix",
        kind: FunctionKind::ModelSumPrefix,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("end: int", &Type::Int),
            Parameter::with_type("sign: int", &Type::Int),
        ],
        result: Some("float"),
        documentation: "Sums a constant numeric field before the exclusive end index. Sign 0 includes all finite values, positive includes positive values, and negative includes negative values. Use rows[].field to sum a nested model.",
    },
    Function {
        namespace: "Model",
        member: "min-field",
        kind: FunctionKind::ModelMinField,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("fallback: float", &Type::Float),
        ],
        result: Some("float"),
        documentation: "Returns the smallest finite numeric field, or the fallback. Use rows[].field for nested values or rows[] for nested row counts.",
    },
    Function {
        namespace: "Model",
        member: "max-field",
        kind: FunctionKind::ModelMaxField,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("fallback: float", &Type::Float),
        ],
        result: Some("float"),
        documentation: "Returns the largest finite numeric field, or the fallback. Use rows[].field for nested values or rows[] for nested row counts.",
    },
    Function {
        namespace: "Model",
        member: "nearest-index",
        kind: FunctionKind::ModelNearestIndex,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("target: float", &Type::Float),
        ],
        result: Some("int"),
        documentation: "Returns the first row nearest to the given finite numeric value, or -1.",
    },
    Function {
        namespace: "Model",
        member: "index-of",
        kind: FunctionKind::ModelIndexOf,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("key: string", &Type::String),
        ],
        result: Some("int"),
        documentation: "Returns the first row whose string field exactly matches the key, or -1.",
    },
    Function {
        namespace: "Model",
        member: "filter",
        kind: FunctionKind::ModelFilter,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            TEXT,
        ],
        result: Some("[Row]"),
        documentation: "Projects a record model using a case-insensitive text search on a constant string field path. Preserves row keys.",
    },
    Function {
        namespace: "Model",
        member: "lookup",
        kind: FunctionKind::ModelLookup,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("key: string", &Type::String),
        ],
        result: Some("[Row]"),
        documentation: "Looks up an exact string key on a constant field path. Preserves source order and row keys.",
    },
    Function {
        namespace: "Model",
        member: "sort-by",
        kind: FunctionKind::ModelSortBy,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("descending: bool", &Type::Bool),
        ],
        result: Some("[Row]"),
        documentation: "Returns a read-only sorted projection of a record model by a constant int or string field path. Preserves row keys.",
    },
    model_edit(
        ModelEditKind::Append,
        &[WRITABLE_MODEL, MODEL_ROW],
        "Appends one typed row to a writable model. Existing rows keep their identities.",
    ),
    model_edit(
        ModelEditKind::Insert,
        &[WRITABLE_MODEL, MODEL_INDEX, MODEL_ROW],
        "Inserts a typed row before a zero-based index. The model length is a valid insertion index.",
    ),
    model_edit(
        ModelEditKind::Set,
        &[WRITABLE_MODEL, MODEL_INDEX, MODEL_ROW],
        "Replaces one row's data and keeps its identity.",
    ),
    model_edit(
        ModelEditKind::Remove,
        &[WRITABLE_MODEL, MODEL_INDEX],
        "Removes one row at a zero-based index. Other rows keep their identities.",
    ),
    model_edit(
        ModelEditKind::Move,
        &[
            WRITABLE_MODEL,
            Parameter::with_type("from: int", &Type::Int),
            Parameter::with_type("to: int", &Type::Int),
        ],
        "Moves one row to its final index while preserving its identity.",
    ),
    model_edit(
        ModelEditKind::Clear,
        &[WRITABLE_MODEL],
        "Removes all rows from the existing model in one operation.",
    ),
    color(
        ColorFunction::Rgb,
        RGB,
        "Creates an opaque color. Channels are clamped to 0–255.",
    ),
    color(
        ColorFunction::Rgba,
        RGBA,
        "Creates a color with a clamped opacity between 0 and 1.",
    ),
    color(
        ColorFunction::WithAlpha,
        &[COLOR, OPACITY],
        "Returns the color with its opacity replaced.",
    ),
    color(
        ColorFunction::Mix,
        &[
            COLOR,
            Parameter::with_type("other: color", &Type::Color),
            Parameter::with_type("amount: float", &Type::Float),
        ],
        "Interpolates RGBA channels from color to other. Amount is clamped to 0–1.",
    ),
    Function {
        namespace: "Dates",
        member: "is-valid",
        kind: FunctionKind::DateIsValid,
        parameters: &[DATE],
        result: Some("bool"),
        documentation: "Checks whether a date exists in the Gregorian calendar, with years from 1 to 9999.",
    },
    Function {
        namespace: "Dates",
        member: "add-days",
        kind: FunctionKind::DateAddDays,
        parameters: &[
            DATE,
            Parameter::with_type("days: int", &Type::Int),
            DATE_FALLBACK,
        ],
        result: Some("Date"),
        documentation: "Adds signed calendar days. Evaluates the fallback only when the input is invalid or the result is outside the supported years.",
    },
    Function {
        namespace: "Dates",
        member: "add-months",
        kind: FunctionKind::DateAddMonths,
        parameters: &[
            DATE,
            Parameter::with_type("months: int", &Type::Int),
            DATE_FALLBACK,
        ],
        result: Some("Date"),
        documentation: "Adds signed calendar months. Clamps the day to the end of the target month. Evaluates the fallback only when the input is invalid or the result is outside the supported years.",
    },
    Function {
        namespace: "Dates",
        member: "weekday",
        kind: FunctionKind::DateWeekday,
        parameters: &[DATE],
        result: Some("int"),
        documentation: "Returns the ISO weekday, Monday (1) through Sunday (7), or 0 for an invalid date.",
    },
    Function {
        namespace: "Dates",
        member: "parse-iso",
        kind: FunctionKind::DateParseIso,
        parameters: &[
            Parameter::with_type("text: string", &Type::String),
            DATE_FALLBACK,
        ],
        result: Some("Date"),
        documentation: "Parses an ASCII YYYY-MM-DD Gregorian date. Evaluates the fallback only for invalid or incomplete input.",
    },
    Function {
        namespace: "Dates",
        member: "is-selectable",
        kind: FunctionKind::DateIsSelectable,
        parameters: &[
            DATE,
            Parameter::with_type("minimum: Date", &Type::Date),
            Parameter::with_type("maximum: Date", &Type::Date),
            Parameter::with_type("disabled-weekdays: [int]", &Type::IntList),
            Parameter::with_type("disabled-dates: [Date]", &Type::DateList),
        ],
        result: Some("bool"),
        documentation: "Tests the date against the same bounds, disabled weekdays, and disabled dates used by Calendar and DatePickerPopup.",
    },
    Function {
        namespace: "Dates",
        member: "months",
        kind: FunctionKind::DateMonths,
        parameters: &[
            Parameter::with_type("from: Date", &Type::Date),
            Parameter::with_type("to: Date", &Type::Date),
        ],
        result: Some("[Date]"),
        documentation: "Returns the first day of each month intersecting the inclusive date range. Invalid or reversed ranges return an empty model.",
    },
    Function {
        namespace: "Dates",
        member: "month-index",
        kind: FunctionKind::DateMonthIndex,
        parameters: &[
            Parameter::with_type("from: Date", &Type::Date),
            Parameter::with_type("to: Date", &Type::Date),
            DATE,
        ],
        result: Some("int"),
        documentation: "Returns the zero-based index of the date's month in Dates.months(from, to), or -1 when the month or date is invalid.",
    },
    Function {
        namespace: "Times",
        member: "parse-iso",
        kind: FunctionKind::TimeParseIso,
        parameters: &[
            Parameter::with_type("text: string", &Type::String),
            Parameter::with_type("fallback: Time", &Type::Time),
        ],
        result: Some("Time"),
        documentation: "Parses ASCII HH:mm or HH:mm:ss. Omitted seconds are zero. Invalid input evaluates the fallback.",
    },
    Function {
        namespace: "Times",
        member: "is-valid-iso",
        kind: FunctionKind::TimeIsValidIso,
        parameters: &[Parameter::with_type("text: string", &Type::String)],
        result: Some("bool"),
        documentation: "Checks that an ASCII HH:mm or HH:mm:ss string represents a time of day.",
    },
    Function {
        namespace: "Times",
        member: "format-iso",
        kind: FunctionKind::TimeFormatIso,
        parameters: &[
            Parameter::with_type("time: Time", &Type::Time),
            Parameter::with_type("show-seconds: bool", &Type::Bool),
        ],
        result: Some("string"),
        documentation: "Formats a time as zero-padded HH:mm or HH:mm:ss in 24-hour notation.",
    },
    Function {
        namespace: "Times",
        member: "in-range",
        kind: FunctionKind::TimeInRange,
        parameters: &[
            Parameter::with_type("time: Time", &Type::Time),
            Parameter::with_type("minimum: Time", &Type::Time),
            Parameter::with_type("maximum: Time", &Type::Time),
        ],
        result: Some("bool"),
        documentation: "Checks the inclusive time range used by TimePickerPopup. Reversed ranges contain no times.",
    },
    Function {
        namespace: "System",
        member: "color-scheme",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::ColorScheme),
        parameters: &[],
        result: Some("ColorScheme"),
        documentation: "Returns the host's current light or dark appearance. Returns ColorScheme.system when the host has not supplied a preference. Updates when the host appearance changes.",
    },
    Function {
        namespace: "System",
        member: "layout-direction",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::LayoutDirection),
        parameters: &[],
        result: Some("LayoutDirection"),
        documentation: "Returns the host's layout direction. Defaults to left-to-right. Updates when the host direction changes.",
    },
    Function {
        namespace: "System",
        member: "increased-contrast",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::IncreasedContrast),
        parameters: &[],
        result: Some("bool"),
        documentation: "Returns whether the host requests increased contrast. Updates when the host preference changes.",
    },
    Function {
        namespace: "System",
        member: "reduce-motion",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::ReduceMotion),
        parameters: &[],
        result: Some("bool"),
        documentation: "Returns whether the host requests reduced motion. Updates when the host preference changes.",
    },
    Function {
        namespace: "I18n",
        member: "locale",
        kind: FunctionKind::Locale,
        parameters: &[],
        result: Some("string"),
        documentation: "Returns the negotiated catalog locale. Without a catalog, returns the requested locale or und. Updates when the UI language changes.",
    },
    Function {
        namespace: "I18n",
        member: "format-number",
        kind: FunctionKind::FormatNumber,
        parameters: &[
            Parameter::new("value: int | float"),
            Parameter::with_type("decimals: int", &Type::Int),
        ],
        result: Some("string"),
        documentation: "Formats a number with localized digits and grouping. The decimal count is clamped to 0–20. Uses the requested UI locale, or the catalog default if none was requested.",
    },
    Function {
        namespace: "I18n",
        member: "parse-number",
        kind: FunctionKind::ParseNumber,
        parameters: &[TEXT, Parameter::with_type("fallback: float", &Type::Float)],
        result: Some("float"),
        documentation: "Parses a localized decimal number, with or without locale-specific grouping. Returns the fallback for invalid or non-finite input. Uses the requested UI locale, or the catalog default if none was requested.",
    },
    Function {
        namespace: "Math",
        member: "round",
        kind: FunctionKind::Round,
        parameters: &[Parameter::new("value: int | float")],
        result: Some("int"),
        documentation: "Rounds to the nearest integer, with ties away from zero. Values outside the integer range saturate.",
    },
    Function {
        namespace: "Strings",
        member: "format",
        kind: FunctionKind::Format,
        parameters: &[
            Parameter::new("template: string literal"),
            Parameter::new("values..."),
        ],
        result: Some("string"),
        documentation: "Formats values into sequential `{}` placeholders. Use `{{` and `}}` for literal braces. Use `{:.2}` for two decimal places. The compiler checks the template and argument count.",
    },
    Function {
        namespace: "Log",
        member: "write",
        kind: FunctionKind::Log,
        parameters: &[
            Parameter::with_type("level: LogLevel", &crate::ast::Type::LogLevel),
            Parameter::with_type("message: string", &crate::ast::Type::String),
        ],
        result: None,
        documentation: "Emits a structured `xrack::ui` event at the specified level. Use it as a statement in an effectful handler or callback.",
    },
    log_at(
        "trace",
        "Emits a trace-level UI event. Shorthand for `Log.write(LogLevel.trace, message)`.",
    ),
    log_at(
        "debug",
        "Emits a debug-level UI event. Shorthand for `Log.write(LogLevel.debug, message)`.",
    ),
    log_at(
        "info",
        "Emits an info-level UI event. Shorthand for `Log.write(LogLevel.info, message)`.",
    ),
    log_at(
        "warn",
        "Emits a warning-level UI event. Shorthand for `Log.write(LogLevel.warn, message)`.",
    ),
    log_at(
        "error",
        "Emits an error-level UI event. Shorthand for `Log.write(LogLevel.error, message)`.",
    ),
];

pub fn function(namespace: &str, member: &str) -> Option<&'static Function> {
    FUNCTIONS
        .iter()
        .find(|function| function.namespace == namespace && function.member == member)
}

pub struct Constant {
    pub namespace: &'static str,
    pub member: &'static str,
    pub value: f64,
    pub documentation: &'static str,
}

pub const CONSTANTS: &[Constant] = &[
    Constant {
        namespace: "Math",
        member: "pi",
        value: std::f64::consts::PI,
        documentation: "The ratio of a circle's circumference to its diameter.",
    },
    Constant {
        namespace: "Math",
        member: "tau",
        value: std::f64::consts::TAU,
        documentation: "The number of radians in a full turn.",
    },
    Constant {
        namespace: "Math",
        member: "e",
        value: std::f64::consts::E,
        documentation: "The base of the natural logarithm.",
    },
];

pub fn constant(namespace: &str, member: &str) -> Option<&'static Constant> {
    CONSTANTS
        .iter()
        .find(|constant| constant.namespace == namespace && constant.member == member)
}
