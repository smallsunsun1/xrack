//! A domain-specific effect editor. Invalid wires fail as one transaction,
//! keeping the last valid graph, selection layout and preview intact.
use super::{Result, folder, history::History, publish, read};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use xrack_game::vfx::*;

pub type Point = [f32; 2];
type Layout = BTreeMap<String, BTreeMap<u32, Point>>;

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Layer(String, Stage),
    Group(String),
}
impl Page {
    pub fn label(&self) -> String {
        match self {
            Self::Layer(name, stage) => format!("{name} / {stage:?}"),
            Self::Group(name) => format!("Group / {name}"),
        }
    }
    pub fn get<'a>(&self, asset: &'a EffectGraph) -> Result<&'a Graph> {
        match self {
            Self::Layer(name, s) => asset
                .emitters
                .iter()
                .find(|e| e.name == *name)
                .map(|e| e.stage(*s)),
            Self::Group(name) => asset.subgraphs.get(name),
        }
        .ok_or_else(|| format!("Unknown effect page '{}'", self.label()))
    }
    fn get_mut<'a>(&self, asset: &'a mut EffectGraph) -> Result<&'a mut Graph> {
        match self {
            Self::Layer(name, s) => asset
                .emitters
                .iter_mut()
                .find(|e| e.name == *name)
                .map(|e| e.stage_mut(*s)),
            Self::Group(name) => asset.subgraphs.get_mut(name),
        }
        .ok_or_else(|| format!("Unknown effect page '{}'", self.label()))
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Annotation {
    pub group: String,
    pub note: String,
}
#[derive(Default, Serialize, Deserialize)]
struct Arrangement {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    labels: BTreeMap<String, BTreeMap<u32, Annotation>>,
    layout: Layout,
}
fn load(file: &Path, name: &str) -> Result<Vec<u8>> {
    let root = folder(file).canonicalize().map_err(|e| e.to_string())?;
    let path = root.join(name).canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err("Module outside effect library".into());
    }
    read(&path, 32 << 20)
}
#[derive(Clone, Serialize, Deserialize)]
struct Document {
    lib: Library,
    labels: BTreeMap<String, BTreeMap<u32, Annotation>>,
    graph: EffectGraph,
    layout: Layout,
}
impl Document {
    fn validate(&mut self) -> Result<()> {
        self.graph.validate()?;
        self.lib.document(&self.graph)?;
        let mut labels = BTreeMap::new();
        for page in pages(&self.graph) {
            if let Some(mut notes) = self.labels.remove(&page.label()) {
                let nodes = page.get(&self.graph)?;
                notes.retain(|id, v| {
                    nodes.nodes.iter().any(|n| n.id == *id)
                        && (!v.group.is_empty() || !v.note.is_empty())
                });
                if notes
                    .values()
                    .any(|v| v.group.len() > 128 || v.note.len() > 1024)
                {
                    return Err("Annotation exceeds its character budget".into());
                }
                if !notes.is_empty() {
                    labels.insert(page.label(), notes);
                }
            }
        }
        self.labels = labels;

        let mut valid = BTreeMap::new();
        for page in pages(&self.graph) {
            if let Some(mut positions) = self.layout.remove(&page.label()) {
                let graph = page.get(&self.graph)?;
                positions.retain(|id, _| graph.nodes.iter().any(|n| n.id == *id));
                if !positions.values().flatten().all(|x| x.abs() <= 1e6) {
                    return Err("Invalid node position".into());
                }
                if !positions.is_empty() {
                    valid.insert(page.label(), positions);
                }
            }
        }
        self.layout = valid;
        Ok(())
    }
}
pub struct GraphEditor {
    doc: History<Document>,
}
pub fn pages(asset: &EffectGraph) -> Vec<Page> {
    let mut pages = vec![];
    for emitter in &asset.emitters {
        for stage in [Stage::Spawn, Stage::Update, Stage::Impact, Stage::Death] {
            pages.push(Page::Layer(emitter.name.clone(), stage));
        }
    }
    pages.extend(asset.subgraphs.keys().cloned().map(Page::Group));
    pages
}
fn layout(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".layout");
    folder(path).join(name)
}
fn node(g: &mut Graph, id: u32) -> Result<&mut Node> {
    g.nodes
        .iter_mut()
        .find(|v| v.id == id)
        .ok_or_else(|| format!("Node {id} does not exist"))
}
impl GraphEditor {
    pub fn new(graph: EffectGraph) -> Result<Self> {
        graph.validate()?;
        Ok(Self {
            doc: History::new(Document {
                lib: Default::default(),
                labels: Default::default(),
                graph,
                layout: BTreeMap::new(),
            })?,
        })
    }
    pub fn open(file: &Path) -> Result<Self> {
        let (graph, lib) = EffectGraph::link(&read(file, 32 << 20)?, |name| load(file, name))?;
        let meta = layout(file);
        let Arrangement { layout, labels } = if meta.exists() {
            serde_json::from_slice(&read(&meta, 4 << 20)?).map_err(|e| e.to_string())?
        } else {
            Arrangement::default()
        };
        let mut doc = Document {
            lib,
            graph,
            layout,
            labels,
        };
        doc.validate()?;
        Ok(Self {
            doc: History::new(doc)?,
        })
    }
    pub fn save(&mut self, file: &Path) -> Result<()> {
        let doc = self.doc.get();
        let data = doc.lib.encode(self.asset())?;
        let (linked, _) = EffectGraph::link(&data, |name| load(file, name))?;
        if linked != doc.graph {
            return Err("Shared effects changed. Reload before saving".into());
        }
        let positions = serde_json::to_vec(&Arrangement {
            layout: doc.layout.clone(),
            labels: doc.labels.clone(),
        })
        .map_err(|e| e.to_string())?;
        if positions.len() > 4 << 20 {
            return Err("Layout exceeds 4 MiB".into());
        }
        publish(&layout(file), &positions)?;
        publish(file, &data)?;
        self.doc.mark_saved()
    }

    pub fn library(&self) -> &Library {
        &self.doc.get().lib
    }
    pub fn relink(&mut self, path: &Path, imports: BTreeMap<String, String>) -> Result<()> {
        let loaded = Library::fetch(imports, |name| load(path, name))?;
        self.doc.edit(|d| {
            let mut root = d.lib.document(&d.graph)?;
            loaded.apply(&mut root)?;
            d.lib = loaded;
            d.graph = root;
            d.validate()
        })
    }
    pub fn instantiate(&mut self, template: &str, name: &str) -> Result<()> {
        let mut part = self
            .library()
            .templates
            .get(template)
            .cloned()
            .ok_or("Unknown emitter preset")?;
        part.name = name.to_owned();
        self.edit(|d| {
            d.emitters.push(part);
            Ok(())
        })
    }
    pub fn preset(&mut self, name: &str) -> Result<()> {
        let values = self
            .library()
            .presets
            .get(name)
            .cloned()
            .ok_or("Unknown parameter preset")?;
        self.edit(|g| g.set_preset(&values))
    }
    /// One undo item, including every replaced layout and annotation.
    pub fn compose(
        &mut self,
        recipe: &xrack_game::vfx::EffectRecipe,
        append: Option<&str>,
    ) -> Result<()> {
        self.doc.edit(|d| {
            if let Some(prefix) = append {
                recipe.append_to(&mut d.graph, prefix)?;
            } else {
                let mut graph = recipe.build()?;
                d.lib.apply(&mut graph)?;
                d.graph = graph;
                d.layout.clear();
                d.labels.clear();
            }
            d.validate()
        })
    }
    pub fn export_module(&self, page: &Page, out: &Path) -> Result<()> {
        if out.extension().is_none_or(|v| v != "xrvfxlib") {
            return Err("Choose a .xrvfxlib filename".into());
        }
        let mut module = Module {
            interface: Interface::of(self.asset()),
            ..Default::default()
        };
        let local = self.library().document(self.asset())?;
        module.imports = local.imports;
        module.groups = local.subgraphs;
        module.tables = local.tables;
        module.kernels = local.kernels;
        match page {
            Page::Group(group) => {
                let root = module
                    .groups
                    .remove(group)
                    .ok_or("Select a local subgraph")?;
                let mut names = std::collections::BTreeSet::new();
                let mut pending = vec![&root];
                while let Some(g) = pending.pop() {
                    for n in &g.nodes {
                        if let Operation::Include(name) | Operation::Call { group: name, .. } =
                            &n.kind
                            && names.insert(name.clone())
                            && let Some(dep) = module.groups.get(name)
                        {
                            pending.push(dep);
                        }
                    }
                }
                module.groups.retain(|name, _| names.contains(name));
                module.group = Some(root);
            }
            Page::Layer(name, _) => {
                let emitter = self
                    .asset()
                    .emitters
                    .iter()
                    .find(|v| v.name == *name)
                    .ok_or("No selected emitter")?;
                module.templates.insert(name.clone(), emitter.clone());
            }
        }
        let mut preset = Payload::new();
        for (k, ty) in &self.asset().types {
            preset.insert(k.clone(), ty.read(self.asset().parameters[k])?);
        }
        if !preset.is_empty() {
            module.presets.insert("defaults".into(), preset);
        }
        let encoded = serde_json::to_vec_pretty(&module).map_err(|e| e.to_string())?;
        if encoded.len() > 32 << 20 {
            return Err("Exported module exceeds 32 MiB".into());
        }
        publish(out, &encoded)
    }
    pub fn annotation(&self, page: &Page, id: u32) -> Annotation {
        self.doc
            .get()
            .labels
            .get(&page.label())
            .and_then(|m| m.get(&id))
            .cloned()
            .unwrap_or_default()
    }
    pub fn annotate(
        &mut self,
        page: &Page,
        ids: &BTreeSet<u32>,
        note: Option<&str>,
        group: Option<&str>,
    ) -> Result<()> {
        self.doc.edit(|d| {
            for id in ids {
                node(page.get_mut(&mut d.graph)?, *id)?;
                let v = d
                    .labels
                    .entry(page.label())
                    .or_default()
                    .entry(*id)
                    .or_default();
                if let Some(s) = note {
                    v.note = s.into();
                }
                if let Some(s) = group {
                    v.group = s.into();
                }
            }
            d.validate()
        })
    }
    pub fn translate(&mut self, page: &Page, ids: &BTreeSet<u32>, delta: Point) -> Result<()> {
        let mut saved = self.positions(page)?;
        for id in ids {
            let p = saved.get_mut(id).ok_or("No such node")?;
            for k in 0..2 {
                p[k] = (p[k] + delta[k]).clamp(10., 7800.);
            }
        }
        self.doc.edit(|d| {
            d.layout.insert(page.label(), saved);
            d.validate()
        })
    }
    pub fn duplicate(&mut self, page: &Page, ids: &BTreeSet<u32>) -> Result<BTreeSet<u32>> {
        let positions = self.positions(page)?;
        self.doc.edit(|d| {
            let g = page.get_mut(&mut d.graph)?;
            let mut max = g.nodes.iter().map(|n| n.id).max().unwrap_or(0);
            let mut remap = BTreeMap::new();
            for id in ids {
                node(g, *id)?;
                max = max.checked_add(1).ok_or("Node ID limit")?;
                remap.insert(*id, max);
            }
            let label = page.label();
            for (&id, &next) in &remap {
                let mut copy = node(g, id)?.clone();
                copy.id = next;
                for edge in &mut copy.inputs {
                    if let Some(old) = edge.source_mut()
                        && let Some(&new) = remap.get(old)
                    {
                        *old = new;
                    }
                }
                let [x, y] = positions[&id];
                d.layout
                    .entry(label.clone())
                    .or_default()
                    .insert(next, [x + 28., y + 148.]);
                let notes = d.labels.entry(label.clone()).or_default();
                if let Some(note) = notes.get(&id).cloned() {
                    notes.insert(next, note);
                }
                g.nodes.push(copy);
            }
            d.validate()?;
            Ok(remap.into_values().collect())
        })
    }
    pub fn erase(&mut self, page: &Page, ids: &BTreeSet<u32>) -> Result<()> {
        self.edit(|asset| {
            let g = page.get_mut(asset)?;
            for &id in ids {
                node(g, id)?;
            }
            g.nodes.retain(|n| !ids.contains(&n.id));
            for n in &mut g.nodes {
                for input in &mut n.inputs {
                    if let Some(old) = input.source_mut()
                        && ids.contains(old)
                    {
                        *input = Input::scalar(0.);
                    }
                }
            }
            Ok(())
        })
    }
    pub fn revision(&self) -> u64 {
        self.doc.revision()
    }
    pub fn dirty(&self) -> bool {
        self.doc.dirty()
    }
    pub fn undo(&mut self) -> Result<bool> {
        self.doc.undo()
    }
    pub fn redo(&mut self) -> Result<bool> {
        self.doc.redo()
    }
    pub fn asset(&self) -> &EffectGraph {
        &self.doc.get().graph
    }
    pub fn edit<R>(&mut self, edit: impl FnOnce(&mut EffectGraph) -> Result<R>) -> Result<R> {
        self.doc.edit(|doc| {
            let out = edit(&mut doc.graph)?;
            doc.validate()?;
            Ok(out)
        })
    }
    pub fn set_position(&mut self, page: &Page, id: u32, at: Point) -> Result<()> {
        self.doc.edit(|d| {
            node(page.get_mut(&mut d.graph)?, id)?;
            if !at.iter().all(|x| x.abs() <= 1e6) {
                return Err("Invalid node position".into());
            }
            d.layout.entry(page.label()).or_default().insert(id, at);
            Ok(())
        })
    }
    pub fn positions(&self, page: &Page) -> Result<BTreeMap<u32, Point>> {
        let mut positions = arrange(page.get(self.asset())?)?;
        if let Some(saved) = self.doc.get().layout.get(&page.label()) {
            positions.extend(saved);
        }
        Ok(positions)
    }
    pub fn tidy(&mut self, page: &Page) -> Result<()> {
        self.doc.edit(|d| {
            d.layout.remove(&page.label());
            Ok(())
        })
    }
    pub fn insert(
        &mut self,
        page: &Page,
        kind: Operation,
        inputs: Vec<Input>,
        at: Point,
    ) -> Result<u32> {
        self.doc.edit(|d| {
            let id = page.get_mut(&mut d.graph)?.push(kind, inputs);
            d.layout.entry(page.label()).or_default().insert(id, at);
            d.validate()?;
            Ok(id)
        })
    }
    pub fn replace(
        &mut self,
        page: &Page,
        id: u32,
        kind: Operation,
        inputs: Vec<Input>,
    ) -> Result<()> {
        self.edit(|d| {
            *node(page.get_mut(d)?, id)? = Node { id, kind, inputs };
            Ok(())
        })
    }
    pub fn connect(&mut self, page: &Page, target: u32, slot: usize, input: Input) -> Result<()> {
        self.edit(|asset| {
            let n = node(page.get_mut(asset)?, target)?;
            *n.inputs.get_mut(slot).ok_or("Socket index out of range")? = input;
            Ok(())
        })
    }
    /// Deleting an output disconnects every consumer from that socket.
    pub fn remove(&mut self, page: &Page, id: u32) -> Result<()> {
        self.erase(page, &[id].into())
    }
    pub fn curve(&mut self, page: &Page, id: u32, key: Key) -> Result<()> {
        self.edit(|asset| {
            let Operation::Curve(keys) = &mut node(page.get_mut(asset)?, id)?.kind else {
                return Err("Select a curve node".into());
            };
            match keys.binary_search_by(|item| item.time.total_cmp(&key.time)) {
                Ok(i) => keys[i] = key,
                Err(i) => keys.insert(i, key),
            }
            Ok(())
        })
    }
    pub fn paint(
        &mut self,
        field: &str,
        p: V3,
        radius: f32,
        velocity: V3,
        opacity: f32,
    ) -> Result<usize> {
        self.edit(|asset| {
            asset
                .fields
                .get_mut(field)
                .ok_or("Unknown vector field")?
                .paint(p, radius, velocity, opacity)
        })
    }
    pub fn route(&mut self, link: Link) -> Result<()> {
        self.edit(|asset| {
            asset.links.push(link);
            Ok(())
        })
    }
    /// Select the safe upstream inputs of a result up to a state write.
    pub fn inputs(&self, page: &Page, output: u32) -> Result<BTreeSet<u32>> {
        super::composition::tree(page.get(self.asset())?, output)
    }
    /// Preflight for the selection inspector. Shared nodes remain visible in
    /// the parent and form pins instead of being silently duplicated.
    pub fn extraction(
        &self,
        page: &Page,
        ids: &BTreeSet<u32>,
        output: u32,
    ) -> Result<(Vec<Input>, BTreeSet<u32>)> {
        self.extraction_with(page, ids, output, &BTreeMap::new())
    }
    pub fn extraction_with(
        &self,
        page: &Page,
        ids: &BTreeSet<u32>,
        output: u32,
        extra: &BTreeMap<String, u32>,
    ) -> Result<(Vec<Input>, BTreeSet<u32>)> {
        let fold =
            super::composition::fold(page.get(self.asset())?, ids, output, "preview", extra)?;
        let inputs = fold
            .parent
            .nodes
            .iter()
            .find(|v| v.id == output)
            .ok_or("Missing output")?
            .inputs
            .clone();
        Ok((inputs, fold.shared))
    }
    pub fn extract(
        &mut self,
        page: &Page,
        ids: &BTreeSet<u32>,
        output: u32,
        name: &str,
    ) -> Result<()> {
        self.extract_outputs(page, ids, output, name, &BTreeMap::new())
    }
    pub fn extract_outputs(
        &mut self,
        page: &Page,
        ids: &BTreeSet<u32>,
        output: u32,
        name: &str,
        extra: &BTreeMap<String, u32>,
    ) -> Result<()> {
        let positions = self.positions(page)?;
        self.doc.edit(|d| {
            if d.graph.subgraphs.contains_key(name) {
                return Err("Use a new group name".into());
            }
            let fold = super::composition::fold(page.get(&d.graph)?, ids, output, name, extra)?;
            let label = page.label();
            let group = Page::Group(name.into()).label();
            let mut placement = BTreeMap::new();
            let mut notes = BTreeMap::new();
            for n in &fold.child.nodes {
                if let Some(pos) = positions.get(&n.id) {
                    placement.insert(n.id, *pos);
                }
                if let Some(note) = d.labels.get(&label).and_then(|m| m.get(&n.id)) {
                    notes.insert(n.id, note.clone());
                }
            }
            d.labels.insert(group.clone(), notes);
            d.layout.insert(group, placement);
            d.layout.insert(label, positions);
            *page.get_mut(&mut d.graph)? = fold.parent;
            d.graph.subgraphs.insert(name.into(), fold.child);
            d.validate()
        })
    }

    /// Set a named result on this group or remove it when no caller uses it.
    pub fn result_pin(&mut self, group: &str, name: &str, result: Option<u32>) -> Result<()> {
        self.edit(|asset| {
            let g = asset.subgraphs.get_mut(group).ok_or("Unknown subgraph")?;
            if g.result.is_none() {
                return Err("Open a pure expression group".into());
            }
            if let Some(id) = result {
                if g.result == Some(id) || g.outputs.iter().any(|(k, v)| k != name && *v == id) {
                    return Err("Each result must have a distinct source".into());
                }
                g.outputs.insert(name.into(), id);
            } else if g.outputs.remove(name).is_none() {
                return Err("Unknown output pin".into());
            }
            Ok(())
        })
    }
    pub fn rename_output(&mut self, group: &str, old: &str, name: &str) -> Result<()> {
        let callers = self.callers(group)?;
        self.edit(|asset| {
            let g = asset.subgraphs.get_mut(group).ok_or("Unknown group")?;
            if g.outputs.contains_key(name) {
                return Err("Duplicate output name".into());
            }
            let value = g.outputs.remove(old).ok_or("Unknown result pin")?;
            g.outputs.insert(name.into(), value);
            for (page, id) in callers {
                for v in page
                    .get_mut(asset)?
                    .nodes
                    .iter_mut()
                    .flat_map(|n| &mut n.inputs)
                {
                    if let Input::Output { call, port } = v
                        && *call == id
                        && port == old
                    {
                        *port = name.into();
                    }
                }
            }
            Ok(())
        })
    }
    /// Expand just this instance. Other calls and the reusable definition are
    /// unchanged. Keep the call ID on its result so consumers stay connected.
    pub fn inline_call(&mut self, page: &Page, id: u32) -> Result<BTreeSet<u32>> {
        let source = page.get(self.asset())?;
        let Some(Operation::Call { group, .. }) =
            source.nodes.iter().find(|n| n.id == id).map(|n| &n.kind)
        else {
            return Err("Select a group call".into());
        };
        let child_page = Page::Group(group.clone());
        let child = child_page.get(self.asset())?;
        let (parent, remap) = super::composition::expand(source, id, child)?;
        let local = self.positions(&child_page)?;
        let mut positions = self.positions(page)?;
        let base = positions[&id];
        let anchor = local[&child.result.ok_or("Missing result")?];
        let notes = self
            .doc
            .get()
            .labels
            .get(&child_page.label())
            .cloned()
            .unwrap_or_default();
        self.doc.edit(|d| {
            let label = page.label();
            let dest = d.labels.entry(label.clone()).or_default();
            for (&old, &new) in &remap {
                let p = local[&old];
                positions.insert(
                    new,
                    std::array::from_fn(|i| (p[i] - anchor[i] + base[i]).max(0.)),
                );
                if let Some(note) = notes.get(&old) {
                    dest.entry(new).or_insert_with(|| note.clone());
                }
            }
            d.layout.insert(label, positions);
            *page.get_mut(&mut d.graph)? = parent;
            d.validate()?;
            Ok(remap.into_values().collect())
        })
    }
    pub fn callers(&self, group: &str) -> Result<Vec<(Page, u32)>> {
        let mut out = vec![];
        for page in pages(self.asset()) {
            for n in &page.get(self.asset())?.nodes {
                if matches!(&n.kind,Operation::Call{group:name,..}|Operation::Include(name) if name==group)
                {
                    out.push((page.clone(), n.id));
                }
            }
        }
        Ok(out)
    }
    /// Rename the argument itself and every internal reference. External
    /// connections are positional and retain their exact values.
    pub fn rename_pin(&mut self, group: &str, index: usize, name: &str) -> Result<()> {
        self.edit(|asset| {
            let child = asset.subgraphs.get_mut(group).ok_or("Unknown group")?;
            let old = child.arguments.get_mut(index).ok_or("Unknown argument")?;
            let previous = std::mem::replace(old, name.into());
            for input in child.nodes.iter_mut().flat_map(|n| &mut n.inputs) {
                if let Input::Argument(k) = input
                    && k == &previous
                {
                    *k = name.into();
                }
            }
            Ok(())
        })
    }
    /// Promote a literal, uniform or built-in to an independent input on
    /// every call. History and module ownership apply to the entire edit.
    pub fn expose(&mut self, group: &str, id: u32, slot: usize, name: &str) -> Result<()> {
        let callers = self.callers(group)?;
        self.edit(|asset| {
            let child = asset.subgraphs.get_mut(group).ok_or("Unknown group")?;
            if child.result.is_none() || child.arguments.len() >= MAX_ARGUMENTS {
                return Err("Select a value group with a free pin".into());
            }
            let src = node(child, id)?
                .inputs
                .get_mut(slot)
                .ok_or("Unknown socket")?;
            if matches!(src, Input::Argument(_)) || src.source().is_some() {
                return Err("Expose a value or attribute, not an internal connection".into());
            }
            let original = std::mem::replace(src, Input::Argument(name.into()));
            child.arguments.push(name.into());
            let size = child.arguments.len() as u8;
            for (page, k) in callers {
                let n = node(page.get_mut(asset)?, k)?;
                let Operation::Call { sockets, .. } = &mut n.kind else {
                    return Err("Expected a group call".into());
                };
                n.inputs.push(original.clone());
                *sockets = size;
            }
            Ok(())
        })
    }
}

fn arrange(graph: &Graph) -> Result<BTreeMap<u32, Point>> {
    let mut levels = BTreeMap::new();
    let mut rows = BTreeMap::new();
    let mut positions = BTreeMap::new();
    for _ in 0..graph.nodes.len() {
        for n in &graph.nodes {
            if levels.contains_key(&n.id) {
                continue;
            }
            let mut depth = 0;
            let ready = n.inputs.iter().all(|input| {
                let Some(k) = input.source() else { return true };
                let Some(column) = levels.get(&k) else {
                    return false;
                };
                depth = depth.max(column + 1usize);
                true
            });
            if ready {
                let y = rows.entry(depth).or_insert(18f32);
                positions.insert(n.id, [18. + depth as f32 * 194., *y]);
                levels.insert(n.id, depth);
                *y += 72. + n.inputs.len() as f32 * 25.;
            }
        }
        if positions.len() == graph.nodes.len() {
            break;
        }
    }
    if positions.len() != graph.nodes.len() {
        return Err("Unresolved input wire".into());
    }
    Ok(positions)
}
