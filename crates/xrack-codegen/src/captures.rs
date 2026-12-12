use super::*;

pub(super) fn project_buffer_inputs(
    model: &TokenStream,
    fields: &[Parameter],
    named: bool,
) -> TokenStream {
    let limit = if named {
        quote!(::xrack_runtime::scene_effect::MAX_BUFFERS)
    } else {
        quote!(::xrack_runtime::material_shader::MAX_TEXTURES)
    };
    project_texture_inputs(model, fields, named, limit, false)
}

pub(super) fn project_texture_inputs(
    model: &TokenStream,
    fields: &[Parameter],
    named: bool,
    limit: TokenStream,
    preload: bool,
) -> TokenStream {
    let string = |name| scene_field(fields, name, "buffer", quote!(""));
    let empty_name = quote!(::std::string::String::new());
    let (name, previous) = if named {
        (
            scene_field(fields, "name", "buffer", empty_name),
            scene_field(fields, "previous-frame", "buffer", quote!(false)),
        )
    } else {
        (empty_name, quote!(false))
    };
    let texture = string("texture");
    let data = match fields
        .iter()
        .find(|field| field.name == "data")
        .map(|field| &field.ty)
    {
        Some(Type::TextureData2D) => quote!(::core::option::Option::Some(
            ::xrack_runtime::scene_effect::ShaderInputData::Plane(&buffer.data)
        )),
        Some(Type::TextureData3D) => quote!(::core::option::Option::Some(
            ::xrack_runtime::scene_effect::ShaderInputData::Volume(&buffer.data)
        )),
        _ => quote!(::core::option::Option::None),
    };
    let data = if preload && fields.iter().any(|field| field.name == "volume-data") {
        quote!(if buffer.volume_data.image().is_some() {
            ::core::option::Option::Some(
                ::xrack_runtime::scene_effect::ShaderInputData::Volume(&buffer.volume_data)
            )
        } else {
            #data
        })
    } else {
        data
    };
    let item = if preload { quote!("") } else { string("item") };
    let capture = if preload {
        quote!("")
    } else {
        string("capture")
    };
    let attachment = string("attachment");
    let space = string("color-space");
    let enabled = scene_field(fields, "enabled", "buffer", quote!(true));
    let filter = scene_field(fields, "filter", "buffer", quote!("linear"));
    let wrap_u = scene_field(fields, "wrap-u", "buffer", quote!("clamp"));
    let wrap_v = scene_field(fields, "wrap-v", "buffer", quote!("clamp"));
    let wrap_w = scene_field(fields, "wrap-w", "buffer", quote!("clamp"));
    let default_mip = if preload { "linear" } else { "" };
    let mip_filter = scene_field(fields, "mip-filter", "buffer", quote!(#default_mip));
    let min_filter = scene_field(fields, "min-filter", "buffer", quote!(""));
    let mag_filter = scene_field(fields, "mag-filter", "buffer", quote!(""));
    let max_anisotropy = scene_field(fields, "max-anisotropy", "buffer", quote!(1));
    quote!(::xrack_runtime::scene_effect::model_buffer_inputs(
        #model,
        #limit,
        |buffer| ::xrack_runtime::scene_effect::BufferInputDefinition {
            name: #name,
            previous_frame: #previous,
            texture: &(#texture),
            data: #data,
            item: &(#item),
            capture: &(#capture),
            attachment: ::xrack_runtime::scene_effect::CaptureAttachment::Color,
            color_space: &(#space),
            enabled: #enabled,
            sampling: ::xrack_runtime::scene_effect::BufferSampling::new(
                &(#filter), &(#wrap_u), &(#wrap_v)
            ).with_filters(&(#min_filter), &(#mag_filter))
                .with_wrap_w(&(#wrap_w))
                .with_mip_filter(&(#mip_filter))
                .with_max_anisotropy(#max_anisotropy),
        }.prepare_with_capture_output(&(#attachment), __xr_texture)
    ))
}

pub(super) fn project_scene_captures(
    model: &TokenStream,
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let field = |name, default| scene_field(fields, name, "capture", default);
    let camera = field("camera", quote!(""));
    let color_source = field("color-source", quote!(""));
    let depth_source = field("depth-source", quote!(""));
    let stencil_source = field("stencil-source", quote!(""));
    let stencil_clear = field("stencil-clear", quote!(0));
    let renderables = field("renderables", quote!("all"));
    let (augment_shader, augment_parameters, augment_textures) =
        project_capture_augment(fields, records, "capture");
    let effects = fields
        .iter()
        .find(|field| field.name == "effects")
        .and_then(|field| {
            let Type::RecordList(record) = &field.ty else {
                return None;
            };
            records.get(record.as_ref())
        })
        .map_or_else(
            || quote!(::core::option::Option::None),
            |fields| {
                let chain = project_scene_effects(&quote!(capture.effects), fields, records);
                quote!(::core::option::Option::Some(#chain))
            },
        );
    let override_material = fields
        .iter()
        .find(|field| field.name == "override-material")
        .and_then(|field| {
            project_scene_material_value(quote!(&capture.override_material), &field.ty, records)
        })
        .unwrap_or_else(|| quote!(::core::option::Option::None));
    let capture_outputs = quote!(&__xr_capture_outputs);
    let pipeline_state =
        project_capture_pipeline(fields, records, quote!(capture), &capture_outputs);
    let models = project_capture_models(fields, records, quote!(capture));
    let subpasses = project_capture_subpasses(fields, records, &capture_outputs);
    let shader_constants = project_capture_shader_constants(fields, records, quote!(capture));
    let scale = field("scale", quote!(1.0));
    let reflection_plane = field("reflection-plane", quote!(""));
    let background = field("background", quote!(::xrack_runtime::Color(0)));
    let color_format = field("color-format", quote!("rgba16f"));
    let mipmaps = field("mipmaps", quote!(false));
    let data_formats = xrack_runtime::scene_effect::MATERIAL_DATA_FORMAT_FIELDS
        .map(|name| field(name, quote!("rgba16f")));
    let color_attachments = fields.iter().find_map(|field| match &field.ty {
        Type::RecordList(record) if field.name == "color-attachments" => records.get(record.as_ref()),
        _ => None,
    }).map_or_else(
        || quote!(::xrack_runtime::scene_effect::CaptureColorAttachments::default()),
        |schema| {
            let format = scene_field(schema, "format", "output", quote!(""));
            let main = scene_field(schema, "main", "output", quote!(false));
            quote!(::xrack_runtime::scene_effect::model_capture_color_attachments(
                capture.color_attachments,
                |output| ::core::option::Option::Some(
                    ::xrack_runtime::scene_effect::CaptureColorAttachment::new(&output.name, &(#format))?
                        .with_main(#main),
                ),
            ))
        },
    );
    let depth_stencil_attachment = fields.iter().find_map(|field| match &field.ty {
        Type::Record(record) if field.name == "depth-stencil-attachment" => records.get(record.as_ref()),
        _ => None,
    }).map_or_else(
        || quote!(::xrack_runtime::scene_effect::CaptureDepthStencilAttachment::default()),
        |schema| {
            let depth = scene_field(schema, "depth-name", "output", quote!(""));
            let stencil = scene_field(schema, "stencil-name", "output", quote!(""));
            let format = schema.iter().any(|field| field.name == "format").then(|| {
                quote!(.with_format(&output.format))
            });
            quote!({
                let output = &capture.depth_stencil_attachment;
                ::xrack_runtime::scene_effect::CaptureDepthStencilAttachment::new(&(#depth), &(#stencil))
                    #format
            })
        },
    );
    let combine_attachments = field("combine-attachments", quote!(false));
    let skybox = if fields.iter().any(|field| field.name == "skybox") {
        quote!(::core::option::Option::Some(capture.skybox))
    } else {
        quote!(::core::option::Option::None)
    };
    let preserve_color = field("preserve-color", quote!(false));
    let preserve_depth_stencil = field("preserve-depth-stencil", quote!(false));
    let augment_uniforms = project_capture_uniforms(fields, records, "capture").map(|uniforms| {
        quote!(.map(|(name, prepared)| (name, prepared.with_augment_uniforms(&#uniforms))))
    });
    let multisample_count = fields.iter().any(|field| field.name == "multisample-count").then(|| {
        quote!(.map(|(name, prepared)| (name, prepared.with_multisample_count(capture.multisample_count))))
    });
    let prepare = if fields
        .iter()
        .any(|field| field.name == "discard-depth-stencil")
    {
        quote!(prepare_with_depth_stencil_discard(
            capture.discard_depth_stencil
        ))
    } else {
        quote!(prepare())
    };
    let attachment_reset_revision = field("attachment-reset-revision", quote!(0));
    let render_extensions = field(
        "render-extensions",
        quote!(::xrack_runtime::VecModel::default()),
    );
    let render_extension_revision = field("render-extension-revision", quote!(0));
    let depth_clear = field("depth-clear", quote!(1.0));
    let enabled = field("enabled", quote!(true));
    let layers = if fields.iter().any(|param| param.name == "layers") {
        quote!(::core::option::Option::Some(capture.layers))
    } else {
        quote!(::core::option::Option::None)
    };
    quote! {
        ::xrack_runtime::scene_effect::model_captures(#model, |capture| {
            let __xr_capture_outputs = #color_attachments;
            let (pipeline_state, raster, attachment_blends) = #pipeline_state;
            ::xrack_runtime::scene_effect::CaptureDefinition {
                name: &capture.name, camera: &(#camera), layers: #layers,
                reflection_plane: &(#reflection_plane),
                scale: #scale, background: #background, enabled: #enabled, depth_clear: #depth_clear,
                color_format: ::xrack_runtime::scene_effect::OutputFormat::parse(&(#color_format)),
                mipmaps: #mipmaps,
                material_data_formats: [#(::xrack_runtime::scene_effect::OutputFormat::parse(&(#data_formats))),*],
                combine_attachments: #combine_attachments,
                skybox: #skybox,
                retention: ::xrack_runtime::scene_effect::CaptureRetention {
                    color: #preserve_color,
                    depth_stencil: #preserve_depth_stencil,
                    reset_revision: #attachment_reset_revision,
                },
                color_source: &(#color_source), depth_source: &(#depth_source),
                stencil_source: &(#stencil_source), stencil_clear: #stencil_clear,
                renderables: &(#renderables), models: (#models).unwrap_or_default(), subpasses: #subpasses,
                shader_constants: #shader_constants,
                color_attachments: __xr_capture_outputs,
                depth_stencil_attachment: #depth_stencil_attachment,
                override_material: #override_material,
                augment_shader: #augment_shader,
                augment_parameters: #augment_parameters,
                augment_textures: #augment_textures,
                effects: #effects,
                render_extensions: (#render_extensions).into_snapshot().into(),
                render_extension_revision: #render_extension_revision,
                pipeline_state, raster, attachment_blends,
            }.#prepare
                #augment_uniforms
                #multisample_count
        })
    }
}

fn project_capture_models(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    owner: TokenStream,
) -> TokenStream {
    let Some(schema) = fields
        .iter()
        .find(|field| field.name == "models")
        .and_then(|field| match &field.ty {
            Type::Record(record) => records.get(record.as_ref()),
            _ => None,
        })
    else {
        return quote!(
            ::core::option::Option::<::xrack_runtime::scene_effect::CaptureModels>::None
        );
    };
    let scale = scene_field(schema, "scale", "__models", quote!(1.0));
    let selection = project_model_selection(schema, &quote!(#owner.models), scale);
    quote!(::core::option::Option::Some(#selection))
}

pub(super) fn project_model_selection(
    schema: &[Parameter],
    value: &TokenStream,
    scale: TokenStream,
) -> TokenStream {
    let names = |field| {
        scene_field(
            schema,
            field,
            "__models",
            quote!(::xrack_runtime::VecModel::default()),
        )
    };
    let include = names("include");
    let exclude = names("exclude");
    let recursive = scene_field(schema, "recursive", "__models", quote!(false));
    quote!({
        let __models = #value;
        ::xrack_runtime::scene_effect::CaptureModels::new((#include).into_snapshot(), (#exclude).into_snapshot(), #recursive, #scale)
    })
}

fn project_capture_pipeline(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    owner: TokenStream,
    outputs: &TokenStream,
) -> TokenStream {
    fields
        .iter()
        .find(|field| field.name == "pipeline-state")
        .and_then(|field| match &field.ty {
            Type::Record(record) => records.get(record.as_ref()),
            _ => None,
        })
        .map_or_else(
            || {
                quote!((
                    ::xrack_runtime::scene_effect::CapturePipelineState::default(),
                    ::xrack_runtime::scene_effect::CaptureRasterSettings::default(),
                    ::std::sync::Arc::default(),
                ))
            },
            |schema| {
                let state = |name, default| scene_field(schema, name, "__state", default);
                let optional_bool = |name| {
                    let field = ident(name);
                    if schema.iter().any(|parameter| parameter.name == name) {
                        quote!(::core::option::Option::Some(__state.#field))
                    } else {
                        quote!(::core::option::Option::None)
                    }
                };
                let enabled = state("enabled", quote!(true));
                let depth_test = optional_bool("depth-test");
                let depth_write = optional_bool("depth-write");
                let depth_compare = state("depth-compare", quote!(""));
                let cull = state("cull-mode", quote!(""));
                let blend = state("blend-mode", quote!(""));
                let viewport = project_capture_rect(schema, records, "viewport");
                let scissor = project_capture_rect(schema, records, "scissor");
                let stencil = project_capture_stencil(schema, records);
                let target_blend = project_capture_target_blend(schema, records);
                let attachment_blends = project_attachment_blends(schema, records, outputs);
                let constant = if schema.iter().any(|field| field.name == "blend-constant") {
                    quote!(::core::option::Option::Some(__state.blend_constant))
                } else {
                    quote!(::core::option::Option::None)
                };
                let color_write = state("color-write", quote!(true));
                let polygon_mode = state("polygon-mode", quote!("fill"));
                quote!({
                    let __state = #owner.pipeline_state;
                    if #enabled {
                        let (__color_blend, __aux_blends) = ::xrack_runtime::scene_effect::split_capture_color_blend(#attachment_blends, #target_blend);
                        (
                            ::xrack_runtime::scene_effect::CapturePipelineState::new(
                                #depth_test, #depth_write, &(#depth_compare), &(#cull), &(#blend),
                            ).with_stencil(#stencil, #color_write)
                                .with_target_blend(__color_blend).with_blend_constant(#constant).with_polygon_mode(&(#polygon_mode)),
                            ::xrack_runtime::scene_effect::CaptureRasterSettings {
                                viewport: #viewport,
                                scissor: #scissor,
                            },
                            __aux_blends,
                        )
                    } else {
                        ::core::default::Default::default()
                    }
                })
            },
        )
}

fn project_capture_augment(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    owner: &str,
) -> (TokenStream, TokenStream, TokenStream) {
    let name = ident(owner);
    let shader = if fields.iter().any(|field| field.name == "augment-shader") {
        quote!(__xr_material_shader(&#name.augment_shader))
    } else {
        quote!(::core::option::Option::None)
    };
    let parameters = scene_field(
        fields,
        "augment-parameters",
        owner,
        quote!(::xrack_runtime::Vector3D::default()),
    );
    let textures = fields
        .iter()
        .find_map(|field| match &field.ty {
            Type::RecordList(record) if field.name == "augment-textures" => {
                records.get(record.as_ref())
            }
            _ => None,
        })
        .map_or_else(
            || quote!(::std::vec::Vec::new()),
            |fields| project_buffer_inputs(&quote!(#name.augment_textures), fields, false),
        );
    (shader, parameters, textures)
}

fn project_capture_uniforms(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    owner: &str,
) -> Option<TokenStream> {
    let Type::Record(record) = &fields
        .iter()
        .find(|field| field.name == "augment-uniforms")?
        .ty
    else {
        return None;
    };
    let fields = records.get(record.as_ref())?;
    let owner = ident(owner);
    Some(project_shader_uniform_record(
        record,
        fields,
        &quote!(#owner.augment_uniforms),
    ))
}

fn project_capture_subpasses(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    outputs: &TokenStream,
) -> TokenStream {
    let Some(schema) = fields
        .iter()
        .find(|field| field.name == "subpasses")
        .and_then(|field| match &field.ty {
            Type::RecordList(record) => records.get(record.as_ref()),
            _ => None,
        })
    else {
        return quote!(::std::sync::Arc::default());
    };
    let field = |name, default| scene_field(schema, name, "subpass", default);
    let layers = if schema.iter().any(|field| field.name == "layers") {
        quote!(::core::option::Option::Some(subpass.layers))
    } else {
        quote!(::core::option::Option::None)
    };
    let state = project_capture_pipeline(schema, records, quote!(subpass), outputs);
    let shader_constants = project_capture_shader_constants(schema, records, quote!(subpass));
    let models = project_capture_models(schema, records, quote!(subpass));
    let renderables = field("renderables", quote!("all"));
    let mode = field("material-mode", quote!("inherit"));
    let uniforms = project_capture_uniforms(schema, records, "subpass")
        .map(|uniforms| quote!(.with_augment_uniforms(::core::option::Option::Some(#uniforms))));
    let augment = schema
        .iter()
        .any(|field| field.name == "augment-shader")
        .then(|| {
            let (shader, parameters, textures) =
                project_capture_augment(schema, records, "subpass");
            quote!(.with_augment(#shader, #parameters, #textures))
        });
    let enabled = field("enabled", quote!(true));
    let material = schema
        .iter()
        .find(|field| field.name == "override-material")
        .and_then(|field| {
            project_scene_material_value(quote!(&subpass.override_material), &field.ty, records)
        })
        .unwrap_or_else(|| quote!(::core::option::Option::None));
    quote!(::xrack_runtime::scene_effect::model_capture_subpasses(capture.subpasses, |subpass| {
        (#enabled).then(|| {
            let (state, _, blends) = #state;
            ::xrack_runtime::scene_effect::CaptureSubpass::new(#layers, &(#renderables), state, blends, #models, #material)
                .with_material_mode(&(#mode))
                .with_shader_constants(#shader_constants)
                #uniforms
                #augment
        })
    }))
}

fn project_capture_shader_constants(
    fields: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    owner: TokenStream,
) -> TokenStream {
    let Some(schema) = fields.iter().find_map(|field| match &field.ty {
        Type::RecordList(record) if field.name == "shader-constants" => {
            records.get(record.as_ref())
        }
        _ => None,
    }) else {
        return quote!(::xrack_runtime::scene_effect::CaptureShaderConstants::default());
    };
    let enabled = scene_field(schema, "enabled", "constant", quote!(true));
    let value = match schema
        .iter()
        .find(|field| field.name == "value")
        .map(|field| &field.ty)
    {
        Some(Type::Bool) => quote!(::core::primitive::f64::from(constant.value)),
        Some(Type::Int) => quote!(constant.value as ::core::primitive::f64),
        Some(Type::Float) => quote!(constant.value),
        _ => quote!(1.0),
    };
    quote!(::xrack_runtime::scene_effect::model_capture_shader_constants(#owner.shader_constants, |constant| {
        (#enabled).then(|| (constant.name.to_string(), #value))
    }))
}

fn project_capture_stencil(
    schema: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let Some(fields) = schema
        .iter()
        .find(|field| field.name == "stencil")
        .and_then(|field| match &field.ty {
            Type::Record(record) => records.get(record.as_ref()),
            _ => None,
        })
    else {
        return quote!(::core::option::Option::None);
    };
    let prop = |name, default| scene_field(fields, name, "__stencil", default);
    let enabled = prop("enabled", quote!(true));
    let reference = prop("reference", quote!(0));
    let read_mask = prop("read-mask", quote!(255));
    let write_mask = prop("write-mask", quote!(255));
    let compare = prop("compare", quote!(""));
    let fail = prop("fail", quote!(""));
    let depth_fail = prop("depth-fail", quote!(""));
    let pass = prop("pass", quote!(""));
    quote!({
        let __stencil = &__state.stencil;
        (#enabled).then(|| ::xrack_runtime::scene_effect::CaptureStencilState::new(
            [#reference, #read_mask, #write_mask], &(#compare), [&(#fail), &(#depth_fail), &(#pass)],
        ))
    })
}

fn project_capture_rect(
    schema: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    name: &str,
) -> TokenStream {
    let Some(rect) =
        schema
            .iter()
            .find(|field| field.name == name)
            .and_then(|field| match &field.ty {
                Type::Record(record) => records.get(record.as_ref()),
                _ => None,
            })
    else {
        return quote!(::core::option::Option::None);
    };
    let field = ident(name);
    let enabled = scene_field(rect, "enabled", "__rect", quote!(true));
    quote!({
        let __rect = &__state.#field;
        (#enabled).then(|| ::xrack_runtime::scene_effect::CaptureRect::new(
            __rect.x, __rect.y, __rect.width, __rect.height,
        ))
    })
}

fn project_capture_target_blend(
    schema: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> TokenStream {
    let Some(fields) = schema
        .iter()
        .find(|field| field.name == "target-blend")
        .and_then(|field| match &field.ty {
            Type::Record(record) => records.get(record.as_ref()),
            _ => None,
        })
    else {
        return quote!(::core::option::Option::None);
    };
    let blend = project_target_blend_value(fields);
    quote!({ let __blend = &__state.target_blend; #blend })
}

fn project_attachment_blends(
    schema: &[Parameter],
    records: &BTreeMap<&str, Vec<Parameter>>,
    outputs: &TokenStream,
) -> TokenStream {
    let Some(fields) = schema
        .iter()
        .find(|field| field.name == "target-blends")
        .and_then(|field| match &field.ty {
            Type::RecordList(record) => records.get(record.as_ref()),
            _ => None,
        })
    else {
        return quote!(::std::sync::Arc::default());
    };
    let blend = project_target_blend_value(fields);
    quote!(::xrack_runtime::scene_effect::model_attachment_blends(__state.target_blends, |__blend| {
        ::xrack_runtime::scene_effect::CaptureAttachmentBlend::for_output(#outputs, &__blend.attachment, (#blend)?)
    }))
}

fn project_target_blend_value(fields: &[Parameter]) -> TokenStream {
    let prop = |name, default| scene_field(fields, name, "__blend", default);
    let enabled = prop("enabled", quote!(true));
    let blend_enabled = prop("blend-enabled", quote!(true));
    let write_mask = prop("write-mask", quote!(15));
    let constant = prop("constant", quote!(::xrack_runtime::Color(0)));
    let color =
        ["source-color", "destination-color", "color-operation"].map(|name| prop(name, quote!("")));
    let alpha =
        ["source-alpha", "destination-alpha", "alpha-operation"].map(|name| prop(name, quote!("")));
    quote!({
        (#enabled).then(|| ::xrack_runtime::scene_effect::CaptureTargetBlend::new(
            #blend_enabled, #write_mask, [#(&(#color)),*], [#(&(#alpha)),*], #constant,
        ))
    })
}

pub(super) fn project_shader_uniform_record(
    record: &str,
    fields: &[Parameter],
    value: &TokenStream,
) -> TokenStream {
    let fields = fields.iter().map(|field| {
        let name = &field.name;
        let member = ident(name);
        quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__uniforms.#member)))
    });
    quote!({
        let __uniforms = #value;
        ::xrack_runtime::RecordValue::new(
            #record, ::std::collections::BTreeMap::from([#(#fields),*])
        )
    })
}
