//! Inspect the prepared spatial scene used to render the current preview frame.

use std::collections::BTreeMap;

use serde::Serialize;
use xrack_layout::{LayoutNode, Point};
use xrack_runtime::{
    ItemKind, Length, Node, Point2D, SceneFeature, Value,
    scene3d::{inspect_scene_transform, inspect_scene_view},
};

const MAX_VIEWPORTS: usize = 16;
const MAX_NODES: usize = 2048;

#[derive(Debug, Serialize)]
struct Source {
    file: String,
    line: i64,
    column: i64,
}

impl Source {
    fn for_node(node: &Node) -> Option<Self> {
        let file = node.text("__xr-editor-file")?;
        let line = node.int("__xr-editor-line")?;
        let column = node.int("__xr-editor-column")?;
        (line > 0 && column > 0).then(|| Self {
            file: file.to_owned(),
            line,
            column,
        })
    }
}

#[derive(Debug, Serialize)]
pub(super) struct InspectedSceneObject {
    id: String,
    viewport: Option<String>,
    viewport_path: Vec<usize>,
    row: Option<u32>,
    kind: Option<&'static str>,
    hit_position: Option<[f64; 3]>,
    instance: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<Source>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    properties: Vec<(&'static str, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<InspectedTranslation>,
}

#[derive(Debug, Serialize)]
struct InspectedTranslation {
    origin: [f32; 2],
    axes: [InspectedAxis; 3],
    scale_axes: [InspectedAxis; 3],
    local_limit: f64,
}

#[derive(Debug, Serialize)]
struct InspectedAxis {
    screen_delta: [f32; 2],
    perspective: f64,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct SceneTree {
    viewports: Vec<ViewportTree>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct ViewportTree {
    path: Vec<usize>,
    id: Option<String>,
    nodes: Vec<TreeRow>,
}

#[derive(Debug, Serialize)]
struct TreeRow {
    id: String,
    row: Option<u32>,
    parent: Option<usize>,
    kind: &'static str,
    visible: bool,
    #[serde(skip)]
    world_position: Option<[f32; 3]>,
}

struct Authored<'a> {
    node: &'a Node,
    parent: String,
}

fn authored_scene(view: &Node) -> BTreeMap<String, Authored<'_>> {
    fn collect<'a>(parent: &str, node: &'a Node, result: &mut BTreeMap<String, Authored<'a>>) {
        for (index, child) in node.children.iter().enumerate() {
            if !child.kind.is_spatial() {
                continue;
            }
            let name = child.spatial_child_name(parent, index);
            if child.kind != ItemKind::Item2D {
                collect(&name, child, result);
            }
            result.insert(
                name,
                Authored {
                    node: child,
                    parent: parent.to_owned(),
                },
            );
        }
    }
    let mut result = BTreeMap::new();
    collect("", view, &mut result);
    result
}

fn viewport_rows(view: &Node, authored: &BTreeMap<String, Authored<'_>>) -> Vec<TreeRow> {
    let prepared = match view.properties.get("model") {
        Some(Value::SceneObjects(model)) => model.inspection_nodes(),
        _ => Vec::new(),
    };
    // Keep row indices for each composed scene part, even when its names repeat.
    let positions: BTreeMap<_, _> = prepared
        .iter()
        .enumerate()
        .map(|(index, node)| (node.row, index))
        .collect();
    let mut rows: Vec<_> = prepared
        .into_iter()
        .map(|item| TreeRow {
            parent: item.parent.and_then(|row| positions.get(&row).copied()),
            kind: authored
                .get(&item.id)
                .map_or(item.kind, |entry| entry.node.kind.name()),
            row: Some(item.row),
            id: item.id,
            visible: item.visible,
            world_position: Some(item.world_position),
        })
        .collect();
    // Explicitly hidden typed declarations are useful for navigation even
    // when they have no row in the current prepared model.
    let mut ids: BTreeMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, entry)| (entry.id.clone(), i))
        .collect();
    for (id, entry) in authored {
        if !ids.contains_key(id) {
            ids.insert(id.clone(), rows.len());
            rows.push(TreeRow {
                id: id.clone(),
                row: None,
                parent: ids.get(&entry.parent).copied(),
                kind: entry.node.kind.name(),
                visible: false,
                world_position: None,
            });
        }
    }
    rows
}

pub(super) fn tree(node: &Node, layout: &LayoutNode) -> SceneTree {
    fn visit(
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        remaining: &mut usize,
        tree: &mut SceneTree,
    ) {
        if !layout.visible || !node.contains_scene_feature(SceneFeature::SceneViewport) {
            return;
        }
        if node.kind == ItemKind::SceneView3D {
            if tree.viewports.len() >= MAX_VIEWPORTS || *remaining == 0 {
                tree.truncated = true;
                return;
            }
            let mut nodes = viewport_rows(node, &authored_scene(node));
            tree.truncated |= nodes.len() > *remaining;
            nodes.truncate(*remaining);
            *remaining -= nodes.len();
            tree.viewports.push(ViewportTree {
                path: path.clone(),
                id: node.element_id().map(str::to_owned),
                nodes,
            });
        }
        for (index, child, item) in layout.children_in_paint_order(node) {
            path.push(index);
            visit(child, item, path, remaining, tree);
            path.pop();
        }
    }
    let mut result = SceneTree::default();
    let mut remaining = MAX_NODES;
    visit(node, layout, &mut Vec::new(), &mut remaining, &mut result);
    result
}

pub(super) fn select(
    root: &Node,
    layout: &LayoutNode,
    path: &[usize],
    row: Option<u32>,
    id: &str,
) -> Option<InspectedSceneObject> {
    let view = root.at_path(path)?;
    let layout = layout.at_path(path)?;
    if !layout.visible || view.kind != ItemKind::SceneView3D {
        return None;
    }
    let authored = authored_scene(view);
    let selected = viewport_rows(view, &authored)
        .into_iter()
        .find(|entry| entry.id == id && entry.row == row)?;
    let gizmo = row.and_then(|row| {
        inspect_scene_transform(
            view,
            [layout.bounds.width.into(), layout.bounds.height.into()],
            row,
        )
    });
    let details = authored.get(id).map(|entry| entry.node);
    Some(InspectedSceneObject {
        id: selected.id,
        viewport: view.element_id().map(str::to_owned),
        viewport_path: path.to_vec(),
        row,
        kind: Some(selected.kind),
        hit_position: selected.world_position.map(|point| point.map(f64::from)),
        instance: false,
        source: details.and_then(Source::for_node),
        properties: object_properties(view, details, row),
        translation: gizmo.map(|gizmo| window_transform(layout, gizmo)),
    })
}

fn object_properties(
    view: &Node,
    authored: Option<&Node>,
    row: Option<u32>,
) -> Vec<(&'static str, String)> {
    let mut properties = authored.map_or_else(Vec::new, authored_properties);
    if let Some(row) = row
        && let Some(Value::SceneObjects(model)) = view.properties.get("model")
    {
        let slots = model.inspection_material_slots(row);
        if !slots.is_empty() {
            properties.push(("Material slots", slots.join(", ")));
        }
    }
    properties
}

fn authored_properties(node: &Node) -> Vec<(&'static str, String)> {
    node.properties
        .iter()
        .filter_map(|(&key, value)| {
            if key.starts_with("__") {
                return None;
            }
            let display = match value {
                Value::Bool(value) => value.to_string(),
                Value::Int(value) => value.to_string(),
                Value::Float(value) => value.to_string(),
                Value::Color(value) => format!("#{:08x}", value.0),
                Value::String(value) => value.chars().take(160).collect(),
                Value::Point3D(value) => format!("{:.3}, {:.3}, {:.3}", value.x, value.y, value.z),
                Value::Vector3D(value) => format!("{:.3}, {:.3}, {:.3}", value.x, value.y, value.z),
                _ => return None,
            };
            Some((key, display))
        })
        .take(32)
        .collect()
}

pub(super) fn pick(
    node: &Node,
    layout: &LayoutNode,
    point: Point,
    parent: bool,
) -> Option<InspectedSceneObject> {
    let (view, layout, local, path) = xrack_layout::inspection_scene_view(node, layout, point, &mut Vec::new())?;
    let point = Point2D::new(
        Length((local.x - layout.bounds.x).into()),
        Length((local.y - layout.bounds.y).into()),
    );
    let (hit, selected_parent, gizmo) = inspect_scene_view(
        view,
        [layout.bounds.width.into(), layout.bounds.height.into()],
        point,
        parent,
    );
    if !hit.valid || hit.object_id.is_empty() {
        return None;
    }
    let row = if let Some(parent) = selected_parent.as_deref() {
        match view.properties.get("model") {
            Some(Value::SceneObjects(model)) => model
                .named_row(parent)
                .and_then(|row| u32::try_from(row).ok()),
            _ => None,
        }
    } else {
        u32::try_from(hit.row_index).ok()
    };
    let id = selected_parent.unwrap_or_else(|| hit.object_id.clone());
    let authored = authored_scene(view);
    let details = authored.get(&id).map(|entry| entry.node);
    Some(InspectedSceneObject {
        id,
        viewport: view.element_id().map(str::to_owned),
        viewport_path: path,
        row,
        kind: details.map(|node| node.kind.name()),
        hit_position: Some([hit.position.x, hit.position.y, hit.position.z]),
        instance: hit.instance_index >= 0,
        source: details.and_then(Source::for_node),
        properties: object_properties(view, details, row),
        translation: gizmo.map(|gizmo| window_transform(layout, gizmo)),
    })
}

fn window_transform(
    layout: &LayoutNode,
    gizmo: xrack_runtime::scene3d::SceneTranslationGizmo,
) -> InspectedTranslation {
    let local = Point {
        x: layout.bounds.x + gizmo.origin.x.0 as f32,
        y: layout.bounds.y + gizmo.origin.y.0 as f32,
    };
    let origin = layout.map_to_window(local);
    let window_axis = |axis: xrack_runtime::scene3d::SceneTranslationAxis| {
        let projected = layout.map_to_window(Point {
            x: local.x + axis.screen_delta[0] as f32,
            y: local.y + axis.screen_delta[1] as f32,
        });
        InspectedAxis {
            screen_delta: [projected.x - origin.x, projected.y - origin.y],
            perspective: axis.perspective,
        }
    };
    InspectedTranslation {
        origin: [origin.x, origin.y],
        axes: gizmo.axes.map(window_axis),
        scale_axes: gizmo.scale_axes.map(window_axis),
        local_limit: gizmo.local_limit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use xrack_layout::{Size, TextMeasurer};

    struct Text;

    impl TextMeasurer for Text {
        fn measure(&mut self, text: &str, size: f32, max_width: f32) -> Size {
            Size::new((text.len() as f32 * size * 0.5).min(max_width), size)
        }
    }

    #[test]
    fn scene_tree_selects_composed_rows_and_hidden_imported_nodes() {
        let main = r#"
import { Rig } from "rig.xr";
struct Actor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    color: color,
}
export component Workshop inherits Window {
    width: 320px; height: 180px;
    front := SceneView3D {
        width: 320px; height: 160px;
        model: [Actor { id: "legacy", mesh: "primitive:box", x: -1, y: 0, z: 0,
            scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0, color: #fff }];
        rig := Rig {}
        eye := Camera3D { position: Point3D.new(0, 0, 6); }
    }
    side := SceneView3D { width: 120px; height: 100px; }
}
"#;
        let dependency = r#"
export component Rig inherits Node3D {
    wheel := Model3D { mesh: "primitive:box"; }
    lamp := Light3D { visible: false; intensity: 1.5; }
    probe := ReflectionProbe3D { capture-size: 32; }
}
"#;
        let mut host = crate::Host {
            check: true,
            ..Default::default()
        };
        let directory = std::env::var_os("TEST_TMPDIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!("xrack-spatial-tree-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let directory = directory.canonicalize().unwrap();
        let entry = directory.join("main.xr");
        let imported = directory.join("rig.xr");
        std::fs::write(&entry, main).unwrap();
        std::fs::write(&imported, dependency).unwrap();
        host.load(entry.to_str().unwrap(), main, BTreeMap::new(), None)
            .unwrap();
        let root = host
            .pending
            .as_ref()
            .unwrap()
            .instance
            .try_render()
            .unwrap();
        let layout = xrack_layout::layout(&root, Size::new(320.0, 180.0), &mut Text);
        let tree = tree(&root, &layout);
        let front = tree
            .viewports
            .iter()
            .find(|view| view.id.as_deref() == Some("front"))
            .unwrap();
        assert_eq!(tree.viewports.len(), 2);
        assert!(!tree.truncated);
        let row = |id| front.nodes.iter().find(|node| node.id == id).unwrap();
        assert_eq!(row("legacy").kind, "Model3D");
        assert_eq!(row("eye").kind, "Camera3D");
        assert_eq!(row("rig/probe").kind, "ReflectionProbe3D");
        let wheel = row("rig/wheel");
        assert_eq!(front.nodes[wheel.parent.unwrap()].id, "rig");
        assert!(wheel.row.unwrap() > row("legacy").row.unwrap());
        let selected = select(&root, &layout, &front.path, wheel.row, &wheel.id).unwrap();
        assert_eq!(PathBuf::from(selected.source.unwrap().file), imported);
        assert!(selected.translation.is_some());
        assert!(select(&root, &layout, &front.path, wheel.row, "legacy").is_none());
        let lamp = row("rig/lamp");
        assert!(!lamp.visible);
        assert_eq!(lamp.row, None);
        assert_eq!(front.nodes[lamp.parent.unwrap()].id, "rig");
        let selected = select(&root, &layout, &front.path, lamp.row, &lamp.id).unwrap();
        assert!(selected.translation.is_none());
        assert!(selected.source.is_some());
        assert!(selected.properties.contains(&("intensity", "1.5".into())));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
