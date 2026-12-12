use super::PropertyId;
use crate::semantic as sem;
pub use xrack_syntax::item_schema::{PropertyType, ReadKind};
use xrack_syntax::{
    ast::Type,
    builtins::ItemKind,
    item_schema::{Access, PropertyDecl},
};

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

    pub(super) fn resolve(item: ItemKind, decl: &PropertyDecl) -> Option<Self> {
        if decl.access == Access::Internal {
            return None;
        }
        let id = PropertyId::parse(decl.name)?;
        Some(Self {
            id,
            ty: decl.ty(),
            type_rule: decl.rule,
            access: PropertyAccess {
                bindable: decl.bindable(),
                readable: decl.read,
                two_way: decl.access == Access::TwoWay,
                animatable: decl.bindable()
                    && sem::item_animation_target_error(item, decl.name, false).is_none(),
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

/// Unknown is reserved for incomplete editor buffers. Compiled bindings and
/// reads use the resolved model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceModel {
    Unknown,
    Strings,
    Count,
    Records,
}

impl ChoiceModel {
    pub fn permits_record(self) -> bool {
        matches!(self, Self::Records | Self::Unknown)
    }
    pub fn permits_binding(self, kind: ItemKind, name: &str) -> bool {
        self.permits_record()
            || !kind
                .declaration()
                .has(xrack_syntax::item_schema::Capability::WheelChoice)
            || name != "current-value"
    }
    pub fn permits_read(self, kind: ItemKind, name: &str) -> bool {
        self.permits_record()
            || !kind
                .declaration()
                .has(xrack_syntax::item_schema::Capability::WheelChoice)
            || !matches!(
                name,
                "count" | "current-index" | "current-text" | "current-value"
            )
    }
}
