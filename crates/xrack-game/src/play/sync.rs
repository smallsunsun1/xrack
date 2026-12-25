//! Replication membership, ancestor visibility and stable scene IDs.
//! Hosts still decide which reflected values may cross their transport.
use super::{
    Component, EntityRef, ObjectLayer, Placement, Reflect, Spawned, World, WorldMap, invalid,
};
use crate::{
    activity::InputActions,
    replication::{NetId, StateFrame},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::ComponentData;
#[derive(Default, Clone, Copy, PartialEq, Eq, Reflect)]
pub enum Audience {
    #[default]
    Everyone,
    Owner,
    Selected,
}

#[derive(Default, Clone, Reflect)]
pub struct SyncedField {
    pub component: String,
    pub path: String,
    #[inspect(label = "Allow owner input")]
    pub owner_write: bool,
}

#[derive(Component, Default, Clone, Reflect)]
pub struct NetworkSync {
    #[inspect(label = "Controlling player")]
    pub owner: EntityRef,
    #[inspect(label = "Visible to")]
    pub audience: Audience,
    pub viewers: Vec<EntityRef>,
    #[inspect(label = "Replicate spawned copies")]
    pub spawn: bool,
    #[inspect(label = "Include position")]
    pub position: bool,
    pub fields: Vec<SyncedField>,
    /// Empty by default. The stick also requires the corresponding
    /// directional actions to be listed here.
    #[inspect(label = "Remote action")]
    pub owner_actions: Vec<String>,
}
impl NetworkSync {
    fn visible(&self, viewer: Option<u32>) -> bool {
        let owner = viewer.is_some() && self.owner.id() == viewer;
        match self.audience {
            Audience::Everyone => true,
            Audience::Owner => owner,
            Audience::Selected => {
                owner || viewer.is_some() && self.viewers.iter().any(|v| v.id() == viewer)
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Component)]
#[serde(deny_unknown_fields)]
pub struct ActorReplica {
    pub prototype: Option<u32>,
    pub position: Option<[f64; 3]>,
    pub fields: ComponentData,
}
pub type SceneFrame = StateFrame<ActorReplica>;

pub fn validate(world: &World, layer: &ObjectLayer) -> io::Result<()> {
    for (entity, sync) in world.query::<NetworkSync>() {
        let mut names = BTreeSet::new();
        if (sync.audience == Audience::Owner
            || !sync.owner_actions.is_empty()
            || sync.fields.iter().any(|f| f.owner_write))
            && sync.owner.id().is_none()
        {
            return Err(invalid("Select a controlling player for owner-only fields"));
        }
        if !sync.owner_actions.is_empty() {
            let input = world
                .get::<InputActions>(entity)
                .ok_or_else(|| invalid("Remote actions require InputActions"))?;
            let mut unique = BTreeSet::new();
            if sync
                .owner_actions
                .iter()
                .any(|action| !input.has_action(action) || !unique.insert(action))
            {
                return Err(invalid("Unknown or duplicate remote action"));
            }
        }
        let mut viewers = BTreeSet::new();
        for key in sync
            .owner
            .id()
            .into_iter()
            .chain(sync.viewers.iter().map(|r| r.id().unwrap_or_default()))
        {
            if layer.entity(key).is_none() || !viewers.insert(key) {
                return Err(invalid("Unknown or duplicate viewer"));
            }
        }
        for f in &sync.fields {
            if !names.insert((&f.component, &f.path)) {
                return Err(invalid("Duplicate field in network policy"));
            }
        }
    }
    Ok(())
}
/// One peer-specific baseline or delta. An invisible ancestor suppresses
/// its subtree. Unconfigured parents never leak their placement identity.
pub fn project_state(
    world: &World,
    map: &WorldMap,
    layer: &ObjectLayer,
    stream: u64,
    tick: u64,
    viewer: Option<u32>,
    mut read: impl FnMut(xrack_ecs::Entity, &SyncedField) -> io::Result<String>,
    position: impl Fn(u32) -> Option<[f64; 3]>,
) -> io::Result<SceneFrame> {
    let mut hidden = BTreeSet::new();
    let mut ancestors = BTreeMap::new();
    let mut rows = vec![];
    for (key, _) in map.hierarchy() {
        let parent = map.scene.parent_id(key);
        if parent.is_some_and(|p| hidden.contains(&p)) {
            hidden.insert(key);
            continue;
        }
        let entity = layer
            .entity(key)
            .ok_or_else(|| invalid("Missing network placement"))?;
        let ancestor = parent.and_then(|p| ancestors.get(&p).copied());
        let Some(sync) = world.get::<NetworkSync>(entity) else {
            if let Some(id) = ancestor {
                ancestors.insert(key, id);
            }
            continue;
        };
        let spawn = world.get::<Spawned>(entity);
        if !sync.visible(viewer) || spawn.is_some() && !sync.spawn {
            hidden.insert(key);
            continue;
        }
        let mut fields = ComponentData::new();
        for rule in &sync.fields {
            let value = read(entity, rule)?;
            fields
                .entry(rule.component.clone())
                .or_default()
                .insert(rule.path.clone(), value);
        }
        let id = NetId(key.into());
        ancestors.insert(key, id);
        rows.push((
            id,
            ancestor,
            ActorReplica {
                prototype: spawn.map(|s| s.prototype),
                position: if sync.position { position(key) } else { None },
                fields,
            },
        ));
    }
    SceneFrame::from_rows(stream, tick, rows)
}
pub fn authorized_actor<'a>(
    world: &'a World,
    layer: &ObjectLayer,
    viewer: u32,
    actor: u32,
) -> io::Result<(xrack_ecs::Entity, &'a NetworkSync)> {
    let entity = layer
        .entity(actor)
        .ok_or_else(|| invalid("Unknown actor"))?;

    let owner = world
        .get::<NetworkSync>(entity)
        .filter(|n| n.owner.id() == Some(viewer) && layer.entity(viewer).is_some())
        .ok_or_else(|| invalid("Owner access required"))?;
    let mut cursor = Some(entity);
    while let Some(id) = cursor {
        if let Some(policy) = world.get::<NetworkSync>(id)
            && (!policy.visible(Some(viewer)) || world.has::<Spawned>(id) && !policy.spawn)
        {
            return Err(invalid("Hidden network actor"));
        }
        cursor = world.parent(id);
    }
    Ok((entity, owner))
}

pub fn network_owners(world: &World, layer: &ObjectLayer) -> Vec<u32> {
    let mut keys = BTreeSet::new();
    for (_, n) in world.query::<NetworkSync>() {
        keys.extend(n.owner.id());
        keys.extend(n.viewers.iter().filter_map(|v| v.id()));
    }
    keys.into_iter()
        .filter(|&k| {
            layer
                .entity(k)
                .is_some_and(|e| world.has::<Placement>(e) && !world.has::<Spawned>(e))
        })
        .collect()
}
