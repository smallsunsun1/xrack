use super::*;

pub(super) fn ty(t: &Type) -> TokenStream {
    match t {
        // Begin generated host types from bindings/host/types.json
        Type::Point2D => quote!(::xrack_runtime::Point2D),
        Type::Point3D => quote!(::xrack_runtime::Point3D),
        Type::Bool => quote!(::core::primitive::bool),
        Type::Int => quote!(::core::primitive::i64),
        Type::Float => quote!(::core::primitive::f64),
        Type::String => quote!(::std::string::String),
        Type::Date => quote!(::xrack_runtime::Date),
        Type::Time => quote!(::xrack_runtime::Time),
        Type::ColorScheme => quote!(::xrack_runtime::ColorScheme),
        Type::Length => quote!(::xrack_runtime::Length),
        Type::Color => quote!(::xrack_runtime::Color),
        // End generated host types
        Type::StyledText => quote!(::xrack_runtime::StyledText),
        Type::IntList => quote!(::xrack_runtime::VecModel<::core::primitive::i64>),
        Type::DateList => quote!(::xrack_runtime::VecModel<::xrack_runtime::Date>),
        Type::StringList => quote!(::xrack_runtime::VecModel<::std::string::String>),
        Type::Record(name) => {
            let name = ident(name);
            quote!(#name)
        }
        Type::RecordList(name) => {
            let name = ident(name);
            quote!(::xrack_runtime::VecModel<#name>)
        }
        Type::Vector3D => quote!(::xrack_runtime::Vector3D),
        Type::Quaternion3D => quote!(::xrack_runtime::Quaternion3D),
        Type::RotationTrack3D => quote!(::xrack_runtime::RotationTrack3D),
        Type::Hit3D => quote!(::xrack_runtime::Hit3D),
        Type::Hit3DList => quote!(::xrack_runtime::VecModel<::xrack_runtime::Hit3D>),
        Type::PhysicsContact3D => quote!(::xrack_runtime::PhysicsContact3D),
        Type::PhysicsHit3D => quote!(::xrack_runtime::PhysicsHit3D),
        Type::PhysicsContact3DList => {
            quote!(::xrack_runtime::VecModel<::xrack_runtime::PhysicsContact3D>)
        }
        Type::PhysicsHit3DList => {
            quote!(::xrack_runtime::VecModel<::xrack_runtime::PhysicsHit3D>)
        }
        Type::Bounds2D => quote!(::xrack_runtime::Bounds2D),
        Type::ViewRay3D => quote!(::xrack_runtime::ViewRay3D),
        Type::ProjectedPoint3D => quote!(::xrack_runtime::ProjectedPoint3D),
        Type::SurfaceAnchor3D => quote!(::xrack_runtime::SurfaceAnchor3D),
        Type::RenderStats3D => quote!(::xrack_runtime::RenderStats3D),
        Type::Instance3D => quote!(::xrack_runtime::Instance3D),
        Type::InstanceTable3D => quote!(::xrack_runtime::InstanceTable3D),
        Type::TextureData2D => quote!(::xrack_runtime::TextureData2D),
        Type::TextureData3D => quote!(::xrack_runtime::TextureData3D),
        Type::MeshAsset3D => quote!(::xrack_runtime::MeshAsset3D),
        Type::MeshNode3D => quote!(::xrack_runtime::MeshNode3D),
        Type::MeshMaterial3D => quote!(::xrack_runtime::MeshMaterial3D),
        Type::Bounds3D => quote!(::xrack_runtime::Bounds3D),
        Type::WalkResult3D => quote!(::xrack_runtime::WalkResult3D),
        Type::PhysicsWorld3D => quote!(::xrack_runtime::PhysicsWorld3D),
        Type::SceneModel3D => quote!(::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>),
        Type::Vector2D => quote!(::xrack_runtime::Vector2D),
        Type::Transform2D => quote!(::xrack_runtime::Transform2D),
        Type::Transform3D => quote!(::xrack_runtime::Transform3D),
        Type::Percent => quote!(::xrack_runtime::Percent),
        Type::Brush => quote!(::xrack_runtime::Brush),
        Type::Image => quote!(::xrack_runtime::Image),
        Type::LogLevel => quote!(::xrack_runtime::LogLevel),
        Type::ImageFit => quote!(::xrack_runtime::ImageFit),
        Type::ImageTileMode => quote!(::xrack_runtime::ImageTileMode),
        Type::ImageHorizontalAlignment => quote!(::xrack_runtime::ImageHorizontalAlignment),
        Type::ImageVerticalAlignment => quote!(::xrack_runtime::ImageVerticalAlignment),
        Type::ImageRendering => quote!(::xrack_runtime::ImageRendering),
        Type::ButtonDisplay => quote!(::xrack_runtime::ButtonDisplay),
        Type::Orientation => quote!(::xrack_runtime::Orientation),
        Type::FlickDirection => quote!(::xrack_runtime::FlickDirection),
        Type::FlickBoundsBehavior => quote!(::xrack_runtime::FlickBoundsBehavior),
        Type::FlickBoundsMovement => quote!(::xrack_runtime::FlickBoundsMovement),
        Type::LayoutDirection => quote!(::xrack_runtime::LayoutDirection),
        Type::FlexboxLayoutDirection => quote!(::xrack_runtime::FlexboxLayoutDirection),
        Type::FlexboxLayoutWrap => quote!(::xrack_runtime::FlexboxLayoutWrap),
        Type::DialInputMode => quote!(::xrack_runtime::DialInputMode),
        Type::ScrollBarPolicy => quote!(::xrack_runtime::ScrollBarPolicy),
        Type::ScrollSnapMode => quote!(::xrack_runtime::ScrollSnapMode),
        Type::ScrollAlignment => quote!(::xrack_runtime::ScrollAlignment),
        Type::TextWrap => quote!(::xrack_runtime::TextWrap),
        Type::MouseSelectionMode => quote!(::xrack_runtime::MouseSelectionMode),
        Type::InputValidity => quote!(::xrack_runtime::InputValidity),
        Type::TextHorizontalAlignment => quote!(::xrack_runtime::TextHorizontalAlignment),
        Type::TextVerticalAlignment => quote!(::xrack_runtime::TextVerticalAlignment),
        Type::TextOverflow => quote!(::xrack_runtime::TextOverflow),
        Type::InputType => quote!(::xrack_runtime::InputType),
        Type::InputPurpose => quote!(::xrack_runtime::InputPurpose),
        Type::KeyboardCapitalization => quote!(::xrack_runtime::KeyboardCapitalization),
        Type::ReturnKey => quote!(::xrack_runtime::ReturnKey),
        Type::AccessibleLive => quote!(::xrack_runtime::AccessibleLive),
        Type::CursorShape => quote!(::xrack_runtime::CursorShape),
        Type::ApplicationState => quote!(::xrack_runtime::ApplicationState),
        Type::SceneToneMap => quote!(::xrack_runtime::SceneToneMap),
        Type::FileDialogMode => quote!(::xrack_runtime::FileDialogMode),
        Type::MessageLevel => quote!(::xrack_runtime::MessageLevel),
        Type::MessageButtons => quote!(::xrack_runtime::MessageButtons),
        Type::CheckState => quote!(::xrack_runtime::CheckState),
        Type::DialogRole => quote!(::xrack_runtime::DialogRole),
        Type::StandardButtonKind => quote!(::xrack_runtime::StandardButtonKind),
        Type::SwipeSide => quote!(::xrack_runtime::SwipeSide),
        Type::DragAction => quote!(::xrack_runtime::DragAction),
        Type::KeyEvent => quote!(::xrack_runtime::KeyEvent),
        Type::WheelEvent => quote!(::xrack_runtime::WheelEvent),
        Type::PointerEvent => quote!(::xrack_runtime::PointerEvent),
        Type::PointerEventKind => quote!(::xrack_runtime::PointerEventKind),
        Type::PointerButton => quote!(::xrack_runtime::PointerButton),
        Type::PointerButtons => quote!(::xrack_runtime::PointerButtons),
        Type::TouchPoint => quote!(::xrack_runtime::TouchPoint),
        Type::TouchPoints => quote!(::xrack_runtime::TouchPoints),
        Type::KeyModifiers => quote!(::xrack_runtime::KeyModifiers),
        Type::EventResult => quote!(::xrack_runtime::EventResult),
        Type::FocusReason => quote!(::xrack_runtime::FocusReason),
        Type::DrawerEdge => quote!(::xrack_runtime::DrawerEdge),
        Type::PopupPlacement => quote!(::xrack_runtime::PopupPlacement),
        Type::SelectionTarget => quote!(::xrack_runtime::SelectionTarget),
        Type::SelectionGesture => quote!(::xrack_runtime::SelectionGesture),
        Type::Font => quote!(::xrack_runtime::Font),
        Type::LayoutAlignment => quote!(::xrack_runtime::LayoutAlignment),
        Type::CrossAxisAlignment => quote!(::xrack_runtime::CrossAxisAlignment),
        Type::GradientStop => quote!(::xrack_runtime::GradientStop),
    }
}

pub(super) fn signal_payload<T: quote::ToTokens>(items: &[T]) -> TokenStream {
    match items {
        [item] => quote!(#item),
        _ => quote!((#(#items),*)),
    }
}

pub(super) fn host_ty(t: &Type) -> TokenStream {
    if let Some(item) = t.list_item() {
        let item = ty(&item);
        quote!(::std::vec::Vec<#item>)
    } else {
        ty(t)
    }
}

pub(super) fn table_history_payload_size(value: TokenStream, ty: &Type) -> Option<TokenStream> {
    match ty {
        Type::String
        | Type::Font
        | Type::KeyEvent
        | Type::StyledText
        | Type::Brush
        | Type::Record(_) => {
            Some(quote!(::xrack_runtime::TableHistoryPayload::history_payload_bytes(#value)))
        }
        _ => None,
    }
}

pub(super) fn enum_binding_ident(name: &str) -> Ident {
    format_ident!("__xr_variant_{}", name)
}

pub(super) fn enum_variant_tokens(
    ty: &Ident,
    schema: &xrack_syntax::ast::EnumVariantSchema,
    fields: &[(Ident, TokenStream)],
) -> Result<TokenStream, String> {
    use xrack_syntax::ast::EnumShape;
    if fields.len() != schema.fields.len() {
        return Err(format!("wrong payload field count for {}", schema.name));
    }
    let variant = ident(&schema.name);
    Ok(match schema.shape {
        EnumShape::Unit => quote!(#ty::#variant),
        EnumShape::Tuple => {
            let values = fields.iter().map(|(_, value)| value);
            quote!(#ty::#variant(#(#values),*))
        }
        EnumShape::Named => {
            let fields = fields.iter().map(|(name, value)| quote!(#name: #value));
            quote!(#ty::#variant { #(#fields),* })
        }
    })
}

pub(super) fn to_host(value: TokenStream, t: &Type) -> TokenStream {
    if t.list_item().is_some() {
        quote!((#value).into_snapshot())
    } else {
        value
    }
}

pub(super) fn from_host(value: TokenStream, t: &Type) -> TokenStream {
    if *t == Type::TouchPoints {
        quote!(::xrack_runtime::TouchPoints::from(#value))
    } else if t.list_item().is_some() {
        quote!(::xrack_runtime::VecModel::from(#value))
    } else {
        value
    }
}

pub(super) fn value_type(op: OperationRef<'_>) -> Result<Type, String> {
    if op.result_count() != 1 {
        return Err(format!("{} must produce one XR value", op.name()));
    }
    op.result(0)
        .ok_or("missing XR value")?
        .xr_type()
        .map_err(|error| format!("{} has unsupported {error}", op.name()))
}

// MLIR may fold Math constants into scalar or geometry literals. Keep
// exact matches symbolic in Rust, without rounding adjacent float values.
fn float_literal(value: f64) -> TokenStream {
    let constant = match value.abs() {
        std::f64::consts::PI => quote!(::core::f64::consts::PI),
        std::f64::consts::TAU => quote!(::core::f64::consts::TAU),
        std::f64::consts::E => quote!(::core::f64::consts::E),
        std::f64::consts::FRAC_PI_2 => quote!(::core::f64::consts::FRAC_PI_2),
        std::f64::consts::FRAC_1_SQRT_2 => quote!(::core::f64::consts::FRAC_1_SQRT_2),
        // A decimal like 3.14 may be an authored coordinate rather than pi.
        // Preserve folded values (including adjacent trigonometric results)
        // exactly without producing an approximate Rust math constant.
        _ if value.fract() != 0.0 => {
            let bits = value.to_bits();
            return quote!(::core::primitive::f64::from_bits(#bits));
        }
        _ => {
            let number = Literal::f64_suffixed(value);
            return quote!(#number);
        }
    };
    if value.is_sign_negative() {
        quote!((-#constant))
    } else {
        constant
    }
}

pub(super) fn literal(spelling: &str, ty: Type) -> Result<TokenStream, String> {
    use xrack_resources::literal::Literal as XrLiteral;

    Ok(match xrack_resources::literal::decode(&ty, spelling)? {
        XrLiteral::Int(value) => {
            let number = Literal::i64_suffixed(value);
            quote!(#number)
        }
        XrLiteral::Float(value) => float_literal(value),
        XrLiteral::Length(value) => {
            let number = float_literal(value.0);
            quote!(::xrack_runtime::Length(#number))
        }
        XrLiteral::Point2D(value) => {
            let [x, y] = [value.x.0, value.y.0].map(float_literal);
            quote!(::xrack_runtime::Point2D::new(::xrack_runtime::Length(#x), ::xrack_runtime::Length(#y)))
        }
        XrLiteral::Point3D(value) => {
            let [x, y, z] = [value.x, value.y, value.z].map(float_literal);
            quote!(::xrack_runtime::Point3D::new(#x, #y, #z))
        }
        XrLiteral::Vector3D(value) => {
            let [x, y, z] = [value.x, value.y, value.z].map(float_literal);
            quote!(::xrack_runtime::Vector3D::new(#x, #y, #z))
        }
        XrLiteral::Quaternion3D(value) => {
            let [x, y, z, w] = value.map(float_literal);
            quote!(::xrack_runtime::Quaternion3D::new(#x, #y, #z, #w))
        }
        XrLiteral::RotationTrack3D(keys) => {
            let keys = keys.into_iter().map(|key| {
                let [time, x, y, z, w] = key.map(float_literal);
                quote!((#time, ::xrack_runtime::Quaternion3D::new(#x, #y, #z, #w)))
            });
            quote!({
                static __XR_TRACK: ::std::sync::LazyLock<::xrack_runtime::RotationTrack3D> =
                    ::std::sync::LazyLock::new(|| {
                        ::xrack_runtime::RotationTrack3D::new(::std::vec![#(#keys),*])
                    });
                ::core::clone::Clone::clone(&*__XR_TRACK)
            })
        }
        XrLiteral::TextureData2D(width, height, pixels) => {
            let pixels = Literal::byte_string(&pixels);
            quote!({
                static __XR_TEXTURE_DATA: ::std::sync::LazyLock<::xrack_runtime::TextureData2D> =
                    ::std::sync::LazyLock::new(|| {
                        ::xrack_runtime::TextureData2D::from_rgba8(#width, #height, (#pixels).to_vec())
                    });
                ::core::clone::Clone::clone(&*__XR_TEXTURE_DATA)
            })
        }
        XrLiteral::TextureData3D([w, h, d], voxels) => {
            let voxels = Literal::byte_string(&voxels);
            quote!({
                static __XR_VOLUME_DATA: ::std::sync::LazyLock<::xrack_runtime::TextureData3D> =
                    ::std::sync::LazyLock::new(|| {
                        ::xrack_runtime::TextureData3D::from_rgba8(#w, #h, #d, (#voxels).to_vec())
                    });
                ::core::clone::Clone::clone(&*__XR_VOLUME_DATA)
            })
        }
        XrLiteral::Vector2D(value) => {
            let [x, y] = [value.x.0, value.y.0].map(float_literal);
            quote!(::xrack_runtime::Vector2D::new(::xrack_runtime::Length(#x), ::xrack_runtime::Length(#y)))
        }
        XrLiteral::Transform2D(value) => {
            let coeffs = value.coefficients().map(float_literal);
            quote!(::xrack_runtime::Transform2D::from_coefficients([#(#coeffs),*]))
        }
        XrLiteral::Transform3D(value) => {
            let coeffs = value.coefficients().map(float_literal);
            quote!(::xrack_runtime::Transform3D::from_coefficients([#(#coeffs),*]))
        }
        XrLiteral::Percent(value) => {
            let number = float_literal(value.0);
            quote!(::xrack_runtime::Percent(#number))
        }
        XrLiteral::Bool(value) => quote!(#value),
        XrLiteral::String(value) => quote!(::std::string::String::from(#value)),
        XrLiteral::Color(color) => {
            let rgba = Literal::u32_suffixed(color.0);
            quote!(::xrack_runtime::Color(#rgba))
        }
        XrLiteral::Enum { rust_variant, .. } => {
            let variant = format_ident!("{rust_variant}");
            let enum_type = self::ty(&ty);
            quote!(#enum_type::#variant)
        }
        XrLiteral::Default(_) => {
            let ty = self::ty(&ty);
            quote!(<#ty as ::core::default::Default>::default())
        }
    })
}

pub(super) fn binary_operator(operator: BinaryOperator) -> TokenStream {
    use BinaryOperator::*;
    match operator {
        Add => quote!(+),
        Subtract => quote!(-),
        Multiply => quote!(*),
        Divide => quote!(/),
        Remainder => quote!(%),
        Equal => quote!(==),
        NotEqual => quote!(!=),
        Less => quote!(<),
        LessEqual => quote!(<=),
        Greater => quote!(>),
        GreaterEqual => quote!(>=),
        And => quote!(&&),
        Or => quote!(||),
    }
}

// A previously valid signal named emit-foo keeps its accessor when foo is
// also declared. AOT and live hosts choose the same disambiguated emitter.
pub(super) fn signal_emitter(component: OperationRef<'_>, name: &str) -> Ident {
    let mut candidate = format!("emit_{}", rust_name(name));
    while component.children_of(OperationKind::Callback).any(|op| {
        op.attribute("xr.signal") == Some("true")
            && op
                .attribute("name")
                .is_some_and(|n| rust_name(n) == candidate)
    }) {
        candidate.push('_');
    }
    format_ident!("{candidate}")
}
