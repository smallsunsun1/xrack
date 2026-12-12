use super::PropertyId;
use crate::semantic as sem;
use xrack_syntax::{ast::Type, builtins::ItemKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyType {
    Fixed,
    ChoiceModel,
    ValueRole,
    Target(sem::BindingTarget),
    SceneModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    ReadOnly,
    Effective,
    Committed,
    Offset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyAccess {
    pub bindable: bool,
    pub readable: Option<ReadKind>,
    pub two_way: bool,
    pub animatable: bool,
}

#[derive(Clone, Debug)]
pub struct PropertySpec {
    pub id: PropertyId,
    pub ty: Type,
    pub type_rule: PropertyType,
    pub access: PropertyAccess,
}

impl PropertySpec {
    pub fn name(&self) -> &'static str {
        self.id.name()
    }

    pub(super) fn resolve(item: ItemKind, id: PropertyId) -> Option<Self> {
        let kind = item.name();
        let name = id.name();
        let prop = sem::builtin_property_info(kind, name)?;
        let type_rule = match (item, name) {
            (ItemKind::ComboBox | ItemKind::PathView | ItemKind::Tumbler, "current-value") => {
                PropertyType::ValueRole
            }
            (ItemKind::ComboBox | ItemKind::PathView | ItemKind::Tumbler, "model") => {
                PropertyType::ChoiceModel
            }
            (ItemKind::SceneView3D, "model") => PropertyType::SceneModel,

            _ => sem::binding_target(item, name).map_or(PropertyType::Fixed, PropertyType::Target),
        };
        let readable = if sem::numeric_control_property(kind, name).is_some() {
            Some(ReadKind::Committed)
        } else if sem::viewport_offset_property(kind, name) {
            Some(ReadKind::Offset)
        } else if sem::toggle_state_property(kind, name).is_some()
            || sem::button_checked_property(kind, name)
            || sem::radio_checked_property(kind, name)
            || sem::combo_state_property(kind, name).is_some()
            || matches!(
                (item, name),
                (
                    ItemKind::ScrollBar | ItemKind::ScrollIndicator,
                    "position" | "size"
                )
            )
        {
            Some(ReadKind::Effective)
        } else if !prop.writable || matches!((item, name), (ItemKind::ActionGroup, "current-value"))
        {
            Some(ReadKind::ReadOnly)
        } else {
            None
        };
        Some(Self {
            id,
            ty: prop.ty,
            type_rule,
            access: PropertyAccess {
                bindable: prop.writable,
                readable,
                two_way: prop.writable && sem::two_way_type(kind, name, None).is_some(),
                animatable: prop.writable
                    && sem::item_animation_target_error(item, name, false).is_none(),
            },
        })
    }

    /// An ordinary binding does not automatically grant a readable member.
    pub fn resolved_type<'a>(&'a self, role: Option<&'a Type>) -> Option<&'a Type> {
        match self.type_rule {
            PropertyType::ValueRole => role,
            _ => Some(&self.ty),
        }
    }

    pub fn type_label(&self, role: Option<&Type>) -> String {
        match self.type_rule {
            PropertyType::ChoiceModel => "[string] or [Record]".into(),
            PropertyType::ValueRole => role
                .map(|v| v.name().into_owned())
                .unwrap_or_else(|| "type determined by value-role".into()),
            PropertyType::Target(target) => match target {
                sem::BindingTarget::Action => "Action id",
                sem::BindingTarget::ActionGroup => "ActionGroup id",
                sem::BindingTarget::GroupValue => "unique string in the ActionGroup",
                sem::BindingTarget::Viewport => "Viewport id",
                sem::BindingTarget::Pane => "direct pane id",
            }
            .into(),
            PropertyType::SceneModel => "scene record list or scenemodel3d".into(),
            PropertyType::Fixed if self.ty == Type::StringList => "[string]".into(),
            PropertyType::Fixed => self.ty.name().into_owned(),
        }
    }
}
