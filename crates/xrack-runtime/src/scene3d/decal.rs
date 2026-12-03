//! Mesh decals are clipped in the projector's local box and rendered as overlays.

use std::{ops::Range, sync::Arc};

use crate::{Color, Vector3D};

use super::{
    SceneCamera, SceneGeometry, SceneObject, SceneTransform, mesh::material::SceneAppearance,
};

pub(super) const MAX_DECALS: usize = 64;
const MAX_DECAL_SURFACES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DecalVolume {
    pub half_size: [f64; 3],
    pub minimum_normal: f64,
    pub offset: f64,
}

impl DecalVolume {
    pub(super) fn new(size: Vector3D, max_angle: f64, offset: f64) -> Option<Self> {
        let size = [size.x, size.y, size.z];
        if !size.into_iter().all(|axis| axis.is_finite() && axis > 0.0)
            || !max_angle.is_finite()
            || !offset.is_finite()
        {
            return None;
        }
        Some(Self {
            half_size: size.map(|value| value.min(200.0) * 0.5),
            minimum_normal: max_angle.clamp(0.0, 90.0).to_radians().cos(),
            offset: offset.clamp(0.0, 0.1),
        })
    }

    pub(super) fn bounds(self) -> super::bounds::Bounds3D {
        let half = self.half_size.map(|value| value as f32);
        super::bounds::Bounds3D {
            min: half.map(|value| -value),
            max: half,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Decal {
    pub target: Box<str>,
    pub volume: DecalVolume,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedDecal {
    pub decal: Decal,
    pub receiver: Option<u32>,
    pub rank: u16,
    pub transform: SceneTransform,
    pub color: Color,
    pub opacity: f32,
    pub layers: u64,
    pub material: Option<Arc<SceneAppearance>>,
}

impl PlacedDecal {
    pub(super) fn layers(&self) -> u64 {
        self.layers
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DecalJob {
    pub placement: PlacedDecal,
    pub rows: Range<u32>,
}

impl DecalJob {
    fn target(&self, geometry: &SceneGeometry) -> Option<Range<u32>> {
        if self.placement.decal.target.is_empty() {
            return Some(self.rows.clone());
        }
        let row = if let Some(row) = self.placement.receiver {
            row
        } else {
            let mut rows = geometry.objects().iter().filter_map(|object| {
                (object.id == &*self.placement.decal.target)
                    .then(|| object.scene_row())
                    .flatten()
            });
            let first = rows.next()?;
            if rows.any(|row| row != first) {
                return None;
            }
            first
        };
        Some(row..row + 1)
    }

    pub(super) fn append(
        &self,
        geometry: &SceneGeometry,
        camera: &SceneCamera,
        objects: &mut Vec<SceneObject>,
    ) {
        let Some(target) = self.target(geometry) else {
            return;
        };
        let decal = &self.placement;
        if !geometry.node_visible(decal.rank) || decal.opacity == 0.0 {
            return;
        }
        let layer_mask = decal.layers & camera.layer_mask();
        let bounds = decal
            .decal
            .volume
            .bounds()
            .transform(decal.transform.rows());
        for receiver in geometry.objects().iter().filter(|object| {
            object.layers & layer_mask != 0
                && object.scene_row().is_some_and(|row| target.contains(&row))
                && intersects(object.world_bounds(), bounds)
        }) {
            if objects.len() >= MAX_DECAL_SURFACES {
                break;
            }
            if let Some(surface) = receiver.project_decal(decal) {
                objects.push(surface);
            }
        }
    }
}

pub(super) fn intersects(a: super::bounds::Bounds3D, b: super::bounds::Bounds3D) -> bool {
    (0..3).all(|axis| a.min[axis] <= b.max[axis] && b.min[axis] <= a.max[axis])
}
