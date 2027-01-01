//! Inspect the prepared spatial scene used to render the current preview frame.

use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Serialize};
use xrack_layout::{LayoutNode, Point, Rect, input_panels};
use xrack_runtime::{
    ItemKind, Length, Node, Point2D, SceneFeature,
    scene3d::{
        SceneInputView, SceneInspectionCollider, SceneInspectionSource, SceneInstanceInspection,
        SceneSelectionBounds, inspect_scene_instances, inspect_scene_section,
        inspect_scene_transform, inspect_scene_view,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    node_reference: Option<String>,
    kind: Option<&'static str>,
    hit_position: Option<[f64; 3]>,
    instance: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance_options: Option<InstanceOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance_anchor: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tree_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<Source>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    properties: Vec<(Cow<'static, str>, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<InspectedTranslation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outline: Option<[[f32; 2]; 4]>,
    #[serde(skip_serializing_if = "super::is_false")]
    frameable: bool,
    #[serde(skip_serializing_if = "super::is_false")]
    camera_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    section: Option<InspectedSection>,
}

#[derive(Debug, Serialize)]
struct InstanceOptions {
    count: usize,
    mesh_node: i64,
    index: i64,
}

impl From<&SceneInstanceInspection> for InstanceOptions {
    fn from(inspection: &SceneInstanceInspection) -> Self {
        Self {
            count: inspection.count,
            mesh_node: inspection.instance.mesh_node_index,
            index: inspection.instance.instance_index,
        }
    }
}

#[derive(Debug, Serialize)]
struct InspectedSection {
    index: i64,
    source_row: Option<u8>,
    source: Option<Source>,
    equation: [f32; 4],
    origin: [f32; 2],
    axis: InspectedAxis,
}

#[derive(Debug, Serialize)]
struct InspectedTranslation {
    origin: [f32; 2],
    axes: [InspectedAxis; 3],
    scale_axes: [InspectedAxis; 3],
    rotation_axes: [InspectedAxis; 3],
    yaw_horizontal: [f32; 2],
    quaternion_rotation: bool,
    scale_limits: [f64; 2],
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

#[derive(Clone, PartialEq)]
pub(super) struct ViewportIdentity {
    names: Vec<String>,
    source: Option<Arc<str>>,
}

#[derive(Deserialize)]
pub(super) struct ReloadSelection {
    viewport_path: Vec<usize>,
    row: Option<u32>,
    id: String,
    node_reference: Option<String>,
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
        for child in node.spatial_children() {
            if child.node.mounted_spatial_reference().is_some() {
                continue;
            }
            let name = child.name(parent);
            let child = child.node;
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
        Some(xrack_runtime::PropertyRef::SceneObjects(model)) => SceneInputView::for_view(
            view,
            [layout.bounds.width.into(), layout.bounds.height.into()],
        )
        .map_or_else(
            || model.inspection_nodes(),
            |input| model.inspection_nodes_for_camera(input.lod_camera()),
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

pub(super) fn restore_selection(
    previous: (&Node, &LayoutNode),
    next: (&Node, &LayoutNode),
    selection: &ReloadSelection,
) -> Option<InspectedSceneObject> {
    let (old_root, old_layout) = previous;
    let (new_root, new_layout) = next;
    let viewport = unique_viewport_identity(old_root, old_layout, &selection.viewport_path)?;
    let target = find_viewport(new_root, new_layout, &viewport)?;

    let old_view = old_root.at_path(&selection.viewport_path)?;
    let old_rows = viewport_rows(
        old_view,
        old_layout.at_path(&selection.viewport_path)?,
        &authored_scene(old_view),
    );
    let row = match selection.node_reference.as_deref() {
        Some(reference) => Some(resolve_node_row(
            old_root,
            &selection.viewport_path,
            reference,
        )?),
        None => selection.row,
    };
    let index = old_rows
        .iter()
        .position(|entry| entry.row == row && entry.id == selection.id)?;
    let identity = SceneNodeIdentity::capture(old_view, &old_rows, index)?;
    let new_view = new_root.at_path(&target)?;
    let new_rows = viewport_rows(
        new_view,
        new_layout.at_path(&target)?,
        &authored_scene(new_view),
    );
    let matched = identity.find(new_view, &new_rows)?;
    select(new_root, new_layout, &target, matched.row, &matched.id)
}

fn unique<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

fn viewport_identity(root: &Node, path: &[usize]) -> Option<ViewportIdentity> {
    let mut node = root;
    let mut names = Vec::new();
    for &index in path {
        node = node.child_at(index)?;
        if let Some(id) = node.element_id() {
            names.push(id.to_owned());
        }
    }
    (node.kind == ItemKind::SceneView3D).then(|| ViewportIdentity {
        names,
        source: SceneInspectionSource::from_node(node).map(|source| source.file),
    })
}

pub(super) fn unique_viewport_identity(
    root: &Node,
    layout: &LayoutNode,
    path: &[usize],
) -> Option<ViewportIdentity> {
    let identity = viewport_identity(root, path)?;
    (find_viewport(root, layout, &identity)? == path).then_some(identity)
}

pub(super) fn find_viewport(
    root: &Node,
    layout: &LayoutNode,
    wanted: &ViewportIdentity,
) -> Option<Vec<usize>> {
    fn visit(
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        matches: &mut Vec<Vec<usize>>,
    ) {
        if !layout.visible || !node.contains_scene_feature(SceneFeature::SceneViewport) {
            return;
        }
        if node.kind == ItemKind::SceneView3D {
            matches.push(path.clone());
        }
        for (index, child, item) in layout.children_in_paint_order(node) {
            path.push(index);
            visit(child, item, path, matches);
            path.pop();
        }
    }
    let mut viewports = Vec::new();
    visit(root, layout, &mut Vec::new(), &mut viewports);
    unique(
        viewports
            .into_iter()
            .filter(|path| viewport_identity(root, path).as_ref() == Some(wanted)),
    )
}

#[derive(Clone)]
struct ScenePathPart {
    id: String,
    kind: &'static str,
    source: Option<Arc<str>>,
}

impl ScenePathPart {
    fn matches(&self, row: &TreeRow) -> bool {
        self.id == row.id
            && self.kind == row.kind
            && self.source.as_ref() == row.source.as_ref().map(|source| &source.file)
    }
}

#[derive(Clone)]
pub(super) struct SceneNodeIdentity {
    path: Vec<ScenePathPart>,
    placement: Vec<Arc<str>>,
}

impl SceneNodeIdentity {
    fn capture(view: &Node, rows: &[TreeRow], mut index: usize) -> Option<Self> {
        let placement = inspection_placement_keys(view, rows.get(index)?.row).to_vec();
        let mut path = Vec::new();
        for _ in rows {
            let row = rows.get(index)?;
            path.push(ScenePathPart {
                id: row.id.clone(),
                kind: row.kind,
                source: row.source.as_ref().map(|source| source.file.clone()),
            });
            let Some(parent) = row.parent else {
                let identity = Self { path, placement };
                identity.find(view, rows)?;
                return Some(identity);
            };
            index = parent;
        }
        None
    }

    fn find<'a>(&self, view: &Node, rows: &'a [TreeRow]) -> Option<&'a TreeRow> {
        unique(rows.iter().filter(|row| {
            self.path.first().is_some_and(|part| part.matches(row))
                && inspection_placement_keys(view, row.row) == self.placement
                && self.matches_path(rows, row)
        }))
    }

    fn matches_path(&self, rows: &[TreeRow], row: &TreeRow) -> bool {
        let mut current = Some(row);
        for part in &self.path {
            let Some(row) = current.filter(|row| part.matches(row)) else {
                return false;
            };
            current = row.parent.and_then(|parent| rows.get(parent));
        }
        current.is_none()
    }
}

pub(super) fn identify_surface_node(
    view: &Node,
    layout: &LayoutNode,
    row: u32,
) -> Option<SceneNodeIdentity> {
    let rows = viewport_rows(view, layout, &authored_scene(view));
    let index = rows
        .iter()
        .position(|entry| entry.row == Some(row) && entry.collider.is_none())?;
    SceneNodeIdentity::capture(view, &rows, index)
}

pub(super) fn find_surface_rows<'a>(
    view: &Node,
    layout: &LayoutNode,
    identities: impl Iterator<Item = Option<&'a SceneNodeIdentity>>,
) -> Vec<Option<u32>> {
    let mut identities = identities.peekable();
    if identities.peek().is_none() {
        return Vec::new();
    }
    let rows = viewport_rows(view, layout, &authored_scene(view));
    identities
        .map(|identity| identity?.find(view, &rows)?.row)
        .collect()
}

fn inspection_placement_keys(view: &Node, row: Option<u32>) -> &[Arc<str>] {
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return &[];
    };
    row.and_then(|row| model.inspection_placement_keys(row))
        .unwrap_or_default()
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
    let instance_options = row
        .filter(|_| selected.kind == "Model3D")
        .and_then(|row| inspect_scene_instances(view, viewport_size(layout), row, None))
        .as_ref()
        .map(InstanceOptions::from);
    let bounds = row
        .filter(|_| selected.visible && selected.collider.is_none())
        .and_then(|row| scene_selection_bounds(view, layout, row, None))
        .unwrap_or_default();
    let camera_available = selected.kind == "Camera3D"
        && selected.visible
        && row.is_some_and(|row| camera_reference(view, layout, row, id).is_some());
    Some(InspectedSceneObject {
        id: selected.id,
        viewport: view.element_id().map(str::to_owned),
        viewport_path: path.to_vec(),
        row,
        node_reference: stable_node_reference(view, row),
        kind: Some(selected.kind),
        hit_position: selected.world_position.map(|point| point.map(f64::from)),
        instance: false,
        instance_options,
        instance_anchor: None,
        tree_id: None,
        source: selected
            .source
            .or_else(|| details.and_then(SceneInspectionSource::from_node))
            .map(Source::from),
        properties,
        translation: gizmo.map(|gizmo| window_transform(layout, gizmo)),
        outline: scene_outline(layout, bounds.projected),
        frameable: bounds.world.valid(),
        camera_available,
        section: None,
    })
}

fn viewport_size(layout: &LayoutNode) -> [f64; 2] {
    [layout.bounds.width.into(), layout.bounds.height.into()]
}

pub(super) fn select_instance(
    root: &Node,
    layout: &LayoutNode,
    path: &[usize],
    row: u32,
    address: [i64; 2],
) -> Option<InspectedSceneObject> {
    let view = root.at_path(path)?;
    let layout = layout.at_path(path)?;
    if !layout.visible || view.kind != ItemKind::SceneView3D {
        return None;
    }
    let inspection = inspect_scene_instances(view, viewport_size(layout), row, Some(address))?;
    let instance = &inspection.instance;
    let origin = instance.origin;
    let selected = mesh_selection(
        view,
        path,
        instance.object_id.clone(),
        Some(row),
        [origin.x, origin.y, origin.z],
    );
    Some(with_instance(view, layout, selected, &inspection))
}

pub(super) fn resolve_node_row(root: &Node, path: &[usize], reference: &str) -> Option<u32> {
    let xrack_runtime::PropertyRef::SceneObjects(model) =
        root.at_path(path)?.properties.get("model")?
    else {
        return None;
    };
    u32::try_from(model.resolve_node(reference)).ok()
}

fn stable_node_reference(view: &Node, row: Option<u32>) -> Option<String> {
    let row = i64::from(row?);
    let xrack_runtime::PropertyRef::SceneObjects(model) = view.properties.get("model")? else {
        return None;
    };
    let reference = model.node_reference(row);
    (!reference.is_empty() && model.resolve_node(&reference) == row).then_some(reference)
}

fn mounted_panel(view: &Node, row: Option<u32>) -> Option<&Node> {
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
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

fn collider_properties(shape: &SceneInspectionCollider) -> Vec<(Cow<'static, str>, String)> {
    let [x, y, z, w] = shape.orientation.components();
    vec![
        (Cow::Borrowed("shape"), shape.shape.clone()),
        (
            Cow::Borrowed("position"),
            format!(
                "{:.3}, {:.3}, {:.3}",
                shape.position.x, shape.position.y, shape.position.z
            ),
        ),
        (
            Cow::Borrowed("size"),
            format!(
                "{:.3}, {:.3}, {:.3}",
                shape.size.x, shape.size.y, shape.size.z
            ),
        ),
        (
            Cow::Borrowed("orientation"),
            format!("{x:.3}, {y:.3}, {z:.3}, {w:.3}"),
        ),
        (Cow::Borrowed("visible"), shape.visible.to_string()),
    ]
}

fn object_properties(
    view: &Node,
    authored: Option<&Node>,
    row: Option<u32>,
) -> Vec<(Cow<'static, str>, String)> {
    let mut properties = authored.map_or_else(Vec::new, authored_properties);
    if let Some(row) = row
        && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
    {
        if let Some(object) = model.inspection_object(row) {
            let controls = [
                (Cow::Borrowed("depth-bias"), object.depth_bias().to_string()),
                (
                    Cow::Borrowed("motion-vector-enabled"),
                    object.motion_vector_enabled().to_string(),
                ),
                (
                    Cow::Borrowed("motion-vector-scale"),
                    object.motion_vector_scale().to_string(),
                ),
            ];
            properties.retain(|(key, _)| controls.iter().all(|(name, _)| key != name));
            properties.extend(controls);
        }
        let slots = model.inspection_material_slots(row);
        if !slots.is_empty() {
            properties.push(("Material slots".into(), slots.join(", ")));
        }
        let bounds = model.subtree_bounds_at(row, Some(-1));
        if bounds.valid() {
            for (label, p) in [
                ("Subtree bounds min", bounds.min()),
                ("Subtree bounds max", bounds.max()),
            ] {
                properties.push((label.into(), format!("{:.3}, {:.3}, {:.3}", p.x, p.y, p.z)));
            }
        }
    }
    properties
}

fn authored_properties(node: &Node) -> Vec<(Cow<'static, str>, String)> {
    node.properties
        .entries()
        .filter_map(|(key, value)| {
            if key.name().starts_with("__") {
                return None;
            }
            let display = match value {
                xrack_runtime::PropertyRef::Bool(value) => value.to_string(),
                xrack_runtime::PropertyRef::Int(value) => value.to_string(),
                xrack_runtime::PropertyRef::Float(value) => value.to_string(),
                xrack_runtime::PropertyRef::Length(value) => format!("{}px", value.0),
                xrack_runtime::PropertyRef::Point2D(point) => {
                    format!("{}px, {}px", point.x.0, point.y.0)
                }
                xrack_runtime::PropertyRef::Color(value) => format!("#{:08x}", value.0),
                xrack_runtime::PropertyRef::String(value) => value.chars().take(160).collect(),
                xrack_runtime::PropertyRef::Point3D(value) => {
                    format!("{:.3}, {:.3}, {:.3}", value.x, value.y, value.z)
                }
                xrack_runtime::PropertyRef::Vector3D(value) => {
                    format!("{:.3}, {:.3}, {:.3}", value.x, value.y, value.z)
                }
                _ => return None,
            };
            let label = key.id().map_or_else(
                || Cow::Owned(key.name().to_owned()),
                |id| Cow::Borrowed(id.name()),
            );
            Some((label, display))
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
        && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        && let Some(input) = SceneInputView::for_view(
            view,
            [layout.bounds.width.into(), layout.bounds.height.into()],
        )
        && let Some((panel, [x, y])) = xrack_layout::pick_spatial_item(view, layout, &input, point)
        && let Some(row) = model
            .named_row(panel.name)
            .and_then(|row| u32::try_from(row).ok())
        && let Some(mut selected) = select(node, root_layout, &path, Some(row), panel.source_name)
    {
        let [origin, right, down] = panel.bounds(&input.panel_camera()).plane;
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
            Some(xrack_runtime::PropertyRef::SceneObjects(model)) => model
                .named_row(parent)
                .and_then(|row| u32::try_from(row).ok()),
            _ => None,
        }
    } else {
        u32::try_from(hit.row_index).ok()
    };
    let section = if !parent && hit.section_plane_index >= 0 {
        inspect_scene_section(view, viewport_size(layout), &hit)
    } else {
        None
    };
    if let Some(row) = section.as_ref().and_then(|plane| plane.node_row)
        && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        && let Some(plane) = model
            .inspection_nodes()
            .into_iter()
            .find(|node| node.row == row)
        && let Some(mut selected) = select(node, root_layout, &path, Some(row), &plane.id)
    {
        selected.properties.push((
            "section-plane-index".into(),
            hit.section_plane_index.to_string(),
        ));
        return Some(selected);
    }

    let id = selected_parent.unwrap_or_else(|| hit.object_id.clone());
    let mut selected = mesh_selection(
        view,
        &path,
        id,
        row,
        [hit.position.x, hit.position.y, hit.position.z],
    );
    selected.translation = gizmo.map(|gizmo| window_transform(layout, gizmo));
    if hit.section_plane_index >= 0 {
        selected.properties.push((
            "section-plane-index".into(),
            hit.section_plane_index.to_string(),
        ));
    }
    if let Some(section) = section.filter(|plane| plane.node_row.is_none()) {
        let (origin, axis) = window_axis(layout, section.origin, section.axis);
        selected.section = Some(InspectedSection {
            index: hit.section_plane_index,
            source_row: section.source_row,
            source: SceneInspectionSource::from_node(view).map(Source::from),
            equation: section.equation,
            origin,
            axis,
        });
    }
    selected.instance = hit.instance_index >= 0;
    if selected.instance
        && let Some(inspection) = row.and_then(|row| {
            inspect_scene_instances(
                view,
                viewport_size(layout),
                row,
                Some([hit.mesh_node_index, hit.instance_index]),
            )
        })
    {
        return Some(with_instance(view, layout, selected, &inspection));
    }
    if selected.section.is_none() && !selected.instance {
        if let Some(bounds) = row.and_then(|row| scene_selection_bounds(view, layout, row, None)) {
            selected.outline = scene_outline(layout, bounds.projected);
            selected.frameable = bounds.world.valid();
        }
    }
    Some(selected)
}

fn mesh_selection(
    view: &Node,
    path: &[usize],
    id: String,
    row: Option<u32>,
    hit_position: [f64; 3],
) -> InspectedSceneObject {
    let authored = authored_scene(view);
    let source = match (row, view.properties.get("model")) {
        (Some(row), Some(xrack_runtime::PropertyRef::SceneObjects(model))) => {
            model.inspection_source(row)
        }
        _ => None,
    };
    let details = matching_authored(&authored, &id, source.as_ref());
    InspectedSceneObject {
        id,
        viewport: view.element_id().map(str::to_owned),
        viewport_path: path.to_vec(),
        row,
        node_reference: stable_node_reference(view, row),
        kind: details.map(|node| node.kind.name()),
        hit_position: Some(hit_position),
        instance: false,
        instance_options: None,
        instance_anchor: None,
        tree_id: None,
        source: source
            .or_else(|| details.and_then(SceneInspectionSource::from_node))
            .map(Source::from),
        properties: object_properties(view, details, row),
        translation: None,
        outline: None,
        frameable: false,
        camera_available: false,
        section: None,
    }
}

fn with_instance(
    view: &Node,
    layout: &LayoutNode,
    mut selected: InspectedSceneObject,
    inspection: &SceneInstanceInspection,
) -> InspectedSceneObject {
    let instance = &inspection.instance;
    selected.instance = true;
    selected.kind.get_or_insert("Model3D");
    selected.instance_options = Some(InstanceOptions::from(inspection));
    selected.translation = None;
    if let Some(bounds) = selected.row.and_then(|row| {
        scene_selection_bounds(
            view,
            layout,
            row,
            Some([instance.mesh_node_index, instance.instance_index]),
        )
    }) {
        selected.outline = scene_outline(layout, bounds.projected);
        selected.frameable = bounds.world.valid();
    }
    if let (Some(row), Some(xrack_runtime::PropertyRef::SceneObjects(model))) =
        (selected.row, view.properties.get("model"))
    {
        selected.tree_id = model
            .inspection_nodes()
            .into_iter()
            .find(|node| node.row == row)
            .map(|node| node.id);
    }
    selected.instance_anchor = inspection.anchor.map(|point| {
        let point = layout.map_to_window(Point {
            x: layout.bounds.x + point.x.0 as f32,
            y: layout.bounds.y + point.y.0 as f32,
        });
        [point.x, point.y]
    });
    let tuple = |x, y, z| format!("{x:.3}, {y:.3}, {z:.3}");
    let axis = |value: xrack_runtime::Vector3D| tuple(value.x, value.y, value.z);
    selected.properties.extend([
        (
            Cow::Borrowed("instance-index"),
            instance.instance_index.to_string(),
        ),
        (
            Cow::Borrowed("mesh-node-index"),
            instance.mesh_node_index.to_string(),
        ),
        (
            Cow::Borrowed("world-origin"),
            tuple(instance.origin.x, instance.origin.y, instance.origin.z),
        ),
        (Cow::Borrowed("world-axis-x"), axis(instance.axis_x)),
        (Cow::Borrowed("world-axis-y"), axis(instance.axis_y)),
        (Cow::Borrowed("world-axis-z"), axis(instance.axis_z)),
        (
            Cow::Borrowed("instance-color"),
            format!("#{:08x}", instance.color.0),
        ),
        (
            Cow::Borrowed("instance-data"),
            format!(
                "{:.3}, {:.3}, {:.3}, {:.3}",
                instance.data_x, instance.data_y, instance.data_z, instance.data_w
            ),
        ),
    ]);
    selected
}

pub(super) fn frame_selection(
    scene: &Node,
    layout: &LayoutNode,
    path: &[usize],
    row: u32,
    instance: Option<[i64; 2]>,
) -> Option<(xrack_layout::Target, xrack_runtime::Bounds3D)> {
    let view = scene.at_path(path)?;
    let placed = layout.at_path(path)?;
    if !placed.visible || view.kind != ItemKind::SceneView3D {
        return None;
    }
    let bounds = scene_selection_bounds(view, placed, row, instance)?.world;
    let target =
        xrack_layout::Target::from_node(path.to_vec(), view, false, scene.row_key_at(path));
    bounds.valid().then_some((target, bounds))
}

pub(super) fn preview_camera_selection(
    root: &Node,
    layout: &LayoutNode,
    path: &[usize],
    row: u32,
    id: &str,
) -> Option<(xrack_layout::Target, String)> {
    let view = root.at_path(path)?;
    let placed = layout.at_path(path)?;
    if !placed.visible || view.kind != ItemKind::SceneView3D {
        return None;
    }
    let reference = camera_reference(view, placed, row, id)?;
    let target = xrack_layout::Target::from_node(path.to_vec(), view, false, root.row_key_at(path));
    Some((target, reference))
}

fn camera_reference(view: &Node, layout: &LayoutNode, row: u32, name: &str) -> Option<String> {
    let xrack_runtime::PropertyRef::SceneObjects(model) = view.properties.get("model")? else {
        return None;
    };
    let row = i64::from(row);
    if model.named_row(name) != Some(row) {
        return None;
    }
    model.camera(name, viewport_size(layout))?;
    let reference = model.node_reference(row);
    (!reference.is_empty()).then_some(reference)
}

fn scene_selection_bounds(
    view: &Node,
    layout: &LayoutNode,
    row: u32,
    instance: Option<[i64; 2]>,
) -> Option<SceneSelectionBounds> {
    let xrack_runtime::PropertyRef::SceneObjects(model) = view.properties.get("model")? else {
        return None;
    };
    let input = SceneInputView::for_view(view, viewport_size(layout))?;
    let panels = instance
        .is_none()
        .then(|| input_panels(view, layout, &input));
    let camera = input.panel_camera();
    Some(
        input.selection_bounds(
            model,
            row,
            instance,
            panels
                .into_iter()
                .flatten()
                .map(|panel| (panel.name, panel.bounds(&camera))),
        ),
    )
}

fn scene_outline(layout: &LayoutNode, bounds: xrack_runtime::Bounds2D) -> Option<[[f32; 2]; 4]> {
    if !bounds.valid() {
        return None;
    }
    let min = bounds.min();
    let rect = layout.clip_rect(Rect::new(
        layout.bounds.x + min.x.0 as f32,
        layout.bounds.y + min.y.0 as f32,
        bounds.width().0 as f32,
        bounds.height().0 as f32,
    ));
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return None;
    }
    let [left, top, right, bottom] = [rect.x, rect.y, rect.x + rect.width, rect.y + rect.height];
    let outline = [[left, top], [right, top], [right, bottom], [left, bottom]].map(|[x, y]| {
        let point = layout.map_to_window(Point { x, y });
        [point.x, point.y]
    });
    outline
        .iter()
        .flatten()
        .all(|coord| coord.is_finite())
        .then_some(outline)
}

#[derive(Deserialize)]
pub(super) struct WorldViews {
    map: Option<String>,
    scene: Option<String>,
}

/// Resolve once in the frame that supplied the image. Ambiguous IDs (for
/// example a viewport inside a repeater) cannot identify a unique transform.
#[derive(Default)]
pub(super) struct WorldProjection<'a> {
    map: Option<&'a LayoutNode>,
    scene: Option<(&'a LayoutNode, SceneInputView)>,
}

impl<'a> WorldProjection<'a> {
    pub(super) fn new(root: &'a Node, layout: &'a LayoutNode, views: &WorldViews) -> Self {
        fn unique<'a>(
            root: &'a Node,
            layout: &'a LayoutNode,
            id: &str,
        ) -> Option<(&'a Node, &'a LayoutNode)> {
            let mut pending = vec![(root, layout)];
            let mut found = None;
            while let Some((node, item)) = pending.pop() {
                if !item.visible {
                    continue;
                }
                if node.element_id() == Some(id) && found.replace((node, item)).is_some() {
                    return None;
                }
                pending.extend(
                    item.children_in_paint_order(node)
                        .map(|(_, child, rect)| (child, rect)),
                );
            }
            found
        }
        let find = |id: &str| unique(root, layout, id);
        Self {
            map: views.map.as_deref().and_then(find).map(|(_, item)| item),
            scene: views
                .scene
                .as_deref()
                .and_then(find)
                .and_then(|(node, item)| {
                    if node.kind != ItemKind::SceneView3D {
                        return None;
                    }
                    Some((item, SceneInputView::for_view(node, viewport_size(item))?))
                }),
        }
    }

    pub(super) fn clips(&self) -> serde_json::Value {
        let corners = |layout: &LayoutNode| {
            let b = layout.bounds;
            [[0., 0.], [b.width, 0.], [b.width, b.height], [0., b.height]].map(|[x, y]| {
                let p = layout.map_to_window(Point {
                    x: b.x + x,
                    y: b.y + y,
                });
                [p.x, p.y]
            })
        };
        serde_json::json!({"map":self.map.map(corners),"scene":self.scene.as_ref().map(|(layout,_)| corners(layout))})
    }

    pub(super) fn project(
        &self,
        center: Point2D,
        position: xrack_runtime::scene3d::Point3D,
    ) -> serde_json::Value {
        let map = self.map.and_then(|layout| {
            let origin = window_origin(layout, center);
            if !layout.contains_clip_point(origin)
                || !layout.bounds.contains(layout.map_from_window(origin)?)
            {
                return None;
            }
            let axes = [[1., 0.], [0., 1.]].map(|screen_delta| {
                window_axis(
                    layout,
                    center,
                    xrack_runtime::scene3d::SceneTranslationAxis {
                        screen_delta,
                        perspective: 0.,
                    },
                )
                .1
            });
            Some(serde_json::json!({"origin":[origin.x,origin.y],"axes":axes}))
        });
        let scene = self.scene.as_ref().and_then(|(layout, input)| {
            let (point, axes) = input.world_translation(position)?;
            let origin = window_origin(layout, point);
            if !layout.contains_clip_point(origin) {
                return None;
            }
            let axes = axes.map(|axis| window_axis(layout, point, axis).1);
            Some(serde_json::json!({"origin":[origin.x,origin.y],"axes":axes}))
        });
        serde_json::json!({"map":map, "scene":scene})
    }
}

fn window_transform(
    layout: &LayoutNode,
    gizmo: xrack_runtime::scene3d::SceneTranslationGizmo,
) -> InspectedTranslation {
    let projected = |axis| window_axis(layout, gizmo.origin, axis);
    let origin = window_origin(layout, gizmo.origin);
    InspectedTranslation {
        origin: [origin.x, origin.y],
        axes: gizmo.axes.map(|axis| projected(axis).1),
        scale_axes: gizmo.scale_axes.map(|axis| projected(axis).1),
        rotation_axes: gizmo.rotation_axes.map(|axis| projected(axis).1),
        yaw_horizontal: gizmo.yaw_horizontal,
        quaternion_rotation: gizmo.quaternion_rotation,
        scale_limits: gizmo.scale_limits,
        local_limit: gizmo.local_limit,
    }
}

fn window_origin(layout: &LayoutNode, origin: Point2D) -> Point {
    layout.map_to_window(Point {
        x: layout.bounds.x + origin.x.0 as f32,
        y: layout.bounds.y + origin.y.0 as f32,
    })
}

fn window_axis(
    layout: &LayoutNode,
    point: Point2D,
    axis: xrack_runtime::scene3d::SceneTranslationAxis,
) -> ([f32; 2], InspectedAxis) {
    let origin = window_origin(layout, point);
    let projected = window_origin(
        layout,
        Point2D::new(
            Length(point.x.0 + axis.screen_delta[0]),
            Length(point.y.0 + axis.screen_delta[1]),
        ),
    );
    (
        [origin.x, origin.y],
        InspectedAxis {
            screen_delta: [projected.x - origin.x, projected.y - origin.y],
            perspective: axis.perspective,
        },
    )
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

    fn reload_frame(
        source: &str,
    ) -> Result<(std::rc::Rc<Node>, LayoutNode), Box<dyn std::error::Error>> {
        let filename = std::env::current_dir()?.join("xrack-scene-reload-test.xr");
        let prepared = xrack_compiler::prepare_preview(
            source,
            filename.to_str().ok_or("invalid filename")?,
            Default::default(),
        )?;
        let app = xrack_interpreter::Program::from_module(&prepared.module)?.create("Probe")?;
        let root = app.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(320.0, 220.0), &mut Text);
        Ok((root, layout))
    }

    #[test]
    fn world_handles_use_layout_and_the_rendered_camera() -> Result<(), Box<dyn std::error::Error>>
    {
        use xrack_runtime::scene3d::Point3D;
        let source = r#"export component Probe inherits Window {
            chart := Rectangle { x:10px; y:20px; width:100px; height:80px; clip:true; }
            stage := SceneView3D { x:120px; width:200px; height:220px; camera:"eye";
                eye := Camera3D { position:Point3D.new(0,2,6); look-at-point:Point3D.new(0,0,0); }
                Model3D { mesh:"primitive:box"; }
            }
        }"#;
        let (root, layout) = reload_frame(source)?;
        let names = WorldViews {
            map: Some("chart".into()),
            scene: Some("stage".into()),
        };
        let views = WorldProjection::new(&root, &layout, &names);
        let point = Point2D::new(Length(23.), Length(11.));
        let start = views.project(point, Point3D::new(0., 0., 0.));
        assert_eq!(start["map"]["origin"], serde_json::json!([33., 31.]));
        let scene = &start["scene"];
        let z = &scene["axes"][2];
        let k = z["perspective"].as_f64().ok_or("missing depth")?;
        assert!(k.abs() > 0.001);
        let moved = views.project(
            Point2D::new(Length(120.), Length(10.)),
            Point3D::new(0., 0., 0.75),
        );
        assert!(moved["map"].is_null());
        for i in 0..2 {
            let expected = scene["origin"][i].as_f64().ok_or("missing origin")?
                + z["screen_delta"][i].as_f64().ok_or("missing delta")? * 0.75 / (1. + 0.75 * k);
            assert!(
                (moved["scene"]["origin"][i]
                    .as_f64()
                    .ok_or("missing position")?
                    - expected)
                    .abs()
                    < 0.001
            );
        }
        assert!(views.project(point, Point3D::new(0., 0., 200.))["scene"].is_null());
        Ok(())
    }

    #[test]
    fn reload_rematches_named_viewports_and_nodes_after_source_moves()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
            export component Probe inherits Window {
                view := SceneView3D {
                    width: 320px; height: 220px;
                    rig := Node3D {
                        tile := Model3D {
                            mesh: "primitive:box"; position: Point3D.new(0, 0, 0);
                        }
                    }
                    other := Model3D { mesh: "primitive:sphere"; }
                }
            }
        "#;
        let updated = source
            .replace(
                "view := SceneView3D",
                "spacer := Rectangle {}\n\n                view := SceneView3D",
            )
            .replace(
                "rig := Node3D",
                "added := Node3D {}\n                    rig := Node3D",
            )
            .replace("Point3D.new(0, 0, 0)", "Point3D.new(1.2, 0, 0)");
        let (old, old_layout) = reload_frame(source)?;
        let old_tree = tree(&old, &old_layout);
        let viewport = old_tree.viewports.first().ok_or("missing viewport")?;
        let entry = viewport
            .nodes
            .iter()
            .find(|node| node.id == "rig/tile")
            .ok_or("missing model")?;
        let selected = select(&old, &old_layout, &viewport.path, entry.row, &entry.id)
            .ok_or("unable to select model")?;
        let selection = ReloadSelection {
            viewport_path: viewport.path.clone(),
            row: entry.row,
            id: entry.id.clone(),
            node_reference: selected.node_reference.clone(),
        };
        assert!(selection.node_reference.is_some());

        let (new, new_layout) = reload_frame(&updated)?;
        let restored = restore_selection((&old, &old_layout), (&new, &new_layout), &selection)
            .ok_or("no selection after reload")?;
        assert_ne!(restored.viewport_path, selection.viewport_path);
        assert_ne!(restored.row, selection.row);
        assert_ne!(restored.node_reference, selection.node_reference);
        assert_ne!(
            restored
                .source
                .as_ref()
                .ok_or("missing new source location")?
                .line,
            selected
                .source
                .as_ref()
                .ok_or("missing old source location")?
                .line
        );
        assert!((restored.hit_position.ok_or("missing 3D position")?[0] - 1.2).abs() < 1e-6);
        assert!(restored.outline.is_some());

        let (removed, removed_layout) = reload_frame(&updated.replace("tile :=", "renamed :="))?;
        assert!(
            restore_selection((&old, &old_layout), (&removed, &removed_layout), &selection)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn reload_keeps_keyed_copies_distinct_and_rejects_ambiguous_replacements()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
            struct Part {
                id: string, mesh: string, x: float, y: float, z: float, color: color,
                yaw: float, pitch: float, roll: float, scale-x: float, scale-y: float, scale-z: float,
            }
            component Rack inherits Rectangle {
                in property <scenemodel3d> model;
                out property <scenemodel3d> scene <- root.model;
            }
            export component Probe inherits Window {
                private property <[Part]> rows: [Part {
                    id: "tile", mesh: "primitive:box", x: 0, y: 0, z: 0, color: #83c4ed, yaw: 0, pitch: 0, roll: 0,
                    scale-x: 1, scale-y: 1, scale-z: 1,
                }];
                private property <scenemodel3d> kit <- Scene3D.fragment(root.rows);
                private property <scenemodel3d> left <- Scene3D.mount(root.kit, "left", Point3D.new(-1.3, 0, 0));
                private property <scenemodel3d> right <- Scene3D.mount(root.kit, "right", Point3D.new(1.3, 0, 0));
                loader := Loader3D {
                    Rack { model <- Scene3D.combine(root.left, root.right); }
                }
                view := SceneView3D {
                    width: 320px; height: 220px;
                    model <- loader.scene-model;
                }
            }
        "#;
        let (old, old_layout) = reload_frame(source)?;
        let old_tree = tree(&old, &old_layout);
        let viewport = old_tree.viewports.first().ok_or("missing viewport")?;
        let entry = viewport
            .nodes
            .iter()
            .find(|node| {
                node.id == "tile"
                    && node
                        .world_position
                        .is_some_and(|position| position[0] < 0.0)
            })
            .ok_or("missing left copy")?;
        let selection = ReloadSelection {
            viewport_path: viewport.path.clone(),
            row: entry.row,
            id: entry.id.clone(),
            node_reference: select(&old, &old_layout, &viewport.path, entry.row, &entry.id)
                .and_then(|node| node.node_reference),
        };
        let reordered = source.replace(
            "Scene3D.combine(root.left, root.right)",
            "Scene3D.combine(root.right, root.left)",
        );
        let (new, new_layout) = reload_frame(&reordered)?;
        let restored = restore_selection((&old, &old_layout), (&new, &new_layout), &selection)
            .ok_or("missing left copy after reload")?;
        assert_ne!(restored.row, selection.row);
        assert!(restored.hit_position.ok_or("missing 3D position")?[0] < 0.0);

        for replacement in ["root.right", "Scene3D.combine(root.left, root.left)"] {
            let updated = source.replace("Scene3D.combine(root.left, root.right)", replacement);
            let (new, new_layout) = reload_frame(&updated)?;
            assert!(
                restore_selection((&old, &old_layout), (&new, &new_layout), &selection).is_none()
            );
        }
        let (single, single_layout) =
            reload_frame(&source.replace("Scene3D.combine(root.left, root.right)", "root.left"))?;
        let single_nodes = tree(&single, &single_layout);
        let view = single_nodes
            .viewports
            .first()
            .ok_or("missing single viewport")?;
        let tile = view
            .nodes
            .iter()
            .find(|node| node.id == "tile")
            .ok_or("missing only tile")?;
        let selection = ReloadSelection {
            viewport_path: view.path.clone(),
            row: tile.row,
            id: tile.id.clone(),
            node_reference: None,
        };
        let (replacement, layout) =
            reload_frame(&source.replace("Scene3D.combine(root.left, root.right)", "root.right"))?;
        assert!(
            restore_selection(
                (&single, &single_layout),
                (&replacement, &layout),
                &selection
            )
            .is_none()
        );
        Ok(())
    }

    #[test]
    fn frame_selection_reaches_an_offscreen_branch_through_a_separate_capture_camera()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
struct Feed { name: string, camera: string }
export component Probe inherits Window {
    width: 260px; height: 174px;
    view := SceneView3D {
        x: 20px; y: 16px; width: 220px; height: 140px;
        camera: "main-eye"; input-capture: "relay"; scene-color-capture: "relay";
        render-overrides: "disable-internal-passes";
        scene-captures: [Feed { name: "relay", camera: "feed-eye" }];
        main-eye := Camera3D { position: Point3D.new(-1, 0, 6); }
        feed-eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 3; }
        rig := Node3D {
            position: Point3D.new(7, 0, 0);
            cube := Model3D { mesh: "primitive:box"; }
        }
    }
}
"#;
        let path = std::env::current_dir()?.join("xrack-frame-selection-test.xr");
        let filename = path.to_str().ok_or("invalid preview test path")?;
        let module = xrack_compiler::prepare_preview(source, filename, Default::default())?;
        let instance = xrack_interpreter::Program::from_module(&module.module)?.create("Probe")?;
        let scene = instance.try_render()?;
        let size = Size::new(260.0, 174.0);
        let mut cache = xrack_layout::FrameCache::default();
        let original = cache.prepare(scene, size, &Default::default(), |scene| {
            let layout = xrack_layout::layout(&scene, size, &mut Text);
            (scene, layout)
        });
        let tree = tree(original.scene(), original.layout());
        let view = tree.viewports.first().ok_or("missing viewport")?;
        let rig = view
            .nodes
            .iter()
            .find(|node| node.id == "rig")
            .ok_or("missing rig")?;
        let row = rig.row.ok_or("missing rig row")?;
        let selection = select(
            original.scene(),
            original.layout(),
            &view.path,
            Some(row),
            "rig",
        )
        .ok_or("missing selection")?;
        assert!(selection.frameable && selection.outline.is_none());
        let (target, bounds) =
            frame_selection(original.scene(), original.layout(), &view.path, row, None)
                .ok_or("missing frame target")?;
        assert!((bounds.center().x - 7.0).abs() < 0.001);
        let mut framed = original.clone();
        assert!(framed.apply_preview_camera_fit(&target, bounds, Default::default()));
        let center = Point { x: 130.0, y: 86.0 };
        let hit = pick(framed.scene(), framed.layout(), center, false)
            .ok_or("capture did not frame the rig")?;
        assert_eq!(hit.id, "rig/cube");
        let outline = hit.outline.ok_or("missing framed outline")?;
        assert!(((outline[0][0] + outline[1][0]) * 0.5 - center.x).abs() < 0.025);
        assert!(((outline[0][1] + outline[3][1]) * 0.5 - center.y).abs() < 0.025);
        assert!(pick(original.scene(), original.layout(), center, false).is_none());
        let mut navigation = xrack_runtime::scene3d::PreviewCameraNavigation::default();
        assert!(navigation.nudge([34.0, -19.0], [24.0, -16.0], -55.0));
        let mut navigated = original.clone();
        assert!(navigated.apply_preview_camera_fit(&target, bounds, navigation));
        let point = Point {
            x: center.x + 24.0,
            y: center.y - 16.0,
        };
        let panned = pick(navigated.scene(), navigated.layout(), point, false)
            .ok_or("navigation did not move the effective picking camera")?;
        assert_eq!(panned.id, "rig/cube");
        Ok(())
    }

    #[test]
    fn panel_outline_follows_the_capture_scissor_and_window_transform()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
struct Feed { name: string, camera: string }
struct Scissor { x: length, y: length, width: length, height: length }
export component Probe inherits Window {
    width: 356px; height: 244px;
    in-out property <bool> panel-pickable: true;
    view := SceneView3D {
        x: 45px; y: 42px; width: 240px; height: 120px;
        transform: Transform2D.rotation(22);
        camera: "main-eye"; input-capture: "relay";
        scene-captures: [Feed { name: "relay", camera: "relay-eye" }];
        scissor-rect: Scissor { x: 104px, y: 46px, width: 28px, height: 20px };
        main-eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 3; }
        relay-eye := Camera3D { position: Point3D.new(1, 0, 6); orthographic-height: 3; }
        target := Model3D { mesh: "primitive:box"; position: Point3D.new(1, 0, -1); }
        rig := Node3D {
            card := Item2D {
                position: Point3D.new(1, 0, 0);
                width: 60px; height: 40px;
                pickable <- root.panel-pickable;
                panel-origin: Point2D.new(30px, 20px); billboard-mode: "screen-pixels";
                Rectangle { width: 100%; height: 100%; background: #c4883f; }
            }
        }
    }
}
"#;
        let path = std::env::current_dir()?.join("xrack-transformed-panel-outline.xr");
        let filename = path.to_str().ok_or("invalid preview test path")?;
        let prepared = xrack_compiler::prepare_preview(source, filename, Default::default())?;
        let instance =
            xrack_interpreter::Program::from_module(&prepared.module)?.create("Probe")?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(356.0, 244.0), &mut Text);
        let tree = tree(&root, &layout);
        let view = tree.viewports.first().ok_or("missing viewport")?;
        let placed = layout
            .at_path(&view.path)
            .ok_or("missing viewport layout")?;
        let expected = [[104.0, 46.0], [132.0, 46.0], [132.0, 66.0], [104.0, 66.0]]
            .map(|[x, y]| window_origin(placed, Point2D::new(Length(x), Length(y))));
        for id in ["rig", "rig/card"] {
            let item = view
                .nodes
                .iter()
                .find(|node| node.id == id)
                .ok_or("missing node")?;
            let outline = select(&root, &layout, &view.path, item.row, id)
                .and_then(|selection| selection.outline)
                .ok_or("missing outline")?;
            for ([x, y], target) in outline.into_iter().zip(expected) {
                assert!(
                    (x - target.x).abs() < 0.025 && (y - target.y).abs() < 0.025,
                    "{id}: {outline:?}"
                );
            }
        }
        let click = window_origin(placed, Point2D::new(Length(120.0), Length(55.0)));
        let picked = pick(&root, &layout, click, false).ok_or("missing panel pick")?;
        assert_eq!(picked.id, "rig/card");
        assert!(picked.outline.is_some());

        instance.set("panel-pickable", false.into())?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(356.0, 244.0), &mut Text);
        let picked = pick(&root, &layout, click, false).ok_or("missing model behind panel")?;
        assert_eq!(picked.id, "target");
        let card = view
            .nodes
            .iter()
            .find(|node| node.id == "rig/card")
            .ok_or("missing card")?;
        let selected = select(&root, &layout, &view.path, card.row, &card.id)
            .ok_or("missing tree selection")?;
        assert!(selected.outline.is_some() && selected.frameable);
        assert!(
            selected
                .properties
                .iter()
                .any(|(name, value)| *name == "pickable" && value == "false")
        );
        Ok(())
    }

    #[test]
    fn a_root_scoped_plane_includes_its_record_model_but_not_other_mounts()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
struct Part {
    id: string, mesh: string, color: color, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
}
component Direct inherits SceneView3D {
    model: [Part {
        id: "payload", mesh: "primitive:box", color: #ec883b,
        x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
    }];
    cut := SectionPlane3D {
        scope: "parent"; normal: Vector3D.new(0, 0, -1); cap-color: #54d5fc;
    }
}
component Separate inherits SceneView3D {
    neighbor := Model3D { mesh: "primitive:box"; }
}
export component Probe inherits Window {
    width: 368px; height: 202px;
    sibling := Loader3D { position: Point3D.new(-1.25, 0, 0); Separate {} }
    rig := Loader3D { Direct {} }
    view := SceneView3D {
        width: 368px; height: 202px; camera: "eye";
        model <- Scene3D.combine(sibling.scene-model, rig.scene-model);
        eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 3; }
    }
}
"#;
        let path = std::env::current_dir()?.join("xrack-root-scope.xr");
        let file = path.to_str().ok_or("invalid preview test path")?;
        let preview = xrack_compiler::prepare_preview(source, file, Default::default())?;
        let instance = xrack_interpreter::Program::from_module(&preview.module)?.create("Probe")?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(368.0, 202.0), &mut Text);
        let cap = pick(&root, &layout, Point { x: 184.0, y: 101.0 }, false)
            .ok_or("missing record model cap")?;
        assert_eq!(cap.kind, Some("SectionPlane3D"));
        assert!(
            cap.properties
                .contains(&("section-plane-index".into(), "0".into()))
        );
        let sibling = pick(&root, &layout, Point { x: 100.0, y: 101.0 }, false)
            .ok_or("missing separate mount")?;
        assert_eq!(sibling.id, "neighbor");
        let hit = sibling.hit_position.ok_or("missing position")?;
        assert!((hit[2] - 0.5).abs() < 1e-4);
        Ok(())
    }

    #[test]
    fn cap_pick_keeps_plane_row_provenance_and_projects_the_normal()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
struct Plane { point: point3d, normal: vector3d }
export component Probe inherits Window {
    width: 344px; height: 184px;
    view := SceneView3D {
        width: 344px; height: 184px; camera: "eye";
        section-point: Point3D.new(0, 0, 0.4);
        section-normal: Vector3D.new(0, 0, -1);
        section-cap-color: #ffa550;
        section-planes: [
            Plane { point: Point3D.new(0, 0, 0), normal: Vector3D.new(0, 0, 0) },
            Plane { point: Point3D.new(-0.2, 0, 0), normal: Vector3D.new(1, 0, 0) },
        ];
        aim := Node3D {}
        eye := Camera3D { position: Point3D.new(-4, 3, 6); orthographic-height: 4; look-at: "aim"; }
        body := Model3D { mesh: "primitive:box"; scale: Vector3D.new(3, 2.4, 1.6); }
    }
}
"#;
        let path = std::env::current_dir()?.join("xrack-section-edit-probe.xr");
        let file = path.to_str().ok_or("invalid preview test path")?;
        let preview = xrack_compiler::prepare_preview(source, file, Default::default())?;
        let instance = xrack_interpreter::Program::from_module(&preview.module)?.create("Probe")?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(344.0, 184.0), &mut Text);
        let point = Point { x: 159.0, y: 96.0 };
        let picked = pick(&root, &layout, point, false).ok_or("no side cap")?;
        assert_eq!(picked.id, "body");
        let section = picked.section.ok_or("no editable section")?;
        assert_eq!(section.index, 1);
        assert_eq!(section.source_row, Some(1));
        assert_eq!(section.equation, [1.0, 0.0, 0.0, 0.2]);
        assert_eq!(section.source.ok_or("missing viewport source")?.file, file);
        assert!((section.origin[0] - point.x).abs() < 0.01);
        assert!(section.axis.screen_delta[0] > 30.0);
        assert!(
            pick(&root, &layout, point, true)
                .ok_or("no source object")?
                .section
                .is_none()
        );

        let front = pick(&root, &layout, Point { x: 203.0, y: 100.0 }, false)
            .and_then(|selected| selected.section)
            .ok_or("no front cap")?;
        assert_eq!(front.index, 0);
        assert_eq!(front.source_row, None);
        Ok(())
    }

    #[test]
    fn transforms_use_the_authored_pivot_and_the_mirrored_mount_basis()
    -> Result<(), Box<dyn std::error::Error>> {
        use xrack_runtime::Point3D;

        let source = r#"
component Kit inherits SceneView3D {
    part := Model3D {
        position: Point3D.new(0.25, 0, 0);
        pivot: Point3D.new(0.5, 0, 0);
        orientation: Quaternion3D.from-euler(Vector3D.new(20, 118, 27));
        scale: Vector3D.new(1.2, 0.8, 1);
        mesh: "primitive:box";
    }
}
export component Workshop inherits Window {
    width: 360px; height: 240px;
    mount := Loader3D {
        position: Point3D.new(0.2, 0.1, 0);
        scale: Vector3D.new(-2, 1, 1);
        orientation: Quaternion3D.from-euler(Vector3D.new(0, 0, 90));
        Kit {}
    }
    stage := SceneView3D {
        width: 360px; height: 240px;
        model <- mount.scene-model;
        camera: "eye";
        eye := Camera3D { position: Point3D.new(0, 0, 6); field-of-view: 55; }
    }
}
"#;
        let file = std::env::current_dir()?.join("xrack-transform-probe.xr");
        let preview = xrack_compiler::prepare_preview(
            source,
            file.to_str().ok_or("invalid preview test path")?,
            Default::default(),
        )?;
        let instance =
            xrack_interpreter::Program::from_module(&preview.module)?.create("Workshop")?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(360.0, 240.0), &mut Text);
        let inspection = tree(&root, &layout);
        let view = inspection.viewports.first().ok_or("missing viewport")?;
        let row = view
            .nodes
            .iter()
            .find(|entry| entry.id == "part")
            .ok_or("missing model")?;
        let picked =
            select(&root, &layout, &view.path, row.row, &row.id).ok_or("missing selection")?;
        let edit = picked.translation.ok_or("missing transform handles")?;
        let viewport = root.at_path(&view.path).ok_or("missing scene")?;
        let input = SceneInputView::for_view(viewport, [360.0, 240.0]).ok_or("missing camera")?;
        let pivot = input.camera.project(Point3D::new(0.2, -0.4, 0.0)).point;
        assert!(
            (f64::from(edit.origin[0]) - pivot.x.0).abs() < 1e-4,
            "{edit:?}"
        );
        assert!(
            (f64::from(edit.origin[1]) - pivot.y.0).abs() < 1e-4,
            "{edit:?}"
        );
        assert!(edit.axes[0].screen_delta[0].abs() < 1e-4, "{edit:?}");
        assert!(edit.axes[0].screen_delta[1] > 0.0, "{edit:?}");
        let displaced = input.camera.project(Point3D::new(0.2, -0.9, 0.0)).point;
        let y = f64::from(edit.origin[1]) + 0.25 * f64::from(edit.axes[0].screen_delta[1]);
        assert!((y - displaced.y.0).abs() < 1e-4, "{edit:?}");
        assert!(edit.quaternion_rotation);
        let yaw = 118_f32.to_radians().cos();
        let roll = 27_f32.to_radians();
        assert!(
            (edit.yaw_horizontal[0] - yaw * roll.cos()).abs() < 1e-5,
            "{edit:?}"
        );
        assert!(
            (edit.yaw_horizontal[1] - yaw * roll.sin()).abs() < 1e-5,
            "{edit:?}"
        );
        Ok(())
    }

    #[test]
    fn inspector_picks_and_addresses_drawable_instances_without_expanding_the_tree()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
struct Position { position: point3d, color: color, data-x: float }
struct Filter { exclude: [string] }
export component Workshop inherits Window {
    width: 240px; height: 120px;
    in-out property <bool> sliced: false;
    in-out property <bool> excluded: false;
    stage := SceneView3D {
        width: 240px; height: 120px;
        camera: "eye";
        render-models <- Filter { exclude: root.excluded ? ["fleet"] : [] };
        eye := Camera3D { position: Point3D.new(0, 0, 8); orthographic-height: 3; }
        fleet := Model3D {
            mesh: "primitive:box";
            instance-start-index <- root.sliced ? 1 : 0;
            instance-table <- Scene3D.instance-table([
                Position { position: Point3D.new(-1, 0, 0), color: #f23456, data-x: 0.25 },
                Position { position: Point3D.new(1, 0, 0), color: #42aa65, data-x: 0.75 },
            ]);
        }
    }
}
"#;
        let path = std::env::current_dir()?.join("xrack-instance-inspector.xr");
        let filename = path.to_str().ok_or("invalid preview test path")?;
        let preview = xrack_compiler::prepare_preview(source, filename, Default::default())?;
        let instance =
            xrack_interpreter::Program::from_module(&preview.module)?.create("Workshop")?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(240.0, 120.0), &mut Text);
        let tree = tree(&root, &layout);
        let view = tree.viewports.first().ok_or("missing viewport")?;
        let fleet = view
            .nodes
            .iter()
            .find(|node| node.id == "fleet")
            .ok_or("missing model")?;
        let row = fleet.row.ok_or("missing source row")?;
        assert_eq!(
            view.nodes.iter().filter(|node| node.id == "fleet").count(),
            1
        );
        let batch =
            select(&root, &layout, &view.path, Some(row), "fleet").ok_or("missing batch")?;
        assert_eq!(batch.instance_options.ok_or("missing choices")?.count, 2);
        let bounds = batch.outline.ok_or("missing batch outline")?;
        assert!((bounds[0][0] - 60.0).abs() < 0.01);
        assert!((bounds[1][0] - 180.0).abs() < 0.01);
        let first =
            pick(&root, &layout, Point { x: 80.0, y: 60.0 }, false).ok_or("missing first pick")?;
        let second = select_instance(&root, &layout, &view.path, row, [-1, 1])
            .ok_or("missing second instance")?;
        for (item, index, anchor, color) in [
            (first, 0, [80.0, 60.0], "#f23456ff"),
            (second, 1, [160.0, 60.0], "#42aa65ff"),
        ] {
            assert!(item.instance && item.translation.is_none());
            assert_eq!(item.tree_id.as_deref(), Some("fleet"));
            assert_eq!(
                item.instance_options.ok_or("missing instance")?.index,
                index
            );
            let position = item.instance_anchor.ok_or("missing anchor")?;
            assert!(
                position
                    .into_iter()
                    .zip(anchor)
                    .all(|(x, y)| (x - y).abs() < 0.01)
            );
            let bounds = item.outline.ok_or("missing instance outline")?;
            assert!((bounds[0][0] - (anchor[0] - 20.0)).abs() < 0.01);
            assert!((bounds[1][0] - (anchor[0] + 20.0)).abs() < 0.01);
            assert!(
                item.properties
                    .contains(&("instance-color".into(), color.to_owned()))
            );
            assert_eq!(item.source.ok_or("missing model source")?.file, filename);
        }
        assert!(select_instance(&root, &layout, &view.path, row, [-1, 8]).is_none());

        instance.set("sliced", xrack_interpreter::HostValue::Bool(true))?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(240.0, 120.0), &mut Text);
        assert!(select_instance(&root, &layout, &view.path, row, [-1, 0]).is_none());
        let sliced = select_instance(&root, &layout, &view.path, row, [-1, 1])
            .ok_or("missing surviving instance")?;
        assert_eq!(
            sliced
                .instance_options
                .ok_or("missing instance options")?
                .count,
            1
        );
        instance.set("excluded", xrack_interpreter::HostValue::Bool(true))?;
        let root = instance.try_render()?;
        let layout = xrack_layout::layout(&root, Size::new(240.0, 120.0), &mut Text);
        assert!(select_instance(&root, &layout, &view.path, row, [-1, 1]).is_none());
        Ok(())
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
            assert!(
                selected
                    .properties
                    .contains(&("size".into(), size.to_owned()))
            );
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
        assert!(selected.outline.is_none());
        assert!(selected.source.is_some());
        assert!(
            selected
                .properties
                .contains(&("intensity".into(), "1.5".into()))
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
}
