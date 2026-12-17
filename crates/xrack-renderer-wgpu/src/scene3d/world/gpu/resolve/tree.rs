//! Flat pre-order AABB tree. The GPU skips entire subtrees with one load.
//! Topology stays stable for sparse edits; only affected ancestors are refit.
use super::{Triangle, floats, words};
use std::collections::BTreeSet;

const NONE: u32 = u32::MAX;
#[derive(Clone, Copy)]
struct Node {
    low: [f32; 3],
    high: [f32; 3],
    next: u32,
    face: u32,
    parent: u32,
}
impl Node {
    fn leaf(f: &Triangle, id: u32, parent: u32, next: u32) -> Self {
        let [a, b, c] = f.points;
        Self {
            low: std::array::from_fn(|i| a[i].min(b[i]).min(c[i])),
            high: std::array::from_fn(|i| a[i].max(b[i]).max(c[i])),
            face: id,
            parent,
            next,
        }
    }
    fn merge(a: Self, b: Self, parent: u32) -> Self {
        Self {
            low: std::array::from_fn(|i| a.low[i].min(b.low[i])),
            high: std::array::from_fn(|i| a.high[i].max(b.high[i])),
            face: NONE,
            parent,
            next: b.next,
        }
    }
}
pub(super) struct Tree {
    nodes: Vec<Node>,
    leaves: Vec<u32>,
}
impl Tree {
    pub fn new(faces: &[Triangle]) -> Self {
        let mut tree = Self {
            nodes: Vec::with_capacity(2 * faces.len()),
            leaves: vec![0; faces.len()],
        };
        let mut order: Vec<_> = (0..faces.len()).collect();
        tree.branch(faces, &mut order, NONE);
        tree
    }
    fn branch(&mut self, faces: &[Triangle], order: &mut [usize], parent: u32) -> Node {
        let start = self.nodes.len() as u32;
        let id = order[0];
        let first = Node::leaf(&faces[id], id as u32, parent, start + 1);
        self.nodes.push(first);
        if order.len() == 1 {
            self.leaves[id] = start;
            return first;
        }
        let bounds = order.iter().skip(1).fold(first, |a, &i| {
            Node::merge(a, Node::leaf(&faces[i], i as u32, parent, 0), parent)
        });
        let mut axis = 0;
        for k in 1..3 {
            if bounds.high[k] - bounds.low[k] > bounds.high[axis] - bounds.low[axis] {
                axis = k;
            }
        }
        let middle = order.len() / 2;
        order.select_nth_unstable_by(middle, |&a, &b| {
            let centroid = |i: usize| faces[i].points.iter().map(|p| p[axis] as f64).sum::<f64>();
            centroid(a).total_cmp(&centroid(b)).then(a.cmp(&b))
        });
        let (left, right) = order.split_at_mut(middle);
        let a = self.branch(faces, left, start);
        let b = self.branch(faces, right, start);
        let root = Node::merge(a, b, parent);
        self.nodes[start as usize] = root;
        root
    }
    pub fn refit(&mut self, faces: &[Triangle], ids: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut dirty = BTreeSet::new();
        for i in ids {
            let mut k = self.leaves[i];
            while k != NONE && dirty.insert(k as usize) {
                k = self.nodes[k as usize].parent;
            }
        }
        for &i in dirty.iter().rev() {
            let n = self.nodes[i];
            self.nodes[i] = if n.face == NONE {
                let a = self.nodes[i + 1];
                Node::merge(a, self.nodes[a.next as usize], n.parent)
            } else {
                Node::leaf(&faces[n.face as usize], n.face, n.parent, n.next)
            };
        }
        dirty.into_iter().collect()
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn write(&self, out: &mut Vec<u8>, i: usize) {
        let n = self.nodes[i];
        floats(out, n.low);
        words(out, [n.next]);
        floats(out, n.high);
        words(out, [n.face]);
    }
}
