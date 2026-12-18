//! Keep compiled GPU snapshots across ticks. Never read shader text from the
//! project. Only validated, reflected graph nodes are used to build hooks.
pub(crate) mod catalog;
use super::{Studio, WorldMap, play};
use std::collections::BTreeMap;
use std::io;
use xrack_game::graph::{MaterialGraph, MaterialInstance, SurfaceProgram};
pub(super) fn instance(map: &WorldMap, id: u32) -> Option<MaterialInstance> {
    play::read(map, id, "MaterialInstance")
}
pub(super) fn effective(map: &WorldMap, id: u32) -> io::Result<Option<MaterialGraph>> {
    let graph = play::read::<MaterialGraph>(map, id, "MaterialGraph");
    let Some(value) = instance(map, id) else {
        return Ok(graph);
    };
    if graph.is_some() {
        return Err(super::invalid(
            "An object cannot have both a material graph and a material instance",
        ));
    }
    let source = value
        .source
        .id()
        .filter(|&k| k != id)
        .ok_or_else(|| super::invalid("Select an independent parent material"))?;
    let parent = play::read(map, source, "MaterialGraph")
        .ok_or_else(|| super::invalid("Parent has no material graph"))?;
    Ok(Some(value.resolve(parent).map_err(super::invalid)?))
}
pub(super) fn validate(map: &WorldMap) -> io::Result<()> {
    let mut checked = std::collections::BTreeSet::new();
    for p in &map.objects {
        if !map
            .scene
            .components(p.id)
            .is_some_and(|c| c.contains_key("MaterialInstance") || c.contains_key("MaterialGraph"))
        {
            continue;
        }
        let Some(graph) = effective(map, p.id)? else {
            continue;
        };
        let program = graph.surface_program().map_err(super::invalid)?;
        if checked.insert(program.source.clone()) {
            xrack_resources::prepare_material_shader(&program.source).map_err(|e| {
                let node = e
                    .lines()
                    .find_map(|line| {
                        let number = line
                            .split("wgsl:")
                            .nth(1)?
                            .split(':')
                            .next()?
                            .parse::<usize>()
                            .ok()?;
                        program
                            .node_lines
                            .iter()
                            .find_map(|(id, &at)| (at == number).then_some(*id))
                    })
                    .unwrap_or(graph.graph.entry);
                io::Error::other(format!("Object #{} · Material node #{node} · {e}", p.id))
            })?;
        }
    }
    Ok(())
}
use xrack_runtime::MeshMaterial3D;

pub(super) struct Surface {
    fields: xrack_ecs::Fields,
    instance: Option<MaterialInstance>,
    tint: [u8; 3],
    pub swatch: [u8; 3],
    pub material: MeshMaterial3D,
    program: SurfaceProgram,
    packed: bool,
    emissive: bool,
}

#[derive(Default)]
pub(super) struct Surfaces(BTreeMap<u32, Surface>);
impl Surfaces {
    pub fn get(&self, id: u32) -> Option<&Surface> {
        self.0.get(&id)
    }
    pub fn refresh(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        images: &super::project::Images,
    ) {
        self.0.retain(|id, _| {
            map.scene.components(*id).is_some_and(|c| {
                c.contains_key("MaterialGraph") || c.contains_key("MaterialInstance")
            })
        });
        for p in &map.objects {
            let linked = instance(map, p.id);
            let parent = linked.as_ref().and_then(|v| v.source.id()).unwrap_or(p.id);
            let Some(fields) = map
                .scene
                .components(parent)
                .and_then(|c| c.get("MaterialGraph"))
            else {
                if linked.is_some() {
                    self.0.remove(&p.id);
                }
                continue;
            };
            let tint = play::visual(map, p.id).unwrap_or_default().tint;
            if self
                .get(p.id)
                .is_some_and(|s| s.fields == *fields && s.tint == tint && s.instance == linked)
            {
                continue;
            }
            self.0.remove(&p.id);
            let Ok(Some(graph)) = effective(map, p.id) else {
                continue;
            };
            let Ok(program) = graph.surface_program() else {
                continue;
            };
            let swatch = graph.tint(tint).unwrap_or(tint);
            self.0.insert(
                p.id,
                Surface {
                    packed: graph.graph.nodes.iter().any(|n| {
                        program.node_lines.contains_key(&n.id)
                            && matches!(n.kind, xrack_game::graph::NodeKind::PackedOrm)
                    }),
                    emissive: graph.graph.nodes.iter().any(|n| {
                        program.node_lines.contains_key(&n.id)
                            && matches!(n.kind, xrack_game::graph::NodeKind::Emission)
                    }),
                    fields: fields.clone(),
                    instance: linked,
                    tint,
                    swatch,
                    material: program.bind(tint, |name| images.get(name).cloned()),
                    program,
                },
            );
        }
        if ui.get_show_program()
            && ui.get_panel() == 9
            && let Some(id) = selected
            && let Some(surface) = self.get(id)
            && let Ok(Some(material)) = effective(map, id)
        {
            let g = &material.graph;
            let active = g.dependencies(g.entry);
            let diagnostics=g.nodes.iter().enumerate().map(|(i,node)|{
                use xrack_game::graph::NodeKind;
                let count=g.wires.iter().filter(|w|w.from==node.id).count();
                let issue=if !active.contains(&node.id){"Unused by output"}
                else if matches!(&node.kind,NodeKind::Texture{image,..}|NodeKind::NormalMap{image,..} if image.key().is_none_or(|k|!images.contains_key(k))){"Image missing"}
                else if !matches!(node.kind,NodeKind::Finish{..}) && count<node.kind.material_inputs().unwrap_or_default(){"Use default input"}
                else if matches!(node.kind,NodeKind::NormalMap{..}){"Normal binding"}
                else {"Generated"};
                let line=surface.program.node_lines.get(&node.id).map_or(String::new(),|n|format!("L{n}"));
                studio_ui::Entry{slot:i as i64,key:node.id.into(),label:format!("#{}  {line}  {issue}",node.id),chosen:node.id as i64==ui.get_material_node()}
            }).collect();
            ui.set_material_diagnostics(diagnostics);
        }
        if let Some(surface) = selected.and_then(|id| self.get(id)) {
            let program = &surface.program;
            ui.set_finish(surface.material.clone());
            if ui.get_program_text() != program.source.as_ref() {
                ui.set_program_text(program.source.to_string());
            }
            let channel = |value: u8| format!("{:.2}", f32::from(value) / 255.);
            let base = if surface.packed {
                "Roughness / Metallic    ORM".into()
            } else {
                format!(
                    "Roughness  {}     Metallic  {}",
                    channel(program.roughness),
                    channel(program.metal)
                )
            };
            let glow = if surface.emissive {
                "Node driven".into()
            } else {
                channel(program.glow)
            };
            ui.set_finish_info(format!(
                "{base}\nEmission  {glow}     Node  {}",
                program.active_nodes
            ));
        } else {
            ui.set_finish(Default::default());
            ui.set_program_text(String::new());
            ui.set_finish_info("Select an object with a material graph".to_owned());
        }
    }
}

// Compile a separate surface hook for the graph panel only. The level,
// detached preview and exported graph always retain the authored root.
pub(super) fn preview(
    ui: &mut Studio,
    map: &WorldMap,
    id: u32,
    images: &super::project::Images,
) -> io::Result<()> {
    use xrack_game::graph::{NodeKind, Wire};
    let mut material = effective(map, id)?.ok_or_else(|| super::invalid("No material bound"))?;
    let key = ui.get_material_node() as u32;
    let g = &mut material.graph;
    if matches!(
        g.node(key).map(|n| &n.kind),
        Some(NodeKind::NormalMap { .. } | NodeKind::Emission | NodeKind::PackedOrm)
    ) {
        // Evaluate the normal on an otherwise neutral surface.
        let used = g.dependencies(key);
        g.nodes.retain(|n| used.contains(&n.id));
        g.wires.retain(|w| used.contains(&w.from));
        let finish = g
            .add(
                NodeKind::Finish {
                    roughness: 110,
                    metal: 0,
                    glow: 0,
                },
                40,
                40,
            )
            .map_err(super::invalid)?;
        g.entry = finish;
        g.wires.push(Wire {
            from: finish,
            to: key,
            ..Default::default()
        });
    } else {
        g.entry = key;
    }
    let program = material.surface_program().map_err(super::invalid)?;
    xrack_resources::prepare_material_shader(&program.source)
        .map_err(|e| io::Error::other(e.to_string()))?;
    let tint = play::visual(map, id).unwrap_or_default().tint;
    ui.set_node_finish(program.bind(tint, |key| images.get(key).cloned()));
    ui.set_node_code(program.source.to_string());
    ui.set_node_stats(format!(
        "Node #{key}    ·    {} dependencies\n{} texture inputs   /   {} rows",
        program.active_nodes.saturating_sub(1),
        program.textures.len() + usize::from(program.normal.is_some()),
        program.source.lines().count()
    ));
    Ok(())
}

// The library is editor metadata. Every use expands to ordinary typed graph
// nodes, so a saved level is portable without the originating workspace.
impl super::Editor {
    pub(super) fn show_functions(&self, ui: &mut Studio) {
        if self.panels.mode != 9 || !ui.get_function_open() {
            return;
        }
        let name = ui.get_function_name();
        ui.set_function_list(
            self.levels
                .materials
                .material_functions
                .keys()
                .enumerate()
                .map(|(i, k)| studio_ui::Entry {
                    slot: i as i64,
                    key: i as i64,
                    chosen: *k == name,
                    label: k.clone(),
                })
                .collect(),
        );
        use xrack_ecs::Reflect;
        let info = self
            .levels
            .materials
            .material_functions
            .get(&name)
            .and_then(|f| MaterialGraph::from_fields(f).ok())
            .map_or_else(
                || "Select color output and name it. Save to use across scenes".to_owned(),
                |g| {
                    format!(
                        "{} nodes    ·    {} color parameters    ·    Output #{}",
                        g.graph.nodes.len(),
                        g.parameters().len(),
                        g.graph.entry
                    )
                },
            );
        ui.set_function_info(info);
        let version = self.function_version(&name);
        let history = self
            .levels
            .materials
            .function_versions
            .get(&name)
            .map_or(&[][..], Vec::as_slice);
        let revision = ui.get_function_revision();
        let target = if (1..=history.len() as i64).contains(&revision) {
            revision
        } else {
            history.len() as i64
        };
        ui.set_function_revision(target);
        ui.set_function_comparison(if target > 0 {
            let past = &history[target as usize - 1];
            let different =
                self.levels
                    .materials
                    .material_functions
                    .get(&name)
                    .map_or(0, |latest| {
                        past.iter()
                            .filter(|(k, v)| latest.get(*k) != Some(*v))
                            .count()
                            + latest.keys().filter(|k| !past.contains_key(*k)).count()
                    });
            format!("v{target}    ·    {different} changes")
        } else {
            "No earlier versions".into()
        });
        let mut uses = 0;
        let mut old = 0;
        for (_, map) in self.documents() {
            for link in map
                .scene
                .material_calls
                .values()
                .flatten()
                .filter(|l| l.name == name)
            {
                uses += 1;
                old += usize::from(link.version != version);
            }
        }
        ui.set_function_version(
            if self.levels.materials.material_functions.contains_key(&name) {
                format!("v{version}   ·   {uses} references   ·   {old} pending")
            } else {
                "New function".into()
            },
        );
    }
    pub(super) fn function_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        use super::invalid;
        use xrack_ecs::{Inspection, Reflect};
        if self.panels.mode != 9 || self.session.is_some() || self.peer.is_some() {
            return Err(invalid("Open a local material graph"));
        }
        let id = self.selected.ok_or_else(|| invalid("Select an object"))?;
        let mut g = play::read::<MaterialGraph>(self.doc.current(), id, "MaterialGraph")
            .ok_or_else(|| invalid("Create an independent material graph"))?;
        let key = self.panels.graph.node;
        let name = ui.get_function_name().trim().to_owned();
        if matches!(action, "mf-export" | "mf-import") {
            return self.exchange_function(ui, action == "mf-export");
        }
        if action == "mf-select" {
            let key = self
                .levels
                .materials
                .material_functions
                .keys()
                .nth(index as usize)
                .ok_or_else(|| invalid("Function removed"))?;
            ui.set_function_name(key.clone());
            ui.set_function_revision(0);
            ui.set_function_a(0);
            ui.set_function_b(0);
            return Ok("Function selected. Use defaults or select a color node");
        }
        if matches!(action, "mf-a" | "mf-b") {
            let slot = if action == "mf-a" {
                ui.get_function_a()
            } else {
                ui.get_function_b()
            };
            let mut ids = vec![0];
            ids.extend(
                g.graph
                    .nodes
                    .iter()
                    .filter(|n| {
                        !matches!(
                            n.kind,
                            xrack_game::graph::NodeKind::Finish { .. }
                                | xrack_game::graph::NodeKind::NormalMap { .. }
                        )
                    })
                    .map(|n| i64::from(n.id)),
            );
            let next = ids[ids
                .iter()
                .position(|&n| n == slot)
                .map_or(0, |p| (p + 1) % ids.len())];
            if action == "mf-a" {
                ui.set_function_a(next);
            } else {
                ui.set_function_b(next);
            }
            return Ok("Parameter binding adjusted");
        }
        if action == "mf-open" {
            return Ok(
                "Linked references track published versions. Insert a copy to keep the current node.",
            );
        }
        if name.is_empty() || name.chars().count() > 36 || name.chars().any(char::is_control) {
            return Err(invalid("Enter 1 to 36 characters in function name"));
        }
        match action {
            "mf-previous" | "mf-next" => {
                let count = self.function_version(&name) as i64 - 1;
                if count < 1 {
                    return Err(invalid("No earlier versions"));
                }
                ui.set_function_revision(
                    (ui.get_function_revision() + if action == "mf-next" { 1 } else { -1 })
                        .clamp(1, count),
                );
                Ok("Rollback publishes a new version based on the selected revision")
            }
            "mf-publish" | "mf-revert" | "mf-sync" => {
                let new = match action {
                    "mf-publish" => {
                        Some(Inspection::collect(&g.function(key).map_err(invalid)?).stored)
                    }
                    "mf-revert" => Some(
                        self.levels
                            .materials
                            .function_versions
                            .get(&name)
                            .and_then(|v| {
                                v.get(ui.get_function_revision().saturating_sub(1) as usize)
                                    .or_else(|| v.last())
                            })
                            .cloned()
                            .ok_or_else(|| invalid("No earlier versions"))?,
                    ),
                    _ => None,
                };
                self.update_calls(&name, new)?;
                ui.set_function_revision(0);
                Ok("All scene references checked and synced. Save all scenes")
            }
            "mf-detach" => {
                self.doc.transaction("Detach material function", |m| {
                    let links = m
                        .scene
                        .material_calls
                        .get_mut(&id)
                        .ok_or_else(|| invalid("No function reference"))?;
                    let n = links
                        .iter()
                        .position(|c| {
                            c.name == name
                                && c.nodes.values().any(|&v| v == key)
                                && !c.arguments.contains(&Some(key))
                        })
                        .ok_or_else(|| invalid("Select a reference to this function"))?;
                    links.remove(n);
                    if links.is_empty() {
                        m.scene.material_calls.remove(&id);
                    }
                    Ok::<_, io::Error>(())
                })?;
                Ok("Nodes retained and version link removed")
            }
            "mf-store" | "mf-remove" => {
                let mut prefs = self.levels.materials.clone();
                let msg = if action == "mf-store" {
                    if prefs.material_functions.contains_key(&name) {
                        return Err(invalid("Function name taken. Choose another name"));
                    }
                    let body = g.function(key).map_err(invalid)?;
                    prefs
                        .material_functions
                        .insert(name.clone(), Inspection::collect(&body).stored);
                    "Function saved, Insert into other materials"
                } else {
                    if self.documents().any(|(_, map)| {
                        map.scene
                            .material_calls
                            .values()
                            .flatten()
                            .any(|c| c.name == name)
                    }) {
                        return Err(invalid(
                            "Scenes still reference this function, Detach first",
                        ));
                    }
                    prefs.function_versions.remove(&name);
                    prefs
                        .material_functions
                        .remove(&name)
                        .ok_or_else(|| invalid("Function not found"))?;
                    "Function removed, Existing nodes unchanged"
                };
                self.store_library(prefs)?;
                ui.set_function_name(if action == "mf-store" {
                    name
                } else {
                    String::new()
                });
                ui.set_function_a(0);
                ui.set_function_b(0);
                Ok(msg)
            }
            "mf-link" | "mf-link-wrap" | "mf-insert" | "mf-wrap" => {
                let fields = self
                    .levels
                    .materials
                    .material_functions
                    .get(&name)
                    .ok_or_else(|| invalid("Select a material function"))?;
                let f = MaterialGraph::from_fields(fields).map_err(io::Error::other)?;
                let mut args = [ui.get_function_a(), ui.get_function_b()]
                    .map(|v| u32::try_from(v).ok().filter(|&id| id != 0));
                let linked = action.starts_with("mf-link");
                let wrap = action.ends_with("wrap");
                if wrap {
                    args[0] = Some(key);
                }
                let (output, ids) = g
                    .specialize(&f, args, wrap.then_some(key))
                    .map_err(invalid)?;
                let version = self.function_version(&name);
                if linked && args.contains(&Some(output)) {
                    return Err(invalid("References need a separate output node"));
                }
                let program = g.surface_program().map_err(invalid)?;
                xrack_resources::prepare_material_shader(&program.source)
                    .map_err(|e| io::Error::other(e.to_string()))?;
                self.doc
                    .transaction(format!("Apply material function · {name}"), |map| {
                        let mut components = map.scene.components(id).cloned().unwrap_or_default();
                        components.insert("MaterialGraph".into(), Inspection::collect(&g).stored);
                        map.set_components(id, components)?;
                        if linked {
                            map.scene.material_calls.entry(id).or_default().push(
                                xrack_game::graph::MaterialCall {
                                    name: name.clone(),
                                    version,
                                    arguments: args,
                                    nodes: ids,
                                },
                            );
                        }
                        map.to_tiled()?;
                        self.inspector.validate(map)
                    })?;
                self.panels.graph = super::nodes::Selection {
                    object: Some(id),
                    node: output,
                    ..Default::default()
                };
                ui.set_function_open(false);
                Ok(if linked {
                    "Version reference created, Sync after publishing"
                } else {
                    "Function result expanded and selected. Undo in one step"
                })
            }
            _ => Err(invalid("Unknown material function action")),
        }
    }
}

impl super::Editor {
    fn function_version(&self, name: &str) -> u32 {
        self.levels
            .materials
            .function_versions
            .get(name)
            .map_or(1, |v| v.len() as u32 + 1)
    }
    fn update_calls(
        &mut self,
        name: &str,
        replacement: Option<xrack_ecs::Fields>,
    ) -> io::Result<()> {
        use super::invalid;
        use xrack_ecs::{Inspection, Reflect};
        let mut prefs = self.levels.materials.clone();
        let body = prefs
            .material_functions
            .get_mut(name)
            .ok_or_else(|| invalid("Function unavailable"))?;
        let log = prefs.function_versions.entry(name.to_owned()).or_default();
        if let Some(new) = replacement {
            if *body == new {
                return Err(invalid("Function unchanged"));
            }
            log.push(std::mem::replace(body, new));
        }
        let version = log.len() as u32 + 1;
        let new = MaterialGraph::from_fields(body).map_err(io::Error::other)?;
        let mut candidates = Vec::new();
        for (level, (_, map)) in self.documents().enumerate() {
            if !map
                .scene
                .material_calls
                .values()
                .flatten()
                .any(|l| l.name == name && l.version != version)
            {
                continue;
            }
            let mut draft = map.clone();
            for (&id, links) in &map.scene.material_calls {
                let mut changed = false;
                let mut graph = play::read::<MaterialGraph>(map, id, "MaterialGraph")
                    .ok_or_else(|| invalid("Referenced material removed"))?;
                for (index, link) in links
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.name == name && l.version != version)
                {
                    let fields = log
                        .get(link.version.saturating_sub(1) as usize)
                        .ok_or_else(|| invalid("Missing function version"))?;
                    let previous = MaterialGraph::from_fields(fields).map_err(io::Error::other)?;
                    link.update(&mut graph, &previous, &new).map_err(|why| {
                        invalid(&format!(
                            "{} #{} · {why}",
                            self.levels.catalog.names()[level],
                            id
                        ))
                    })?;
                    if let Some(updated) = draft.scene.material_calls.get_mut(&id) {
                        updated[index].version = version;
                    }
                    changed = true;
                }
                if changed {
                    let program = graph.surface_program().map_err(invalid)?;
                    xrack_resources::prepare_material_shader(&program.source)
                        .map_err(|e| io::Error::other(e.to_string()))?;
                    let mut fields = map.scene.components(id).cloned().unwrap_or_default();
                    fields.insert("MaterialGraph".into(), Inspection::collect(&graph).stored);
                    draft.set_components(id, fields)?;
                }
            }
            draft.to_tiled()?;
            self.inspector.validate(&draft)?;
            self.validate_plugins(&draft)?;
            candidates.push((level, draft));
        }
        // No disk writes or validation after the first scene is changed.
        self.store_library(prefs)?;
        for (level, draft) in candidates {
            let doc = if level == self.levels.index {
                &mut self.doc
            } else {
                &mut self
                    .levels
                    .parked
                    .get_mut(&level)
                    .ok_or_else(|| invalid("Scene closed"))?
                    .doc
            };
            doc.transaction(format!("Material function {name} · v{version}"), |map| {
                *map = draft;
                Ok::<_, io::Error>(())
            })?;
        }
        Ok(())
    }
}
