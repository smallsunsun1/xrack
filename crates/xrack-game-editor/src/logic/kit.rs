//! Offline linker for user-authored XRack modules. An installed actor has
//! no filesystem access and goes through the same Script and MLIR checks.
use super::{files, host, invalid, source};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};
use xrack_game::{
    campaign::{GameSettings, Purchase},
    scenes::SceneCatalog,
};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    revision: u32,
    #[serde(default)]
    actors: Vec<String>,
    /// Actor name to enemy definition. Entries may use dependency-qualified keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bindings: BTreeMap<String, String>,
    #[serde(default)]
    globals: BTreeMap<String, i64>,
    #[serde(default)]
    shop: Vec<Purchase>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    resources: xrack_game::campaign::catalog::Catalog,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    requires: BTreeMap<String, u32>,
}

/// A validated portable package. No native modules are loaded by this API.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Kit {
    manifest: Manifest,
    scripts: BTreeMap<String, String>,
}

fn filename(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Resolve sibling imports in dependency order. Repeated dependencies are
/// emitted once. Actor budgets are checked against the complete linked text.
pub fn link(text: &str, mut resolve: impl FnMut(&str) -> io::Result<String>) -> io::Result<String> {
    let mut graph = Graph::default();
    graph.visit(text, None, &mut resolve)?;
    host::check_source(&graph.output)?;
    Ok(graph.output)
}
#[derive(Default)]
struct Graph {
    output: String,
    visiting: BTreeSet<String>,
    done: BTreeMap<String, String>,
}
impl Graph {
    fn visit(
        &mut self,
        text: &str,
        expected: Option<&str>,
        resolve: &mut impl FnMut(&str) -> io::Result<String>,
    ) -> io::Result<()> {
        if text.len() > source::LIMIT || self.visiting.len() > 16 {
            return Err(invalid("Actor source or import depth exceeds limit"));
        }
        let doc = xrack_parser::parse(text).map_err(source::error)?;
        if doc.imports.len() > 16 || !doc.fonts.is_empty() || !doc.translations.is_empty() {
            return Err(invalid("Actor entries support at most 16 code imports"));
        }
        if let Some(name) = expected {
            let matched = match (&doc.components[..], &doc.records[..]) {
                ([c], []) => c.global && c.exported && c.name == name,
                ([], [r]) => r.exported && r.name == name,
                _ => false,
            };
            if !matched {
                return Err(io::Error::other(format!("Expected single export {name}")));
            }
        }
        let mut names = BTreeSet::new();
        for import in &doc.imports {
            let [symbol] = import.names.as_slice() else {
                return Err(invalid("Import one symbol per actor library"));
            };
            let path: String = serde_json::from_str(&import.path)?;
            if symbol.alias.is_some()
                || !path.strip_suffix(".xr").is_some_and(filename)
                || !names.insert(&symbol.name)
            {
                return Err(invalid("Expected a unique, unaliased sibling .xr library"));
            }
            if let Some(old) = self.done.get(&path) {
                if old != &symbol.name {
                    return Err(invalid("Inconsistent library export"));
                }
                continue;
            }
            if !self.visiting.insert(path.clone()) {
                return Err(io::Error::other(format!("Cyclic import at {path}")));
            }
            if self.visiting.len() + self.done.len() > 32 {
                return Err(invalid("Too many transitive imports"));
            }
            let input = resolve(&path)?;
            self.visit(&input, Some(&symbol.name), resolve)
                .map_err(|e| io::Error::other(format!("{path}: {e}")))?;
            self.visiting.remove(&path);
            self.done.insert(path, symbol.name.clone());
        }
        let mut start = 0;
        if !doc.imports.is_empty() {
            let mut tokens = xrack_parser::format_tokens(text)
                .map_err(source::error)?
                .into_iter();
            for _ in &doc.imports {
                let end = tokens
                    .find(|t| &text[t.offset..t.offset + t.byte_len] == ";")
                    .ok_or_else(|| invalid("Incomplete import"))?;
                start = end.offset + end.byte_len;
            }
        }
        if !self.output.is_empty() {
            self.output.push('\n');
        }
        self.output.push_str(&text[start..]);
        if self.output.len() > source::LIMIT {
            return Err(invalid("Linked actor exceeds the source limit"));
        }
        Ok(())
    }
}

/// Reuse validated actors when all transitive source bytes still match.
/// A failed rebuild leaves the last successful graph untouched.
#[derive(Default)]
pub struct KitBuilder {
    previous: BTreeMap<String, Unit>,
    pub rebuilt: Vec<String>,
}
#[derive(Clone)]
struct Unit {
    inputs: BTreeMap<String, String>,
    linked: String,
}
impl KitBuilder {
    pub fn build(&mut self, root: &Path) -> io::Result<Kit> {
        let mut next = BTreeMap::new();
        let mut changed = Vec::new();
        let mut cache = BTreeMap::new();
        let mut read = |name: &str| -> io::Result<String> {
            if !cache.contains_key(name) {
                cache.insert(name.to_owned(), files::read(&root.join(name))?);
            }
            Ok(cache[name].clone())
        };
        let kit = Kit::load_with(root, |name| {
            if let Some(unit) = self.previous.get(name)
                && unit
                    .inputs
                    .iter()
                    .all(|(path, s)| read(path).is_ok_and(|now| &now == s))
            {
                next.insert(name.to_owned(), unit.clone());
                return Ok(unit.linked.clone());
            }
            let path = format!("{name}.xr");
            let text = read(&path)?;
            let mut inputs = BTreeMap::from([(path, text.clone())]);
            let linked = link(&text, |p| {
                let body = read(p)?;
                inputs.insert(p.to_owned(), body.clone());
                Ok(body)
            })?;
            changed.push(name.to_owned());
            next.insert(
                name.to_owned(),
                Unit {
                    inputs,
                    linked: linked.clone(),
                },
            );
            Ok(linked)
        })?;
        self.previous = next;
        self.rebuilt = changed;
        Ok(kit)
    }
}
impl Kit {
    pub fn name(&self) -> &str {
        &self.manifest.name
    }
    pub fn requires(&self) -> &BTreeMap<String, u32> {
        &self.manifest.requires
    }
    pub fn revision(&self) -> u32 {
        self.manifest.revision
    }
    pub(crate) fn validate_source(&self) -> io::Result<()> {
        if self.scripts.len() != self.manifest.actors.len()
            || (self.scripts.is_empty() && self.manifest.resources.is_empty())
            || self.scripts.len() > 32
        {
            return Err(invalid("Invalid installed kit"));
        }
        for name in &self.manifest.actors {
            host::check_source(
                self.scripts
                    .get(name)
                    .ok_or_else(|| invalid("Missing actor source"))?,
            )?;
        }
        Ok(())
    }
    pub fn actors(&self) -> &BTreeMap<String, String> {
        &self.scripts
    }
    pub fn load(root: &Path) -> io::Result<Self> {
        KitBuilder::default().build(root)
    }
    fn load_with(
        root: &Path,
        mut build: impl FnMut(&str) -> io::Result<String>,
    ) -> io::Result<Self> {
        let manifest: Manifest = serde_json::from_str(&files::read(&root.join("kit.json"))?)?;
        if !filename(&manifest.name)
            || manifest.revision == 0
            || manifest
                .requires
                .iter()
                .any(|(n, r)| !filename(n) || n == &manifest.name || *r == 0)
            || manifest.actors.len() > 32
            || (manifest.actors.is_empty() && manifest.resources.is_empty())
        {
            return Err(invalid(
                "Supply a kit name, positive revision and resources or up to 32 actors",
            ));
        }
        let mut scripts = BTreeMap::new();
        let mut names = BTreeSet::new();
        for name in &manifest.actors {
            if !filename(name) || !names.insert(name.to_ascii_lowercase()) {
                return Err(invalid("Invalid or duplicate actor name"));
            }
            let linked = build(name).map_err(|e| io::Error::other(format!("{name}.xr: {e}")))?;
            scripts.insert(name.clone(), linked);
        }
        let kit = Self { manifest, scripts };
        use xrack_game::campaign::catalog;
        let external = |key: &str| match key.split_once("::") {
            Some((namespace, _)) => {
                kit.requires().contains_key(namespace) || namespace == kit.name()
            }
            None => !kit.requires().is_empty(),
        };
        if kit.manifest.resources.keys().any(|s| s.contains("::")) {
            return Err(invalid("Define resources with unqualified local keys"));
        }
        catalog::validate_imports(&kit.manifest.resources, external)
            .map_err(|e| io::Error::other(format!("{}: {e}", kit.name())))?;
        for (actor, key) in &kit.manifest.bindings {
            if !kit.scripts.contains_key(actor) || !catalog::key(key) {
                return Err(invalid("Invalid actor resource binding"));
            }
            if kit.manifest.resources.contains_key(key) || !external(key) {
                catalog::resolve(&kit.manifest.resources, key, "enemy")?;
            }
        }
        if kit.requires().is_empty() {
            kit.install_resources(&mut GameSettings::default(), &SceneCatalog::default())?;
        }
        Ok(kit)
    }
    /// Attach one actor to an existing placement. Check all reflected
    /// endpoints, including references to other components, before publication.
    pub fn attach(
        &self,
        name: &str,
        placement: xrack_ecs::EntityRef,
        map: &mut xrack_game::map::WorldMap,
        registry: &xrack_ecs::Registry,
    ) -> io::Result<()> {
        let resources = self.linked_catalog(&Default::default())?;
        self.attach_linked(name, placement, map, registry, &resources)
    }
    pub fn attach_linked(
        &self,
        name: &str,
        placement: xrack_ecs::EntityRef,
        map: &mut xrack_game::map::WorldMap,
        registry: &xrack_ecs::Registry,
        resources: &xrack_game::campaign::catalog::Catalog,
    ) -> io::Result<()> {
        let id = placement
            .id()
            .ok_or_else(|| invalid("Missing actor placement"))?;
        let source = self
            .scripts
            .get(name)
            .ok_or_else(|| invalid("Unknown kit actor"))?;
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        if data.contains_key(super::NAME) {
            return Err(invalid("Placement already has actor logic"));
        }
        if let Some(key) = self.definition(name, resources)? {
            xrack_game::campaign::catalog::materialize_enemy(
                resources,
                &key,
                super::super::play::TICKS_PER_SECOND,
                &mut data,
            )?;
        }
        let actor = super::ActorSource {
            source: source.clone(),
            ..Default::default()
        };
        data.insert(
            super::NAME.to_owned(),
            xrack_ecs::Inspection::collect(&actor).stored,
        );
        let mut staged = map.clone();
        staged.set_components(id, data)?;
        staged.validate_references(registry)?;
        host::prepare_scripts(&staged, registry)?;
        *map = staged;
        Ok(())
    }
    pub fn definition(
        &self,
        name: &str,
        resources: &xrack_game::campaign::catalog::Catalog,
    ) -> io::Result<Option<String>> {
        self.manifest
            .bindings
            .get(name)
            .map(|key| self.reference(key, "enemy", resources))
            .transpose()
    }
    fn reference(
        &self,
        key: &str,
        schema: &str,
        resources: &xrack_game::campaign::catalog::Catalog,
    ) -> io::Result<String> {
        use xrack_game::campaign::catalog::resolve;
        let qualified = if let Some((prefix, _)) = key.split_once("::") {
            if prefix != self.name() && !self.requires().contains_key(prefix) {
                return Err(io::Error::other(format!("Undeclared dependency {prefix}")));
            }
            key.to_string()
        } else if self.manifest.resources.contains_key(key) {
            format!("{}::{key}", self.name())
        } else {
            let mut matches = self
                .requires()
                .keys()
                .map(|n| format!("{n}::{key}"))
                .filter(|k| resources.contains_key(k));
            let first = matches.next().ok_or_else(|| {
                io::Error::other(format!("Unknown resource {key} for {}", self.name()))
            })?;
            if matches.next().is_some() {
                return Err(io::Error::other(format!(
                    "Ambiguous resource {key}, qualify it with kit::name"
                )));
            }
            first
        };
        resolve(resources, &qualified, schema)?;
        Ok(qualified)
    }
    pub fn linked_catalog(
        &self,
        dependencies: &xrack_game::campaign::catalog::Catalog,
    ) -> io::Result<xrack_game::campaign::catalog::Catalog> {
        use xrack_game::campaign::catalog;
        let mut result = dependencies.clone();
        for (key, item) in &self.manifest.resources {
            let id = format!("{}::{key}", self.name());
            if result.insert(id.clone(), item.clone()).is_some() {
                return Err(io::Error::other(format!("Duplicate resource {id}")));
            }
        }
        for (key, item) in &self.manifest.resources {
            let mut value = item.clone();
            value.rebind(|path, schema| self.reference(path, schema, &result))?;
            result.insert(format!("{}::{key}", self.name()), value);
        }
        catalog::validate(&result)?;
        // A binding promises a usable Studio actor. Exercise the same range,
        // item ID and timing checks as an actual attach, before publishing.
        for name in self.manifest.bindings.keys() {
            if let Some(key) = self.definition(name, &result)? {
                catalog::materialize_enemy(
                    &result,
                    &key,
                    super::super::play::TICKS_PER_SECOND,
                    &mut Default::default(),
                )?;
            }
        }
        Ok(result)
    }
    pub(crate) fn shop(&self) -> &[Purchase] {
        &self.manifest.shop
    }
    pub(crate) fn globals(&self) -> &BTreeMap<String, i64> {
        &self.manifest.globals
    }

    /// Stage before committing. A kit cannot change another package's
    /// defaults, numeric item identities, or ownership of a named offer.
    pub fn install_resources(
        &self,
        target: &mut GameSettings,
        levels: &SceneCatalog,
    ) -> io::Result<()> {
        let mut next = target.clone();
        for (key, value) in &self.manifest.globals {
            if next
                .globals
                .insert(key.clone(), *value)
                .is_some_and(|old| old != *value)
            {
                return Err(invalid("Conflicting global default in game kit"));
            }
        }
        next.resources = self.linked_catalog(&target.resources)?;
        for offer in &self.manifest.shop {
            if offer.key.is_none() {
                return Err(invalid("Kit offers require a resource key"));
            }
            next.shop.push(offer.clone());
        }
        next.validate(levels)?;
        if serde_json::to_vec(&next)?.len() > GameSettings::MAX_BYTES {
            return Err(invalid("Merged game settings exceed limit"));
        }
        *target = next;
        Ok(())
    }
    /// Produce a relocatable, source-only kit. Publishing never updates an existing installation.
    pub fn publish(&self, output: &Path) -> io::Result<()> {
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let stage = tempfile::tempdir_in(parent)?;
        fs::write(
            stage.path().join("kit.json"),
            serde_json::to_vec(&self.manifest)?,
        )?;
        for (name, text) in &self.scripts {
            fs::write(stage.path().join(format!("{name}.xr")), text)?;
        }
        if output.try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(stage.path(), output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependencies_are_explicit_and_cannot_read_unrelated_files() {
        let entry = "import { Damage } from \"rules.xr\"; export component ActorLogic inherits Object { public function tick(frame:int,hp:int) { let a=Damage.calc(hp); } }";
        assert!(
            link(&entry.replace("rules.xr", "../rules.xr"), |_| panic!(
                "invalid path reached resolver"
            ))
            .is_err()
        );
        assert!(
            link(entry, |_| Ok(
                "export global Damage { in-out property <int> n:0; }".into()
            ))
            .is_err()
        );
        assert!(
            link(entry, |_| Ok(
                "export global Damage { public pure function calc(x:int)->int { Damage.calc(x) } }"
                    .into()
            ))
            .is_err()
        );
        assert!(
            link(entry, |_| Ok(
                "export global Wrong { public pure function calc(x:int)->int { x } }".into()
            ))
            .is_err()
        );
    }
}

#[cfg(test)]
mod incremental {
    use super::*;
    #[test]
    fn transitive_rebuild_is_selective_and_rejects_cycles() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::write(
            root.join("kit.json"),
            r#"{"name":"demo","revision":1,"actors":["a","b"]}"#,
        )?;
        let base = "export global Base { public pure function offset(x:int)->int {x+1} }";
        fs::write(root.join("base.xr"), base)?;
        fs::write(
            root.join("grid.xr"),
            r#"import { Base } from "base.xr"; export global Grid { public pure function pos(x:int)->int {Base.offset(x)} }"#,
        )?;
        fs::write(
            root.join("a.xr"),
            r#"import { Grid } from "grid.xr"; import { Base } from "base.xr"; export component ActorLogic inherits Object {public function tick(frame:int,hp:int){let a=Grid.pos(frame)+Base.offset(hp);}}"#,
        )?;
        fs::write(
            root.join("b.xr"),
            "export component ActorLogic inherits Object {public function tick(frame:int,hp:int){let x=frame+hp;}}",
        )?;
        let mut builder = KitBuilder::default();
        let first = builder.build(root)?;
        assert_eq!(first.actors()["a"].matches("global Base").count(), 1);
        builder.build(root)?;
        assert!(builder.rebuilt.is_empty());
        fs::write(root.join("base.xr"), base.replace("x+1", "x+2"))?;
        let next = builder.build(root)?;
        assert_eq!(builder.rebuilt, ["a"]);
        assert_ne!(first.actors()["a"], next.actors()["a"]);
        fs::write(
            root.join("base.xr"),
            format!("import {{ Grid }} from \"grid.xr\";{base}"),
        )?;
        assert!(
            builder
                .build(root)
                .is_err_and(|e| e.to_string().contains("Cyclic"))
        );
        fs::write(root.join("base.xr"), base.replace("x+1", "x+2"))?;
        builder.build(root)?;
        assert!(builder.rebuilt.is_empty());
        Ok(())
    }
}
