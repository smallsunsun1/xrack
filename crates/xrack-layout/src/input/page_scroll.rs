//! Preserve viewport input across lazy page mounts and moves in a page model.
use super::*;
use xrack_runtime::{MountedItem, MountedItemId};

#[derive(Clone, Debug, Default)]
pub(super) struct History {
    views: BTreeMap<Vec<usize>, Viewport>,
    paths: BTreeMap<MountedItemId, Vec<usize>>,
}

#[derive(Clone, Debug)]
struct Viewport {
    owner: MountedItem,
    pages: Vec<(usize, PageIdentity)>,
}

impl Viewport {
    fn capture(scene: &Node, path: &[usize]) -> Option<Self> {
        let mut node = scene;
        let mut pages = Vec::new();
        for (depth, &slot) in path.iter().enumerate() {
            let child = node.child_at(slot)?;
            if matches!(
                node.kind,
                ItemKind::StackView
                    | ItemKind::StackLayout
                    | ItemKind::TabWidget
                    | ItemKind::SwipeView
            ) {
                pages.push((depth, PageIdentity::of(child, slot)));
            }
            node = child;
        }
        if pages.is_empty() {
            return None;
        }
        Some(Self {
            owner: node.mounted_item()?.clone(),
            pages,
        })
    }

    // Inactive pages keep their identity in the scene, but their contents
    // may be absent. Resolve only as far as the first inactive ancestor.
    fn locate<'a>(&self, scene: &Node, old: &'a [usize]) -> Option<(Cow<'a, [usize]>, bool)> {
        if !self.owner.is_live() {
            return None;
        }
        let mut path = Cow::Borrowed(old);
        let mut node = scene;
        let mut start = 0;
        for (depth, id) in &self.pages {
            let view = node.at_path(&path[start..*depth])?;
            let slot = path[*depth];
            let matches = |child: &Node, index| match id {
                PageIdentity::Row(key) => child.routing_row_key() == Some(*key),
                PageIdentity::Named(name) => child.element_id() == Some(name.as_ref()),
                PageIdentity::Slot(index_before, kind) => {
                    index == *index_before && child.kind == *kind
                }
            };
            let slot = if view.child_at(slot).is_some_and(|page| matches(page, slot)) {
                slot
            } else {
                let (index, _) = view
                    .materialized_children()
                    .find(|(i, page)| matches(page, *i))?;
                path.to_mut()[*depth] = index;
                index
            };
            node = view.child_at(slot)?;
            let selected = match view.kind {
                ItemKind::StackView => {
                    let stack = view.stack.as_ref()?;
                    let route = node.text("__stack-route").or_else(|| node.element_id())?;
                    stack.index_of(route)?;
                    stack.current() == Some(route)
                }
                ItemKind::TabWidget | ItemKind::StackLayout | ItemKind::SwipeView => {
                    group_index(view) == Some(slot)
                }
                _ => return None,
            };
            if !selected {
                return Some((path, true));
            }
            start = *depth + 1;
        }
        let item = node.at_path(&path[start..])?;
        (item.mounted_item() == Some(&self.owner)).then_some((path, false))
    }
}

// Move every source out before inserting any destination. Two tabs can
// exchange slots in one update without overwriting each other's position.
fn relocate<T>(map: &mut BTreeMap<Vec<usize>, T>, moves: &[(Vec<usize>, Option<Vec<usize>>)]) {
    let moved: Vec<_> = moves
        .iter()
        .filter_map(|(old, new)| {
            let value = map.remove(old)?;
            Some((new.clone()?, value))
        })
        .collect();
    map.extend(moved);
}

impl Interaction {
    // The first layout after a reorder runs before reconcile has moved
    // the path-indexed input state to its new slots.
    pub(crate) fn scroll_source_path<'a>(
        &'a self,
        path: &'a [usize],
        view: &Node,
    ) -> Option<&'a [usize]> {
        if let Some(item) = view.mounted_item()
            && let Some(source) = self.page_viewports.paths.get(&item.id())
        {
            return item.is_live().then_some(source.as_slice());
        }
        (!self.page_viewports.views.contains_key(path)).then_some(path)
    }

    pub(super) fn reconcile_page_viewports(&mut self, scene: &Node) -> BTreeSet<Vec<usize>> {
        let mut covered = BTreeSet::new();
        let mut moves = Vec::new();
        let history = &mut self.page_viewports;
        for (old, view) in &history.views {
            let Some((current, hidden)) = view.locate(scene, old) else {
                history.paths.remove(&view.owner.id());
                moves.push((old.clone(), None));
                continue;
            };
            if hidden {
                covered.insert(current.to_vec());
            }
            if let Cow::Owned(current) = current {
                history.paths.insert(view.owner.id(), current.clone());
                moves.push((old.clone(), Some(current)));
            }
        }
        if !moves.is_empty() {
            relocate(&mut history.views, &moves);
            relocate(&mut self.scroll_offsets, &moves);
            relocate(&mut self.horizontal_scroll_offsets, &moves);
            relocate(&mut self.scroll_anchors, &moves);
            relocate(&mut self.scroll_selections, &moves);
            relocate(&mut self.tree_scroll_roots, &moves);
        }
        covered
    }

    pub(super) fn remember_page_viewports(&mut self, scene: &Node) {
        let history = &mut self.page_viewports;
        history.views.retain(|path, view| {
            let retained = self.scroll_offsets.contains_key(path)
                || self.horizontal_scroll_offsets.contains_key(path)
                || self.scroll_anchors.contains_key(path);
            if !retained {
                history.paths.remove(&view.owner.id());
            }
            retained
        });
        for path in self
            .scroll_offsets
            .keys()
            .chain(self.horizontal_scroll_offsets.keys())
            .chain(self.scroll_anchors.keys())
        {
            if !history.views.contains_key(path)
                && let Some(view) = Viewport::capture(scene, path)
            {
                history.paths.insert(view.owner.id(), path.clone());
                history.views.insert(path.clone(), view);
            }
        }
    }
}
