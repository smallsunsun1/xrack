//! Dense children for ordinary controls, persistent pages for wide containers.
//! Mutating one shared slot detaches the root-to-leaf path only. The optional
//! contiguous view is materialized solely for APIs that require a slice.
use super::{Node, SceneFeature};
use std::{
    cell::OnceCell,
    fmt,
    ops::{Deref, Index, IndexMut, Range},
    rc::Rc,
};

const LEAF: usize = 32;
const BRANCH: usize = 16;
const WIDE: usize = LEAF * BRANCH;

#[derive(Clone)]
enum Storage {
    Dense(Vec<Node>),
    // Wrapper chains are common. Copying the path through one child
    // should not allocate a separate array at every ancestor.
    One([Node; 1]),
    Paged(Rc<Wide>),
}

struct Wide {
    len: usize,
    root: Page,
    linear: OnceCell<Vec<Node>>,
}

impl Clone for Wide {
    fn clone(&self) -> Self {
        Self {
            len: self.len,
            root: self.root.clone(),
            linear: OnceCell::new(),
        }
    }
}

#[derive(Clone)]
struct Page {
    frozen: bool,
    features: OnceCell<u32>,
    content: PageData,
}

#[derive(Clone)]
enum PageData {
    Leaf(Vec<Node>),
    Branch {
        stride: usize,
        children: Vec<Rc<Page>>,
    },
}

impl Page {
    fn build(
        nodes: &mut impl Iterator<Item = Node>,
        count: usize,
        span: usize,
        frozen: bool,
    ) -> Self {
        let content = if span == LEAF {
            PageData::Leaf(nodes.take(count).collect())
        } else {
            let stride = span / BRANCH;
            let children = (0..count.div_ceil(stride))
                .map(|i| {
                    Rc::new(Self::build(
                        nodes,
                        stride.min(count - i * stride),
                        stride,
                        frozen,
                    ))
                })
                .collect();
            PageData::Branch { stride, children }
        };
        Self {
            content,
            frozen,
            features: OnceCell::new(),
        }
    }

    fn capacity(&self) -> usize {
        match &self.content {
            PageData::Leaf(_) => LEAF,
            PageData::Branch { stride, .. } => stride.saturating_mul(BRANCH),
        }
    }

    // All pages except the rightmost path are full. Extending a published
    // snapshot touches that path only, even when the tree gains a level.
    fn append(&mut self, index: usize, child: Node, frozen: bool) {
        self.features.take();
        self.frozen &= frozen;
        match &mut self.content {
            PageData::Leaf(nodes) => nodes.push(child),
            PageData::Branch { stride, children } => {
                let page = index / *stride;
                if page == children.len() {
                    let next = Self::build(&mut std::iter::once(child), 1, *stride, frozen);
                    children.push(Rc::new(next));
                } else {
                    Rc::make_mut(&mut children[page]).append(index % *stride, child, frozen);
                }
            }
        }
    }

    fn truncate(&mut self, len: usize) {
        self.features.take();
        match &mut self.content {
            PageData::Leaf(nodes) => nodes.truncate(len),
            PageData::Branch { stride, children } => {
                children.truncate(len.div_ceil(*stride));
                let tail = len % *stride;
                if tail != 0
                    && let Some(last) = children.last_mut()
                {
                    Rc::make_mut(last).truncate(tail);
                }
            }
        }
    }

    fn leaf(&self, index: usize) -> &[Node] {
        match &self.content {
            PageData::Leaf(nodes) => nodes,
            PageData::Branch { stride, children } => children[index / stride].leaf(index % stride),
        }
    }

    fn slot_mut(&mut self, index: usize) -> &mut Node {
        self.frozen = false;
        self.features.take();
        match &mut self.content {
            PageData::Leaf(nodes) => &mut nodes[index],
            PageData::Branch { stride, children } => {
                Rc::make_mut(&mut children[index / *stride]).slot_mut(index % *stride)
            }
        }
    }

    fn features(&self) -> u32 {
        *self.features.get_or_init(|| match &self.content {
            PageData::Leaf(nodes) => nodes
                .iter()
                .fold(0, |mask, node| mask | node.scene_features()),
            PageData::Branch { children, .. } => {
                children.iter().fold(0, |mask, page| mask | page.features())
            }
        })
    }
    fn visit_feature_mut(
        &mut self,
        feature: SceneFeature,
        base: usize,
        visit: &mut impl FnMut(usize, &mut Node),
    ) {
        self.frozen = false;
        self.features.take();
        match &mut self.content {
            PageData::Leaf(nodes) => visit_nodes(nodes, feature, base, visit),
            PageData::Branch { stride, children } => {
                for (i, page) in children.iter_mut().enumerate() {
                    if page.features() & feature as u32 != 0 {
                        Rc::make_mut(page).visit_feature_mut(feature, base + i * *stride, visit);
                    }
                }
            }
        }
    }
    fn freeze(&mut self) {
        if self.frozen {
            return;
        }
        match &mut self.content {
            PageData::Leaf(nodes) => nodes.iter_mut().for_each(Node::freeze),
            PageData::Branch { children, .. } => {
                for child in children {
                    if !child.frozen {
                        Rc::make_mut(child).freeze();
                    }
                }
            }
        }
        self.frozen = true;
    }

    fn compare<'a, 'b>(
        &'a self,
        other: &'b Self,
        offset: usize,
        visit: &mut impl FnMut(usize, &'a [Node], &'b [Node]) -> bool,
    ) -> bool {
        match (&self.content, &other.content) {
            (PageData::Leaf(a), PageData::Leaf(b)) => visit(offset, a, b),
            (
                PageData::Branch {
                    stride,
                    children: a,
                },
                PageData::Branch {
                    stride: other_stride,
                    children: b,
                },
            ) if stride == other_stride && a.len() == b.len() => a
                .iter()
                .zip(b)
                .enumerate()
                .all(|(i, (a, b))| Rc::ptr_eq(a, b) || a.compare(b, offset + i * stride, visit)),
            _ => false,
        }
    }
}

/// A read-only sequence. Indexed reads and iteration never flatten pages.
#[derive(Clone)]
pub struct NodeChildren(Storage);

impl fmt::Debug for NodeChildren {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self).finish()
    }
}

impl PartialEq for NodeChildren {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Default for NodeChildren {
    fn default() -> Self {
        Self(Storage::Dense(Vec::new()))
    }
}

impl NodeChildren {
    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Storage::Dense(v) => v.len(),
            Storage::One(_) => 1,
            Storage::Paged(w) => w.len,
        }
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub fn get(&self, index: usize) -> Option<&Node> {
        match &self.0 {
            Storage::Dense(v) => v.get(index),
            Storage::One(v) => v.get(index),
            Storage::Paged(w) if index < w.len => w.root.leaf(index).get(index % LEAF),
            _ => None,
        }
    }
    pub fn first(&self) -> Option<&Node> {
        self.get(0)
    }
    pub fn last(&self) -> Option<&Node> {
        self.get(self.len().checked_sub(1)?)
    }
    #[inline]
    pub fn iter(&self) -> ChildIter<'_> {
        match &self.0 {
            Storage::Dense(nodes) => ChildIter(Iter::Dense(nodes.iter())),
            Storage::One(nodes) => ChildIter(Iter::Dense(nodes.iter())),
            Storage::Paged(wide) => ChildIter(Iter::Paged {
                remaining: 0..wide.len,
                root: &wide.root,
                leaf: &[],
                base: usize::MAX,
            }),
        }
    }
    pub fn as_slice(&self) -> &[Node] {
        match &self.0 {
            Storage::Dense(nodes) => nodes,
            Storage::One(nodes) => nodes,
            Storage::Paged(wide) => wide.linear.get_or_init(|| self.iter().cloned().collect()),
        }
    }

    pub(super) fn stage(nodes: Vec<Node>) -> Self {
        Self(Storage::Dense(nodes))
    }

    pub(super) fn publish(&mut self, frozen: bool) {
        let Storage::Dense(nodes) = &mut self.0 else {
            return;
        };
        let len = nodes.len();
        if len < WIDE {
            if len == 1
                && let Some(only) = nodes.pop()
            {
                self.0 = Storage::One([only]);
            }
            return;
        }
        let mut span = WIDE;
        while span < len {
            let Some(next) = span.checked_mul(BRANCH) else {
                return;
            };
            span = next;
        }
        let mut source = std::mem::take(nodes).into_iter();
        let root = Page::build(&mut source, len, span, frozen);
        self.0 = Storage::Paged(Rc::new(Wide {
            len,
            root,
            linear: OnceCell::new(),
        }));
    }

    pub(super) fn push(&mut self, child: Node, frozen: bool) {
        match &mut self.0 {
            Storage::Dense(nodes) => {
                nodes.push(child);
                if nodes.len() >= WIDE {
                    self.publish(frozen);
                }
            }
            Storage::One([first]) => self.0 = Storage::Dense(vec![first.clone(), child]),
            Storage::Paged(shared) => {
                let wide = Rc::make_mut(shared);
                wide.linear.take();
                let capacity = wide.root.capacity();
                if wide.len == capacity {
                    let parent = Page {
                        frozen: wide.root.frozen,
                        features: OnceCell::new(),
                        content: PageData::Branch {
                            stride: capacity,
                            children: Vec::with_capacity(2),
                        },
                    };
                    let old = std::mem::replace(&mut wide.root, parent);
                    if let PageData::Branch { children, .. } = &mut wide.root.content {
                        children.push(Rc::new(old));
                    }
                }
                wide.root.append(wide.len, child, frozen);
                wide.len += 1;
            }
        }
    }

    pub(super) fn extend(&mut self, children: impl Iterator<Item = Node>, frozen: bool) {
        match &mut self.0 {
            Storage::Dense(nodes) => {
                nodes.extend(children);
                self.publish(frozen);
            }
            Storage::One(_) | Storage::Paged(_) => {
                for child in children {
                    self.push(child, frozen);
                }
            }
        }
    }

    pub(super) fn truncate(&mut self, len: usize) {
        match &mut self.0 {
            Storage::Dense(nodes) => nodes.truncate(len),
            Storage::One(_) => {
                if len == 0 {
                    *self = Self::default()
                }
            }
            Storage::Paged(wide) if len >= wide.len => {}
            Storage::Paged(_) if len < WIDE / 2 => {
                // Hysteresis keeps a list oscillating at 512 in paged form.
                *self = Self::stage(self.iter().take(len).cloned().collect());
            }
            Storage::Paged(wide) => {
                let wide = Rc::make_mut(wide);
                wide.linear.take();
                wide.len = len;
                wide.root.truncate(len);
                while let PageData::Branch { children, .. } = &mut wide.root.content
                    && children.len() == 1
                    && let Some(only) = children.pop()
                {
                    wide.root = Rc::unwrap_or_clone(only);
                }
            }
        }
    }

    pub(super) fn features(&self) -> u32 {
        match &self.0 {
            Storage::Dense(nodes) => nodes.iter().fold(0, |bits, n| bits | n.scene_features()),
            Storage::One([node]) => node.scene_features(),
            Storage::Paged(w) => w.root.features(),
        }
    }
    pub(super) fn freeze(&mut self) {
        match &mut self.0 {
            Storage::Dense(nodes) => {
                nodes.iter_mut().for_each(Node::freeze);
                self.publish(true);
            }
            Storage::One([node]) => node.freeze(),
            Storage::Paged(wide) if !wide.root.frozen => {
                let wide = Rc::make_mut(wide);
                wide.linear.take();
                wide.root.freeze();
            }
            _ => {}
        }
    }

    pub(super) fn into_vec(self) -> Vec<Node> {
        match self.0 {
            Storage::Dense(nodes) => nodes,
            Storage::One(nodes) => Vec::from(nodes),
            Storage::Paged(wide) => match Rc::try_unwrap(wide) {
                Ok(w) => w.linear.into_inner().unwrap_or_else(|| {
                    (0..w.len)
                        .map(|i| w.root.leaf(i)[i % LEAF].clone())
                        .collect()
                }),
                Err(w) => (0..w.len)
                    .map(|i| w.root.leaf(i)[i % LEAF].clone())
                    .collect(),
            },
        }
    }

    // Structural edits change dense indices and therefore invalidate the
    // page directory. Point writes do not go through this path.
    pub(super) fn dense_mut(&mut self) -> &mut Vec<Node> {
        match self {
            Self(Storage::Dense(nodes)) => nodes,
            paged => {
                let nodes = std::mem::take(paged).into_vec();
                *paged = Self::stage(nodes);
                paged.dense_mut()
            }
        }
    }

    fn get_mut(&mut self, index: usize) -> Option<&mut Node> {
        match &mut self.0 {
            Storage::Dense(nodes) => nodes.get_mut(index),
            Storage::One(nodes) => nodes.get_mut(index),
            Storage::Paged(w) if index < w.len => {
                let w = Rc::make_mut(w);
                w.linear.take();
                Some(w.root.slot_mut(index))
            }
            _ => None,
        }
    }

    pub(super) fn check_pages<'a, 'b>(
        &'a self,
        other: &'b Self,
        mut visit: impl FnMut(usize, &'a [Node], &'b [Node]) -> bool,
    ) -> Option<bool> {
        let (Storage::Paged(a), Storage::Paged(b)) = (&self.0, &other.0) else {
            return None;
        };
        Some(Rc::ptr_eq(a, b) || a.root.compare(&b.root, 0, &mut visit))
    }
}
impl Deref for NodeChildren {
    type Target = [Node];
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}
impl Index<usize> for NodeChildren {
    type Output = Node;
    #[inline]
    fn index(&self, i: usize) -> &Node {
        match &self.0 {
            Storage::Dense(nodes) => &nodes[i],
            Storage::One(nodes) => &nodes[i],
            Storage::Paged(w) if i < w.len => &w.root.leaf(i)[i % LEAF],
            Storage::Paged(_) => &self.as_slice()[i],
        }
    }
}
impl IndexMut<usize> for NodeChildren {
    #[inline]
    fn index_mut(&mut self, i: usize) -> &mut Node {
        match &mut self.0 {
            Storage::Dense(nodes) => &mut nodes[i],
            Storage::One(nodes) => &mut nodes[i],
            Storage::Paged(w) => {
                let w = Rc::make_mut(w);
                w.linear.take();
                w.root.slot_mut(i)
            }
        }
    }
}
macro_rules! child_ranges {
    ($($range:ty),*)=>{$(
        impl Index<$range> for NodeChildren{
            type Output=[Node];
            fn index(&self,i:$range)->&Self::Output{&self.as_slice()[i]}
        }
        impl Index<$range> for ChildSlots<'_>{
            type Output=[Node];
            fn index(&self,i:$range)->&Self::Output{&self.0.as_slice()[i]}
        }
        impl IndexMut<$range> for ChildSlots<'_>{
            fn index_mut(&mut self,i:$range)->&mut Self::Output{&mut self.0.dense_mut()[i]}
        }
    )*}
}
child_ranges!(
    Range<usize>,
    std::ops::RangeFrom<usize>,
    std::ops::RangeTo<usize>,
    std::ops::RangeFull,
    std::ops::RangeInclusive<usize>,
    std::ops::RangeToInclusive<usize>
);

fn visit_nodes(
    nodes: &mut [Node],
    feature: SceneFeature,
    base: usize,
    visit: &mut impl FnMut(usize, &mut Node),
) {
    for (i, node) in nodes.iter_mut().enumerate() {
        if node.contains_scene_feature(feature) {
            visit(base + i, node);
        }
    }
}

/// Mutable access to existing slots. The wrapper cannot replace a projected
/// row's sequence or change its logical length.
pub struct ChildSlots<'a>(pub(super) &'a mut NodeChildren);
impl<'a> ChildSlots<'a> {
    /// Visit only children containing a requested feature, in stored order.
    /// In particular, placing a table must not flatten its unrelated siblings.
    #[doc(hidden)]
    pub fn visit_feature_mut(self, feature: SceneFeature, mut visit: impl FnMut(usize, &mut Node)) {
        match &mut self.0.0 {
            Storage::Dense(nodes) => visit_nodes(nodes, feature, 0, &mut visit),
            Storage::One(nodes) => visit_nodes(nodes, feature, 0, &mut visit),
            Storage::Paged(wide) if wide.root.features() & feature as u32 != 0 => {
                let wide = Rc::make_mut(wide);
                wide.linear.take();
                wide.root.visit_feature_mut(feature, 0, &mut visit);
            }
            _ => {}
        }
    }

    pub fn get_mut(self, index: usize) -> Option<&'a mut Node> {
        self.0.get_mut(index)
    }
    pub fn last_mut(self) -> Option<&'a mut Node> {
        let i = self.0.len().checked_sub(1)?;
        self.0.get_mut(i)
    }
    pub fn as_mut_slice(self) -> &'a mut [Node] {
        match self.0 {
            NodeChildren(Storage::One(nodes)) => nodes,
            other => other.dense_mut(),
        }
    }
    pub fn iter_mut(self) -> std::slice::IterMut<'a, Node> {
        self.as_mut_slice().iter_mut()
    }
    pub fn swap(self, i: usize, j: usize) {
        if let Storage::Dense(nodes) = &mut self.0.0 {
            return nodes.swap(i, j);
        }
        let a = self.0[i].clone();
        let b = self.0[j].clone();
        if i != j {
            self.0[i] = b;
            self.0[j] = a;
        }
    }
}
impl Deref for ChildSlots<'_> {
    type Target = NodeChildren;
    fn deref(&self) -> &NodeChildren {
        self.0
    }
}
impl Index<usize> for ChildSlots<'_> {
    type Output = Node;
    fn index(&self, i: usize) -> &Node {
        &self.0[i]
    }
}
impl IndexMut<usize> for ChildSlots<'_> {
    fn index_mut(&mut self, i: usize) -> &mut Node {
        &mut self.0[i]
    }
}
impl<'a> IntoIterator for ChildSlots<'a> {
    type Item = &'a mut Node;
    type IntoIter = std::slice::IterMut<'a, Node>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
impl<'a> IntoIterator for &'a NodeChildren {
    type Item = &'a Node;
    type IntoIter = ChildIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Clone)]
enum Iter<'a> {
    Dense(std::slice::Iter<'a, Node>),
    Paged {
        root: &'a Page,
        remaining: Range<usize>,
        leaf: &'a [Node],
        base: usize,
    },
}
#[derive(Clone)]
pub struct ChildIter<'a>(Iter<'a>);

impl<'a> Iter<'a> {
    #[inline]
    fn step(&mut self, reverse: bool, count: usize) -> Option<&'a Node> {
        match self {
            Self::Dense(iter) => {
                if reverse {
                    iter.nth_back(count)
                } else {
                    iter.nth(count)
                }
            }
            Self::Paged {
                root,
                remaining,
                leaf,
                base,
            } => {
                let index = if reverse {
                    remaining.nth_back(count)?
                } else {
                    remaining.nth(count)?
                };
                let start = index / LEAF * LEAF;
                if *base != start {
                    *base = start;
                    *leaf = root.leaf(index);
                }
                leaf.get(index % LEAF)
            }
        }
    }
}

impl<'a> Iterator for ChildIter<'a> {
    type Item = &'a Node;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.step(false, 0)
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.0.step(false, n)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            Iter::Dense(iter) => iter.size_hint(),
            Iter::Paged { remaining, .. } => remaining.size_hint(),
        }
    }
}
impl DoubleEndedIterator for ChildIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.step(true, 0)
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.0.step(true, n)
    }
}
impl ExactSizeIterator for ChildIter<'_> {}
impl std::iter::FusedIterator for ChildIter<'_> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, ItemKind, Length, PropertyId, SceneDelta, SceneFeature};

    fn group(n: usize) -> Node {
        Node::builder(ItemKind::VerticalLayout, None)
            .children((0..n).map(|i| {
                let mut child = Node::builder(ItemKind::Rectangle, None)
                    .input(PropertyId::WIDTH, Length(i as f64))
                    .build();
                child.mark_paint_only_background();
                child
            }))
            .build()
            .into_shared()
    }

    #[test]
    fn inline_child_survives_extension_replacement_and_truncation() {
        let old = group(1);
        assert!(matches!(old.children.0, Storage::One(_)));
        let mut next = old.clone();
        next.children_mut()[0].write_input("width", Length(12.));
        assert_eq!(old.children[0].length("width"), Some(0.));
        assert_eq!(next.children[0].length("width"), Some(12.));
        assert_eq!(next.push_child(Node::hidden()), Some(1));
        assert_eq!(next.children.len(), 2);
        let mut copy = old.clone();
        assert_eq!(
            copy.extend_children([Node::hidden(), Node::hidden()]),
            Some(1..3)
        );
        let mut last = old.clone();
        assert_eq!(last.pop_child().unwrap().kind, ItemKind::Rectangle);
        assert!(last.children.is_empty());
    }

    #[test]
    fn a_single_edit_visits_one_leaf_and_keeps_other_pages() {
        assert_eq!(size_of::<NodeChildren>(), size_of::<Vec<Node>>());
        let old = group(10_000);
        let index = 8765;
        assert!(!old.contains_scene_feature(SceneFeature::VirtualList));
        let mut next = old.clone();
        next.edit(|edit| {
            edit.child(index, |child| {
                child.write_input(PropertyId::BACKGROUND, Color(0xaabbccff))
            })
        });
        let mut inspected = 0;
        assert_eq!(
            old.children.check_pages(&next.children, |start, a, b| {
                assert!(start <= index && index < start + a.len());
                assert_eq!(a.len(), b.len());
                inspected += a.len();
                true
            }),
            Some(true)
        );
        assert_eq!(inspected, LEAF);
        let delta = SceneDelta::between(&old, &next);
        assert!(delta.permits_layout_reuse());
        assert_eq!(
            delta
                .updates()
                .map(|entry| entry.path.to_vec())
                .collect::<Vec<_>>(),
            [vec![], vec![index]]
        );
        assert!(next.children[index - 1].shares_storage_with(&old.children[index - 1]));
        assert_eq!(old.children[index].color("background"), None);
        assert!(old.same_frame_inputs(&next));
        for n in [&old, &next] {
            let Storage::Paged(p) = &n.children.0 else {
                panic!("expected a persistent page")
            };
            assert!(p.linear.get().is_none());
        }
        let mut replacement = Node::new(ItemKind::TableView, None);
        replacement.set_visible_rows(
            crate::ListMetrics {
                row_count: 1,
                first_row: 0,
            },
            0,
        );
        next.children_mut()[index] = replacement;
        assert!(next.contains_scene_feature(SceneFeature::VirtualList));
        assert!(!old.contains_scene_feature(SceneFeature::VirtualList));
        let frozen = next.into_shared();
        assert!(frozen.children[index].has_shared_storage());
    }

    #[test]
    fn a_feature_walk_detaches_only_affected_pages_and_refreshes_the_mask() {
        let mut old = group(10_000);
        for slot in [5, 5555] {
            old.children_mut()[slot] = Node::new(ItemKind::SceneView3D, None);
        }
        let feature = SceneFeature::SceneViewport;
        assert!(old.contains_scene_feature(feature));
        let mut next = old.clone();
        let mut seen = Vec::new();
        next.children_mut()
            .visit_feature_mut(feature, |slot, node| {
                seen.push(slot);
                *node = Node::hidden();
            });
        assert_eq!(seen, [5, 5555]);
        assert!(!next.contains_scene_feature(feature));
        assert!(old.contains_scene_feature(feature));
        let mut detached = 0;
        assert_eq!(
            old.children.check_pages(&next.children, |_, a, _| {
                detached += a.len();
                true
            }),
            Some(true)
        );
        assert_eq!(detached, LEAF * 2);
    }

    #[test]
    fn append_pop_swap_and_truncate_keep_the_untouched_pages() {
        for count in [
            WIDE - 1,
            WIDE,
            WIDE + LEAF,
            WIDE * BRANCH,
            WIDE * BRANCH + 1,
        ] {
            let old = group(count);
            let mut next = old.clone();
            let _ = old.children.as_slice();
            let viewport = Node::new(ItemKind::SceneView3D, None);
            assert_eq!(next.push_child(viewport), Some(count));
            assert!(next.contains_scene_feature(SceneFeature::SceneViewport));
            assert!(!old.contains_scene_feature(SceneFeature::SceneViewport));
            let Storage::Paged(pages) = &next.children.0 else {
                panic!()
            };
            assert!(pages.linear.get().is_none());
            assert_eq!(next.children.last().unwrap().kind, ItemKind::SceneView3D);
            assert_eq!(next.pop_child().unwrap().kind, ItemKind::SceneView3D);
            assert!(!next.contains_scene_feature(SceneFeature::SceneViewport));
            assert_eq!(old.children, next.children);
            if count >= WIDE {
                let mut compared = 0;
                assert_eq!(
                    old.children.check_pages(&next.children, |_, a, _| {
                        compared += a.len();
                        true
                    }),
                    Some(true)
                );
                assert!(compared <= LEAF);
            }
            next.children_mut().swap(1, count - 1);
            assert_eq!(next.children[1].length("width"), Some((count - 1) as f32));
            assert_eq!(next.children.last().unwrap().length("width"), Some(1.));
            assert!(next.truncate_children(WIDE - 17));
            assert_eq!(
                next.extend_children((0..900).map(|_| Node::hidden())),
                Some(WIDE - 17..WIDE + 883)
            );
            assert_eq!(next.children[WIDE - 17].kind, ItemKind::Empty);
            assert_eq!(old.children.len(), count);
            assert!(next.truncate_children(3));
            assert_eq!(next.children.len(), 3);
        }
    }

    #[test]
    fn wide_edits_keep_order_across_pages_and_discard_stale_linear_views() {
        for n in [WIDE - 1, WIDE, WIDE + 1, WIDE * BRANCH + 3] {
            let mut node = group(n);
            let saved = node.clone();
            assert_eq!(node.children.as_slice().len(), n);
            let mut iter = node.children.iter();
            assert_eq!(iter.nth(31).unwrap().length("width"), Some(31.));
            assert_eq!(
                iter.next_back().unwrap().length("width"),
                Some((n - 1) as f32)
            );
            assert_eq!(iter.len(), n - 33);
            for i in [0, 31, 32, 511, n - 1].into_iter().filter(|i| *i < n) {
                node.children_mut()[i].write_input("width", Length(99999.));
                assert_eq!(node.children.as_slice()[i].length("width"), Some(99999.));
                assert_eq!(saved.children[i].length("width"), Some(i as f32));
            }
            assert_eq!(node.children.iter().rev().count(), n);
            let last = node.remove_child(n - 1).unwrap();
            assert_eq!(last.length("width"), Some(99999.));
            assert_eq!(node.children.len(), n - 1);
            assert!(node.insert_child(1, last));
            assert!(node.stored_at_mut(&[n]).is_none());
            assert_eq!(node.take_children().unwrap().len(), n);
        }
    }
}
