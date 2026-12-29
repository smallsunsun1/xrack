use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
    /// One-based index into the source table after resolving imports.
    #[serde(skip)]
    pub source: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub message: String,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}: {}",
            self.span.line, self.span.column, self.message
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(skip)]
    pub source_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<Import>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<FontImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub translations: Vec<TranslationImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<RecordDef>,
    pub components: Vec<Component>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordDef {
    /// Source identity for an SDK record whose symbol is private or aliased.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declaration_name: Option<String>,
    pub name: String,
    pub exported: bool,
    pub fields: Vec<RecordField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<EnumVariantDef>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnumVariant {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnumShape {
    #[default]
    Unit,
    Tuple,
    Named,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnumVariantDef {
    pub name: String,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<RecordField>,
    pub shape: EnumShape,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnumVariantSchema {
    pub name: String,
    pub shape: EnumShape,
    pub fields: Vec<Parameter>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnumPattern {
    pub variant: EnumVariant,
    pub shape: EnumShape,
    pub fields: Vec<EnumPatternField>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnumPatternField {
    pub name: String,
    pub span: Span,
    pub binding: String,
    pub binding_span: Span,
}

pub fn tuple_field(index: usize) -> String {
    format!("_{index}")
}

pub const ENUM_TAG_FIELD: &str = "discriminant";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordField {
    pub name: String,
    pub ty: Type,
    #[serde(skip)]
    pub type_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Import {
    pub path: String,
    pub names: Vec<ImportName>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FontImport {
    pub path: String,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TranslationImport {
    pub path: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportName {
    pub name: String,
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Component {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub global: bool,
    #[serde(skip)]
    pub nonvisual: bool,
    pub name: String,
    pub base: String,
    #[serde(skip)]
    pub base_span: Span,
    pub exported: bool,
    pub members: Vec<Member>,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Member {
    Property(Property),
    Callback(Callback),
    Binding(Binding),
    Handler(Handler),
    Element(Element),
    Animation(Animation),
    States(StateBlock),
    Children(Span),
    SlotMarker {
        name: String,
        arguments: Vec<String>,
        span: Span,
    },
    SlotFill {
        name: String,
        parameters: Vec<(String, Span)>,
        members: Vec<Member>,
        span: Span,
    },
}

impl Member {
    pub fn span(&self) -> Span {
        match self {
            Self::Property(x) => x.span,
            Self::Callback(x) => x.span,
            Self::Binding(x) => x.span,
            Self::Handler(x) => x.span,
            Self::Element(x) => x.span,
            Self::Animation(x) => x.span,
            Self::States(x) => x.span,
            Self::Children(span) | Self::SlotMarker { span, .. } | Self::SlotFill { span, .. } => {
                *span
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Animation {
    pub property: String,
    pub options: Vec<AnimationOption>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimationOption {
    pub name: String,
    pub value: AnimationValue,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnimationValue {
    Milliseconds(String),
    Expression(Expr),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateBlock {
    pub states: Vec<State>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub name: String,
    pub when: Option<Expr>,
    pub changes: Vec<Binding>,
    pub transitions: Vec<StateTransition>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateTransition {
    pub direction: String,
    pub animations: Vec<Animation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    Float,
    Bool,
    String,
    StyledText,
    IntList,
    DateList,
    StringList,
    Record(Box<str>),
    RecordList(Box<str>),
    Length,
    Point2D,
    Point3D,
    Vector3D,
    Quaternion3D,
    RotationTrack3D,
    Hit3D,
    Hit3DList,
    PhysicsContact3D,
    PhysicsHit3D,
    PhysicsContact3DList,
    PhysicsHit3DList,
    ProjectedPoint3D,
    SurfaceAnchor3D,
    ViewRay3D,
    Bounds2D,
    RenderStats3D,
    Instance3D,
    InstanceTable3D,
    TextureData2D,
    TextureData3D,
    MeshAsset3D,
    MeshNode3D,
    MeshMaterial3D,
    Bounds3D,
    WalkResult3D,
    PhysicsWorld3D,
    SceneModel3D,
    Vector2D,
    Transform2D,
    Transform3D,
    Percent,
    Color,
    Brush,
    Image,
    LogLevel,
    ImageFit,
    ImageTileMode,
    ImageHorizontalAlignment,
    ImageVerticalAlignment,
    ImageRendering,
    ButtonDisplay,
    LayoutAlignment,
    CrossAxisAlignment,
    Orientation,
    FlickDirection,
    FlickBoundsBehavior,
    FlickBoundsMovement,
    LayoutDirection,
    FlexboxLayoutDirection,
    FlexboxLayoutWrap,
    DialInputMode,
    ScrollBarPolicy,
    ScrollSnapMode,
    ScrollAlignment,
    TextWrap,
    MouseSelectionMode,
    InputValidity,
    TextHorizontalAlignment,
    TextVerticalAlignment,
    TextOverflow,
    InputType,
    InputPurpose,
    KeyboardCapitalization,
    ReturnKey,
    AccessibleLive,
    CursorShape,
    ColorScheme,
    ApplicationState,
    SceneToneMap,
    FileDialogMode,
    MessageLevel,
    MessageButtons,
    CheckState,
    DialogRole,
    StandardButtonKind,
    SwipeSide,
    DragAction,
    KeyEvent,
    WheelEvent,
    PointerEvent,
    PointerEventKind,
    PointerButton,
    PointerButtons,
    TouchPoint,
    TouchPoints,
    KeyModifiers,
    EventResult,
    FocusReason,
    DrawerEdge,
    PopupPlacement,
    SelectionTarget,
    SelectionGesture,
    Date,
    Time,
    Font,
    /// Internal type for a color and its normalized position in a gradient.
    #[doc(hidden)]
    GradientStop,
}

// Each row lists source spellings for completion/highlighting, followed by
// additional accepted aliases used in the wire format or older documents.
macro_rules! builtin_types {
    ($($variant:ident =>  $($name:literal)|+ $(aliases $($alias:literal)|+)? ,)*) => {
        pub const SOURCE_NAMES: &'static [&'static str] = &[$($($name,)+)*];
        /// Rust enum identifier, independent of source aliases and wire names.
        pub const fn variant_name(&self) -> &'static str {
            match self {
                $(Self::$variant => stringify!($variant),)*
                Self::Record(_) => "Record",
                Self::RecordList(_) => "RecordList",
                Self::GradientStop => "GradientStop",
            }
        }
        fn parse_builtin(value:&str)->Option<Self> {
            match value {
                $( $($name)|+ $($(| $alias)+)? => Some(Self::$variant),)*
                _=>None,
            }
        }
    };
}

impl Type {
    pub fn repeat_item(&self) -> Option<Self> {
        match self {
            Self::Int => Some(Self::Int),
            model => model.readable_model_item(),
        }
    }

    pub fn readable_model_item(&self) -> Option<Self> {
        if *self == Self::InstanceTable3D {
            return Some(Self::Instance3D);
        }
        self.list_item()
    }

    pub fn input_field(&self, field: &str) -> Option<Self> {
        match self {
            Self::KeyEvent
            | Self::KeyModifiers
            | Self::WheelEvent
            | Self::PointerEvent
            | Self::Point2D
            | Self::Point3D
            | Self::Vector3D
            | Self::Quaternion3D
            | Self::Transform3D
            | Self::RotationTrack3D
            | Self::Hit3D
            | Self::PhysicsContact3D
            | Self::PhysicsHit3D
            | Self::ProjectedPoint3D
            | Self::SurfaceAnchor3D
            | Self::ViewRay3D
            | Self::Bounds2D
            | Self::RenderStats3D
            | Self::Instance3D
            | Self::InstanceTable3D
            | Self::TextureData2D
            | Self::TextureData3D
            | Self::MeshAsset3D
            | Self::MeshNode3D
            | Self::MeshMaterial3D
            | Self::Bounds3D
            | Self::WalkResult3D
            | Self::Vector2D
            | Self::TouchPoint => self.builtin_field(field).map(|(_, ty)| ty),
            _ => None,
        }
    }

    /// Interpret a type name from the source grammar, including unresolved records.
    pub fn from_source(spelling: &str) -> Self {
        Self::parse(spelling).unwrap_or_else(|| {
            match spelling.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                Some(name) => Self::RecordList(name.into()),
                None => Self::Record(spelling.into()),
            }
        })
    }

    pub fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::String => "string",
            Self::StyledText => "styledtext",
            Self::StringList => "stringlist",
            Self::IntList => "intlist",
            Self::DateList => "datelist",
            Self::Record(name) => return Cow::Owned(format!("record<\"{name}\">")),
            Self::RecordList(name) => return Cow::Owned(format!("recordlist<\"{name}\">")),
            Self::Length => "length",
            Self::Point2D => "point2d",
            Self::Point3D => "point3d",
            Self::Vector3D => "vector3d",
            Self::Quaternion3D => "quaternion3d",
            Self::RotationTrack3D => "rotationtrack3d",
            Self::Hit3D => "hit3d",
            Self::Hit3DList => "hit3dlist",
            Self::PhysicsContact3D => "physicscontact3d",
            Self::PhysicsHit3D => "physicshit3d",
            Self::PhysicsContact3DList => "physicscontact3dlist",
            Self::PhysicsHit3DList => "physicshit3dlist",
            Self::ProjectedPoint3D => "projectedpoint3d",
            Self::SurfaceAnchor3D => "surfaceanchor3d",
            Self::ViewRay3D => "viewray3d",
            Self::Bounds2D => "bounds2d",
            Self::RenderStats3D => "renderstats3d",
            Self::Instance3D => "instance3d",
            Self::InstanceTable3D => "instancetable3d",
            Self::TextureData2D => "texturedata2d",
            Self::TextureData3D => "texturedata3d",
            Self::MeshAsset3D => "meshasset3d",
            Self::MeshNode3D => "meshnode3d",
            Self::MeshMaterial3D => "meshmaterial3d",
            Self::Bounds3D => "bounds3d",
            Self::WalkResult3D => "walkresult3d",
            Self::PhysicsWorld3D => "physicsworld3d",
            Self::SceneModel3D => "scenemodel3d",
            Self::Vector2D => "vector2d",
            Self::Transform2D => "transform2d",
            Self::Transform3D => "transform3d",
            Self::Percent => "percent",
            Self::Color => "color",
            Self::Brush => "brush",
            Self::Image => "image",
            Self::LogLevel => "loglevel",
            Self::ImageFit => "imagefit",
            Self::ImageTileMode => "imagetilemode",
            Self::ImageHorizontalAlignment => "imagehorizontalalignment",
            Self::ImageVerticalAlignment => "imageverticalalignment",
            Self::ImageRendering => "imagerendering",
            Self::ButtonDisplay => "buttondisplay",
            Self::LayoutAlignment => "layoutalignment",
            Self::CrossAxisAlignment => "crossaxisalignment",
            Self::Orientation => "orientation",
            Self::FlickDirection => "flickdirection",
            Self::FlickBoundsBehavior => "flickboundsbehavior",
            Self::FlickBoundsMovement => "flickboundsmovement",
            Self::LayoutDirection => "layoutdirection",
            Self::FlexboxLayoutDirection => "flexboxlayoutdirection",
            Self::FlexboxLayoutWrap => "flexboxlayoutwrap",
            Self::DialInputMode => "dialinputmode",
            Self::ScrollBarPolicy => "scrollbarpolicy",
            Self::ScrollSnapMode => "scrollsnapmode",
            Self::ScrollAlignment => "scrollalignment",
            Self::TextWrap => "textwrap",
            Self::MouseSelectionMode => "mouseselectionmode",
            Self::InputValidity => "inputvalidity",
            Self::TextHorizontalAlignment => "texthorizontalalignment",
            Self::TextVerticalAlignment => "textverticalalignment",
            Self::TextOverflow => "textoverflow",
            Self::InputType => "inputtype",
            Self::InputPurpose => "inputpurpose",
            Self::KeyboardCapitalization => "keyboardcapitalization",
            Self::ReturnKey => "returnkey",
            Self::AccessibleLive => "accessiblelive",
            Self::CursorShape => "cursorshape",
            Self::ColorScheme => "colorscheme",
            Self::ApplicationState => "applicationstate",
            Self::SceneToneMap => "scenetonemap",
            Self::FileDialogMode => "filedialogmode",
            Self::MessageLevel => "messagelevel",
            Self::MessageButtons => "messagebuttons",
            Self::CheckState => "checkstate",
            Self::DialogRole => "dialogrole",
            Self::StandardButtonKind => "standardbuttonkind",
            Self::SwipeSide => "swipeside",
            Self::DragAction => "dragaction",
            Self::KeyEvent => "keyevent",
            Self::WheelEvent => "wheelevent",
            Self::PointerEvent => "pointerevent",
            Self::PointerEventKind => "pointereventkind",
            Self::PointerButton => "pointerbutton",
            Self::PointerButtons => "pointerbuttons",
            Self::TouchPoint => "touchpoint",
            Self::TouchPoints => "touchpoints",
            Self::KeyModifiers => "keymodifiers",
            Self::EventResult => "eventresult",
            Self::FocusReason => "focusreason",
            Self::DrawerEdge => "draweredge",
            Self::PopupPlacement => "popupplacement",
            Self::SelectionTarget => "selectiontarget",
            Self::SelectionGesture => "selectiongesture",
            Self::Date => "date",
            Self::Time => "time",
            Self::Font => "font",
            Self::GradientStop => "gradientstop",
        })
    }
    builtin_types! {
        Int => "int",
        Float => "float",
        Bool => "bool",
        String => "string",
        StyledText => "styled-text" aliases "styledtext",
        StringList => "[string]" aliases "stringlist",
        IntList => "[int]" aliases "intlist",
        DateList => "[Date]" aliases "datelist",
        Length => "length",
        Point2D => "point2d" aliases "Point2D",
        Point3D => "point3d" aliases "Point3D",
        Vector3D => "vector3d" aliases "Vector3D",
        Quaternion3D => "quaternion3d" aliases "Quaternion3D",
        RotationTrack3D => "rotationtrack3d" aliases "RotationTrack3D",
        Hit3D => "hit3d" aliases "Hit3D",
        Hit3DList => "[hit3d]" aliases "hit3dlist" | "[Hit3D]",
        PhysicsContact3D => "physicscontact3d" aliases "PhysicsContact3D",
        PhysicsContact3DList => "[physicscontact3d]" aliases "physicscontact3dlist" | "[PhysicsContact3D]",
        PhysicsHit3D => "physicshit3d" aliases "PhysicsHit3D",
        PhysicsHit3DList => "[physicshit3d]" aliases "physicshit3dlist" | "[PhysicsHit3D]",
        ProjectedPoint3D => "projectedpoint3d" aliases "ProjectedPoint3D",
        SurfaceAnchor3D => "surfaceanchor3d" aliases "SurfaceAnchor3D",
        ViewRay3D => "viewray3d" aliases "ViewRay3D",
        Bounds2D => "bounds2d" aliases "Bounds2D",
        RenderStats3D => "renderstats3d" aliases "RenderStats3D",
        Instance3D => "instance3d" aliases "Instance3D",
        InstanceTable3D => "instancetable3d" aliases "InstanceTable3D",
        TextureData2D => "texturedata2d" aliases "TextureData2D",
        TextureData3D => "texturedata3d" aliases "TextureData3D",
        MeshAsset3D => "meshasset3d" aliases "MeshAsset3D",
        MeshNode3D => "meshnode3d" aliases "MeshNode3D",
        MeshMaterial3D => "meshmaterial3d" aliases "MeshMaterial3D",
        Bounds3D => "bounds3d" aliases "Bounds3D",
        WalkResult3D => "walkresult3d" aliases "WalkResult3D",
        PhysicsWorld3D => "physicsworld3d" aliases "PhysicsWorld3D",
        SceneModel3D => "scenemodel3d" aliases "SceneModel3D",
        Vector2D => "vector2d" aliases "Vector2D",
        Transform2D => "transform2d" aliases "Transform2D",
        Transform3D => "transform3d" aliases "Transform3D",
        Percent => "percent",
        Color => "color",
        Brush => "brush",
        Image => "image",
        LogLevel => "LogLevel" aliases "loglevel",
        ImageFit => "ImageFit" aliases "imagefit",
        ImageTileMode => "ImageTileMode" aliases "imagetilemode",
        ImageHorizontalAlignment => "ImageHorizontalAlignment" aliases "imagehorizontalalignment",
        ImageVerticalAlignment => "ImageVerticalAlignment" aliases "imageverticalalignment",
        ImageRendering => "ImageRendering" aliases "imagerendering",
        ButtonDisplay => "ButtonDisplay" aliases "buttondisplay",
        LayoutAlignment => "LayoutAlignment" aliases "layoutalignment",
        CrossAxisAlignment => "CrossAxisAlignment" aliases "crossaxisalignment",
        Orientation => "Orientation" aliases "orientation",
        FlickDirection => "FlickDirection" aliases "flickdirection",
        FlickBoundsBehavior => "FlickBoundsBehavior" aliases "flickboundsbehavior",
        FlickBoundsMovement => "FlickBoundsMovement" aliases "flickboundsmovement",
        LayoutDirection => "LayoutDirection" aliases "layoutdirection",
        FlexboxLayoutDirection => "FlexboxLayoutDirection" aliases "flexboxlayoutdirection",
        FlexboxLayoutWrap => "FlexboxLayoutWrap" aliases "flexboxlayoutwrap",
        DialInputMode => "DialInputMode" aliases "dialinputmode",
        ScrollBarPolicy => "ScrollBarPolicy" aliases "scrollbarpolicy",
        ScrollSnapMode => "ScrollSnapMode" aliases "scrollsnapmode",
        ScrollAlignment => "ScrollAlignment" aliases "scrollalignment",
        TextWrap => "TextWrap" aliases "textwrap",
        MouseSelectionMode => "MouseSelectionMode" aliases "mouseselectionmode",
        InputValidity => "InputValidity" aliases "inputvalidity",
        TextHorizontalAlignment => "TextHorizontalAlignment" aliases "texthorizontalalignment",
        TextVerticalAlignment => "TextVerticalAlignment" aliases "textverticalalignment",
        TextOverflow => "TextOverflow" aliases "textoverflow",
        InputType => "InputType" aliases "inputtype",
        InputPurpose => "InputPurpose" aliases "inputpurpose",
        KeyboardCapitalization => "KeyboardCapitalization" aliases "keyboardcapitalization",
        ReturnKey => "ReturnKey" aliases "returnkey",
        AccessibleLive => "AccessibleLive" aliases "accessiblelive",
        CursorShape => "CursorShape" aliases "cursorshape",
        ColorScheme => "ColorScheme" aliases "colorscheme",
        ApplicationState => "ApplicationState" aliases "applicationstate",
        SceneToneMap => "SceneToneMap" aliases "scenetonemap",
        FileDialogMode => "FileDialogMode" aliases "filedialogmode",
        MessageLevel => "MessageLevel" aliases "messagelevel",
        MessageButtons => "MessageButtons" aliases "messagebuttons",
        CheckState => "CheckState" aliases "checkstate",
        DialogRole => "DialogRole" aliases "dialogrole",
        StandardButtonKind => "StandardButtonKind" aliases "standardbuttonkind",
        SwipeSide => "SwipeSide" aliases "swipeside",
        DragAction => "DragAction" aliases "dragaction",
        KeyEvent => "KeyEvent" aliases "keyevent",
        WheelEvent => "WheelEvent" aliases "wheelevent",
        PointerEvent => "PointerEvent" aliases "pointerevent",
        PointerEventKind => "PointerEventKind" aliases "pointereventkind",
        PointerButton => "PointerButton" aliases "pointerbutton",
        PointerButtons => "PointerButtons" aliases "pointerbuttons",
        TouchPoint => "TouchPoint" aliases "touchpoint",
        TouchPoints => "TouchPoints" | "[TouchPoint]" aliases "touchpoints",
        KeyModifiers => "KeyModifiers" aliases "keymodifiers",
        EventResult => "EventResult" aliases "eventresult",
        FocusReason => "FocusReason" aliases "focusreason",
        DrawerEdge => "DrawerEdge" aliases "draweredge",
        PopupPlacement => "PopupPlacement" aliases "popupplacement",
        SelectionTarget => "SelectionTarget" aliases "selectiontarget",
        SelectionGesture => "SelectionGesture" aliases "selectiongesture",
        Date => "Date" aliases "date",
        Time => "Time" aliases "time",
        Font => "Font" aliases "font",
    }

    pub fn parse(s: &str) -> Option<Self> {
        if let Some(ty) = Self::parse_builtin(s) {
            return Some(ty);
        }
        Some(match s {
            "gradientstop" => Self::GradientStop,
            _ => {
                if let Some(name) = s
                    .strip_prefix("record<\"")
                    .and_then(|s| s.strip_suffix("\">"))
                {
                    Self::Record(name.into())
                } else {
                    let name = s.strip_prefix("recordlist<\"")?.strip_suffix("\">")?;
                    Self::RecordList(name.into())
                }
            }
        })
    }

    pub fn list_item(&self) -> Option<Self> {
        match self {
            Self::StringList => Some(Self::String),
            Self::IntList => Some(Self::Int),
            Self::DateList => Some(Self::Date),
            Self::Hit3DList => Some(Self::Hit3D),
            Self::PhysicsContact3DList => Some(Self::PhysicsContact3D),
            Self::PhysicsHit3DList => Some(Self::PhysicsHit3D),
            Self::RecordList(name) => Some(Self::Record(name.clone())),
            Self::TouchPoints => Some(Self::TouchPoint),
            _ => None,
        }
    }

    pub fn enum_variants(&self) -> &'static [&'static str] {
        match self {
            Self::PointerEventKind => &["down", "move", "up", "cancel"],
            Self::PointerButton => &["primary", "secondary", "middle"],
            Self::LogLevel => crate::builtins::LOG_LEVELS,
            Self::ImageFit => &["fill", "contain", "cover", "preserve"],
            Self::ImageTileMode => &["stretch", "repeat", "round"],
            Self::ImageHorizontalAlignment => &["left", "center", "right"],
            Self::ImageVerticalAlignment => &["top", "center", "bottom"],
            Self::ImageRendering => &["smooth", "pixelated"],
            Self::ButtonDisplay => &[
                "icon-only",
                "text-only",
                "text-beside-icon",
                "text-under-icon",
            ],
            Self::LayoutAlignment => &[
                "stretch",
                "center",
                "start",
                "end",
                "space-between",
                "space-around",
                "space-evenly",
            ],
            Self::CrossAxisAlignment => &["auto", "stretch", "start", "end", "center", "baseline"],
            Self::Orientation => &["horizontal", "vertical"],
            Self::FlickDirection => &["both", "horizontal", "vertical"],
            Self::FlickBoundsBehavior => &[
                "stop-at-bounds",
                "drag-over-bounds",
                "overshoot-bounds",
                "drag-and-overshoot-bounds",
            ],
            Self::FlickBoundsMovement => &["follow-bounds-behavior", "stop-at-bounds"],
            Self::LayoutDirection => &["left-to-right", "right-to-left"],
            Self::FlexboxLayoutDirection => &["row", "row-reverse", "column", "column-reverse"],
            Self::FlexboxLayoutWrap => &["wrap", "no-wrap", "wrap-reverse"],
            Self::DialInputMode => &["circular", "horizontal", "vertical"],
            Self::ScrollBarPolicy => &["as-needed", "always-on", "always-off"],
            Self::ScrollSnapMode => &["none", "always", "on-release"],
            Self::ScrollAlignment => &["beginning", "center", "end", "visible", "contain"],
            Self::TextWrap => &["word-wrap", "no-wrap", "char-wrap"],
            Self::MouseSelectionMode => &["characters", "words", "caret"],
            Self::InputValidity => &["invalid", "intermediate", "acceptable"],
            Self::TextHorizontalAlignment => {
                &["start", "end", "left", "center", "right", "justify"]
            }
            Self::TextVerticalAlignment => &["top", "center", "bottom"],
            Self::TextOverflow => &["clip", "elide"],
            Self::InputType => &[
                "text", "password", "number", "decimal", "search", "email", "url", "tel",
            ],
            Self::InputPurpose => &[
                "auto",
                "username",
                "current-password",
                "new-password",
                "one-time-code",
                "email",
                "tel",
                "name",
                "given-name",
                "middle-name",
                "family-name",
                "street-address",
                "address-line1",
                "address-line2",
                "address-city",
                "address-region",
                "postal-code",
                "country-name",
                "address-sublocality",
            ],
            Self::KeyboardCapitalization => &["auto", "none", "words", "sentences", "characters"],
            Self::ReturnKey => &["auto", "next", "done", "go", "send", "search", "previous"],
            Self::AccessibleLive => &["off", "polite", "assertive"],
            Self::CursorShape => &[
                "auto",
                "default",
                "pointer",
                "text",
                "crosshair",
                "move",
                "grab",
                "grabbing",
                "not-allowed",
                "wait",
                "help",
                "resize-horizontal",
                "resize-vertical",
                "zoom-in",
                "zoom-out",
            ],
            Self::ColorScheme => &["system", "light", "dark"],
            Self::ApplicationState => &["active", "inactive", "background"],
            Self::SceneToneMap => &[
                "none",
                "linear",
                "reinhard",
                "aces",
                "hejl-dawson",
                "filmic",
            ],
            Self::FileDialogMode => &[
                "open-file",
                "open-files",
                "save-file",
                "select-folder",
                "select-folders",
            ],
            Self::MessageLevel => &["info", "warning", "error"],
            Self::MessageButtons => &["ok", "ok-cancel", "yes-no", "yes-no-cancel"],
            Self::CheckState => &["unchecked", "partially-checked", "checked"],
            Self::DialogRole => &["accept", "reject"],
            Self::SwipeSide => &["closed", "left", "right"],
            Self::DragAction => &["none", "copy", "move", "link"],
            Self::EventResult => &["accept", "reject"],
            Self::FocusReason => &[
                "programmatic",
                "tab-navigation",
                "pointer-click",
                "popup-activation",
                "window-activation",
                "accessibility",
                "layout-change",
                "keyboard-navigation",
            ],
            Self::StandardButtonKind => &[
                "ok",
                "open",
                "save",
                "save-all",
                "cancel",
                "close",
                "apply",
                "reset",
                "restore-defaults",
                "help",
                "yes",
                "yes-to-all",
                "no",
                "no-to-all",
                "abort",
                "retry",
                "ignore",
                "discard",
            ],
            Self::DrawerEdge => &["left", "right", "top", "bottom"],
            Self::PopupPlacement => &["below", "above", "left", "right", "offset"],
            Self::SelectionTarget => &["rows", "cells", "columns"],
            Self::SelectionGesture => &["auto", "drag", "press-and-hold"],
            _ => &[],
        }
    }
}

impl Serialize for Type {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Record(name) => serializer.serialize_str(name),
            Self::RecordList(name) => serializer.serialize_str(&format!("[{name}]")),
            Self::StyledText => serializer.serialize_str("styled-text"),
            Self::StringList => serializer.serialize_str("[string]"),
            Self::IntList => serializer.serialize_str("[int]"),
            Self::DateList => serializer.serialize_str("[Date]"),
            Self::Hit3DList => serializer.serialize_str("[hit3d]"),
            Self::PhysicsContact3DList => serializer.serialize_str("[physicscontact3d]"),
            Self::PhysicsHit3DList => serializer.serialize_str("[physicshit3d]"),
            Self::LogLevel => serializer.serialize_str("LogLevel"),
            Self::ImageFit => serializer.serialize_str("ImageFit"),
            Self::ImageTileMode => serializer.serialize_str("ImageTileMode"),
            Self::ImageHorizontalAlignment => serializer.serialize_str("ImageHorizontalAlignment"),
            Self::ImageVerticalAlignment => serializer.serialize_str("ImageVerticalAlignment"),
            Self::ImageRendering => serializer.serialize_str("ImageRendering"),
            Self::ButtonDisplay => serializer.serialize_str("ButtonDisplay"),
            Self::LayoutAlignment => serializer.serialize_str("LayoutAlignment"),
            Self::CrossAxisAlignment => serializer.serialize_str("CrossAxisAlignment"),
            Self::Orientation => serializer.serialize_str("Orientation"),
            Self::FlickDirection => serializer.serialize_str("FlickDirection"),
            Self::FlickBoundsBehavior => serializer.serialize_str("FlickBoundsBehavior"),
            Self::FlickBoundsMovement => serializer.serialize_str("FlickBoundsMovement"),
            Self::LayoutDirection => serializer.serialize_str("LayoutDirection"),
            Self::FlexboxLayoutDirection => serializer.serialize_str("FlexboxLayoutDirection"),
            Self::FlexboxLayoutWrap => serializer.serialize_str("FlexboxLayoutWrap"),
            Self::DialInputMode => serializer.serialize_str("DialInputMode"),
            Self::ScrollBarPolicy => serializer.serialize_str("ScrollBarPolicy"),
            Self::ScrollSnapMode => serializer.serialize_str("ScrollSnapMode"),
            Self::ScrollAlignment => serializer.serialize_str("ScrollAlignment"),
            Self::TextWrap => serializer.serialize_str("TextWrap"),
            Self::MouseSelectionMode => serializer.serialize_str("MouseSelectionMode"),
            Self::InputValidity => serializer.serialize_str("InputValidity"),
            Self::TextHorizontalAlignment => serializer.serialize_str("TextHorizontalAlignment"),
            Self::TextVerticalAlignment => serializer.serialize_str("TextVerticalAlignment"),
            Self::TextOverflow => serializer.serialize_str("TextOverflow"),
            Self::InputType => serializer.serialize_str("InputType"),
            Self::InputPurpose => serializer.serialize_str("InputPurpose"),
            Self::KeyboardCapitalization => serializer.serialize_str("KeyboardCapitalization"),
            Self::ReturnKey => serializer.serialize_str("ReturnKey"),
            Self::AccessibleLive => serializer.serialize_str("AccessibleLive"),
            Self::CursorShape => serializer.serialize_str("CursorShape"),
            Self::ColorScheme => serializer.serialize_str("ColorScheme"),
            Self::ApplicationState => serializer.serialize_str("ApplicationState"),
            Self::SceneToneMap => serializer.serialize_str("SceneToneMap"),
            Self::FileDialogMode => serializer.serialize_str("FileDialogMode"),
            Self::MessageLevel => serializer.serialize_str("MessageLevel"),
            Self::MessageButtons => serializer.serialize_str("MessageButtons"),
            Self::CheckState => serializer.serialize_str("CheckState"),
            Self::DialogRole => serializer.serialize_str("DialogRole"),
            Self::StandardButtonKind => serializer.serialize_str("StandardButtonKind"),
            Self::SwipeSide => serializer.serialize_str("SwipeSide"),
            Self::DragAction => serializer.serialize_str("DragAction"),
            Self::KeyEvent => serializer.serialize_str("KeyEvent"),
            Self::WheelEvent => serializer.serialize_str("WheelEvent"),
            Self::PointerEvent => serializer.serialize_str("PointerEvent"),
            Self::PointerEventKind => serializer.serialize_str("PointerEventKind"),
            Self::PointerButton => serializer.serialize_str("PointerButton"),
            Self::PointerButtons => serializer.serialize_str("PointerButtons"),
            Self::TouchPoint => serializer.serialize_str("TouchPoint"),
            Self::TouchPoints => serializer.serialize_str("TouchPoints"),
            Self::KeyModifiers => serializer.serialize_str("KeyModifiers"),
            Self::EventResult => serializer.serialize_str("EventResult"),
            Self::FocusReason => serializer.serialize_str("FocusReason"),
            Self::DrawerEdge => serializer.serialize_str("DrawerEdge"),
            Self::PopupPlacement => serializer.serialize_str("PopupPlacement"),
            Self::SelectionTarget => serializer.serialize_str("SelectionTarget"),
            Self::SelectionGesture => serializer.serialize_str("SelectionGesture"),
            Self::Date => serializer.serialize_str("Date"),
            Self::Time => serializer.serialize_str("Time"),
            Self::Font => serializer.serialize_str("Font"),
            _ => serializer.serialize_str(&self.name()),
        }
    }
}

impl<'de> Deserialize<'de> for Type {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let spelling = String::deserialize(deserializer)?;
        Ok(Self::from_source(&spelling))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropertyMode {
    #[default]
    Stored,
    Formula,
    Once,
    BoundInput,
}

impl PropertyMode {
    pub fn is_stored(&self) -> bool {
        *self == Self::Stored
    }

    pub fn mlir_name(self) -> Option<&'static str> {
        match self {
            Self::Stored => None,
            Self::Formula => Some("formula"),
            Self::Once => Some("once"),
            Self::BoundInput => Some("bound-input"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Property {
    #[serde(default, skip_serializing_if = "PropertyMode::is_stored")]
    pub mode: PropertyMode,
    pub name: String,
    pub ty: Type,
    #[serde(skip)]
    pub type_span: Span,
    pub visibility: String,
    pub value: Option<Expr>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub two_way: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Callback {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signal: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub method: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    pub name: String,
    pub parameters: Vec<Parameter>,
    #[serde(skip)]
    pub parameter_type_spans: Vec<Span>,
    #[serde(skip)]
    pub result_type_span: Option<Span>,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<Type>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(skip)]
    pub alias_span: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub name: String,
    pub value: Expr,
    pub span: Span,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub two_way: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub initial: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handler {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_source: Option<String>,
    pub name: String,
    pub parameters: Vec<String>,
    #[serde(skip)]
    pub parameter_spans: Vec<Span>,
    pub statements: Vec<Statement>,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Jump {
    Break,
    Continue,
    Return,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Statement {
    Match {
        selector: Expr,
        arms: Vec<(EnumPattern, Vec<Statement>)>,
        span: Span,
    },
    Assignment(Assignment),
    Jump {
        jump: Jump,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Expr>,
        span: Span,
    },
    Let {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mutable: bool,
        local: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ty: Option<Type>,
        #[serde(skip)]
        type_span: Option<Span>,
        value: Expr,
        span: Span,
        #[serde(skip)]
        name_span: Span,
    },
    Call(Call),
    If {
        condition: Expr,
        then_body: Vec<Statement>,
        else_body: Vec<Statement>,
        span: Span,
    },
    For {
        iteration: Repeat,
        body: Vec<Statement>,
        span: Span,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub target: String,
    pub op: String,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub callee: String,
    pub arguments: Vec<Expr>,
    pub span: Span,
}

/// Source scope retained when the compiler places a component's supplied children.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct PlacementScope {
    pub key: String,
    pub lexical_scope: usize,
    pub lexical_parent: Option<String>,
    pub source_component: Option<String>,
    pub caller: Option<(usize, String)>,
    pub caller_members: std::collections::BTreeMap<String, PlacementCaller>,
    pub slot_parameters: std::collections::BTreeMap<String, (String, Span)>,
}

/// Lexical origin of a member supplied at a composed component's call site.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct PlacementCaller {
    pub scope: usize,
    pub owner: String,
    pub parent: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    #[serde(skip)]
    pub placement_scope: Option<PlacementScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_match: Option<ViewMatch>,
    pub id: Option<String>,
    pub ty: String,
    #[serde(skip)]
    pub type_span: Span,
    pub members: Vec<Member>,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewMatch {
    pub selector: Box<Expr>,
    pub pattern: EnumPattern,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    pub item: String,
    pub index: Option<String>,
    pub model: Expr,
    #[serde(skip)]
    pub item_span: Span,
    #[serde(skip)]
    pub index_span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExprKind {
    Lambda {
        parameter: String,
        body: Box<Expr>,
    },
    Literal {
        value: String,
        ty: Type,
    },
    ImageUrl(String),
    MeshUrl(String),
    MeshUrlWithOptions {
        path: String,
        options: Vec<String>,
    },
    EnvironmentUrl(String),
    TextureUrl {
        path: String,
        options: Vec<String>,
    },
    ShaderUrl(String),
    MaterialShaderUrl(String),
    SkyShaderUrl(String),
    InstanceTableUrl(String),
    ParticleShapeUrl(String),
    TextFile(String),
    SlicedImageUrl {
        path: String,
        slice: String,
        edges: Vec<String>,
    },
    Markdown(String),
    EnumValue {
        name: String,
        variant: EnumVariant,
        shape: EnumShape,
        fields: Vec<RecordValue>,
    },
    Match {
        selector: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Translation {
        id: String,
        arguments: Vec<RecordValue>,
    },
    Array(Vec<Expr>),
    Record {
        name: String,
        fields: Vec<RecordValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<Box<Expr>>,
    },
    Call(Call),
    LinearGradient {
        angle: String,
        stops: Vec<GradientStop>,
    },
    RadialGradient {
        stops: Vec<GradientStop>,
    },
    Reference(String),
    Unary {
        op: String,
        value: Box<Expr>,
    },
    Binary {
        op: String,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Conditional {
        condition: Box<Expr>,
        yes: Box<Expr>,
        no: Box<Expr>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchArm {
    pub pattern: EnumPattern,
    pub result: Expr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordValue {
    pub name: String,
    #[serde(skip)]
    pub span: Span,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub color: Expr,
    pub position: Option<String>,
    pub span: Span,
}
