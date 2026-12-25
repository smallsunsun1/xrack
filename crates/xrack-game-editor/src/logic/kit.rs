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

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    revision: u32,
    actors: Vec<String>,
    #[serde(default)]
    globals: BTreeMap<String, i64>,
    #[serde(default)]
    shop: Vec<Purchase>,
}

/// A validated portable package. No native modules are loaded by this API.
pub struct Kit {
    manifest: Manifest,
    scripts: BTreeMap<String, String>,
}

fn filename(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Resolve only explicitly supplied, stateless single-export modules.
/// Keep ordinary .xr imports in the authored file so LSP can resolve them.
pub fn link(text: &str, mut resolve: impl FnMut(&str) -> io::Result<String>) -> io::Result<String> {
    if text.len() > source::LIMIT {
        return Err(invalid("Actor entry exceeds the source limit"));
    }
    let doc = xrack_parser::parse(text).map_err(source::error)?;
    if doc.imports.len() > 16 || !doc.fonts.is_empty() || !doc.translations.is_empty() {
        return Err(invalid("Actor entries support up to 16 code imports"));
    }
    let mut deps = BTreeSet::new();
    let mut modules = String::new();
    for import in &doc.imports {
        let [name] = import.names.as_slice() else {
            return Err(invalid("Import one symbol per actor library"));
        };
        let path: String = serde_json::from_str(&import.path)?;
        if name.alias.is_some()
            || !path.strip_suffix(".xr").is_some_and(filename)
            || !deps.insert(&name.name)
        {
            return Err(invalid("Expected a unique, unaliased sibling .xr library"));
        }
        let body = resolve(&path)?;
        if body.len() + modules.len() > source::LIMIT {
            return Err(invalid("Actor libraries exceed the source limit"));
        }
        let module = xrack_parser::parse(&body).map_err(source::error)?;
        let matched = match (&module.components[..], &module.records[..]) {
            ([c], []) => c.global && c.exported && c.name == name.name,
            ([], [r]) => r.exported && r.name == name.name,
            _ => false,
        };
        if !matched
            || !module.imports.is_empty()
            || !module.fonts.is_empty()
            || !module.translations.is_empty()
        {
            return Err(io::Error::other(format!(
                "{} must export only {} with no dependencies",
                import.path, name.name
            )));
        }
        modules.push_str(&body);
        modules.push('\n');
    }
    // Parser tokens exclude comments and represent an entire string literal
    // as a single token. Never substitute identifiers or arbitrary source text.
    let mut start = 0;
    let mut tokens = xrack_parser::format_tokens(text)
        .map_err(source::error)?
        .into_iter();
    for _ in &doc.imports {
        let end = tokens
            .find(|t| &text[t.offset..t.offset + t.byte_len] == ";")
            .ok_or_else(|| invalid("Incomplete import"))?;
        start = end.offset + end.byte_len;
    }
    modules.push_str(&text[start..]);
    host::check_source(&modules)?;
    Ok(modules)
}

impl Kit {
    pub fn name(&self) -> &str {
        &self.manifest.name
    }
    pub fn revision(&self) -> u32 {
        self.manifest.revision
    }
    pub fn actors(&self) -> &BTreeMap<String, String> {
        &self.scripts
    }
    pub fn load(root: &Path) -> io::Result<Self> {
        let manifest: Manifest = serde_json::from_str(&files::read(&root.join("kit.json"))?)?;
        if !filename(&manifest.name)
            || manifest.revision == 0
            || !(1..=32).contains(&manifest.actors.len())
        {
            return Err(invalid(
                "Supply a kit name, positive revision and 1–32 actors",
            ));
        }
        let mut scripts = BTreeMap::new();
        let mut names = BTreeSet::new();
        for name in &manifest.actors {
            if !filename(name) || !names.insert(name.to_ascii_lowercase()) {
                return Err(invalid("Invalid or duplicate actor name"));
            }
            let text = files::read(&root.join(format!("{name}.xr")))?;
            let linked = link(&text, |path| files::read(&root.join(path)))
                .map_err(|e| io::Error::other(format!("{name}.xr: {e}")))?;
            scripts.insert(name.clone(), linked);
        }
        let kit = Self { manifest, scripts };
        kit.install_resources(&mut GameSettings::default(), &SceneCatalog::default())?;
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
