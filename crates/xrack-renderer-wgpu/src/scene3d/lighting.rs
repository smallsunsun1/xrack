use std::{collections::VecDeque, sync::Arc};
use xrack_runtime::{
    Node,
    scene3d::{
        LightBakeMode, MAX_SCENE_LIGHTS, SceneGeometry, SceneLight, SceneLightModel,
        SceneLightSource, SceneModel, ShadowRadius, ShadowSamplePattern, viewport_ambient,
        viewport_lighting_for_geometry,
    },
};

use super::{append_floats, buffer, shadow::MAX_SHADOW_MAPS};

const MAX_CACHED_LIGHT_SETS: usize = 8;

pub(super) struct LightSet {
    lights: Option<Arc<[SceneLight]>>,
    fallback: Option<SceneLight>,
    ambient: [f32; 3],
    shadow_bias: f32,
    shadow_slots: [u8; MAX_SCENE_LIGHTS],
}

impl PartialEq for LightSet {
    fn eq(&self, other: &Self) -> bool {
        self.lights.is_some() == other.lights.is_some()
            && self.shadow_slots == other.shadow_slots
            && self.ambient == other.ambient
            && self.shadow_bias == other.shadow_bias
            && self.lights().len() == other.lights().len()
            && self
                .lights()
                .iter()
                .zip(other.lights())
                .zip(self.shadow_slots)
                .all(|((a, b), slot)| {
                    a.source == b.source
                        && a.radiance == b.radiance
                        && a.falloff == b.falloff
                        && a.ambient == b.ambient
                        && a.scope == b.scope
                        && a.bake_mode == b.bake_mode
                        && (slot == 0 || a.shadow == b.shadow)
                })
    }
}

impl LightSet {
    pub(super) fn has_ambient(&self) -> bool {
        self.ambient != [0.0; 3] || self.has_light_ambient()
    }

    pub(super) fn has_light_ambient(&self) -> bool {
        self.lights().iter().any(|light| light.ambient != [0.0; 3])
    }

    pub(super) fn from_node(
        node: &Node,
        model: Option<&SceneModel>,
        geometry: Option<&SceneGeometry>,
        layers: u64,
    ) -> Self {
        let (lights, fallback, ambient) =
            viewport_lighting_for_geometry(node, model, geometry, layers);
        Self {
            lights,
            shadow_slots: [0; MAX_SCENE_LIGHTS],
            fallback: Some(fallback),
            shadow_bias: node
                .float("shadow-bias")
                .filter(|value| value.is_finite())
                .unwrap_or(0.001)
                .clamp(0.0, 0.05),
            ambient,
        }
    }

    pub(super) fn for_particles(
        node: &Node,
        lights: &SceneLightModel,
        geometry: Option<&SceneGeometry>,
        layers: u64,
        node_rank: u16,
    ) -> Self {
        let model = match node.properties.get("model") {
            Some(xrack_runtime::Value::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        let mut lights = lights.resolve_view(model, geometry, layers);
        let mut ambient = viewport_ambient(node);
        if lights.iter().any(|light| {
            light.ambient != [0.0; 3]
                || matches!(light.source, SceneLightSource::Directional { .. })
        }) {
            lights = lights
                .iter()
                .copied()
                .filter_map(|mut light| {
                    if light.scope.contains(node_rank) {
                        for (channel, fill) in ambient.iter_mut().zip(light.ambient) {
                            *channel += fill;
                        }
                    }
                    light.ambient = [0.0; 3];
                    // Directional illumination of a sprite is uniform. Only
                    // punctual lights need evaluation along its trajectory.
                    if matches!(light.source, SceneLightSource::Directional { .. }) {
                        for (channel, radiance) in ambient.iter_mut().zip(light.radiance) {
                            *channel += radiance;
                        }
                        return None;
                    }
                    (light.radiance != [0.0; 3]).then_some(light)
                })
                .collect();
        }
        Self {
            lights: Some(lights),
            fallback: None,
            ambient,
            shadow_bias: 0.0,
            shadow_slots: [0; MAX_SCENE_LIGHTS],
        }
    }

    pub(super) fn lights(&self) -> &[SceneLight] {
        let lights = self.lights.as_deref().unwrap_or(self.fallback.as_slice());
        &lights[..lights.len().min(MAX_SCENE_LIGHTS)]
    }

    fn encode(&self) -> Vec<u8> {
        let lights = self.lights();
        // This stride matches Light in light_eval.wgsl.
        const LIGHT_STRIDE: usize = 5 * 16;
        let lights_end = 32 + MAX_SCENE_LIGHTS * LIGHT_STRIDE;
        let mut bytes =
            Vec::with_capacity(lights_end + 16 * (MAX_SHADOW_MAPS + 1 + MAX_SCENE_LIGHTS));
        let mut sampling = [[0.0; 4]; MAX_SHADOW_MAPS];
        let mut ambient_fill = [0.0; 3];
        let mut scoped_fill = [([0.0; 3], 0u32); MAX_SCENE_LIGHTS];
        let mut scoped_count = 0usize;
        let [r, g, b] = self.ambient;
        append_floats(&mut bytes, [r, g, b, 0.0]);
        append_floats(
            &mut bytes,
            [
                lights.len() as f32,
                if self.lights.is_some() { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        );
        for (light, slot) in lights.iter().zip(self.shadow_slots) {
            if light.ambient != [0.0; 3] {
                let scope = light.scope.packed();
                if scope == 0 {
                    for (channel, fill) in ambient_fill.iter_mut().zip(light.ambient) {
                        *channel += fill;
                    }
                } else {
                    scoped_fill[scoped_count] = (light.ambient, scope);
                    scoped_count += 1;
                }
            }
            if slot != 0 {
                let shadow = light.shadow;
                let taps = shadow.filter.taps();
                // Bit 7 selects the PCF rotation in scene.wgsl.
                let filter = taps
                    | (u32::from(taps > 1 && shadow.pattern == ShadowSamplePattern::BlueNoise)
                        << 7);
                sampling[usize::from(slot - 1)] = [
                    shadow.strength,
                    // A negative radius denotes world units. Zero is a single filtered tap.
                    match shadow.radius {
                        ShadowRadius::Texels(value) => value,
                        ShadowRadius::World(value) => -value,
                    },
                    filter as f32,
                    shadow.bias.unwrap_or(self.shadow_bias),
                ];
            }
            let slot = f32::from(slot);
            let [r, g, b] = light.radiance;
            let mut rows = match light.source {
                SceneLightSource::Directional {
                    toward_light: [x, y, z],
                } => [[0.0; 4], [x, y, z, 0.0], [r, g, b, slot], [0.0; 4]],
                SceneLightSource::Point {
                    position: [x, y, z],
                    inverse_range_squared,
                } => [
                    [x, y, z, 1.0],
                    [0.0, 0.0, 0.0, inverse_range_squared],
                    [r, g, b, slot],
                    [0.0; 4],
                ],
                SceneLightSource::Spot {
                    position: [x, y, z],
                    inverse_range_squared,
                    toward_light: [dx, dy, dz],
                    cone_scale,
                    cone_offset,
                    ..
                } => [
                    [x, y, z, 2.0],
                    [dx, dy, dz, inverse_range_squared],
                    [r, g, b, slot],
                    [cone_scale, cone_offset, 0.0, 0.0],
                ],
            };
            rows[3][2] = f32::from(u8::from(light.bake_mode == LightBakeMode::All));
            let [position, axis, radiance, cone] = rows;
            append_floats(&mut bytes, position.into_iter().chain(axis).chain(radiance));
            append_floats(&mut bytes, [cone[0], cone[1], cone[2]]);
            bytes.extend_from_slice(&light.scope.packed().to_ne_bytes());
            append_floats(
                &mut bytes,
                light.falloff.coefficients().into_iter().chain([0.0]),
            );
        }
        bytes.resize(lights_end, 0);
        append_floats(&mut bytes, sampling.into_iter().flatten());
        append_floats(&mut bytes, ambient_fill);
        bytes.extend_from_slice(&(scoped_count as u32).to_ne_bytes());
        for (fill, scope) in scoped_fill {
            append_floats(&mut bytes, fill);
            bytes.extend_from_slice(&scope.to_ne_bytes());
        }
        bytes
    }
}

/// Keep light uniforms resident while cameras, objects or different viewports move.
#[derive(Default)]
pub(super) struct LightBuffers {
    entries: VecDeque<(LightSet, wgpu::Buffer)>,
    pub uploads: u64,
}

impl LightBuffers {
    pub(super) fn get(
        &mut self,
        device: &wgpu::Device,
        mut state: LightSet,
        slots: [u8; MAX_SCENE_LIGHTS],
    ) -> wgpu::Buffer {
        state.shadow_slots = slots;
        let existing = self.entries.iter().position(|(cached, _)| *cached == state);
        if let Some(entry) = existing.and_then(|index| self.entries.remove(index)) {
            let buffer = entry.1.clone();
            self.entries.push_back(entry);
            return buffer;
        }
        self.uploads = self.uploads.saturating_add(1);
        let buffer = buffer(
            device,
            "XRack 3D lights",
            &state.encode(),
            wgpu::BufferUsages::UNIFORM,
        );
        if self.entries.len() == MAX_CACHED_LIGHT_SETS {
            self.entries.pop_front();
        }
        self.entries.push_back((state, buffer.clone()));
        buffer
    }
}
