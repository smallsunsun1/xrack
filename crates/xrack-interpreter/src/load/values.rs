//! Typed literals, host defaults and precomputed control values.
use super::{
    ControlDefault, ControlLiteral, ItemKind, Op, Percent, Type, control_default,
    default_combo_edit_text, invalid, unsupported,
};
use crate::{
    BTreeMap, Binding, Control, ImageAsset, LiteralProperties, Rc, RecordList, RecordSchemas,
    RecordValue, Result, Value, ValueType, Visual,
};
use xrack_syntax::property::PropertyId as Prop;

pub(super) fn kind(op: Op<'_>, ty: &Type) -> Result<ValueType> {
    Ok(match ty {
        Type::EventResult => ValueType::EventResult,
        Type::FocusReason => ValueType::FocusReason,
        Type::DialogRole => ValueType::DialogRole,
        Type::StandardButtonKind => ValueType::StandardButtonKind,
        Type::DrawerEdge => ValueType::DrawerEdge,
        Type::FileDialogMode => ValueType::FileDialogMode,
        Type::MessageLevel => ValueType::MessageLevel,
        Type::MessageButtons => ValueType::MessageButtons,
        Type::KeyEvent => ValueType::KeyEvent,
        Type::WheelEvent => ValueType::WheelEvent,
        Type::PointerEvent => ValueType::PointerEvent,
        Type::PointerEventKind => ValueType::PointerEventKind,
        Type::PointerButton => ValueType::PointerButton,
        Type::PointerButtons => ValueType::PointerButtons,
        Type::CursorShape => ValueType::CursorShape,
        Type::TouchPoint => ValueType::TouchPoint,
        Type::TouchPoints => ValueType::TouchPoints,
        Type::KeyModifiers => ValueType::KeyModifiers,
        Type::Bool => ValueType::Bool,
        Type::Int => ValueType::Int,
        Type::Float => ValueType::Float,
        Type::Length => ValueType::Length,
        Type::Point2D => ValueType::Point2D,
        Type::Point3D => ValueType::Point3D,
        Type::Vector3D => ValueType::Vector3D,
        Type::Quaternion3D => ValueType::Quaternion3D,
        Type::RotationTrack3D => ValueType::RotationTrack3D,
        Type::Hit3D => ValueType::Hit3D,
        Type::Hit3DList => ValueType::Hit3DList,
        Type::PhysicsContact3D => ValueType::PhysicsContact3D,
        Type::PhysicsHit3D => ValueType::PhysicsHit3D,
        Type::PhysicsContact3DList => ValueType::PhysicsContact3DList,
        Type::PhysicsHit3DList => ValueType::PhysicsHit3DList,
        Type::Bounds2D => ValueType::Bounds2D,
        Type::ViewRay3D => ValueType::ViewRay3D,
        Type::ProjectedPoint3D => ValueType::ProjectedPoint3D,
        Type::SurfaceAnchor3D => ValueType::SurfaceAnchor3D,
        Type::RenderStats3D => ValueType::RenderStats3D,
        Type::Instance3D => ValueType::Instance3D,
        Type::InstanceTable3D => ValueType::InstanceTable3D,
        Type::TextureData2D => ValueType::TextureData2D,
        Type::TextureData3D => ValueType::TextureData3D,
        Type::MeshAsset3D => ValueType::MeshAsset3D,
        Type::MeshNode3D => ValueType::MeshNode3D,
        Type::MeshMaterial3D => ValueType::MeshMaterial3D,
        Type::Bounds3D => ValueType::Bounds3D,
        Type::WalkResult3D => ValueType::WalkResult3D,
        Type::PhysicsWorld3D => ValueType::PhysicsWorld3D,
        Type::SceneModel3D => ValueType::SceneModel3D,
        Type::Vector2D => ValueType::Vector2D,
        Type::Transform2D => ValueType::Transform2D,
        Type::Transform3D => ValueType::Transform3D,
        Type::Percent => ValueType::Percent,
        Type::Color => ValueType::Color,
        Type::Brush => ValueType::Brush,
        Type::String => ValueType::String,
        Type::StringList => ValueType::StringList,
        Type::IntList => ValueType::IntList,
        Type::DateList => ValueType::DateList,
        Type::Record(name) => ValueType::Record(Rc::from(name.as_ref())),
        Type::RecordList(name) => ValueType::RecordList(Rc::from(name.as_ref())),
        Type::Date => ValueType::Date,
        Type::Time => ValueType::Time,
        Type::Font => ValueType::Font,
        Type::CheckState => ValueType::CheckState,
        Type::StyledText => ValueType::StyledText,
        Type::LayoutAlignment => ValueType::LayoutAlignment,
        Type::Orientation => ValueType::Orientation,
        Type::ScrollSnapMode => ValueType::ScrollSnapMode,
        Type::ScrollAlignment => ValueType::ScrollAlignment,
        Type::SelectionTarget => ValueType::SelectionTarget,
        Type::SelectionGesture => ValueType::SelectionGesture,
        Type::ScrollBarPolicy => ValueType::ScrollBarPolicy,
        Type::FlickDirection => ValueType::FlickDirection,
        Type::FlickBoundsBehavior => ValueType::FlickBoundsBehavior,
        Type::FlickBoundsMovement => ValueType::FlickBoundsMovement,
        Type::PopupPlacement => ValueType::PopupPlacement,
        Type::LayoutDirection => ValueType::LayoutDirection,
        Type::FlexboxLayoutDirection => ValueType::FlexboxLayoutDirection,
        Type::FlexboxLayoutWrap => ValueType::FlexboxLayoutWrap,
        Type::CrossAxisAlignment => ValueType::CrossAxisAlignment,
        Type::TextWrap => ValueType::TextWrap,
        Type::MouseSelectionMode => ValueType::MouseSelectionMode,
        Type::InputValidity => ValueType::InputValidity,
        Type::TextHorizontalAlignment => ValueType::TextHorizontalAlignment,
        Type::TextVerticalAlignment => ValueType::TextVerticalAlignment,
        Type::TextOverflow => ValueType::TextOverflow,
        Type::ColorScheme => ValueType::ColorScheme,
        Type::ApplicationState => ValueType::ApplicationState,
        Type::SceneToneMap => ValueType::SceneToneMap,
        Type::InputType => ValueType::InputType,
        Type::InputPurpose => ValueType::InputPurpose,
        Type::KeyboardCapitalization => ValueType::KeyboardCapitalization,
        Type::ReturnKey => ValueType::ReturnKey,
        Type::AccessibleLive => ValueType::AccessibleLive,
        Type::DialInputMode => ValueType::DialInputMode,
        Type::SwipeSide => ValueType::SwipeSide,
        Type::DragAction => ValueType::DragAction,
        Type::Image => ValueType::Image,
        Type::LogLevel => ValueType::LogLevel,
        Type::ImageFit => ValueType::ImageFit,
        Type::ImageTileMode => ValueType::ImageTileMode,
        Type::ImageHorizontalAlignment => ValueType::ImageHorizontalAlignment,
        Type::ImageVerticalAlignment => ValueType::ImageVerticalAlignment,
        Type::ImageRendering => ValueType::ImageRendering,
        Type::ButtonDisplay => ValueType::ButtonDisplay,
        _ => return Err(unsupported(op, &format!("type {}", ty.name()))),
    })
}

pub(super) fn prepare_literal_properties(
    visual: &Visual,
    bindings: &mut [Binding],
) -> Option<Box<LiteralProperties>> {
    let Visual::Builtin(
        ItemKind::Window
        | ItemKind::ApplicationWindow
        | ItemKind::Rectangle
        | ItemKind::Text
        | ItemKind::Label
        | ItemKind::HorizontalLayout
        | ItemKind::VerticalLayout,
    ) = visual
    else {
        return None;
    };
    let values: BTreeMap<_, _> = bindings
        .iter()
        .enumerate()
        .filter_map(|(index, binding)| {
            if binding.vector_path.is_some()
                || !matches!(
                    binding.id,
                    Prop::X
                        | Prop::Y
                        | Prop::Z
                        | Prop::WIDTH
                        | Prop::HEIGHT
                        | Prop::MIN_WIDTH
                        | Prop::MAX_WIDTH
                        | Prop::MIN_HEIGHT
                        | Prop::MAX_HEIGHT
                        | Prop::BACKGROUND
                        | Prop::BORDER_COLOR
                        | Prop::BORDER_WIDTH
                        | Prop::BORDER_RADIUS
                        | Prop::OPACITY
                        | Prop::CLIP
                        | Prop::VISIBLE
                        | Prop::COLOR
                        | Prop::TEXT
                        | Prop::FONT_SIZE
                        | Prop::FONT_FAMILY
                        | Prop::FONT_WEIGHT
                        | Prop::HORIZONTAL_ALIGNMENT
                        | Prop::VERTICAL_ALIGNMENT
                        | Prop::WRAP
                        | Prop::SPACING
                )
                || bindings
                    .iter()
                    .enumerate()
                    .any(|(other, candidate)| other != index && candidate.id == binding.id)
            {
                return None;
            }
            let value = binding.expression.fixed_literal()?;
            Some((
                binding.id.name(),
                crate::evaluate::scene_value(value.clone()),
            ))
        })
        .collect();
    if values.len() < 2 {
        return None;
    }
    // Keep the original bindings available for property reads and inspection.
    let mut paint_only = Vec::new();
    for binding in bindings {
        if values.contains_key(binding.id.name()) {
            binding.prepared_literal = true;
            if binding.paint_only {
                paint_only.push(binding.id.name());
            }
        }
    }
    Some(Box::new(LiteralProperties {
        values,
        paint_only: paint_only.into_boxed_slice(),
    }))
}

pub(super) fn literal(op: Op<'_>, ty: &Type, spelling: &str) -> Result<Value> {
    xrack_resources::literal::decode(ty, spelling)
        .map(xrack_resources::literal::Literal::into_value)
        .map_err(|error| invalid(op, error))
}

pub(super) fn load_control(op: Op<'_>, name: &'static str, ty: Type) -> Result<Control> {
    let kind_name = op
        .require_item_kind()
        .map_err(|message| invalid(op, &message))?;
    let default = control_default(kind_name, name, &ty).ok_or_else(|| {
        invalid(
            op,
            format_args!("unsupported control default {kind_name}.{name}"),
        )
    })?;
    let fallback = |value| match value {
        ControlLiteral::Literal(value) => literal(op, &ty, value),
        ControlLiteral::TypeDefault => runtime_default(&kind(op, &ty)?)
            .ok_or_else(|| invalid(op, "missing control type default")),
    };
    Ok(Control {
        name,
        default: match default {
            ControlDefault::Value(value) => ControlDefault::Value(fallback(value)?),
            ControlDefault::Binding(property, value) => {
                ControlDefault::Binding(property, fallback(value)?)
            }
            ControlDefault::Control(property) => ControlDefault::Control(property),
        },
        omit_default: name == "edit-text" && default_combo_edit_text(op),
    })
}

pub(crate) fn default_value(
    records: &RecordSchemas,
    ty: &ValueType,
) -> std::result::Result<Value, String> {
    match ty {
        ValueType::Record(name) => {
            let schema = records
                .get(name.as_ref())
                .ok_or_else(|| format!("unknown record {name}"))?;
            let fields = schema
                .fields
                .iter()
                .chain(schema.variants.first().into_iter().flat_map(|v| &v.fields))
                .map(|field| Ok((field.name.clone(), default_value(records, &field.ty)?)))
                .collect::<std::result::Result<_, String>>()?;
            Ok(Value::Record(RecordValue::new(name.clone(), fields)))
        }
        ValueType::RecordList(name) => {
            Ok(Value::RecordList(RecordList::new(name.clone(), Vec::new())))
        }
        ValueType::StringList => Ok(Value::StringList(Vec::new())),
        ValueType::IntList => Ok(Value::IntList(Vec::new())),
        ValueType::DateList => Ok(Value::DateList(Vec::new())),
        _ => runtime_default(ty).ok_or_else(|| format!("no runtime default for {ty:?}")),
    }
}

/// Match the defaults of the concrete runtime fields in generated Rust records.
pub(super) fn runtime_default(kind: &ValueType) -> Option<Value> {
    macro_rules! defaults {
        ($($variant:ident),* $(,)?) => {
            match kind {
                $(ValueType::$variant => Value::$variant(Default::default()),)*
                ValueType::Image => Value::ImageAsset(ImageAsset::default()),
                ValueType::SceneModel3D => Value::SceneObjects(Default::default()),
                ValueType::Percent => Value::Percent(Percent(0.0)),
                ValueType::Record(_) | ValueType::RecordList(_) | ValueType::StringList | ValueType::IntList | ValueType::DateList => return None,
            }
        };
    }
    Some(defaults!(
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
        Bounds2D,
        ViewRay3D,
        ProjectedPoint3D,
        SurfaceAnchor3D,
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
        Vector2D,
        Transform2D,
        Transform3D,
        EventResult,
        FocusReason,
        DialogRole,
        StandardButtonKind,
        DrawerEdge,
        FileDialogMode,
        MessageLevel,
        MessageButtons,
        KeyEvent,
        WheelEvent,
        PointerEvent,
        PointerEventKind,
        PointerButton,
        PointerButtons,
        CursorShape,
        SwipeSide,
        DragAction,
        TouchPoint,
        TouchPoints,
        KeyModifiers,
        Bool,
        Int,
        Float,
        Length,
        Color,
        Brush,
        String,
        Date,
        Time,
        Font,
        CheckState,
        StyledText,
        LayoutAlignment,
        Orientation,
        ScrollSnapMode,
        ScrollAlignment,
        SelectionTarget,
        SelectionGesture,
        ScrollBarPolicy,
        FlickDirection,
        FlickBoundsBehavior,
        FlickBoundsMovement,
        PopupPlacement,
        LayoutDirection,
        FlexboxLayoutDirection,
        FlexboxLayoutWrap,
        CrossAxisAlignment,
        TextWrap,
        MouseSelectionMode,
        InputValidity,
        TextHorizontalAlignment,
        TextVerticalAlignment,
        TextOverflow,
        ColorScheme,
        ApplicationState,
        SceneToneMap,
        InputType,
        InputPurpose,
        KeyboardCapitalization,
        ReturnKey,
        AccessibleLive,
        DialInputMode,
        LogLevel,
        ImageFit,
        ImageTileMode,
        ImageHorizontalAlignment,
        ImageVerticalAlignment,
        ImageRendering,
        ButtonDisplay,
    ))
}
