//! Studio keeps a package once, then links any number of placements to it.
//! Resolve the dependency graph and validate every scene in a private export.
//! The source project and the previous lock survive a rejected upgrade.
use super::{Editor, GameProfile, invalid};
use crate::{logic::kit::Kit, play::TreeSpawner};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};
use xrack_ecs::{ComponentData, EntityRef, Inspection, Registry};
use xrack_game::{campaign::GameSettings, map::WorldMap, scenes::SceneCatalog};

const LOCK: &str = "kits.lock.json";
const MAX_LOCK: usize = 4 << 20;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mount {
    level: String,
    placement: u32,
    actor: String,
    prototype: Option<u32>,
    // Only touched components participate in conflict checks.
    original: ComponentData,
    applied: ComponentData,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    kit: Kit,
    mounts: Vec<Mount>,
    additions: GameSettings,
}
type Installed = BTreeMap<String, Receipt>;

pub struct KitInstall<'a> {
    pub level: &'a str,
    pub placement: u32,
    pub actor: &'a str,
    pub prototype: Option<u32>,
    pub upgrade: bool,
}

fn order(packages: &Installed) -> io::Result<Vec<String>> {
    let mut ready = BTreeSet::new();
    let mut names = Vec::new();
    while ready.len() < packages.len() {
        let before = ready.len();
        for (name, entry) in packages {
            if ready.contains(name) {
                continue;
            }
            let mut available = true;
            for (dep, min) in entry.kit.requires() {
                if packages.get(dep).is_none_or(|p| p.kit.revision() < *min) {
                    return Err(io::Error::other(format!(
                        "{name} requires {dep} revision {min} or later"
                    )));
                }
                available &= ready.contains(dep);
            }
            if available {
                ready.insert(name.clone());
                names.push(name.clone());
            }
        }
        if ready.len() == before {
            return Err(invalid("Cyclic kit dependency"));
        }
    }
    Ok(names)
}
fn read_lock(root: &Path) -> io::Result<Installed> {
    let path = root.join(LOCK);
    if !path.try_exists()? {
        return Ok(Default::default());
    }
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > MAX_LOCK as u64 {
        return Err(invalid("Invalid kit lock"));
    }
    let packages: Installed = serde_json::from_slice(&fs::read(path)?)?;
    for (name, item) in &packages {
        if item.kit.name() != name {
            return Err(invalid("Invalid installed kit identity"));
        }
        item.kit.validate_source()?;
    }
    Ok(packages)
}

fn detach(settings: &mut GameSettings, old: &GameSettings) -> io::Result<()> {
    for (k, v) in &old.resources {
        if settings.resources.remove(k).as_ref() != Some(v) {
            return Err(io::Error::other(format!("Local edit to resource {k}")));
        }
    }
    for offer in &old.shop {
        let slot = settings
            .shop
            .iter()
            .position(|p| p == offer)
            .ok_or_else(|| invalid("Locally modified kit offer"))?;
        settings.shop.remove(slot);
    }
    for (name, value) in &old.globals {
        if settings.globals.remove(name) != Some(*value) {
            return Err(io::Error::other(format!("Local edit to global {name}")));
        }
    }
    Ok(())
}

fn link(
    packages: &mut Installed,
    settings: &mut GameSettings,
    catalog: &SceneCatalog,
) -> io::Result<()> {
    for entry in packages.values_mut() {
        detach(settings, &entry.additions)?;
        entry.additions = GameSettings::default();
    }
    for name in order(packages)? {
        let entry = packages
            .get_mut(&name)
            .ok_or_else(|| invalid("Unknown kit"))?;
        let resources = entry.kit.linked_catalog(&settings.resources)?;
        for (k, v) in resources {
            if !settings.resources.contains_key(&k) {
                entry.additions.resources.insert(k.clone(), v.clone());
                settings.resources.insert(k, v);
            }
        }
        for (key, value) in entry.kit.globals() {
            match settings.globals.insert(key.clone(), *value) {
                Some(prev) if prev != *value => {
                    return Err(io::Error::other(format!("Conflicting global {key}")));
                }
                None => {
                    entry.additions.globals.insert(key.clone(), *value);
                }
                _ => {}
            }
        }
        for offer in entry.kit.shop() {
            if offer.key.is_none() {
                return Err(invalid("Kit offers require a resource key"));
            }
            if !settings.shop.contains(offer) {
                settings.shop.push(offer.clone());
                entry.additions.shop.push(offer.clone());
            }
        }
    }
    settings.validate(catalog)
}

impl Mount {
    fn apply(
        &mut self,
        kit: &Kit,
        map: &mut WorldMap,
        registry: &Registry,
        settings: &GameSettings,
    ) -> io::Result<()> {
        let mut data = map
            .scene
            .components(self.placement)
            .cloned()
            .unwrap_or_default();
        for (key, expected) in &self.applied {
            if data.remove(key).as_ref() != Some(expected) {
                return Err(io::Error::other(format!(
                    "Locally modified {key} on {} #{}",
                    self.level, self.placement
                )));
            }
        }
        data.extend(self.original.clone());
        let base = data.clone();
        if let Some(prototype) = self.prototype {
            if prototype == self.placement || prototype == 0 {
                return Err(invalid("Invalid spawn prototype"));
            }
            let spawner = Inspection::collect(&TreeSpawner::new(prototype)).stored;
            if data
                .insert("TreeSpawner".into(), spawner.clone())
                .is_some_and(|old| old != spawner)
            {
                return Err(invalid("Existing spawner uses another prototype"));
            }
        }
        map.set_components(self.placement, data)?;
        kit.attach_linked(
            &self.actor,
            EntityRef::new(self.placement),
            map,
            registry,
            &settings.resources,
        )?;
        let after = map
            .scene
            .components(self.placement)
            .ok_or_else(|| invalid("Missing attached actor"))?;
        self.applied = after
            .iter()
            .filter(|(k, v)| base.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.original = base
            .into_iter()
            .filter(|(k, _)| self.applied.contains_key(k))
            .collect();
        Ok(())
    }
}

fn publish(
    root: &Path,
    output: &Path,
    profile: GameProfile,
    mut packages: Installed,
) -> io::Result<()> {
    if output.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if parent.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(invalid("Export outside the source project"));
    }
    let stage = tempfile::tempdir_in(parent)?;
    let candidate = stage.path().join("project");
    let editor = Editor::project_levels(root, profile.clone(), false)?;
    editor.export(&candidate)?;
    let catalog = SceneCatalog::decode(&fs::read(candidate.join("scenes.json"))?)?;
    let settings_path = candidate.join("play.json");
    let mut settings = if settings_path.try_exists()? {
        GameSettings::decode(&fs::read(&settings_path)?, &catalog)?
    } else {
        GameSettings::default()
    };
    link(&mut packages, &mut settings, &catalog)?;
    let mut scenes = BTreeMap::new();
    let mut assigned = BTreeSet::new();
    for receipt in packages.values_mut() {
        for mount in &mut receipt.mounts {
            if !assigned.insert((mount.level.clone(), mount.placement)) {
                return Err(invalid("Duplicate kit placement"));
            }
            let index = catalog
                .names()
                .iter()
                .position(|n| n == &mount.level)
                .ok_or_else(|| invalid("Unknown kit scene"))?;
            let file = candidate.join(catalog.file(index)?);
            let map = match scenes.entry(file) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    let map = WorldMap::from_scene(&fs::read(v.key())?)?;
                    v.insert(map)
                }
                std::collections::btree_map::Entry::Occupied(o) => o.into_mut(),
            };
            mount.apply(&receipt.kit, map, editor.inspector.registry(), &settings)?;
        }
    }
    let lock = serde_json::to_vec(&packages)?;
    let bytes = serde_json::to_vec(&settings)?;
    if lock.len() > MAX_LOCK || bytes.len() > GameSettings::MAX_BYTES {
        return Err(invalid("Installed kit metadata too large"));
    }
    fs::write(candidate.join(LOCK), lock)?;
    fs::write(settings_path, bytes)?;
    for (file, map) in scenes {
        fs::write(file, map.to_scene()?)?;
    }
    super::check_project_with_profile(&candidate, 3, profile)?;
    fs::rename(candidate, output)
}

fn register(packages: &mut Installed, kit: &Kit, upgrade: bool) -> io::Result<()> {
    match packages.get_mut(kit.name()) {
        None if !upgrade => {
            packages.insert(
                kit.name().into(),
                Receipt {
                    kit: kit.clone(),
                    mounts: Vec::new(),
                    additions: Default::default(),
                },
            );
        }
        Some(existing) if upgrade && kit.revision() > existing.kit.revision() => {
            existing.kit = kit.clone()
        }
        _ => {
            return Err(invalid(
                "Install a new kit, bind an existing one or upgrade to a newer revision",
            ));
        }
    }
    Ok(())
}

/// Install or upgrade a package without requiring an instance.
pub fn install_kit(
    kit: &Kit,
    root: &Path,
    output: &Path,
    profile: GameProfile,
    upgrade: bool,
) -> io::Result<()> {
    let mut packages = read_lock(root)?;
    register(&mut packages, kit, upgrade)?;
    publish(root, output, profile, packages)
}
impl KitInstall<'_> {
    fn mount(&self, entry: &mut Receipt) -> io::Result<()> {
        if !entry.kit.actors().contains_key(self.actor) {
            return Err(invalid("Unknown kit actor"));
        }
        entry.mounts.push(Mount {
            level: self.level.into(),
            actor: self.actor.into(),
            placement: self.placement,
            prototype: self.prototype,
            original: Default::default(),
            applied: Default::default(),
        });
        Ok(())
    }
    pub fn bind(
        &self,
        name: &str,
        root: &Path,
        output: &Path,
        profile: GameProfile,
    ) -> io::Result<()> {
        let mut packages = read_lock(root)?;
        let entry = packages
            .get_mut(name)
            .ok_or_else(|| invalid("Install the kit before binding its actor"))?;
        self.mount(entry)?;
        publish(root, output, profile, packages)
    }
    pub fn publish(
        &self,
        kit: &Kit,
        root: &Path,
        output: &Path,
        profile: GameProfile,
    ) -> io::Result<()> {
        let mut packages = read_lock(root)?;
        if let Some(old) = packages.get(kit.name())
            && !self.upgrade
        {
            if serde_json::to_vec(&old.kit)? != serde_json::to_vec(kit)? {
                return Err(invalid("Installed kit differs, use --upgrade first"));
            }
        } else {
            register(&mut packages, kit, self.upgrade)?;
        }
        let entry = packages
            .get_mut(kit.name())
            .ok_or_else(|| invalid("Missing kit"))?;
        if self.upgrade {
            if !entry.mounts.iter().any(|m| {
                m.level == self.level
                    && m.actor == self.actor
                    && m.placement == self.placement
                    && self.prototype.is_none_or(|id| m.prototype == Some(id))
            }) {
                return Err(invalid("Upgrade must target an existing binding"));
            }
        } else {
            self.mount(entry)?;
        }
        publish(root, output, profile, packages)
    }
}
