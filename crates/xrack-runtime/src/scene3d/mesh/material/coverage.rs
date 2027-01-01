//! Resolve alpha, transmission, depth, and shadow coverage for a mesh surface.

use super::*;

impl MeshMaterial {
    /// Update all texture roles when an importer swaps its prepared UV streams.
    #[doc(hidden)]
    pub fn swap_texture_uv_slots(&mut self) {
        let swap = |texture: &mut MeshTexture| texture.uv_slot ^= 1;
        let apply = |maps: &mut [&mut Option<MeshTexture>]| {
            maps.iter_mut()
                .filter_map(|map| map.as_mut())
                .for_each(swap);
        };
        apply(&mut [&mut self.base_texture, &mut self.opacity_texture]);
        let Some(pbr) = &mut self.pbr else {
            return;
        };
        apply(&mut [
            &mut pbr.surface_texture,
            &mut pbr.emissive_texture,
            &mut pbr.occlusion_texture,
        ]);
        if let Some(normal) = &mut pbr.normal_map {
            swap(&mut normal.texture);
        }
        if let Some(height) = &mut pbr.height_map {
            swap(&mut height.texture);
        }
        if let Some(maps) = &mut pbr.separate_surface_maps {
            apply(&mut [&mut maps.metalness, &mut maps.roughness]);
        }
        if let Some(coat) = &mut pbr.clearcoat {
            apply(&mut [&mut coat.amount_texture, &mut coat.roughness_texture]);
            if let Some(normal) = &mut coat.normal_map {
                swap(&mut normal.texture);
            }
        }
        if let Some(anisotropy) = &mut pbr.anisotropy {
            apply(&mut [&mut anisotropy.texture]);
        }
        if let Some(sheen) = &mut pbr.sheen {
            apply(&mut [&mut sheen.color_texture, &mut sheen.roughness_texture]);
        }
        if let Some(film) = &mut pbr.iridescence {
            apply(&mut [&mut film.factor_texture, &mut film.thickness_texture]);
        }
        if let Some(reflection) = &mut pbr.specular_reflection {
            apply(&mut [&mut reflection.image]);
        }
        if let Some(dielectric) = &mut pbr.dielectric {
            apply(&mut [
                &mut dielectric.specular_texture,
                &mut dielectric.color_texture,
            ]);
        }
        if let Some(diffuse) = &mut pbr.diffuse_transmission {
            apply(&mut [&mut diffuse.factor_texture, &mut diffuse.color_texture]);
        }
        if let Some(transmission) = &mut pbr.transmission {
            apply(&mut [&mut transmission.texture]);
            if let Some(volume) = &mut transmission.volume {
                apply(&mut [&mut volume.texture]);
            }
        }
    }

    /// Mesh-space optical basis required by a glTF thickness value.
    #[doc(hidden)]
    pub fn volume_inverse(&self, node_inverse: Option<[[f32; 3]; 3]>) -> Option<[[f32; 3]; 3]> {
        node_inverse.filter(|_| self.uses_local_volume_basis())
    }

    pub(in crate::scene3d) fn uses_local_volume_basis(&self) -> bool {
        self.pbr
            .as_ref()
            .and_then(MeshPbr::volume)
            .is_some_and(|volume| !volume.thickness_in_prepared_space)
    }

    pub fn is_blended(&self) -> bool {
        self.opacity < 1.0
            || self.opacity_texture.is_some()
            || matches!(
                self.alpha_mode,
                MeshAlphaMode::Blend | MeshAlphaMode::InstanceBlend { .. }
            )
            || self.blend_mode != MeshBlendMode::SourceOver
    }

    /// The coverage mode for this prepared material. Instance fades prepare their
    /// own material variant before classification.
    #[doc(hidden)]
    pub fn effective_alpha_mode(&self) -> MeshAlphaMode {
        match self.alpha_mode {
            MeshAlphaMode::Default if self.is_blended() => MeshAlphaMode::Blend,
            MeshAlphaMode::Default => MeshAlphaMode::Opaque,
            MeshAlphaMode::InstanceBlend {
                source_alpha: true, ..
            } => MeshAlphaMode::Blend,
            mode => mode,
        }
    }

    #[doc(hidden)]
    pub fn is_visible(&self) -> bool {
        self.opacity > 0.0
    }

    #[doc(hidden)]
    pub fn transmission_blur(&self) -> Option<f32> {
        if !self.is_visible() {
            return None;
        }
        let pbr = self.pbr.as_ref()?;
        pbr.transmission.as_ref().filter(|term| term.factor > 0.0)?;
        if pbr.metallic >= 1.0
            && pbr.metalness_texture().is_none()
            && !self.vertex_masks.masks_metalness()
        {
            return None;
        }
        let roughness =
            if pbr.workflow == MeshWorkflow::SpecularGlossiness && pbr.surface_texture.is_some() {
                1.0
            } else {
                pbr.roughness
            };
        Some(roughness * pbr.refraction_channels().blur_scale[2])
    }

    #[doc(hidden)]
    pub fn depth_coverage(&self) -> Option<MeshDepthCoverage> {
        if !self.is_visible()
            || self.depth_draw_mode == MeshDepthDraw::Never
            || self.depth_draw_mode == MeshDepthDraw::OpaqueOnly
                && (self.is_blended() || self.transmission_blur().is_some())
        {
            return None;
        }
        if self.opacity < 1.0 {
            return (self.depth_draw_mode == MeshDepthDraw::Always)
                .then_some(MeshDepthCoverage::NonzeroAlpha);
        }
        if self.opacity_texture.is_some() {
            return Some(match self.depth_draw_mode {
                MeshDepthDraw::OpaquePrepass => MeshDepthCoverage::OpaqueAlpha,
                _ => MeshDepthCoverage::NonzeroAlpha,
            });
        }
        Some(match self.effective_alpha_mode() {
            MeshAlphaMode::Default | MeshAlphaMode::Opaque => MeshDepthCoverage::Opaque,
            MeshAlphaMode::Mask(_) => MeshDepthCoverage::Mask,
            MeshAlphaMode::Blend | MeshAlphaMode::InstanceBlend { .. }
                if self.depth_draw_mode == MeshDepthDraw::OpaquePrepass =>
            {
                MeshDepthCoverage::OpaqueAlpha
            }
            MeshAlphaMode::Blend | MeshAlphaMode::InstanceBlend { .. } => {
                MeshDepthCoverage::NonzeroAlpha
            }
        })
    }

    #[doc(hidden)]
    pub fn vertex_program(&self) -> Option<&Arc<str>> {
        self.shader.as_ref()?.vertex_program()
    }

    #[doc(hidden)]
    pub fn vertex_parameters(&self) -> [f32; 4] {
        self.shader
            .as_ref()
            .filter(|shader| shader.vertex_program().is_some())
            .map_or([0.0; 4], MeshShader::vertex_parameters)
    }

    pub(crate) fn same_shadow_surface(&self, other: &Self) -> bool {
        let displacement = self.vertex_parameters();
        let other_displacement = other.vertex_parameters();
        if (displacement[3] != 0.0 || other_displacement[3] != 0.0)
            && (displacement != other_displacement
                || self.vertex_program() != other.vertex_program())
        {
            return false;
        }
        let coverage = self.depth_coverage();
        if coverage != other.depth_coverage() {
            return false;
        }
        coverage.is_none_or(|coverage| {
            self.cull_mode == other.cull_mode
                && (!coverage.samples_alpha()
                    || self.effective_alpha_mode() == other.effective_alpha_mode()
                        && self.base_color[3] == other.base_color[3]
                        && self.vertex_colors == other.vertex_colors
                        && self.base_item == other.base_item
                        && self.alpha_texture() == other.alpha_texture()
                        && self.opacity_texture == other.opacity_texture
                        && (self.opacity_texture.is_none()
                            || self.invert_opacity_map_value == other.invert_opacity_map_value
                                && self.channels.channel(MaterialChannel::Opacity)
                                    == other.channels.channel(MaterialChannel::Opacity)))
        })
    }

    fn alpha_texture(&self) -> Option<&MeshTexture> {
        if self.channels.channel(MaterialChannel::BaseColor) == TextureChannel::Rgb {
            self.base_texture.as_ref()
        } else {
            None
        }
    }

    pub(in crate::scene3d) fn base_uv_slot(&self) -> u8 {
        self.base_item.as_ref().map_or_else(
            || {
                self.base_texture
                    .as_ref()
                    .map_or(0, |texture| texture.uv_slot)
            },
            |item| item.uv_slot,
        )
    }

    fn effective_alpha(&self, uv: [[f32; 2]; 2], vertex_alpha: f32, tint_alpha: f32) -> f32 {
        let map = if self.base_item.is_some() {
            // Live UI coverage is GPU-only. CPU picking uses the surface factors.
            1.0
        } else {
            self.alpha_texture()
                .map_or(1.0, |tex| tex.alpha_at(uv[usize::from(tex.uv_slot)]))
        };
        let alpha = if self.vertex_colors {
            vertex_alpha
        } else {
            1.0
        };
        tint_alpha * (self.base_color[3] * alpha * map)
    }

    fn mapped_opacity(&self, uv: [[f32; 2]; 2]) -> f32 {
        self.opacity
            * self.opacity_texture.as_ref().map_or(1.0, |texture| {
                let value = texture.scalar_at(
                    uv[usize::from(texture.uv_slot)],
                    self.channels.channel(MaterialChannel::Opacity),
                );
                if self.invert_opacity_map_value {
                    1.0 - value
                } else {
                    value
                }
            })
    }

    pub(in crate::scene3d) fn tests_fragment_coverage(&self) -> bool {
        self.effective_alpha_mode() != MeshAlphaMode::Opaque || self.opacity_texture.is_some()
    }

    pub(in crate::scene3d) fn covers(
        &self,
        uv: [[f32; 2]; 2],
        vertex_alpha: f32,
        tint_alpha: f32,
    ) -> bool {
        self.mapped_opacity(uv) > 0.0 && self.alpha_covers(uv, vertex_alpha, tint_alpha)
    }

    fn alpha_covers(&self, uv: [[f32; 2]; 2], vertex_alpha: f32, tint_alpha: f32) -> bool {
        match self.effective_alpha_mode() {
            MeshAlphaMode::Default | MeshAlphaMode::Opaque => true,
            MeshAlphaMode::Mask(cutoff) => {
                self.effective_alpha(uv, vertex_alpha, tint_alpha) >= cutoff
            }
            MeshAlphaMode::Blend => self.effective_alpha(uv, vertex_alpha, tint_alpha) > 0.0,
            MeshAlphaMode::InstanceBlend { cutoff, .. } => {
                tint_alpha > 0.0
                    && cutoff
                        .is_none_or(|cutoff| self.effective_alpha(uv, vertex_alpha, 1.0) >= cutoff)
            }
        }
    }

    pub(in crate::scene3d) fn depth_covers(
        &self,
        uv: [[f32; 2]; 2],
        vertex_alpha: f32,
        tint_alpha: f32,
    ) -> bool {
        match self.depth_coverage() {
            None => false,
            Some(MeshDepthCoverage::Opaque) => true,
            Some(MeshDepthCoverage::OpaqueAlpha) => {
                let opacity = self.mapped_opacity(uv);
                let coverage = match self.effective_alpha_mode() {
                    MeshAlphaMode::InstanceBlend { .. } => tint_alpha,
                    MeshAlphaMode::Blend => self.effective_alpha(uv, vertex_alpha, tint_alpha),
                    _ => 1.0,
                };
                opacity * coverage >= 1.0 && self.alpha_covers(uv, vertex_alpha, tint_alpha)
            }
            Some(MeshDepthCoverage::Mask | MeshDepthCoverage::NonzeroAlpha) => {
                self.covers(uv, vertex_alpha, tint_alpha)
            }
        }
    }
}
