//! Authoring-time motion state machines. Regions share stable state IDs and
//! compile to ordinary MotionGraph edges, so playback, sampling, save, and
//! transition debugging all reuse the same engine code.
use super::{Domain, Graph, Guard, MotionGraph, Node, NodeKind, Pose, Wire};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::{Component, Reflect};

#[derive(Default, Clone, Component, Reflect)]
pub struct MotionSource {
    pub key: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionSet {
    pub version: u32,
    pub key: String,
    pub root: String,
    pub regions: BTreeMap<String, Region>,
}
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub entry: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<String>,
    #[serde(default)]
    pub states: Vec<State>,
    #[serde(default)]
    pub links: Vec<Link>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub id: u32,
    pub pose: Pose,
    pub clip: String,
    pub repeat: bool,
    #[serde(default)]
    pub position: [u32; 2],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    State(u32),
    Region(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub from: Target,
    pub to: Target,
    #[serde(default)]
    pub guard: Guard,
    #[serde(default)]
    pub blend: u32,
}
fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}
fn name(key: &str) -> bool {
    (1..=80).contains(&key.len())
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

impl MotionSet {
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > 512 * 1024 {
            return Err(invalid("Motion library exceeds 512 KiB"));
        }
        let doc: Self = serde_json::from_slice(bytes)?;
        doc.compile()?;
        Ok(doc)
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.compile()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > 512 * 1024 {
            return Err(invalid("Motion library exceeds 512 KiB"));
        }
        Ok(bytes)
    }
    /// Retain authoring IDs, edge priority, clip names and layout when
    /// exporting a flat graph. Smaller regions can be extracted afterwards.
    pub fn from_graph(key: String, graph: &Graph) -> io::Result<Self> {
        graph.validate(Domain::Motion).map_err(invalid)?;
        let mut region = Region {
            entry: graph.entry,
            ..Default::default()
        };
        for node in &graph.nodes {
            let NodeKind::State { pose, clip, repeat } = &node.kind else {
                return Err(invalid("Invalid motion state"));
            };
            region.states.push(State {
                id: node.id,
                pose: *pose,
                clip: clip.clone(),
                repeat: *repeat,
                position: [node.x, node.y],
            });
        }
        region.links = graph
            .wires
            .iter()
            .map(|w| Link {
                from: Target::State(w.from),
                to: Target::State(w.to),
                guard: w.guard,
                blend: w.blend,
            })
            .collect();
        let root = "main".to_owned();
        let asset = Self {
            version: 1,
            key,
            regions: [(root.clone(), region)].into(),
            root,
        };
        asset.compile()?;
        Ok(asset)
    }
    /// Extract a reusable child region. Edges that leave it keep their
    /// original state endpoints in the parent.
    pub fn group(&mut self, parent: &str, key: &str, entry: u32, states: &[u32]) -> io::Result<()> {
        if self.regions.contains_key(key)
            || !states.contains(&entry)
            || states.iter().collect::<BTreeSet<_>>().len() != states.len()
        {
            return Err(invalid(
                "Expected a new region and a unique set of states including its entry",
            ));
        }
        let mut next = self.clone();
        let region = next
            .regions
            .get_mut(parent)
            .ok_or_else(|| invalid("Unknown parent region"))?;
        let mut sub = Region {
            entry,
            ..Region::default()
        };
        region.states.retain(|s| {
            if states.contains(&s.id) {
                sub.states.push(s.clone());
                false
            } else {
                true
            }
        });
        if sub.states.len() != states.len() {
            return Err(invalid("Group only direct states of the selected region"));
        }
        // Preserve wire priority for each source. An edge can move inside
        // the region only when all earlier alternatives from that state did.
        let mut retained = BTreeSet::new();
        let mut group_guard = false;
        region.links.retain(|link| {
            if let Target::State(a) = link.from {
                if !group_guard
                    && !retained.contains(&a)
                    && states.contains(&a)
                    && matches!(link.to,Target::State(b) if states.contains(&b))
                {
                    sub.links.push(link.clone());
                    return false;
                }
                retained.insert(a);
            } else {
                group_guard = true;
            }
            true
        });
        region.children.push(key.into());
        next.regions.insert(key.into(), sub);
        next.compile()?;
        *self = next;
        Ok(())
    }
    /// Export this region and its descendants. Cross-region transitions
    /// belong to the parent and stay in the owning document.
    pub fn branch(&self, name: &str) -> io::Result<Self> {
        self.compile()?;
        let mut regions = BTreeMap::new();
        let mut todo = vec![name.to_owned()];
        while let Some(key) = todo.pop() {
            let source = self
                .regions
                .get(&key)
                .ok_or_else(|| invalid("Unknown motion region"))?;
            todo.extend(source.children.iter().cloned());
            regions.insert(key, source.clone());
        }
        let result = Self {
            version: 1,
            key: name.into(),
            root: name.into(),
            regions,
        };
        result.compile()?;
        Ok(result)
    }
    /// Replace a named subtree without changing references to its root.
    /// External transitions to individual states still require stable IDs.
    pub fn replace_branch(&mut self, name: &str, replacement: &Self) -> io::Result<()> {
        let old = self.branch(name)?;
        replacement.compile()?;
        let mut next = self.clone();
        next.regions.retain(|key, _| !old.regions.contains_key(key));
        for (key, region) in &replacement.regions {
            let target = if *key == replacement.root { name } else { key };
            if next.regions.insert(target.into(), region.clone()).is_some() {
                return Err(invalid(format!("Motion region name conflict: {target}")));
            }
        }
        next.compile()?;
        *self = next;
        Ok(())
    }

    pub fn replace_region(&mut self, name: &str, region: Region) -> io::Result<()> {
        if !self.regions.contains_key(name) {
            return Err(invalid("Unknown motion region"));
        }
        let mut draft = self.clone();
        draft.regions.insert(name.to_owned(), region);
        draft.compile()?;
        *self = draft;
        Ok(())
    }
    pub fn compile(&self) -> io::Result<MotionGraph> {
        if self.version != 1
            || !name(&self.key)
            || self.regions.is_empty()
            || self.regions.len() > 64
            || self.regions.keys().any(|n| !name(n))
        {
            return Err(invalid(
                "Invalid motion library version, key or region list",
            ));
        }
        let mut graph = Graph::default();
        let mut members = BTreeMap::<String, Vec<u32>>::new();
        let mut seen = BTreeSet::new();
        let mut todo = vec![(self.root.as_str(), false)];
        while let Some((id, complete)) = todo.pop() {
            let region = self
                .regions
                .get(id)
                .ok_or_else(|| invalid(format!("Missing motion region {id}")))?;
            if !complete {
                if !seen.insert(id)
                    || region.children.len() > 64
                    || region.links.len() > 64
                    || graph.nodes.len() + region.states.len() > 64
                {
                    return Err(invalid(format!(
                        "Cyclic, repeated or oversized motion region {id}"
                    )));
                }
                todo.push((id, true));
                todo.extend(region.children.iter().rev().map(|c| (c.as_str(), false)));
                for s in &region.states {
                    if s.clip.trim().is_empty()
                        || s.clip.len() > 256
                        || s.position[0] > 3980
                        || s.position[1] > 4040
                    {
                        return Err(invalid("Invalid clip name or motion node position"));
                    }
                    graph.nodes.push(Node {
                        id: s.id,
                        x: s.position[0],
                        y: s.position[1],
                        kind: NodeKind::State {
                            pose: s.pose,
                            clip: s.clip.clone(),
                            repeat: s.repeat,
                        },
                    });
                }
                continue;
            }
            let mut ids = region.states.iter().map(|s| s.id).collect::<Vec<_>>();
            for child in &region.children {
                ids.extend_from_slice(&members[child]);
            }
            if !ids.contains(&region.entry) {
                return Err(invalid(format!("Region {id} has no matching entry state")));
            }
            for link in &region.links {
                let to = match &link.to {
                    Target::State(key) if ids.contains(key) => *key,
                    Target::Region(key) if region.children.contains(key) => self.regions[key].entry,
                    _ => return Err(invalid(format!("Invalid destination in region {id}"))),
                };
                let from = match &link.from {
                    Target::State(key) if ids.contains(key) => std::slice::from_ref(key),
                    Target::Region(key) if region.children.contains(key) => members[key].as_slice(),
                    _ => return Err(invalid(format!("Invalid source in region {id}"))),
                };
                for &source in from {
                    if graph.wires.len() >= 64
                        || link.blend > 500
                        || matches!(link.guard,Guard::After(t) if t>60000)
                    {
                        return Err(invalid("Motion transition budget exceeded"));
                    }
                    graph.wires.push(Wire {
                        from: source,
                        to,
                        guard: link.guard,
                        blend: link.blend,
                    });
                }
            }
            members.insert(id.into(), ids);
        }
        if members.len() != self.regions.len() {
            return Err(invalid("Unused region in motion library"));
        }
        graph.entry = self.regions[&self.root].entry;
        graph.validate(Domain::Motion).map_err(invalid)?;
        Ok(MotionGraph { graph })
    }
}

#[test]
fn branches_export_and_replace_without_dangling_parent_transitions() -> io::Result<()> {
    let mut lib = MotionSet::from_graph(
        "Creature".into(),
        &Graph::from_animator(&Default::default()),
    )?;
    lib.group("main", "travel", 1, &[1, 2])?;
    lib.group("main", "combat", 3, &[3, 4, 5])?;
    let mut copy = MotionSet::decode(&lib.branch("travel")?.encode()?)?;
    assert_eq!(copy.regions.len(), 1);
    copy.regions.get_mut("travel").unwrap().states[1].clip = "Run".into();
    copy.group("travel", "fast", 2, &[2])?;
    lib.replace_branch("travel", &copy)?;
    assert_eq!(lib.branch("travel")?, copy);
    let old = lib.clone();
    let unrelated = lib.branch("combat")?;
    assert!(lib.replace_branch("travel", &unrelated).is_err());
    let mut conflict = copy.clone();
    conflict.group("travel", "combat", 1, &[1])?;
    assert!(lib.replace_branch("travel", &conflict).is_err());
    let mut removed = copy;
    removed.regions.remove("fast");
    let root = removed.regions.get_mut("travel").unwrap();
    root.children.clear();
    root.links.clear();
    removed.compile()?;
    assert!(lib.replace_branch("travel", &removed).is_err());
    assert_eq!(lib, old);
    Ok(())
}
