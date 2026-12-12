use super::*;

pub(super) fn project_scene_effects(
    model: &TokenStream,
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let field = |name, default| scene_field(fields, name, "pass", default);
    let strength = field("strength", quote!(1.0));
    let depth = field("depth", quote!(false));
    let scale = field("scale", quote!(1.0));
    let parameters = field("parameters", quote!(::xrack_runtime::Vector3D::default()));
    let history = field("history", quote!(false));
    let format = field("output-format", quote!("rgba16f"));
    let add_uniforms = if let Some(Type::Record(record)) = fields
        .iter()
        .find(|field| field.name == "uniforms")
        .map(|field| &field.ty)
        && let Some(fields) = records.get(record.as_ref())
    {
        let uniforms = project_shader_uniform_record(record, fields, &quote!(pass.uniforms));
        quote!(.map(|effect| effect.with_uniforms(#uniforms)))
    } else {
        TokenStream::new()
    };
    let add_buffers = if fields
        .iter()
        .any(|item| matches!(item.name.as_str(), "input" | "output" | "buffers"))
    {
        let output = field("output", quote!(::std::string::String::new()));
        let input = field("input", quote!(::std::string::String::new()));
        let buffers = if let Some(Type::RecordList(record)) = fields
            .iter()
            .find(|item| item.name == "buffers")
            .map(|item| &item.ty)
        {
            let fields = records.get(record.as_ref()).map_or(&[][..], Vec::as_slice);
            project_buffer_inputs(&quote!(pass.buffers), fields, true)
        } else {
            quote!(::std::vec::Vec::new())
        };
        quote!(.map(|effect| effect.with_buffers(#output, #input, #buffers)))
    } else {
        TokenStream::new()
    };
    quote! {
        ::xrack_runtime::scene_effect::model_passes(#model, |pass| {
            ::xrack_runtime::scene_effect::Pass::new(pass.shader, #strength, #depth, #scale, #parameters)
                #add_uniforms
                #add_buffers
                .map(|effect| effect.with_history(#history).with_output_format(&(#format)))
        })
    }
}

pub(super) fn project_fog_volumes(model: &TokenStream, fields: &[Parameter]) -> TokenStream {
    let field = |name, default| scene_field(fields, name, "volume", default);
    let visible = field("visible", quote!(true));
    let parent = field("parent", quote!(::std::string::String::new()));
    let parent_node = field("parent-node", quote!(::std::string::String::new()));
    let shape = field("fog-shape", quote!("box"));
    let layers = field(
        "layers",
        quote!(::xrack_runtime::scene3d::MAIN_LAYER as i64),
    );
    let yaw = field("yaw", quote!(0.0));
    let pitch = field("pitch", quote!(0.0));
    let roll = field("roll", quote!(0.0));
    let height_enabled = field("fog-height-enabled", quote!(false));
    let height_start = field("fog-height-start", quote!(10.0));
    let height_end = field("fog-height-end", quote!(0.0));
    let noise_amount = field("fog-noise-amount", quote!(0.0));
    let noise_scale = field("fog-noise-scale", quote!(0.8));
    let noise_offset = field(
        "fog-noise-offset",
        quote!(::xrack_runtime::Vector3D::default()),
    );
    quote! {
        ::xrack_runtime::scene3d::model_fog_volumes(&(#model), |volume| {
            if !(#visible) { return ::core::option::Option::None; }
            ::xrack_runtime::scene3d::FogVolumeDefinition {
                position: volume.position, size: volume.size,
                density: volume.density, color: volume.color, shape: &(#shape), layers: (#layers) as u64,
                angles: [#yaw, #pitch, #roll],
                height: (#height_enabled).then(|| [#height_start, #height_end]),
                noise: ::xrack_runtime::scene3d::FogNoise::prepare(#noise_amount, #noise_scale, #noise_offset),
            }.prepare().map(|fog| fog.with_parent(#parent, #parent_node))
        })
    }
}

pub(super) fn project_reflections(model: &TokenStream, fields: &[Parameter]) -> TokenStream {
    let field = |name, default| scene_field(fields, name, "probe", default);
    let clear = fields
        .iter()
        .any(|field| field.name == "clear-color")
        .then(|| quote!(::core::option::Option::Some(probe.clear_color)))
        .unwrap_or_else(|| quote!(::core::option::Option::None));
    let capture_skybox = field("capture-skybox", quote!(true));
    let capture_sections = field("capture-sections", quote!(true));
    let visible = field("visible", quote!(true));
    let parent = field("parent", quote!(::std::string::String::new()));
    let parent_node = field("parent-node", quote!(::std::string::String::new()));
    let offset = field("box-offset", quote!(::xrack_runtime::Vector3D::default()));
    let yaw = field("yaw", quote!(0.0));
    let pitch = field("pitch", quote!(0.0));
    let roll = field("roll", quote!(0.0));
    let intensity = field("intensity", quote!(1.0));
    let parallax = field("parallax-correction", quote!(false));
    let debug_view = field("debug-view", quote!(false));
    let layers = field(
        "layers",
        quote!(::xrack_runtime::scene3d::MAIN_LAYER as i64),
    );
    let source = field("source", quote!(::std::string::String::new()));
    let texture = field("texture", quote!(::std::string::String::new()));
    let size = field("capture-size", quote!(128));
    let refresh = field("refresh-mode", quote!(::std::string::String::new()));
    let revision = field("capture-revision", quote!(0));
    let slicing = field("time-slicing", quote!(::std::string::String::new()));
    quote! {
        ::xrack_runtime::scene3d::model_reflections(&(#model), |probe| {
            if !#visible { return ::core::option::Option::None; }
            let source = ::xrack_runtime::scene3d::ReflectionSource::resolve(
                (&(#texture), &(#source)), (#size, &(#refresh), #revision, &(#slicing)),
                __xr_environment, __xr_texture,
            )?;
            ::xrack_runtime::scene3d::ReflectionProbe::prepare(source,
                probe.position, probe.box_size, #offset, [#yaw, #pitch, #roll], #intensity, #parallax)
                .map(|reflection| reflection.with_layers((#layers) as u64)
                    .with_debug_view(#debug_view).with_parent(#parent, #parent_node)
                    .with_capture_background(#clear, #capture_skybox)
                    .with_capture_sections(#capture_sections))
        })
    }
}

pub(super) fn project_scene_lights(model: &TokenStream, fields: &[Parameter]) -> TokenStream {
    let ambient = scene_field(
        fields,
        "ambient-color",
        "light",
        quote!(::xrack_runtime::Color(0x000000ff)),
    );
    let casts = scene_field(fields, "casts-shadow", "light", quote!(true));
    let filter = scene_field(fields, "shadow-filter", "light", quote!("bilinear"));
    let sampling = scene_field(fields, "shadow-sampling", "light", quote!("fixed"));
    let bake_mode = scene_field(fields, "bake-mode", "light", quote!("disabled"));
    let strength = scene_field(
        fields,
        "shadow-strength",
        "light",
        quote!(::xrack_runtime::scene3d::ShadowSampling::DEFAULT_STRENGTH),
    );
    let radius = scene_field(
        fields,
        "shadow-radius",
        "light",
        quote!(::xrack_runtime::scene3d::ShadowSampling::DEFAULT_RADIUS),
    );
    let optional = |field| {
        if fields.iter().any(|param| param.name == field) {
            let name = ident(field);
            quote!(::core::option::Option::Some(light.#name))
        } else {
            quote!(::core::option::Option::None)
        }
    };
    let world_radius = optional("shadow-world-radius");
    let falloff = xrack_syntax::builtins::SCENE_LIGHT_FALLOFF_FIELDS.map(optional);
    let bias = optional("shadow-bias");
    let far = optional("shadow-map-far");
    let resolution = optional("shadow-map-size");
    let precision = scene_field(fields, "shadow-map-precision", "light", quote!(""));
    let cascades = optional("shadow-cascades");
    let splits = ["shadow-split-1", "shadow-split-2", "shadow-split-3"].map(optional);
    let blend = optional("shadow-cascade-blend");
    let balance = optional("shadow-split-balance");
    let lock = optional("shadow-lock-texels");
    let parent = scene_field(
        fields,
        "parent",
        "light",
        quote!(::std::string::String::new()),
    );
    let scope = scene_field(
        fields,
        "scope",
        "light",
        quote!(::std::string::String::new()),
    );
    let visible = scene_field(fields, "visible", "light", quote!(true));
    let layers = scene_field(
        fields,
        "layers",
        "light",
        quote!(::xrack_runtime::scene3d::MAIN_LAYER as i64),
    );
    quote! {
        ::xrack_runtime::scene3d::model_lights(&(#model), |light| {
            if !(#visible) {
                return ::core::option::Option::None;
            }
            ::xrack_runtime::scene3d::SceneLightDefinition {
                kind: &light.kind,
                position: [light.x, light.y, light.z],
                yaw: light.yaw,
                elevation: light.elevation,
                intensity: light.intensity,
                color: light.color,
                ambient_color: #ambient,
                range: light.range,
                falloff: [#(#falloff),*],
                inner_angle: light.inner_angle,
                outer_angle: light.outer_angle,
                casts_shadow: #casts,
                shadow_filter: &(#filter),
                shadow_sampling: &(#sampling),
                shadow_strength: #strength,
                shadow_radius: #radius,
                shadow_world_radius: #world_radius,
                shadow_bias: #bias,
                shadow_projection: ::xrack_runtime::scene3d::ShadowProjectionSettings::new(
                    #far, #resolution, &(#precision), #cascades, [#(#splits),*], #blend, #balance, #lock,
                ),
                bake_mode: &(#bake_mode),
                layers: (#layers) as u64,
            }.prepare().map(|source| (source, #parent, #scope))
        })
    }
}
