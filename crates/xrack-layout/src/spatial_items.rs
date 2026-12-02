use xrack_runtime::{
    ItemKind, Node, Value,
    scene3d::{SceneCamera, SceneModel},
};

use crate::LayoutNode;

#[doc(hidden)]
pub struct SpatialItem<'a> {
    pub node: &'a Node,
    pub layout: &'a LayoutNode,
    pub path: Vec<usize>,
    pub name: &'a str,
    /// Origin, right and down in world space, per logical pixel.
    pub plane: [[f32; 3]; 3],
}

#[doc(hidden)]
pub fn spatial_items<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    camera: &SceneCamera,
) -> Vec<SpatialItem<'a>> {
    spatial_items_for_layers(view, layout, camera.layer_mask())
}

#[doc(hidden)]
pub fn spatial_items_for_layers<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    layers: u64,
) -> Vec<SpatialItem<'a>> {
    fn visit<'a>(
        parent: &'a Node,
        layout: &'a LayoutNode,
        model: &SceneModel,
        layer_mask: u64,
        path: &mut Vec<usize>,
        results: &mut Vec<SpatialItem<'a>>,
    ) {
        for (slot, node, layout) in layout.children_in_paint_order(parent) {
            if !node.kind.is_spatial() || !layout.visible {
                continue;
            }
            let Some(name) = node.text("__xr-spatial-name") else {
                continue;
            };
            path.push(slot);
            if node.kind != ItemKind::Item2D {
                visit(node, layout, model, layer_mask, path, results);
            } else if node.int("layers").unwrap_or(-1) as u64 & layer_mask != 0
                && layout.bounds.width > 0.0
                && layout.bounds.height > 0.0
                && let Some(plane) =
                    model.spatial_plane(name, node.number("units-per-pixel").unwrap_or(0.01) as f32)
            {
                results.push(SpatialItem {
                    node,
                    layout,
                    name,
                    path: path.clone(),
                    plane,
                });
            }
            path.pop();
        }
    }
    let mut items = Vec::new();
    if view.boolean("__xr-spatial-ui", false)
        && let Some(Value::SceneObjects(model)) = view.properties.get("model")
    {
        visit(view, layout, model, layers, &mut Vec::new(), &mut items);
    }
    items
}

/// Whether this item can be reached through its visible owning viewport.
#[doc(hidden)]
pub fn spatial_item_active(scene: &Node, layout: &LayoutNode, path: &[usize]) -> bool {
    (0..path.len())
        .rev()
        .find_map(|depth| {
            let prefix = &path[..depth];
            let view = scene.at_path(prefix)?;
            (view.kind == ItemKind::SceneView3D).then(|| {
                let Some(item) = layout
                    .at_path(prefix)
                    .filter(|item| item.visible && item.enabled)
                else {
                    return false;
                };
                let Some(camera) = SceneCamera::for_view(
                    view,
                    [item.bounds.width.into(), item.bounds.height.into()],
                ) else {
                    return false;
                };
                spatial_items(view, item, &camera)
                    .iter()
                    .any(|panel| panel.path == path[depth..] && panel.layout.enabled)
            })
        })
        .unwrap_or(false)
}
