//! Nested states share the clock of their common ancestors. Parallel
//! regions advance independently while reading the same fixed-step inputs.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateGroup {
    /// Direct child to enter when a transition targets this group.
    pub entry: String,
    pub children: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionRegion {
    pub graph: MotionGraph,
    pub root: Option<u16>,
    pub mode: MixMode,
    /// An unset parameter plays at full strength. A silent region keeps
    /// advancing, but emits no markers until its weight is positive.
    pub parameter: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionSample {
    pub state: String,
    pub elapsed_ms: u64,
    pub transitions: Vec<TransitionHit>,
    pub weight: f32,
}

pub(super) fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128
}
impl MotionGraph {
    pub fn contains_node(&self, key: &str) -> bool {
        self.states.contains_key(key) || self.groups.contains_key(key)
    }
    pub fn leaf<'a>(&'a self, mut key: &'a str) -> Option<&'a str> {
        for _ in 0..=16 {
            if self.states.contains_key(key) {
                return Some(key);
            }
            key = &self.groups.get(key)?.entry;
        }
        None
    }
    /// Inclusive path in display order, from the outermost group.
    pub fn path<'a>(&'a self, key: &'a str) -> Vec<&'a str> {
        let mut path = vec![key];
        for _ in 0..=16 {
            let Some((parent, _)) = self
                .groups
                .iter()
                .find(|(_, g)| g.children.contains(path[0]))
            else {
                break;
            };
            path.insert(0, parent.as_str());
        }
        path
    }
    pub fn matches(&self, source: &str, state: &str) -> bool {
        source == state || (self.groups.contains_key(source) && self.path(state).contains(&source))
    }
    pub(super) fn validate_groups(&self, bank: &MotionBank) -> Result<()> {
        require(
            self.groups.len() <= 256 && self.regions.len() <= 16,
            "Too many motion groups or parallel regions",
        )?;
        let mut assigned = BTreeSet::new();
        for (name, g) in &self.groups {
            require(
                valid_name(name)
                    && !self.states.contains_key(name)
                    && g.children.contains(&g.entry)
                    && g.children
                        .iter()
                        .all(|key| self.contains_node(key) && assigned.insert(key)),
                "A group needs a direct entry and each state has one parent",
            )?;
        }
        for key in self.groups.keys() {
            require(
                self.path(key).len() <= 16 && self.leaf(key).is_some(),
                "Cyclic or overly deep motion groups",
            )?;
        }
        for (name, r) in &self.regions {
            require(
                valid_name(name)
                    && r.parameter.as_deref().is_none_or(valid_name)
                    && !self.states.is_empty()
                    && !r.graph.states.is_empty()
                    && r.graph.regions.is_empty()
                    && r.graph.overlays.is_empty(),
                "A parallel region needs a non-nested motion graph",
            )?;
            r.graph.validate(bank)?;
        }
        Ok(())
    }
    pub fn rename_node(&mut self, before: &str, after: &str) -> Result<()> {
        require(
            valid_name(after)
                && self.contains_node(before)
                && (before == after || !self.contains_node(after)),
            "Missing state or name already used",
        )?;
        if let Some(node) = self.states.remove(before) {
            self.states.insert(after.into(), node);
        } else if let Some(group) = self.groups.remove(before) {
            self.groups.insert(after.into(), group);
        }
        let rename = |v: &mut String| {
            if v == before {
                *v = after.into()
            }
        };
        rename(&mut self.entry);
        for g in self.groups.values_mut() {
            rename(&mut g.entry);
            if g.children.remove(before) {
                g.children.insert(after.into());
            }
        }
        for t in &mut self.transitions {
            rename(&mut t.from);
            rename(&mut t.to);
        }
        for l in &mut self.overlays {
            l.states.iter_mut().for_each(rename);
        }
        Ok(())
    }
}

impl MotionRegion {
    pub fn weight(&self, params: &BTreeMap<String, f32>) -> f32 {
        self.parameter
            .as_ref()
            .map_or(1., |s| params.get(s).copied().unwrap_or(0.).clamp(0., 1.))
    }
    // Convert a normalized cross-fade to ordered mask weights. A partial
    // region always leaves (1 - weight) of the underlying base pose.
    pub(super) fn mix(
        &self,
        mut input: RigPlayback,
        weight: f32,
        out: &mut RigPlayback,
    ) -> Result<()> {
        if weight <= 0. {
            return Ok(());
        }
        input.layers.insert(
            0,
            MotionLayer {
                clip: input.clip.ok_or("Missing region clip")?,
                time_ms: input.time_ms.ok_or("Missing region time")?,
                weight: 1.,
                mode: self.mode,
                root: self.root,
            },
        );
        let mut incoming = 1.;
        for l in input.layers.iter_mut().rev() {
            let part = l.weight * incoming;
            l.weight = if self.mode == MixMode::Additive {
                weight * part
            } else if weight >= 1. {
                l.weight
            } else {
                (weight * part / (1. - weight + weight * incoming)).clamp(0., 1.)
            };
            incoming = (incoming - part).max(0.);
            l.root = self.root;
            l.mode = self.mode;
        }
        out.layers.append(&mut input.layers);
        Ok(())
    }
}
