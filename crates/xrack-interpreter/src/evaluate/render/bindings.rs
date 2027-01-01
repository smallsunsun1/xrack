//! Evaluate ordinary bindings once in source order. Canvas commands and
//! authored scene models are consumed by later phases of the same render.
use super::*;

#[derive(Default)]
pub(super) struct DeferredBindings {
    pub(super) canvas_commands: Option<xrack_runtime::RecordList>,
    pub(super) canvas_request_commands: Option<xrack_runtime::RecordList>,
    pub(super) canvas_request_sources: Option<xrack_runtime::RecordList>,
    pub(super) canvas_image_requests: Option<xrack_runtime::RecordList>,
    pub(super) follow_authored_model: bool,
}

impl Instance {
    pub(super) fn evaluate_bindings(
        &self,
        element: &Element,
        node: &mut Node,
        is_instance: bool,
    ) -> Result<DeferredBindings> {
        let mut pending = DeferredBindings::default();
        if element.instance_fill {
            node.mark_instance_fill();
        }
        node.apply_update_plan(element.update_plan);
        if element.render_plan.is_some() {
            node.set_render_plan(element.render_plan);
        }
        if let Some(literals) = &element.literal_properties {
            node.apply_literals(literals)
                .map_err(|err| evaluation(err.to_string()))?;
        }
        for binding in &element.bindings {
            if binding.prepared_literal {
                continue;
            }
            let id = binding.input.id();
            let name = id.name();
            if xrack_syntax::builtins::item_text_submission_rule(node.kind, name)
                || element.state_bindings.contains_key(name)
                || element.control(name).is_some()
            {
                continue;
            }
            if binding.plan == Plan::Wheel {
                if let Some(items) = self.tumbler_items(element)? {
                    node.set_tumbler_items(items);
                }
                continue;
            }
            xrack_runtime::update_profile::visual_binding(&element.id, name);
            let _work = xrack_runtime::update_profile::work("binding", &element.id, Some(name));
            let value = self.evaluate(&binding.expression, &[])?;
            match binding.plan {
                Plan::Canvas => {
                    let Value::RecordList(commands) = value else {
                        return Err(evaluation("expected Canvas command model"));
                    };
                    match id {
                        Prop::CANVAS_COMMANDS => pending.canvas_commands = Some(commands),
                        Prop::CANVAS_REQUEST_COMMANDS => {
                            pending.canvas_request_commands = Some(commands)
                        }
                        Prop::CANVAS_REQUEST_SOURCES => {
                            pending.canvas_request_sources = Some(commands)
                        }
                        _ => pending.canvas_image_requests = Some(commands),
                    }
                }
                _ if is_instance => {
                    binding
                        .input
                        .write(node, value)
                        .map_err(|err| evaluation(err.to_string()))?;
                }
                Plan::Combo => {
                    let Value::StringModel(model) = value else {
                        return Err(evaluation("expected a string ComboBox model"));
                    };
                    node.set_string_combo_model(model);
                }
                Plan::TileStream => {
                    let model = match value {
                        Value::IntModel(model) => model,
                        Value::IntList(cells) => cells.into(),
                        _ => return Err(evaluation("expected integer tile cells")),
                    };
                    node.write_input(id, xrack_runtime::PropertyValue::tile_stream(model));
                }
                Plan::ModelList => Self::bind_model_list(id, value, node)?,
                Plan::RandomInstances => Self::bind_random_instances(id, value, node)?,
                Plan::Geometry => self.bind_geometry(id, value, node)?,
                Plan::Material => self.bind_material(id, value, node)?,
                Plan::SceneModel => {
                    let model = match value {
                        Value::RecordList(model) => {
                            pending.follow_authored_model = true;
                            self.program().prepare_scene(&model, true)
                        }
                        Value::SceneObjects(scene) => scene,
                        _ => {
                            return Err(evaluation(
                                "expected scene object records or a prepared scene model",
                            ));
                        }
                    };
                    node.write_input(id, xrack_runtime::PropertyValue::SceneObjects(model));
                }
                Plan::Lights => Self::bind_lights(id, value, node)?,
                Plan::Emitters => self.bind_emitters(id, value, node)?,
                Plan::ParticleModels => self.bind_particle_models(id, value, node)?,
                Plan::Affectors => self.bind_affectors(id, value, node)?,
                Plan::EmissionTrack => {
                    let Value::RecordList(records) = value else {
                        return Err(evaluation("expected particle birth keys"));
                    };
                    node.write_input(
                        id,
                        xrack_runtime::PropertyValue::from(
                            self.program()
                                .scene_projections
                                .record_emission_track(&records),
                        ),
                    );
                }
                Plan::PathPoints => Self::bind_path_points(id, value, node)?,
                Plan::SectionPlanes => Self::bind_section_planes(id, value, node)?,
                Plan::FogVolumes => Self::bind_fog_volumes(id, value, node)?,
                Plan::PreloadMeshes => self.bind_preload_meshes(id, value, node)?,
                Plan::PreloadTextures => self.bind_preload_textures(id, value, node)?,
                Plan::RenderModels => Self::bind_render_models(id, value, node)?,
                Plan::Captures => self.bind_captures(id, value, node)?,
                Plan::Effects => self.bind_effects(id, value, node)?,
                Plan::Reflections => self.bind_reflections(id, value, node)?,
                Plan::Sky => self.bind_sky(id, value, node)?,
                Plan::Environment => self.bind_environment(id, value, node)?,
                Plan::SkyboxTexture => self.bind_skybox_texture(id, value, node)?,
                Plan::Direct
                | Plan::Uniforms
                | Plan::Scissor
                | Plan::Settings
                | Plan::GameActions
                | Plan::PreloadModel => {
                    binding
                        .input
                        .write(node, value)
                        .map_err(|err| evaluation(err.to_string()))?;
                }
                Plan::Wheel => unreachable!("wheel models are resolved before value evaluation"),
            }
            if let Some(path) = &binding.vector_path {
                node.set_loaded_vector_path(path.clone());
            }
        }
        Ok(pending)
    }

    fn bind_model_list(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(records) = value else {
            return Err(evaluation("expected Model3D record list"));
        };
        let prepared = xrack_runtime::scene3d::prepare_spatial_model_list(id, &records)
            .ok_or_else(|| evaluation("unknown Model3D record-list property"))?;
        node.write_input(id, prepared);

        Ok(())
    }
    fn bind_random_instances(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::Record(settings) = value else {
            return Err(evaluation("expected Model3D random instance settings"));
        };
        let table = xrack_runtime::InstanceTable3D::from_random(
            xrack_runtime::scene3d::SceneRandomInstances::from_record(&settings),
        );
        node.write_input(id, table);

        Ok(())
    }
    fn bind_geometry(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::Record(record) = value else {
            return Err(evaluation("expected Model3D geometry record"));
        };
        let fonts = self.program().fonts.as_ref().map_or(
            xrack_runtime::scene3d::SceneTextFonts::System,
            xrack_runtime::scene3d::SceneTextFonts::Loaded,
        );
        let geometry = xrack_runtime::scene3d::record_scene_geometry(
            &record,
            &xrack_runtime::scene3d::SceneMeshInputs::default(),
            true,
            fonts,
        )
        .and_then(xrack_runtime::scene3d::SceneGeometryInput::into_spatial);
        node.write_input(id, xrack_runtime::PropertyValue::from(geometry));

        Ok(())
    }

    fn bind_material(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let style = if id == Prop::MATERIAL {
            xrack_runtime::PropertyValue::SpatialMaterial(
                self.program().material_style(&value).map(Arc::new),
            )
        } else {
            let Value::Record(record) = value else {
                return Err(evaluation("expected a material slots record"));
            };
            let assets = &self.program().scene_assets;
            xrack_runtime::PropertyValue::SpatialMaterialSlots(
                xrack_runtime::scene3d::SceneMaterialBinding::palette_from_record(
                    &record,
                    &|key| assets.textures.get(key).cloned(),
                    &|key| assets.material_shaders.get(key).cloned(),
                    &|key| assets.environments.get(key).cloned(),
                )
                .into(),
            )
        };
        node.write_input(id, style);

        Ok(())
    }

    fn bind_lights(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a scene light record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneLights(xrack_runtime::scene3d::record_lights(
                &model,
            )),
        );

        Ok(())
    }
    fn bind_emitters(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a particle emitter record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneParticleEmitters(
                xrack_runtime::scene3d::record_particles(
                    &model,
                    &self.program().scene_projections,
                    |key| self.program().scene_assets.meshes.get(key).cloned(),
                    |key, scale| {
                        let program = self.program();
                        program
                            .scene_projections
                            .particle_surface(key, scale, |key| {
                                program.scene_assets.meshes.get(key).cloned()
                            })
                    },
                    |key, scale, shuffle| {
                        let program = self.program();
                        program
                            .scene_projections
                            .particle_points(key, scale, shuffle, |key| {
                                program.scene_assets.point_clouds.get(key).cloned()
                            })
                    },
                    |key| {
                        let program = self.program();
                        program.scene_projections.particle_model(key, |key| {
                            program.scene_assets.meshes.get(key).cloned()
                        })
                    },
                ),
            ),
        );

        Ok(())
    }

    fn bind_particle_models(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a particle instance model record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneParticleInstanceModels(
                self.program()
                    .scene_projections
                    .record_particle_instance_models(&model),
            ),
        );

        Ok(())
    }

    fn bind_affectors(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a particle affector record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneParticleAffectors(
                xrack_runtime::scene3d::record_particle_affectors(
                    &model,
                    |key, scale| {
                        let program = self.program();
                        program
                            .scene_projections
                            .particle_surface(key, scale, |key| {
                                program.scene_assets.meshes.get(key).cloned()
                            })
                    },
                    |key, scale, shuffle| {
                        let program = self.program();
                        program
                            .scene_projections
                            .particle_points(key, scale, shuffle, |key| {
                                program.scene_assets.point_clouds.get(key).cloned()
                            })
                    },
                ),
            ),
        );

        Ok(())
    }

    fn bind_path_points(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a path waypoint record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::from(
                xrack_runtime::scene3d::ScenePathPoints::from_records(&model),
            ),
        );

        Ok(())
    }
    fn bind_section_planes(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a section plane record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneSectionPlanes(Arc::new(
                xrack_runtime::scene3d::SectionPlanes::from_records(&model),
            )),
        );

        Ok(())
    }
    fn bind_fog_volumes(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a fog volume record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneFogVolumes(
                xrack_runtime::scene3d::record_fog_volumes(&model),
            ),
        );

        Ok(())
    }
    fn bind_preload_meshes(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::StringModel(sources) = value else {
            return Err(evaluation("expected a mesh source list"));
        };
        let program = self.program();
        let meshes = program.scene_projections.preload_meshes(&sources, |key| {
            program.scene_assets.meshes.get(key).cloned()
        });
        node.write_input(id, xrack_runtime::PropertyValue::from(meshes));

        Ok(())
    }

    fn bind_preload_textures(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a texture preload record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::ScenePreloadTextures(
                xrack_runtime::scene_effect::record_preload_textures(&model, &|key| {
                    self.program().scene_assets.textures.get(key).cloned()
                }),
            ),
        );

        Ok(())
    }

    fn bind_render_models(id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::Record(record) = value else {
            return Err(evaluation("expected a viewport model selection record"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::from(
                xrack_runtime::scene_effect::CaptureModels::from_view_record(&record),
            ),
        );

        Ok(())
    }
    fn bind_captures(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a scene capture record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneCaptures(
                xrack_runtime::scene_effect::record_captures(
                    &model,
                    |key| self.program().scene_assets.textures.get(key).cloned(),
                    |key| {
                        self.program()
                            .scene_assets
                            .material_shaders
                            .get(key)
                            .cloned()
                    },
                    |key| self.program().scene_assets.environments.get(key).cloned(),
                ),
            ),
        );

        Ok(())
    }

    fn bind_effects(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a 3D effect pass record list"));
        };
        node.write_input(
            id,
            xrack_runtime::PropertyValue::SceneEffects(xrack_runtime::scene_effect::record_passes(
                &model,
                |key| self.program().scene_assets.textures.get(key).cloned(),
            )),
        );

        Ok(())
    }

    fn bind_reflections(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::RecordList(model) = value else {
            return Err(evaluation("expected a reflection probe record list"));
        };
        let assets = &self.program().scene_assets;
        let probes = xrack_runtime::scene3d::record_reflections(
            &model,
            |key| assets.environments.get(key).cloned(),
            |key| assets.textures.get(key).cloned(),
        );
        node.write_input(id, xrack_runtime::PropertyValue::SceneReflections(probes));

        Ok(())
    }

    fn bind_sky(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::Record(record) = value else {
            return Err(evaluation("expected a sky record"));
        };
        let assets = &self.program().scene_assets;
        let sky = xrack_runtime::scene3d::prepare_sky_record(
            record,
            |key| assets.sky_shaders.get(key).cloned(),
            |record| match record.field("shader-textures") {
                Some(Value::RecordList(inputs)) => {
                    xrack_runtime::scene_effect::record_buffer_inputs(
                        inputs,
                        xrack_runtime::material_shader::MAX_TEXTURES,
                        &|key| assets.textures.get(key).cloned(),
                    )
                }
                _ => Vec::new(),
            },
        );
        node.write_input(id, sky);

        Ok(())
    }

    fn bind_environment(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::String(key) = value else {
            return Err(evaluation("expected an environment key"));
        };
        let probe = self.program().scene_assets.environments.get(&key).cloned();
        node.write_input(id, xrack_runtime::PropertyValue::SceneEnvironment(probe));

        Ok(())
    }

    fn bind_skybox_texture(&self, id: Prop, value: Value, node: &mut Node) -> Result<()> {
        let Value::String(key) = value else {
            return Err(evaluation("expected a skybox texture key"));
        };
        let cube = self
            .program()
            .scene_assets
            .textures
            .get(&key)
            .cloned()
            .and_then(xrack_runtime::scene3d::TextureAsset3D::into_cubemap);
        node.write_input(id, xrack_runtime::PropertyValue::SceneCubemap(cube));

        Ok(())
    }
}
