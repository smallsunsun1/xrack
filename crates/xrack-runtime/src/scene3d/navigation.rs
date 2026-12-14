use std::{cmp::Ordering, collections::BinaryHeap};

use crate::{Point3D, VecModel};

#[doc(hidden)]
pub struct NavigationEdge3D {
    pub from: i64,
    pub to: i64,
    pub enabled: bool,
    pub two_way: bool,
    pub penalty: f64,
}

#[derive(Clone, Copy)]
struct Visit {
    node: usize,
    cost: f64,
}

impl Ord for Visit {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.node.cmp(&self.node))
    }
}

impl PartialOrd for Visit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Visit {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Visit {}

/// Compute the minimum distance-plus-penalty route through authored links.
#[doc(hidden)]
pub fn find_navigation_path(
    points: impl IntoIterator<Item = Option<Point3D>>,
    links: impl IntoIterator<Item = NavigationEdge3D>,
    start: i64,
    goal: i64,
) -> VecModel<i64> {
    let nodes = navigation_nodes(points);
    let (Some((start, _)), Some((goal, _))) = (node(&nodes, start), node(&nodes, goal)) else {
        return VecModel::default();
    };
    if start == goal {
        return vec![start as i64].into();
    }
    let graph = navigation_graph(&nodes, links);
    let (costs, from) = visit_routes(graph.len(), start, Some(goal), |i| graph[i].iter().copied());
    path_to(&costs, &from, start, goal)
        .into_iter()
        .map(|id| id as i64)
        .collect::<Vec<_>>()
        .into()
}

pub(crate) fn path_to(costs: &[f64], from: &[usize], start: usize, goal: usize) -> Vec<usize> {
    if !costs[goal].is_finite() {
        return Vec::new();
    }
    let mut path = vec![goal];
    let mut cursor = goal;
    while cursor != start {
        cursor = from[cursor];
        path.push(cursor);
    }
    path.reverse();
    path
}

/// Select the nearest point reachable from the start through authored links.
#[doc(hidden)]
pub fn nearest_reachable_navigation_point(
    points: impl IntoIterator<Item = Option<Point3D>>,
    links: impl IntoIterator<Item = NavigationEdge3D>,
    start: i64,
    target: Point3D,
    max_distance: f64,
) -> i64 {
    if !finite_point(&target) || !max_distance.is_finite() || max_distance < 0.0 {
        return -1;
    }
    let nodes = navigation_nodes(points);
    let Some((start, _)) = node(&nodes, start) else {
        return -1;
    };
    let graph = navigation_graph(&nodes, links);
    let (costs, _) = visit_routes(graph.len(), start, None, |i| graph[i].iter().copied());
    nodes
        .into_iter()
        .zip(costs)
        .enumerate()
        .filter_map(|(index, (point, cost))| {
            let separation = distance(point?, target);
            (cost.is_finite() && separation <= max_distance).then_some((index, separation))
        })
        .min_by(|(a, a_distance), (b, b_distance)| {
            a_distance.total_cmp(b_distance).then_with(|| a.cmp(b))
        })
        .map_or(-1, |(index, _)| index as i64)
}

fn finite_point(point: &Point3D) -> bool {
    [point.x, point.y, point.z].into_iter().all(f64::is_finite)
}

fn distance(a: Point3D, b: Point3D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z)
}

fn navigation_nodes(points: impl IntoIterator<Item = Option<Point3D>>) -> Vec<Option<Point3D>> {
    points
        .into_iter()
        .map(|point| point.filter(finite_point))
        .collect()
}

fn node(nodes: &[Option<Point3D>], index: i64) -> Option<(usize, Point3D)> {
    let index = usize::try_from(index).ok()?;
    nodes.get(index)?.map(|point| (index, point))
}

fn navigation_graph(
    nodes: &[Option<Point3D>],
    links: impl IntoIterator<Item = NavigationEdge3D>,
) -> Vec<Vec<(usize, f64)>> {
    let mut graph = vec![Vec::new(); nodes.len()];
    for link in links {
        if !link.enabled || !link.penalty.is_finite() || link.penalty < 0.0 || link.from == link.to
        {
            continue;
        }
        let (Some((from, a)), Some((to, b))) = (node(nodes, link.from), node(nodes, link.to))
        else {
            continue;
        };
        let cost = distance(a, b) + link.penalty;
        if cost.is_finite() {
            graph[from].push((to, cost));
            if link.two_way {
                graph[to].push((from, cost));
            }
        }
    }
    graph
}

// Row iteration lets a baked mesh filter obstacles and add query endpoints
// while using exactly the same shortest-path and tie-breaking policy.
pub(crate) fn visit_routes<I: IntoIterator<Item = (usize, f64)>>(
    count: usize,
    start: usize,
    goal: Option<usize>,
    outgoing: impl Fn(usize) -> I,
) -> (Vec<f64>, Vec<usize>) {
    let mut pending = BinaryHeap::from([Visit {
        node: start,
        cost: 0.0,
    }]);
    let mut best = vec![f64::INFINITY; count];
    let mut from = vec![start; count];
    best[start] = 0.0;
    while let Some(Visit { node, cost }) = pending.pop() {
        if cost > best[node] {
            continue;
        }
        if Some(node) == goal {
            break;
        }
        for (next, weight) in outgoing(node) {
            let cost = cost + weight;
            if cost < best[next] {
                from[next] = node;
                best[next] = cost;
                pending.push(Visit { node: next, cost });
            }
        }
    }
    (best, from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(from: i64, to: i64, penalty: f64, two_way: bool) -> NavigationEdge3D {
        NavigationEdge3D {
            from,
            to,
            enabled: true,
            two_way,
            penalty,
        }
    }

    #[test]
    fn routes_respect_height_penalties_and_direction() {
        let points = [
            Some(Point3D::new(0.0, 0.0, 0.0)),
            Some(Point3D::new(2.0, 0.0, 0.0)),
            Some(Point3D::new(2.0, 3.0, 0.0)),
            Some(Point3D::new(4.0, 0.0, 0.0)),
        ];
        let links = || {
            [
                link(0, 1, 6.0, false),
                link(1, 3, 0.0, true),
                link(0, 2, 0.0, false),
                link(2, 3, 0.0, true),
            ]
        };
        assert_eq!(
            find_navigation_path(points, links(), 0, 3).snapshot(),
            [0, 2, 3]
        );
        assert!(find_navigation_path(points, links(), 3, 0).is_empty());
        assert_eq!(find_navigation_path(points, links(), 3, 3).snapshot(), [3]);
        assert!(find_navigation_path(points, links(), -1, 3).is_empty());
    }

    #[test]
    fn equal_routes_are_stable_and_invalid_links_are_ignored() {
        let points = [
            Some(Point3D::new(0.0, 0.0, 0.0)),
            Some(Point3D::new(1.0, 1.0, 0.0)),
            Some(Point3D::new(1.0, -1.0, 0.0)),
            Some(Point3D::new(2.0, 0.0, 0.0)),
            Some(Point3D::new(f64::NAN, 0.0, 0.0)),
        ];
        let disabled = NavigationEdge3D {
            enabled: false,
            ..link(0, 3, 0.0, true)
        };
        let links = [
            link(0, 2, 0.0, true),
            link(2, 3, 0.0, true),
            link(0, 1, 0.0, true),
            link(1, 3, 0.0, true),
            link(0, 3, f64::NAN, true),
            link(0, 3, -1.0, true),
            link(0, 4, 0.0, true),
            link(0, 99, 0.0, true),
            disabled,
        ];
        assert_eq!(
            find_navigation_path(points, links, 0, 3).snapshot(),
            [0, 1, 3]
        );
    }

    #[test]
    fn projection_respects_direction_limits_and_equal_distances() {
        let target = Point3D::new(3.0, 0.0, 0.0);
        let points = [
            Some(Point3D::default()),
            Some(Point3D::new(2.0, 1.0, 0.0)),
            Some(Point3D::new(2.0, -1.0, 0.0)),
            Some(target),
        ];
        let links = || {
            [
                link(0, 1, 3.0, false),
                link(0, 2, 0.0, false),
                link(3, 2, 0.0, false),
            ]
        };
        assert_eq!(
            nearest_reachable_navigation_point(points, links(), 0, target, 2.0),
            1
        );
        assert_eq!(
            nearest_reachable_navigation_point(points, links(), 0, target, 1.0),
            -1
        );
        assert_eq!(
            nearest_reachable_navigation_point(points, links(), 3, Point3D::default(), 3.0),
            2
        );
        assert_eq!(
            nearest_reachable_navigation_point(points, links(), 3, target, 0.0),
            3
        );
    }
}
