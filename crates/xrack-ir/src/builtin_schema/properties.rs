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
                sem::BindingTarget::AccessibleLabel => {
                    "Text, Label or StyledText id in the same component"
                }
                sem::BindingTarget::LayoutItem => "visual item id in the same component",
            }
            .into(),
            PropertyType::SceneModel => "scene record list or scenemodel3d".into(),
            PropertyType::Fixed if self.ty == Type::StringList => "[string]".into(),
            PropertyType::Fixed => self.ty.name().into_owned(),
        }
    }
}

/// Additional wire types for properties whose concrete models are resolved
/// by the dialect's structural verifiers. Shared by lowering and the native
/// verifier generator so record and list exceptions cannot drift.
pub fn accepts_projection(
    kind: ItemKind,
    id: PropertyId,
    record_combo: bool,
    actual: &Type,
) -> bool {
    use xrack_syntax::item_schema::BindingPlan as Plan;
    if record_combo
        && id == PropertyId::CURRENT_VALUE
        && matches!(
            kind,
            ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
        )
    {
        return true;
    }
    match Plan::resolve(Some(kind), id) {
        Plan::Direct => {
            id == PropertyId::MODEL
                && matches!(
                    kind,
                    ItemKind::StandardListView | ItemKind::StandardTableView
                )
                && matches!(actual, Type::RecordList(_))
        }
        Plan::Material => {
            matches!(actual, Type::Record(_))
                || (id == PropertyId::MATERIAL && *actual == Type::MeshMaterial3D)
        }
        Plan::SceneModel => matches!(actual, Type::RecordList(_) | Type::SceneModel3D),
        Plan::Geometry
        | Plan::RandomInstances
        | Plan::Settings
        | Plan::Sky
        | Plan::Scissor
        | Plan::RenderModels
        | Plan::Uniforms => matches!(actual, Type::Record(_)),
        Plan::TileStream
        | Plan::PreloadModel
        | Plan::PreloadMeshes
        | Plan::Environment
        | Plan::SkyboxTexture => false,
        Plan::Combo
        | Plan::Wheel
        | Plan::GameActions
        | Plan::ModelList
        | Plan::PreloadTextures
        | Plan::Lights
        | Plan::Emitters
        | Plan::ParticleModels
        | Plan::Affectors
        | Plan::EmissionTrack
        | Plan::PathPoints
        | Plan::SectionPlanes
        | Plan::FogVolumes
        | Plan::Captures
        | Plan::Effects
        | Plan::Reflections
        | Plan::Canvas => matches!(actual, Type::RecordList(_)),
    }
}
