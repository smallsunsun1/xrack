use super::*;

impl<'a> Generator<'a> {
    pub(super) fn emit_element_bindings(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        binding_op: OperationKind,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            name,
            key,
            scope,
            ..
        } = site;
        let mut state_overrides = BTreeMap::<_, Vec<_>>::new();
        for binding in element.children_of(OperationKind::StateSet) {
            state_overrides
                .entry(binding.attr("name")?)
                .or_default()
                .push(binding);
        }
        let action = action_ref(element);
        let action_enabled = format_ident!("{name}_action_enabled");
        if let Some(action) = action {
            let render = action_render_method(action);
            out.extend(quote! {
                self.#render(&mut #name);
                let #action_enabled = #name.boolean("enabled", true);
            });
        }
        if element.planned_fill_instances(self.use_visual_plan) {
            out.extend(quote!(#name.mark_instance_fill();));
        }
        let update_plan = element.element_update_plan(self.use_visual_plan);
        if update_plan != ::xrack_runtime::UpdatePlan::NONE {
            let bits = update_plan.bits();
            out.extend(
                quote!(#name.apply_update_plan(::xrack_runtime::UpdatePlan::from_bits(#bits));),
            );
        }
        let record_combo = self.record_combos.get(key);
        self.emit_visual_bindings(
            site,
            out,
            binding_op,
            &state_overrides,
            record_combo.is_some(),
        )?;
        self.emit_control_properties(site, out)?;
        if let Some(combo) = record_combo {
            self.render_combo_model(element, combo, scope, name, out)?;
        }
        self.render_state_overrides(element, scope, name, &state_overrides, out)?;
        if action.is_some() {
            out.extend(quote! {
                let #action_enabled = #action_enabled && #name.boolean("enabled", true);
                #name.set_property("enabled", ::xrack_runtime::Value::Bool(#action_enabled));
            });
        }
        Ok(())
    }

    fn emit_visual_bindings(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
        binding_op: OperationKind,
        state_overrides: &BTreeMap<&str, Vec<OperationRef<'a>>>,
        record_combo: bool,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            name,
            scope,
            ..
        } = site;
        for binding in element.children_of(binding_op) {
            let id = binding.require_property_id()?;
            let key = id.name();
            let plan = Plan::resolve(element.item_kind(), id);
            if plan == Plan::Canvas {
                continue;
            }
            if binding_op == OperationKind::Bind
                && matches!(
                    id,
                    Prop::CONTENT_X
                        | Prop::CONTENT_Y
                        | Prop::ROW_HEIGHT_FIELD
                        | Prop::SECTION_FIELD
                        | Prop::TYPEAHEAD_FIELD
                        | Prop::ROW_KEY_FIELD
                        | Prop::ROW_VISIBLE_FIELD
                        | Prop::ROW_HEADER_FIELD
                        | Prop::CLIPBOARD_TEXT
                )
            {
                continue;
            }
            if element
                .item_kind()
                .is_some_and(|kind| xrack_syntax::builtins::item_text_submission_rule(kind, key))
            {
                continue;
            }
            if state_overrides.contains_key(key) {
                continue;
            }
            if record_combo
                && matches!(
                    id,
                    Prop::MODEL | Prop::TEXT_ROLE | Prop::VALUE_ROLE | Prop::ENABLED_ROLE
                )
            {
                continue;
            }
            if element.require_item_kind() == Ok(ItemKind::StandardListView)
                && matches!(id, Prop::MODEL | Prop::TEXT_ROLE)
            {
                continue;
            }
            if (element.require_item_kind() == Ok(ItemKind::StandardTableView) && id == Prop::MODEL)
                || (element.require_item_kind() == Ok(ItemKind::TableColumn) && id == Prop::FIELD)
            {
                continue;
            }
            if controlled_properties(element).any(|(property, _)| key == property) {
                continue;
            }
            let value = self.visual_value(binding, scope)?;
            match plan {
                Plan::Wheel => {
                    out.extend(quote!(#name.set_tumbler_items(::xrack_runtime::TumblerItems::new(#value));));
                    continue;
                }
                Plan::Combo => {
                    out.extend(quote!(#name.set_string_combo_model(#value);));
                    continue;
                }
                _ => {}
            }
            let value = self.project_binding_value(element, binding, plan, id, value)?;
            let label = element.attribute("id").unwrap_or_default();
            let value = quote!({
                let _trace=::xrack_runtime::update_profile::work("binding",#label,::core::option::Option::Some(#key));
                #value
            });
            let storage_key = property_key(key);
            if binding_op == OperationKind::LayoutBind {
                out.extend(quote!(#name.set_instance_layout_property(#storage_key, #value);));
            } else {
                out.extend(quote!(#name.set_property(#storage_key, #value);));
            }
            if self.use_visual_plan && binding.has_precompiled_path() {
                let commands: String =
                    serde_json::from_str(self.operand(binding, 0)?.attr("value")?)
                        .map_err(|error| error.to_string())?;
                if let Some(path) = self.paths.get(commands.as_str()) {
                    out.extend(quote!(#name.set_precompiled_path(&#path);));
                }
            }
        }
        Ok(())
    }

    fn emit_control_properties(
        &self,
        site: ElementSite<'a, '_>,
        out: &mut TokenStream,
    ) -> Result<(), String> {
        let ElementSite {
            element,
            name,
            scope,
            ..
        } = site;
        if let Some(link) = element.children_of(OperationKind::RowLink).next() {
            let property = link.attr("name")?;
            let flag = if property == "text" {
                "editable"
            } else {
                "table-editor"
            };
            let value = self.visual_value(link, scope)?;
            out.extend(
                quote!(#name.set_property(#property, ::xrack_runtime::Value::from(#value));),
            );
            if element.attribute("delegate").is_none() {
                out.extend(quote!(#name.set_property(#flag, ::xrack_runtime::Value::Bool(true));));
            }
        }
        let popup_value = element.item_kind().and_then(picker_value);
        for (property, ty) in controlled_properties(element) {
            if popup_value
                .as_ref()
                .is_some_and(|(name, _)| property == *name)
            {
                continue;
            }
            if property == "edit-text" && default_combo_edit_text(element) {
                let field = control_field(element_key(element)?, property);
                out.extend(quote! {
                    if let Some(value) = self.__state.#field.explicit_value() {
                        #name.set_property("edit-text", ::xrack_runtime::Value::String(value));
                    }
                });
                continue;
            }
            let value = self.control_value_in(element, property, ty, scope)?;
            if property == "styled-content" {
                out.extend(quote!(#name.set_editable_styled_text(#value);));
                continue;
            }
            out.extend(quote! {
                #name.set_property(#property, ::xrack_runtime::Value::from(#value));
            });
        }
        Ok(())
    }

    fn project_binding_value(
        &self,
        element: OperationRef<'a>,
        binding: OperationRef<'a>,
        plan: Plan,
        id: Prop,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        Ok(match plan {
            Plan::Wheel | Plan::Combo => unreachable!("choice models are installed on the node"),
            Plan::Canvas => {
                unreachable!("canvas commands are grouped before individual value emission")
            }
            Plan::GameActions => {
                let handle = focus_handle(element_key(element)?);
                quote!(::xrack_runtime::Value::RecordList(
                    self.__state.#handle.project_game_actions(&(#value), |row| (&row.action, &row.key))
                ))
            }
            Plan::TileStream => quote!(::xrack_runtime::Value::tile_stream(#value)),
            Plan::Geometry => self.emit_geometry_value(binding, value)?,
            Plan::ModelList => self.emit_model_list_value(binding, value, id)?,
            Plan::RandomInstances => self.emit_random_instances_value(binding, value)?,
            Plan::Settings => self.emit_settings_value(binding, value, id)?,
            Plan::Material => self.emit_material_value(binding, value, id)?,
            Plan::SceneModel => self.emit_scene_model_value(binding, value)?,
            Plan::PreloadModel => {
                quote!(::xrack_runtime::Value::SceneObjects(#value))
            }
            Plan::PreloadMeshes => quote!(::xrack_runtime::Value::ScenePreloadMeshes(
                __XR_SCENE_PROJECTIONS.with(|cache| cache.preload_meshes(&(#value), __xr_scene_mesh))
            )),
            Plan::PreloadTextures => self.emit_preload_textures_value(binding, value)?,
            Plan::Environment => {
                quote!(::xrack_runtime::Value::SceneEnvironment(__xr_environment(&(#value))))
            }
            Plan::SkyboxTexture => {
                quote!(::xrack_runtime::Value::SceneCubemap(
                    __xr_texture(&(#value)).and_then(::xrack_runtime::scene3d::TextureAsset3D::into_cubemap)
                ))
            }
            Plan::Sky | Plan::Scissor => self.emit_sky_value(binding, value, id)?,
            Plan::Lights => {
                let ty = operand_type(binding).ok_or("missing 3D light type")?;
                let lights = project_scene_lights(&value, self.scene_record_fields(&ty));
                quote!(::xrack_runtime::Value::SceneLights(#lights))
            }
            Plan::Emitters => {
                let ty = operand_type(binding).ok_or("missing particle emitter model type")?;
                let emitters =
                    project_particles(&value, self.scene_record_fields(&ty), self.records);
                quote!(::xrack_runtime::Value::SceneParticleEmitters(#emitters))
            }
            Plan::ParticleModels => quote!({
                ::xrack_runtime::Value::SceneParticleInstanceModels(
                    __XR_SCENE_PROJECTIONS.with(|cache| cache.particle_instance_models(
                        &(#value),
                        |link| ::core::option::Option::Some((link.emitter.clone(), link.model.clone())),
                    )),
                )
            }),
            Plan::Affectors => {
                let ty = operand_type(binding).ok_or("missing particle affector model type")?;
                let affectors = project_particle_affectors(&value, self.scene_record_fields(&ty));
                quote!(::xrack_runtime::Value::SceneParticleAffectors(#affectors))
            }
            Plan::EmissionTrack => {
                let ty = operand_type(binding).ok_or("missing emission track schema")?;
                let track =
                    crate::particles::project_birth_keys(&value, self.scene_record_fields(&ty));
                quote!(::xrack_runtime::Value::SceneParticleTrack(#track))
            }
            Plan::PathPoints => quote!(
                ::xrack_runtime::Value::ScenePathPoints(
                    ::xrack_runtime::scene3d::ScenePathPoints::from_model(
                        &(#value), |row| ::core::option::Option::Some(row.position),
                    ),
                )
            ),
            Plan::SectionPlanes => self.emit_section_planes_value(binding, value)?,
            Plan::FogVolumes => {
                let ty = operand_type(binding).ok_or("missing fog volume model type")?;
                let volumes = project_fog_volumes(&value, self.scene_record_fields(&ty));
                quote!(::xrack_runtime::Value::SceneFogVolumes(#volumes))
            }
            Plan::Captures => {
                let ty = operand_type(binding).ok_or("missing scene capture list type")?;
                let captures =
                    project_scene_captures(&value, self.scene_record_fields(&ty), self.records);
                quote!(::xrack_runtime::Value::SceneCaptures(#captures))
            }
            Plan::Uniforms => self.emit_uniforms_value(binding, value)?,
            Plan::RenderModels => self.emit_render_models_value(binding, value)?,
            Plan::Effects => {
                let ty = operand_type(binding).ok_or("missing 3D effect pass list type")?;
                let effects =
                    project_scene_effects(&value, self.scene_record_fields(&ty), self.records);
                quote!(::xrack_runtime::Value::SceneEffects(#effects))
            }
            Plan::Reflections => {
                let ty = operand_type(binding).ok_or("missing reflection probe model type")?;
                let probes = project_reflections(&value, self.scene_record_fields(&ty));
                quote!(::xrack_runtime::Value::SceneReflections(#probes))
            }
            Plan::Direct => quote!(::xrack_runtime::Value::from(#value)),
        })
    }
    fn emit_geometry_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let Some(Type::Record(record)) = operand_type(binding) else {
            return Err("missing Model3D geometry record".into());
        };
        let schema = self
            .records
            .get(record.as_ref())
            .ok_or("unknown Model3D geometry record")?;
        let geometry = project_scene_geometry(schema, self.records, true, quote!(__geometry));
        Ok(quote!({
            let __geometry = #value;
            let mesh_inputs = &::xrack_runtime::scene3d::SceneMeshInputs::default();
            ::xrack_runtime::Value::SpatialGeometry(
                (#geometry).and_then(::xrack_runtime::scene3d::SceneGeometryInput::into_spatial)
            )
        }))
    }

    fn emit_model_list_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
        id: Prop,
    ) -> Result<TokenStream, String> {
        let key = id.name();
        let ty = operand_type(binding).ok_or_else(|| format!("missing {key} record list"))?;
        let schema = self.scene_record_fields(&ty);
        let (variant, prepared) = match id {
            Prop::ANIMATION_LAYERS => (
                quote!(SpatialAnimationLayers),
                project_animation_layers(&value, schema),
            ),
            Prop::ANIMATION_NODE_OVERRIDES => (
                quote!(SpatialAnimationOverrides),
                project_animation_node_overrides(&value, schema),
            ),
            Prop::IMPORTED_CAMERA_OVERRIDES => {
                let rows = project_imported_camera_overrides(&value, schema);
                (quote!(SpatialImportedCameras), quote!((#rows).into()))
            }
            Prop::IMPORTED_LIGHT_OVERRIDES => {
                let rows = project_imported_light_overrides(&value, schema);
                (quote!(SpatialImportedLights), quote!((#rows).into()))
            }
            _ => (
                quote!(SpatialSkinJoints),
                project_skin_joints(&value, schema),
            ),
        };
        Ok(quote!({
            let mesh_inputs = &::xrack_runtime::scene3d::SceneMeshInputs::default();
            ::xrack_runtime::Value::#variant(#prepared)
        }))
    }

    fn emit_random_instances_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let Some(Type::Record(record)) = operand_type(binding) else {
            return Err("missing Model3D random instance settings".into());
        };
        let schema = self
            .records
            .get(record.as_ref())
            .ok_or("unknown Model3D random instance settings")?;
        let random = project_random_instances(value, schema, self.records);
        Ok(quote!(::xrack_runtime::Value::InstanceTable3D(
            ::xrack_runtime::InstanceTable3D::from_random(#random)
        )))
    }

    fn emit_settings_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
        id: Prop,
    ) -> Result<TokenStream, String> {
        let key = id.name();
        let Some(Type::Record(record)) = operand_type(binding) else {
            return Err(format!("missing {key} record"));
        };
        let schema = self
            .records
            .get(record.as_ref())
            .ok_or_else(|| format!("unknown {key} record"))?;
        let included_fields: Option<&[&str]> = match id {
            Prop::CAMERA_PROJECTION => {
                Some(xrack_runtime::scene3d::CAMERA_MATRIX_FIELDS.as_flattened())
            }
            Prop::INERTIA_MATRIX => Some(&["column-x", "column-y", "column-z"]),
            Prop::PHYSICS_MATERIAL => Some(&["static-friction", "dynamic-friction", "restitution"]),
            Prop::INSTANCE_DATA => Some(&xrack_syntax::builtins::SCENE_INSTANCE_DATA_FIELDS),
            _ => None,
        };
        let fields = schema.iter().filter(|field| {
                        if key == "emission-animation" {
                            return xrack_syntax::builtins::SCENE_PARTICLE_EMISSION_ANIMATION_FIELDS
                                .iter().any(|(name, _)| *name == field.name);
                        }
                        included_fields.is_none_or(|names| names.contains(&field.name.as_str()))
                    }).map(|field| {
                        let name = field.name.as_str();
                        let member = ident(name);
                        quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__record.#member)))
                    });
        let record = record.as_ref();
        Ok(quote!({
            let __record = #value;
            ::xrack_runtime::Value::Record(::xrack_runtime::RecordValue::new(
                #record, ::std::collections::BTreeMap::from([#(#fields),*])
            ))
        }))
    }

    fn emit_material_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
        id: Prop,
    ) -> Result<TokenStream, String> {
        let ty = operand_type(binding).ok_or("missing 3D material binding type")?;
        Ok(if id == Prop::MATERIAL {
            let style = project_scene_material_value(quote!(&(#value)), &ty, self.records)
                .ok_or("invalid 3D material binding type")?;
            quote!(::xrack_runtime::Value::SpatialMaterial((#style).map(::std::sync::Arc::new)))
        } else {
            let Type::Record(record) = ty else {
                return Err("missing Model3D material slots record".into());
            };
            let fields = self
                .records
                .get(record.as_ref())
                .ok_or("unknown Model3D material slots record")?;
            let slots = project_scene_material_slots(fields, self.records, quote!(__palette));
            quote!({
                let __palette = #value;
                let __slots: ::std::vec::Vec<::xrack_runtime::scene3d::SceneMaterialBinding> = #slots;
                ::xrack_runtime::Value::SpatialMaterialSlots(__slots.into())
            })
        })
    }

    fn emit_scene_model_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let ty = operand_type(binding).ok_or("missing 3D model type")?;
        Ok(if ty == Type::SceneModel3D {
            quote!(::xrack_runtime::Value::SceneObjects(#value))
        } else {
            let objects = project_scene_objects(
                &value,
                &ty,
                self.scene_record_fields(&ty),
                self.records,
                false,
                false,
                false,
            );
            quote!(::xrack_runtime::Value::SceneObjects(#objects))
        })
    }

    fn emit_preload_textures_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let ty = operand_type(binding).ok_or("missing texture preload record type")?;
        let inputs = project_texture_inputs(
            &value,
            self.scene_record_fields(&ty),
            false,
            quote!(::core::primitive::usize::MAX),
            true,
        );
        Ok(quote!(::xrack_runtime::Value::ScenePreloadTextures(
            ::xrack_runtime::scene_effect::PreloadTextures::new(#inputs)
        )))
    }

    fn emit_sky_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
        id: Prop,
    ) -> Result<TokenStream, String> {
        let key = id.name();
        let Some(Type::Record(record)) = operand_type(binding) else {
            return Err(format!("missing SceneView3D {key} record type"));
        };
        let schema = self
            .records
            .get(record.as_ref())
            .ok_or_else(|| format!("unknown SceneView3D {key} record type"))?;
        let mut fields: Vec<_> = if id == Prop::SCISSOR_RECT {
                        xrack_syntax::builtins::SCENE_SCISSOR_FIELDS
                    } else {
                        xrack_syntax::builtins::SCENE_SKY_FIELDS
                    }
                    .iter()
                        .filter(|(name, _)| schema.iter().any(|field| field.name == *name))
                        .map(|(name, _)| {
                            let member = ident(name);
                            quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__settings.#member)))
                        }).collect();
        if id != Prop::SCISSOR_RECT
            && let Some(uniforms) = schema.iter().find(|field| field.name == "shader-uniforms")
            && let Type::Record(uniform) = &uniforms.ty
        {
            let members = self
                .records
                .get(uniform.as_ref())
                .ok_or("unknown sky uniform record")?;
            let uniforms = members.iter().map(|field| {
                            let name = &field.name;
                            let member = ident(name);
                            quote!((::std::string::String::from(#name), ::xrack_runtime::Value::from(__settings.shader_uniforms.#member)))
                        });
            let uniform = uniform.as_ref();
            fields.push(quote!((
                ::std::string::String::from("shader-uniforms"),
                ::xrack_runtime::Value::Record(::xrack_runtime::RecordValue::new(
                    #uniform, ::std::collections::BTreeMap::from([#(#uniforms),*])
                ))
            )));
        }
        let record = record.as_ref();
        let prepare = if id == Prop::SCISSOR_RECT {
            quote!(::xrack_runtime::Value::Record(__record))
        } else {
            let textures = schema
                .iter()
                .find(|field| field.name == "shader-textures")
                .and_then(|field| match &field.ty {
                    Type::RecordList(texture) => self.records.get(texture.as_ref()),
                    _ => None,
                })
                .map_or_else(
                    || quote!(::std::vec::Vec::new()),
                    |fields| {
                        project_buffer_inputs(
                            &quote!(__settings.shader_textures.clone()),
                            fields,
                            false,
                        )
                    },
                );
            quote!(::xrack_runtime::scene3d::prepare_sky_record(
                __record, __xr_sky_shader, |_| #textures
            ))
        };
        Ok(quote!({
            let __settings = #value;
            let __record = ::xrack_runtime::RecordValue::new(
                #record, ::std::collections::BTreeMap::from([#(#fields),*]),
            );
            #prepare
        }))
    }

    fn emit_section_planes_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let ty = operand_type(binding).ok_or("missing section plane list type")?;
        let color = if self
            .scene_record_fields(&ty)
            .iter()
            .any(|field| field.name == "cap-color")
        {
            quote!(::core::option::Option::Some(plane.cap_color))
        } else {
            quote!(::core::option::Option::None)
        };
        Ok(quote!({
            ::xrack_runtime::Value::SceneSectionPlanes(
                ::std::sync::Arc::new(::xrack_runtime::scene3d::SectionPlanes::from_model(
                    &(#value),
                    |plane| ::core::option::Option::Some((plane.point, plane.normal, #color)),
                )),
            )
        }))
    }

    fn emit_uniforms_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let Some(Type::Record(record)) = operand_type(binding) else {
            return Err("missing shader uniform record type".into());
        };
        let fields = self
            .records
            .get(record.as_ref())
            .ok_or("unknown shader uniform record")?;
        if !fields.iter().any(|f| matches!(f.ty, Type::RecordList(_))) {
            let uniforms = project_shader_uniform_record(&record, fields, &value);
            return Ok(quote!(::xrack_runtime::Value::Record(#uniforms)));
        }
        // Material tables use flat typed rows. Project row values with the
        // same scalar conversions used for a standalone uniform record.
        let mut members = Vec::new();
        for field in fields {
            let name = &field.name;
            let key = ident(name);
            let projected = if let Type::RecordList(row) = &field.ty {
                let schema = self
                    .records
                    .get(row.as_ref())
                    .ok_or("Unknown shader table record")?;
                let row_name = row.as_ref();
                let fields = project_shader_uniform_record(row_name, schema, &quote!(__source_row));
                quote!(::xrack_runtime::Value::RecordList(::xrack_runtime::RecordList::new(
                    #row_name, __source.#key.inspect_rows(0,::core::primitive::usize::MAX,|row|{
                       let __source_row=row.clone();
                       #fields
                   }).1
                )))
            } else {
                quote!(::xrack_runtime::Value::from(__source.#key))
            };
            members.push(quote!((::std::string::String::from(#name),#projected)));
        }
        let record_name = record.as_ref();
        Ok(quote!({
            let __source=#value;
            ::xrack_runtime::Value::Record(::xrack_runtime::RecordValue::new(
                #record_name,::std::collections::BTreeMap::from([#(#members),*])
            ))
        }))
    }

    fn emit_render_models_value(
        &self,
        binding: OperationRef<'a>,
        value: TokenStream,
    ) -> Result<TokenStream, String> {
        let Some(Type::Record(record)) = operand_type(binding) else {
            return Err("missing viewport model selection record type".to_owned());
        };
        let fields = self
            .records
            .get(record.as_ref())
            .ok_or("missing viewport model selection record")?;
        let selection = project_model_selection(fields, &value, quote!(1.0));
        Ok(quote!(::xrack_runtime::Value::SceneRenderModels(#selection)))
    }
}
