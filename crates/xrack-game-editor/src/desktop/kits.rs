//! Installation is a project fork. Never edit the source or overwrite a
//! destination. The lock file belongs to authoring, not to player saves.
use super::{Editor, GameProfile, invalid};
use crate::{
    logic::{self, kit::Kit},
    play::TreeSpawner,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};
use xrack_ecs::{EntityRef, Inspection};
use xrack_game::{campaign::GameSettings, map::WorldMap, scenes::SceneCatalog};
const LOCK: &str = "kits.lock.json";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    revision: u32,
    requires: BTreeMap<String, u32>,
    level: String,
    placement: u32,
    actor: String,
    source: String,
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

fn check_dependencies(packages: &Installed) -> io::Result<()> {
    let mut ready = std::collections::BTreeSet::new();
    while ready.len() < packages.len() {
        let before = ready.len();
        for (name, p) in packages {
            let mut available = true;
            for (dep, minimum) in &p.requires {
                if packages
                    .get(dep)
                    .is_none_or(|other| other.revision < *minimum)
                {
                    return Err(io::Error::other(format!(
                        "{name} requires {dep} revision {minimum} or later"
                    )));
                }
                available &= ready.contains(dep);
            }
            if available {
                ready.insert(name.clone());
            }
        }
        if ready.len() == before {
            return Err(invalid("Cyclic kit dependency"));
        }
    }
    Ok(())
}

fn replace_resources(settings: &mut GameSettings, old: &GameSettings) -> io::Result<()> {
    for (key, value) in &old.resources {
        if settings.resources.remove(key).as_ref() != Some(value) {
            return Err(invalid("Locally modified kit resource"));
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
    for (name, amount) in &old.globals {
        if settings.globals.remove(name) != Some(*amount) {
            return Err(invalid("Locally modified kit default"));
        }
    }
    Ok(())
}
impl KitInstall<'_> {
    pub fn publish(
        &self,
        kit: &Kit,
        root: &Path,
        output: &Path,
        profile: GameProfile,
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
        let lock = root.join(LOCK);
        let mut installed: Installed = if lock.try_exists()? {
            let meta = lock.symlink_metadata()?;
            if !meta.is_file() || meta.len() > 4 << 20 {
                return Err(invalid("Invalid kit lock"));
            }
            serde_json::from_slice(&fs::read(lock)?)?
        } else {
            Default::default()
        };
        let stage = tempfile::tempdir_in(parent)?;
        let candidate = stage.path().join("project");
        let editor = Editor::project_levels(root, profile.clone(), false)?;
        editor.export(&candidate)?;
        let catalog = SceneCatalog::decode(&fs::read(candidate.join("scenes.json"))?)?;
        let index = catalog
            .names()
            .iter()
            .position(|n| n == self.level)
            .ok_or_else(|| invalid("Unknown kit scene"))?;
        let file = candidate.join(catalog.file(index)?);
        let mut map = WorldMap::from_scene(&fs::read(&file)?)?;
        let settings_path = candidate.join("play.json");
        let mut settings = if settings_path.try_exists()? {
            GameSettings::decode(&fs::read(&settings_path)?, &catalog)?
        } else {
            GameSettings::default()
        };
        let mut data = map
            .scene
            .components(self.placement)
            .cloned()
            .unwrap_or_default();
        let prior = installed.remove(kit.name());
        if self.upgrade != prior.is_some() {
            return Err(invalid(
                "Check whether this kit is installed and use --upgrade only for an existing kit",
            ));
        }
        if let Some(old) = prior {
            if old.level != self.level
                || old.actor != self.actor
                || old.placement != self.placement
                || old.revision >= kit.revision()
            {
                return Err(invalid(
                    "Upgrade must target the installed actor with a newer revision",
                ));
            }
            let current =
                crate::play::read::<logic::ActorSource>(&map, self.placement, logic::NAME)
                    .ok_or_else(|| invalid("Installed actor missing"))?;
            if current.source != old.source
                || !current.shared.is_empty()
                || !current.blueprint.is_empty()
                || !current.parameters.is_empty()
            {
                return Err(invalid("Locally modified actor"));
            }
            data.remove(logic::NAME);
            replace_resources(&mut settings, &old.additions)?;
        }
        if let Some(prototype) = self.prototype {
            if prototype == self.placement || prototype == 0 {
                return Err(invalid("Invalid spawn prototype"));
            }
            let spawner = Inspection::collect(&TreeSpawner::new(prototype)).stored;
            if data
                .insert("TreeSpawner".into(), spawner.clone())
                .is_some_and(|existing| existing != spawner)
            {
                return Err(invalid("Existing spawner uses another prototype"));
            }
        }
        map.set_components(self.placement, data)?;
        kit.attach(
            self.actor,
            EntityRef::new(self.placement),
            &mut map,
            editor.inspector.registry(),
        )?;
        let mut additions = GameSettings::default();
        kit.install_resources(&mut additions, &catalog)?;
        if additions
            .globals
            .iter()
            .any(|(k, v)| settings.globals.get(k).is_some_and(|old| old != v))
        {
            return Err(invalid("Conflicting kit default"));
        }
        additions
            .globals
            .retain(|name, _| !settings.globals.contains_key(name));
        // An identical project-owned offer may be shared without taking ownership.
        additions
            .shop
            .retain(|entry| !settings.shop.contains(entry));
        for offer in &settings.shop {
            if additions
                .shop
                .iter()
                .any(|p| p.item == offer.item || p.key == offer.key)
            {
                return Err(invalid("Kit conflicts with an existing offer"));
            }
        }
        for (k, v) in &additions.resources {
            if settings.resources.insert(k.clone(), v.clone()).is_some() {
                return Err(invalid("Duplicate resource key"));
            }
        }
        settings.globals.extend(additions.globals.clone());
        settings.shop.extend(additions.shop.clone());
        settings.validate(&catalog)?;
        installed.insert(
            kit.name().to_owned(),
            Receipt {
                level: self.level.into(),
                placement: self.placement,
                actor: self.actor.into(),
                source: kit.actors()[self.actor].clone(),
                revision: kit.revision(),
                requires: kit.requires().clone(),
                additions,
            },
        );
        check_dependencies(&installed)?;
        let lock_data = serde_json::to_vec_pretty(&installed)?;
        if lock_data.len() > 4 << 20 {
            return Err(invalid("Kit lock too large"));
        }
        fs::write(candidate.join(LOCK), lock_data)?;
        fs::write(&settings_path, serde_json::to_vec(&settings)?)?;
        fs::write(&file, map.to_scene()?)?;
        super::check_project_with_profile(&candidate, 3, profile)?;
        fs::rename(candidate, output)
    }
}
