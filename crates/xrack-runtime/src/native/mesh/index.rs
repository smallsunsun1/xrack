//! Static BVH over walkable triangles. Indices always refer to the original
//! face order, including when the median partition reorders equally sized faces.
use super::*;
const LEAF: usize = 8;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub low: Point3D,
    pub high: Point3D,
}
impl Bounds {
    pub fn around(p: Point3D, r: f64) -> Self {
        Self {
            low: Point3D::new(p.x - r, p.y - r, p.z - r),
            high: Point3D::new(p.x + r, p.y + r, p.z + r),
        }
    }
    pub fn of(f: &MeshFace3D) -> Self {
        Self {
            low: f.lower,
            high: f.upper,
        }
    }
    fn union(self, b: Self) -> Self {
        let (a, c) = (self.low, self.high);
        Self {
            low: Point3D::new(a.x.min(b.low.x), a.y.min(b.low.y), a.z.min(b.low.z)),
            high: Point3D::new(c.x.max(b.high.x), c.y.max(b.high.y), c.z.max(b.high.z)),
        }
    }
    fn overlaps(self, b: Self) -> bool {
        self.low.x <= b.high.x
            && self.high.x >= b.low.x
            && self.low.y <= b.high.y
            && self.high.y >= b.low.y
            && self.low.z <= b.high.z
            && self.high.z >= b.low.z
    }
}
struct Branch {
    bounds: Bounds,
    range: std::ops::Range<usize>,
    children: Option<[usize; 2]>,
}

#[derive(Default)]
pub(super) struct Index {
    faces: Vec<usize>,
    tree: Vec<Branch>,
}

impl Index {
    pub fn build(faces: &[MeshFace3D], nodes: &[Point3D]) -> Self {
        let mut ids = faces
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.walkable.then_some(i))
            .collect::<Vec<_>>();
        let mut tree = Vec::new();
        if !ids.is_empty() {
            split(&mut tree, faces, nodes, &mut ids, 0);
        }
        Self { faces: ids, tree }
    }
    pub fn len(&self) -> usize {
        self.faces.len()
    }
    pub fn visit(&self, faces: &[MeshFace3D], query: Bounds, mut visit: impl FnMut(usize)) {
        if !self.tree.is_empty() {
            self.query(0, faces, query, &mut visit);
        }
    }
    fn query(&self, i: usize, faces: &[MeshFace3D], query: Bounds, visit: &mut impl FnMut(usize)) {
        let branch = &self.tree[i];
        if !branch.bounds.overlaps(query) {
            return;
        }
        if let Some(children) = branch.children {
            for child in children {
                self.query(child, faces, query, visit);
            }
        } else {
            for &face in &self.faces[branch.range.clone()] {
                if Bounds::of(&faces[face]).overlaps(query) {
                    visit(face);
                }
            }
        }
    }
}

fn split(
    tree: &mut Vec<Branch>,
    faces: &[MeshFace3D],
    nodes: &[Point3D],
    ids: &mut [usize],
    base: usize,
) -> usize {
    let bounds = ids
        .iter()
        .skip(1)
        .fold(Bounds::of(&faces[ids[0]]), |a, &i| {
            a.union(Bounds::of(&faces[i]))
        });
    let index = tree.len();
    tree.push(Branch {
        bounds,
        range: base..base + ids.len(),
        children: None,
    });
    if ids.len() > LEAF {
        let span = diff(bounds.high, bounds.low);
        let axis = |p: Point3D| {
            if span.x >= span.y && span.x >= span.z {
                p.x
            } else if span.z >= span.y {
                p.z
            } else {
                p.y
            }
        };
        let mid = ids.len() / 2;
        ids.select_nth_unstable_by(mid, |&a, &b| {
            axis(nodes[a]).total_cmp(&axis(nodes[b])).then(a.cmp(&b))
        });
        let (left, right) = ids.split_at_mut(mid);
        let l = split(tree, faces, nodes, left, base);
        let r = split(tree, faces, nodes, right, base + mid);
        tree[index].children = Some([l, r]);
    }
    index
}
