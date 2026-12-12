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

/// Additional wire types for properties whose concrete models are resolved
/// by the dialect's structural verifiers. Shared by lowering and the native
/// verifier generator so record and list exceptions cannot drift.
pub fn accepts_projection(
    kind: ItemKind,
    id: PropertyId,
    record_combo: bool,
    actual: &Type,
) -> bool {
    use PropertyId as Prop;
    matches!(
        kind,
        ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
    ) && record_combo
        && id == Prop::CURRENT_VALUE
        || id == Prop::MODEL
            && matches!(
                kind,
                ItemKind::ComboBox
                    | ItemKind::Tumbler
                    | ItemKind::PathView
                    | ItemKind::StandardListView
                    | ItemKind::StandardTableView
                    | ItemKind::SceneView3D
            )
            && matches!(actual, Type::RecordList(_))
        || kind == ItemKind::Rectangle
            && matches!(
                id,
                Prop::CANVAS_COMMANDS
                    | Prop::CANVAS_REQUEST_COMMANDS
                    | Prop::CANVAS_REQUEST_SOURCES
                    | Prop::CANVAS_IMAGE_REQUESTS
            )
            && matches!(actual, Type::RecordList(_))
        || kind == ItemKind::FocusScope
            && id == Prop::GAME_ACTIONS
            && matches!(actual, Type::RecordList(_))
        || kind == ItemKind::CustomRender
            && id == Prop::SHADER_UNIFORMS
            && matches!(actual, Type::Record(_))
        || matches!(
            kind,
            ItemKind::Model3D | ItemKind::Path3D | ItemKind::Decal3D
        ) && id == Prop::MATERIAL
            && *actual == Type::MeshMaterial3D
        || kind == ItemKind::Path3D
            && (id == Prop::PATH_POINTS && matches!(actual, Type::RecordList(_))
                || id == Prop::MATERIAL && matches!(actual, Type::Record(_)))
        || kind == ItemKind::Decal3D && id == Prop::MATERIAL && matches!(actual, Type::Record(_))
        || matches!(
            (kind, id),
            (ItemKind::Camera3D, Prop::CAMERA_PROJECTION)
                | (ItemKind::RigidBody3D, Prop::INERTIA_MATRIX)
                | (
                    ItemKind::RigidBody3D | ItemKind::CharacterController3D,
                    Prop::PHYSICS_MATERIAL
                )
        ) && matches!(actual, Type::Record(_))
        || kind == ItemKind::Model3D
            && matches!(
                id,
                Prop::GEOMETRY
                    | Prop::MORPH_WEIGHTS
                    | Prop::MATERIAL
                    | Prop::MATERIAL_SLOTS
                    | Prop::INSTANCE_DATA
                    | Prop::RANDOM_INSTANCES
            )
            && matches!(actual, Type::Record(_))
        || kind == ItemKind::Model3D
            && matches!(
                id,
                Prop::ANIMATION_LAYERS
                    | Prop::ANIMATION_NODE_OVERRIDES
                    | Prop::SKIN_JOINTS
                    | Prop::IMPORTED_CAMERA_OVERRIDES
                    | Prop::IMPORTED_LIGHT_OVERRIDES
            )
            && matches!(actual, Type::RecordList(_))
        || kind == ItemKind::SceneView3D && id == Prop::MODEL && *actual == Type::SceneModel3D
        || matches!(
            kind,
            ItemKind::Window | ItemKind::ApplicationWindow | ItemKind::SceneView3D
        ) && id == Prop::PRELOAD_TEXTURES
            && matches!(actual, Type::RecordList(_))
        || kind == ItemKind::SceneView3D
            && matches!(
                id,
                Prop::ENVIRONMENT_SETTINGS
                    | Prop::ENVIRONMENT_SKY
                    | Prop::SKYBOX_SKY
                    | Prop::SCISSOR_RECT
                    | Prop::RENDER_MODELS
                    | Prop::SCENE_EFFECT_UNIFORMS
            )
            && matches!(actual, Type::Record(_))
        || kind == ItemKind::SceneView3D
            && matches!(
                id,
                Prop::LIGHTS
                    | Prop::REFLECTION_PROBES
                    | Prop::FOG_VOLUMES
                    | Prop::SCENE_EFFECTS
                    | Prop::SCENE_CAPTURES
                    | Prop::SECTION_PLANES
                    | Prop::PARTICLE_EMITTERS
                    | Prop::PARTICLE_INSTANCE_MODELS
                    | Prop::PARTICLE_AFFECTORS
            )
            && matches!(actual, Type::RecordList(_))
}
