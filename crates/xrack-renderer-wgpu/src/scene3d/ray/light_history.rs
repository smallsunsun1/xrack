//! Direct visibility is evaluated every frame. Decide separately when
//! indirect samples and the reconstructed image can follow a local light.
use super::{RasterLighting, SceneLight, SceneLightSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LightHistory {
    Reuse,
    Refresh,
    Cut,
}

fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(p, q)| (p - q) * (p - q)).sum()
}

fn change(mut old: SceneLight, new: SceneLight) -> LightHistory {
    if old
        .radiance
        .into_iter()
        .zip(new.radiance)
        .all(|(p, q)| (p - q).abs() <= 0.03 * p.max(q))
    {
        old.radiance = new.radiance;
    }
    let mut result = LightHistory::Reuse;
    match (&mut old.source, new.source) {
        (
            SceneLightSource::Point {
                position,
                inverse_range_squared: range,
            },
            SceneLightSource::Point { position: to, .. },
        ) => {
            let travel = distance_squared(*position, to);
            if travel <= 0.04 && travel * *range <= 0.01 {
                *position = to;
            }
        }
        (
            SceneLightSource::Spot {
                position,
                inverse_range_squared: range,
                toward_light: axis,
                outer_cos,
                ..
            },
            SceneLightSource::Spot {
                position: to,
                toward_light: dir,
                ..
            },
        ) => {
            // Compare squared chord lengths on the unit sphere. A narrow
            // cone tolerates less motion than a floodlight. Limit both
            // angular change and motion of the origin relative to range.
            let travel = distance_squared(*position, to);
            let drift = distance_squared(*axis, dir).max(travel * *range);
            let limit = (2. * (1. - *outer_cos) / 16.).min(0.01);
            if travel <= 0.04 && drift <= limit {
                *position = to;
                *axis = dir;
                if drift > limit * 0.25 {
                    result = LightHistory::Refresh;
                }
            }
        }
        _ => {}
    }
    // Cone shape, range, scope, falloff, light identity, shadows and any
    // other properties must still agree after matching the moving fields.
    if old == new {
        result
    } else {
        LightHistory::Cut
    }
}

impl RasterLighting {
    pub(super) fn history_for(&self, new: &Self) -> LightHistory {
        if self.ambient != new.ambient
            || self.background != new.background
            || self.probe != new.probe
            || self.fog != new.fog
            || self.lights.len() != new.lights.len()
        {
            return LightHistory::Cut;
        }
        let mut result = LightHistory::Reuse;
        for (&old, &new) in self.lights.iter().zip(&new.lights) {
            match change(old, new) {
                LightHistory::Cut => return LightHistory::Cut,
                LightHistory::Refresh => result = LightHistory::Refresh,
                LightHistory::Reuse => {}
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::Node;

    #[test]
    fn cache_rejects_light_cuts_but_tracks_small_point_motion() {
        let (_, mut lamp, _) = xrack_runtime::scene3d::viewport_lighting_for_geometry(
            &Node::new("SceneView3D", None),
            None,
            None,
            u64::MAX,
        );
        let point = |x| SceneLightSource::Point {
            position: [x, 0., 0.],
            inverse_range_squared: 0.25,
        };
        lamp.source = point(0.);
        lamp.radiance = [2.; 3];
        let original = RasterLighting {
            lights: vec![lamp],
            ..Default::default()
        };
        let mut now = RasterLighting {
            lights: vec![lamp],
            ..Default::default()
        };
        now.lights[0].source = point(0.05);
        now.lights[0].radiance = [2.01; 3];
        assert_eq!(original.history_for(&now), LightHistory::Reuse);
        now.lights[0].source = point(1.);
        assert_eq!(original.history_for(&now), LightHistory::Cut);
        now.lights[0] = lamp;
        now.lights[0].radiance = [0.; 3];
        assert_eq!(original.history_for(&now), LightHistory::Cut);
        now.lights.clear();
        assert_eq!(original.history_for(&now), LightHistory::Cut);
    }

    #[test]
    fn hand_held_spot_refreshes_indirect_light_before_resetting_reconstruction() {
        let (_, mut lamp, _) = xrack_runtime::scene3d::viewport_lighting_for_geometry(
            &Node::new("SceneView3D", None),
            None,
            None,
            u64::MAX,
        );
        let spot = |x: f32, angle: f32, outer_cos| SceneLightSource::Spot {
            position: [x, 0., 0.],
            inverse_range_squared: 0.04,
            toward_light: [angle.sin(), 0., angle.cos()],
            cone_scale: 10.,
            cone_offset: -9.,
            outer_cos,
        };
        lamp.source = spot(0., 0., 0.9);
        let mut next = lamp;
        next.source = spot(0.055, 0.012, 0.9);
        assert_eq!(change(lamp, next), LightHistory::Reuse);
        next.source = spot(0.05, 0.07, 0.9);
        assert_eq!(change(lamp, next), LightHistory::Refresh);
        let scene = |lights| RasterLighting {
            lights,
            ..Default::default()
        };
        let original = scene(vec![lamp, lamp]);
        assert_eq!(
            original.history_for(&scene(vec![next, lamp])),
            LightHistory::Refresh
        );
        let mut replaced = lamp;
        replaced.node_rank += 1;
        assert_eq!(
            original.history_for(&scene(vec![next, replaced])),
            LightHistory::Cut
        );
        for source in [spot(0., 0.3, 0.9), spot(1., 0., 0.9), spot(0., 0., 0.95)] {
            next.source = source;
            assert_eq!(change(lamp, next), LightHistory::Cut);
        }
        lamp.source = spot(0., 0., 0.999);
        next.source = spot(0., 0.02, 0.999);
        assert_eq!(change(lamp, next), LightHistory::Cut);
        next = lamp;
        next.radiance = [25.; 3];
        assert_eq!(change(lamp, next), LightHistory::Cut);
    }
}
