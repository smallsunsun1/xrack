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
const MAX_DIRECT_LIGHTS: usize = 16;

pub(super) fn gpu_masks(device: &wgpu::Device, count: usize) -> bool {
    #[cfg(test)]
    let forced = TEST_GPU_GRID.get();
    #[cfg(not(test))]
    let forced = false;
    (forced || Policy::selected() == Policy::Gpu)
        && count > MAX_DIRECT_LIGHTS
        && supports_gpu_grid(&device.limits())
        && std::env::var_os("XRACK_TIGHT_LIGHTS").is_none_or(|v| v != "0")
}

#[cfg(test)]
thread_local! {pub(super) static TEST_GPU_GRID: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};}
mod bins;
pub(super) use bins::Dispatch as ClusterDispatch;
use bins::{Grid, Policy};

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

// Lights 33 through 64 need two mask words. Pack two cells in each
// vec4 before falling back to one cell for 65 through 128 lights.
const PAIR_GRID: [usize; 3] = [16, 3, 10];
const _: () = assert!(PAIR_GRID[0] * PAIR_GRID[1] * PAIR_GRID[2] == 2 * CELLS);

fn encode_clusters(bytes: &mut Vec<u8>, lights: &[SceneLight], gpu: bool) {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let compact =
        *ENABLED.get_or_init(|| std::env::var_os("XRACK_LOCAL_CLUSTERS").is_none_or(|v| v != "0"));
    static TIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let tight =
        *TIGHT.get_or_init(|| std::env::var_os("XRACK_TIGHT_LIGHTS").is_none_or(|v| v != "0"));
    encode_grid_with(bytes, lights, compact, tight, Policy::selected(), gpu)
}

#[cfg(test)]
fn encode_grid(bytes: &mut Vec<u8>, lights: &[SceneLight], compact: bool, tight: bool) {
    encode_grid_with(bytes, lights, compact, tight, Policy::Legacy, false);
}
fn encode_grid_with(
    bytes: &mut Vec<u8>,
    lights: &[SceneLight],
    compact: bool,
    tight: bool,
    policy: Policy,
    gpu: bool,
) {
    if lights.len() <= MAX_DIRECT_LIGHTS {
        bytes.resize(UNIFORM_BYTES, 0);
        return;
    }
    // A directional emitter is always present in the spatial mask, even
    // when its scope later excludes a receiver. Borrow its bit for light 32.
    // The decoder restores both original indices before shading.
    let implicit = if lights.len() == 33 && compact && !gpu && policy == Policy::Dense {
        lights[..32]
            .iter()
            .position(|l| matches!(l.source, SceneLightSource::Directional { .. }))
    } else {
        None
    };
    let packed = matches!(policy, Policy::Packed | Policy::Gpu);
    let layout = Grid::for_count(
        lights.len() - usize::from(implicit.is_some()),
        compact,
        packed,
    );
    let grid = layout.dims;
    let words = layout.words;
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TRACE.get_or_init(|| std::env::var("XRACK_VIEWPORT_TRACE").as_deref() == Ok("1")) {
        eprintln!("lighting lights={} mask_words={words}", lights.len());
    }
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
        lower
            .into_iter()
            .chain([layout.tag()])
            .chain(scale)
            // A signed power of two represents every possible bit exactly.
            .chain([implicit.map_or(layout.spill as f32, |bit| -((1u32 << bit) as f32))]),
    );
    if gpu {
        // The live compute path fills the tail immediately before the
        // first reader. Keep all lighting consumers on the original ABI.
        bytes.resize(UNIFORM_BYTES, 0);
        return;
    }
    let mut cells = [0u32; CELLS * 4];
    for (i, light) in lights.iter().enumerate() {
        if implicit == Some(i) {
            continue;
        }
        let slot = if i == 32 { implicit.unwrap_or(i) } else { i };
        let mut lo = [0; 3];
        let mut hi = grid.map(|n| n - 1);
        let mut distance = [[0.0_f32; DENSE_GRID[0]]; 3];
        if let Some((p, radius)) = influence(light.source) {
            for a in 0..3 {
                // Expand outwards for cancellation near boundaries. Out-of-grid
                // fragments sample an edge cell and still test exact attenuation.
                let c = (p[a] - lower[a]) * scale[a];
                let r = radius * scale[a] + 0.0001;
                lo[a] = ((c - r) as usize).min(hi[a]);
                hi[a] = ((c + r) as usize).min(hi[a]);
                // Conservative sphere / cell overlap in normalized space.
                // Keep boundary cells: the fragment shader clamps outside
                // the grid and performs its own exact range test.
                if tight && scale[a] > 0.0 && r.is_finite() {
                    for i in lo[a]..=hi[a] {
                        let gap = ((i as f32 + 0.5 - c).abs() - 0.5001).max(0.0);
                        distance[a][i] = (gap / r) * (gap / r);
                    }
                }
            }
        }
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    if distance[0][x] + distance[1][y] + distance[2][z] > 1.0001 {
                        continue;
                    }
                    let index = x + grid[0] * (y + grid[1] * z);
                    let (word, bit) = layout.bit(index, slot);
                    cells[word] |= 1 << bit;
                }
            }
        }
    }
    if TRACE.get().copied().unwrap_or(false) {
        let active = grid.into_iter().product::<usize>();
        let total = cells.iter().map(|word| word.count_ones()).sum::<u32>()
            + if implicit.is_some() { active as u32 } else { 0 };
        eprintln!(
            "clusters cells={active} assignments={total} spill={} implicit={implicit:?}",
            layout.spill
        );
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
        self.ambient == other.ambient && self.same_sources(other)
    }
}

impl LightSet {
    fn same_sources(&self, other: &Self) -> bool {
        self.lights.is_some() == other.lights.is_some()
            && self.shadow_slots == other.shadow_slots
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

// Directional lights do not use distance attenuation. The remaining
// coefficients must match exactly, including lights outside this pixel.
fn inverse_square_only(lights: &[SceneLight]) -> bool {
    lights.iter().all(|light| {
        matches!(light.source, SceneLightSource::Directional { .. })
            || light.falloff.coefficients() == [0., 0., 1.]
    })
}

impl LightSet {
    pub(super) fn viewport_ambient(&self) -> [f32; 3] {
        self.ambient
    }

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
        directional_phase: bool,
    ) -> Self {
        let model = match node.properties.get("model") {
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => Some(model.as_ref()),
            _ => None,
        };
        let mut lights = lights.resolve_view(model, geometry, layers);
        let mut ambient = viewport_ambient(node);
        if lights.iter().any(|light| {
            !light.scope.contains(node_rank)
                || light.ambient != [0.0; 3]
                || !directional_phase
                    && matches!(light.source, SceneLightSource::Directional { .. })
        }) {
            lights = lights
                .iter()
                .copied()
                .filter_map(|mut light| {
                    if !light.scope.contains(node_rank) {
                        return None;
                    }
                    for (channel, fill) in ambient.iter_mut().zip(light.ambient) {
                        *channel += fill;
                    }
                    light.ambient = [0.0; 3];
                    // Isotropic sprites can fold the sun into ambient. A
                    // directional phase function still needs its axis.
                    if !directional_phase
                        && matches!(light.source, SceneLightSource::Directional { .. })
                    {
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

    fn encode(&self, gpu: bool) -> Vec<u8> {
        let lights = self.lights();
        static SPECIALIZE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let inverse_square = *SPECIALIZE
            .get_or_init(|| std::env::var_os("XRACK_LIGHT_FALLOFF").is_none_or(|v| v != "generic"))
            && inverse_square_only(lights);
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
                f32::from(u8::from(inverse_square)),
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
                // Bits 7 and 8 select disk rotation and contact hardening.
                let filter = taps
                    | (u32::from(shadow.filter == xrack_runtime::scene3d::ShadowFilter::Pcss) << 8)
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
        encode_clusters(&mut bytes, lights, gpu);
        debug_assert_eq!(bytes.len(), UNIFORM_BYTES);
        bytes
    }
}

/// Keep light uniforms resident while cameras, objects or different viewports move.
#[derive(Default)]
pub(super) struct LightBuffers {
    resident: super::UniformUploads,
    encoded: Option<(LightSet, Vec<u8>)>,
    entries: VecDeque<(LightSet, wgpu::Buffer)>,
    pub uploads: u64,
    pub header_updates: u64,
    bins: Option<bins::Builder>,
    pub dispatches: u64,
}

pub(super) fn supports_gpu_grid(limits: &wgpu::Limits) -> bool {
    limits.max_storage_buffers_per_shader_stage >= 1
        && limits.max_compute_invocations_per_workgroup >= 64
        && limits.max_compute_workgroup_size_x >= 64
        && limits.max_storage_buffer_binding_size >= (CELLS * 16) as u64
}
// These are exactly the fields read by bins::KERNEL. A radiance, ambient
// or shadow-only update need not overwrite the resident mask or rebuild it.
fn same_grid(old: &[u8], new: &[u8], count: usize) -> bool {
    let end = UNIFORM_BYTES - CELLS * 16;
    if old.len() != UNIFORM_BYTES
        || new.len() != UNIFORM_BYTES
        || count > MAX_SCENE_LIGHTS
        || old[16..20] != new[16..20]
        || old[end - 32..end] != new[end - 32..end]
    {
        return false;
    }
    (0..count).all(|i| {
        let start = 32 + i * 80;
        old[start..start + 16] == new[start..start + 16]
            && old[start + 28..start + 32] == new[start + 28..start + 32]
    })
}

impl LightBuffers {
    pub(super) fn reset_live(&mut self, discard: bool) {
        if discard {
            self.resident = Default::default();
        }
        self.resident.next = 0;
    }
    pub(super) fn live(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut super::SceneUploads,
        mut state: LightSet,
        slots: [u8; MAX_SCENE_LIGHTS],
        cache_rendering: bool,
    ) -> (wgpu::Buffer, Option<ClusterDispatch>) {
        let count = state.lights().len();
        // Cached views may alternate between several static light sets. Reuse
        // their immutable buffers even when the mesh pass replays a bundle.
        // Clustered lighting still needs the live buffer and grid dispatch.
        if cache_rendering && count <= MAX_DIRECT_LIGHTS {
            return (self.get(device, state, slots), None);
        }
        state.shadow_slots = slots;
        // Shared descriptors are keyed by buffer identity. An ambient edit
        // only touches Lighting.ambient, provided this view still owns the
        // matching contents. Another viewport can occupy the same ordinal
        // on a later frame. A reordered view must fall back to full encoding.
        if count <= MAX_DIRECT_LIGHTS
            && let Some((previous, bytes)) = &mut self.encoded
            && previous.ambient != state.ambient
            && previous.same_sources(&state)
            && let Some(slot) = self.resident.buffers.get_mut(self.resident.next)
            && slot.contents == *bytes
            && let Some(size) = wgpu::BufferSize::new(16)
        {
            for (out, value) in bytes[..12].chunks_exact_mut(4).zip(state.ambient) {
                out.copy_from_slice(&value.to_ne_bytes());
            }
            uploads.copy(device, encoder, &slot.buffer, 0, &bytes[..16], size);
            slot.contents[..16].copy_from_slice(&bytes[..16]);
            previous.ambient = state.ambient;
            self.resident.next += 1;
            self.header_updates += 1;
            self.uploads += 1;
            return (slot.buffer.clone(), None);
        }
        let gpu = gpu_masks(device, count);
        let current = self
            .encoded
            .take()
            .filter(|(old, _)| *old == state)
            .unwrap_or_else(|| {
                let bytes = state.encode(gpu);
                (state, bytes)
            });
        let mask_start = UNIFORM_BYTES - CELLS * 16;
        if gpu
            && uploads.replay
            && let Some(slot) = self.resident.buffers.get_mut(self.resident.next)
            && same_grid(&slot.contents, &current.1, count)
            && let Some(size) = wgpu::BufferSize::new(mask_start as u64)
        {
            if slot.contents[..mask_start] != current.1[..mask_start] {
                uploads.copy(
                    device,
                    encoder,
                    &slot.buffer,
                    0,
                    &current.1[..mask_start],
                    size,
                );
                slot.contents[..mask_start].copy_from_slice(&current.1[..mask_start]);
                self.uploads += 1;
            }
            self.resident.next += 1;
            self.encoded = Some(current);
            return (slot.buffer.clone(), None);
        }
        let (buffer, changed) =
            self.resident
                .upload(device, encoder, uploads, "XRack live lights", &current.1);
        self.uploads += u64::from(changed);
        let dispatch = (gpu && changed).then(|| {
            self.dispatches += 1;
            self.bins
                .get_or_insert_with(|| bins::Builder::new(device))
                .prepare(device, &buffer)
        });
        self.encoded = Some(current);
        (buffer, dispatch)
    }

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
            &state.encode(false),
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
    fn mixed_attenuation_keeps_the_general_shader_path() {
        let sun = LightSet::from_node(&Node::new("SceneView3D", None), None, None, u64::MAX)
            .fallback
            .unwrap();
        let mut point = sun;
        point.source = SceneLightSource::Point {
            position: [1., 2., 3.],
            inverse_range_squared: 0.125,
        };
        point.falloff = Default::default();
        assert!(inverse_square_only(&[sun, point]));
        let mut custom = point;
        for terms in [
            [Some(0.1), None, None],
            [None, Some(0.01), None],
            [None, None, Some(1.25)],
        ] {
            custom.falloff = point.falloff.with_coefficients(terms);
            assert!(!inverse_square_only(&[sun, point, custom]));
        }
        custom.source = sun.source;
        assert!(inverse_square_only(&[custom, point]));
    }

    #[test]
    fn dense_masks_preserve_light_order_at_every_borrowed_bit() {
        let sun = LightSet::from_node(&Node::new("SceneView3D", None), None, None, u64::MAX)
            .fallback
            .unwrap();
        let encode = |lights: &[SceneLight], compact: bool| {
            let mut b = Vec::new();
            encode_grid_with(&mut b, lights, compact, true, Policy::Dense, false);
            b.chunks_exact(4)
                .map(|v| u32::from_ne_bytes(v.try_into().unwrap()))
                .collect::<Vec<_>>()
        };
        let lamps: Vec<_> = (0..33)
            .map(|i| {
                let mut point = sun;
                point.source = SceneLightSource::Point {
                    position: [(i % 7) as f32, 1., (i / 7) as f32],
                    inverse_range_squared: 4.,
                };
                point
            })
            .collect();
        assert_eq!(f32::from_bits(encode(&lamps, true)[3]), 2.);
        for slot in 0..32 {
            let mut lights = lamps.clone();
            lights[slot] = sun;
            let packed = encode(&lights, true);
            assert_eq!(packed.len(), 8 + 960);
            let mask = (-f32::from_bits(packed[7])) as u32;
            assert_eq!(mask, 1 << slot);
            // Replacing the uniform light by the last lamp leaves the same
            // world-space bounds. Compare with a conventional 32-lamp grid.
            let mut reference = lights[..32].to_vec();
            reference[slot] = lights[32];
            let base = encode(&reference, true);
            assert_eq!(packed[..7], base[..7]);
            assert_eq!(packed[8..], base[8..]);
            assert!(packed[8..].iter().any(|&v| v & mask != 0));
            assert!(packed[8..].iter().any(|&v| v & mask == 0));
            assert_eq!(f32::from_bits(encode(&lights, false)[3]), 4.);
            lights.push(sun);
            assert_eq!(f32::from_bits(encode(&lights, true)[3]), 2.);
        }
    }

    #[test]
    fn spherical_culling_preserves_receivers_on_anisotropic_cluster_boundaries() {
        let sun = LightSet::from_node(&Node::new("SceneView3D", None), None, None, u64::MAX)
            .fallback
            .unwrap();
        for (count, grid, words) in [
            (32, DENSE_GRID, 1),
            (33, PAIR_GRID, 2),
            (64, PAIR_GRID, 2),
            (65, GRID, 4),
            (128, GRID, 4),
        ] {
            let mut lights = vec![sun; count];
            // The two end lamps define a wide, shallow grid. Exercise the
            // final mask bit and require a reduction over box-only coverage.
            for (i, position, inv) in [
                (0, [-12., 0., -6.], 1.),
                (1, [12., 0., 6.], 1.),
                (count - 1, [1., 0., 0.25], 0.0625),
            ] {
                lights[i].source = SceneLightSource::Point {
                    position,
                    inverse_range_squared: inv,
                };
            }
            let encode = |tight| {
                let mut bytes = Vec::new();
                encode_grid(&mut bytes, &lights, true, tight);
                bytes
                    .chunks_exact(4)
                    .map(|x| u32::from_ne_bytes(x.try_into().unwrap()))
                    .collect::<Vec<_>>()
            };
            let old = encode(false);
            let new = encode(true);
            let last = count - 1;
            let contains =
                |data: &[u32], i: usize| data[8 + i * words + last / 32] & (1 << (last % 32)) != 0;
            let cells = grid.iter().product::<usize>();
            assert!((0..cells).any(|i| contains(&old, i) && !contains(&new, i)));
            for i in 0..cells {
                assert!(!contains(&new, i) || contains(&old, i));
                let cell = [i % grid[0], i / grid[0] % grid[1], i / (grid[0] * grid[1])];
                // Independent closest-point test in world coordinates.
                let mut distance = 0.;
                for a in 0..3 {
                    let origin = f32::from_bits(new[a]) as f64;
                    let inv_scale = 1. / f64::from(f32::from_bits(new[a + 4]));
                    let lo = origin + cell[a] as f64 * inv_scale;
                    let p = [1.0_f64, 0., 0.25][a];
                    distance += (p - p.clamp(lo, lo + inv_scale)).powi(2);
                }
                if distance <= 16.0 {
                    assert!(contains(&new, i), "lost lamp {last} in cell {cell:?}");
                }
            }
        }
    }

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
            encode_grid(&mut bytes, &lights, true, true);
            assert_eq!(bytes.len(), 32 + CELLS * 16);
            let masks: Vec<_> = bytes[32..]
                .chunks_exact(4)
                .map(|v| u32::from_ne_bytes(v.try_into().unwrap()))
                .collect();
            let stride = if n <= 32 {
                1
            } else if n <= 64 {
                2
            } else {
                4
            };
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

#[test]
fn rdg_light_grid_reuse_tracks_all_classifier_inputs() {
    let mut old = vec![0; UNIFORM_BYTES];
    old[16..20].copy_from_slice(&18f32.to_ne_bytes());
    let start = UNIFORM_BYTES - CELLS * 16;
    for field in [0, 20, 32 + 32, 32 + 17 * 80 + 19, 32 + 17 * 80 + 60, start] {
        let mut new = old.clone();
        new[field] ^= 1;
        assert!(same_grid(&old, &new, 18), "unused byte {field}");
    }
    for field in [
        16,
        32,
        32 + 17 * 80 + 15,
        32 + 17 * 80 + 28,
        start - 32,
        start - 1,
    ] {
        let mut new = old.clone();
        new[field] ^= 1;
        assert!(!same_grid(&old, &new, 18), "classifier byte {field}");
    }
    assert!(!same_grid(&old[..start], &old, 18));
    assert!(!same_grid(&old, &old, MAX_SCENE_LIGHTS + 1));
}
