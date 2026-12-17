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

// World-space Forward+ clusters are reusable across cameras and shadow passes.
// Four mask words per cell keep the entire uniform below WebGPU's 16 KiB minimum.
const GRID: [usize; 3] = [10, 3, 8];
const CELLS: usize = GRID[0] * GRID[1] * GRID[2];
// One-word masks use the same uniform allocation but split every XZ cell
// into four cells. Keep the four-word ABI for all larger light sets.
const DENSE_GRID: [usize; 3] = [GRID[0] * 2, GRID[1], GRID[2] * 2];
const _: () = assert!(DENSE_GRID[0] * DENSE_GRID[1] * DENSE_GRID[2] == 4 * CELLS);
const UNIFORM_BYTES: usize = 32 + 16 * (6 * MAX_SCENE_LIGHTS + MAX_SHADOW_MAPS + 3 + CELLS);
const _: () = assert!(MAX_SCENE_LIGHTS == 128 && UNIFORM_BYTES <= 16384);

fn influence(source: SceneLightSource) -> Option<([f32; 3], f32)> {
    let (position, inv) = match source {
        SceneLightSource::Directional { .. } => return None,
        SceneLightSource::Point {
            position,
            inverse_range_squared,
        }
        | SceneLightSource::Spot {
            position,
            inverse_range_squared,
            ..
        } => (position, inverse_range_squared),
    };
    let radius = inv.sqrt().recip();
    (radius.is_finite() && radius > 0.0 && position.iter().all(|v| v.is_finite()))
        .then_some((position, radius))
}

fn encode_clusters(bytes: &mut Vec<u8>, lights: &[SceneLight]) {
    if lights.len() <= 16 {
        bytes.resize(UNIFORM_BYTES, 0);
        return;
    }
    let (grid, words) = if lights.len() <= 32 {
        (DENSE_GRID, 1)
    } else {
        (GRID, 4)
    };
    let mut lower = [f32::INFINITY; 3];
    let mut upper = [f32::NEG_INFINITY; 3];
    for (p, r) in lights.iter().filter_map(|l| influence(l.source)) {
        for a in 0..3 {
            lower[a] = lower[a].min(p[a] - r);
            upper[a] = upper[a].max(p[a] + r);
        }
    }
    let mut scale = [0.0; 3];
    for a in 0..3 {
        let width = upper[a] - lower[a];
        if width.is_finite() && width > 1e-6 {
            scale[a] = grid[a] as f32 / width;
        } else {
            lower[a] = 0.0;
        }
    }
    append_floats(
        bytes,
        lower.into_iter().chain([0.0]).chain(scale).chain([0.0]),
    );
    let mut cells = [0u32; CELLS * 4];
    for (i, light) in lights.iter().enumerate() {
        let mut lo = [0; 3];
        let mut hi = grid.map(|n| n - 1);
        if let Some((p, radius)) = influence(light.source) {
            for a in 0..3 {
                // Expand outwards for cancellation near boundaries. Out-of-grid
                // fragments sample an edge cell and still test exact attenuation.
                let c = (p[a] - lower[a]) * scale[a];
                let r = radius * scale[a] + 0.0001;
                lo[a] = ((c - r) as usize).min(hi[a]);
                hi[a] = ((c + r) as usize).min(hi[a]);
            }
        }
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    let index = x + grid[0] * (y + grid[1] * z);
                    cells[index * words + i / 32] |= 1 << (i % 32);
                }
            }
        }
    }
    for word in cells {
        bytes.extend_from_slice(&word.to_ne_bytes());
    }
}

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
        let mut bytes = Vec::with_capacity(UNIFORM_BYTES);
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
        encode_clusters(&mut bytes, lights);
        debug_assert_eq!(bytes.len(), UNIFORM_BYTES);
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cluster_masks_preserve_the_last_light_at_each_word_boundary() {
        let node = Node::new("SceneView3D", None);
        let sun = LightSet::from_node(&node, None, None, u64::MAX)
            .fallback
            .unwrap();
        for n in [17, 31, 32, 33, 64, 65, 96, 97, 128] {
            let mut lights = vec![sun; n];
            // The first and last finite lamps exercise both grid edges.
            for (i, x) in [(0, -10.), (n - 1, 10.)] {
                lights[i].source = SceneLightSource::Point {
                    position: [x, 0., 0.],
                    inverse_range_squared: 1.,
                };
            }
            let mut bytes = Vec::new();
            encode_clusters(&mut bytes, &lights);
            assert_eq!(bytes.len(), 32 + CELLS * 16);
            let masks: Vec<_> = bytes[32..]
                .chunks_exact(4)
                .map(|v| u32::from_ne_bytes(v.try_into().unwrap()))
                .collect();
            let stride = if n <= 32 { 1 } else { 4 };
            let last = masks.len() - stride;
            let contains = |cell: usize, i: usize| masks[cell + i / 32] & (1 << (i % 32)) != 0;
            for i in 0..n {
                assert_eq!(contains(0, i), i != n - 1);
                assert_eq!(contains(last, i), i != 0);
            }
            for i in n..stride * 32 {
                assert!(!contains(last, i));
            }
        }
    }
}
