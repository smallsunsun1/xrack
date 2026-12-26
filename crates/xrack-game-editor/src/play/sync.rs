//! Authorize reflected fields against the host's script and inspection policy.
use super::{Session, invalid};
pub use network::{ActorReplica, Audience, NetworkSync, PoseHistory, SceneFrame, SyncedField};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io};
use xrack_ecs::{FieldEdit, FieldKind, Registry, World};
use xrack_game::{activity::InputActions, play::sync as network};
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

pub(super) fn validate_fields(world: &World, reg: &Registry) -> io::Result<()> {
    for (entity, policy) in world.query::<NetworkSync>() {
        for rule in &policy.fields {
            field(world, reg, entity, rule)?;
        }
    }
    Ok(())
}
impl Session {
    pub fn project_state(&self, stream: u64, viewer: Option<u32>) -> io::Result<SceneFrame> {
        let world = &self.runtime.app.world;
        network::project_state(
            world,
            &self.scene,
            &self.layer,
            stream,
            self.runtime.app.time().tick,
            viewer,
            |e, rule| field(world, &self.runtime_registry, e, rule),
            |id| self.position(id),
        )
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
        network::authorized_actor(&self.runtime.app.world, &self.layer, viewer, actor)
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
        network::network_owners(&self.runtime.app.world, &self.layer)
    }
}
