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

#[derive(Clone, Copy)]
struct Pose {
    parent: Option<NetId>,
    prototype: Option<u32>,
    from: [f64; 3],
    to: [f64; 3],
}

/// Render positions only. Retain neither fields nor positions of actors that
/// leave the latest visibility set. Never write samples back into the ECS.
#[derive(Default)]
pub struct PoseHistory {
    stream: u64,
    interval: [u64; 2],
    poses: BTreeMap<NetId, Pose>,
}
impl PoseHistory {
    pub fn observe(&mut self, frame: &SceneFrame) {
        let continuous = frame.stream() == self.stream && self.interval[1] < frame.tick();
        let mut visible = BTreeMap::new();
        for (id, parent, actor) in frame.iter() {
            let Some(to) = actor.position.filter(|p| p.iter().all(|n| n.is_finite())) else {
                continue;
            };
            let prototype = actor.prototype;
            let from = self
                .poses
                .get(&id)
                .filter(|prior| {
                    continuous && prior.parent == parent && prior.prototype == prototype
                })
                .map_or(to, |prior| prior.to);
            visible.insert(
                id,
                Pose {
                    parent,
                    prototype,
                    from,
                    to,
                },
            );
        }
        self.poses = visible;
        self.stream = frame.stream();
        self.interval = [
            if continuous {
                self.interval[1]
            } else {
                frame.tick()
            },
            frame.tick(),
        ];
    }
    pub fn interval(&self) -> [u64; 2] {
        self.interval
    }

    /// Fraction of the last two accepted updates. Clamp at either end,
    /// snapping teleports and network gaps to the newest known position.
    pub fn sample(
        &self,
        id: NetId,
        fraction: f64,
        max_distance: f64,
        max_ticks: u64,
    ) -> Option<[f64; 3]> {
        let p = self.poses.get(&id)?;
        if !fraction.is_finite() || !max_distance.is_finite() || max_distance < 0.0 {
            return None;
        }
        let d = std::array::from_fn::<_, 3, _>(|i| p.to[i] - p.from[i]);
        if self.interval[1] - self.interval[0] > max_ticks
            || d[0].hypot(d[1]).hypot(d[2]) > max_distance
        {
            return Some(p.to);
        }
        let t = fraction.clamp(0.0, 1.0);
        Some(std::array::from_fn(|i| p.from[i] * (1.0 - t) + p.to[i] * t))
    }
}

#[test]
fn display_interpolation_never_leaks_or_mutates_state() -> io::Result<()> {
    let id = NetId(7);
    let frame = |stream, tick, x: Option<f64>, prototype| {
        SceneFrame::from_rows(
            stream,
            tick,
            x.into_iter().map(|x| {
                (
                    id,
                    None,
                    ActorReplica {
                        prototype,
                        position: Some([x, 1., 2.]),
                        fields: Default::default(),
                    },
                )
            }),
        )
    };
    let mut poses = PoseHistory::default();
    poses.observe(&frame(1, 1, Some(2.), None)?);
    let newer = frame(1, 4, Some(8.), None)?;
    poses.observe(&newer);
    assert_eq!(poses.interval(), [1, 4]);
    assert_eq!(poses.sample(id, 0.5, 8., 4), Some([5., 1., 2.]));
    assert_eq!(poses.sample(id, 0.5, 5., 4), Some([8., 1., 2.]));
    assert_eq!(poses.sample(id, 0.5, 8., 2), Some([8., 1., 2.]));
    assert_eq!(newer.get(id).unwrap().position, Some([8., 1., 2.]));
    poses.observe(&frame(1, 5, None, None)?);
    assert_eq!(poses.sample(id, 0., 8., 4), None);
    for (stream, tick, x, proto) in [(1, 6, 3., None), (1, 7, 4., Some(3)), (2, 8, 5., Some(3))] {
        poses.observe(&frame(stream, tick, Some(x), proto)?);
        assert_eq!(poses.sample(id, 0., 8., 4), Some([x, 1., 2.]));
    }
    Ok(())
}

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
