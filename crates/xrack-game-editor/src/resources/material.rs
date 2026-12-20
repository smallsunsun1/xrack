//! Authoring operations for the native material DAG. A wire runs from a
//! consumer to its argument in the stored graph, opposite the visual flow.
use super::{AssetDocument, Kind, invalid};
use std::io;
use xrack_ecs::{Inspection, Reflect};
use xrack_game::graph::{Graph, MaterialGraph, NodeKind, Wire};

pub fn node_type(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Color(_) => "Color",
        NodeKind::Mix(_) => "Mix",
        NodeKind::Multiply => "Multiply",
        NodeKind::Add => "Add",
        NodeKind::Invert => "Invert",
        NodeKind::Fresnel => "Fresnel",
        NodeKind::Checker(_) => "Checker",
        NodeKind::Stripes(_) => "Stripes",
        NodeKind::Emission => "Emission",
        NodeKind::PackedOrm => "ORM",
        NodeKind::Finish { .. } => "Surface",
        NodeKind::Texture { .. } => "Texture",
        NodeKind::NormalMap { .. } => "Normal",
        _ => "Unknown",
    }
}
pub fn palette(kind: u32) -> io::Result<NodeKind> {
    Ok(match kind {
        0 => NodeKind::Color([226, 137, 83]),
        1 => NodeKind::Mix(128),
        2 => NodeKind::Multiply,
        3 => NodeKind::Add,
        4 => NodeKind::Invert,
        5 => NodeKind::Fresnel,
        6 => NodeKind::Checker(6),
        7 => NodeKind::Stripes(8),
        8 => NodeKind::Emission,
        9 => NodeKind::PackedOrm,
        10 => NodeKind::Finish {
            roughness: 112,
            metal: 35,
            glow: 0,
        },
        _ => return Err(invalid("Unknown material node")),
    })
}
fn channel(k: &NodeKind) -> usize {
    match k {
        NodeKind::NormalMap { .. } => 1,
        NodeKind::PackedOrm => 2,
        NodeKind::Emission => 3,
        _ => 0,
    }
}
pub fn input(graph: &Graph, id: u32, port: usize) -> Option<u32> {
    let wires = graph.wires.iter().filter(|w| w.from == id);
    if matches!(graph.node(id)?.kind, NodeKind::Finish { .. }) {
        wires
            .filter_map(|w| graph.node(w.to))
            .find(|n| channel(&n.kind) == port)
            .map(|n| n.id)
    } else {
        wires.map(|w| w.to).nth(port)
    }
}
pub fn pin_label(kind: &NodeKind, port: usize) -> &'static str {
    if matches!(kind, NodeKind::Finish { .. }) {
        ["Base", "Normal", "ORM", "Emission"]
            .get(port)
            .copied()
            .unwrap_or("Input")
    } else if port == 0 {
        "A"
    } else {
        "B"
    }
}
#[derive(Clone, Copy, Debug)]
pub enum GraphEdit {
    Add(u32),
    Move(u32, i32, i32),
    Duplicate(u32),
    Delete(u32),
    Output(u32),
    SetInput {
        target: u32,
        port: usize,
        source: Option<u32>,
    },
    Arrange,
}
fn add_node(graph: &mut Graph, kind: NodeKind) -> io::Result<u32> {
    for i in 0..64u32 {
        let (x, y) = (36 + (i % 3) * 194, 24 + (i / 3) * 170);
        if graph
            .nodes
            .iter()
            .all(|n| n.x.abs_diff(x) >= 170 || n.y.abs_diff(y) >= 164)
        {
            return graph.add(kind, x, y).map_err(invalid);
        }
    }
    Err(invalid("No free graph position"))
}

impl AssetDocument {
    /// Standalone files resolve the same image keys as the Studio importer.
    /// Restrict automatic reads to sibling PNGs, including after symlink resolution.
    pub fn sibling_image(&self, key: &str) -> io::Result<std::path::PathBuf> {
        let file = key
            .strip_suffix(".xrtex")
            .ok_or_else(|| invalid("Expected a Studio texture key"))?;
        if !file.to_ascii_lowercase().ends_with(".png") || file.contains(['/', '\\']) {
            return Err(invalid("Expected a sibling PNG texture"));
        }
        let folder = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."))
            .canonicalize()?;
        let path = folder.join(file).canonicalize()?;
        if path.parent() != Some(folder.as_path()) || !path.is_file() {
            return Err(invalid("Keep the texture beside the material"));
        }
        Ok(path)
    }
    pub fn add_image(&mut self, path: &std::path::Path, normal: bool) -> io::Result<u32> {
        let mut model = self.material()?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid texture name"))?;
        let key = format!("{name}.xrtex");
        if self.sibling_image(&key).ok() != Some(path.canonicalize()?) {
            return Err(invalid("Choose a PNG in the material folder"));
        }
        crate::assets::image(path)?;
        let image = xrack_ecs::AssetRef::new(&key).map_err(invalid)?;
        let kind = if normal {
            NodeKind::NormalMap {
                image,
                strength: 255,
            }
        } else {
            NodeKind::Texture {
                image,
                u: 1,
                v: 1,
                turn: 0,
            }
        };
        let id = add_node(&mut model.graph, kind)?;
        self.replace(Inspection::collect(&model).stored)?;
        Ok(id)
    }
    /// Export only the selected dependency cone, with the same on-disk
    /// format used by standalone material documents.
    pub fn export_function(&self, output: u32, path: &std::path::Path) -> io::Result<()> {
        if Kind::from_path(path)? != Kind::Material {
            return Err(invalid("Choose an .xrmaterial function file"));
        }
        let body = self.material()?.function(output).map_err(invalid)?;
        let fields = Inspection::collect(&body).stored;
        let mut doc = Self {
            kind: Kind::Material,
            path: path.into(),
            original: None,
            history: super::History::new(
                super::AssetState {
                    fields,
                    ..Default::default()
                },
                64,
            ),
        };
        doc.save()
    }
    /// Bind A and B to caller nodes, then insert the function as a single
    /// graph transaction. The imported graph never holds foreign IDs.
    pub fn insert_function(
        &mut self,
        path: &std::path::Path,
        inputs: [Option<u32>; 2],
        replace: Option<u32>,
    ) -> io::Result<u32> {
        let source = Self::open(path, false)?;
        let body = source.material()?;
        let mut current = self.material()?;
        let output = current
            .inline_function(&body, inputs, replace)
            .map_err(invalid)?;
        self.replace(Inspection::collect(&current).stored)?;
        Ok(output)
    }

    pub fn material(&self) -> io::Result<MaterialGraph> {
        if self.kind != Kind::Material {
            return Err(invalid("Expected a material resource"));
        }
        MaterialGraph::from_fields(self.fields()).map_err(invalid)
    }

    /// Validate the entire candidate with the runtime shader compiler
    /// before publishing a single reversible document revision.
    pub fn graph_edit(&mut self, edit: GraphEdit) -> io::Result<Option<u32>> {
        let mut model = self.material()?;
        let graph = &mut model.graph;
        let focus = match edit {
            GraphEdit::Add(kind) => Some(add_node(graph, palette(kind)?)?),
            GraphEdit::Move(id, dx, dy) => {
                let n = graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == id)
                    .ok_or_else(|| invalid("Missing node"))?;
                n.x = n.x.saturating_add_signed(dx).min(3970);
                n.y = n.y.saturating_add_signed(dy).min(3960);
                Some(id)
            }
            GraphEdit::Duplicate(id) => {
                let n = graph
                    .node(id)
                    .cloned()
                    .ok_or_else(|| invalid("Missing node"))?;
                let copy = graph
                    .add(n.kind, n.x.saturating_add(32), n.y.saturating_add(94))
                    .map_err(invalid)?;
                let inputs: Vec<_> = graph
                    .wires
                    .iter()
                    .filter(|w| w.from == id)
                    .map(|w| Wire {
                        from: copy,
                        ..w.clone()
                    })
                    .collect();
                graph.wires.extend(inputs);
                Some(copy)
            }
            GraphEdit::Delete(id) => {
                if id == graph.entry {
                    return Err(invalid("Choose another output before removing this node"));
                }
                graph.remove(id).map_err(invalid)?;
                Some(graph.entry)
            }
            GraphEdit::Output(id) => {
                graph.entry = id;
                Some(id)
            }
            GraphEdit::SetInput {
                target,
                port,
                source,
            } => {
                let kind = &graph
                    .node(target)
                    .ok_or_else(|| invalid("Missing input node"))?
                    .kind;
                if port >= kind.material_inputs().unwrap_or(0) {
                    return Err(invalid("Invalid input socket"));
                }
                if let Some(key) = source {
                    let src = &graph
                        .node(key)
                        .ok_or_else(|| invalid("Missing source node"))?
                        .kind;
                    if matches!(kind, NodeKind::Finish { .. }) {
                        if channel(src) != port {
                            return Err(invalid("Incompatible surface channel"));
                        }
                    } else if port > 0 && input(graph, target, port - 1).is_none() {
                        return Err(invalid("Connect the first input first"));
                    }
                }
                let current = input(graph, target, port);
                let index = graph
                    .wires
                    .iter()
                    .position(|w| w.from == target && Some(w.to) == current);
                if let Some(i) = index {
                    graph.wires.remove(i);
                }
                if let Some(from) = source {
                    let i = index.unwrap_or(graph.wires.len());
                    graph.wires.insert(
                        i,
                        Wire {
                            from: target,
                            to: from,
                            ..Default::default()
                        },
                    );
                }
                Some(target)
            }
            GraphEdit::Arrange => {
                graph.arrange();
                let width = graph.nodes.iter().map(|n| n.x).max().unwrap_or(0);
                for n in &mut graph.nodes {
                    n.x = (32 + (width - n.x) * 6 / 5).min(3960);
                    n.y = (n.y * 2).min(3950);
                }
                None
            }
        };
        self.replace(Inspection::collect(&model).stored)?;
        Ok(focus)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn function_rebinds_two_inputs_and_rejects_cycles_transactionally() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut doc = AssetDocument::open(&dir.path().join("Graph.xrmaterial"), true)?;
        let mix = doc.graph_edit(GraphEdit::Add(1))?.unwrap();
        let right = doc.graph_edit(GraphEdit::Add(0))?.unwrap();
        for (port, source) in [(0, 2), (1, right)] {
            doc.graph_edit(GraphEdit::SetInput {
                target: mix,
                port,
                source: Some(source),
            })?;
        }
        let file = dir.path().join("Blend.xrmaterial");
        doc.export_function(mix, &file)?;
        assert!(doc.export_function(mix, &file).is_err());
        let before = doc.fields().clone();
        assert!(doc.insert_function(&file, [Some(1), None], None).is_err());
        assert_eq!(doc.fields(), &before);
        let next = doc.insert_function(&file, [Some(right), Some(2)], None)?;
        let g = doc.material()?.graph;
        assert_eq!(input(&g, next, 0), Some(right));
        assert_eq!(input(&g, next, 1), Some(2));
        doc.command("undo")?;
        assert_eq!(doc.fields(), &before);
        Ok(())
    }
    #[test]
    fn rejected_wires_preserve_previous_links_and_history() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("graph.xrmaterial");
        let mut doc = AssetDocument::open(&path, true)?;
        let mix = doc.graph_edit(GraphEdit::Add(1))?.unwrap();
        let wire = |target, port, source| GraphEdit::SetInput {
            target,
            port,
            source,
        };
        doc.graph_edit(wire(mix, 0, Some(2)))?;
        doc.graph_edit(wire(1, 0, Some(mix)))?;
        let before = doc.fields().clone();
        assert!(doc.graph_edit(wire(mix, 0, Some(mix))).is_err());
        assert!(doc.graph_edit(wire(1, 2, Some(2))).is_err());
        assert_eq!(doc.fields(), &before);
        doc.command("undo")?;
        assert_eq!(input(&doc.material()?.graph, 1, 0), Some(2));
        doc.command("redo")?;
        doc.graph_edit(GraphEdit::Move(mix, -12, 28))?;
        doc.save()?;
        assert_eq!(AssetDocument::open(&path, false)?.fields(), doc.fields());
        Ok(())
    }
}
