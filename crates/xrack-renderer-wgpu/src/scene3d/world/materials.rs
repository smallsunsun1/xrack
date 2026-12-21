//! Opaque surface palette. Triangle IDs refer to the original geometry,
//! before meshlet compaction, and are independent of the current pose.
use super::*;
use std::ops::Range;

/// Optional linear-light surface response and analytic vegetation bending.
/// Wind displacement is measured in model units at the specified height.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SurfaceResponse {
    pub wind_xz: [f32; 2],
    pub bend_height: f32,
    pub wind_hz: f32,
    /// Fraction of diffuse illumination transmitted through a thin surface.
    pub transmission: f32,
    /// Grazing-angle highlight on rough nonmetallic surfaces.
    pub sheen: f32,
    /// Radius in world units for filtered point-light visibility.
    pub light_radius: f32,
    /// Reject stale indirect light when incident energy changes rapidly.
    pub indirect_response: f32,
}
impl SurfaceResponse {
    pub(super) fn windy(self) -> bool {
        self.wind_xz != [0.; 2]
    }
    pub(super) fn valid(self) -> bool {
        self.wind_xz
            .iter()
            .all(|x| x.is_finite() && x.abs() <= 100.)
            && (0.0..=1000.).contains(&self.bend_height)
            && (!self.windy() || self.bend_height >= 0.001)
            && (0.0..=100.).contains(&self.wind_hz)
            && (0.0..=1.).contains(&self.transmission)
            && (0.0..=1.).contains(&self.sheen)
            && (0.0..=100.).contains(&self.light_radius)
            && (0.0..=1.).contains(&self.indirect_response)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetallicRoughness {
    pub metallic: f32,
    pub roughness: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialLayers {
    /// Linear tangent-space RGB in [0,1]. Atlas rectangles use the base UVs.
    pub normal: Option<[f32; 4]>,
    /// Ambient occlusion, roughness and metallic in R, G, B.
    pub orm: Option<[f32; 4]>,
    /// Linear equirectangular reflection atlas with prefiltered mip levels.
    pub environment: Option<[f32; 4]>,
    pub normal_scale: f32,
    pub reflection_strength: f32,
    pub clearcoat: f32,
    pub coat_roughness: f32,
}
impl Default for MaterialLayers {
    fn default() -> Self {
        Self {
            normal: None,
            orm: None,
            environment: None,
            normal_scale: 1.,
            reflection_strength: 1.,
            clearcoat: 0.,
            coat_roughness: 0.1,
        }
    }
}
impl MaterialLayers {
    fn valid(self) -> bool {
        [self.normal, self.orm, self.environment]
            .into_iter()
            .flatten()
            .all(|[x, y, u, v]| 0. <= x && x < u && u <= 1. && 0. <= y && y < v && v <= 1.)
            && (0.0..=8.).contains(&self.normal_scale)
            && (0.0..=65504.).contains(&self.reflection_strength)
            && (0.0..=1.).contains(&self.clearcoat)
            && (0.0..=1.).contains(&self.coat_roughness)
    }
    fn write(self, out: &mut Vec<u8>) {
        for rect in [self.normal, self.orm, self.environment] {
            gpu::floats(out, rect.unwrap_or_default());
        }
        gpu::floats(
            out,
            [
                self.normal_scale,
                self.reflection_strength,
                self.clearcoat,
                self.coat_roughness,
            ],
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldMaterial {
    /// Opt in to GGX shading. None keeps the original diffuse response.
    pub pbr: Option<MetallicRoughness>,
    /// Linear albedo multiplier, combined with the actor's tint.
    pub albedo: Float3,
    /// Additional surface radiance. Volume emitters use Instance::emission.
    pub emission: Float3,
    /// Normalized [left, top, right, bottom] in the shared virtual atlas.
    pub atlas: [f32; 4],
}
impl Default for WorldMaterial {
    fn default() -> Self {
        Self {
            pbr: None,
            albedo: [1.; 3],
            emission: [0.; 3],
            atlas: [0., 0., 1., 1.],
        }
    }
}
impl WorldMaterial {
    fn validate(self) -> Result<(), String> {
        let [x, y, u, v] = self.atlas;
        if !energy(self.albedo)
            || !energy(self.emission)
            || self.pbr.is_some_and(|m| {
                !(0.0..=1.).contains(&m.metallic) || !(0.0..=1.).contains(&m.roughness)
            })
            || !(0. <= x && x < u && u <= 1. && 0. <= y && y < v && v <= 1.)
        {
            return Err("invalid world material color or atlas rectangle".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct MaterialRange {
    pub mesh: u32,
    /// Zero selects the original geometry, one selects its first proxy.
    pub lod: u32,
    pub triangles: Range<u32>,
    pub material: usize,
}

#[derive(Default)]
pub(super) struct Palette {
    pub surfaces: Vec<WorldMaterial>,
    pub triangles: Vec<u32>,
    pub layers: Vec<MaterialLayers>,
}
impl Palette {
    fn build(
        catalog: &Catalog,
        surfaces: Vec<WorldMaterial>,
        ranges: &[MaterialRange],
    ) -> Result<Self, String> {
        if surfaces.len() > 4096 || ranges.len() > catalog.vertices / 3 {
            return Err("world material table exceeds capacity".into());
        }
        for surface in &surfaces {
            surface.validate()?;
        }
        let mut triangles = if ranges.is_empty() {
            vec![]
        } else {
            vec![0; catalog.vertices / 3]
        };
        for span in ranges {
            let start = *catalog
                .roots
                .get(span.mesh as usize)
                .ok_or("unknown material mesh")?;
            let end = catalog.ranges[start as usize][3];
            if span.lod >= end - start || span.material >= surfaces.len() {
                return Err("unknown material or geometry LOD".into());
            }
            let [vertex, count, ..] = catalog.ranges[(start + span.lod) as usize];
            if span.triangles.is_empty() || span.triangles.end > count / 3 {
                return Err("invalid material triangle range".into());
            }
            let offset = vertex / 3;
            let ids = &mut triangles
                [(offset + span.triangles.start) as usize..(offset + span.triangles.end) as usize];
            if ids.iter().any(|id| *id != 0) {
                return Err("overlapping material assignments".into());
            }
            ids.fill(span.material as u32 + 1);
        }
        Ok(Self {
            surfaces,
            triangles,
            layers: vec![],
        })
    }
    pub fn layer_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity((self.layers.len() + 1) * 64);
        MaterialLayers::default().write(&mut out);
        for layer in &self.layers {
            layer.write(&mut out);
        }
        out
    }
    pub fn bytes(&self) -> Vec<u8> {
        self.encode(0..self.surfaces.len() + 1)
    }
    pub fn encode(&self, span: Range<usize>) -> Vec<u8> {
        let mut out = Vec::with_capacity(span.len() * 48);
        for index in span {
            let m = if index == 0 {
                WorldMaterial::default()
            } else {
                self.surfaces[index - 1]
            };
            gpu::xyz(&mut out, m.albedo, m.pbr.map_or(-1., |p| p.metallic));
            gpu::xyz(&mut out, m.emission, m.pbr.map_or(1., |p| p.roughness));
            gpu::floats(&mut out, m.atlas);
        }
        out
    }
    pub fn indices(&self) -> Vec<u8> {
        let mut out = vec![];
        gpu::words(
            &mut out,
            self.triangles.iter().copied().chain(std::iter::once(0)),
        );
        out
    }
}
impl GpuWorld {
    /// Optional secondary atlas channels, one entry per surface. An empty
    /// table restores the base shader. Replacing the palette clears layers.
    pub fn set_material_layers(&self, layers: Vec<MaterialLayers>) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive material edit")?;
        if !layers.is_empty()
            && (layers.len() != s.catalog.palette.surfaces.len()
                || layers
                    .iter()
                    .zip(&s.catalog.palette.surfaces)
                    .any(|(&l, m)| {
                        !l.valid() || (l != MaterialLayers::default() && m.pbr.is_none())
                    }))
        {
            return Err("invalid material layers or missing metallic-roughness factors".into());
        }
        if s.catalog.palette.layers == layers {
            return Ok(());
        }
        s.changes.layers = true;
        s.catalog.palette.layers = layers;
        drop(s);
        self.registration.invalidate();
        Ok(())
    }
    /// A uniform material stays valid across physical page relocations.
    /// Only this slot may be used without a per-triangle ID table.
    pub fn set_stream_material(&self, material: WorldMaterial) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive stream material edit")?;
        if state.catalog.stream.is_none() || !state.catalog.palette.layers.is_empty() {
            return Err("expected streamed geometry without material layers".into());
        }
        material.validate()?;
        if state.catalog.uniform_stream_material
            && state.catalog.palette.surfaces.as_slice() == [material]
        {
            return Ok(());
        }
        state.catalog.uniform_stream_material = true;
        state.catalog.palette.surfaces = vec![material];
        state.changes.material_span = Some(0..2);
        drop(state);
        self.registration.invalidate();
        Ok(())
    }

    /// Validate and replace the complete table atomically on the UI thread.
    /// Unassigned triangles retain the batch's original appearance.
    pub fn set_materials(
        &self,
        surfaces: Vec<WorldMaterial>,
        ranges: &[MaterialRange],
    ) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive material edit")?;
        if s.catalog.stream.is_some() {
            return Err("streamed meshes require baked materials".into());
        }
        let next = Palette::build(&s.catalog, surfaces, ranges)?;
        if s.catalog.palette.triangles == next.triangles
            && s.catalog.palette.surfaces == next.surfaces
        {
            return Ok(());
        }
        s.changes.material_layout |= s.catalog.palette.triangles != next.triangles;
        if s.catalog.palette.surfaces != next.surfaces {
            s.changes.material_span = Some(0..next.surfaces.len() + 1);
        }
        s.changes.layers |= !s.catalog.palette.layers.is_empty();
        s.catalog.palette = next;
        drop(s);
        self.registration.invalidate();
        Ok(())
    }
    /// Change a palette entry without touching the triangle lookup or geometry.
    pub fn update_material(&self, index: usize, surface: WorldMaterial) -> Result<(), String> {
        surface.validate()?;
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive material edit")?;
        if surface.pbr.is_none()
            && s.catalog
                .palette
                .layers
                .get(index)
                .is_some_and(|l| *l != MaterialLayers::default())
        {
            return Err("clear material layers before removing PBR factors".into());
        }
        let existing = s
            .catalog
            .palette
            .surfaces
            .get_mut(index)
            .ok_or("unknown world material")?;
        if *existing == surface {
            return Ok(());
        }
        *existing = surface;
        // Slot zero belongs to triangles with no explicit assignment.
        let slot = index + 1;
        let span = s.changes.material_span.get_or_insert(slot..slot + 1);
        span.start = span.start.min(slot);
        span.end = span.end.max(slot + 1);
        drop(s);
        self.registration.invalidate();
        Ok(())
    }
}
