use super::*;

fn project_scene_texture(
    field: &Parameter,
    records: &BTreeMap<&str, Vec<Parameter>>,
    defaults: TokenStream,
) -> Option<TokenStream> {
    let member = ident(&field.name);
    if field.ty == Type::TextureData2D {
        return Some(quote!(::xrack_runtime::scene3d::SceneTexture {
            data: ::core::option::Option::Some(&__style.#member),
            ..(#defaults).with_source_settings(&__style.#member, true)
        }));
    }
    let Type::Record(record) = &field.ty else {
        return Some(quote!(::xrack_runtime::scene3d::SceneTexture {
            source: &__style.#member, ..#defaults
        }));
    };
    let schema = records.get(record.as_ref())?;
    let defaults = if schema.iter().any(|field| field.name == "data") {
        let inherit_transform = !schema.iter().any(|field| {
            xrack_syntax::builtins::SCENE_TEXTURE_UV_TRANSFORM_FIELDS.contains(&field.name.as_str())
        });
        quote!((#defaults).with_source_settings(&__texture.data, #inherit_transform))
    } else {
        defaults
    };
    let fields = xrack_syntax::builtins::SCENE_TEXTURE_FIELDS
        .iter()
        .filter(|(name, _)| schema.iter().any(|field| field.name == *name))
        .map(|(name, ty)| {
            let field = ident(name);
            match ty {
                Type::String => quote!(#field: &__texture.#field),
                Type::TextureData2D => {
                    quote!(#field: ::core::option::Option::Some(&__texture.#field))
                }
                _ => quote!(#field: __texture.#field),
            }
        });
    Some(quote!({
        let __texture = &__style.#member;
        ::xrack_runtime::scene3d::SceneTexture { #(#fields,)* ..#defaults }
    }))
}

fn project_scene_maps(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let maps = xrack_syntax::builtins::SCENE_MATERIAL_MAP_FIELDS
        .iter()
        .filter_map(|name| {
            let field = fields.iter().find(|field| field.name == *name)?;
            let member = ident(name);
            let sampler = project_scene_texture(
                field,
                records,
                quote!(::xrack_runtime::scene3d::SceneTexture::default()),
            )?;
            Some(quote!(#member: ::core::option::Option::Some(
                #sampler.prepare(|key| __xr_texture(key)?.into_image())
            )))
        })
        .collect::<Vec<_>>();
    if maps.is_empty() {
        quote!(::core::option::Option::None)
    } else {
        quote!(::core::option::Option::Some(::std::sync::Arc::new(
            ::xrack_runtime::scene3d::SceneMaterialMaps {
                #(#maps,)*
                ..::core::default::Default::default()
            }
        )))
    }
}

pub(super) fn scene_schema<'a>(
    fields: &[Parameter],
    records: &'a BTreeMap<&str, Vec<Parameter>>,
    name: &str,
) -> Option<&'a [Parameter]> {
    let field = fields.iter().find(|field| field.name == name)?;
    let Type::Record(schema) = &field.ty else {
        return None;
    };
    records.get(schema.as_ref()).map(Vec::as_slice)
}

pub(super) fn embed_fresnel(fresnel: xrack_runtime::scene3d::MeshFresnel) -> TokenStream {
    let xrack_runtime::scene3d::MeshFresnel {
        power,
        scale,
        bias,
        scale_bias_enabled,
    } = fresnel;
    quote!(::xrack_runtime::scene3d::MeshFresnel {
        power: #power, scale: #scale, bias: #bias, scale_bias_enabled: #scale_bias_enabled,
    })
}

fn project_scene_material(
    input: TokenStream,
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let has = |name: &str| fields.iter().any(|field| field.name == name);
    let enabled = if has("enabled") {
        quote!(__style.enabled)
    } else {
        quote!(true)
    };
    let factors = xrack_syntax::builtins::SCENE_MATERIAL_FIELDS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| {
            !matches!(
                *name,
                "enabled"
                    | "alpha-mode"
                    | "blend-mode"
                    | "depth-draw-mode"
                    | "cull-mode"
                    | "material-workflow"
            ) && has(name)
        })
        .map(|name| {
            let field = ident(name);
            match name {
                "material-shader" => quote!(#field: ::core::option::Option::Some(__xr_material_shader(&__style.#field))),
                "light-probe" => quote!(#field: ::core::option::Option::Some(__xr_environment(&__style.#field))),
                "source-material" => quote!(#field: ::core::option::Option::Some(__style.#field.clone())),
                _ => quote!(#field: ::core::option::Option::Some(__style.#field)),
            }
        });
    let workflow = has("material-workflow").then(|| {
        let field = ident("material-workflow");
        quote!(workflow: ::xrack_runtime::scene3d::MeshWorkflow::named(&__style.#field),)
    });
    let shader_textures = fields
        .iter()
        .find(|field| field.name == "shader-textures")
        .and_then(|field| match &field.ty {
            Type::RecordList(record) => records.get(record.as_ref()),
            _ => None,
        })
        .map(|fields| {
            let inputs =
                project_buffer_inputs(&quote!(__style.shader_textures.clone()), fields, false);
            quote!(shader_textures: ::core::option::Option::Some((#inputs).into()),)
        });
    let maps = project_scene_maps(fields, records);
    let item_inputs = ["base-item", "specular-reflection-item"]
        .into_iter()
        .filter_map(|name| {
            let field = fields.iter().find(|field| field.name == name)?;
            let texture = project_scene_texture(
                field,
                records,
                quote!(::xrack_runtime::scene3d::SceneTexture::item_defaults()),
            )?;
            let member = ident(name);
            Some(quote!(#member: ::core::option::Option::Some(#texture.prepare_item()),))
        });
    let alpha_mode = has("alpha-mode").then(|| {
            let threshold = if has("alpha-cutoff") {
                quote!(::core::option::Option::Some(__style.alpha_cutoff))
            } else { quote!(::core::option::Option::None) };
            quote!(alpha_mode: ::xrack_runtime::scene3d::SceneMaterial::alpha(&__style.alpha_mode, #threshold),)
        });
    let blend_mode = has("blend-mode").then(
        || quote!(blend_mode: ::xrack_runtime::scene3d::MeshBlendMode::named(&__style.blend_mode),),
    );
    let depth_draw_mode = has("depth-draw-mode").then(|| {
        quote!(depth_draw_mode: ::xrack_runtime::scene3d::MeshDepthDraw::named(&__style.depth_draw_mode),)
    });
    let cull_mode = has("cull-mode").then(
        || quote!(cull_mode: ::xrack_runtime::scene3d::MeshCullMode::named(&__style.cull_mode),),
    );
    let channels = xrack_syntax::builtins::SCENE_MATERIAL_CHANNEL_FIELDS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| has(name))
        .map(|name| {
            let field = ident(name);
            quote!((#name, __style.#field.as_str()))
        });
    let vertex_masks = xrack_syntax::builtins::SCENE_VERTEX_MASK_FIELDS
        .iter()
        .filter(|name| has(name))
        .map(|name| {
            let field = ident(name);
            quote!((#name, __style.#field.as_str()))
        });
    quote!({
        let __style = #input;
        (#enabled).then(|| ::xrack_runtime::scene3d::SceneMaterial {
            #(#factors,)*
            #alpha_mode
            #blend_mode
            #depth_draw_mode
            #cull_mode
            #workflow
            #shader_textures
            #(#item_inputs)*
            maps: #maps,
            vertex_masks: ::xrack_runtime::scene3d::VertexColorMasks::from_fields([#(#vertex_masks),*]),
            channels: ::xrack_runtime::scene3d::MaterialChannels::from_fields([#(#channels),*]),
            ..::core::default::Default::default()
        })
    })
}

pub(super) fn project_scene_material_slots(
    palette: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    owner: TokenStream,
) -> TokenStream {
    let mut fields: Vec<_> = palette.iter().collect();
    fields.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let bindings = fields
        .into_iter()
        .filter_map(|field| {
            let label = &field.name;
            let member = ident(label);
            let reference = quote!(&#owner.#member);
            let has_slot = matches!(&field.ty, Type::Record(record) if records.get(record.as_ref())
                .is_some_and(|fields| fields.iter().any(|field| field.name == "slot")));
            let slot = if has_slot {
                quote!(::core::option::Option::Some(#owner.#member.slot.as_str()))
            } else {
                quote!(::core::option::Option::None)
            };
            let prepared = project_scene_material_value(reference, &field.ty, records)?;
            Some(quote!((#prepared).and_then(|style| {
                ::xrack_runtime::scene3d::SceneMaterialBinding::for_field(#label, #slot, style)
            })))
        })
        .collect::<Vec<_>>();
    if bindings.is_empty() {
        quote!(::std::vec::Vec::new())
    } else {
        quote!([#(#bindings),*].into_iter().flatten().collect())
    }
}

pub(super) fn project_scene_material_value(
    input: TokenStream,
    ty: &Type,
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> Option<TokenStream> {
    match ty {
        Type::Record(record) => Some(project_scene_material(
            input,
            records.get(record.as_ref())?,
            records,
        )),
        Type::MeshMaterial3D => Some(
            quote!(::xrack_runtime::scene3d::SceneMaterial::from_snapshot(
                ::core::clone::Clone::clone(#input)
            )),
        ),
        _ => None,
    }
}

pub(super) fn project_scene_geometry(
    schema: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    renderables: bool,
    geometry: TokenStream,
) -> TokenStream {
    if let Some(Type::RecordList(vertices)) = schema
        .iter()
        .find(|field| field.name == "vertices")
        .map(|field| &field.ty)
    {
        let fields = records
            .get(vertices.as_ref())
            .map_or(&[][..], |fields| fields.as_slice());
        let optional = xrack_syntax::builtins::SCENE_MESH_VERTEX_FIELDS
            .iter()
            .filter(|(name, _)| {
                *name != "position" && fields.iter().any(|field| field.name == *name)
            })
            .map(|(name, _)| {
                let field = ident(name);
                if matches!(
                    *name,
                    "normal" | "tangent" | "tangent-sign" | "color" | "u1" | "v1"
                ) {
                    quote!(#field: ::core::option::Option::Some(vertex.#field))
                } else {
                    quote!(#field: vertex.#field)
                }
            });
        let indices = if schema.iter().any(|field| field.name == "indices") {
            quote!(::xrack_runtime::scene3d::SceneMeshIndices::Model(
                &#geometry.indices
            ))
        } else {
            quote!(::xrack_runtime::scene3d::SceneMeshIndices::Sequential)
        };
        let topology = if schema.iter().any(|field| field.name == "topology") {
            quote!(#geometry.topology.as_str())
        } else {
            quote!("")
        };
        let subsets = if schema.iter().any(|field| field.name == "subsets") {
            quote!(mesh_inputs.subsets(&#geometry.subsets, |subset| {
                ::core::option::Option::Some(::xrack_runtime::scene3d::SceneMeshSubset {
                    offset: subset.offset,
                    count: subset.count,
                    name: subset.name.clone(),
                })
            }))
        } else {
            quote!(::core::option::Option::Some(::std::vec::Vec::new()))
        };
        let vertex = quote!(|vertex| {
            ::core::option::Option::Some(::xrack_runtime::scene3d::SceneMeshVertex {
                position: vertex.position,
                #(#optional,)*
                ..::core::default::Default::default()
            })
        });
        let weights = schema
            .iter()
            .any(|field| field.name == "skin-weights")
            .then(|| {
                quote!((
                    ::core::option::Option::Some(&#geometry.skin_weights),
                    |row| {
                        ::core::option::Option::Some(::xrack_runtime::scene3d::SceneSkinWeight {
                            vertex: row.vertex,
                            joint: row.joint,
                            weight: row.weight,
                        })
                    }
                ))
            });
        let deltas = schema
            .iter()
            .find_map(|field| match &field.ty {
                Type::RecordList(name) if field.name == "morph-deltas" => Some(name),
                _ => None,
            })
            .map(|name| {
                let fields = records.get(name.as_ref()).map_or(&[][..], Vec::as_slice);
                let channels = xrack_syntax::builtins::SCENE_MORPH_DELTA_CHANNELS
                    .iter()
                    .filter(|(name, _)| fields.iter().any(|field| field.name == *name))
                    .map(|(name, _)| {
                        let name = ident(name);
                        quote!(#name: row.#name)
                    });
                quote!((::core::option::Option::Some(&#geometry.morph_deltas), |row| {
                    ::core::option::Option::Some(::xrack_runtime::scene3d::SceneMorphDelta {
                        target: row.target.as_str(),
                        vertex: row.vertex,
                        #(#channels,)*
                        ..::core::default::Default::default()
                    })
                }))
            });
        if weights.is_some() || deltas.is_some() {
            let absent = || {
                quote!((
                    ::core::option::Option::<&::xrack_runtime::VecModel<()>>::None,
                    |_| ::core::option::Option::None
                ))
            };
            let weights = weights.unwrap_or_else(absent);
            let deltas = deltas.unwrap_or_else(absent);
            return quote!(mesh_inputs.deformed_geometry(
                &#geometry.vertices, #indices, (#topology, #subsets), #vertex, #weights, #deltas,
            ));
        }
        return quote!(mesh_inputs.geometry(&#geometry.vertices, #indices, (#topology, #subsets), #vertex));
    }
    let fields = xrack_syntax::builtins::SCENE_PARAMETRIC_FIELDS
        .iter()
        .filter(|(name, _)| *name != "shape" && schema.iter().any(|field| field.name == *name))
        .map(|(name, _)| {
            let field = ident(name);
            let value = match *name {
                "text" | "path" => quote!(#geometry.#field.as_str()),
                "font" => quote!(&#geometry.#field),
                _ => quote!(#geometry.#field),
            };
            quote!(#field: ::core::option::Option::Some(#value))
        });
    quote!(::core::option::Option::Some(mesh_inputs.parametric_geometry(
        ::xrack_runtime::scene3d::SceneParametricGeometry {
            shape: #geometry.shape.as_str(),
            #(#fields,)*
            text_fonts: ::xrack_runtime::scene3d::SceneTextFonts::Embedded(&__XR_FONTS),
            ..::core::default::Default::default()
        }, #renderables
    )))
}

pub(super) fn project_random_instances(
    settings: TokenStream,
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let read = |name, default| scene_field(fields, name, "random", default);
    let option = |name: &str| {
        if fields.iter().any(|field| field.name == name) {
            let member = ident(name);
            quote!(::core::option::Option::Some(random.#member))
        } else {
            quote!(::core::option::Option::None)
        }
    };
    let count = read("count", quote!(0));
    let seed = read("seed", quote!(0));
    let enabled = option("enabled");
    let proportional = read("proportional-scale", quote!(false));
    let grid = read("grid-spacing", quote!(::xrack_runtime::Vector3D::default()));
    let position = ["position-min", "position-max"].map(option);
    let rotation = ["rotation-min", "rotation-max"].map(option);
    let scale = ["scale-min", "scale-max"].map(option);
    let color = ["color-min", "color-max"].map(option);
    let hue = ["hue-min", "hue-max"].map(option);
    let proportional_color = read("proportional-color", quote!(false));
    let color_model = if fields.iter().any(|field| field.name == "color-model") {
        quote!(::xrack_runtime::scene3d::InstanceColorModel::from_name(
            random.color_model.as_str()
        ))
    } else {
        quote!(::xrack_runtime::scene3d::InstanceColorModel::default())
    };
    let data = ["data-min", "data-max"].map(|name| {
        if scene_schema(fields, records, name).is_some() {
            let member = ident(name);
            quote!(::core::option::Option::Some([
                random.#member.x, random.#member.y, random.#member.z, random.#member.w
            ]))
        } else {
            quote!(::core::option::Option::None)
        }
    });
    quote!({
        let random = &(#settings);
        ::xrack_runtime::scene3d::SceneRandomInstances {
            count: #count,
            seed: #seed,
            enabled: #enabled,
            position: [#(#position),*],
            rotation: [#(#rotation),*],
            scale: [#(#scale),*],
            proportional_scale: #proportional,
            color: [#(#color),*],
            color_model: #color_model,
            proportional_color: #proportional_color,
            hue: [#(#hue),*],
            data: [#(#data),*],
            grid_spacing: #grid,
        }
    })
}

fn scene_list_schema<'a>(
    fields: &[Parameter],
    records: &'a BTreeMap<&str, Vec<Parameter>>,
    name: &str,
) -> Option<&'a [Parameter]> {
    let field = fields.iter().find(|field| field.name == name)?;
    let Type::RecordList(record) = &field.ty else {
        return None;
    };
    records.get(record.as_ref()).map(Vec::as_slice)
}

pub(super) fn project_skin_joints(model: &TokenStream, schema: &[Parameter]) -> TokenStream {
    let inverse_bind = if schema.iter().any(|field| field.name == "inverse-bind") {
        let rows = xrack_runtime::scene3d::CAMERA_MATRIX_FIELDS.map(|row| {
            let fields = row.map(ident);
            quote!([#(joint.inverse_bind.#fields),*])
        });
        quote!(::core::option::Option::Some([#(#rows),*]))
    } else {
        quote!(::core::option::Option::None)
    };
    quote!(::xrack_runtime::scene3d::prepare_scene_skin_joints(
        mesh_inputs, &(#model), |joint| {
            ::xrack_runtime::scene3d::SceneSkinJoint::new(&joint.node, #inverse_bind)
        }
    ))
}

pub(super) fn project_animation_layers(model: &TokenStream, schema: &[Parameter]) -> TokenStream {
    let time = scene_field(schema, "time", "layer", quote!(0.0));
    let looping = scene_field(schema, "looping", "layer", quote!(false));
    let weight = scene_field(schema, "weight", "layer", quote!(1.0));
    let root = if schema.iter().any(|field| field.name == "root-node") {
        quote!(layer.root_node.clone())
    } else {
        quote!(::std::string::String::new())
    };
    let mode = if schema.iter().any(|field| field.name == "mode") {
        quote!(&layer.mode)
    } else {
        quote!("override")
    };
    quote!(::xrack_runtime::scene3d::prepare_animation_layers(mesh_inputs, &(#model), |layer| {
        ::xrack_runtime::scene3d::MeshAnimationLayer::new(
            ::xrack_runtime::scene3d::MeshPlayback { clip: layer.clip.clone(), time: #time, looping: #looping },
            #root, #weight, #mode,
        )
    }))
}

pub(super) fn project_animation_node_overrides(
    model: &TokenStream,
    schema: &[Parameter],
) -> TokenStream {
    let [translation, rotation, scale] = ["translation", "rotation", "scale"].map(|name| {
        if schema.iter().any(|field| field.name == name) {
            let field = ident(name);
            quote!(::core::option::Option::Some(entry.#field))
        } else {
            quote!(::core::option::Option::None)
        }
    });
    let weight = scene_field(schema, "weight", "entry", quote!(1.0));
    quote!(::xrack_runtime::scene3d::prepare_animation_node_overrides(
        mesh_inputs, &(#model), |entry| {
            ::xrack_runtime::scene3d::MeshAnimationNodeOverride::new(
                &entry.node, #translation, #rotation, #scale, #weight,
            )
        }
    ))
}

pub(super) fn project_imported_camera_overrides(
    model: &TokenStream,
    schema: &[Parameter],
) -> TokenStream {
    let [fov, width, height, aspect, near, far, culling] = [
        "camera-fov",
        "camera-width",
        "camera-height",
        "camera-aspect-ratio",
        "camera-near",
        "camera-far",
        "camera-frustum-culling",
    ]
    .map(|name| {
        if schema.iter().any(|field| field.name == name) {
            let field = ident(name);
            quote!(::core::option::Option::Some(entry.#field))
        } else {
            quote!(::core::option::Option::None)
        }
    });
    let enabled = scene_field(schema, "enabled", "entry", quote!(true));
    let axis = scene_field(schema, "camera-fov-axis", "entry", quote!(""));
    let reverse_depth = scene_field(schema, "camera-reverse-depth", "entry", quote!(false));
    quote!(::xrack_runtime::scene3d::prepare_imported_node_overrides(
        mesh_inputs, &(#model), |entry| {
            ::xrack_runtime::scene3d::ImportedCameraOverride {
                node: entry.node.clone(), enabled: #enabled,
                fov: #fov, fov_axis: (#axis).to_owned(),
                width: #width, height: #height, aspect_ratio: #aspect,
                near: #near, far: #far, reverse_depth: #reverse_depth, frustum_culling: #culling,
            }
        }
    ))
}

pub(super) fn project_imported_light_overrides(
    model: &TokenStream,
    schema: &[Parameter],
) -> TokenStream {
    let enabled = scene_field(schema, "enabled", "entry", quote!(true));
    let intensity = scene_field(schema, "intensity-multiplier", "entry", quote!(1.0));
    let tint = scene_field(
        schema,
        "tint",
        "entry",
        quote!(::xrack_runtime::Color(0xffffffff)),
    );
    let casts = if schema.iter().any(|field| field.name == "casts-shadow") {
        quote!(::core::option::Option::Some(entry.casts_shadow))
    } else {
        quote!(::core::option::Option::None)
    };
    let falloff = xrack_syntax::builtins::SCENE_LIGHT_FALLOFF_FIELDS.map(|field| {
        if schema.iter().any(|parameter| parameter.name == field) {
            let name = ident(field);
            quote!(::core::option::Option::Some(entry.#name))
        } else {
            quote!(::core::option::Option::None)
        }
    });
    quote!(::xrack_runtime::scene3d::prepare_imported_node_overrides(
        mesh_inputs, &(#model), |entry| {
            ::xrack_runtime::scene3d::ImportedLightOverride {
                node: entry.node.clone(), enabled: #enabled,
                intensity_multiplier: #intensity, tint: #tint, casts_shadow: #casts,
                falloff: [#(#falloff),*],
            }
        }
    ))
}

pub(super) fn project_scene_objects(
    model: &TokenStream,
    ty: &Type,
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    cameras_only: bool,
    retain_fragment: bool,
    mountable: bool,
) -> TokenStream {
    let field = |name, default| scene_field(fields, name, "object", default);
    let parent = field("parent", quote!(::std::string::String::new()));
    let parent_node = field("parent-node", quote!(::std::string::String::new()));
    let physics_body = field("physics-body", quote!(::std::string::String::new()));
    let look_at = field("camera-look-at", quote!(::std::string::String::new()));
    let optional_field = |name| {
        if fields.iter().any(|field| field.name == name) {
            let member = ident(name);
            quote!(::core::option::Option::Some(object.#member))
        } else {
            quote!(::core::option::Option::None)
        }
    };
    let look_at_point = optional_field("camera-look-at-point");
    let camera_up = optional_field("camera-up");
    let aim_target = if fields.iter().any(|field| field.name == "look-at") {
        quote!(&object.look_at)
    } else {
        quote!("")
    };
    let aim_point = optional_field("look-at-point");
    let aim_up = optional_field("look-at-up");
    let mesh = field("mesh", quote!(::std::string::String::new()));
    let renderables = !cameras_only;
    let model_blend = if renderables && fields.iter().any(|field| field.name == "model-blend-mode")
    {
        let options = xrack_syntax::builtins::SCENE_OBJECT_OPTIONAL_FIELDS
            .iter()
            .filter_map(|(name, _)| {
                let property = name.strip_prefix("model-blend-")?;
                if !fields.iter().any(|field| field.name == *name) {
                    return None;
                }
                let property = ident(property);
                let field = ident(name);
                Some(
                    if matches!(
                        *name,
                        "model-blend-mode"
                            | "model-blend-order"
                            | "model-blend-end-node"
                            | "model-blend-activation-node"
                    ) {
                        quote!(#property: &object.#field)
                    } else {
                        quote!(#property: object.#field)
                    },
                )
            });
        quote!(::xrack_runtime::scene3d::ModelBlendDefinition {
            #(#options,)*
            ..::core::default::Default::default()
        }.prepare())
    } else {
        quote!(::core::option::Option::None)
    };
    let instance_of = field("instance-of", quote!(::std::string::String::new()));
    let instance_root = field("instance-root", quote!(::std::string::String::new()));
    let instance_table = if renderables {
        field(
            "instance-table",
            quote!(::xrack_runtime::InstanceTable3D::default()),
        )
    } else {
        quote!(::xrack_runtime::InstanceTable3D::default())
    };
    let instance_start_index = field("instance-start-index", quote!(0));
    let instance_count_override = field("instance-count-override", quote!(-1));
    let instance_has_transparency = field("instance-has-transparency", quote!(false));
    let instance_depth_sorting = field("instance-depth-sorting", quote!(false));
    let orientation = if fields.iter().any(|field| field.name == "orientation") {
        quote!(::core::option::Option::Some(object.orientation))
    } else {
        quote!(::core::option::Option::None)
    };
    let instance_shadow_bounds = if ["instance-shadow-bounds-min", "instance-shadow-bounds-max"]
        .into_iter()
        .all(|name| fields.iter().any(|field| field.name == name))
    {
        quote!(::core::option::Option::Some([
            object.instance_shadow_bounds_min,
            object.instance_shadow_bounds_max
        ]))
    } else {
        quote!(::core::option::Option::None)
    };
    let random_instances = scene_schema(fields, records, "random-instances")
        .filter(|_| renderables)
        .map_or_else(
            || quote!(::core::option::Option::None),
            |schema| {
                let random =
                    project_random_instances(quote!(object.random_instances), schema, records);
                quote!(::core::option::Option::Some(#random))
            },
        );
    let instance_data = if !cameras_only && scene_schema(fields, records, "instance-data").is_some()
    {
        quote!(::core::option::Option::Some([
            object.instance_data.x,
            object.instance_data.y,
            object.instance_data.z,
            object.instance_data.w
        ]))
    } else {
        quote!(::core::option::Option::None)
    };
    let geometry = scene_schema(fields, records, "geometry").map_or_else(
        || quote!(::core::option::Option::None),
        |schema| {
            let geometry =
                project_scene_geometry(schema, records, !cameras_only, quote!(object.geometry));
            quote!(if (#instance_of).is_empty() { #geometry } else { ::core::option::Option::None })
        },
    );
    let skin_joints = scene_list_schema(fields, records, "skin-joints").map_or_else(
        || quote!(::core::option::Option::None),
        |schema| project_skin_joints(&quote!(object.skin_joints), schema),
    );
    let collision_shapes = fields.iter().find_map(|field| {
        if cameras_only || field.name != "collision-shapes" {
            return None;
        }
        let Type::RecordList(name) = &field.ty else {
            return None;
        };
        records.get(name.as_ref())
    }).map_or_else(|| quote!(::core::option::Option::None), |schema| {
        let position = scene_field(schema, "position", "shape", quote!(::xrack_runtime::Point3D::default()));
        let size = scene_field(schema, "size", "shape", quote!(::xrack_runtime::Vector3D::new(1.0, 1.0, 1.0)));
        let angles = ["yaw", "pitch", "roll"].map(|name| scene_field(schema, name, "shape", quote!(0.0)));
        let mesh = scene_field(schema, "mesh", "shape", quote!(::std::string::String::new()));
        quote!(::xrack_runtime::scene3d::prepare_collision_shapes(mesh_inputs, &object.collision_shapes, |shape| {
            ::xrack_runtime::scene3d::SceneCollisionShape::new(
                &shape.shape, #position, #size, [#(#angles),*], &#mesh, __xr_scene_mesh,
            )
        }))
    });
    let material_variant = field("material-variant", quote!(::std::string::String::new()));
    let instance_template = field("instance-template", quote!(false));
    let playback = |clip, time, looping| {
        let clip = field(clip, quote!(::std::string::String::new()));
        let time = field(time, quote!(0.0));
        let looping = field(looping, quote!(false));
        quote!(::xrack_runtime::scene3d::MeshPlayback { clip: #clip, time: #time, looping: #looping })
    };
    let from = playback("animation", "animation-time", "animation-loop");
    let to = playback("animation-to", "animation-to-time", "animation-to-loop");
    let weight = field("animation-blend", quote!(0.0));
    let animation_layers = scene_list_schema(fields, records, "animation-layers").map_or_else(
        || quote!(::core::default::Default::default()),
        |schema| project_animation_layers(&quote!(object.animation_layers), schema),
    );
    let node_overrides = scene_list_schema(fields, records, "animation-node-overrides")
        .map_or_else(
            || quote!(::core::default::Default::default()),
            |schema| {
                project_animation_node_overrides(&quote!(object.animation_node_overrides), schema)
            },
        );
    let imported_camera_overrides = scene_list_schema(fields, records, "imported-camera-overrides")
        .map_or_else(
            || quote!(::std::vec::Vec::new()),
            |schema| {
                project_imported_camera_overrides(&quote!(object.imported_camera_overrides), schema)
            },
        );
    let imported_light_overrides = scene_list_schema(fields, records, "imported-light-overrides")
        .map_or_else(
            || quote!(::std::vec::Vec::new()),
            |schema| {
                project_imported_light_overrides(&quote!(object.imported_light_overrides), schema)
            },
        );
    let weight_fields = fields
        .iter()
        .find(|field| !cameras_only && field.name == "morph-weights")
        .and_then(|field| match &field.ty {
            Type::Record(name) => records.get(name.as_ref()),
            _ => None,
        })
        .into_iter()
        .flatten()
        .map(|field| {
            let name = &field.name;
            let member = ident(name);
            quote!((#name, object.morph_weights.#member))
        });
    let material = if cameras_only {
        quote!(::core::option::Option::None)
    } else {
        fields
            .iter()
            .find(|field| field.name == "material")
            .and_then(|field| {
                project_scene_material_value(quote!(&object.material), &field.ty, records)
            })
            .unwrap_or_else(|| quote!(::core::option::Option::None))
    };
    let material_slots = if cameras_only {
        quote!(::std::vec::Vec::new())
    } else {
        scene_schema(fields, records, "material-slots").map_or_else(
            || quote!(::std::vec::Vec::new()),
            |palette| project_scene_material_slots(palette, records, quote!(object.material_slots)),
        )
    };
    let [pivot_x, pivot_y, pivot_z] =
        ["pivot-x", "pivot-y", "pivot-z"].map(|name| field(name, quote!(0.0)));
    let visible = field("visible", quote!(true));
    let opacity = field("opacity", quote!(1.0));
    let camera = if fields.iter().any(|param| param.name == "camera-kind") {
        let fov = field("camera-fov", quote!(45.0));
        let height = field("camera-height", quote!(10.0));
        let near = field("camera-near", quote!(0.1));
        let far = field("camera-far", quote!(100.0));
        let width = optional_field("camera-width");
        let clip_normal = optional_field("camera-clip-normal");
        let bounds =
            ["camera-left", "camera-right", "camera-bottom", "camera-top"].map(optional_field);
        let standard = quote!(::xrack_runtime::scene3d::SceneCameraSettings::from_record(
            &object.camera_kind, #fov, #height, #near, #far, [#(#bounds),*], #width
        ).and_then(|settings| settings.with_clip_normal(#clip_normal)));
        let standard = if fields.iter().any(|field| field.name == "camera-fov-axis") {
            quote!((#standard).and_then(|settings| settings.with_fov_axis(&object.camera_fov_axis)))
        } else {
            standard
        };
        let settings = if scene_schema(fields, records, "camera-projection").is_some() {
            let clip_space = field("camera-clip-space", quote!(::std::string::String::new()));
            let rows = xrack_runtime::scene3d::CAMERA_MATRIX_FIELDS.map(|row| {
                let names = row.map(ident);
                quote!([#(object.camera_projection.#names),*])
            });
            quote!(if object.camera_kind == "custom" {
                cache.custom_camera([#(#rows),*], &#clip_space)
            } else {
                #standard
            })
        } else {
            standard
        };
        let settings = if fields
            .iter()
            .any(|field| field.name == "camera-reverse-depth")
        {
            quote!((#settings).map(|settings| settings.with_reverse_depth(object.camera_reverse_depth)))
        } else {
            settings
        };
        if fields
            .iter()
            .any(|field| field.name == "camera-frustum-culling")
        {
            quote!((#settings).map(|settings|
                settings.with_frustum_culling(::core::option::Option::Some(object.camera_frustum_culling))))
        } else {
            settings
        }
    } else {
        quote!(::core::option::Option::None)
    };
    let casts = field("casts-shadow", quote!(true));
    let receives = field("receives-shadow", quote!(true));
    let reflects = field("receives-reflections", quote!(true));
    let capture = field("casts-reflections", quote!(true));
    let layers = field(
        "layers",
        quote!(::xrack_runtime::scene3d::MAIN_LAYER as i64),
    );
    let pickable = field("pickable", quote!(true));
    let collidable = field("collidable", quote!(true));
    let trigger = field("trigger", quote!(false));
    let lod_switch = field("lod-switch", quote!(false));
    let lod_camera = field("lod-camera", quote!(::std::string::String::new()));
    let lod_fade_distance = fields
        .iter()
        .any(|field| field.name == "lod-fade-distance")
        .then(|| quote!(::core::option::Option::Some(object.lod_fade_distance)))
        .unwrap_or_else(|| quote!(::core::option::Option::None));
    let lod_of = field("lod-of", quote!(::std::string::String::new()));
    let lod_size = field("lod-max-size", quote!(::xrack_runtime::Length(0.0)));
    let lod_distance = field("lod-min-distance", quote!(0.0));
    let lod_bias = field("lod-bias", quote!(1.0));
    let depth_bias = field("depth-bias", quote!(0.0));
    let motion_vector_enabled = field("motion-vector-enabled", quote!(true));
    let motion_vector_scale = field("motion-vector-scale", quote!(1.0));
    let lod_min = field("instancing-lod-min", quote!(0.0));
    let lod_max = field("instancing-lod-max", quote!(-1.0));
    let lod_factor = field("instancing-lod-factor", quote!(-1.0));
    let camera_lod_bias = field("camera-lod-bias", quote!(1.0));
    let bake_role = field("bake-role", quote!("auto"));
    let lightmap_size = field("lightmap-size", quote!(0));
    let lightmap_density = field("lightmap-texels-per-unit", quote!(0.0));
    let lightmap = if !cameras_only && fields.iter().any(|field| field.name == "lightmap") {
        let mode = field("lightmap-mode", quote!(::std::string::String::new()));
        let strength = field("lightmap-intensity", quote!(1.0));
        let u = field("lightmap-u", quote!(0.0));
        let v = field("lightmap-v", quote!(0.0));
        let width = field("lightmap-width", quote!(1.0));
        let height = field("lightmap-height", quote!(1.0));
        quote!(::xrack_runtime::scene3d::BakedLightmap::new(
            object.lightmap, &#mode, #strength, [#u, #v, #width, #height]
        ))
    } else {
        quote!(::core::option::Option::None)
    };
    let prepare = if cameras_only {
        quote!(model_cameras)
    } else if retain_fragment {
        quote!(model_fragment)
    } else if mountable {
        quote!(model_mountable)
    } else {
        quote!(model_nodes)
    };
    let mesh_asset = if fields.iter().any(|field| field.name == "mesh-asset") {
        quote!(::core::option::Option::Some(&object.mesh_asset))
    } else {
        quote!(::core::option::Option::None)
    };
    let schema = match ty {
        Type::RecordList(name) => name.as_ref(),
        _ => "",
    };
    quote! {
        __XR_SCENE_PROJECTIONS.with(|cache| cache.#prepare((#model), #schema, |object, mesh_inputs| {
            ::xrack_runtime::scene3d::SceneNodeDefinition {
                id: object.id,
                mesh: &(#mesh),
                mesh_asset: #mesh_asset,
                geometry: #geometry,
                skin_joints: #skin_joints,
                collision_shapes: #collision_shapes,
                material_variant: &(#material_variant),
                instance_of: #instance_of,
                instance_root: #instance_root,
                instance_data: #instance_data,
                random_instances: #random_instances,
                instance_table: #instance_table,
                instance_start_index: #instance_start_index,
                instance_count_override: #instance_count_override,
                instance_has_transparency: #instance_has_transparency,
                instance_depth_sorting: #instance_depth_sorting,
                instance_shadow_bounds: #instance_shadow_bounds,
                instance_template: #instance_template,
                imported_light_overrides: #imported_light_overrides,
                imported_camera_overrides: #imported_camera_overrides,
                animation: ::xrack_runtime::scene3d::MeshAnimationBlend {
                    from: #from, to: #to, weight: #weight, layers: #animation_layers,
                    node_overrides: #node_overrides,
                },
                morph_weights: &[#(#weight_fields),*],
                model_blend: #model_blend,
                parent: #parent,
                parent_node: #parent_node,
                physics_body: &(#physics_body),
                visible: #visible,
                opacity: #opacity,
                camera: #camera,
                look_at: #look_at,
                look_at_point: #look_at_point,
                camera_up: #camera_up,
                aim_target: #aim_target,
                aim_point: #aim_point,
                aim_up: #aim_up,
                position: [object.x, object.y, object.z],
                scale: [object.scale_x, object.scale_y, object.scale_z],
                angles: [object.yaw, object.pitch, object.roll],
                orientation: #orientation,
                pivot: [#pivot_x, #pivot_y, #pivot_z],
                color: object.color,
                depth_bias: #depth_bias,
                motion_vector_enabled: #motion_vector_enabled,
                motion_vector_scale: #motion_vector_scale,
                instancing_lod_range: [#lod_min, #lod_max],
                instancing_lod_factor: #lod_factor,
                material: #material,
                material_slots: #material_slots,
                lightmap: #lightmap,
                bake_role: &(#bake_role),
                lightmap_resolution: ::xrack_runtime::scene3d::LightmapResolution::from_settings(
                    #lightmap_size, #lightmap_density,
                ),
                casts_shadow: #casts,
                receives_shadow: #receives,
                receives_reflections: #reflects,
                casts_reflections: #capture,
                layers: (#layers) as u64,
                pickable: #pickable,
                collidable: #collidable,
                trigger: #trigger,
                lod_switch: #lod_switch,
                lod_camera: #lod_camera,
                lod_fade_distance: #lod_fade_distance,
                lod_of: #lod_of,
                lod_max_size: (#lod_size).0,
                lod_min_distance: #lod_distance,
                lod_bias: #lod_bias,
                camera_lod_bias: #camera_lod_bias,
            }.prepare(__xr_scene_mesh, #renderables)
        }))
    }
}

pub(super) fn scene_field(
    fields: &[Parameter],
    field: &str,
    row: &str,
    default: TokenStream,
) -> TokenStream {
    if !fields.iter().any(|param| param.name == field) {
        return default;
    }
    let row = ident(row);
    let field = ident(field);
    quote!(#row.#field)
}

pub(super) fn physics_shape_fields(schema: &[Parameter]) -> [TokenStream; 4] {
    let position = scene_field(
        schema,
        "position",
        "shape",
        quote!(::xrack_runtime::Point3D::default()),
    );
    let size = scene_field(
        schema,
        "size",
        "shape",
        quote!(::xrack_runtime::Vector3D::new(1.0, 1.0, 1.0)),
    );
    let angles =
        ["yaw", "pitch", "roll"].map(|name| scene_field(schema, name, "shape", quote!(0.0)));
    let mesh = scene_field(
        schema,
        "mesh",
        "shape",
        quote!(::std::string::String::new()),
    );
    [position, size, quote!([#(#angles),*]), mesh]
}
