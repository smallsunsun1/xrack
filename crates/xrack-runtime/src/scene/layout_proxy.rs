//! A proxy changes the visual path only. Handler slots stay in the compiled
//! component. Preserve sibling indices with empty placeholders, as for `if`.
use crate::{ItemKind, Node};
use std::rc::Rc;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    depth: usize,
    source: Box<[usize]>,
}

fn replace(root: &mut Node, path: &[usize], item: Node) -> Option<Node> {
    let mut parent = root;
    for &slot in path {
        // Mutable access drops precompiled order and grid plans on the
        // edited ancestors. A proxy can override a cell's span or z value.
        parent = parent.children_mut().get_mut(slot)?;
    }
    Some(std::mem::replace(parent, item))
}
fn visible_slot(root: &Node, path: &[usize]) -> bool {
    let mut node = root;
    for &slot in path {
        let Some(child) = node.child_at(slot) else {
            return false;
        };
        if !child.is_visible() {
            return false;
        }
        node = child;
    }
    node.kind == ItemKind::LayoutItemProxy
}

impl Node {
    /// Each target occupies the first visible slot in declaration order.
    /// Inactive targets retain their component and binding owners.
    #[doc(hidden)]
    pub fn project_layout_items<'a>(
        &mut self,
        slots: impl IntoIterator<Item = (&'a [usize], &'a [usize])>,
    ) {
        let mut origins = std::collections::BTreeMap::new();
        for (source, destination) in slots {
            if source.is_empty() || destination.is_empty() || destination.starts_with(source) {
                continue;
            }
            let target = origins.entry(source).or_insert_with(|| {
                self.at_path(source)?;
                replace(self, source, Node::hidden())
            });
            let active = target.is_some() && visible_slot(self, destination);
            if !self
                .at_path(destination)
                .is_some_and(|n| n.kind == ItemKind::LayoutItemProxy)
            {
                continue;
            }
            let Some(slot) = replace(self, destination, Node::hidden()) else {
                continue;
            };
            if !active {
                continue;
            }
            let Some(mut item) = target.take() else {
                continue;
            };
            if item.kind == ItemKind::Empty {
                continue;
            }
            for (name, value) in slot.properties.iter() {
                if name == "visible" || name == "enabled" && !item.boolean("enabled", true) {
                    continue;
                }
                item.write_input(name, value.to_input());
            }
            item.services_mut().layout_origin = Some(Rc::new(Origin {
                depth: destination.len(),
                source: source.into(),
            }));
            replace(self, destination, item);
        }
    }

    // Restore the logical path only for delivery. Copy from the current
    // prepared tree so lazily materialized descendants stay available.
    pub(crate) fn logical_input_path(&self, path: &[usize]) -> Option<(Node, Vec<usize>)> {
        let mut scene = self.clone();
        let mut logical = Vec::with_capacity(path.len());
        let mut node = self;
        for &slot in path {
            node = node.child_at(slot)?;
            logical.push(slot);
            if let Some(origin) = node.metadata.services.layout_origin.as_ref() {
                logical.truncate(logical.len().checked_sub(origin.depth)?);
                logical.extend_from_slice(&origin.source);
                let mut restored = node.clone();
                restored.services_mut().layout_origin = None;
                replace(&mut scene, &logical, restored)?;
            }
        }
        Some((scene, logical))
    }
}
