use super::*;

pub(super) fn project_birth_keys(keys: &TokenStream, schema: &[Parameter]) -> TokenStream {
    let orientation = scene_field(
        schema,
        "orientation",
        "key",
        quote!(::xrack_runtime::Quaternion3D::IDENTITY),
    );
    quote!(__XR_SCENE_PROJECTIONS.with(|cache|
        cache.particle_emission_track(&(#keys), |key|
            ::core::option::Option::Some((key.time,key.position,#orientation))
        )
    ))
}

pub(super) fn project_particles(
    model: &TokenStream,
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let track = fields
        .iter()
        .find_map(|field| {
            if field.name != "emission-track" {
                return None;
            }
            let Type::RecordList(name) = &field.ty else {
                return None;
            };
            records.get(name.as_ref())
        })
        .map_or_else(
            || quote!(::xrack_runtime::scene3d::ParticleEmissionTrack::default()),
            |schema| {
                let track = project_birth_keys(&quote!(emitter.emission_track), schema);
                quote!((#track)?)
            },
        );
    let animation = scene_schema(fields, records, "emission-animation").map(|schema| {
        let mesh = if schema.iter().any(|param| param.name == "mesh") {
            quote!(__xr_scene_mesh(&animation.mesh))
        } else {
            quote!(::core::option::Option::None)
        };
        let asset = if schema.iter().any(|param| param.name == "mesh-asset") {
            quote!(animation.mesh_asset.asset().cloned().or_else(|| #mesh))
        } else {
            mesh
        };
        let sample_rate = scene_field(schema, "sample-rate", "animation", quote!(60.0));
        let position = scene_field(
            schema,
            "position",
            "animation",
            quote!(::xrack_runtime::Point3D::default()),
        );
        let orientation = scene_field(
            schema,
            "orientation",
            "animation",
            quote!(::xrack_runtime::Quaternion3D::IDENTITY),
        );
        let scale = scene_field(
            schema,
            "scale",
            "animation",
            quote!(::xrack_runtime::Vector3D::new(1.0, 1.0, 1.0)),
        );
        quote! {
            let __emission_track = if __emission_track.is_empty() {
                let animation = emitter.emission_animation;
                let asset = (#asset)?;
                __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_animation_track(
                    &asset,
                    ::xrack_runtime::scene3d::ParticleEmissionAnimation {
                        node: animation.node, clip: animation.clip, sample_rate: #sample_rate,
                        position: #position, orientation: #orientation, scale: #scale,
                    },
                ))?
            } else {
                __emission_track
            };
        }
    });
    let bursts = fields.iter().find_map(|field| {
        let Type::RecordList(name) = &field.ty else {
            return None;
        };
        if field.name != "bursts" {
            return None;
        }
        let schema = records.get(name.as_ref())?;
        let duration = scene_field(schema, "duration", "event", quote!(0.0));
        let variation = scene_field(schema, "count-variation", "event", quote!(0));
        let enabled = scene_field(schema, "enabled", "event", quote!(true));
        let optional = |name| {
            if schema.iter().any(|field| field.name == name) {
                let field = ident(name);
                quote!(::core::option::Option::Some(event.#field))
            } else {
                quote!(::core::option::Option::None)
            }
        };
        let position = optional("position");
        let seed = optional("seed");
        let orientation = scene_field(
            schema,
            "orientation",
            "event",
            quote!(::xrack_runtime::Quaternion3D::IDENTITY),
        );
        Some(quote! {
            bursts: __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_burst_schedule(
                &emitter.bursts, |event| ::core::option::Option::Some(
                    ::xrack_runtime::scene3d::ParticleBurstDefinition {
                        time: event.time, count: event.count, duration: #duration,
                        count_variation: #variation, enabled: #enabled,
                        position: #position, orientation: #orientation, seed: #seed,
                    }),
            ))?,
        })
    });
    let rgba = scene_schema(fields, records, "color-variation").map(|schema| {
        let values = xrack_syntax::builtins::SCENE_PARTICLE_COLOR_VARIATION_FIELDS
            .iter()
            .map(|(channel, _)| scene_field(schema, channel, "_variation", quote!(0.0)));
        quote! {
            color_variation: {
                let _variation = &emitter.color_variation;
                [#(#values),*]
            },
        }
    });
    let lighting = fields
        .iter()
        .find_map(|field| match &field.ty {
            Type::RecordList(schema) if field.name == "particle-lights" => {
                records.get(schema.as_ref())
            }
            _ => None,
        })
        .map(|schema| {
            let lights = project_scene_lights(&quote!(emitter.particle_lights), schema);
            quote! {
                particle_lights: (!emitter.particle_lights.is_empty()).then(|| #lights),
            }
        });
    let options = xrack_syntax::builtins::SCENE_PARTICLE_OPTIONAL_FIELDS
        .iter()
        .filter(|(name, _)| fields.iter().any(|field| field.name == *name))
        .map(|(name, _)| {
            let field = ident(name);
            if matches!(
                *name,
                "end-size"
                    | "end-size-variation"
                    | "sprite-frame"
                    | "velocity-target-magnitude"
                    | "particle-model-scene"
            ) {
                quote!(#field: ::core::option::Option::Some(emitter.#field))
            } else {
                quote!(#field: emitter.#field)
            }
        });
    quote! {
        ::xrack_runtime::scene3d::model_particles(&(#model), |emitter| {
            let __emission_track = #track;
            #animation
            ::xrack_runtime::scene3d::ParticleEmitterDefinition {
                position: emitter.position, color: emitter.color, size: emitter.size,
                lifetime: emitter.lifetime,
                emission_track: __emission_track,
                #bursts
                #rgba
                #lighting
                #(#options,)*
                ..::core::default::Default::default()
            }.prepare(|key, scale| {
                __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_surface(key, scale, __xr_scene_mesh))
            }, |key, scale, shuffle| {
                __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_points(key, scale, shuffle, __xr_particle_points))
            }, |key| {
                __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_model(key, __xr_scene_mesh))
            })
        })
    }
}

pub(super) fn project_particle_affectors(model: &TokenStream, fields: &[Parameter]) -> TokenStream {
    let options = xrack_syntax::builtins::SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS
        .iter()
        .filter(|(name, _)| fields.iter().any(|field| field.name == *name))
        .map(|(name, _)| {
            let field = ident(name);
            if *name == "direction" {
                quote!(#field: ::core::option::Option::Some(affector.#field))
            } else {
                quote!(#field: affector.#field)
            }
        });
    quote! {
        ::xrack_runtime::scene3d::model_particle_affectors(&(#model), |affector| {
            ::xrack_runtime::scene3d::ParticleAffectorDefinition {
                affector_kind: affector.affector_kind,
                #(#options,)*
                ..::core::default::Default::default()
            }.prepare(|key, scale| {
                __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_surface(key, scale, __xr_scene_mesh))
            }, |key, scale, shuffle| {
                __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_points(key, scale, shuffle, __xr_particle_points))
            })
        })
    }
}
