//! Resolve physical material layers into the effective mesh material.

use super::*;

impl SceneMaterial {
    #[doc(hidden)]
    pub fn from_snapshot(source: MeshMaterial3D) -> Option<Self> {
        source.valid.then(|| Self {
            source_material: Some(source),
            ..Self::default()
        })
    }

    pub fn alpha(name: &str, cutoff: Option<f64>) -> Option<MeshAlphaMode> {
        match name {
            "default" => Some(MeshAlphaMode::Default),
            "opaque" => Some(MeshAlphaMode::Opaque),
            "mask" => Some(MeshAlphaMode::Mask(factor(cutoff, 0.5, 0.0, 1.0))),
            "blend" => Some(MeshAlphaMode::Blend),
            _ => None,
        }
    }

    pub(crate) fn normalized(mut self) -> Self {
        let clamp = |value: Option<f64>, min: f64, max: f64| {
            value
                .filter(|value| value.is_finite())
                .map(|value| f64::from(value.clamp(min, max) as f32))
        };
        self.metalness = clamp(self.metalness, 0.0, 1.0);
        self.anisotropy_strength = clamp(self.anisotropy_strength, 0.0, 1.0);
        self.anisotropy_rotation = self
            .anisotropy_rotation
            .filter(|rotation| rotation.is_finite())
            .map(|rotation| rotation.rem_euclid(360.0));
        self.roughness = clamp(self.roughness, 0.0, 1.0);
        self.glossiness = clamp(self.glossiness, 0.0, 1.0);
        self.clearcoat = clamp(self.clearcoat, 0.0, 1.0);
        self.clearcoat_roughness = clamp(self.clearcoat_roughness, 0.0, 1.0);
        self.transmission = clamp(self.transmission, 0.0, 1.0);
        self.normal_strength = clamp(self.normal_strength, -8.0, 8.0);
        self.clearcoat_normal_strength = clamp(self.clearcoat_normal_strength, -8.0, 8.0);
        self.alpha_cutoff = clamp(self.alpha_cutoff, 0.0, 1.0);
        self.opacity = clamp(self.opacity, 0.0, 1.0);
        self.shader_displacement = clamp(self.shader_displacement, 0.0, 10_000.0);
        self.emissive_strength = clamp(self.emissive_strength, 0.0, 64.0);
        self.index_of_refraction = clamp(self.index_of_refraction, 1.0, 3.0);
        self.occlusion_amount = clamp(self.occlusion_amount, 0.0, 1.0);
        self.specular_amount = clamp(self.specular_amount, 0.0, 1.0);
        self.specular_tint = clamp(self.specular_tint, 0.0, 1.0);
        let [min_power, max_power] = MeshFresnel::POWER_RANGE;
        let [min_scale, max_scale] = MeshFresnel::SCALE_RANGE;
        let [min_bias, max_bias] = MeshFresnel::BIAS_RANGE;
        self.fresnel_power = clamp(self.fresnel_power, min_power, max_power);
        self.fresnel_scale = clamp(self.fresnel_scale, min_scale, max_scale);
        self.fresnel_bias = clamp(self.fresnel_bias, min_bias, max_bias);
        self.clearcoat_fresnel_power = clamp(self.clearcoat_fresnel_power, min_power, max_power);
        self.clearcoat_fresnel_scale = clamp(self.clearcoat_fresnel_scale, min_scale, max_scale);
        self.clearcoat_fresnel_bias = clamp(self.clearcoat_fresnel_bias, min_bias, max_bias);
        let upper = f64::from(f32::MAX);
        self.emissive_factor = self.emissive_factor.map(|factor| {
            let [x, y, z] = [factor.x, factor.y, factor.z]
                .map(|component| clamp(Some(component), 0.0, upper).unwrap_or(0.0));
            Vector3D::new(x, y, z)
        });
        self.thickness = clamp(self.thickness, 0.0, upper);
        self.attenuation_distance = clamp(self.attenuation_distance, 0.0, upper);
        self.dispersion = clamp(self.dispersion, 0.0, upper);
        self.sheen_roughness = clamp(self.sheen_roughness, 0.0, 1.0);
        self.subsurface = clamp(self.subsurface, 0.0, 1.0);
        self.subsurface_radius = clamp(self.subsurface_radius, 0.25, 8.0);
        self.hair_strength = clamp(self.hair_strength, 0.0, 1.0);
        self.hair_tangent = self.hair_tangent.map(|v| {
            let length = v.x.hypot(v.y).hypot(v.z);
            if length > 1e-12 && length.is_finite() {
                Vector3D::new(v.x / length, v.y / length, v.z / length)
            } else {
                Vector3D::default()
            }
        });
        self.diffuse_transmission = clamp(self.diffuse_transmission, 0.0, 1.0);
        self.iridescence_factor = clamp(self.iridescence_factor, 0.0, 1.0);
        self.iridescence_index_of_refraction =
            clamp(self.iridescence_index_of_refraction, 1.0, upper);
        self.iridescence_thickness_minimum = clamp(self.iridescence_thickness_minimum, 0.0, upper);
        self.iridescence_thickness_maximum = clamp(self.iridescence_thickness_maximum, 0.0, upper);
        self
    }

    // Resolve fields before applying them to imported factors. In particular,
    // an emissive-strength override must multiply the final authored color once.
    pub(crate) fn overlay(&mut self, later: &Self) {
        if let Some(source) = &later.source_material
            && source.valid
        {
            self.source_material = Some(source.clone());
        }
        if let Some(item) = &later.base_item {
            self.base_item = Some(item.clone());
        }
        if let Some(item) = &later.specular_reflection_item {
            self.specular_reflection_item = Some(item.clone());
        }
        self.channels.overlay(later.channels);
        self.vertex_masks.overlay(later.vertex_masks);
        if let Some(probe) = &later.light_probe {
            self.light_probe = Some(probe.clone());
        }
        if let Some(shader) = &later.material_shader {
            self.material_shader = Some(shader.clone());
        }
        if let Some(textures) = &later.shader_textures {
            self.shader_textures = Some(textures.clone());
        }
        if later.emissive_factor.is_some() || later.emissive_color.is_some() {
            self.emissive_factor = later.emissive_factor;
            self.emissive_color = later.emissive_color;
        }
        macro_rules! overlay_factors {
            ($($field:ident),+ $(,)?) => {
                $(self.$field = later.$field.or(self.$field);)+
            };
        }
        overlay_factors!(
            vertex_colors,
            base_color,
            opacity,
            invert_opacity_map_value,
            height_amount,
            sheen_color,
            sheen_roughness,
            subsurface,
            subsurface_radius,
            hair_strength,
            hair_tangent,
            diffuse_transmission,
            diffuse_transmission_color,
            iridescence_factor,
            iridescence_index_of_refraction,
            iridescence_thickness_minimum,
            iridescence_thickness_maximum,
            min_height_map_samples,
            max_height_map_samples,
            workflow,
            glossiness,
            metalness,
            anisotropy_strength,
            anisotropy_rotation,
            roughness,
            emissive_strength,
            alpha_mode,
            blend_mode,
            depth_draw_mode,
            alpha_cutoff,
            cull_mode,
            unlit,
            clearcoat,
            clearcoat_roughness,
            transmission,
            index_of_refraction,
            clearcoat_fresnel_scale_bias_enabled,
            clearcoat_fresnel_bias,
            clearcoat_fresnel_scale,
            clearcoat_fresnel_power,
            fresnel_scale_bias_enabled,
            fresnel_bias,
            fresnel_scale,
            fresnel_power,
            dispersion,
            attenuation_distance,
            attenuation_color,
            thickness,
            specular_color,
            specular_amount,
            specular_tint,
            occlusion_amount,
            normal_strength,
            clearcoat_normal_strength,
            shader_parameters,
            shader_displacement,
        );
        if let Some(maps) = &later.maps {
            let Some(existing) = &mut self.maps else {
                self.maps = Some(maps.clone());
                return;
            };
            let existing = Arc::make_mut(existing);
            macro_rules! overlay_maps {
                ($($field:ident),+ $(,)?) => {
                    $(if maps.$field.is_some() { existing.$field = maps.$field.clone(); })+
                };
            }
            overlay_maps!(
                base_color_map,
                opacity_map,
                height_map,
                sheen_color_map,
                sheen_roughness_map,
                diffuse_transmission_map,
                diffuse_transmission_color_map,
                iridescence_map,
                iridescence_thickness_map,
                metallic_roughness_map,
                metalness_map,
                roughness_map,
                glossiness_map,
                emissive_map,
                occlusion_map,
                normal_map,
                clearcoat_map,
                clearcoat_roughness_map,
                clearcoat_normal_map,
                transmission_map,
                thickness_map,
                anisotropy_map,
                specular_color_map,
                specular_reflection_map,
                specular_map,
            );
        }
    }

    pub(crate) fn overrides_normal_texture(&self) -> bool {
        self.source_material
            .as_ref()
            .and_then(MeshMaterial3D::material)
            .and_then(|material| material.pbr.as_ref())
            .and_then(MeshPbr::tangent_normal_map)
            .is_some()
            || self.maps.as_deref().is_some_and(|maps| {
                maps.normal_map.is_some() || maps.clearcoat_normal_map.is_some()
            })
    }

    pub(crate) fn prepare(&self, source: &MeshMaterial) -> MeshMaterial {
        let mut result = self
            .source_material
            .as_ref()
            .and_then(MeshMaterial3D::material)
            .unwrap_or(source)
            .clone();
        if let Some(source) = &self.material_shader {
            let parameters = result
                .shader
                .as_ref()
                .map_or([0.0; 3], |shader| shader.parameters);
            let displacement = result
                .shader
                .as_ref()
                .map_or(0.0, |shader| shader.displacement);
            let textures = result
                .shader
                .as_ref()
                .map_or_else(Arc::default, |shader| shader.textures.clone());
            result.shader = source.as_ref().map(|source| MeshShader {
                source: source.clone(),
                parameters,
                displacement,
                textures,
            });
        }
        if let (Some(textures), Some(shader)) = (&self.shader_textures, &mut result.shader) {
            shader.textures = textures.clone();
        }
        if let Some(parameters) = self.shader_parameters
            && let Some(shader) = &mut result.shader
        {
            shader.parameters = [parameters.x, parameters.y, parameters.z].map(|value| {
                let value = value as f32;
                if value.is_finite() { value } else { 0.0 }
            });
        }
        if let (Some(displacement), Some(shader)) = (self.shader_displacement, &mut result.shader) {
            shader.displacement = displacement as f32;
        }
        result.point_size = factor(self.point_size, result.point_size, 1.0, f64::from(f32::MAX));
        result.line_width = factor(self.line_width, result.line_width, 1.0, f64::from(f32::MAX));
        result.channels.overlay(self.channels);
        result.vertex_colors = self.vertex_colors.unwrap_or(result.vertex_colors);
        result.vertex_masks.overlay(self.vertex_masks);
        let empty = SceneMaterialMaps::default();
        let maps = self.maps.as_deref().unwrap_or(&empty);
        replace_map(&mut result.base_texture, &maps.base_color_map);
        replace_map(&mut result.opacity_texture, &maps.opacity_map);
        result.invert_opacity_map_value = self
            .invert_opacity_map_value
            .unwrap_or(result.invert_opacity_map_value);
        if let Some(item) = &self.base_item {
            result.base_item = item.clone();
        }
        if let Some(color) = self.base_color {
            let [r, g, b] = linear_color(color);
            result.base_color = [r, g, b, f32::from(color.0 as u8) / 255.0];
        }
        result.cull_mode = self.cull_mode.unwrap_or(result.cull_mode);
        result.alpha_mode = self.alpha_mode.unwrap_or(result.alpha_mode);
        result.opacity = factor(self.opacity, result.opacity, 0.0, 1.0);
        result.blend_mode = self.blend_mode.unwrap_or(result.blend_mode);
        result.depth_draw_mode = self.depth_draw_mode.unwrap_or(result.depth_draw_mode);
        if let MeshAlphaMode::Mask(cutoff) = &mut result.alpha_mode {
            *cutoff = factor(self.alpha_cutoff, *cutoff, 0.0, 1.0);
        }
        if self.unlit == Some(true) {
            result.pbr = None;
        } else if (self.unlit == Some(false) || self.workflow.is_some()) && result.pbr.is_none() {
            result.pbr = Some(MeshPbr::principled());
        }
        if let Some(pbr) = &mut result.pbr {
            if let Some(probe) = &self.light_probe {
                pbr.light_probe.clone_from(probe);
            }
            if maps.height_map.is_some()
                || self.height_amount.is_some()
                || self.min_height_map_samples.is_some()
                || self.max_height_map_samples.is_some()
            {
                let previous = pbr.height_map.take();
                let amount = factor(
                    self.height_amount,
                    previous.as_deref().map_or(0.0, |map| map.amount),
                    0.0,
                    1.0,
                );
                let [min, max] = previous
                    .as_deref()
                    .map_or(MeshHeightMap::DEFAULT_SAMPLES, |map| map.samples);
                let steps = |value: Option<i64>, fallback| {
                    value.map_or(fallback, |n| {
                        n.clamp(1, i64::from(MeshHeightMap::MAX_SAMPLES)) as u8
                    })
                };
                let min = steps(self.min_height_map_samples, min);
                let max = steps(self.max_height_map_samples, max).max(min);
                let texture = maps
                    .height_map
                    .clone()
                    .unwrap_or_else(|| previous.map(|map| map.texture));
                pbr.height_map = texture.map(|texture| {
                    Box::new(MeshHeightMap {
                        texture,
                        amount,
                        samples: [min, max],
                    })
                });
            }
            if maps.specular_reflection_map.is_some() || self.specular_reflection_item.is_some() {
                let previous = pbr.specular_reflection.as_deref();
                let image = maps
                    .specular_reflection_map
                    .clone()
                    .unwrap_or_else(|| previous.and_then(|reflection| reflection.image.clone()));
                let item = self
                    .specular_reflection_item
                    .clone()
                    .unwrap_or_else(|| previous.and_then(|reflection| reflection.item.clone()));
                pbr.specular_reflection = (image.is_some() || item.is_some())
                    .then(|| Box::new(MeshSpecularReflection { image, item }));
            }
            pbr.fresnel = pbr.fresnel.with_overrides(
                self.fresnel_power,
                self.fresnel_scale,
                self.fresnel_bias,
                self.fresnel_scale_bias_enabled,
            );
            let previous = pbr.workflow;
            pbr.workflow = self.workflow.unwrap_or(previous);
            if pbr.workflow != previous {
                pbr.surface_texture = None;
                pbr.separate_surface_maps = None;
            }
            match pbr.workflow {
                MeshWorkflow::MetallicRoughness => {
                    pbr.metallic = factor(self.metalness, pbr.metallic, 0.0, 1.0);
                    pbr.roughness = factor(self.roughness, pbr.roughness, 0.0, 1.0);
                    replace_map(&mut pbr.surface_texture, &maps.metallic_roughness_map);
                    if maps.metalness_map.is_some() || maps.roughness_map.is_some() {
                        let previous = pbr.separate_surface_maps.as_deref();
                        let metalness = maps
                            .metalness_map
                            .clone()
                            .unwrap_or_else(|| previous.and_then(|maps| maps.metalness.clone()));
                        let roughness = maps
                            .roughness_map
                            .clone()
                            .unwrap_or_else(|| previous.and_then(|maps| maps.roughness.clone()));
                        pbr.separate_surface_maps = (metalness.is_some() || roughness.is_some())
                            .then(|| {
                                Box::new(MeshSurfaceMaps {
                                    metalness,
                                    roughness,
                                })
                            });
                    }
                }
                MeshWorkflow::SpecularGlossiness => {
                    pbr.metallic = 0.0;
                    if previous != pbr.workflow {
                        pbr.roughness = 0.0;
                    }
                    if let Some(glossiness) = self.glossiness.filter(|value| value.is_finite()) {
                        pbr.roughness = 1.0 - glossiness.clamp(0.0, 1.0) as f32;
                    }
                    replace_map(&mut pbr.surface_texture, &maps.glossiness_map);
                }
            }
            pbr.occlusion_strength =
                factor(self.occlusion_amount, pbr.occlusion_strength, 0.0, 1.0);
            let strength = factor(self.emissive_strength, 1.0, 0.0, 64.0);
            if let Some(emissive) = self.emissive_factor {
                let [x, y, z] = [emissive.x, emissive.y, emissive.z];
                pbr.emissive =
                    [x, y, z].map(|value| factor(Some(value), 0.0, 0.0, f64::from(f32::MAX)));
            } else if let Some(color) = self.emissive_color {
                pbr.emissive = linear_color(color);
            }
            replace_map(&mut pbr.emissive_texture, &maps.emissive_map);
            replace_map(&mut pbr.occlusion_texture, &maps.occlusion_map);
            replace_normal(&mut pbr.normal_map, &maps.normal_map, self.normal_strength);
            pbr.emissive = pbr
                .emissive
                .map(|channel| (channel * strength).min(f32::MAX));
            if self.clearcoat.is_some()
                || self.clearcoat_roughness.is_some()
                || maps.clearcoat_map.is_some()
                || maps.clearcoat_roughness_map.is_some()
                || maps.clearcoat_normal_map.is_some()
                || self.clearcoat_normal_strength.is_some()
                || self.clearcoat_fresnel_power.is_some()
                || self.clearcoat_fresnel_scale.is_some()
                || self.clearcoat_fresnel_bias.is_some()
                || self.clearcoat_fresnel_scale_bias_enabled.is_some()
            {
                let coat = pbr.clearcoat.get_or_insert(MeshClearcoat {
                    fresnel: MeshFresnel::default(),
                    amount: 0.0,
                    roughness: 0.0,
                    amount_texture: None,
                    roughness_texture: None,
                    normal_map: None,
                });
                coat.fresnel = coat.fresnel.with_overrides(
                    self.clearcoat_fresnel_power,
                    self.clearcoat_fresnel_scale,
                    self.clearcoat_fresnel_bias,
                    self.clearcoat_fresnel_scale_bias_enabled,
                );
                coat.amount = factor(self.clearcoat, coat.amount, 0.0, 1.0);
                coat.roughness = factor(self.clearcoat_roughness, coat.roughness, 0.0, 1.0);
                replace_map(&mut coat.amount_texture, &maps.clearcoat_map);
                replace_map(&mut coat.roughness_texture, &maps.clearcoat_roughness_map);
                replace_normal(
                    &mut coat.normal_map,
                    &maps.clearcoat_normal_map,
                    self.clearcoat_normal_strength,
                );
            }
            self.apply_anisotropy(pbr, maps);
            self.apply_dielectric(pbr, maps);
            self.apply_iridescence(pbr, maps);
            self.apply_sheen(pbr, maps);
            self.apply_scattering(pbr);
            self.apply_diffuse_transmission(pbr, maps);
            self.apply_transmission(pbr, maps);
        }
        result
    }

    fn apply_scattering(&self, pbr: &mut MeshPbr) {
        if self.subsurface.is_none()
            && self.subsurface_radius.is_none()
            && self.hair_strength.is_none()
            && self.hair_tangent.is_none()
        {
            return;
        }
        let optical = pbr.scattering.get_or_insert_with(Default::default);
        optical.subsurface = factor(self.subsurface, optical.subsurface, 0., 1.);
        optical.radius_mm = factor(self.subsurface_radius, optical.radius_mm, 0.25, 8.);
        optical.hair_strength = factor(self.hair_strength, optical.hair_strength, 0., 1.);
        if let Some(v) = self.hair_tangent {
            optical.hair_tangent = [v.x as f32, v.y as f32, v.z as f32];
        }
    }

    fn apply_anisotropy(&self, pbr: &mut MeshPbr, maps: &SceneMaterialMaps) {
        if self.anisotropy_strength.is_none()
            && self.anisotropy_rotation.is_none()
            && maps.anisotropy_map.is_none()
        {
            return;
        }
        let anisotropy = pbr.anisotropy.get_or_insert_with(Box::default);
        anisotropy.strength = factor(self.anisotropy_strength, anisotropy.strength, 0.0, 1.0);
        if let Some(angle) = self.anisotropy_rotation.filter(|angle| angle.is_finite()) {
            anisotropy.rotation = angle.rem_euclid(360.0).to_radians() as f32;
        }
        replace_map(&mut anisotropy.texture, &maps.anisotropy_map);
    }

    fn apply_dielectric(&self, pbr: &mut MeshPbr, maps: &SceneMaterialMaps) {
        if self.index_of_refraction.is_none()
            && self.specular_amount.is_none()
            && self.specular_color.is_none()
            && self
                .specular_tint
                .is_none_or(|tint| tint == 0.0 && pbr.dielectric.is_none())
            && maps.specular_map.is_none()
            && maps.specular_color_map.is_none()
        {
            return;
        }
        let dielectric = pbr.dielectric.get_or_insert_with(|| {
            Box::new(MeshDielectric {
                ior: MeshDielectric::DEFAULT_IOR,
                specular: 1.0,
                tint: 0.0,
                color: [1.0; 3],
                specular_texture: None,
                color_texture: None,
            })
        });
        dielectric.ior = factor(self.index_of_refraction, dielectric.ior, 1.0, 3.0);
        dielectric.specular = factor(self.specular_amount, dielectric.specular, 0.0, 1.0);
        dielectric.tint = factor(self.specular_tint, dielectric.tint, 0.0, 1.0);
        if let Some(color) = self.specular_color {
            dielectric.color = linear_color(color);
        }
        replace_map(&mut dielectric.specular_texture, &maps.specular_map);
        replace_map(&mut dielectric.color_texture, &maps.specular_color_map);
    }

    fn apply_diffuse_transmission(&self, pbr: &mut MeshPbr, maps: &SceneMaterialMaps) {
        if pbr.workflow != MeshWorkflow::MetallicRoughness {
            pbr.diffuse_transmission = None;
            return;
        }
        if self.diffuse_transmission.is_none()
            && self.diffuse_transmission_color.is_none()
            && maps.diffuse_transmission_map.is_none()
            && maps.diffuse_transmission_color_map.is_none()
        {
            return;
        }
        let term = pbr
            .diffuse_transmission
            .get_or_insert_with(Default::default);
        term.factor = factor(self.diffuse_transmission, term.factor, 0.0, 1.0);
        if let Some(color) = self.diffuse_transmission_color {
            term.color = linear_color(color);
        }
        replace_map(&mut term.factor_texture, &maps.diffuse_transmission_map);
        replace_map(
            &mut term.color_texture,
            &maps.diffuse_transmission_color_map,
        );
    }

    fn apply_sheen(&self, pbr: &mut MeshPbr, maps: &SceneMaterialMaps) {
        if pbr.workflow != MeshWorkflow::MetallicRoughness {
            pbr.sheen = None;
            return;
        }
        if self.sheen_color.is_none()
            && self.sheen_roughness.is_none()
            && maps.sheen_color_map.is_none()
            && maps.sheen_roughness_map.is_none()
        {
            return;
        }
        let sheen = pbr.sheen.get_or_insert_with(Default::default);
        if let Some(color) = self.sheen_color {
            sheen.color = crate::scene3d::lighting::linear_color(color);
        }
        sheen.roughness = factor(self.sheen_roughness, sheen.roughness, 0.0, 1.0);
        replace_map(&mut sheen.color_texture, &maps.sheen_color_map);
        replace_map(&mut sheen.roughness_texture, &maps.sheen_roughness_map);
    }

    fn apply_iridescence(&self, pbr: &mut MeshPbr, maps: &SceneMaterialMaps) {
        if pbr.workflow != MeshWorkflow::MetallicRoughness {
            pbr.iridescence = None;
            return;
        }
        if self.iridescence_factor.is_none()
            && self.iridescence_index_of_refraction.is_none()
            && self.iridescence_thickness_minimum.is_none()
            && self.iridescence_thickness_maximum.is_none()
            && maps.iridescence_map.is_none()
            && maps.iridescence_thickness_map.is_none()
        {
            return;
        }
        let film = pbr.iridescence.get_or_insert_with(Default::default);
        let max = f64::from(f32::MAX);
        film.factor = factor(self.iridescence_factor, film.factor, 0.0, 1.0);
        film.ior = factor(self.iridescence_index_of_refraction, film.ior, 1.0, max);
        film.thickness_nm[0] = factor(
            self.iridescence_thickness_minimum,
            film.thickness_nm[0],
            0.0,
            max,
        );
        film.thickness_nm[1] = factor(
            self.iridescence_thickness_maximum,
            film.thickness_nm[1],
            0.0,
            max,
        );
        replace_map(&mut film.factor_texture, &maps.iridescence_map);
        replace_map(&mut film.thickness_texture, &maps.iridescence_thickness_map);
    }

    fn apply_transmission(&self, pbr: &mut MeshPbr, maps: &SceneMaterialMaps) {
        let volume_authored = self.thickness.is_some()
            || self.dispersion.is_some()
            || self.attenuation_color.is_some()
            || self.attenuation_distance.is_some()
            || maps.thickness_map.is_some();
        if !volume_authored && self.transmission.is_none() && maps.transmission_map.is_none() {
            return;
        }
        let term = pbr.transmission.get_or_insert_with(|| {
            Box::new(MeshTransmission {
                factor: 0.0,
                texture: None,
                volume: None,
            })
        });
        term.factor = factor(self.transmission, term.factor, 0.0, 1.0);
        replace_map(&mut term.texture, &maps.transmission_map);
        if !volume_authored {
            return;
        }
        let volume = term.volume.get_or_insert_with(|| {
            Box::new(MeshVolume {
                thickness: 0.0,
                thickness_in_prepared_space: false,
                dispersion: 0.0,
                texture: None,
                attenuation_distance: None,
                attenuation_color: [1.0; 3],
            })
        });
        let upper = f64::from(f32::MAX);
        if self.thickness.is_some_and(f64::is_finite) {
            volume.thickness = factor(self.thickness, volume.thickness, 0.0, upper);
            volume.thickness_in_prepared_space = true;
        }
        volume.dispersion = factor(self.dispersion, volume.dispersion, 0.0, upper);
        if let Some(distance) = self
            .attenuation_distance
            .filter(|distance| distance.is_finite())
        {
            let distance = distance.clamp(0.0, upper) as f32;
            volume.attenuation_distance = (distance > 0.0).then_some(distance);
        }
        if let Some(color) = self.attenuation_color {
            volume.attenuation_color = linear_color(color);
        }
        replace_map(&mut volume.texture, &maps.thickness_map);
    }
}

fn replace_map(target: &mut Option<MeshTexture>, map: &Option<Option<MeshTexture>>) {
    if let Some(map) = map {
        *target = map.clone();
    }
}

fn replace_normal(
    target: &mut Option<MeshNormalMap>,
    map: &Option<Option<MeshTexture>>,
    strength: Option<f64>,
) {
    let scale = factor(
        strength,
        target.as_ref().map_or(1.0, |map| map.scale),
        -8.0,
        8.0,
    );
    if let Some(map) = map {
        *target = map.clone().map(|texture| MeshNormalMap { texture, scale });
    } else if let Some(target) = target {
        target.scale = scale;
    }
}

pub(super) fn factor(value: Option<f64>, default: f32, min: f64, max: f64) -> f32 {
    value
        .filter(|value| value.is_finite())
        .map_or(default, |value| value.clamp(min, max) as f32)
}

impl MeshPbr {
    /// Default metallic-roughness response for lit procedural surfaces.
    pub fn principled() -> Self {
        Self {
            workflow: MeshWorkflow::MetallicRoughness,
            scattering: None,
            anisotropy: None,
            fresnel: MeshFresnel::default(),
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            occlusion_strength: 1.0,
            surface_texture: None,
            height_map: None,
            iridescence: None,
            sheen: None,
            diffuse_transmission: None,
            specular_reflection: None,
            light_probe: None,
            separate_surface_maps: None,
            emissive_texture: None,
            occlusion_texture: None,
            normal_map: None,
            clearcoat: None,
            dielectric: None,
            transmission: None,
        }
    }
}
