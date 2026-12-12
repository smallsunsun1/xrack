//! Binding access and types resolve the same declaration used by the editor.
use super::*;
pub use xrack_syntax::item_schema::BindingTarget;
use xrack_syntax::item_schema::{Access, PropertyType};
pub struct BuiltinProperty {
    pub ty: Type,
    pub writable: bool,
}
pub fn builtin_property(kind: &str, name: &str) -> Option<Type> {
    item_builtin_property(ItemKind::from_name(kind)?, name)
}
pub fn item_builtin_property(kind: ItemKind, name: &str) -> Option<Type> {
    let decl = kind.declaration().property(name)?;
    decl.is_visual_binding().then(|| decl.ty())
}
pub fn builtin_property_info(kind: &str, name: &str) -> Option<BuiltinProperty> {
    let decl = ItemKind::from_name(kind)?.declaration().property(name)?;
    (decl.access != Access::Internal).then(|| BuiltinProperty {
        ty: decl.ty(),
        writable: decl.bindable(),
    })
}
pub fn builtin_read_only_property(kind: &str, name: &str) -> Option<Type> {
    ItemKind::from_name(kind)?
        .declaration()
        .read_only_type(name)
}
pub fn binding_target(kind: ItemKind, name: &str) -> Option<BindingTarget> {
    match kind.declaration().property(name)?.rule {
        PropertyType::Target(target) => Some(target),
        _ => None,
    }
}

pub fn two_way_type(kind: &str, name: &str, choice: Option<&Type>) -> Option<Type> {
    let property = ItemKind::from_name(kind)?.declaration().property(name)?;
    if property.access != Access::TwoWay {
        return None;
    }
    if property.rule == PropertyType::ValueRole
        && let Some(ty) = choice
    {
        return Some(ty.clone());
    }
    Some(property.ty())
}
