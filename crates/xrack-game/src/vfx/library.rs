//! A module owns expression blocks, reusable emitters, formulas and data
//! tables. All graph-local references are qualified at the import boundary.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Interface {
    pub parameters: BTreeMap<String, V4>,
    pub types: BTreeMap<String, FieldType>,
    pub channels: Vec<String>,
    pub payloads: BTreeMap<String, Channel>,
    pub attributes: Vec<String>,
    pub fields: BTreeMap<String, VectorField>,
}
impl Interface {
    pub fn of(g: &EffectGraph) -> Self {
        Self {
            parameters: g.parameters.clone(),
            types: g.types.clone(),
            channels: g.channels.clone(),
            payloads: g.payloads.clone(),
            attributes: g.attributes.clone(),
            fields: g.fields.clone(),
        }
    }
    fn merge(&self, g: &mut EffectGraph) -> Result<(), String> {
        for k in &self.attributes {
            if !g.attributes.contains(k) {
                g.attributes.push(k.clone());
            }
        }
        for k in &self.channels {
            if !g.channels.contains(k) {
                g.channels.push(k.clone());
            }
        }
        for (k, ty) in &self.types {
            check(
                g.types.insert(k.clone(), *ty).is_none_or(|old| old == *ty),
                "Shared parameter types disagree",
            )?;
        }
        for (k, layout) in &self.payloads {
            check(
                g.payloads
                    .insert(k.clone(), layout.clone())
                    .is_none_or(|old| old == *layout),
                "Shared channel types disagree",
            )?;
        }
        for (k, v) in &self.parameters {
            g.parameters.entry(k.clone()).or_insert(*v);
        }
        for (k, v) in &self.fields {
            g.fields.entry(k.clone()).or_insert_with(|| v.clone());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Module {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub recipes: BTreeMap<String, EffectRecipe>,
    pub interface: Interface,
    pub imports: BTreeMap<String, String>,
    pub group: Option<Graph>,
    pub groups: BTreeMap<String, Graph>,
    pub templates: BTreeMap<String, Layer>,
    pub kernels: BTreeMap<String, Kernel>,
    pub tables: BTreeMap<String, Table>,
    pub presets: BTreeMap<String, Payload>,
}
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Library {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub recipes: BTreeMap<String, EffectRecipe>,
    pub interfaces: BTreeMap<String, Interface>,
    pub imports: BTreeMap<String, String>,
    pub groups: BTreeMap<String, Graph>,
    pub templates: BTreeMap<String, Layer>,
    pub kernels: BTreeMap<String, Kernel>,
    pub tables: BTreeMap<String, Table>,
    pub presets: BTreeMap<String, Payload>,
}
fn bind(name: &str, prefix: &str) -> String {
    format!("{prefix}/{name}")
}
fn qualify(graph: &mut Graph, prefix: &str) {
    for node in &mut graph.nodes {
        let name = match &mut node.kind {
            Operation::Call { group, .. }
            | Operation::Include(group)
            | Operation::Lookup(group)
            | Operation::Kernel {
                function: group, ..
            } => group,
            _ => continue,
        };
        *name = bind(name, prefix);
    }
}
fn merge<T: Clone>(
    target: &mut BTreeMap<String, T>,
    source: &BTreeMap<String, T>,
) -> Result<(), String> {
    for (k, v) in source {
        if target.insert(k.clone(), v.clone()).is_some() {
            return Err(format!("Duplicate library export '{k}'"));
        }
    }
    Ok(())
}
fn strip<T: PartialEq>(
    target: &mut BTreeMap<String, T>,
    source: &BTreeMap<String, T>,
) -> Result<(), String> {
    for (k, v) in source {
        if target.remove(k).as_ref() != Some(v) {
            return Err(format!(
                "Edit '{k}' in its shared module or make a local copy"
            ));
        }
    }
    Ok(())
}
impl EffectGraph {
    /// Paths are relative to the graph asset directory even for nested
    /// imports, so hosts can use the same resolver in packages and on the web.
    pub fn link(
        data: &[u8],
        read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(Self, Library), String> {
        check(data.len() <= 32 << 20, "Effect exceeds input budget")?;
        let mut graph: Self = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        let library = Library::fetch(std::mem::take(&mut graph.imports), read)?;
        library.apply(&mut graph)?;
        graph.validate()?;
        Ok((graph, library))
    }
    pub fn set_preset(&mut self, values: &Payload) -> Result<(), String> {
        let p = self.compile(Limits::default())?;
        let mut updated = self.parameters.clone();
        for (k, v) in values {
            updated.insert(k.clone(), p.typed(k, *v)?);
        }
        self.parameters = updated;
        Ok(())
    }
}

impl Library {
    pub fn fetch(
        imports: BTreeMap<String, String>,
        mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        let mut queue = imports
            .iter()
            .map(|(k, path)| (k.clone(), path.clone(), Vec::<String>::new()))
            .collect::<Vec<_>>();
        let mut lib = Self {
            imports,
            ..Default::default()
        };
        let mut bytes = 0usize;
        let mut modules = 0usize;
        while let Some((name, path, mut stack)) = queue.pop() {
            check(
                name.len() <= 80
                    && !name.is_empty()
                    && name
                        .chars()
                        .all(|v| v.is_alphanumeric() || matches!(v, '-' | '_' | '.' | '/')),
                "Bad library namespace",
            )?;
            check(
                path.len() <= 512
                    && path.ends_with(".xrvfxlib")
                    && path.split('/').all(|v| {
                        !v.is_empty() && v != "." && v != ".." && !v.contains([':', char::from(92)])
                    }),
                "Invalid effect module path",
            )?;
            if stack.contains(&path) {
                return Err(format!("Effect import cycle through '{path}'"));
            }
            check(
                stack.len() < 16 && modules < 64,
                "Excessive effect import depth or count",
            )?;
            modules += 1;
            stack.push(path.clone());
            let raw = read(&path)?;
            bytes = bytes.saturating_add(raw.len());
            check(bytes <= 32 << 20, "Libraries exceed 32 MiB")?;
            let module: Module = serde_json::from_slice(&raw)
                .map_err(|e| format!("Invalid module '{path}': {e}"))?;
            lib.interfaces.insert(name.clone(), module.interface);
            for (alias, record) in module.imports {
                queue.push((bind(&alias, &name), record, stack.clone()));
            }
            for (k, mut group) in module
                .groups
                .into_iter()
                .map(|(k, g)| (bind(&k, &name), g))
                .chain(module.group.map(|v| (name.clone(), v)))
            {
                qualify(&mut group, &name);
                check(
                    lib.groups.insert(k, group).is_none(),
                    "Duplicate block export",
                )?;
            }
            for (k, mut layer) in module.templates {
                for stage in [Stage::Spawn, Stage::Update, Stage::Impact, Stage::Death] {
                    qualify(layer.stage_mut(stage), &name);
                }
                for p in &mut layer.passes {
                    p.group = bind(&p.group, &name);
                }
                check(
                    lib.templates.insert(bind(&k, &name), layer).is_none(),
                    "Duplicate emitter template",
                )?;
            }
            for (key, kernel) in module.kernels {
                check(
                    lib.kernels.insert(bind(&key, &name), kernel).is_none(),
                    "Duplicate library kernel",
                )?;
            }
            for (key, table) in module.tables {
                check(
                    lib.tables.insert(bind(&key, &name), table).is_none(),
                    "Duplicate library table",
                )?;
            }

            for (key, recipe) in module.recipes {
                let id = bind(&key, &name);
                recipe.validate()?;
                check(
                    !key.trim().is_empty()
                        && id.len() <= 160
                        && lib.recipes.len() < 1024
                        && lib.recipes.insert(id, recipe).is_none(),
                    "Duplicate or invalid effect recipe",
                )?;
            }
            for (key, preset) in module.presets {
                check(
                    lib.presets.insert(bind(&key, &name), preset).is_none(),
                    "Duplicate library preset",
                )?;
            }
        }
        Ok(lib)
    }
    pub fn apply(&self, g: &mut EffectGraph) -> Result<(), String> {
        let mut result = g.clone();
        for api in self.interfaces.values() {
            api.merge(&mut result)?;
        }
        merge(&mut result.subgraphs, &self.groups)?;
        merge(&mut result.kernels, &self.kernels)?;
        merge(&mut result.tables, &self.tables)?;
        result.imports.clear();
        *g = result;
        Ok(())
    }
    pub fn document(&self, g: &EffectGraph) -> Result<EffectGraph, String> {
        let mut out = g.clone();
        strip(&mut out.subgraphs, &self.groups)?;
        strip(&mut out.kernels, &self.kernels)?;
        strip(&mut out.tables, &self.tables)?;
        out.imports = self.imports.clone();
        Ok(out)
    }
    pub fn encode(&self, graph: &EffectGraph) -> Result<Vec<u8>, String> {
        graph.validate()?;
        let bytes = serde_json::to_vec(&self.document(graph)?).map_err(|e| e.to_string())?;
        check(bytes.len() <= 32 << 20, "Effect exceeds authoring budget")?;
        Ok(bytes)
    }
}
