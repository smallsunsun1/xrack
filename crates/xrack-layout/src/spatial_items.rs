use xrack_runtime::{
    ItemKind, Node, Point2D, Value,
    scene_effect::viewport_models,
    scene3d::{SceneCamera, SceneModel, ScenePanelBounds, SceneTextureHit, SceneUiHit, SpatialPanelPlane},
};

use crate::LayoutNode;

#[doc(hidden)]
pub struct SpatialItem<'a> {
    pub node: &'a Node,
    pub layout: &'a LayoutNode,
    pub path: Vec<usize>,
    pub name: &'a str,
    pub source_name: &'a str,
    pub plane: SpatialPanelPlane,
}

impl SpatialItem<'_> {
    fn bounds(&self, camera: &SceneCamera) -> ScenePanelBounds {
        ScenePanelBounds {
            plane: self.plane.for_camera(camera),
            size: [self.layout.bounds.width, self.layout.bounds.height],
        }
    }
}

#[doc(hidden)]
pub fn spatial_items<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    camera: &SceneCamera,
) -> Vec<SpatialItem<'a>> {
    let mut items = spatial_items_for_layers(view, layout, camera.layer_mask());
    if !items.is_empty()
        && let Some(Value::SceneObjects(model)) = view.properties.get("model")
    {
        let filter = model.spatial_item_filter(camera, viewport_models(view));
        items.retain(|panel| filter(panel.name, panel.source_name));
    }
    items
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
                && let Some(plane) = SpatialPanelPlane::for_node(model, node, name)
            {
                results.push(SpatialItem {
                    node,
                    layout,
                    name,
                    source_name: node.text("__xr-spatial-source-name").unwrap_or(name),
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

#[doc(hidden)]
pub fn pick_spatial_item<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    camera: &SceneCamera,
    point: Point2D,
) -> Option<(SpatialItem<'a>, [f32; 2])> {
    match pick_viewport_ui(view, layout, camera, point)? {
        ViewportUi::Panel(panel, position) => Some((panel, position)),
        _ => None,
    }
}

pub(crate) enum ViewportUi<'a> {
    Panel(SpatialItem<'a>, [f32; 2]),
    Texture(SceneTextureHit),
    Blocked,
}

pub(crate) fn pick_viewport_ui<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    camera: &SceneCamera,
    point: Point2D,
) -> Option<ViewportUi<'a>> {
    let Some(Value::SceneObjects(model)) = view.properties.get("model") else {
        return None;
    };
    let panels = spatial_items(view, layout, camera);
    let textures = view.boolean("texture-input", false);
    if !textures && panels.is_empty() {
        return None;
    }
    match camera.viewport_ui_at(
        model,
        viewport_models(view),
        point,
        panels.iter().map(|panel| panel.bounds(camera)),
        textures,
    )? {
        SceneUiHit::Panel { index, position } => {
            Some(ViewportUi::Panel(panels.into_iter().nth(index)?, position))
        }
        SceneUiHit::Texture(hit) => Some(ViewportUi::Texture(hit)),
        SceneUiHit::Blocked => Some(ViewportUi::Blocked),
    }
}

pub(crate) fn viewport_panel_bounds(view: &Node, layout: &LayoutNode) -> Vec<ScenePanelBounds> {
    if !view.boolean("__xr-spatial-ui", false) {
        return Vec::new();
    }
    let rect = layout.bounds;
    let Some(camera) = SceneCamera::for_view(view, [rect.width.into(), rect.height.into()]) else {
        return Vec::new();
    };
    spatial_items(view, layout, &camera)
        .iter()
        .map(|panel| panel.bounds(&camera))
        .collect()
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
