//! Select local frames for the painter's shared mesh cache. Both structured
//! subtrees and flattened runs use the same vertex and index storage.
use crate::{Renderer, canvas_transform, has_device_scale, rectangle::Solid};

/// A cheap admission hint for unkeyed batches. The first visit establishes
/// a reference. Static runs skip the full palette scan on subsequent frames.
/// The encoder still verifies the geometry before any draw reuses a mesh.
#[derive(Default)]
pub(crate) struct FlatBatches {
    next: usize,
    anchors: Vec<[f32; 2]>,
}

impl FlatBatches {
    pub(crate) fn begin_frame(&mut self) {
        self.anchors.truncate(self.next);
        self.next = 0;
    }

    fn candidate(&mut self, origin: [f32; 2]) -> Option<usize> {
        let slot = self.next;
        if slot >= MAX_ROOTS {
            return None;
        }
        self.next += 1;
        if let Some(anchor) = self.anchors.get_mut(slot) {
            // Resume the normal glyph stream as soon as a scrolling run
            // stops. Keeping a permanent "has moved" bit would prevent
            // stationary text sharing the same canvas from being retained.
            if std::mem::replace(anchor, origin) == origin {
                return None;
            }
        } else {
            self.anchors.push(origin);
        }
        Some(slot)
    }
}

impl Renderer {
    pub(crate) fn geometry_root(
        &self,
        layout: &xrack_layout::LayoutNode,
        path: &[usize],
    ) -> xrack_painter::renderer::BatchRoot {
        use std::hash::{Hash, Hasher};
        let mut key = std::collections::hash_map::DefaultHasher::new();
        (path, self.geometry_row, self.effect_mount).hash(&mut key);
        let matrix = canvas_transform(&self.canvas);
        let origin = matrix.map_point(xrack_layout::Point {
            x: layout.bounds.x,
            y: layout.bounds.y,
        });
        let mut local = crate::transform::to_painter(matrix);
        local.0[4] = origin.x;
        local.0[5] = origin.y;
        xrack_painter::renderer::BatchRoot {
            key: key.finish(),
            frozen: None,
            transform: local,
        }
    }

    // Flattened siblings have no enclosing transform node. Use the first
    // quad as their local origin. The encoder verifies the complete stream.
    pub(crate) fn rectangle_root(
        &mut self,
        rectangles: &[Solid],
        scale: f32,
    ) -> Option<xrack_painter::renderer::BatchRoot> {
        use std::hash::{Hash, Hasher};
        if !self.subtree_geometry
            || self.canvas.has_batch_root()
            || !(8..=4096).contains(&rectangles.len())
            || self.using_capture_canvas()
            || self.retained_layers.vectors.opacity_passthrough
            || !has_device_scale(canvas_transform(&self.canvas), scale)
        {
            return None;
        }
        let (origin, tint) = rectangles.first()?.plain_layer()?;
        if tint.a != 1.0 {
            return None;
        }
        let ordinal = if self.geometry_row.is_some() {
            None
        } else {
            Some(
                self.flat_batches
                    .candidate([origin.x * scale, origin.y * scale])?,
            )
        };
        if !rectangles
            .iter()
            .skip(1)
            .all(|r| r.plain_layer().is_some_and(|(_, tint)| tint.a == 1.0))
        {
            return None;
        }
        let mut key = std::collections::hash_map::DefaultHasher::new();
        (
            "quad",
            self.geometry_row,
            self.effect_mount,
            ordinal,
            rectangles.len(),
        )
            .hash(&mut key);
        Some(xrack_painter::renderer::BatchRoot {
            key: key.finish(),
            frozen: None,
            transform: xrack_painter::Transform2D::translation(origin.x * scale, origin.y * scale),
        })
    }
}

use std::collections::HashMap;
use xrack_layout::{LayoutNode, Rect};
use xrack_painter::renderer::{BatchRoot, FillMarker, FrozenMesh};
use xrack_runtime::{Color, ItemKind, Node, PropertyId as Prop};

const MAX_ROOTS: usize = 128;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const USUAL_NODES: usize = 1024;
// An indexed fill has fourteen vertices. Stay below the painter's 32K limit.
const LARGE_NODES: usize = 2048;

/// Admission is a hint only. Every replay still checks placement, paint,
/// clipping and order. Stable groups can grow, churn backs off recording.
#[derive(Default)]
struct Admission {
    replays: u8,
    churn: u8,
    expanded: bool,
}

impl Admission {
    fn replay(&mut self) {
        self.replays = self.replays.saturating_add(1);
        if self.replays >= 8 {
            self.churn = 0;
        }
    }

    fn changed(&mut self) -> u64 {
        if self.replays < 4 {
            self.churn = self.churn.saturating_add(1).min(4);
        } else {
            self.churn = 0;
        }
        self.replays = 0;
        3 << self.churn.saturating_sub(1)
    }

    fn limit(&self, used: usize) -> usize {
        if self.expanded && self.churn < 2 && used < MAX_BYTES * 3 / 4 {
            LARGE_NODES
        } else {
            USUAL_NODES
        }
    }

    fn probe_larger(&mut self, children: usize, used: usize) -> u64 {
        if !self.expanded && children <= LARGE_NODES && used < MAX_BYTES * 3 / 4 {
            self.expanded = true;
            // A second stable visit justifies the larger stamp array.
            1
        } else {
            self.churn = self.churn.saturating_sub(1);
            16
        }
    }
}

/// Only the UI thread owns Nodes. The encoder receives immutable geometry
/// and premultiplied colors, never a live scene or an interaction handle.
#[derive(Default)]
pub(crate) struct PaintTrees {
    dpi: f32,
    epoch: u64,
    bytes: usize,
    roots: HashMap<u64, Tree>,
}

struct Tree {
    seen: u64,
    retry: u64,
    admission: Admission,
    content: Option<Content>,
}

struct Content {
    kind: ItemKind,
    background: Option<Color>,
    size: [f32; 2],
    children: Vec<Stamp>,
    fills: FrozenMesh,
}

struct Stamp {
    ordinal: usize,
    node: Node,
    bounds: Rect,
    children: Vec<Stamp>,
}

pub(crate) enum Visit {
    Replay,
    Record(f32, FillMarker),
    Paint,
}

impl PaintTrees {
    pub fn has_geometry(&self) -> bool {
        self.bytes > 0
    }

    pub fn begin_frame(&mut self, dpi: f32) {
        if self.dpi != dpi {
            self.roots.clear();
            self.bytes = 0;
            self.dpi = dpi;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.roots.retain(|_, tree| {
            if self.epoch.wrapping_sub(tree.seen) <= 60 {
                return true;
            }
            if let Some(old) = &tree.content {
                self.bytes -= old.fills.bytes();
            }
            false
        });
    }
}

// For these transforms an integral local box stays exactly representable,
// including its half-pixel feather. Other transforms use vertex validation.
fn placement(root: &BatchRoot, bounds: Rect) -> Option<([f32; 4], f32)> {
    let [a, b, c, d, x, y] = root.transform.0;
    if !((a == d && b == 0. && c == 0.) || (a == 0. && d == 0. && b == -c)) {
        return None;
    }
    let scale = a.abs().max(b.abs());
    // The translation is already in device pixels. Only local dimensions,
    // not the absolute layout origin, are scaled about that pivot.
    if !matches!(scale, 0.5 | 1. | 2. | 4. | 8.)
        || x.fract() != 0.
        || y.fract() != 0.
        || bounds.x.fract() != 0.
        || bounds.y.fract() != 0.
        || !integral(Rect::new(0., 0., bounds.width, bounds.height), scale)
    {
        return None;
    }
    let (end_x, end_y) = root.transform.transform_point(bounds.width, bounds.height);
    Some((
        [
            x.min(end_x),
            y.min(end_y),
            (x - end_x).abs(),
            (y - end_y).abs(),
        ],
        scale,
    ))
}

fn integral(rect: Rect, scale: f32) -> bool {
    rect.width * scale >= 2.
        && rect.height * scale >= 2.
        && [rect.x, rect.y, rect.width, rect.height]
            .into_iter()
            .all(|v| v.abs() <= 65536. && (v * scale).fract() == 0.)
}

fn eligible(node: &Node, layout: &LayoutNode) -> bool {
    Renderer::plain_paint_group(node, layout)
        && node.opacity() == 1.
        && !layout.allows_overflow()
        && !node.boolean(Prop::CLIP, false)
        && layout.child_clip_shape().is_none()
        && xrack_layout::corner_radii(node, layout.bounds) == [0.; 4]
        && (!node.properties.contains_key(Prop::BACKGROUND)
            || node.color(Prop::BACKGROUND).is_some())
}

fn local_bounds(layout: &LayoutNode, parent: Rect) -> Rect {
    let b = layout.bounds;
    Rect::new(b.x - parent.x, b.y - parent.y, b.width, b.height)
}

fn contained(layout: &LayoutNode, parent: Rect) -> bool {
    layout.visible
        && layout.local_transform().is_identity()
        && layout.bounds.intersect(parent) == layout.bounds
        && layout.clip.intersect(layout.bounds) == layout.bounds
        && layout.table_pane_clip().is_none()
}

// NodeChanges describes this item only. Both retained paths check the
// prepared placement independently, then visit children in paint order.
pub(super) fn paint_changed(old: &Node, next: &Node) -> bool {
    if old.shares_storage_with(next) {
        return false;
    }
    if old.kind != next.kind {
        return true;
    }
    let dirty = old.changes_to(next);
    dirty.paint || dirty.measure || dirty.transform || dirty.clip
}

// Compare copy-on-write identity and the prepared local placement. A path
// hash never proves that a new sibling, layout or reordered row is clean.
fn clean(old: &[Stamp], node: &Node, layout: &LayoutNode, scale: f32) -> bool {
    old.len() == node.children.len()
        && old.len() == layout.children.len()
        && old.len() == layout.paint_entry_count()
        && old.iter().zip(layout.paint_paths()).all(|(stamp, path)| {
            if path.as_slice() != [stamp.ordinal] {
                return false;
            }
            let child = &node.children[stamp.ordinal];
            let placed = &layout.children[stamp.ordinal];
            !paint_changed(&stamp.node, child)
                && contained(placed, layout.bounds)
                && stamp.bounds == local_bounds(placed, layout.bounds)
                && integral(stamp.bounds, scale)
                && clean(&stamp.children, child, placed, scale)
        })
}

fn record(node: &Node, layout: &LayoutNode, scale: f32, left: &mut usize) -> Option<Vec<Stamp>> {
    let Some(remaining) = left.checked_sub(node.children.len()) else {
        *left = 0;
        return None;
    };
    *left = remaining;
    if node.children.len() != layout.children.len()
        || node.children.len() != layout.paint_entry_count()
    {
        return None;
    }
    // A reordered root can keep exactly the same children and bounds.
    // Only retain direct child permutations. Projected paths need their
    // own row identity and must use the live traversal.
    layout
        .paint_paths()
        .map(|path| {
            let &[ordinal] = path.as_slice() else {
                return None;
            };
            let child = node.children.get(ordinal)?;
            let placed = layout.children.get(ordinal)?;
            let bounds = local_bounds(placed, layout.bounds);
            if !eligible(child, placed)
                || !contained(placed, layout.bounds)
                || !integral(bounds, scale)
            {
                return None;
            }
            Some(Stamp {
                ordinal,
                node: child.clone(),
                bounds,
                children: record(child, placed, scale, left)?,
            })
        })
        .collect()
}

impl Renderer {
    pub(crate) fn visit_tree(
        &mut self,
        root: &BatchRoot,
        node: &Node,
        layout: &LayoutNode,
    ) -> Visit {
        if self.cache_opaque_layers
            || !self.display_batching
            || self.rectangle_batches.disabled
            || self.retained_layers.vectors.opacity_passthrough
            || node.children.is_empty()
            || !eligible(node, layout)
            || layout.clip.intersect(layout.bounds) != layout.bounds
        {
            return Visit::Paint;
        }
        let Some((bounds, scale)) = placement(root, layout.bounds) else {
            return Visit::Paint;
        };
        let Some(marker) = self.canvas.fill_marker(bounds) else {
            return Visit::Paint;
        };
        let trees = &mut self.paint_trees;
        if trees.roots.len() >= MAX_ROOTS && !trees.roots.contains_key(&root.key) {
            return Visit::Paint;
        }
        let tree = trees.roots.entry(root.key).or_insert(Tree {
            seen: 0,
            retry: 0,
            admission: Admission::default(),
            content: None,
        });
        tree.seen = trees.epoch;
        if let Some(content) = &tree.content {
            if content.kind == node.kind
                && content.size == [layout.bounds.width, layout.bounds.height]
                && content.background == node.color(Prop::BACKGROUND)
                && clean(&content.children, node, layout, scale)
            {
                tree.admission.replay();
                self.canvas.replay_fills(marker, &content.fills);
                return Visit::Replay;
            }
            trees.bytes -= content.fills.bytes();
            tree.content = None;
            // During edits the ordinary path can keep the unchanged part of
            // the old mesh. Allow the new content to settle before recording.
            tree.retry = trees.epoch.saturating_add(tree.admission.changed());
        }
        if trees.epoch < tree.retry {
            return Visit::Paint;
        }
        if node.children.len() > tree.admission.limit(trees.bytes) {
            tree.retry = trees.epoch.saturating_add(
                tree.admission
                    .probe_larger(node.children.len(), trees.bytes),
            );
            return Visit::Paint;
        }
        tree.retry = trees.epoch.saturating_add(16);
        Visit::Record(scale, marker)
    }

    pub(crate) fn record_tree(
        &mut self,
        key: u64,
        scale: f32,
        marker: FillMarker,
        node: &Node,
        layout: &LayoutNode,
    ) {
        let Some(fills) = self.canvas.freeze_fills(marker) else {
            return;
        };
        let trees = &mut self.paint_trees;
        if trees.bytes + fills.bytes() > MAX_BYTES {
            return;
        }
        let Some(tree) = trees.roots.get_mut(&key) else {
            return;
        };
        let mut left = tree.admission.limit(trees.bytes);
        let Some(children) = record(node, layout, scale, &mut left) else {
            if left == 0 {
                tree.retry = trees.epoch.saturating_add(
                    tree.admission
                        .probe_larger(node.children.len(), trees.bytes),
                );
            }
            return;
        };
        trees.bytes += fills.bytes();
        tree.content = Some(Content {
            kind: node.kind,
            background: node.color(Prop::BACKGROUND),
            size: [layout.bounds.width, layout.bounds.height],
            children,
            fills,
        });
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;

    #[test]
    fn large_groups_probe_once_and_churn_has_bounded_backoff() {
        let mut hint = Admission::default();
        assert_eq!(hint.limit(0), USUAL_NODES);
        assert_eq!(hint.probe_larger(1200, 0), 1);
        assert_eq!(hint.limit(0), LARGE_NODES);
        assert_eq!(hint.limit(MAX_BYTES), USUAL_NODES);
        assert_eq!(hint.changed(), 3);
        assert_eq!(hint.changed(), 6);
        assert_eq!(hint.limit(0), USUAL_NODES);
        for _ in 0..30 {
            assert!(hint.changed() <= 24);
        }
        for _ in 0..8 {
            hint.replay();
        }
        assert_eq!(hint.limit(0), LARGE_NODES);
        assert_eq!(hint.changed(), 3);
        assert_eq!(Admission::default().probe_larger(LARGE_NODES + 1, 0), 16);
    }
}
