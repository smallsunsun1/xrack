//! Surface-area splits for static bottom-level compute BVHs.
//! Weight each child by area × face count. Bin all three axes so a
//! long triangle cannot force the split across two overlapping clusters.

use super::{Bounded, Bounds};

const BINS: usize = 8;

#[derive(Clone, Copy)]
struct Group {
    bounds: Bounds,
    count: usize,
}

impl Group {
    fn empty() -> Self {
        Self {
            bounds: Bounds::empty(),
            count: 0,
        }
    }

    fn include(&mut self, bounds: Bounds, count: usize) {
        if count != 0 {
            self.bounds.add(bounds.lo);
            self.bounds.add(bounds.hi);
            self.count += count;
        }
    }

    fn cost(self) -> f32 {
        let [x, y, z] = [0, 1, 2].map(|i| self.bounds.hi[i] - self.bounds.lo[i]);
        (x * (y + z) + y * z) * self.count as f32
    }
}

#[derive(Clone, Copy)]
struct Axis {
    index: usize,
    low: f32,
    scale: f32,
}

impl Axis {
    fn bin(self, b: Bounds) -> usize {
        (((b.center(self.index) - self.low) * self.scale) as usize).min(BINS - 1)
    }
}

pub(super) fn split<T: Bounded>(items: &mut [T], parent: Bounds) -> Option<usize> {
    if items.len() < 6 {
        return None;
    }
    // Bound recursion on outlier-heavy meshes. At least two faces in
    // each leaf also keep the node count below the triangle count.
    let minimum = items.len().div_ceil(8).max(2);
    let mut best = f32::INFINITY;
    let mut plane = None;
    for index in 0..3 {
        let low = parent.lo[index];
        let scale = BINS as f32 / (parent.hi[index] - low);
        if !scale.is_finite() || scale <= 0. {
            continue;
        }
        let axis = Axis { index, low, scale };
        let mut bins = [Group::empty(); BINS];
        for item in items.iter() {
            let bounds = item.bounds();
            bins[axis.bin(bounds)].include(bounds, 1);
        }
        let mut left_cost = [f32::INFINITY; BINS - 1];
        let mut left = Group::empty();
        for (cost, b) in left_cost.iter_mut().zip(&bins) {
            left.include(b.bounds, b.count);
            if b.count != 0 && (minimum..=items.len() - minimum).contains(&left.count) {
                *cost = left.cost();
            }
        }
        let mut right = Group::empty();
        for (i, b) in bins[1..].iter().enumerate().rev() {
            right.include(b.bounds, b.count);
            if right.count < minimum {
                continue;
            }
            let cost = left_cost[i] + right.cost();
            if cost < best {
                best = cost;
                plane = Some((axis, i));
            }
        }
    }
    let (axis, boundary) = plane?;
    let mut middle = 0;
    for i in 0..items.len() {
        if axis.bin(items[i].bounds()) <= boundary {
            items.swap(i, middle);
            middle += 1;
        }
    }
    debug_assert!((minimum..=items.len() - minimum).contains(&middle));
    Some(middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(i: usize, x: f32) -> (usize, Bounds) {
        (
            i,
            Bounds {
                lo: [x, -10., -1.],
                hi: [x + 0.2, 10., 1.],
            },
        )
    }
    fn partition(items: &mut [(usize, Bounds)]) -> Option<usize> {
        let mut parent = Group::empty();
        for (_, bounds) in items.iter() {
            parent.include(*bounds, 1);
        }
        split(items, parent.bounds)
    }

    #[test]
    fn unequal_clusters_split_on_their_separating_plane() {
        let mut data: Vec<_> = (0..64)
            .map(|i| panel(i, if i % 4 == 0 { 4. } else { -4. }))
            .collect();
        let mid = partition(&mut data).unwrap();
        assert_eq!(mid, 48);
        assert!(data[..mid].iter().all(|(_, b)| b.hi[0] < 0.));
        assert!(data[mid..].iter().all(|(_, b)| b.lo[0] > 0.));
        data.sort_unstable_by_key(|v| v.0);
        assert!(data.iter().enumerate().all(|(i, v)| v.0 == i));
    }

    #[test]
    fn coincident_centers_and_lone_outliers_fall_back_to_median() {
        let mut data = vec![panel(0, 0.); 128];
        assert!(partition(&mut data).is_none());
        data[127] = panel(1, 1e6);
        assert!(partition(&mut data).is_none());
        let flat = Bounds {
            lo: [1., 2., 3.],
            hi: [1., 2., 3.],
        };
        assert!(split(&mut [(0, flat); 8], flat).is_none());
    }
    #[test]
    fn static_mesh_reordering_and_refits_preserve_face_identity_and_tree_limits() {
        use super::super::{Hierarchy, Split};
        for count in [128usize, 129, 254, 511, 3333] {
            let input = (0..count)
                .map(|id| {
                    let x = ((id * 37) % 101) as f32;
                    let z = ((id * 19) % 47) as f32;
                    (
                        id,
                        Bounds {
                            lo: [x, -1., z],
                            hi: [x + 1., 1., z + 0.45],
                        },
                    )
                })
                .collect::<Vec<_>>();
            let mut data = input.clone();
            let mut hierarchy = Hierarchy::default();
            assert!(!hierarchy.arrange(&mut data, true, None, Split::SurfaceArea));
            assert!(hierarchy.nodes.len() < count);
            assert_eq!(hierarchy.nodes[0].start as usize, hierarchy.nodes.len());
            let mut seen = 0;
            for (i, node) in hierarchy.nodes.iter().enumerate() {
                if node.count == 0 {
                    assert!((i + 2..=hierarchy.nodes.len()).contains(&(node.start as usize)));
                    continue;
                }
                assert!((2..=3).contains(&node.count));
                assert_eq!(node.start as usize, seen);
                for (slot, item) in data.iter().enumerate().skip(seen).take(node.count as usize) {
                    assert_eq!(input[hierarchy.order[slot]], *item);
                    for axis in 0..3 {
                        assert!(
                            node.bounds.lo[axis] <= item.1.lo[axis]
                                && node.bounds.hi[axis] >= item.1.hi[axis]
                        );
                    }
                }
                seen += node.count as usize;
            }
            assert_eq!(seen, count);
            let mut moved = input.clone();
            moved[0].1.lo[0] = -100.;
            let order = hierarchy.order.clone();
            assert!(hierarchy.arrange(&mut moved, true, Some(&input), Split::SurfaceArea));
            assert_eq!(hierarchy.order, order);
            assert_eq!(hierarchy.nodes[0].bounds.lo[0], -100.);
        }
    }
}
