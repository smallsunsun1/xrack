//! Authored, opt-in state projection. Peers never receive a game checkpoint,
//! script text or fields outside the reflected synchronization policy.
use super::{Component, EntityRef, Placement, Reflect, Session, Spawned, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::{ComponentData, FieldEdit, FieldKind, Registry, World};
use xrack_game::{
    activity::InputActions,
    map::ObjectLayer,
    replication::{NetId, StateFrame},
};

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

/// A client can propose a value only against its own last observed revision.
/// The peer identity is assigned by the server, never supplied in the message.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FieldRequest {
    pub actor: u32,
    pub component: String,
    pub path: String,
    pub expected: String,
    pub value: String,
}

/// A complete remote input sample. A new sample replaces the previous one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PeerInput {
    pub actor: u32,
    #[serde(default)]
    pub held: Vec<String>,
    #[serde(default)]
    pub stick: [f64; 2],
}

fn field(
    world: &World,
    reg: &Registry,
    entity: xrack_ecs::Entity,
    rule: &SyncedField,
) -> io::Result<String> {
    if rule.component.starts_with("studio.")
        || matches!(
            rule.component.as_str(),
            "NetworkSync"
                | "ActorInputs"
                | "XRack"
                | "TreeSpawner"
                | "MotionSource"
                | "Groups"
                | "InputActions"
        )
        || rule.component.len() > 96
        || rule.path.len() > 128
    {
        return Err(invalid("Private component in network policy"));
    }
    let row = reg
        .inspect_live(world, entity, &rule.component)
        .map_err(io::Error::other)?;
    let (_, p, text) = row
        .iter()
        .find(|(path, _, _)| *path == rule.path)
        .ok_or_else(|| {
            io::Error::other(format!(
                "Unknown network field {}.{}",
                rule.component, rule.path
            ))
        })?;
    if !matches!(p.kind, FieldKind::Number | FieldKind::Toggle)
        || text.len() > 64
        || rule.owner_write && (p.read_only || crate::nodes::locked(&rule.component, &rule.path))
    {
        return Err(invalid(
            "Only approved numeric and boolean fields can cross a state channel",
        ));
    }
    Ok(text.into())
}

pub(super) fn validate(world: &World, reg: &Registry, layer: &ObjectLayer) -> io::Result<()> {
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
            field(world, reg, entity, f)?;
        }
    }
    Ok(())
}
impl Session {
    /// One peer-specific baseline or delta. An invisible ancestor suppresses
    /// its subtree. Unconfigured parents never leak their placement identity.
    pub fn project_state(&self, stream: u64, viewer: Option<u32>) -> io::Result<SceneFrame> {
        let world = &self.runtime.app.world;
        let mut hidden = BTreeSet::new();
        let mut ancestors = BTreeMap::new();
        let mut rows = vec![];
        for (key, _) in self.scene.hierarchy() {
            let parent = self.scene.scene.parent_id(key);
            if parent.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(key);
                continue;
            }
            let entity = self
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
                let value = field(world, &self.runtime_registry, entity, rule)?;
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
                    position: if sync.position {
                        self.position(key)
                    } else {
                        None
                    },
                    fields,
                },
            ));
        }
        SceneFrame::from_rows(stream, self.runtime.app.time().tick, rows)
    }
    /// Authorization, old value and reflected component validation precede
    /// the batch commit. A stale field rejects the whole client request.
    pub fn apply_peer_fields(&mut self, viewer: u32, edits: &[FieldRequest]) -> io::Result<()> {
        if edits.is_empty() || edits.len() > 32 || viewer == 0 || self.entity(viewer).is_none() {
            return Err(invalid("Invalid state update"));
        }
        let mut seen = BTreeSet::new();
        let mut patch = Vec::new();
        for change in edits {
            let (entity, owner) = self.authorized_actor(viewer, change.actor)?;
            let world = &self.runtime.app.world;
            let rule = owner
                .fields
                .iter()
                .find(|f| f.owner_write && f.component == change.component && f.path == change.path)
                .ok_or_else(|| invalid("Field is server controlled"))?;
            if !seen.insert((change.actor, &change.component, &change.path))
                || change.value.len() > 64
                || !self.editable(change.actor, &change.component, &change.path)
                || field(world, &self.runtime_registry, entity, rule)? != change.expected
            {
                return Err(invalid("Stale or protected network value"));
            }
            patch.push((
                entity,
                change.component.as_str(),
                FieldEdit::Set(&change.path, &change.value),
            ));
        }
        self.runtime_registry
            .patch_batch(&mut self.runtime.app.world, patch)
            .map_err(io::Error::other)?;
        Ok(())
    }

    fn authorized_actor(
        &self,
        viewer: u32,
        actor: u32,
    ) -> io::Result<(xrack_ecs::Entity, &NetworkSync)> {
        let entity = self.entity(actor).ok_or_else(|| invalid("Unknown actor"))?;
        let world = &self.runtime.app.world;
        let owner = world
            .get::<NetworkSync>(entity)
            .filter(|n| n.owner.id() == Some(viewer) && self.entity(viewer).is_some())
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

    pub fn apply_peer_input(
        &mut self,
        viewer: u32,
        sample: &PeerInput,
    ) -> io::Result<xrack_ecs::Entity> {
        if self.is_replaying() || self.runtime.app.paused() {
            return Err(invalid(
                "Remote controls are unavailable during replay or pause",
            ));
        }
        let (id, owner) = self.authorized_actor(viewer, sample.actor)?;
        let mut input = self
            .runtime
            .app
            .world
            .get::<InputActions>(id)
            .cloned()
            .ok_or_else(|| invalid("Missing input actions"))?;
        if owner.owner_actions.is_empty()
            || !input.remote(&owner.owner_actions, &sample.held, sample.stick)
        {
            return Err(invalid("Invalid or unauthorized remote input"));
        }
        self.runtime
            .app
            .world
            .insert(id, input)
            .map_err(|_| invalid("Input target detached"))?;
        Ok(id)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn peer_input_active(
        &self,
        viewer: u32,
        actor: u32,
        entity: xrack_ecs::Entity,
    ) -> bool {
        self.authorized_actor(viewer, actor)
            .is_ok_and(|(e, sync)| e == entity && !sync.owner_actions.is_empty())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn release_peer_input(&mut self, entity: xrack_ecs::Entity) {
        if let Some(input) = self.runtime.app.world.get_mut::<InputActions>(entity) {
            input.release_remote();
        }
    }

    pub fn network_owners(&self) -> Vec<u32> {
        let world = &self.runtime.app.world;
        let mut keys = BTreeSet::new();
        for (_, n) in world.query::<NetworkSync>() {
            keys.extend(n.owner.id());
            keys.extend(n.viewers.iter().filter_map(|v| v.id()));
        }
        keys.into_iter()
            .filter(|&k| {
                self.entity(k)
                    .is_some_and(|e| world.has::<Placement>(e) && !world.has::<Spawned>(e))
            })
            .collect()
    }
}
