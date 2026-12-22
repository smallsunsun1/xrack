//! Continuous XZ motion on the same surfaces and clearance as point orders.
use super::Point;
use crate::{activity::InputActions, map::WorldMap};
use std::time::Duration;
use xrack_ecs::{Component, Reflect};

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
pub struct TopDownController {
    #[inspect(label = "Speed cm/s", min = 1, max = 10000)]
    pub speed: u16,
    #[inspect(label = "Footprint radius cm", min = 0, max = 1000)]
    pub radius: u16,
    pub enabled: bool,
    /// Last resolved fixed-step motion, excluded from authored data.
    #[ecs(skip)]
    pub motion: StepMotion,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepMotion {
    pub velocity: Point,
    pub first_hit: Option<super::GroundHit>,
    pub collisions: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideCollision {
    pub actor: xrack_ecs::Entity,
    pub hit: super::GroundHit,
}
impl Default for TopDownController {
    fn default() -> Self {
        Self {
            speed: 500,
            radius: 24,
            enabled: true,
            motion: StepMotion::default(),
        }
    }
}
impl TopDownController {
    pub fn clearance(&self) -> f64 {
        f64::from(self.radius) * 0.01
    }
    /// Return a requested displacement. No input leaves an existing point
    /// order in control. A nonzero request takes over even at a wall.
    pub fn movement(&self, input: &InputActions, step: Duration) -> Option<Point> {
        let axis = input.pending_movement();
        if !self.enabled || axis == [0., 0.] || step.is_zero() {
            return None;
        }
        let distance = f64::from(self.speed) * 0.01 * step.as_secs_f64();
        Some(axis.map(|v| v * distance))
    }

    /// Approach an already validated waypoint at the same speed as a stick
    /// at full deflection. Land exactly on the target on the last tick.
    pub fn approach(&self, start: Point, target: Point, step: Duration) -> Point {
        let delta = [target[0] - start[0], target[1] - start[1]];
        let distance = delta[0].hypot(delta[1]);
        let travel = f64::from(self.speed) * 0.01 * step.as_secs_f64();
        if distance <= travel {
            return target;
        }
        std::array::from_fn(|i| start[i] + delta[i] * travel / distance)
    }
}

impl WorldMap {
    /// Sweep a circular footprint against terrain and map edges. For
    /// solids, contact normals and slide collisions, use GroundAgent.
    pub fn ground_slide(&self, start: Point, delta: Point, radius: f64) -> Option<Point> {
        super::GroundAgent::terrain(self, start, delta, radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::{Surface, Terrain, TileBrush};
    #[test]
    fn top_down_slide_cannot_tunnel_and_keeps_wall_tangent() {
        let mut map = WorldMap::new([36, 24], [16; 2]).unwrap();
        let mut t = Terrain::sample([9, 8], 50, |_| 0, |_| Surface::Grass).unwrap();
        t.paint_tiles(&[[4, 0], [4, 7]], Surface::Water, TileBrush::Rectangle)
            .unwrap();
        map.scene.terrain = Some(t);
        let hit = map.ground_slide([-8., -4.], [23., 9.], 0.25).unwrap();
        assert!(hit[0] < -2.25 && hit[0] > -2.251, "{hit:?}");
        assert_eq!(hit[1], 5.);
        assert!(map.ground_slide([0., 0.], [10., 0.], 0.).is_none());
        assert_eq!(map.ground_slide(hit, [-30., 0.], 0.25), Some([-17.75, 5.]));
        let t = map.scene.terrain.as_mut().unwrap();
        t.paint_tiles(&[[4, 3]], Surface::Bridge, TileBrush::Rectangle)
            .unwrap();
        assert_eq!(
            map.ground_slide([-10., -1.5], [22., 0.], 1.),
            Some([12., -1.5])
        );
        let stop = map.ground_slide([-10., -1.5], [22., 0.], 1.6).unwrap()[0];
        // The circle touches the two entrance corners, 1.5 m off its axis.
        let expected = -2. - (1.6_f64.powi(2) - 1.5_f64.powi(2)).sqrt();
        assert!((stop - expected).abs() < 0.0001, "{stop} != {expected}");
    }
    #[test]
    fn no_input_preserves_an_order_and_clamped_motion_obeys_the_same_bounds() {
        let map = WorldMap::new([36, 24], [16; 2]).unwrap();
        let controller = TopDownController::default();
        let mut input = InputActions::default();
        let dt = Duration::from_millis(20);
        assert!(controller.movement(&input, dt).is_none());
        input.key("w", true);
        let delta = controller.movement(&input, dt).unwrap();
        assert_eq!(delta, [0., -0.1]);
        let next = map
            .ground_slide([0., -11.7], delta, controller.clearance())
            .unwrap();
        assert!((next[1] + 11.76).abs() < 1e-6);
        assert!(!input.just_pressed("up"));
        assert_ne!(input.consume().pressed, 0);
        input.release_all();
        assert!(controller.movement(&input, dt).is_none());
        for (p, d, r) in [
            ([0., 0.], [f64::NAN, 0.], 0.),
            ([0., 0.], [0., 0.], -1.),
            ([18., 0.], [0., 0.], 1.),
        ] {
            assert!(map.ground_slide(p, d, r).is_none());
        }
    }
}
