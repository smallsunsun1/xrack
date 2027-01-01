//! Generate public, typed keys for every receiver, including delegates. A
//! set of identical keys shared by 100 controls is compiled only once.
use super::*;
use xrack_syntax::item_schema::fields::{FieldGroup, field_name, module_name};

struct FieldKey {
    id: PropertyId,
    ty: String,
    access: &'static str,
}

impl FieldKey {
    fn new(decl: &PropertyDecl) -> Result<Self> {
        let id = PropertyId::parse(decl.name).ok_or(decl.name)?;
        let ty = match decl.scene_input() {
            SceneInput::Computed => "Computed".to_string(),
            SceneInput::Projected if decl.plan != BindingPlan::Direct => {
                projected_type(id, decl.plan)?
            }
            SceneInput::Projected => match decl.ty() {
                Type::StringList => "Vec<String>".into(),
                Type::DateList => "Vec<crate::Date>".into(),
                Type::IntList => "Vec<i64>".into(),
                Type::SceneModel3D => "std::sync::Arc<crate::scene3d::SceneModel>".into(),
                ty => format!("crate::{}", ty.variant_name()),
            },
            SceneInput::Bool => "bool".into(),
            SceneInput::Number => "f64".into(),
            SceneInput::Integer => "i64".into(),
            SceneInput::Dimension => "crate::Dimension".into(),
            SceneInput::Color => "crate::Color".into(),
            SceneInput::Text => "String".into(),
            SceneInput::Brush => "crate::Brush".into(),
            SceneInput::ValueRole => "crate::Value".into(),
            SceneInput::Choice => "crate::ChoiceSnapshot".into(),
        };
        let access = if decl.writable_scene_input() {
            "Writable"
        } else {
            "ReadOnly"
        };
        Ok(Self { id, ty, access })
    }

    fn emit(&self, out: &mut String) -> Result<()> {
        let Self { id, ty, access } = self;
        let name = field_name(*id);
        let key = match id.symbol() {
            Some(symbol) => format!("crate::PropertyId::{symbol}.into()"),
            None => format!("crate::scene_key!({:?})", id.name()),
        };
        writeln!(
            out,
            "pub const {name}: SceneField<{ty},{access}> = SceneField::new(&OWNERS, || {key});"
        )?;
        Ok(())
    }
}

// Each projector chooses a scene payload, not the type of the XR expression.
// Grouped commands and wheels are installed on the node's own view state.
fn projected_type(id: PropertyId, plan: BindingPlan) -> Result<String> {
    use BindingPlan as P;
    use PropertyId as Id;
    let tag = match plan {
        P::Direct | P::Combo => {
            return Err(format!("unexpected projector for {}", id.name()).into());
        }
        P::Canvas | P::Wheel => return Ok("Projection".into()),
        P::GameActions => return Ok("crate::RecordList".into()),
        P::Settings | P::Uniforms | P::Scissor => return Ok("crate::RecordValue".into()),
        P::RandomInstances => return Ok("crate::InstanceTable3D".into()),
        P::TileStream => return Ok("Vec<i64>".into()),
        P::SceneModel | P::PreloadModel => {
            return Ok("std::sync::Arc<crate::scene3d::SceneModel>".into());
        }
        P::ModelList => match id {
            Id::ANIMATION_LAYERS => "SpatialAnimationLayers",
            Id::ANIMATION_NODE_OVERRIDES => "SpatialAnimationOverrides",
            Id::IMPORTED_CAMERA_OVERRIDES => "SpatialImportedCameras",
            Id::IMPORTED_LIGHT_OVERRIDES => "SpatialImportedLights",
            Id::SKIN_JOINTS => "SpatialSkinJoints",
            _ => return Err(format!("unhandled model list {}", id.name()).into()),
        },
        P::Material => match id {
            Id::MATERIAL => "SpatialMaterial",
            Id::MATERIAL_SLOTS => "SpatialMaterialSlots",
            _ => return Err(format!("unhandled material {}", id.name()).into()),
        },
        P::Geometry => "SpatialGeometry",
        P::Lights => "SceneLights",
        P::Sky => "SceneSky",
        P::SkyboxTexture => "SceneCubemap",
        P::Reflections => "SceneReflections",
        P::FogVolumes => "SceneFogVolumes",
        P::SectionPlanes => "SceneSectionPlanes",
        P::Effects => "SceneEffects",
        P::PreloadTextures => "ScenePreloadTextures",
        P::PreloadMeshes => "ScenePreloadMeshes",
        P::Captures => "SceneCaptures",
        P::RenderModels => "SceneRenderModels",
        P::Emitters => "SceneParticleEmitters",
        P::ParticleModels => "SceneParticleInstanceModels",
        P::Affectors => "SceneParticleAffectors",
        P::EmissionTrack => "SceneParticleTrack",
        P::PathPoints => "ScenePathPoints",
        P::Environment => "SceneEnvironment",
    };
    Ok(format!("crate::value::prepared::{tag}"))
}

/// A convenience setter can span several aliases. Select the same typed
/// keys as direct writes, including differences in access and value type.
pub(super) fn writers(groups: &[FieldGroup], family: Family, id: PropertyId) -> Result<String> {
    let source = family
        .owners
        .iter()
        .find_map(|k| {
            k.declaration()
                .property_by_id(id)
                .filter(|p| p.writable_scene_input())
        })
        .ok_or(id.name())?;
    let mut fields = Vec::new();
    for group in groups {
        if !family.common() && !group.owners.iter().any(|k| family.owners.contains(k)) {
            continue;
        }
        if !group.fields.iter().any(|p| {
            p.name == source.name
                && p.writable_scene_input()
                && p.scene_input() == source.scene_input()
                && p.ty() == source.ty()
        }) {
            continue;
        }
        let owner = group
            .owners
            .iter()
            .find(|k| family.owners.contains(k))
            .copied()
            .unwrap_or(group.owners[0]);
        fields.push(format!(
            "fields::{}::{}",
            module_name(owner),
            field_name(id)
        ));
    }
    if fields.is_empty() {
        return Err(format!("missing generated setter {}.{}", family.name, id.name()).into());
    }
    Ok(format!("[{}]", fields.join(",")))
}

pub(super) fn emit(out: &mut String, groups: Vec<FieldGroup>) -> Result<()> {
    let mut modules = BTreeMap::new();
    for kind in ItemKind::language_items() {
        if modules.insert(module_name(kind), kind).is_some() {
            return Err(format!("field namespace collision on {kind}").into());
        }
    }
    out.push_str("pub mod fields {\npub use crate::value::prepared;\npub use super::super::field::{Computed,Projection,ReadOnly,Writable};\n");
    let mut exports = BTreeMap::<_, Vec<_>>::new();
    let mut verify = String::from(
        "#[cfg(test)] pub(in crate::node::properties) fn entries(visit:&mut dyn FnMut(crate::PropertyKey<'static>, fn(crate::ItemKind)->bool, bool)) {\n",
    );
    for (i, group) in groups.into_iter().enumerate() {
        let kinds = group.owners;
        for &kind in &kinds {
            exports.entry(kind).or_default().push(i);
        }
        let first = kinds[0];
        let materialized = kinds
            .iter()
            .map(|kind| {
                let (target, _) =
                    xrack_syntax::builtins::scene_element(kind.delegate_base().unwrap_or(*kind));
                format!("crate::ItemKind::{target}")
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join("|");
        let pattern = kinds
            .into_iter()
            .map(|k| format!("crate::ItemKind::{k}"))
            .collect::<Vec<_>>()
            .join("|");
        writeln!(out, "mod group{i} {{ use super::super::super::field::*;")?;
        writeln!(
            out,
            "const OWNERS: Owners = Owners::new(crate::ItemKind::{first}, |k|matches!(k,{pattern}), |k|matches!(k,{materialized}));"
        )?;
        for decl in group.fields {
            let field = FieldKey::new(decl)?;
            field.emit(out)?;
            let name = field_name(field.id);
            let writable = field.access == "Writable";
            writeln!(
                verify,
                "visit(group{i}::{name}.key(),|k|group{i}::{name}.supports(k),{writable});"
            )?;
        }
        out.push_str("}\n");
    }
    verify.push_str("}\n");
    out.push_str(&verify);
    for (name, kind) in modules {
        writeln!(
            out,
            "/// Typed properties declared on {kind}.\npub mod {name} {{"
        )?;
        for group in exports.remove(&kind).unwrap_or_default() {
            writeln!(out, "pub use super::group{group}::*;")?;
        }
        out.push_str("}\n");
    }
    out.push_str("}\n");
    Ok(())
}
