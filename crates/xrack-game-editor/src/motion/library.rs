//! A motion document is expanded at edit time. Both the visual graph and
//! player consume the same reflected MotionGraph, including local overrides.
use super::{WorldMap, invalid, play};
use std::{collections::BTreeSet, io};
use xrack_ecs::{Inspection, Registry};
use xrack_game::{
    animation::Animator,
    graph::{
        Graph, MotionGraph, NodeKind,
        motion::{MotionSet, MotionSource},
    },
};

pub fn export(map: &WorldMap, actor: u32, key: String) -> io::Result<MotionSet> {
    if !map.objects.iter().any(|o| o.id == actor) {
        return Err(invalid("Missing animation owner"));
    }
    if let Some(link) = play::read::<MotionSource>(map, actor, "MotionSource")
        && let Some(source) = map.scene.motion_sets.get(&link.key)
    {
        return Ok(source.clone());
    }
    let graph = play::read::<MotionGraph>(map, actor, "MotionGraph").map_or_else(
        || {
            Graph::from_animator(
                &play::read::<Animator>(map, actor, "Animator").unwrap_or_default(),
            )
        },
        |g| g.graph,
    );
    MotionSet::from_graph(key, &graph)
}

fn preserve_overrides(current: &Graph, old: &Graph, next: &mut Graph) -> io::Result<()> {
    if current.entry != old.entry
        || old.nodes.len() != current.nodes.len()
        || current.wires != old.wires
    {
        return Err(invalid(
            "The linked transitions changed locally. Detach or undo before refreshing",
        ));
    }
    for local in &current.nodes {
        let source = old
            .node(local.id)
            .ok_or_else(|| invalid("Locally added motion state"))?;
        let (
            NodeKind::State { pose, clip, repeat },
            NodeKind::State {
                pose: prior,
                clip: base,
                repeat: looping,
            },
        ) = (&local.kind, &source.kind)
        else {
            return Err(invalid("Invalid state in motion library"));
        };
        if local == source {
            continue;
        }
        let n = next
            .nodes
            .iter_mut()
            .find(|n| n.id == local.id)
            .ok_or_else(|| invalid("The replacement removes an overridden state"))?;
        let NodeKind::State {
            pose: target,
            clip: name,
            repeat: flag,
        } = &mut n.kind
        else {
            return Err(invalid("Expected a motion state"));
        };
        if pose != prior {
            *target = *pose;
        }
        if clip != base {
            name.clone_from(clip);
        }
        if repeat != looping {
            *flag = *repeat;
        }
        if source.x != local.x {
            n.x = local.x;
        }
        if source.y != local.y {
            n.y = local.y;
        }
    }
    Ok(())
}

/// Install or replace a library once for all current users. Validate every
/// dependent cue and blend before swapping the document.
pub fn apply(
    map: &mut WorldMap,
    selection: &[u32],
    source: MotionSet,
    reg: &Registry,
) -> io::Result<usize> {
    let graph = source.compile()?;
    let mut selected: BTreeSet<_> = selection.iter().copied().collect();
    let old = map
        .scene
        .motion_sets
        .get(&source.key)
        .map(MotionSet::compile)
        .transpose()?;
    let mut linked = BTreeSet::new();
    for object in &map.objects {
        if play::read::<MotionSource>(map, object.id, "MotionSource")
            .is_some_and(|s| s.key == source.key)
        {
            linked.insert(object.id);
            selected.insert(object.id);
        }
    }
    if selected.is_empty() || selected.contains(&0) {
        return Err(invalid("Select an actor to bind the motion library"));
    }
    let mut next = map.clone();
    let binding = Inspection::collect(&MotionSource {
        key: source.key.clone(),
    })
    .stored;
    next.scene.motion_sets.insert(source.key.clone(), source);
    for &actor in &selected {
        let mut data = map.scene.components(actor).cloned().unwrap_or_default();
        let mut resolved = graph.clone();
        if linked.contains(&actor) {
            let prior = old
                .as_ref()
                .ok_or_else(|| invalid("Missing original motion library"))?;
            let current = play::read::<MotionGraph>(map, actor, "MotionGraph")
                .ok_or_else(|| invalid("Missing linked graph"))?;
            preserve_overrides(&current.graph, &prior.graph, &mut resolved.graph)?;
        }
        if !data.contains_key("MotionGraph") {
            reg.attach_data(&mut data, "MotionGraph")
                .map_err(io::Error::other)?;
        }
        data.insert("MotionGraph".into(), Inspection::collect(&resolved).stored);
        data.insert("MotionSource".into(), binding.clone());
        next.set_components(actor, data)?;
        crate::nodes::validate(&next, actor, "MotionGraph")?;
        if let Some(track) = play::read::<xrack_game::effects::CueTrack>(&next, actor, "CueTrack")
            && track
                .markers
                .iter()
                .any(|m| m.node != 0 && resolved.graph.node(m.node).is_none())
        {
            return Err(invalid("Replacement would orphan an animation cue"));
        }
        if let Some(blends) =
            play::read::<xrack_game::animation::StateBlends>(&next, actor, "StateBlends")
        {
            blends.validate(&resolved).map_err(invalid)?;
        }
    }
    next.validate_references(reg)?;
    *map = next;
    Ok(selected.len())
}

pub fn detach(map: &mut WorldMap, actor: u32) -> io::Result<()> {
    let mut data = map
        .scene
        .components(actor)
        .cloned()
        .ok_or_else(|| invalid("Missing animation actor"))?;
    if data.remove("MotionSource").is_none() {
        return Err(invalid("No motion library attached"));
    }
    map.set_components(actor, data)
}

#[test]
fn nested_animation_reuse_preserves_overrides_and_playback_after_save()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::GameProfile;
    use xrack_game::{animation::Player, graph::motion::Target};
    let profile = GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let a = map.place("guard", [300, 300])?;
    let b = map.place("scout", [1500, 600])?;
    let mut source = export(&map, a, "Actors".into())?;
    let old = source.compile()?.graph;
    source.group("main", "locomotion", 1, &[1, 2])?;
    source.group("main", "combat", 3, &[3, 4, 5])?;
    source.group("combat", "react", 4, &[4, 5])?;
    let mut bad = source.clone();
    bad.regions
        .get_mut("react")
        .unwrap()
        .children
        .push("main".into());
    assert!(bad.compile().is_err());
    let mut invalid = source.clone();
    invalid.regions.get_mut("main").unwrap().links[0].to = Target::Region("missing".into());
    assert!(invalid.compile().is_err());
    let baked = source.compile()?;
    for n in &old.nodes {
        for pose in [
            xrack_game::animation::Pose::Idle,
            xrack_game::animation::Pose::Travel,
            xrack_game::animation::Pose::Hurt,
        ] {
            assert_eq!(
                old.transition(n.id, pose, 0),
                baked.graph.transition(n.id, pose, 0)
            );
        }
    }
    let mut source = MotionSet::decode(&source.encode()?)?;
    assert_eq!(apply(&mut map, &[a, b], source.clone(), &profile)?, 2);
    let mut data = map.scene.components(b).unwrap().clone();
    let mut local = play::read::<MotionGraph>(&map, b, "MotionGraph").unwrap();
    for n in &mut local.graph.nodes {
        if n.id == 3
            && let NodeKind::State { clip, .. } = &mut n.kind
        {
            *clip = "Strike".into();
        }
    }
    data.insert("MotionGraph".into(), Inspection::collect(&local).stored);
    map.set_components(b, data)?;
    let mut movement = source.regions["locomotion"].clone();
    movement.states[0].clip = "Stand".into();
    source.replace_region("locomotion", movement)?;
    assert_eq!(apply(&mut map, &[a], source, &profile)?, 2);
    let copy = WorldMap::from_scene(&map.to_scene()?)?;
    for id in [a, b] {
        let g = play::read::<MotionGraph>(&copy, id, "MotionGraph").unwrap();
        assert!(
            matches!(&g.graph.node(1).unwrap().kind, NodeKind::State{clip,..} if clip=="Stand")
        );
        assert_eq!(
            matches!(&g.graph.node(3).unwrap().kind,NodeKind::State{clip,..} if clip=="Strike"),
            id == b
        );
    }
    let before = map.clone();
    assert!(apply(&mut map, &[a], bad, &profile).is_err());
    assert_eq!(map, before);
    let mut original = profile.start(&map, Default::default())?;
    let mut loaded = profile.start(&copy, Default::default())?;
    for _ in 0..8 {
        original.step()?;
        loaded.step()?;
        for id in [a, b] {
            assert_eq!(
                original
                    .runtime
                    .app
                    .world
                    .get::<Player>(original.entity(id).unwrap()),
                loaded
                    .runtime
                    .app
                    .world
                    .get::<Player>(loaded.entity(id).unwrap())
            );
        }
    }
    detach(&mut map, b)?;
    assert!(play::read::<MotionSource>(&map, b, "MotionSource").is_none());
    assert!(play::read::<MotionGraph>(&map, b, "MotionGraph").is_some());
    Ok(())
}
