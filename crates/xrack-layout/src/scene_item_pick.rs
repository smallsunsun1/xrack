//! Visual child picking from a captured source's prepared layout.
use crate::{ClipChain, LayoutNode, LayoutSpace, Point, Rect, Transform2D, WindowSpace};
use std::{any::Any, rc::Rc, sync::Arc};
use xrack_runtime::{
    ItemKind, Length, Node, Point2D, is_window_overlay,
    scene3d::{SceneItemChildHit, SceneItemPicker, SceneItemPicking},
};

#[derive(PartialEq)]
struct Picker {
    source_to_window: Transform2D<LayoutSpace, WindowSpace>,
    children: Vec<PlacedChild>,
}

#[derive(PartialEq)]
struct PlacedChild {
    id: Option<Arc<str>>,
    kind: ItemKind,
    bounds: Rect,
    clip: Rect,
    ancestor_clips: Option<Rc<ClipChain>>,
    window_to_layout: Transform2D<WindowSpace, LayoutSpace>,
    overflow: bool,
    children: Vec<PlacedChild>,
}

pub(crate) fn snapshot(source: &Node, layout: &LayoutNode) -> Option<SceneItemPicker> {
    let children = children_in_hit_order(source, layout);
    (!children.is_empty()).then(|| {
        SceneItemPicker::new(Picker {
            source_to_window: layout.world_transform(),
            children,
        })
    })
}

fn children_in_hit_order(node: &Node, layout: &LayoutNode) -> Vec<PlacedChild> {
    layout
        .paint_entries(node)
        .rev()
        .filter_map(|(_, node, layout)| PlacedChild::new(node, layout))
        .collect()
}

impl PlacedChild {
    fn new(node: &Node, layout: &LayoutNode) -> Option<Self> {
        if !layout.visible
            || node.is_control_part()
            || node.scene_texture_only()
            || node.kind.is_spatial()
            || is_window_overlay(node.kind)
        {
            return None;
        }
        Some(Self {
            id: node
                .shared_element_id()
                .or_else(|| node.element_id().map(Arc::from)),
            kind: node.kind,
            bounds: layout.bounds,
            clip: layout.clip,
            ancestor_clips: layout.ancestor_shapes.clone(),
            window_to_layout: layout.inverse_transform()?,
            overflow: layout.allows_overflow(),
            children: children_in_hit_order(node, layout),
        })
    }

    fn pick(&self, window: Point) -> Option<SceneItemChildHit> {
        let layout = self.window_to_layout.map_point(window);
        let inside = self.bounds.contains(layout);
        if !(inside || self.overflow)
            || !self.clip.contains(layout)
            || self
                .ancestor_clips
                .as_deref()
                .is_some_and(|clip| !clip.contains(window))
        {
            return None;
        }
        self.children
            .iter()
            .find_map(|child| child.pick(window))
            .or_else(|| {
                inside.then(|| SceneItemChildHit {
                    id: self.id.clone(),
                    kind: self.kind,
                    position: Point2D::new(
                        Length(f64::from(layout.x - self.bounds.x)),
                        Length(f64::from(layout.y - self.bounds.y)),
                    ),
                })
            })
    }
}

impl SceneItemPicking for Picker {
    fn pick(&self, [x, y]: [f32; 2]) -> Option<SceneItemChildHit> {
        let window = self.source_to_window.map_point(Point { x, y });
        self.children.iter().find_map(|child| child.pick(window))
    }

    fn same_geometry(&self, other: &dyn Any) -> bool {
        other.downcast_ref::<Self>() == Some(self)
    }
}
