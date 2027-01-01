use std::sync::Arc;
use xrack_runtime::{
    ItemKind, Node, Point2D,
    scene_effect::{CaptureModels, viewport_models},
    scene3d::{
        SCENE_PANEL_SOURCE_PREFIX, SceneCamera, SceneInputView, SceneModel, ScenePanelBounds,
        SceneQueryPanel, SceneTextureHit, SceneUiHit, SpatialPanelPlane,
    },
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
    #[doc(hidden)]
    pub fn bounds(&self, camera: &SceneCamera) -> ScenePanelBounds {
        let size = [self.layout.bounds.width, self.layout.bounds.height];
        ScenePanelBounds {
            plane: self.plane.for_camera(camera, size),
            size,
            section_rank: self.plane.section_rank(),
        }
    }

    pub(crate) fn controller_row(&self, model: &SceneModel) -> Option<i64> {
        if self.layout.enabled && self.node.boolean("controller-input", false) && self.pickable() {
            model.named_row(self.name)
        } else {
            None
        }
    }

    fn pickable(&self) -> bool {
        self.node.boolean("pickable", true)
    }

    fn controller_source(&self, model: &SceneModel) -> Option<Arc<str>> {
        let row = self.controller_row(model)?;
        let reference = model.node_reference(row);
        (!reference.is_empty()).then(|| format!("{SCENE_PANEL_SOURCE_PREFIX}{reference}").into())
    }
}

#[doc(hidden)]
pub fn spatial_items<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    camera: &SceneCamera,
) -> Vec<SpatialItem<'a>> {
    filtered_panels(view, layout, camera, viewport_models(view))
}

#[doc(hidden)]
pub fn input_panels<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    input: &SceneInputView,
) -> Vec<SpatialItem<'a>> {
    if !input.renderables.includes_item_2d() {
        return Vec::new();
    }
    filtered_panels(view, layout, input.lod_camera(), input.models.as_ref())
}

fn filtered_panels<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    camera: &SceneCamera,
    models: Option<&CaptureModels>,
) -> Vec<SpatialItem<'a>> {
    let mut items = spatial_items_for_layers(view, layout, camera.layer_mask());
    if !items.is_empty()
        && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
    {
        let filter = model.spatial_item_filter(camera, models);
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
            if !layout.visible {
                continue;
            }
            if node.is_repeat_group() {
                path.push(slot);
                visit(node, layout, model, layer_mask, path, results);
                path.pop();
                continue;
            }
            if !node.kind.is_spatial() {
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
        && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
    {
        visit(view, layout, model, layers, &mut Vec::new(), &mut items);
    }
    items
}

#[doc(hidden)]
pub fn pick_spatial_item<'a>(
    view: &'a Node,
    layout: &'a LayoutNode,
    input: &SceneInputView,
    point: Point2D,
) -> Option<(SpatialItem<'a>, [f32; 2])> {
    match pick_viewport_ui(view, layout, input, point)? {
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
    input: &SceneInputView,
    point: Point2D,
) -> Option<ViewportUi<'a>> {
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return None;
    };
    let mut panels = input_panels(view, layout, input);
    panels.retain(SpatialItem::pickable);
    let textures = view.boolean("texture-input", false);
    if !textures && panels.is_empty() {
        return None;
    }
    let panel_camera = input.panel_camera();
    match input.viewport_ui_at(
        model,
        point,
        panels.iter().map(|panel| panel.bounds(&panel_camera)),
        textures,
    )? {
        SceneUiHit::Panel { index, position } => {
            Some(ViewportUi::Panel(panels.into_iter().nth(index)?, position))
        }
        SceneUiHit::Texture(hit) => Some(ViewportUi::Texture(hit)),
        SceneUiHit::Blocked => Some(ViewportUi::Blocked),
    }
}

pub(crate) fn viewport_panel_bounds(view: &Node, layout: &LayoutNode) -> Vec<SceneQueryPanel> {
    if !view.boolean("__xr-spatial-ui", false) {
        return Vec::new();
    }
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Vec::new();
    };
    let rect = layout.bounds;
    let Some(input) = SceneInputView::for_view(view, [rect.width.into(), rect.height.into()])
    else {
        return Vec::new();
    };
    let panel_camera = input.panel_camera();
    let input_enabled = layout.enabled && view.boolean("texture-input", false);
    input_panels(view, layout, &input)
        .iter()
        .filter(|panel| panel.pickable())
        .map(|panel| {
            let content = crate::scene_texture_input::visual_source(panel.node, panel.layout);
            SceneQueryPanel {
                bounds: panel.bounds(&panel_camera),
                id: panel.source_name.into(),
                row: model.named_row(panel.name).unwrap_or(-1),
                source: (input_enabled && content.is_some())
                    .then(|| panel.controller_source(model))
                    .flatten(),
                content,
            }
        })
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
                let Some(input) = SceneInputView::for_view(
                    view,
                    [item.bounds.width.into(), item.bounds.height.into()],
                ) else {
                    return false;
                };
                input_panels(view, item, &input)
                    .iter()
                    .any(|panel| panel.path == path[depth..] && panel.layout.enabled)
            })
        })
        .unwrap_or(false)
}
