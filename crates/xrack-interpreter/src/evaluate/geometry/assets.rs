use super::*;
use xrack_syntax::builtins::GeometryFunction::*;

pub(super) fn material(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (MaterialMapNames3D, [Value::MeshMaterial3D(material)]) => {
            Value::StringModel(material.map_names())
        }
        (MaterialMap3D, [Value::MeshMaterial3D(material), Value::String(role)]) => {
            material.map(role).into()
        }
        (
            MaterialWithMap3D,
            [
                Value::MeshMaterial3D(material),
                Value::String(role),
                Value::TextureData2D(map),
            ],
        ) => material.with_map(role, map).into(),
        (MaterialWithoutMap3D, [Value::MeshMaterial3D(material), Value::String(role)]) => {
            material.without_map(role).into()
        }
        (CreateMaterial3D, [properties @ Value::Record(_)]) => {
            xrack_runtime::MeshMaterial3D::from_style(program.material_style(properties)).into()
        }
        (
            MaterialWithProperties3D,
            [
                Value::MeshMaterial3D(material),
                properties @ Value::Record(_),
            ],
        ) => material
            .with_style(program.material_style(properties))
            .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn mesh(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match inputs {
        [asset, args @ ..] if kind.uses_mesh_asset() => {
            let asset = match asset {
                Value::String(key) => program.scene_assets.meshes.get(key),
                Value::MeshAsset3D(asset) => asset.asset(),
                _ => return Err(evaluation("invalid mesh asset query")),
            };
            match (kind, args) {
                (MeshNode3D, [Value::String(selector)]) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.node(selector)
                    })
                    .into(),
                (MeshNode3D, [Value::Int(index)]) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.node_at(*index)
                    })
                    .into(),
                (MeshNodeIndices3D, []) => Value::IntModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.node_indices("all")
                    }),
                ),
                (MeshNodeIndices3D, [Value::String(kind)]) => Value::IntModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.node_indices(kind)
                    }),
                ),
                (MeshMaterial3D, [Value::String(slot)]) => asset
                    .map_or_else(xrack_runtime::MeshMaterial3D::default, |asset| {
                        asset.material(slot, "")
                    })
                    .into(),
                (MeshMaterial3D, [Value::String(slot), Value::String(variant)]) => asset
                    .map_or_else(xrack_runtime::MeshMaterial3D::default, |asset| {
                        asset.material(slot, variant)
                    })
                    .into(),
                (MeshMaterialSlots3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_slot_selectors("")
                    }),
                ),
                (MeshMaterialSlots3D, [Value::String(variant)]) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_slot_selectors(variant)
                    }),
                ),
                (MeshMaterialVariants3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.material_variant_selectors()
                    }),
                ),
                (MeshAnimationClips3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.animation_clip_selectors()
                    }),
                ),
                (MeshTextureSelectors3D, []) => Value::StringModel(
                    asset.map_or_else(xrack_runtime::VecModel::default, |asset| {
                        asset.texture_selectors()
                    }),
                ),
                (MeshTexture3D, [Value::String(selector)]) => asset
                    .map_or_else(xrack_runtime::TextureData2D::default, |asset| {
                        asset.texture(selector)
                    })
                    .into(),
                (MeshAnimationDuration3D, [Value::String(clip)]) => asset
                    .map_or(0.0, |asset| asset.animation_duration(clip))
                    .into(),
                (
                    MeshAnimationNode3D,
                    [
                        Value::String(clip),
                        Value::Float(time),
                        Value::String(selector),
                    ],
                ) => asset
                    .map_or_else(xrack_runtime::MeshNode3D::default, |asset| {
                        asset.animation_node(clip, *time, selector)
                    })
                    .into(),
                _ => return Err(evaluation("invalid mesh asset query arguments")),
            }
        }
        _ => return Err(invalid_operands()),
    })
}
