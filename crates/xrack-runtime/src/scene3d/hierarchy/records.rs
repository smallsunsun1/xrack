//! Project record lists and authoring inputs into scene definitions.

use super::*;

pub(super) fn scene_reference(name: &str, ids: &HashMap<&str, Option<usize>>) -> Parent {
    if name.is_empty() {
        Parent::Root
    } else {
        ids.get(name)
            .copied()
            .flatten()
            .map_or(Parent::Invalid, Parent::Node)
    }
}

pub(in crate::scene3d) fn record_instance_data(
    value: Option<crate::PropertyRef<'_>>,
) -> Option<[f64; 4]> {
    let Some(crate::PropertyRef::Record(data)) = value else {
        return None;
    };
    Some(
        xrack_syntax::builtins::SCENE_INSTANCE_DATA_FIELDS.map(|name| match data.field(name) {
            Some(Value::Float(value)) => *value,
            _ => 0.0,
        }),
    )
}

#[doc(hidden)]
pub fn record_objects(
    list: &RecordList,
    imported: impl Fn(&str) -> Option<MeshAsset>,
    textures: impl Fn(&str) -> Option<crate::scene3d::TextureAsset3D>,
) -> Arc<SceneModel> {
    prepare_record_scene(
        list,
        imported,
        (textures, |_| None, |_| None),
        (true, true, ScenePreparation::Mountable),
        &SceneMeshInputs::default(),
        (&CameraMatrixCache::new(), &SceneRecordColumns::new()),
        Default::default(),
    )
}

#[doc(hidden)]
pub fn record_cameras(
    list: &RecordList,
    imported: impl Fn(&str) -> Option<MeshAsset>,
) -> Arc<SceneModel> {
    prepare_record_scene(
        list,
        imported,
        (|_| None, |_| None, |_| None),
        (false, true, ScenePreparation::Geometry),
        &SceneMeshInputs::default(),
        (&CameraMatrixCache::new(), &SceneRecordColumns::new()),
        Default::default(),
    )
}

#[doc(hidden)]
pub fn record_scene_geometry<'a>(
    geometry: &'a RecordValue,
    mesh_inputs: &SceneMeshInputs,
    renderables: bool,
    text_fonts: crate::scene3d::SceneTextFonts<'a>,
) -> Option<SceneGeometryInput<'a>> {
    if let Some(Value::RecordList(vertices)) = geometry.field("vertices") {
        let indices = match geometry.field("indices") {
            Some(Value::IntModel(indices)) => SceneMeshIndices::Model(indices),
            Some(Value::IntList(indices)) => SceneMeshIndices::Slice(indices),
            _ => SceneMeshIndices::Sequential,
        };
        let subsets = match geometry.field("subsets") {
            Some(Value::RecordList(subsets)) => {
                mesh_inputs.subsets(subsets.model(), SceneMeshSubset::from_record)
            }
            _ => Some(Vec::new()),
        };
        let topology = match geometry.field("topology") {
            Some(Value::String(name)) => name.as_str(),
            None => "",
            _ => return Some(SceneGeometryInput::Authored(None)),
        };
        let model = |name| match geometry.field(name) {
            Some(Value::RecordList(rows)) => Some(rows.model()),
            _ => None,
        };
        let weights = model("skin-weights");
        let deltas = model("morph-deltas");
        if weights.is_some() || deltas.is_some() {
            mesh_inputs.deformed_geometry(
                vertices.model(),
                indices,
                (topology, subsets),
                SceneMeshVertex::from_record,
                (weights, SceneSkinWeight::from_record),
                (deltas, record_morph_delta),
            )
        } else {
            mesh_inputs.geometry(
                vertices.model(),
                indices,
                (topology, subsets),
                SceneMeshVertex::from_record,
            )
        }
    } else {
        SceneParametricGeometry::from_record(geometry, text_fonts)
            .map(|shape| mesh_inputs.parametric_geometry(shape, renderables))
    }
}

pub(in crate::scene3d) fn prepare_record_scene(
    list: &RecordList,
    imported: impl Fn(&str) -> Option<MeshAsset>,
    (textures, shaders, probes): (
        impl Fn(&str) -> Option<crate::scene3d::TextureAsset3D>,
        impl Fn(&str) -> Option<Arc<str>>,
        impl Fn(&str) -> Option<Arc<crate::scene3d::EnvironmentProbe>>,
    ),
    (renderables, observe_rows, preparation): (bool, bool, ScenePreparation),
    mesh_inputs: &SceneMeshInputs,
    (camera_matrices, fields): (&CameraMatrixCache, &SceneRecordColumns),
    text_fonts: crate::scene3d::SceneTextFonts<'_>,
) -> Arc<SceneModel> {
    prepare_cached_model(
        mesh_inputs.rows.as_ref(),
        list.model(),
        |row| {
            let slots = fields.0.select(&row);
            let field = |name: SceneNodeField| row.field_at(slots[name as usize]);
            let number = |name| match field(name)? {
                Value::Float(value) => Some(*value),
                _ => None,
            };
            let string = |name| match field(name)? {
                Value::String(value) => Some(value.as_str()),
                _ => None,
            };
            let enabled = |name| field(name) != Some(&Value::Bool(false));
            let Value::Color(color) = field(SceneNodeField::Color)? else {
                return None;
            };
            let morph_weights: Vec<_> = match (renderables, field(SceneNodeField::MorphWeights)) {
                (true, Some(Value::Record(weights))) => weights
                    .fields()
                    .filter_map(|(name, value)| match value {
                        Value::Float(value) => Some((name, *value)),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let instance_of = string(SceneNodeField::InstanceOf).unwrap_or_default();
            let geometry = if instance_of.is_empty() {
                match field(SceneNodeField::Geometry) {
                    Some(Value::Record(geometry)) => {
                        record_scene_geometry(geometry, mesh_inputs, renderables, text_fonts)
                    }
                    _ => None,
                }
            } else {
                None
            };
            SceneNodeDefinition {
                id: string(SceneNodeField::Id)?.to_owned(),
                parent: string(SceneNodeField::Parent)
                    .unwrap_or_default()
                    .to_owned(),
                parent_node: string(SceneNodeField::ParentNode)
                    .unwrap_or_default()
                    .to_owned(),
                physics_body: string(SceneNodeField::PhysicsBody).unwrap_or_default(),
                mesh: string(SceneNodeField::Mesh).unwrap_or_default(),
                mesh_asset: match field(SceneNodeField::MeshAsset) {
                    Some(Value::MeshAsset3D(asset)) => Some(asset),
                    _ => None,
                },
                geometry,
                skin_joints: match field(SceneNodeField::SkinJoints) {
                    Some(Value::RecordList(joints)) => prepare_scene_skin_joints(
                        mesh_inputs,
                        joints.model(),
                        SceneSkinJoint::from_record,
                    ),
                    _ => None,
                },
                collision_shapes: match (renderables, field(SceneNodeField::CollisionShapes)) {
                    (true, Some(Value::RecordList(shapes))) => {
                        prepare_collision_shapes(mesh_inputs, shapes.model(), |shape| {
                            SceneCollisionShape::from_record(shape, &imported)
                        })
                    }
                    _ => None,
                },
                material_variant: string(SceneNodeField::MaterialVariant).unwrap_or_default(),
                instance_of: instance_of.to_owned(),
                instance_root: string(SceneNodeField::InstanceRoot)
                    .unwrap_or_default()
                    .to_owned(),
                instance_data: record_instance_data(
                    field(SceneNodeField::InstanceData).map(Value::property_ref),
                ),
                instance_template: field(SceneNodeField::InstanceTemplate)
                    == Some(&Value::Bool(true)),
                instance_table: match field(SceneNodeField::InstanceTable) {
                    Some(Value::InstanceTable3D(table)) if renderables => table.clone(),
                    _ => InstanceTable3D::default(),
                },
                instance_start_index: match field(SceneNodeField::InstanceStartIndex) {
                    Some(Value::Int(index)) => *index,
                    _ => 0,
                },
                instance_count_override: match field(SceneNodeField::InstanceCountOverride) {
                    Some(Value::Int(count)) => *count,
                    _ => -1,
                },
                instance_has_transparency: field(SceneNodeField::InstanceHasTransparency)
                    == Some(&Value::Bool(true)),
                instance_depth_sorting: field(SceneNodeField::InstanceDepthSorting)
                    == Some(&Value::Bool(true)),
                instance_shadow_bounds: match (
                    field(SceneNodeField::InstanceShadowBoundsMin),
                    field(SceneNodeField::InstanceShadowBoundsMax),
                ) {
                    (Some(Value::Vector3D(min)), Some(Value::Vector3D(max))) => Some([*min, *max]),
                    _ => None,
                },
                random_instances: match (renderables, field(SceneNodeField::RandomInstances)) {
                    (true, Some(Value::Record(settings))) => {
                        Some(SceneRandomInstances::from_record(settings))
                    }
                    _ => None,
                },
                imported_camera_overrides: match field(SceneNodeField::ImportedCameraOverrides) {
                    Some(Value::RecordList(rows)) => prepare_imported_node_overrides(
                        mesh_inputs,
                        rows.model(),
                        ImportedCameraOverride::from_record,
                    ),
                    _ => Vec::new(),
                },
                imported_light_overrides: match field(SceneNodeField::ImportedLightOverrides) {
                    Some(Value::RecordList(rows)) => prepare_imported_node_overrides(
                        mesh_inputs,
                        rows.model(),
                        ImportedLightOverride::from_record,
                    ),
                    _ => Vec::new(),
                },
                animation: MeshAnimationBlend {
                    from: MeshPlayback {
                        clip: string(SceneNodeField::Animation)
                            .unwrap_or_default()
                            .to_owned(),
                        time: number(SceneNodeField::AnimationTime).unwrap_or(0.0),
                        looping: field(SceneNodeField::AnimationLoop) == Some(&Value::Bool(true)),
                    },
                    to: MeshPlayback {
                        clip: string(SceneNodeField::AnimationTo)
                            .unwrap_or_default()
                            .to_owned(),
                        time: number(SceneNodeField::AnimationToTime).unwrap_or(0.0),
                        looping: field(SceneNodeField::AnimationToLoop) == Some(&Value::Bool(true)),
                    },
                    weight: number(SceneNodeField::AnimationBlend).unwrap_or(0.0),
                    layers: match field(SceneNodeField::AnimationLayers) {
                        Some(Value::RecordList(layers)) => prepare_animation_layers(
                            mesh_inputs,
                            layers.model(),
                            MeshAnimationLayer::from_record,
                        ),
                        _ => Arc::from([]),
                    },
                    node_overrides: match field(SceneNodeField::AnimationNodeOverrides) {
                        Some(Value::RecordList(overrides)) => prepare_animation_node_overrides(
                            mesh_inputs,
                            overrides.model(),
                            MeshAnimationNodeOverride::from_record,
                        ),
                        _ => Arc::default(),
                    },
                },
                morph_weights: &morph_weights,
                model_blend: crate::scene3d::particles::model_blend::record_model_blend(&row),
                position: [
                    number(SceneNodeField::X)?,
                    number(SceneNodeField::Y)?,
                    number(SceneNodeField::Z)?,
                ],
                scale: [
                    number(SceneNodeField::ScaleX)?,
                    number(SceneNodeField::ScaleY)?,
                    number(SceneNodeField::ScaleZ)?,
                ],
                angles: [
                    number(SceneNodeField::Yaw)?,
                    number(SceneNodeField::Pitch)?,
                    number(SceneNodeField::Roll)?,
                ],
                orientation: match field(SceneNodeField::Orientation) {
                    Some(Value::Quaternion3D(value)) => Some(*value),
                    _ => None,
                },
                pivot: [
                    SceneNodeField::PivotX,
                    SceneNodeField::PivotY,
                    SceneNodeField::PivotZ,
                ]
                .map(|name| number(name).unwrap_or(0.0)),
                visible: enabled(SceneNodeField::Visible),
                opacity: number(SceneNodeField::Opacity).unwrap_or(1.0),
                look_at: string(SceneNodeField::CameraLookAt)
                    .unwrap_or_default()
                    .to_owned(),
                look_at_point: match field(SceneNodeField::CameraLookAtPoint) {
                    Some(Value::Point3D(point)) => Some(*point),
                    _ => None,
                },
                camera_up: match field(SceneNodeField::CameraUp) {
                    Some(Value::Vector3D(up)) => Some(*up),
                    _ => None,
                },
                aim_target: string(SceneNodeField::LookAt).unwrap_or_default(),
                aim_point: match field(SceneNodeField::LookAtPoint) {
                    Some(Value::Point3D(point)) => Some(*point),
                    _ => None,
                },
                aim_up: match field(SceneNodeField::LookAtUp) {
                    Some(Value::Vector3D(up)) => Some(*up),
                    _ => None,
                },
                camera: string(SceneNodeField::CameraKind)
                    .filter(|kind| !kind.is_empty())
                    .and_then(|kind| {
                        if kind == "custom" {
                            let Value::Record(matrix) = field(SceneNodeField::CameraProjection)?
                            else {
                                return None;
                            };
                            return SceneCameraSettings::custom_from_record(
                                matrix,
                                string(SceneNodeField::CameraClipSpace).unwrap_or_default(),
                                camera_matrices,
                            );
                        }
                        SceneCameraSettings::from_record(
                            kind,
                            number(SceneNodeField::CameraFov).unwrap_or(45.0),
                            number(SceneNodeField::CameraHeight).unwrap_or(10.0),
                            number(SceneNodeField::CameraNear).unwrap_or(0.1),
                            number(SceneNodeField::CameraFar).unwrap_or(100.0),
                            [
                                SceneNodeField::CameraLeft,
                                SceneNodeField::CameraRight,
                                SceneNodeField::CameraBottom,
                                SceneNodeField::CameraTop,
                            ]
                            .map(number),
                            number(SceneNodeField::CameraWidth),
                        )
                        .and_then(|settings| {
                            let normal = match field(SceneNodeField::CameraClipNormal) {
                                Some(Value::Vector3D(normal)) => Some(*normal),
                                _ => None,
                            };
                            settings
                                .with_fov_axis(
                                    string(SceneNodeField::CameraFovAxis).unwrap_or_default(),
                                )?
                                .with_clip_normal(normal)
                        })
                    })
                    .map(|settings| {
                        let culling = match field(SceneNodeField::CameraFrustumCulling) {
                            Some(Value::Bool(enabled)) => Some(*enabled),
                            _ => None,
                        };
                        settings
                            .with_reverse_depth(
                                field(SceneNodeField::CameraReverseDepth)
                                    == Some(&Value::Bool(true)),
                            )
                            .with_frustum_culling(culling)
                    }),
                color: *color,
                depth_bias: number(SceneNodeField::DepthBias).unwrap_or_default(),
                motion_vector_enabled: enabled(SceneNodeField::MotionVectorEnabled),
                motion_vector_scale: number(SceneNodeField::MotionVectorScale).unwrap_or(1.0),
                instancing_lod_range: [
                    number(SceneNodeField::InstancingLodMin).unwrap_or(0.0),
                    number(SceneNodeField::InstancingLodMax).unwrap_or(-1.0),
                ],
                instancing_lod_factor: number(SceneNodeField::InstancingLodFactor).unwrap_or(-1.0),
                material: match (renderables, field(SceneNodeField::Material)) {
                    (true, Some(style)) => crate::scene3d::SceneMaterial::from_value(
                        style, &textures, &shaders, &probes,
                    ),
                    _ => None,
                },
                material_slots: match (renderables, field(SceneNodeField::MaterialSlots)) {
                    (true, Some(Value::Record(palette))) => {
                        crate::scene3d::SceneMaterialBinding::palette_from_record(
                            palette, &textures, &shaders, &probes,
                        )
                    }
                    _ => Vec::new(),
                },
                lightmap: field(SceneNodeField::Lightmap).and_then(|image| {
                    BakedLightmap::from_value(
                        image,
                        string(SceneNodeField::LightmapMode).unwrap_or_default(),
                        number(SceneNodeField::LightmapIntensity).unwrap_or(1.0),
                        [
                            number(SceneNodeField::LightmapU).unwrap_or(0.0),
                            number(SceneNodeField::LightmapV).unwrap_or(0.0),
                            number(SceneNodeField::LightmapWidth).unwrap_or(1.0),
                            number(SceneNodeField::LightmapHeight).unwrap_or(1.0),
                        ],
                    )
                }),
                bake_role: string(SceneNodeField::BakeRole).unwrap_or_default(),
                lightmap_resolution: LightmapResolution::from_settings(
                    match field(SceneNodeField::LightmapSize) {
                        Some(Value::Int(size)) => *size,
                        _ => 0,
                    },
                    number(SceneNodeField::LightmapTexelsPerUnit).unwrap_or(0.0),
                ),
                casts_shadow: enabled(SceneNodeField::CastsShadow),
                receives_shadow: enabled(SceneNodeField::ReceivesShadow),
                receives_reflections: enabled(SceneNodeField::ReceivesReflections),
                casts_reflections: enabled(SceneNodeField::CastsReflections),
                layers: match field(SceneNodeField::Layers) {
                    Some(Value::Int(layers)) => *layers as u64,
                    _ => MAIN_LAYER,
                },
                pickable: enabled(SceneNodeField::Pickable),
                collidable: enabled(SceneNodeField::Collidable),
                trigger: field(SceneNodeField::Trigger) == Some(&Value::Bool(true)),
                lod_switch: field(SceneNodeField::LodSwitch) == Some(&Value::Bool(true)),
                lod_camera: string(SceneNodeField::LodCamera)
                    .unwrap_or_default()
                    .to_owned(),
                lod_fade_distance: number(SceneNodeField::LodFadeDistance),
                lod_of: string(SceneNodeField::LodOf).unwrap_or_default().to_owned(),
                lod_max_size: match field(SceneNodeField::LodMaxSize) {
                    Some(Value::Length(length)) => length.0,
                    _ => 0.0,
                },
                lod_min_distance: number(SceneNodeField::LodMinDistance).unwrap_or_default(),
                lod_bias: number(SceneNodeField::LodBias).unwrap_or(1.0),
                camera_lod_bias: number(SceneNodeField::CameraLodBias).unwrap_or(1.0),
            }
            .prepare(&imported, renderables)
        },
        renderables,
        (observe_rows, preparation),
    )
}
