//! A material's maps must survive window scaling together. Budget them
//! separately from optional UI captures and choose one reduction ratio.
use super::{ItemKind, Node, ScheduledSource};
use crate::frame::retained_layers::device_bounds;
use std::collections::BTreeMap;
use xrack_layout::Rect;

pub(super) const SLOTS: usize = xrack_runtime::SHADER_EFFECT_TEXTURE_LIMIT;
const MIB: u64 = 1024 * 1024;

pub(super) fn allowance(device: wgpu::DeviceType) -> u64 {
    if cfg!(any(
        target_arch = "wasm32",
        target_os = "android",
        target_os = "ios"
    )) {
        return 32 * MIB;
    }
    match device {
        // Five full 3840x2160 RGBA8 inputs fit below this ceiling.
        wgpu::DeviceType::DiscreteGpu => 160 * MIB,
        wgpu::DeviceType::IntegratedGpu => 96 * MIB,
        _ => 32 * MIB,
    }
}

#[derive(Default)]
pub(super) struct Inputs<'a>(BTreeMap<&'a str, f32>);

impl<'a> Inputs<'a> {
    fn include(&mut self, name: &'a str, zoom: f32) {
        if zoom.is_finite() && zoom > 0. {
            self.0
                .entry(name)
                .and_modify(|d| *d = d.max(zoom))
                .or_insert(zoom);
        }
    }
    pub(super) fn observe(&mut self, node: &'a Node, zoom: f32) {
        if node.kind != ItemKind::CustomRender
            || node.text("renderer") != Some(crate::primitive::LIT_LAYER)
            || node.text("fragment-shader").is_some_and(|s| !s.is_empty())
        {
            return;
        }
        // Slot 12 is a world grid, read at cell centers. Keep it at
        // design density when zooming out. A color consumer of the same
        // name can still request a higher density via include().
        const SHADOW_GRID: usize = 12;
        for (slot, name) in node.sampled_texture_slots().take(SLOTS).enumerate() {
            if !name.is_empty() {
                self.include(name, if slot == SHADOW_GRID { 1. } else { zoom });
            }
        }
    }
    pub(super) fn merge(&mut self, other: Self) {
        for (name, zoom) in other.0 {
            self.include(name, zoom);
        }
    }

    pub(super) fn plan(
        &self,
        sources: &[ScheduledSource<'a>],
        scale: f32,
        edge: u32,
        bytes: u64,
    ) -> BTreeMap<&'a str, Map> {
        if self.0.is_empty() {
            return BTreeMap::new();
        }
        let inputs = sources
            .iter()
            .filter_map(|entry| {
                let zoom = self.0.get(entry.name)?;
                let source = &entry.source;
                if !entry.color
                    || source.node.kind == ItemKind::SceneView3D
                    || (xrack_runtime::canvas_drawing_start(source.node).is_none()
                        && source
                            .node
                            .contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport))
                {
                    return None;
                }
                let rect = xrack_layout::canvas_viewport_bounds(source.node, source.layout.bounds)
                    .unwrap_or(source.layout.bounds);
                let zoom = *zoom * scale;
                (zoom.is_finite()
                    && zoom > 0.
                    && rect.width.is_finite()
                    && rect.height.is_finite()
                    && rect.width > 0.
                    && rect.height > 0.)
                    .then_some((entry.name, rect, zoom))
            })
            .take(SLOTS)
            .collect::<Vec<_>>();
        fit(&inputs, edge.min(4096), bytes)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Map {
    pub scale: f32,
    pub size: [u32; 2],
}

impl Map {
    pub fn bytes(self) -> u64 {
        crate::transient_textures::bytes(self.size)
    }
}

fn footprint(bounds: Rect, scale: f32, edge: u32) -> Option<Map> {
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let rect = device_bounds(bounds, scale);
    let size = [rect.width, rect.height];
    if !size
        .into_iter()
        .all(|dim| (1.0..=edge as f32).contains(&dim))
    {
        return None;
    }
    Some(Map {
        scale,
        size: size.map(|v| v as u32),
    })
}

fn fit<'a>(inputs: &[(&'a str, Rect, f32)], edge: u32, bytes: u64) -> BTreeMap<&'a str, Map> {
    if inputs.is_empty() || edge == 0 {
        return BTreeMap::new();
    }
    let mut best = BTreeMap::new();
    // The common case takes one pass. For constrained devices evaluate
    // rounded physical extents, including fractional source origins.
    let admits = |factor: f32| {
        let mut remaining = bytes;
        for &(_, rect, zoom) in inputs {
            let Some(map) = footprint(rect, zoom * factor, edge) else {
                return false;
            };
            let Some(left) = remaining.checked_sub(map.bytes()) else {
                return false;
            };
            remaining = left;
        }
        true
    };
    let mut factor = 1.;
    if !admits(factor) {
        let mut low = 0.;
        let mut high = inputs.iter().fold(1f32, |high, (_, rect, zoom)| {
            high.min((edge as f32 / rect.width.max(rect.height)) / zoom)
        });
        for _ in 0..16 {
            let mid = (low + high) * 0.5;
            if admits(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        if low == 0. {
            return best;
        }
        factor = low;
    }
    for &(name, rect, zoom) in inputs {
        if let Some(map) = footprint(rect, zoom * factor, edge) {
            best.insert(name, map);
        }
    }
    best
}

#[test]
fn material_maps_share_one_device_scale_and_use_physical_footprints() {
    let full = Rect::new(0., 0., 1024., 576.);
    let inputs = ["paint", "normal", "orm", "emit", "mask"].map(|name| (name, full, 3.75));
    let native = fit(&inputs, 4096, 160 * MIB);
    assert_eq!(native.len(), 5);
    assert!(
        native
            .values()
            .all(|m| m.size == [3840, 2160] && m.scale == 3.75)
    );
    for budget in [16 * MIB, 32 * MIB, 96 * MIB] {
        let reduced = fit(&inputs, 4096, budget);
        assert_eq!(reduced.len(), 5);
        let zoom = reduced["paint"].scale;
        assert!(zoom > 0. && zoom < 3.75);
        assert!(reduced.values().all(|m| m.scale == zoom));
        assert!(reduced.values().map(|m| m.bytes()).sum::<u64>() <= budget);
    }
    let odd = [
        ("large", Rect::new(0.5, 1.125, 2345., 903.), 3.),
        ("small", Rect::new(2.5, 0., 127., 230.), 1.5),
    ];
    let partial = fit(&odd, 2048, 8 * MIB);
    assert_eq!(partial.len(), 2);
    assert_eq!(partial["large"].scale, 2. * partial["small"].scale);
    assert!(partial["large"].size[0] <= 2048);
    assert!(partial.values().map(|m| m.bytes()).sum::<u64>() <= 8 * MIB);
    assert!(fit(&inputs, 2048, 1).is_empty());
}
