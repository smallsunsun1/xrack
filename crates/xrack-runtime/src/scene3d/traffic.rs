//! Time reservations on spatial links. All actors share the same slot clock.
use nalgebra::Vector3;

use super::NavigationEdge3D;
use crate::{
    Point3D, VecModel,
    scene::traffic::{Conflict, TrafficLimits},
};

const MAX_POINTS: usize = 65_536;
const MAX_LINKS: usize = 262_144;

fn gap(a: Vector3<f64>, b: Vector3<f64>) -> f64 {
    let d = a - b;
    d.x.hypot(d.y).hypot(d.z)
}

fn endpoints(ids: &[i64], points: &[Vector3<f64>], spacing: f64) -> Option<Vec<usize>> {
    let mut indices = Vec::with_capacity(ids.len());
    for &id in ids {
        let index = usize::try_from(id).ok()?;
        let point = *points.get(index)?;
        if indices
            .iter()
            .any(|&previous| gap(points[previous], point) < spacing)
        {
            return None;
        }
        indices.push(index);
    }
    Some(indices)
}

// For constant-speed links, relative motion is a single line segment.
// Comparing its closest point to the origin also handles one waiting actor.
fn conflict(
    points: &[Vector3<f64>],
    spacing: f64,
    a: [usize; 2],
    b: [usize; 2],
) -> Option<Conflict> {
    let end = points[a[1]] - points[b[1]];
    if end.x.hypot(end.y).hypot(end.z) < spacing {
        return Some(Conflict::Arrival);
    }
    let start = points[a[0]] - points[b[0]];
    let velocity = end - start;
    let length = velocity.x.hypot(velocity.y).hypot(velocity.z);
    if length == 0.0 {
        return None;
    }
    let direction = velocity / length;
    let projection = -start.dot(&direction);
    if projection <= 0.0 || projection >= length {
        return None;
    }
    let nearest = start + direction * projection;
    (nearest.x.hypot(nearest.y).hypot(nearest.z) < spacing).then_some(Conflict::Traversal)
}

/// Each link or wait takes one slot. Returns the same status and actor-major
/// table as plan_tile_traffic. Penalties do not change a link's duration.
#[doc(hidden)]
pub fn plan_navigation_traffic(
    points: impl IntoIterator<Item = Option<Point3D>>,
    links: impl IntoIterator<Item = NavigationEdge3D>,
    starts: &[i64],
    goals: &[i64],
    spacing: f64,
    [horizon, budget]: [i64; 2],
) -> VecModel<i64> {
    let prepare = || {
        let limits = TrafficLimits::new(horizon, budget)?;
        if !(1..=16).contains(&starts.len())
            || starts.len() != goals.len()
            || !spacing.is_finite()
            || spacing <= 0.0
        {
            return None;
        }
        let mut nodes = Vec::new();
        for point in points {
            let p = point?;
            let pos = Vector3::new(p.x, p.y, p.z);
            // Leave headroom for relative velocities and dot products.
            if nodes.len() == MAX_POINTS || !pos.iter().all(|v| v.abs() <= f64::MAX / 16.0) {
                return None;
            }
            nodes.push(pos);
        }
        let starts = endpoints(starts, &nodes, spacing)?;
        let goals = endpoints(goals, &nodes, spacing)?;
        let mut adjacent = vec![Vec::new(); nodes.len()];
        let mut directed = false;
        for (index, link) in links.into_iter().enumerate() {
            if index == MAX_LINKS {
                return None;
            }
            if !link.enabled {
                continue;
            }
            let a = usize::try_from(link.from).ok()?;
            let b = usize::try_from(link.to).ok()?;
            if a >= nodes.len()
                || b >= nodes.len()
                || a == b
                || !link.penalty.is_finite()
                || link.penalty < 0.0
            {
                return None;
            }
            adjacent[a].push(b);
            if link.two_way {
                adjacent[b].push(a);
            } else {
                directed = true;
            }
        }
        for edges in &mut adjacent {
            edges.sort_unstable();
            edges.dedup();
        }
        Some((limits, nodes, adjacent, directed, starts, goals))
    };
    let Some((limits, nodes, adjacent, directed, starts, goals)) = prepare() else {
        return vec![-2].into();
    };
    limits.plan(adjacent, directed, &starts, goals, |a, b| {
        conflict(&nodes, spacing, a, b)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_TRAFFIC_BUDGET;

    fn link(from: i64, to: i64) -> NavigationEdge3D {
        NavigationEdge3D {
            from,
            to,
            two_way: true,
            enabled: true,
            penalty: 0.,
        }
    }

    fn query(
        points: &[[f64; 3]],
        links: Vec<NavigationEdge3D>,
        starts: &[i64],
        goals: &[i64],
        spacing: f64,
        horizon: i64,
    ) -> Vec<i64> {
        plan_navigation_traffic(
            points.iter().map(|&[x, y, z]| Some(Point3D::new(x, y, z))),
            links,
            starts,
            goals,
            spacing,
            [horizon, DEFAULT_TRAFFIC_BUDGET],
        )
        .snapshot()
    }

    #[test]
    fn intersecting_links_wait_but_stacked_links_can_run_together() {
        let crossing = |height, slots| {
            query(
                &[
                    [-1., 0., 0.],
                    [1., 0., 0.],
                    [0., height, -1.],
                    [0., height, 1.],
                ],
                vec![link(0, 1), link(2, 3)],
                &[0, 2],
                &[1, 3],
                0.5,
                slots,
            )
        };
        assert_eq!(crossing(0., 1), [0]);
        assert_eq!(crossing(0.49, 1), [0]);
        assert_eq!(crossing(0.5, 1), [1, 0, 1, 2, 3]);
        let route = crossing(0., 2);
        assert_eq!(route.len(), 7);
        assert_ne!(route[2] == 1, route[5] == 3);
        assert_eq!([route[3], route[6]], [1, 3]);
    }

    #[test]
    fn directed_costs_are_measured_backwards_and_disabled_links_block_passage() {
        let points = [[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]];
        let edges = || {
            vec![
                NavigationEdge3D {
                    two_way: false,
                    ..link(0, 1)
                },
                link(1, 2),
            ]
        };
        assert_eq!(query(&points, edges(), &[0], &[2], 0.4, 2), [1, 0, 1, 2]);
        assert_eq!(query(&points, edges(), &[2], &[0], 0.4, 4), [0]);
        assert_eq!(
            query(
                &points,
                vec![
                    link(0, 1),
                    NavigationEdge3D {
                        enabled: false,
                        ..link(1, 2)
                    }
                ],
                &[0],
                &[2],
                0.4,
                4
            ),
            [0]
        );
        assert_eq!(query(&points, edges(), &[0, 0], &[1, 2], 0.4, 4), [-2]);
        assert_eq!(query(&points, edges(), &[0, 2], &[1, 2], 1.1, 4), [-2]);
        assert_eq!(query(&points, edges(), &[0], &[2], f64::NAN, 4), [-2]);
        assert_eq!(query(&points, vec![link(-1, 0)], &[0], &[2], 0.4, 4), [-2]);
    }

    #[test]
    fn sweeping_past_a_parked_actor_requires_a_real_siding() {
        let points = [[-1., 0., 0.], [1., 0., 0.], [0., 0., 0.], [0., 0., 1.]];
        assert_eq!(
            query(&points, vec![link(0, 1)], &[0, 2], &[1, 2], 0.5, 3),
            [0]
        );
        let result = query(
            &points,
            vec![link(0, 1), link(2, 3)],
            &[0, 2],
            &[1, 2],
            0.5,
            3,
        );
        assert_eq!(result[0], 1);
        assert!(result[5..].contains(&3));
        assert_eq!((result[4], result[8]), (1, 2));
    }
}
