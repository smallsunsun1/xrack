use super::{
    ComponentData, GameSettings, LocalPlayers, Registry, SceneCatalog, SceneStack, check_portable,
    invalid, key,
};
use crate::{
    activity::{BindingConflict, Facts, InputActions},
    combat::{Attributes, Vitals},
    inventory::{Inventory, Item},
    map::ObjectLayer,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, sync::Arc};
use xrack_ecs::World;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Purchase {
    /// Stable project key used by gameplay packages and HUDs. Saves use the numeric ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub item: u32,
    pub currency: String,
    pub price: i64,
    #[serde(default = "one")]
    pub limit: u32,
    #[serde(default)]
    pub slot: u32,
    #[serde(default)]
    pub power: u32,
    #[serde(default)]
    pub armor: u32,
}
fn one() -> u32 {
    1
}
impl Purchase {
    pub(super) fn valid(&self, c: &GameSettings) -> bool {
        self.item != 0
            && self.price >= 0
            && self.limit > 0
            && c.globals.contains_key(&self.currency)
    }
    /// Use the same item definition for inventory, shop and loot tables.
    pub fn definition(&self) -> Item {
        Item {
            id: self.item,
            slot: self.slot,
            limit: self.limit,
            power: self.power,
            armor: self.armor,
        }
    }
    pub fn purchase(&self, purse: &mut Facts, bag: &mut Inventory) -> io::Result<()> {
        if self.price < 0 || purse.value(&self.currency) < self.price {
            return Err(invalid("Insufficient funds"));
        }
        let item = self.definition();
        let balance = purse.value(&self.currency) - self.price;
        bag.grant(item, 1)
            .map_err(|_| invalid("Item does not fit in this inventory"))?;
        purse.set(&self.currency, balance);
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    #[serde(default)]
    components: ComponentData,
    #[serde(default)]
    vitals: Option<[u32; 2]>,
    #[serde(default)]
    bindings: BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    version: u32,
    pub route: SceneStack,
    values: BTreeMap<String, i64>,
    members: BTreeMap<String, Member>,
    settings: BTreeMap<String, i64>,
}
impl Progress {
    pub fn settings(&self) -> &BTreeMap<String, i64> {
        &self.settings
    }
    pub fn value(&self, key: &str) -> Option<i64> {
        self.values.get(key).copied()
    }
    pub fn setting(&self, key: &str) -> Option<i64> {
        self.settings.get(key).copied()
    }
    pub fn set_setting(&mut self, name: &str, value: i64) -> io::Result<()> {
        if !key(name) || self.settings.len() >= 256 && !self.settings.contains_key(name) {
            return Err(invalid("Invalid game setting"));
        }
        self.settings.insert(name.into(), value);
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct Campaign {
    pub config: Arc<GameSettings>,
    pub progress: Progress,
    pub controls: LocalPlayers,
}

impl Campaign {
    pub fn new(config: Arc<GameSettings>, scene: &str) -> Self {
        let progress = Progress {
            version: 1,
            route: SceneStack::new(scene),
            values: config.globals.clone(),
            members: BTreeMap::new(),
            settings: BTreeMap::new(),
        };
        Self {
            config,
            progress,
            controls: Default::default(),
        }
    }
    pub fn resume(
        config: Arc<GameSettings>,
        catalog: &SceneCatalog,
        mut progress: Progress,
    ) -> io::Result<Self> {
        config.validate(catalog)?;
        if progress.version != 1
            || !progress.route.valid(catalog)
            || progress.settings.len() > 256
            || progress.settings.keys().any(|name| !key(name))
            || progress
                .values
                .keys()
                .any(|key| !config.globals.contains_key(key))
        {
            return Err(invalid("Incompatible campaign state"));
        }
        for (id, member) in &progress.members {
            let seat = config
                .players
                .iter()
                .find(|p| &p.id == id)
                .ok_or_else(|| invalid("Missing local player"))?;
            if member.components.keys().any(|n| !seat.carry.contains(n))
                || member.vitals.is_some() && !seat.carry_vitals
                || member.bindings.len() > InputActions::MAX_ACTIONS
                || member
                    .bindings
                    .iter()
                    .any(|(k, v)| k.len() > 256 || v.len() > 256)
            {
                return Err(invalid("Incompatible player data"));
            }
        }
        for (name, value) in &config.globals {
            progress.values.entry(name.clone()).or_insert(*value);
        }
        Ok(Self {
            config,
            progress,
            controls: Default::default(),
        })
    }

    pub fn actor(&self, player: &str) -> Option<u32> {
        self.config.actor(player, &self.progress.route.current)
    }

    /// The world remains authoritative until a boundary (travel, fork, save).
    /// Menu scenes without an actor leave the previous inventory intact.
    pub fn capture(
        &self,
        w: &World,
        layer: &ObjectLayer,
        registry: &Registry,
    ) -> io::Result<Progress> {
        let mut snapshot = self.progress.clone();
        if let Some(facts) = w.resource::<Facts>() {
            for (name, value) in &mut snapshot.values {
                *value = facts.value(name);
            }
        }
        for player in &self.config.players {
            let Some(actor) = self.actor(&player.id) else {
                continue;
            };
            let e = layer
                .entity(actor)
                .filter(|&e| w.contains(e))
                .ok_or_else(|| invalid("Persistent player disappeared"))?;
            let item = snapshot.members.entry(player.id.clone()).or_default();
            for ty in &player.carry {
                let fields = registry
                    .inspect_live(w, e, ty)
                    .map_err(io::Error::other)?
                    .stored;
                item.components.insert(ty.clone(), fields);
            }
            check_portable(registry, &item.components)?;
            if player.carry_vitals {
                let v = w
                    .get::<Vitals>(e)
                    .ok_or_else(|| invalid("Player has no vitals"))?;
                item.vitals = Some([v.health, v.mana]);
            }
        }
        Ok(snapshot)
    }

    /// Apply portable state to a freshly constructed destination world.
    /// Resolve the new placement IDs first and reject foreign references.
    pub fn apply(&self, w: &mut World, layer: &ObjectLayer, registry: &Registry) -> io::Result<()> {
        let mut items = Vec::new();
        let mut controls = Vec::new();
        let mut health = Vec::new();
        for player in &self.config.players {
            let Some(actor) = self.actor(&player.id) else {
                continue;
            };
            let e = layer
                .entity(actor)
                .filter(|&e| w.contains(e))
                .ok_or_else(|| invalid("Missing destination player"))?;
            for ty in &player.carry {
                let fields = registry
                    .inspect_live(w, e, ty)
                    .map_err(io::Error::other)?
                    .stored;
                check_portable(registry, &[(ty.clone(), fields)].into())?;
            }
            if player.carry_vitals && (!w.has::<Attributes>(e) || !w.has::<Vitals>(e)) {
                return Err(invalid("Player requires combat attributes"));
            }
            let Some(item) = self.progress.members.get(&player.id) else {
                continue;
            };
            check_portable(registry, &item.components)?;
            if item.components.keys().any(|k| !player.carry.contains(k)) {
                return Err(invalid("Undeclared persistent component"));
            }
            items.push((e, &item.components));
            if let Some(v) = item.vitals {
                health.push((e, v));
            }
            if !item.bindings.is_empty()
                && let Some(table) = w.get::<InputActions>(e)
            {
                let mut actions = table.clone();
                for (name, key) in &item.bindings {
                    if actions.has_action(name) {
                        actions
                            .rebind_key(name, false, key, BindingConflict::Replace)
                            .map_err(invalid)?;
                    }
                }
                controls.push((e, actions));
            }
        }
        let mut facts = w.resource::<Facts>().cloned().unwrap_or_default();
        for (key, &v) in &self.progress.values {
            facts.set(key, v);
        }
        if facts.entries.len() > xrack_ecs::MAX_LIST_ITEMS {
            return Err(invalid("Campaign facts exceed the scene capacity"));
        }
        registry.apply_batch(w, items).map_err(io::Error::other)?;
        for (e, value) in controls {
            if let Some(c) = w.get_mut::<InputActions>(e) {
                *c = value;
            }
        }
        for (e, [hp, mp]) in health {
            if let Some(stats) = w.get::<Attributes>(e).cloned()
                && let Some(v) = w.get_mut::<Vitals>(e)
            {
                v.health = hp.min(stats.health);
                v.mana = mp.min(stats.mana);
            }
        }
        w.insert_resource(facts);
        Ok(())
    }
    pub fn bind_key(
        &mut self,
        w: &mut World,
        layer: &ObjectLayer,
        player: &str,
        action: &str,
        key: &str,
    ) -> io::Result<()> {
        let id = self
            .actor(player)
            .and_then(|i| layer.entity(i))
            .ok_or_else(|| invalid("Player unavailable"))?;
        let table = w
            .get_mut::<InputActions>(id)
            .ok_or_else(|| invalid("Player has no input map"))?;
        table
            .rebind_key(action, false, key, BindingConflict::Reject)
            .map_err(invalid)?;
        self.progress
            .members
            .entry(player.into())
            .or_default()
            .bindings
            .insert(action.into(), key.into());
        Ok(())
    }
}
