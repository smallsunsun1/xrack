use crate::{
    Instance, Node, PropertySource, ReloadableInstance, Value, Visual, live::SavedSources,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
};
use xrack_mlir::OperationRef;
use xrack_runtime::ItemKind;
use xrack_runtime::WindowInspector;

const MAX_ROWS: usize = 12;
const MAX_STRING: usize = 256;
const MAX_NODES: usize = 128;
const MAX_DEPTH: usize = 24;
const MAX_ELEMENT_PROPERTIES: usize = 32;

pub(crate) type SourceVersions = BTreeMap<PathBuf, u32>;

pub(crate) fn source_versions(sources: &SavedSources) -> SourceVersions {
    sources
        .iter()
        .filter_map(|(path, contents)| {
            let text = contents.as_ref().ok()?;
            // FNV-1a over UTF-8, also computed on the document before a definition jump.
            let version = text.bytes().fold(0x811c9dc5u32, |hash, byte| {
                (hash ^ u32::from(byte)).wrapping_mul(0x01000193)
            });
            Some((path.clone(), version))
        })
        .collect()
}

#[derive(Clone, Serialize)]
pub(crate) struct Source {
    file: String,
    line: usize,
    column: usize,
}

impl Source {
    pub(crate) fn from_operation(op: OperationRef<'_>) -> Option<Self> {
        let file = op.source_file()?;
        if !Path::new(file).is_absolute()
            || !Path::new(file).extension().is_some_and(|ext| ext == "xr")
        {
            return None;
        }
        let span = op.span();
        Some(Self {
            file: file.into(),
            line: span.line,
            column: span.column,
        })
    }
}

#[derive(Serialize)]
struct Entry<'a> {
    key: String,
    #[serde(skip)]
    path: Vec<usize>,
    parent: Option<usize>,
    kind: String,
    name: Option<String>,
    source: Option<&'a Source>,
    #[serde(rename = "componentSource")]
    component_source: Option<Json>,
    #[serde(rename = "componentProperties")]
    component_properties: Vec<Json>,
    #[serde(skip)]
    component: Option<Instance>,
    properties: Vec<Json>,
}

#[derive(Default, Serialize)]
struct Tree<'a> {
    nodes: Vec<Entry<'a>>,
    truncated: bool,
    #[serde(skip)]
    details: bool,
    #[serde(skip)]
    retain_components: bool,
}

impl<'a> Tree<'a> {
    fn collect(
        &mut self,
        instance: &'a Instance,
        scene: &Node,
        node: &Node,
        parent: Option<usize>,
        scope: &str,
        path: &mut Vec<usize>,
    ) {
        if self.nodes.len() >= MAX_NODES || path.len() >= MAX_DEPTH {
            self.truncated = true;
            return;
        }
        if node.kind == ItemKind::Empty && !node.is_visible() {
            return;
        }
        let name = node.element_id();
        let target = instance.inspect_target(scene, path).filter(|(_, element)| {
            let same_id = element.id.as_ref() == name.unwrap_or_default();
            same_id
                && match &element.visual {
                    Visual::Builtin(kind) => {
                        xrack_resources::visual::scene_element(*kind).0 == node.kind
                    }
                    Visual::Instance { .. } => true,
                }
        });
        let component = target.as_ref().and_then(|(owner, element)| {
            matches!(element.visual, Visual::Instance { .. })
                .then(|| owner.children().get(&element.key).cloned())
                .flatten()
        });
        let is_root = parent.is_none();
        let source = if is_root {
            instance.definition().source.as_ref()
        } else {
            target
                .as_ref()
                .and_then(|(_, element)| element.source.as_ref())
        };
        let parent_key = parent.map_or(scope, |index| &self.nodes[index].key);
        let key = match (parent, name, node.row_key) {
            (None, _, _) => "root".to_owned(),
            (_, Some(name), None) => format!("{scope}/#{name}"),
            (_, _, Some(row)) => format!("{parent_key}/{row:?}"),
            _ => format!(
                "{parent_key}/{}:{}",
                node.kind,
                path.last().copied().unwrap_or_default()
            ),
        };
        let kind = target
            .as_ref()
            .map_or(node.kind.name(), |(_, element)| match &element.visual {
                Visual::Instance { component, .. } => component,
                Visual::Builtin(kind) => kind.name(),
            });
        let component_source = component
            .as_ref()
            .and_then(|child| child.definition().source.as_ref())
            .map(|source| json!(source));
        let component_properties = component
            .as_ref()
            .filter(|_| self.details)
            .map(|child| public_properties(child, MAX_ELEMENT_PROPERTIES))
            .unwrap_or_default();
        let child_scope = if component.is_some() || node.row_key.is_some() {
            key.clone()
        } else {
            scope.to_owned()
        };
        let index = self.nodes.len();
        self.nodes.push(Entry {
            key,
            path: path.clone(),
            parent,
            kind: shortened(kind),
            name: name.map(shortened),
            source,
            component_source,
            component_properties,
            component: if self.retain_components {
                component
            } else {
                None
            },
            properties: if self.details {
                element_properties(node)
            } else {
                Vec::new()
            },
        });
        for (slot, child) in node.materialized_children() {
            if self.nodes.len() >= MAX_NODES {
                self.truncated = true;
                break;
            }
            path.push(slot);
            self.collect(instance, scene, child, Some(index), &child_scope, path);
            path.pop();
        }
    }
}

pub(crate) fn sync_targets(instance: &Instance, scene: &Rc<Node>, inspector: &WindowInspector) {
    let mut tree = Tree::default();
    tree.collect(instance, scene, scene, None, "root", &mut Vec::new());
    inspector.set_targets(
        scene,
        tree.nodes
            .into_iter()
            .map(|node| (node.key, node.path))
            .collect(),
    );
}

fn spatial_tree(
    scene: &Node,
    tree: &Tree<'_>,
    inspector: &WindowInspector,
    positions: bool,
) -> Json {
    let selected = inspector.spatial_selection();
    let mut remaining = 512;
    let mut truncated = false;
    let mut views = Vec::new();
    let mut detail = None;
    for viewport in &tree.nodes {
        let Some(node) = scene.at_path(&viewport.path) else {
            continue;
        };
        if node.kind != ItemKind::SceneView3D || !node.is_visible() {
            continue;
        }
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node.properties.get("model")
        else {
            continue;
        };
        let mut rows = model.inspection_nodes();
        truncated |= rows.len() > remaining;
        rows.truncate(remaining);
        remaining -= rows.len();
        if let Some((key, object)) = &selected
            && key == &viewport.key
            && let Some(row) = rows.iter().find(|row| &row.id == object)
        {
            detail = Some(json!({
                "row": row.row, "position": row.world_position, "visible": row.visible,
                "materialSlots": model.inspection_material_slots(row.row),
            }));
        }
        views.push(json!({
            "key": viewport.key, "name": viewport.name, "path": viewport.path,
            "nodes": rows.iter().map(|row| {
                let mut item = json!({
                    "row": row.row, "id": shortened(&row.id), "parent": row.parent,
                    "kind": row.kind, "visible": row.visible,
                });
                if positions { item["worldPosition"] = json!(row.world_position); }
                item
            }).collect::<Vec<_>>(),
        }));
    }
    json!({
        "views": views, "truncated": truncated,
        "selection": selected.map(|(viewport, object)| json!({
            "viewport": viewport, "object": object, "detail": detail,
        })),
    })
}

/// A DevTools query must not attach the interactive inspector, enter picking
/// mode or change a selection. A plain tree is enough to find the viewports.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) fn spatial_snapshot(ui: &ReloadableInstance) -> Json {
    let instance = ui.current();
    let scene = match instance.try_render() {
        Ok(scene) => scene,
        Err(err) => return json!({"error":shortened(&err.to_string())}),
    };
    let mut tree = Tree::default();
    tree.collect(&instance, &scene, &scene, None, "root", &mut Vec::new());
    let mut spatial = spatial_tree(&scene, &tree, ui.inspector(), true);
    if tree.truncated {
        spatial["truncated"] = json!(true);
    }
    json!({"generation":instance.trace().map(|t|t.generation()),"spatialTree":spatial})
}

pub(crate) fn snapshot(ui: &ReloadableInstance, versions: SourceVersions) -> Json {
    let instance = ui.current();
    let mut payload = json!({"version": 1, "properties": public_properties(&instance, 128)});
    payload["sourceVersions"] = json!(versions);
    if let Some(trace) = instance.trace() {
        payload["trace"] = trace.snapshot();
    }
    let inspector = ui.inspector();
    if let Some(events) = inspector.trace_events() {
        payload["diagnostics"] = Json::Array(
            events
                .into_iter()
                .map(|event| {
                    Json::Object(
                        event
                            .into_iter()
                            .map(|(key, value)| {
                                let value = match value {
                                    xrack_runtime::ui_trace::Field::Number(value) => json!(value),
                                    xrack_runtime::ui_trace::Field::Text(value) => json!(value),
                                };
                                (key.into(), value)
                            })
                            .collect(),
                    )
                })
                .collect(),
        );
    }
    if let Some((actions, truncated, text_capture)) = inspector.recording() {
        let steps: Vec<_> = actions
            .into_iter()
            .map(|action| match action {
                xrack_runtime::RecordedAction::Click { id } => json!({"type": "click", "id": id}),
                xrack_runtime::RecordedAction::Fill { id, text } => {
                    json!({"type": "fill", "id": id, "text": text})
                }
                xrack_runtime::RecordedAction::Reload { generation } => {
                    json!({"type": "reload_layout", "generation": generation})
                }
            })
            .collect();
        payload["recording"] = json!({
            "version": 1, "steps": steps, "truncated": truncated, "textCapture": text_capture,
        });
    }
    fn events(sample: &xrack_runtime::update_profile::UpdateSample) -> Vec<serde_json::Value> {
        sample
            .causes
            .iter()
            .map(|c| {
                json!({
                    "kind": c.kind,"target":c.target,"source":c.source,"before":c.before,
                    "after":c.after,"nanos":c.nanos,"bytes":c.bytes
                })
            })
            .collect()
    }
    if let Some(samples) = inspector.samples() {
        payload["updatePlan"] = instance.program().update_plan.as_ref().clone();
        payload["updates"] = json!(samples.into_iter().map(|(id, generation, sample)| json!({
            "id": id, "generation": generation, "frame": sample.frame,
            "causes":events(&sample),"causesTruncated":sample.causes_truncated,"propertyEvaluations": sample.property_evaluations,
            "propertyCacheHits": sample.property_cache_hits, "layoutRuns": sample.layout_runs,
            "layoutReuses": sample.layout_reuses,
            "layoutDirectReuses": sample.layout_direct_reuses,
            "layoutReprojections": sample.layout_reprojections,
            "layoutReasons": sample.layout_reasons.into_iter().map(|(reason, count)| json!({
                "reason": format!("{reason:?}"), "count": count
            })).collect::<Vec<_>>(),
            "materializedRows": sample.materialized_rows,
            "cpuMicros": sample.cpu_micros,
            "modelRowsScanned": sample.model_rows_scanned,
            "modelRowsCloned": sample.model_rows_cloned,
            "viewRows": sample.view_rows.into_iter().map(|(id, rows)| json!({"id": id, "rows": rows})).collect::<Vec<_>>(),
            "visualBindingReads": sample.visual_binding_reads.into_iter().map(|(id, property, reads)| json!({
                "id": id, "property": property, "reads": reads,
            })).collect::<Vec<_>>(),
            "visualBindingReadsTruncated": sample.visual_binding_reads_truncated,
        })).collect::<Vec<_>>());
        payload["renderSamples"] = json!(inspector.render_samples().into_iter().map(|render| {
            let sample = render.update;
            let changes = render.scene;
            json!({
            "frame": render.frame, "generation": render.generation,
            "causes":events(&sample),"causesTruncated":sample.causes_truncated,"cpuMicros": sample.cpu_micros,
            "preparedRevision": render.prepared_revision,
            "sceneSync":{"compared":sample.scene_compared, "reused":sample.scene_reused,"reconciled":sample.scene_reconciled},
            "worker":sample.worker.map(|w|json!({
                "queueUs":w.queue_us,"encodeSubmitUs":w.encode_submit_us,"presentCallUs":w.present_call_us,
                "overlapUs":w.overlap_us,"deferredRedraws":w.deferred_redraws,"pressureUs":w.pressure_us,
            })),
            "inputToPresentSubmitMicros": render.input_to_submit_micros,
            "primitiveDispatches": sample.draw_primitives, "quadBatches": sample.quad_batches,
            "glyphBatches": sample.glyph_batches, "queueSubmissions": sample.gpu_submissions,
            "batchedVertexBytes": sample.vertex_bytes, "imageUploadBytes": sample.texture_upload_bytes,
            "geometryUploadBytes": sample.geometry_upload_bytes, "geometryReuses": sample.geometry_reuses,
            "sceneChanges": {
                "inserted": changes.inserted, "removed": changes.removed, "moved": changes.moved,
                "pooledRows": changes.pooled_rows, "reusedRows": changes.reused_rows,
                "measure": changes.measure, "transform": changes.transform, "clip": changes.clip,
                "paint": changes.paint, "input": changes.input, "accessibility": changes.accessibility,
            },
        })}).collect::<Vec<_>>());
        payload["viewportStatistics"] = viewport_statistics_json(&inspector.viewport_statistics());
        payload["presentedFrames"] = json!(inspector.presentations().into_iter().map(|sample| json!({
            "frame": sample.frame, "generation": sample.generation, "hostMicros": sample.host_micros,
            "inputToPresentedMicros": sample.input_to_present_micros,
        })).collect::<Vec<_>>());
    }
    match instance.try_render() {
        Ok(scene) => {
            let mut tree = Tree {
                details: true,
                ..Tree::default()
            };
            tree.collect(&instance, &scene, &scene, None, "root", &mut Vec::new());
            let inspector = ui.inspector();
            if inspector.attached() {
                if !inspector.matches_scene(&scene) {
                    inspector.set_targets(
                        &scene,
                        tree.nodes
                            .iter()
                            .map(|node| (node.key.clone(), node.path.clone()))
                            .collect(),
                    );
                }
                payload["spatialTree"] = spatial_tree(&scene, &tree, inspector, false);
                let (key, pick_revision) = inspector.selection();
                payload["inspection"] = json!({
                    "key": key,
                    "pickRevision": pick_revision,
                    "picking": inspector.picking(),
                });
            }
            payload["tree"] = json!(tree);
        }
        Err(error) => payload["treeError"] = json!(shortened(&error.to_string())),
    }
    payload
}

pub(crate) fn text_target(
    ui: &ReloadableInstance,
    key: &str,
) -> Result<(Rc<Node>, Vec<usize>), &'static str> {
    let instance = ui.current();
    let scene = instance.try_render().map_err(|_| "NOT_CAPTURED")?;
    let mut tree = Tree::default();
    tree.collect(&instance, &scene, &scene, None, "root", &mut Vec::new());
    let mut matches = tree.nodes.into_iter().filter(|n| n.key == key);
    let entry = matches.next().ok_or("NOT_FOUND")?;
    if matches.next().is_some() {
        return Err("AMBIGUOUS_TARGET");
    }
    let node = scene.at_path(&entry.path).ok_or("NOT_FOUND")?;
    if node.has_sensitive_input() {
        return Err("DENIED");
    }
    Ok((scene, entry.path))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ModelQuery {
    node_key: String,
    property: String,
    offset: usize,
    limit: usize,
    generation: Option<u64>,
}

pub(crate) fn model_page(
    ui: &ReloadableInstance,
    query: &ModelQuery,
    versions: SourceVersions,
) -> Json {
    let root = ui.current();
    let generation = root.trace().map(|trace| trace.generation());
    if query.generation.is_some() && query.generation != generation {
        return json!({"error": "Source generation changed. Resolve the component node again."});
    }
    if !(1..=24).contains(&query.limit) {
        return json!({"error": "Model query limit must be between 1 and 24"});
    }
    let instance = if query.node_key == "root" {
        root
    } else {
        let scene = match root.try_render() {
            Ok(scene) => scene,
            Err(error) => return json!({"error": shortened(&error.to_string())}),
        };
        let mut tree = Tree {
            retain_components: true,
            ..Tree::default()
        };
        tree.collect(&root, &scene, &scene, None, "root", &mut Vec::new());
        let Some(instance) = tree
            .nodes
            .into_iter()
            .find(|node| node.key == query.node_key)
            .and_then(|node| node.component)
        else {
            return json!({"error": "Component instance is absent from the inspected tree"});
        };
        instance
    };
    let value = match instance.read_public_value(&query.property) {
        Ok(value) => value,
        Err(error) => return json!({"error": shortened(&error.to_string())}),
    };
    let (kind, count, items, revision) = match value {
        Value::IntList(rows) => {
            let items = rows
                .iter()
                .skip(query.offset)
                .take(query.limit)
                .map(|number| json!(number.to_string()))
                .collect();
            ("IntList", rows.len(), items, None)
        }
        Value::IntModel(model) => {
            let (count, items) = model.inspect_rows(query.offset, query.limit, |number| {
                json!(number.to_string())
            });
            ("IntList", count, items, Some(model.edit_stamp()))
        }
        Value::DateList(rows) => {
            let items = rows
                .iter()
                .skip(query.offset)
                .take(query.limit)
                .map(|date| json!(date.to_string()))
                .collect();
            ("DateList", rows.len(), items, None)
        }
        Value::DateModel(model) => {
            let (count, items) =
                model.inspect_rows(query.offset, query.limit, |date| json!(date.to_string()));
            ("DateList", count, items, Some(model.edit_stamp()))
        }
        Value::StringList(rows) => {
            let items = rows
                .iter()
                .skip(query.offset)
                .take(query.limit)
                .map(|text| json!(shortened(text)))
                .collect();
            ("StringList", rows.len(), items, None)
        }
        Value::StringModel(model) => {
            let (count, items) =
                model.inspect_rows(query.offset, query.limit, |text| json!(shortened(text)));
            ("StringList", count, items, Some(model.edit_stamp()))
        }
        Value::Hit3DList(model) => {
            let (count, items) = model.inspect_rows(query.offset, query.limit, describe_hit);
            ("Hit3DList", count, items, Some(model.edit_stamp()))
        }
        Value::PhysicsContact3DList(model) => {
            let (count, items) =
                model.inspect_rows(query.offset, query.limit, describe_physics_contact);
            (
                "PhysicsContact3DList",
                count,
                items,
                Some(model.edit_stamp()),
            )
        }
        Value::PhysicsHit3DList(model) => {
            let (count, items) =
                model.inspect_rows(query.offset, query.limit, describe_physics_hit);
            ("PhysicsHit3DList", count, items, Some(model.edit_stamp()))
        }
        Value::RecordList(list) => {
            let model = list.model();
            let (count, items) = model.inspect_rows(query.offset, query.limit, |record| {
                json!(record_fields(record, 1))
            });
            ("RecordList", count, items, Some(model.edit_stamp()))
        }
        _ => return json!({"error": "The property is not a pageable model"}),
    };
    let end = query.offset + items.len();
    json!({
        "nodeKey": query.node_key, "property": query.property,
        "kind": kind, "count": count, "items": items, "offset": query.offset,
        "nextOffset": (end < count).then_some(end), "generation": generation,
        "modelRevision": revision.map(|(id, revision)| [id.to_string(), revision.to_string()]),
        "sourceVersions": versions,
    })
}

fn element_properties(node: &Node) -> Vec<Json> {
    let mut properties = vec![
        json!({"name": "visible", "kind": "Bool", "value": node.is_visible()}),
        json!({"name": "enabled", "kind": "Bool", "value": node.boolean("enabled", true)}),
    ];
    if let Some(list) = node.list_view().metrics {
        properties.push(json!({"name": "row-count", "kind": "Int", "value": list.row_count}));
    }
    properties.extend(
        node.properties
            .iter()
            .filter_map(|(name, value)| {
                if matches!(name, "visible" | "enabled") || name.starts_with("__") {
                    return None;
                }
                if node.has_sensitive_input()
                    && matches!(
                        name,
                        "text"
                            | "selected-text"
                            | "display-text"
                            | "preedit-text"
                            | "styled-content"
                            | "edit-text"
                    )
                {
                    return Some(json!({"name": name, "kind": "String", "value": "••••"}));
                }
                let mut property = json!({"name": name});
                describe(value, &mut property, 2, &mut 24);
                Some(property)
            })
            .take(MAX_ELEMENT_PROPERTIES),
    );
    properties
}

pub(crate) fn shortened(value: &str) -> String {
    let mut chars = value.chars();
    let mut result: String = chars.by_ref().take(MAX_STRING).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

fn public_properties(instance: &Instance, limit: usize) -> Vec<Json> {
    instance
        .definition()
        .properties
        .iter()
        .filter(|(member, definition)| member.owner == "root" && definition.public)
        .chain(
            instance
                .definition()
                .properties
                .iter()
                .filter(|(member, definition)| member.owner == "root" && !definition.public),
        )
        .take(limit)
        .map(|(member, definition)| {
            let name = &member.name;
            let mut property = json!({
                "name": name, "kind": format!("{:?}", definition.ty),
                "visibility": definition.visibility, "writable": definition.writable,
                "source": definition.location,
            });
            if let PropertySource::Alias(target) = &definition.source {
                property["alias"] = json!(format!("{}.{}", target.owner, target.name));
            }
            if definition.public {
                match instance.read_public_value(name) {
                    Ok(value) => describe_value(&mut property, &value, 3),
                    Err(error) => property["error"] = json!(shortened(&error.to_string())),
                }
            } else if instance
                .trace()
                .is_some_and(|trace| trace.captures_values())
            {
                match instance.cached_property(member) {
                    Some(value) => describe_value(&mut property, &value, 3),
                    None => property["status"] = json!("No cached value"),
                }
            } else {
                property["status"] = json!("Private value capture is disabled");
            }
            property
        })
        .collect()
}

fn describe_material(material: &xrack_runtime::MeshMaterial3D) -> Json {
    // Build the optical properties separately to bound macro expansion while
    // preserving the flat property names consumed by live inspectors.
    let mut out = json!({
        "valid": material.valid, "source-index": material.source_index,
        "slot": material.slot, "name": material.name, "workflow": material.workflow,
        "base-color": format!("#{:08x}", material.base_color.0),
        "base-color-map": material.base_color_map.is_valid(),
        "opacity": material.opacity, "alpha-mode": material.alpha_mode,
        "alpha-cutoff": material.alpha_cutoff, "metalness": material.metalness,
        "roughness": material.roughness, "glossiness": material.glossiness,
        "emissive-factor": [material.emissive_factor.x, material.emissive_factor.y, material.emissive_factor.z],
        "double-sided": material.double_sided,
        "maps": material.map_names().into_snapshot(),
        "clearcoat": material.clearcoat(), "clearcoat-roughness": material.clearcoat_roughness(),
        "transmission": material.transmission(), "index-of-refraction": material.index_of_refraction(),
        "thickness": material.thickness(), "dispersion": material.dispersion(),
        "attenuation-color": format!("#{:08x}", material.attenuation_color().0),
        "attenuation-distance": material.attenuation_distance(),
        "normal-strength": material.normal_strength(),
        "clearcoat-normal-strength": material.clearcoat_normal_strength(),
        "occlusion-amount": material.occlusion_amount(),
        "specular-amount": material.specular_amount(), "specular-tint": material.specular_tint(),
        "specular-color": format!("#{:08x}", material.specular_color().0),
        "anisotropy-strength": material.anisotropy_strength(),
        "anisotropy-rotation": material.anisotropy_rotation(),
        "sheen-color": format!("#{:08x}", material.sheen_color().0),
        "sheen-roughness": material.sheen_roughness(),
    });
    let tangent = material.hair_tangent();
    out["subsurface"] = json!(material.subsurface());
    out["subsurface-radius"] = json!(material.subsurface_radius());
    out["hair-strength"] = json!(material.hair_strength());
    out["hair-tangent"] = json!([tangent.x, tangent.y, tangent.z]);
    out["diffuse-transmission"] = json!(material.diffuse_transmission());
    out["diffuse-transmission-color"] =
        json!(format!("#{:08x}", material.diffuse_transmission_color().0));
    out["iridescence-factor"] = json!(material.iridescence_factor());
    out["iridescence-index-of-refraction"] = json!(material.iridescence_index_of_refraction());
    out["iridescence-thickness-minimum"] = json!(material.iridescence_thickness_minimum());
    out["iridescence-thickness-maximum"] = json!(material.iridescence_thickness_maximum());
    out
}

fn describe_physics_contact(contact: &xrack_runtime::PhysicsContact3D) -> Json {
    json!({
        "body": contact.body,
        "position": [contact.position.x, contact.position.y, contact.position.z],
        "normal": [contact.normal.x, contact.normal.y, contact.normal.z],
        "impulse": [contact.impulse.x, contact.impulse.y, contact.impulse.z],
        "normal-impulse": contact.normal_impulse,
    })
}

fn describe_physics_hit(hit: &xrack_runtime::PhysicsHit3D) -> Json {
    json!({
        "body": hit.body, "distance": hit.distance, "sensor": hit.sensor,
        "position": [hit.position.x, hit.position.y, hit.position.z],
        "normal": [hit.normal.x, hit.normal.y, hit.normal.z],
    })
}

fn describe_hit(value: &xrack_runtime::Hit3D) -> Json {
    json!({
        "valid": value.valid, "object-id": shortened(&value.object_id), "row-index": value.row_index, "distance": value.distance,
        "mesh-node-index": value.mesh_node_index, "instance-index": value.instance_index,
        "section-plane-index": value.section_plane_index,
        "entering": value.entering,
        "position": {"x": value.position.x, "y": value.position.y, "z": value.position.z},
        "normal": {"x": value.normal.x, "y": value.normal.y, "z": value.normal.z},
        "local-position": {"x": value.local_position.x, "y": value.local_position.y, "z": value.local_position.z},
        "local-normal": {"x": value.local_normal.x, "y": value.local_normal.y, "z": value.local_normal.z},
        "hit-kind": value.hit_kind(),
        "item-source": shortened(value.item_source()),
        "item-input": value.item_input(),
        "item-position": {"x": value.item_position().x.0, "y": value.item_position().y.0},
        "item-child-id": shortened(value.item_child_id()),
        "item-child-kind": value.item_child_kind(),
        "item-child-position": {"x": value.item_child_position().x.0, "y": value.item_child_position().y.0},
        "u": value.u, "v": value.v,
    })
}

pub(crate) fn describe_value(property: &mut Json, value: &Value, depth: usize) {
    describe(value.property_ref(), property, depth, &mut 24);
}

fn describe(
    value: xrack_runtime::PropertyRef<'_>,
    property: &mut Json,
    depth: usize,
    remaining: &mut usize,
) {
    use xrack_runtime::PropertyRef;
    let (kind, value) = match value {
        PropertyRef::Bool(value) => ("Bool", json!(value)),
        PropertyRef::Int(value) => ("Int", json!(value.to_string())),
        PropertyRef::Float(value) => ("Float", json!(value.to_string())),
        PropertyRef::String(value) => ("String", json!(shortened(value))),
        PropertyRef::Length(value) => ("Length", json!(format!("{}px", value.0))),
        PropertyRef::Vector3D(value) => (
            "Vector3D",
            json!({"x": value.x, "y": value.y, "z": value.z}),
        ),
        PropertyRef::Quaternion3D(value) => (
            "Quaternion3D",
            json!({"x": value.x(), "y": value.y(), "z": value.z(), "w": value.w()}),
        ),
        PropertyRef::Hit3D(value) => ("Hit3D", describe_hit(value)),
        PropertyRef::Point3D(value) => {
            ("Point3D", json!({"x": value.x, "y": value.y, "z": value.z}))
        }
        PropertyRef::SceneObjects(model) => ("SceneModel3D", json!({ "renderables": model.len() })),
        PropertyRef::PhysicsWorld3D(_) => ("PhysicsWorld3D", json!("simulation handle")),
        PropertyRef::WalkResult3D(value) => {
            let limit = if depth > 0 { MAX_ROWS } else { 0 };
            let (count, items) = value.crossings.inspect_rows(0, limit, describe_hit);
            let (contact_count, contacts) = value
                .collision_contacts
                .as_ref()
                .map_or_else(Default::default, |model| {
                    model.inspect_rows(0, limit, describe_hit)
                });
            (
                "WalkResult3D",
                json!({
                    "position": {"x": value.position.x, "y": value.position.y, "z": value.position.z},
                    "crossings": {"count": count, "items": items},
                    "contacts": {"count": contact_count, "items": contacts},
                    "support": describe_hit(&value.support),
                    "grounded": value.grounded,
                    "hit-wall": value.hit_wall,
                    "hit-ceiling": value.hit_ceiling,
                }),
            )
        }
        PropertyRef::RotationTrack3D(track) => (
            "RotationTrack3D",
            json!({"valid": track.valid(), "count": track.count(), "duration": track.duration()}),
        ),
        PropertyRef::InstanceTable3D(value) => (
            "InstanceTable3D",
            json!({"loaded": value.is_loaded(), "count": value.len()}),
        ),
        PropertyRef::Bounds3D(bounds) => {
            let point = |point: xrack_runtime::Point3D| [point.x, point.y, point.z];
            (
                "Bounds3D",
                json!({"valid": bounds.valid(), "min": point(bounds.min()), "max": point(bounds.max())}),
            )
        }
        PropertyRef::MeshNode3D(node) => (
            "MeshNode3D",
            json!({
                "valid": node.valid(), "name": node.name, "path": node.path, "source-index": node.source_index,
                "parent-index": node.parent_index, "origin": [node.origin.x, node.origin.y, node.origin.z],
                "has-mesh": node.has_mesh, "has-camera": node.has_camera, "has-light": node.has_light,
            }),
        ),
        PropertyRef::MeshMaterial3D(material) => ("MeshMaterial3D", describe_material(material)),
        PropertyRef::TextureData3D(value) => (
            "TextureData3D",
            json!({
                "valid": value.is_valid(), "width": value.width(), "height": value.height(), "depth": value.depth(),
            }),
        ),
        PropertyRef::MeshAsset3D(value) => ("MeshAsset3D", json!({"loaded": value.is_loaded()})),
        PropertyRef::TextureData2D(value) => (
            "TextureData2D",
            json!({
                "valid": value.is_valid(), "width": value.width(), "height": value.height(),
                "wrap-u": value.wrap_u(), "wrap-v": value.wrap_v(),
                "min-filter": value.min_filter(), "mag-filter": value.mag_filter(),
                "mip-filter": value.mip_filter(), "max-anisotropy": value.max_anisotropy(),
                "uv-set": value.uv_set(), "uv-transform": value.uv_transform().coefficients(),
            }),
        ),
        PropertyRef::Instance3D(value) => (
            "Instance3D",
            json!({
                "valid": value.valid, "object-id": value.object_id,
                "row-index": value.row_index, "mesh-node-index": value.mesh_node_index,
                "instance-index": value.instance_index,
                "color": format!("#{:08x}", value.color.0),
                "origin": {"x": value.origin.x, "y": value.origin.y, "z": value.origin.z},
                "axis-x": {"x": value.axis_x.x, "y": value.axis_x.y, "z": value.axis_x.z},
                "axis-y": {"x": value.axis_y.x, "y": value.axis_y.y, "z": value.axis_y.z},
                "axis-z": {"x": value.axis_z.x, "y": value.axis_z.y, "z": value.axis_z.z},
                "data-x": value.data_x, "data-y": value.data_y,
                "data-z": value.data_z, "data-w": value.data_w,
            }),
        ),
        PropertyRef::Bounds2D(value) => (
            "Bounds2D",
            json!({
                "valid": value.valid(),
                "min": {"x": value.min().x.0, "y": value.min().y.0},
                "max": {"x": value.max().x.0, "y": value.max().y.0},
                "width": value.width().0,
                "height": value.height().0,
            }),
        ),
        PropertyRef::ViewRay3D(value) => (
            "ViewRay3D",
            json!({
                "origin": {"x": value.origin.x, "y": value.origin.y, "z": value.origin.z},
                "direction": {"x": value.direction.x, "y": value.direction.y, "z": value.direction.z},
                "near-distance": value.near_distance,
                "far-distance": value.far_distance,
                "valid": value.valid,
            }),
        ),
        PropertyRef::ProjectedPoint3D(value) => (
            "ProjectedPoint3D",
            json!({
                "point": {"x": value.point.x.0, "y": value.point.y.0},
                "depth": value.depth, "valid": value.valid, "inside": value.inside,
            }),
        ),
        PropertyRef::SurfaceAnchor3D(value) => (
            "SurfaceAnchor3D",
            json!({"position": {"x": value.position.x, "y": value.position.y, "z": value.position.z}, "valid": value.valid}),
        ),
        PropertyRef::RenderStats3D(value) => {
            let mut sample = json!({
                "valid": value.valid,
                "revision": value.revision,
                "frame": value.frame,
                "work": value.work,
                "output-width": value.output_width,
                "output-height": value.output_height,
                "raster-width": value.raster_width,
                "raster-height": value.raster_height,
                "samples": value.samples,
                "cpu-micros": value.cpu_micros,
                "commands-complete": value.commands_complete,
                "render-passes": value.render_passes,
                "compute-passes": value.compute_passes,
                "compute-dispatches": value.compute_dispatches,
                "draw-calls": value.draw_calls,
                "draw-vertex-references": value.draw_vertex_references,
                "mesh-draws": value.mesh_draws,
                "mesh-vertices": value.mesh_vertices,
                "sprite-draws": value.sprite_draws,
                "sprites": value.sprites,
                "particle-budget": value.particle_budget,
                "particle-candidates": value.particle_candidates,
                "particle-submitted": value.particle_submitted,
                "particle-prepare-micros": value.particle_prepare_micros,
                "shadow-passes": value.shadow_passes,
                "reflection-faces": value.reflection_faces,
                "capture-passes": value.capture_passes,
                "depth-prepass-draws": value.depth_prepass_draws,
                "mesh-upload-bytes": value.mesh_upload_bytes,
                "gpu-supported": value.gpu_supported,
                "gpu-valid": value.gpu_valid,
                "gpu-nanos": value.gpu_nanos,
                "gpu-passes": value.gpu_passes,
                "gpu-truncated": value.gpu_truncated,
            });
            for (name, metric) in [
                ("frame-timing-valid", json!(value.frame_timing_valid)),
                ("frame-interval-micros", json!(value.frame_interval_micros)),
                (
                    "max-frame-interval-micros",
                    json!(value.max_frame_interval_micros),
                ),
                ("frames-per-second", json!(value.frames_per_second)),
                (
                    "frame-timing-truncated",
                    json!(value.frame_timing_truncated),
                ),
                ("presentation-frame", json!(value.presentation_frame)),
                (
                    "presentation-timing-valid",
                    json!(value.presentation_timing_valid),
                ),
                (
                    "presentation-interval-micros",
                    json!(value.presentation_interval_micros),
                ),
                (
                    "max-presentation-interval-micros",
                    json!(value.max_presentation_interval_micros),
                ),
                (
                    "presentations-per-second",
                    json!(value.presentations_per_second),
                ),
                (
                    "presentation-timing-truncated",
                    json!(value.presentation_timing_truncated),
                ),
                ("resource-frame", json!(value.resource_frame)),
                ("graphics-backend", json!(value.graphics_backend)),
                ("cached-mesh-buffers", json!(value.cached_mesh_buffers)),
                ("cached-mesh-bytes", json!(value.cached_mesh_bytes)),
                ("cached-textures", json!(value.cached_textures)),
                ("cached-texture-bytes", json!(value.cached_texture_bytes)),
                ("packed-texture-bytes", json!(value.packed_texture_bytes)),
                ("viewport-cache-bytes", json!(value.viewport_cache_bytes)),
                ("scene-draw-pipelines", json!(value.scene_draw_pipelines)),
                ("effect-pipelines", json!(value.effect_pipelines)),
                ("sky-compute-pipelines", json!(value.sky_compute_pipelines)),
                ("allocator-available", json!(value.allocator_available)),
                ("device-allocations", json!(value.device_allocations)),
                (
                    "device-allocated-bytes",
                    json!(value.device_allocated_bytes),
                ),
                ("device-reserved-bytes", json!(value.device_reserved_bytes)),
            ] {
                sample[name] = metric;
            }
            ("RenderStats3D", sample)
        }
        PropertyRef::Point2D(value) => ("Point2D", json!({"x": value.x.0, "y": value.y.0})),
        PropertyRef::Vector2D(value) => ("Vector2D", json!({"x": value.x.0, "y": value.y.0})),
        PropertyRef::Transform2D(value) => ("Transform2D", json!(value.coefficients())),
        PropertyRef::Transform3D(value) => ("Transform3D", json!(value.coefficients())),
        PropertyRef::Percent(value) => ("Percent", json!(format!("{}%", value.0 * 100.0))),
        PropertyRef::Color(value) => ("Color", json!(format!("#{:08x}", value.0))),
        PropertyRef::Hit3DList(model) if depth > 0 => {
            let (count, items) = model.inspect_rows(0, MAX_ROWS, describe_hit);
            set_items(property, "Hit3DList", count, items);
            return;
        }
        PropertyRef::PhysicsContact3D(contact) => {
            ("PhysicsContact3D", describe_physics_contact(contact))
        }
        PropertyRef::PhysicsHit3D(contact) => ("PhysicsHit3D", describe_physics_hit(contact)),
        PropertyRef::PhysicsContact3DList(model) if depth > 0 => {
            let (count, items) = model.inspect_rows(0, MAX_ROWS, describe_physics_contact);
            set_items(property, "PhysicsContact3DList", count, items);
            return;
        }
        PropertyRef::PhysicsHit3DList(model) if depth > 0 => {
            let (count, items) = model.inspect_rows(0, MAX_ROWS, describe_physics_hit);
            set_items(property, "PhysicsHit3DList", count, items);
            return;
        }
        PropertyRef::IntList(items) if depth > 0 => {
            let sample: Vec<_> = items.iter().take(MAX_ROWS).map(i64::to_string).collect();
            set_items(property, "IntList", items.len(), sample);
            return;
        }
        PropertyRef::IntModel(model) if depth > 0 => {
            let (count, sample) = model.inspect_rows(0, MAX_ROWS, i64::to_string);
            set_items(property, "IntList", count, sample);
            return;
        }
        PropertyRef::DateList(items) if depth > 0 => {
            let sample: Vec<_> = items
                .iter()
                .take(MAX_ROWS)
                .map(ToString::to_string)
                .collect();
            set_items(property, "DateList", items.len(), sample);
            return;
        }
        PropertyRef::DateModel(model) if depth > 0 => {
            let (count, sample) = model.inspect_rows(0, MAX_ROWS, ToString::to_string);
            set_items(property, "DateList", count, sample);
            return;
        }
        PropertyRef::StringList(items) if depth > 0 => {
            let sample: Vec<_> = items
                .iter()
                .take(MAX_ROWS)
                .map(|item| shortened(item))
                .collect();
            set_items(property, "StringList", items.len(), sample);
            return;
        }
        PropertyRef::StringModel(model) if depth > 0 => {
            let (count, sample) = model.inspect_rows(0, MAX_ROWS, |item| shortened(item));
            set_items(property, "StringList", count, sample);
            return;
        }
        PropertyRef::RecordList(list) if depth > 0 => {
            let (count, sample) = list
                .model()
                .inspect_rows(0, 4, |item| sample_fields(item, depth - 1, remaining));
            set_items(property, "RecordList", count, sample);
            return;
        }
        PropertyRef::Record(record) if depth > 0 => {
            if property["kind"].is_null() {
                property["kind"] = json!(record.name());
            }
            let fields = sample_fields(record, depth - 1, remaining);
            if record.fields().len() > fields.len() {
                property["truncated"] = json!(true);
            }
            property["fields"] = json!(fields);
            return;
        }
        PropertyRef::StringList(items) => ("StringList", json!(format!("{} rows", items.len()))),
        PropertyRef::Hit3DList(rows) => ("Hit3DList", json!(format!("{} rows", rows.len()))),
        PropertyRef::PhysicsContact3DList(rows) => (
            "PhysicsContact3DList",
            json!(format!("{} rows", rows.len())),
        ),
        PropertyRef::PhysicsHit3DList(rows) => {
            ("PhysicsHit3DList", json!(format!("{} rows", rows.len())))
        }
        PropertyRef::IntList(items) => ("IntList", json!(format!("{} rows", items.len()))),
        PropertyRef::DateList(items) => ("DateList", json!(format!("{} rows", items.len()))),
        PropertyRef::DateModel(model) => (
            "DateList",
            json!(format!("{} rows", model.inspect_rows(0, 0, |_| ()).0)),
        ),
        PropertyRef::IntModel(model) => (
            "IntList",
            json!(format!("{} rows", model.inspect_rows(0, 0, |_| ()).0)),
        ),
        PropertyRef::StringModel(model) => (
            "StringList",
            json!(format!("{} rows", model.inspect_rows(0, 0, |_| ()).0)),
        ),
        PropertyRef::Record(record) => ("Record", json!(record.name())),
        PropertyRef::Choice(_) => ("Choice", json!("Record choices")),
        PropertyRef::RecordList(_) => ("RecordList", json!("Record model")),
        PropertyRef::Image(_) | PropertyRef::ImageAsset(_) => ("Image", json!("Image resource")),
        other => {
            // Stop formatting large texts or objects once the preview is full.
            let mut summary = BoundedString(String::new());
            let _ = std::fmt::write(&mut summary, format_args!("{other:?}"));
            let kind = summary.0.split(['(', '{', ' ']).next().unwrap_or("Value");
            if property["kind"].is_null() {
                property["kind"] = json!(kind);
            }
            property["value"] = json!(summary.0);
            return;
        }
    };
    if property["kind"].is_null() {
        property["kind"] = json!(kind);
    }
    property["value"] = value;
}

const MAX_FIELDS: usize = 6;

fn record_fields(record: &xrack_runtime::RecordValue, depth: usize) -> Vec<Json> {
    sample_fields(record, depth, &mut 24)
}

fn sample_fields(
    record: &xrack_runtime::RecordValue,
    depth: usize,
    remaining: &mut usize,
) -> Vec<Json> {
    let mut fields = Vec::new();
    for (name, value) in record.fields().take(MAX_FIELDS) {
        if *remaining == 0 {
            break;
        }
        *remaining -= 1;
        let mut field = json!({"name": name});
        describe(value.property_ref(), &mut field, depth, remaining);
        fields.push(field);
    }
    fields
}

fn set_items<T: Serialize>(property: &mut Json, kind: &str, count: usize, items: Vec<T>) {
    if property["kind"].is_null() {
        property["kind"] = json!(kind);
    }
    property["count"] = json!(count);
    property["items"] = json!(items);
}

struct BoundedString(String);

impl std::fmt::Write for BoundedString {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let remaining = MAX_STRING.saturating_sub(self.0.len());
        if text.len() <= remaining {
            self.0.push_str(text);
            Ok(())
        } else {
            self.0
                .push_str(&text[..text.floor_char_boundary(remaining)]);
            self.0.push('…');
            Err(std::fmt::Error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Program, live_trace::Trace};
    use std::cell::Cell;
    use xrack_runtime::Component;

    const UI: &str = r#"
        export component Search inherits Window {
            in-out property <[string]> results: [];
            property <int> untouched <- root.read_private();
            pure callback read_private() -> int;
            callback search(query: string);
            go := Button {
                clicked => { root.search("XRack"); }
            }
        }
    "#;

    const SEARCH_PATH: &str = if cfg!(windows) {
        "C:/tmp/xrack-debug/search.xr"
    } else {
        "/tmp/xrack-debug/search.xr"
    };

    fn program(source: &str) -> Program {
        let document = xrack_parser::parse(source).unwrap();
        let module = xrack_mlir::lower_module(&document, SEARCH_PATH).unwrap();
        Program::from_module(&module).unwrap()
    }

    #[test]
    fn material_description_keeps_base_and_optical_properties_on_one_object() {
        let material = xrack_runtime::MeshMaterial3D::default();
        let mut property = json!({});
        describe_value(&mut property, &Value::MeshMaterial3D(material.clone()), 2);
        assert_eq!(property["kind"], "MeshMaterial3D");
        let shown = &property["value"];
        assert_eq!(shown["valid"], material.valid);
        assert_eq!(shown["sheen-roughness"], json!(material.sheen_roughness()));
        assert_eq!(shown["subsurface"], json!(material.subsurface()));
        assert_eq!(
            shown["subsurface-radius"],
            json!(material.subsurface_radius())
        );
        assert_eq!(shown["hair-strength"], json!(material.hair_strength()));
        let t = material.hair_tangent();
        assert_eq!(shown["hair-tangent"], json!([t.x, t.y, t.z]));
        assert_eq!(
            shown["diffuse-transmission"],
            json!(material.diffuse_transmission())
        );
        assert_eq!(
            shown["iridescence-thickness-maximum"],
            json!(material.iridescence_thickness_maximum())
        );
    }

    #[test]
    fn snapshots_retain_calls_locations_and_paginate_owned_model_across_reload() {
        let mut ui = ReloadableInstance::new(program(UI).create("Search").unwrap());
        let trace = Rc::new(Trace::new(true));
        ui.current().attach_trace(trace);
        let reads = Rc::new(Cell::new(0));
        ui.on("read_private", {
            let reads = reads.clone();
            Rc::new(move |_| {
                reads.set(reads.get() + 1);
                Ok(Some(Value::Int(42)))
            })
        })
        .unwrap();
        let calls = Rc::new(Cell::new(0));
        ui.on("search", {
            let calls = calls.clone();
            Rc::new(move |args| {
                assert_eq!(args, &[Value::String("XRack".into())]);
                calls.set(calls.get() + 1);
                Ok(None)
            })
        })
        .unwrap();
        ui.current()
            .set(
                "results",
                Value::StringList((0..20).map(|i| format!("result {i}")).collect()),
            )
            .unwrap();
        assert!(ui.dispatch("go", "clicked"));
        assert_eq!(calls.get(), 1);

        let state = snapshot(&ui, BTreeMap::new());
        let properties = state["properties"].as_array().unwrap();
        assert_eq!(properties[0]["name"], "results");
        assert_eq!(properties[0]["count"], 20);
        assert_eq!(properties[0]["visibility"], "in-out");
        assert_eq!(properties[1]["status"], "No cached value");
        assert_eq!(reads.get(), 0);
        let frames = state["trace"]["frames"].as_array().unwrap();
        let call = frames
            .iter()
            .find(|frame| frame["name"] == "search")
            .unwrap();
        let parent = frames
            .iter()
            .find(|frame| frame["id"] == call["parentId"])
            .unwrap();
        assert_eq!(parent["name"], "clicked");
        assert_eq!(call["parameters"][0]["name"], "query");
        assert_eq!(call["parameters"][0]["value"], "XRack");
        assert_eq!(call["callSite"]["file"], SEARCH_PATH);
        assert!(call["callSite"]["line"].as_u64() > call["source"]["line"].as_u64());

        let query = ModelQuery {
            node_key: "root".into(),
            property: "results".into(),
            offset: 13,
            limit: 2,
            generation: Some(0),
        };
        let page = model_page(&ui, &query, BTreeMap::new());
        assert_eq!(page["items"], json!(["result 13", "result 14"]));
        assert_eq!(page["nextOffset"], 15);
        ui.reload(&program(&UI.replace("go :=", "title: \"updated\"; go :=")))
            .unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(snapshot(&ui, BTreeMap::new())["trace"]["generation"], 1);
        assert!(model_page(&ui, &query, BTreeMap::new())["error"].is_string());
        let next = ModelQuery {
            generation: Some(1),
            ..query
        };
        assert_eq!(
            model_page(&ui, &next, BTreeMap::new())["items"],
            page["items"]
        );
    }

    #[test]
    fn hit_lists_can_be_inspected_as_a_pageable_model() {
        let ui = ReloadableInstance::new(
            program(
                r##"
                struct Actor {
                    id: string, mesh: string, x: float, y: float, z: float,
                    scale-x: float, scale-y: float, scale-z: float, yaw: float,
                    pitch: float, roll: float, color: color,
                }
                export component PickPanel inherits Window {
                    property <Actor> near: Actor {
                        id: "near", mesh: "primitive:box", x: 0, y: 0, z: 0,
                        scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0,
                        roll: 0, color: #ffffff,
                    };
                    property <[Actor]> actors <- [
                        root.near, Actor { id: "far", z: -2, ..root.near }
                    ];
                    out property <[hit3d]> hits <- Scene3D.ray-hit-all(
                        root.actors, Point3D.new(0, 0, 8), Vector3D.new(0, 0, -1), 20);
                }
                "##,
            )
            .create("PickPanel")
            .unwrap(),
        );
        let page = model_page(
            &ui,
            &ModelQuery {
                node_key: "root".into(),
                property: "hits".into(),
                offset: 1,
                limit: 1,
                generation: None,
            },
            BTreeMap::new(),
        );
        assert_eq!(page["kind"], "Hit3DList");
        assert_eq!(page["count"], 2);
        assert_eq!(page["items"][0]["object-id"], "far");
        assert_eq!(page["items"][0]["row-index"], 1);
        assert_eq!(page["items"][0]["position"]["z"], -1.5);
        assert!(page["nextOffset"].is_null());
    }

    #[test]
    fn signal_frames_count_live_host_connections_and_keep_slot_parentage() {
        let source = r#"export component App inherits Window {
            signal score(amount: int);
            on root.score(value) => { return; }
            public function hit() { root.score.emit(7); }
        }"#;
        let ui = ReloadableInstance::new(program(source).create("App").unwrap());
        ui.current().attach_trace(Rc::new(Trace::new(false)));
        let guard = ui.connect("score", |_| {}).unwrap();
        ui.current().invoke("hit", &[]).unwrap();
        guard.disconnect();
        ui.current().invoke("hit", &[]).unwrap();
        let state = snapshot(&ui, BTreeMap::new());
        let frames = state["trace"]["frames"].as_array().unwrap();
        let events: Vec<_> = frames.iter().filter(|f| f["kind"] == "signal").collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["hostListeners"], 1);
        assert_eq!(events[1]["hostListeners"], 0);
        assert!(events[0]["parameters"][0].get("value").is_none());
        assert!(
            frames
                .iter()
                .any(|f| f["kind"] == "slot" && f["parentId"] == events[0]["id"])
        );
    }

    #[test]
    fn call_values_are_opt_in_and_record_fields_keep_types() {
        let ui = ReloadableInstance::new(program(UI).create("Search").unwrap());
        ui.current().attach_trace(Rc::new(Trace::new(false)));
        ui.current()
            .invoke("search", &[Value::String("private query".into())])
            .unwrap();
        let state = snapshot(&ui, BTreeMap::new());
        assert!(!state.to_string().contains("private query"));
        assert_eq!(
            state["trace"]["frames"][0]["parameters"][0]["kind"],
            "String"
        );

        let record = xrack_runtime::RecordValue::new(
            "Result",
            BTreeMap::from([
                ("exact".into(), Value::Int(i64::MAX)),
                ("ready".into(), Value::Bool(true)),
            ]),
        );
        let mut value = json!({});
        describe_value(&mut value, &Value::Record(record), 2);
        assert_eq!(
            value["fields"][0],
            json!({"name":"exact","kind":"Int","value":"9223372036854775807"})
        );
        assert_eq!(value["fields"][1]["value"], true);
    }
}

fn viewport_statistics_json(report: &xrack_runtime::ViewportStatistics) -> serde_json::Value {
    use serde_json::json;
    let views = report
        .views
        .iter()
        .map(|view| {
            let mut result = json!({
                "path": view.path, "id": view.id, "work": view.work.name(),
                "outputSize": view.output_size, "rasterSize": view.raster_size,
                "samples": view.samples, "cpuRecordMicros": view.cpu_record_micros,
                "commandsComplete": view.commands.complete,
                "commandPassesTruncated": view.command_passes_truncated,
                "commandPasses": view.command_passes.iter().map(|pass| json!({
                    "name": pass.name, "kind": pass.kind.name(), "count": pass.count(),
                    "complete": pass.commands.complete,
                    "drawCalls": pass.commands.draw_calls,
                    "drawVertexReferences": pass.commands.draw_vertex_references,
                    "computeDispatches": pass.commands.compute_dispatches,
                })).collect::<Vec<_>>(),
                "assets": {
                    "truncated": view.assets.truncated,
                    "meshes": view.assets.meshes.iter().map(|mesh| json!({
                        "label": mesh.label, "vertexBytes": mesh.vertex_bytes,
                        "indexBytes": mesh.index_bytes, "draws": mesh.draws,
                    })).collect::<Vec<_>>(),
                    "textures": view.assets.textures.iter().map(|texture| json!({
                        "format": texture.format, "extent": texture.extent, "mipLevels": texture.mip_levels,
                        "bytes": texture.bytes, "bindings": texture.bindings,
                    })).collect::<Vec<_>>(),
                },
                "linkedWorkingBytes": view.linked_working_bytes,
                "particles": view.particles.as_ref().map(|work| json!({
                    "budget": work.budget, "candidates": work.candidates, "submitted": work.submitted,
                    "cpuPrepareMicros": work.cpu_prepare_micros,
                    "emitters": work.emitters.iter().map(|emitter| json!({
                        "id": emitter.id.as_ref(), "limit": emitter.limit, "candidates": emitter.candidates,
                    })).collect::<Vec<_>>(),
                })),
            });
            for (key, value) in view.counts() {
                result[key] = value.into();
            }
            result
        })
        .collect::<Vec<_>>();
    let gpu = report.gpu.as_ref().map(|frame| {
        json!({
            "frame": frame.frame,
            "truncated": frame.truncated,
            "views": frame.views.iter().map(|view| json!({
                "path": view.path, "id": view.id, "gpuNanos": view.gpu_nanos,
                "passes": view.passes.iter().map(|pass| json!({
                    "name": pass.name, "count": pass.count, "gpuNanos": pass.gpu_nanos,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    });
    let resources = report.resources.map(|stats| {
        let mut result = json!({
            "frame": stats.frame,
            "graphicsBackend": stats.graphics_backend,
            "deviceAllocator": stats.allocator.map(|memory| json!({
                "allocations": memory.allocations,
                "allocatedBytes": memory.allocated_bytes,
                "reservedBytes": memory.reserved_bytes,
            })),
        });
        for (key, value) in stats.counts() {
            result[key] = value.into();
        }
        result
    });
    let frame_timing = report.frame_timing.map(|timing| {
        let cadence = |sample: xrack_runtime::FrameCadenceSample| {
            json!({
                "frame": sample.frame,
                "framesPerSecond": sample.frames_per_second,
                "intervalMicros": sample.interval_micros,
                "maxIntervalMicros": sample.max_interval_micros,
                "truncated": sample.truncated,
            })
        };
        json!({
            "submitted": cadence(timing.submitted),
            "presented": timing.presented.map(cadence),
        })
    });
    json!({
        "frame": report.frame,
        "views": views,
        "truncated": report.truncated,
        "gpuTimingSupported": report.gpu_timing_supported,
        "gpu": gpu,
        "resources": resources,
        "frameTiming": frame_timing,
    })
}
