//! Inspect the prepared spatial scene used to render the current preview frame.

use std::collections::BTreeMap;

use serde::Serialize;
use xrack_layout::{LayoutNode, Point};
use xrack_runtime::{
    ItemKind, Length, Node, Point2D, SceneFeature, Value,
    scene_effect::SceneScissor,
    scene3d::{
        SceneCamera, SceneInspectionCollider, SceneInspectionSource, inspect_scene_transform,
        inspect_scene_view,
    },
};

const MAX_VIEWPORTS: usize = 16;
const MAX_NODES: usize = 2048;

#[derive(Debug, Serialize)]
struct Source {
    file: String,
    line: i64,
    column: i64,
}

impl From<SceneInspectionSource> for Source {
    fn from(source: SceneInspectionSource) -> Self {
        Self {
            file: source.file.to_string(),
            line: source.line,
            column: source.column,
        }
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
    #[serde(skip)]
    source: Option<SceneInspectionSource>,
    #[serde(skip)]
    collider: Option<SceneInspectionCollider>,
}

struct Authored<'a> {
    node: &'a Node,
    parent: String,
}

fn authored_scene(view: &Node) -> BTreeMap<String, Authored<'_>> {
    fn collect<'a>(parent: &str, node: &'a Node, result: &mut BTreeMap<String, Authored<'a>>) {
        for (index, child) in node.children.iter().enumerate() {
            if !child.kind.is_spatial() || child.mounted_spatial_reference().is_some() {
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

fn viewport_rows(
    view: &Node,
    layout: &LayoutNode,
    authored: &BTreeMap<String, Authored<'_>>,
) -> Vec<TreeRow> {
    let prepared = match view.properties.get("model") {
        Some(Value::SceneObjects(model)) => SceneCamera::for_view(
            view,
            [layout.bounds.width.into(), layout.bounds.height.into()],
        )
        .map_or_else(
            || model.inspection_nodes(),
            |camera| model.inspection_nodes_for_camera(&camera),
        ),
        _ => Vec::new(),
    };
    // Keep row indices for each composed scene part, even when its names repeat.
    let positions: BTreeMap<_, _> = prepared
        .iter()
        .enumerate()
        .map(|(index, node)| (node.row, index))
        .collect();
    let mut rows: Vec<_> = prepared
        .iter()
        .map(|item| TreeRow {
            parent: item.parent.and_then(|row| positions.get(&row).copied()),
            kind: item.kind,
            row: Some(item.row),
            id: item.id.clone(),
            visible: item.visible,
            world_position: Some(item.world_position),
            source: item
                .details
                .as_ref()
                .and_then(|details| details.source.clone()),
            collider: None,
        })
        .collect();
    // Collider children share their parent's row address. The child path
    // distinguishes the shapes of the same model without adding geometry rows.
    for (parent, item) in prepared.into_iter().enumerate() {
        if let Some(details) = item.details {
            rows.extend(details.colliders.iter().map(|shape| TreeRow {
                id: format!("{}/{}", item.id, shape.name),
                row: Some(item.row),
                parent: Some(parent),
                kind: "CollisionShape3D",
                visible: item.visible && shape.visible,
                world_position: None,
                source: shape.source.clone(),
                collider: Some(shape.clone()),
            }));
        }
    }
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
                source: SceneInspectionSource::from_node(entry.node),
                collider: None,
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
            let mut nodes = viewport_rows(node, layout, &authored_scene(node));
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
    let selected = viewport_rows(view, layout, &authored)
        .into_iter()
        .find(|entry| entry.id == id && entry.row == row)?;
    let gizmo = row
        .filter(|_| selected.visible && selected.collider.is_none())
        .and_then(|row| {
            inspect_scene_transform(
                view,
                [layout.bounds.width.into(), layout.bounds.height.into()],
                row,
            )
        });
    let details = mounted_panel(view, row)
        .or_else(|| matching_authored(&authored, id, selected.source.as_ref()));
    let properties = selected.collider.as_ref().map_or_else(
        || object_properties(view, details, row),
        collider_properties,
    );
    Some(InspectedSceneObject {
        id: selected.id,
        viewport: view.element_id().map(str::to_owned),
        viewport_path: path.to_vec(),
        row,
        kind: Some(selected.kind),
        hit_position: selected.world_position.map(|point| point.map(f64::from)),
        instance: false,
        source: selected
            .source
            .or_else(|| details.and_then(SceneInspectionSource::from_node))
            .map(Source::from),
        properties,
        translation: gizmo.map(|gizmo| window_transform(layout, gizmo)),
    })
}

fn mounted_panel(view: &Node, row: Option<u32>) -> Option<&Node> {
    let Some(Value::SceneObjects(model)) = view.properties.get("model") else {
        return None;
    };
    let reference = model.node_reference(i64::from(row?));
    view.children
        .iter()
        .find(|child| child.mounted_spatial_reference() == Some(reference.as_str()))
}

fn matching_authored<'a>(
    authored: &BTreeMap<String, Authored<'a>>,
    id: &str,
    source: Option<&SceneInspectionSource>,
) -> Option<&'a Node> {
    let entry = authored.get(id)?.node;
    source
        .is_none_or(|source| SceneInspectionSource::from_node(entry).as_ref() == Some(source))
        .then_some(entry)
}

fn collider_properties(shape: &SceneInspectionCollider) -> Vec<(&'static str, String)> {
    let [x, y, z, w] = shape.orientation.components();
    vec![
        ("shape", shape.shape.clone()),
        (
            "position",
            format!(
                "{:.3}, {:.3}, {:.3}",
                shape.position.x, shape.position.y, shape.position.z
            ),
        ),
        (
            "size",
            format!(
                "{:.3}, {:.3}, {:.3}",
                shape.size.x, shape.size.y, shape.size.z
            ),
        ),
        ("orientation", format!("{x:.3}, {y:.3}, {z:.3}, {w:.3}")),
        ("visible", shape.visible.to_string()),
    ]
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
        if let Some(object) = model.inspection_object(row) {
            let controls = [
                ("depth-bias", object.depth_bias().to_string()),
                (
                    "motion-vector-enabled",
                    object.motion_vector_enabled().to_string(),
                ),
                (
                    "motion-vector-scale",
                    object.motion_vector_scale().to_string(),
                ),
            ];
            properties.retain(|(key, _)| controls.iter().all(|(name, _)| key != name));
            properties.extend(controls);
        }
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
                Value::Length(value) => format!("{}px", value.0),
                Value::Point2D(point) => format!("{}px, {}px", point.x.0, point.y.0),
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
    root_layout: &LayoutNode,
    point: Point,
    parent: bool,
) -> Option<InspectedSceneObject> {
    let (view, layout, local, path) =
        xrack_layout::inspection_scene_view(node, root_layout, point, &mut Vec::new())?;
    let point = Point2D::new(
        Length((local.x - layout.bounds.x).into()),
        Length((local.y - layout.bounds.y).into()),
    );
    if !parent
        && view.boolean("__xr-spatial-ui", false)
        && !SceneScissor::for_view(view).is_some_and(|clip| !clip.contains([point.x.0, point.y.0]))
        && let Some(Value::SceneObjects(model)) = view.properties.get("model")
        && let Some(camera) = SceneCamera::for_view(
            view,
            [layout.bounds.width.into(), layout.bounds.height.into()],
        )
        && let Some((panel, [x, y])) = xrack_layout::pick_spatial_item(view, layout, &camera, point)
        && let Some(row) = model
            .named_row(panel.name)
            .and_then(|row| u32::try_from(row).ok())
        && let Some(mut selected) = select(node, root_layout, &path, Some(row), panel.source_name)
    {
        let [origin, right, down] = panel.plane.for_camera(&camera);
        selected.hit_position = Some(std::array::from_fn(|axis| {
            f64::from(origin[axis] + right[axis] * x + down[axis] * y)
        }));
        return Some(selected);
    }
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
    let source = match (row, view.properties.get("model")) {
        (Some(row), Some(Value::SceneObjects(model))) => model.inspection_source(row),
        _ => None,
    };
    let details = matching_authored(&authored, &id, source.as_ref());
    Some(InspectedSceneObject {
        id,
        viewport: view.element_id().map(str::to_owned),
        viewport_path: path,
        row,
        kind: details.map(|node| node.kind.name()),
        hit_position: Some([hit.position.x, hit.position.y, hit.position.z]),
        instance: hit.instance_index >= 0,
        source: source
            .or_else(|| details.and_then(SceneInspectionSource::from_node))
            .map(Source::from),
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
    fn scene_tree_distinguishes_mounted_colliders_and_uses_unsaved_dependencies()
    -> Result<(), Box<dyn std::error::Error>> {
        let main = r#"
import { Left } from "left.xr";
import { Right } from "right.xr";
export component Workshop inherits Window {
    width: 320px; height: 180px;
    left := Loader3D { position: Point3D.new(-1, 0, 0); Left {} }
    right := Loader3D { position: Point3D.new(1, 0, 0); Right {} }
    front := SceneView3D {
        width: 320px; height: 180px;
        model <- Scene3D.combine(left.scene-model, right.scene-model);
    }
}
"#;
        let left = r#"
export component Left inherits SceneView3D {
    barrier := Model3D {
        mesh: "primitive:box";
        proxy := CollisionShape3D { size: Vector3D.new(0.5, 2, 1); }
    }
}
"#;
        let disk_right = left.replace("component Left", "component Right").replace(
            "size: Vector3D.new(0.5",
            "visible: false; size: Vector3D.new(1",
        );
        let unsaved_right = disk_right.replace("new(1, 2, 1)", "new(1.5, 2, 1)");
        let directory = std::env::var_os("TEST_TMPDIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!(
                "xrack-mounted-collider-tree-{}",
                std::process::id()
            ));
        std::fs::create_dir_all(&directory)?;
        let directory = directory.canonicalize()?;
        let entry = directory.join("main.xr");
        let left_file = directory.join("left.xr");
        let right_file = directory.join("right.xr");
        std::fs::write(&entry, main)?;
        std::fs::write(&left_file, left)?;
        std::fs::write(&right_file, disk_right)?;
        let mut host = crate::Host {
            check: true,
            ..Default::default()
        };
        host.load(
            entry.to_str().ok_or("invalid preview test path")?,
            main,
            BTreeMap::from([(right_file.clone(), unsaved_right)]),
            None,
        )
        .map_err(|error| error.message)?;
        let root = host
            .pending
            .as_ref()
            .ok_or("missing prepared preview")?
            .instance
            .try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(320.0, 180.0), &mut Text);
        let tree = tree(&root, &layout);
        let viewport = tree
            .viewports
            .iter()
            .find(|view| view.id.as_deref() == Some("front"))
            .ok_or("missing mounted view")?;
        let shapes: Vec<_> = viewport
            .nodes
            .iter()
            .filter(|node| node.id == "barrier/proxy")
            .collect();
        assert_eq!(shapes.len(), 2);
        assert_ne!(shapes[0].row, shapes[1].row);
        assert!(shapes[0].visible);
        assert!(!shapes[1].visible);
        for (node, file, size) in [
            (shapes[0], left_file, "0.500, 2.000, 1.000"),
            (shapes[1], right_file, "1.500, 2.000, 1.000"),
        ] {
            let parent = node
                .parent
                .and_then(|index| viewport.nodes.get(index))
                .ok_or("missing owner")?;
            assert_eq!(parent.id, "barrier");
            assert_eq!(parent.row, node.row);
            let selected = select(&root, &layout, &viewport.path, node.row, &node.id)
                .ok_or("missing selection")?;
            assert!(selected.translation.is_none());
            assert!(selected.properties.contains(&("size", size.to_owned())));
            let source = selected.source.ok_or("missing collider declaration")?;
            assert_eq!(PathBuf::from(source.file), file);
            assert_eq!((source.line, source.column), (5, 9));
            let selected = select(&root, &layout, &viewport.path, parent.row, &parent.id)
                .ok_or("missing owner selection")?;
            assert_eq!(
                PathBuf::from(selected.source.ok_or("missing owner source")?.file),
                file
            );
        }
        std::fs::remove_dir_all(directory)?;
        Ok(())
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
