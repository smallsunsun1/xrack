//! Motion transfer is staged against the destination skeleton. Mapping is
//! one-to-one. An extra bind joint is allowed between mapped ancestors.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Retarget {
    /// Source names not listed here resolve by exact name.
    pub joints: BTreeMap<String, String>,
    pub shapes: BTreeMap<String, String>,
    /// Empty selects every clip. Use a prefix to keep an existing bank.
    pub clips: BTreeSet<String>,
    pub prefix: String,
    pub replace_clips: bool,
    pub controller: bool,
    pub solvers: bool,
    pub scale_offsets: bool,
    pub mirror: bool,
}
impl Default for Retarget {
    fn default() -> Self {
        Self {
            joints: BTreeMap::new(),
            shapes: BTreeMap::new(),
            clips: BTreeSet::new(),
            prefix: String::new(),
            replace_clips: false,
            controller: false,
            solvers: false,
            scale_offsets: true,
            mirror: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MappedJoint {
    pub from: String,
    pub to: String,
    pub scale: f32,
    pub reflected: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RetargetReport {
    pub joints: Vec<MappedJoint>,
    pub clips: Vec<String>,
    pub replaced: Vec<String>,
    pub keys: usize,
    pub cues: usize,
}

struct Frame {
    target: u16,
    old: Transform,
    inverse: Transform,
    basis: Transform,
    reflection: f32,
}
impl Frame {
    fn offset(&self, delta: Point) -> Point {
        self.inverse
            .vector(self.basis.vector(self.old.vector(delta)))
    }
}
fn ancestor(skin: &Skin, i: usize, keep: impl Fn(u16) -> bool) -> Option<u16> {
    let mut parent = skin.joints[i].parent;
    while let Some(p) = parent {
        if keep(p) {
            return Some(p);
        }
        parent = skin.joints[p as usize].parent;
    }
    None
}
fn axis(world: Transform, tip: Point) -> (Point, f32) {
    let v = world.vector(tip);
    if len(v) < 1e-5 {
        (norm(world.x), 0.)
    } else {
        (norm(v), len(v))
    }
}

impl Retarget {
    fn mapping(
        &self,
        source: &Skin,
        dest: &Skin,
        report: &mut RetargetReport,
    ) -> Result<BTreeMap<u16, Frame>> {
        let by_name = dest
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| (j.name.as_str(), i as u16))
            .collect::<BTreeMap<_, _>>();
        for (key, target) in &self.joints {
            require(
                source.joints.iter().any(|j| j.name == *key)
                    && by_name.contains_key(target.as_str()),
                "Unknown joint alias",
            )?;
        }
        for (key, target) in &self.shapes {
            require(
                source.shapes.iter().any(|s| s.name == *key)
                    && dest.shapes.iter().any(|s| s.name == *target),
                "Unknown shape alias",
            )?;
        }
        let src = source.pose(&source.rest())?;
        let dst = dest.pose(&dest.rest())?;
        let mut frames = BTreeMap::new();
        let mut assigned = BTreeSet::new();
        for (i, j) in source.joints.iter().enumerate() {
            let name = self.joints.get(&j.name).unwrap_or(&j.name);
            // Unused source helper joints do not require a target. Referenced
            // tracks, markers, masks and solvers are all checked below.
            let Some(&target) = by_name.get(name.as_str()) else {
                continue;
            };
            require(
                assigned.insert(target),
                "Multiple source joints map to the same bone",
            )?;
            let old = src.world[i];
            let new = dst.world[target as usize];
            let (sx, sl) = axis(old, j.tip);
            let (dx, dl) = axis(new, dest.joints[target as usize].tip);
            let scale = if self.scale_offsets && sl > 0. && dl > 0. {
                dl / sl
            } else {
                1.
            };
            let handedness = |t: Transform| cross(t.x, t.y).signum();
            let flip = if self.mirror { -1. } else { 1. };
            let reflection = flip * handedness(old) * handedness(new);
            let column = |v| {
                mul(
                    add(mul(dx, dot(sx, v)), mul(perp(dx), flip * cross(sx, v))),
                    scale,
                )
            };
            let mut basis = Transform {
                x: column([1., 0.]),
                y: column([0., 1.]),
                offset: [0.; 2],
            };
            basis.offset = sub(new.offset, basis.vector(old.offset));
            require(basis.valid() && scale > 0., "Invalid joint scale")?;
            frames.insert(
                i as u16,
                Frame {
                    target,
                    old,
                    basis,
                    inverse: new.inverse().ok_or("Invalid target bind pose")?,
                    reflection,
                },
            );
            report.joints.push(MappedJoint {
                from: j.name.clone(),
                to: name.clone(),
                scale,
                reflected: reflection < 0.,
            });
        }
        for (&i, frame) in &frames {
            let parent = ancestor(source, i as usize, |p| frames.contains_key(&p))
                .map(|p| frames[&p].target);
            require(
                parent == ancestor(dest, frame.target as usize, |p| assigned.contains(&p)),
                "Mismatched retarget chain",
            )?;
        }
        Ok(frames)
    }
    /// Preview and commit share one resolver. Neither source nor target is
    /// touched if a reference, range or clip conflict fails validation.
    pub fn prepare(&self, source: &Skin, dest: &Skin) -> Result<(MotionBank, RetargetReport)> {
        source.validate()?;
        dest.validate()?;
        let mut report = RetargetReport::default();
        let frames = self.mapping(source, dest, &mut report)?;
        let frame = |i: u16| {
            frames
                .get(&i)
                .ok_or_else(|| format!("Missing target joint {}", source.joints[i as usize].name))
        };
        let map = |i| frame(i).map(|f| f.target);
        let key = |name: &str| format!("{}{name}", self.prefix);
        require(
            self.clips
                .iter()
                .all(|k| source.motion.clips.contains_key(k)),
            "Unknown source motion clip",
        )?;
        let mut next = dest.motion.clone();
        for (name, clip) in &source.motion.clips {
            if !self.clips.is_empty() && !self.clips.contains(name) {
                continue;
            }
            let new_name = key(name);
            if next.clips.contains_key(&new_name) {
                if !self.replace_clips {
                    return Err(format!(
                        "Clip '{new_name}' exists. Use a prefix or enable replacement"
                    ));
                }
                report.replaced.push(new_name.clone());
            }
            let mut out = clip.clone();
            for (joint, mut keys) in std::mem::take(&mut out.joints) {
                let f = frame(joint)?;
                for k in &mut keys {
                    k.value.offset = f.offset(k.value.offset);
                    k.value.radians *= f.reflection;
                }
                report.keys += keys.len();
                out.joints.insert(f.target, keys);
            }
            for (name, keys) in std::mem::take(&mut out.morphs) {
                let to = self.shapes.get(&name).unwrap_or(&name).clone();
                report.keys += keys.len();
                require(
                    out.morphs.insert(to, keys).is_none(),
                    "Conflicting retargeted morph tracks",
                )?;
            }
            for cue in &mut out.cues {
                cue.joint = cue.joint.map(map).transpose()?;
            }
            report.cues += out.cues.len();
            report.clips.push(new_name.clone());
            next.clips.insert(new_name, out);
        }
        if self.controller {
            let mut graph = source.motion.graph.clone();
            let remap = |name: &mut String| -> Result<()> {
                require(
                    self.clips.is_empty() || self.clips.contains(name),
                    "Missing controller clip in selection",
                )?;
                *name = key(name);
                Ok(())
            };
            for overlay in &mut graph.overlays {
                overlay.root = map(overlay.root)?;
                remap(&mut overlay.clip)?;
            }
            for r in graph.regions.values_mut() {
                r.root = r.root.map(map).transpose()?;
            }
            for state in graph.states.values_mut().chain(
                graph
                    .regions
                    .values_mut()
                    .flat_map(|r| r.graph.states.values_mut()),
            ) {
                for pt in &mut state.points {
                    remap(&mut pt.clip)?;
                }
                if let Some(sync) = &mut state.sync {
                    remap(sync)?;
                }
            }
            next.graph = graph;
            next.active = source.motion.active.clone();
            if let Some(active) = &mut next.active {
                remap(active)?;
            }
        } else if next.active.is_none() {
            next.active = report.clips.first().cloned();
        }
        if self.solvers {
            next.constraints = source.motion.constraints.clone();
            next.springs = source.motion.springs.clone();
            for c in &mut next.constraints {
                let chain = c.chain(source)?;
                let top = frame(chain[0] as u16)?;
                c.end = map(c.end)?;
                let mut at = c.end;
                let mut count = 1u16;
                while at != top.target {
                    at = dest.joints[at as usize]
                        .parent
                        .ok_or("Mismatched IK chain")?;
                    count = count.checked_add(1).ok_or("Chain too long")?;
                }
                c.count = count;
                c.target = top.basis.map(c.target);
                c.pole = top.basis.map(c.pole);
            }
            for spring in &mut next.springs {
                let f = frame(spring.joint)?;
                spring.joint = f.target;
                spring.gravity = f.basis.vector(spring.gravity);
            }
        }
        let mut candidate = dest.clone();
        candidate.motion = next;
        candidate.validate()?;
        Ok((candidate.motion, report))
    }
}

impl Skin {
    pub fn transfer_motion(&mut self, source: &Skin, spec: &Retarget) -> Result<RetargetReport> {
        let (next, report) = spec.prepare(source, self)?;
        self.motion = next;
        Ok(report)
    }
}
