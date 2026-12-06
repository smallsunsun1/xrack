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
    let nodes: Vec<_> = points
        .into_iter()
        .map(|point| {
            point.filter(|point| [point.x, point.y, point.z].into_iter().all(f64::is_finite))
        })
        .collect();
    let node = |index| {
        let index = usize::try_from(index).ok()?;
        nodes
            .get(index)
            .copied()
            .flatten()
            .map(|point| (index, point))
    };
    let (Some((start, _)), Some((goal, _))) = (node(start), node(goal)) else {
        return VecModel::default();
    };
    if start == goal {
        return vec![start as i64].into();
    }
    let mut graph = vec![Vec::new(); nodes.len()];
    for link in links {
        if !link.enabled || !link.penalty.is_finite() || link.penalty < 0.0 || link.from == link.to
        {
            continue;
        }
        let (Some((from, a)), Some((to, b))) = (node(link.from), node(link.to)) else {
            continue;
        };
        let distance = (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z);
        let cost = distance + link.penalty;
        if cost.is_finite() {
            graph[from].push((to, cost));
            if link.two_way {
                graph[to].push((from, cost));
            }
        }
    }
    shortest_path(&graph, start, goal).into()
}

fn shortest_path(graph: &[Vec<(usize, f64)>], start: usize, goal: usize) -> Vec<i64> {
    let mut pending = BinaryHeap::from([Visit {
        node: start,
        cost: 0.0,
    }]);
    let mut best = vec![f64::INFINITY; graph.len()];
    let mut from = vec![start; graph.len()];
    best[start] = 0.0;
    while let Some(Visit { node, cost }) = pending.pop() {
        if cost > best[node] {
            continue;
        }
        if node == goal {
            let mut path = vec![goal as i64];
            let mut cursor = goal;
            while cursor != start {
                cursor = from[cursor];
                path.push(cursor as i64);
            }
            path.reverse();
            return path;
        }
        for &(next, weight) in &graph[node] {
            let cost = cost + weight;
            if cost < best[next] {
                from[next] = node;
                best[next] = cost;
                pending.push(Visit { node: next, cost });
            }
        }
    }
    Vec::new()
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
}
