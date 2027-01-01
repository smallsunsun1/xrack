//! Share layout tracks without changing the scene paths of repeated items.

use crate::{
    Rect,
    grid::{Placement, RowPlacements},
};
use xrack_runtime::{ItemKind, Node};

fn contains_group(node: &Node) -> bool {
    node.children.iter().any(Node::is_layout_repeat_group)
}

fn grid_row_with_repeat(parent: &Node, child: &Node) -> bool {
    parent.kind == ItemKind::GridLayout && child.kind == ItemKind::Row && contains_group(child)
}

pub(crate) fn project(node: &Node) -> Option<Node> {
    if !matches!(
        node.kind,
        ItemKind::HorizontalLayout
            | ItemKind::VerticalLayout
            | ItemKind::HorizontalBox
            | ItemKind::VerticalBox
            | ItemKind::FlowLayout
            | ItemKind::FlexboxLayout
            | ItemKind::GridLayout
    ) || !node
        .children
        .iter()
        .any(|child| child.is_layout_repeat_group() || grid_row_with_repeat(node, child))
    {
        return None;
    }
    Some(expand(node))
}

fn expand(node: &Node) -> Node {
    let mut children = Vec::with_capacity(node.children.len());
    for child in &node.children {
        if child.is_layout_repeat_group() && child.is_visible() {
            children.extend(child.children.iter().cloned());
        } else if grid_row_with_repeat(node, child) {
            children.push(expand(child));
        } else {
            children.push(child.clone());
        }
    }
    let mut projected = node.clone();
    projected.set_children(children);
    projected
}

pub(crate) fn arrange(
    node: &Node,
    bounds: Rect,
    arrange: impl FnOnce(&Node) -> Vec<Placement>,
) -> Vec<Placement> {
    let Some(projected) = project(node) else {
        return arrange(node);
    };
    restore(node, bounds, arrange(&projected))
}

fn restore(node: &Node, bounds: Rect, projected: Vec<Placement>) -> Vec<Placement> {
    let mut positions = projected.into_iter();
    let zero = || Placement::plain(Rect::new(bounds.x, bounds.y, 0.0, 0.0));
    node.children
        .iter()
        .map(|child| {
            if child.is_layout_repeat_group() && child.is_visible() {
                // Like GridRow, the wrapper owns the scene paths while its children
                // use their individually negotiated rectangles in the parent.
                Placement {
                    bounds,
                    row_children: Some(RowPlacements::Cells(
                        (0..child.children.len())
                            .map(|_| positions.next().unwrap_or_else(zero))
                            .collect(),
                    )),
                    clip: None,
                }
            } else {
                let mut placed = positions.next().unwrap_or_else(zero);
                if grid_row_with_repeat(node, child)
                    && let Some(RowPlacements::Cells(cells)) = &mut placed.row_children
                {
                    *cells = restore(child, placed.bounds, std::mem::take(cells));
                }
                placed
            }
        })
        .collect()
}
