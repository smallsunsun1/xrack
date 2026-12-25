//! Project-level player identities, persistent state and named scene travel.
//! Save only the declared fields. Device and entity handles belong to a live world.
pub mod catalog;
mod controls;
pub mod overrides;
mod progress;
mod travel;
use crate::scenes::SceneCatalog;
pub use controls::{LocalPlayers, Seat, Split, Viewport};
pub use progress::{Campaign, Progress, Purchase};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
pub use travel::{Destination, Phase, SceneStack, Transition};
use xrack_ecs::{ComponentData, FieldKind, Registry};
#[cfg(test)]
mod tests;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn key(name: &str) -> bool {
    (1..=96).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}
fn unique(values: &[String]) -> bool {
    values.iter().all(|s| key(s)) && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

/// Optional play.json. Scene lookup is by catalog name even after reordering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameSettings {
    pub version: u32,
    /// Stable name of the per-user save directory on desktop installations.
    #[serde(default)]
    pub save_id: Option<String>,
    #[serde(default)]
    pub players: Vec<Seat>,
    /// Facts to carry across levels and their initial values. Keys belong to the game.
    #[serde(default)]
    pub globals: BTreeMap<String, i64>,
    /// Optional URIs are resolved against the project directory by the host.
    #[serde(default)]
    pub hud: Option<String>,
    #[serde(default)]
    pub views: Split,
    #[serde(default)]
    pub fade_ms: u32,
    #[serde(default)]
    pub shop: Vec<Purchase>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resources: catalog::Catalog,
}
impl Default for GameSettings {
    fn default() -> Self {
        Self {
            version: 1,
            save_id: None,
            players: Vec::new(),
            globals: BTreeMap::new(),
            hud: None,
            views: Split::Shared,
            fade_ms: 0,
            shop: Vec::new(),
            resources: Default::default(),
        }
    }
}
impl GameSettings {
    pub const MAX_BYTES: usize = 64 * 1024;
    pub fn offer(&self, name: &str) -> io::Result<&Purchase> {
        self.shop
            .iter()
            .find(|entry| entry.key.as_deref() == Some(name))
            .ok_or_else(|| invalid("Unknown shop resource key"))
    }
    pub fn decode(bytes: &[u8], catalog: &SceneCatalog) -> io::Result<Self> {
        if bytes.len() > Self::MAX_BYTES {
            return Err(invalid("Gameplay settings exceed 64 KiB"));
        }
        let result: Self = serde_json::from_slice(bytes)?;
        result.validate(catalog)?;
        Ok(result)
    }
    pub fn validate(&self, catalog: &SceneCatalog) -> io::Result<()> {
        if self.version != 1
            || self
                .save_id
                .as_ref()
                .is_some_and(|id| !key(id) || id.starts_with('.') || id.ends_with('.'))
            || self.fade_ms > 10000
            || self.globals.len() > xrack_ecs::MAX_LIST_ITEMS
            || self.globals.keys().any(|k| !key(k))
            || self.players.len() > 4
            || self.shop.len() > xrack_ecs::MAX_LIST_ITEMS
        {
            return Err(invalid("Invalid project gameplay settings"));
        }
        let mut slots = BTreeSet::new();
        let mut actors = BTreeSet::new();
        for player in &self.players {
            if !key(&player.id)
                || !slots.insert(&player.id)
                || player.actors.is_empty()
                || player.carry.len() > xrack_ecs::MAX_LIST_ITEMS
                || !unique(&player.carry)
                || player.actors.iter().any(|(level, &id)| {
                    id == 0 || !catalog.names().contains(level) || !actors.insert((level, id))
                })
            {
                return Err(invalid(
                    "Use unique local players, scene placements and carried components",
                ));
            }
        }
        if self.players.iter().filter(|s| s.keyboard).count() > 1
            || self.players.iter().filter(|s| s.touch).count() > 1
        {
            return Err(invalid("Each local input device needs a single owner"));
        }
        catalog::validate(&self.resources)?;
        // Namespaces distinguish resource keys. Live stacks and saves identify
        // an item by its numeric ID, including items purchased from the shop.
        let mut definitions = BTreeMap::new();
        for item in self
            .resources
            .values()
            .filter_map(catalog::inventory_item)
            .chain(self.shop.iter().map(Purchase::definition))
        {
            if definitions
                .get(&item.id)
                .is_some_and(|prior| prior != &item)
            {
                return Err(io::Error::other(format!(
                    "Conflicting inventory item ID {}",
                    item.id
                )));
            }
            definitions.insert(item.id, item);
        }
        let mut items = BTreeSet::new();
        let mut names = BTreeSet::new();
        for p in &self.shop {
            if let Some(name) = &p.key
                && (!key(name) || !names.insert(name))
            {
                return Err(invalid("Invalid or duplicate shop resource key"));
            }
            if !items.insert(p.item) || !p.valid(self) {
                return Err(invalid("Invalid item, price or currency in shop"));
            }
        }
        Ok(())
    }
    pub fn actor(&self, player: &str, scene: &str) -> Option<u32> {
        self.players
            .iter()
            .find(|s| s.id == player)?
            .actors
            .get(scene)
            .copied()
    }
}

/// No scene-local actor references may escape in portable player data.
fn check_portable(registry: &Registry, data: &ComponentData) -> io::Result<()> {
    for (name, fields) in data {
        let schema = registry
            .inspect_fields(name, Some(fields), None)
            .map_err(io::Error::other)?;
        if schema.iter().any(|(_, p, _)| p.kind == FieldKind::Entity) {
            return Err(invalid(
                "A carried component cannot reference a scene placement",
            ));
        }
        if name == "Inventory" {
            use xrack_ecs::Reflect;
            let inv = crate::inventory::Inventory::from_fields(fields).map_err(io::Error::other)?;
            inv.validate()
                .map_err(|_| invalid("Invalid carried inventory"))?;
        }
        if name == "QuestLog" {
            use xrack_ecs::Reflect;
            let log = crate::objectives::QuestLog::from_fields(fields).map_err(io::Error::other)?;
            if !log.valid() {
                return Err(invalid("Invalid carried quest progress"));
            }
        }
    }
    Ok(())
}
