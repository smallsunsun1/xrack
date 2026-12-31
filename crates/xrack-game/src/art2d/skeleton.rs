//! Transactional edits on a rig. Preserve authoring IDs in unrelated tracks.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn blend(old: Influences, mut weights: BTreeMap<u16, f32>, locks: &BTreeSet<u16>) -> Influences {
    let mut result = Influences::default();
    let mut count = 0;
    let mut left = 1.;
    for (id, w) in old.joints.into_iter().zip(old.weight) {
        if w > 0. && locks.contains(&id) {
            result.joints[count] = id;
            result.weight[count] = w;
            count += 1;
            left -= w;
        }
    }
    weights.retain(|k, v| !locks.contains(k) && *v > 0.);
    let mut ranked = weights.into_iter().collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.truncate(4 - count);
    let total = ranked.iter().map(|v| v.1).sum::<f32>();
    if total <= 1e-9 || left <= 1e-7 {
        return old;
    }
    for (k, w) in ranked {
        result.joints[count] = k;
        result.weight[count] = left * w / total;
        count += 1;
    }
    result
}
fn accumulate(weights: &mut BTreeMap<u16, f32>, item: Influences, scale: f32) {
    for (k, v) in item.joints.into_iter().zip(item.weight) {
        *weights.entry(k).or_default() += v * scale;
    }
}
impl Skin {
    pub fn append_bone(
        &mut self,
        name: String,
        parent: Option<u16>,
        a: Point,
        b: Point,
    ) -> Result<u16> {
        self.validate()?;
        require(len(sub(b, a)) > 1e-4, "Draw a nonzero bone")?;
        let tr = if let Some(p) = parent {
            self.pose(&self.rest())?
                .world
                .get(p as usize)
                .and_then(|q| q.inverse())
                .ok_or("Invalid parent joint")?
        } else {
            Transform::default()
        };
        let id = self.joints.len() as u16;
        self.joints.push(Joint {
            name,
            parent,
            rest: Transform::trs(tr.map(a), 0., [1.; 2]),
            tip: tr.vector(sub(b, a)),
        });
        if let Err(e) = self.validate() {
            self.joints.pop();
            return Err(e);
        }
        Ok(id)
    }
    /// Remove a tip joint, transferring its weights to the parent. Refuse
    /// orphaning, and move every later track, event and constraint together.
    pub fn remove_bone(&mut self, id: u16) -> Result<()> {
        self.validate()?;
        let i = id as usize;
        let parent = self.joints.get(i).ok_or("Unknown joint")?.parent;
        require(
            self.joints.len() > 1 && !self.joints.iter().any(|j| j.parent == Some(id)),
            "Remove or reparent the children first",
        )?;
        let replacement = parent.unwrap_or(if id == 0 { 1 } else { 0 });
        let remap = |j: u16| {
            let v = if j == id { replacement } else { j };
            v - u16::from(v > id)
        };
        let mut next = self.clone();
        next.joints.remove(i);
        for joint in &mut next.joints {
            joint.parent = joint.parent.map(remap);
        }
        for w in &mut next.weights {
            let mut all = BTreeMap::new();
            for (j, k) in w.joints.into_iter().zip(w.weight) {
                *all.entry(remap(j)).or_default() += k;
            }
            *w = blend(*w, all, &BTreeSet::new());
        }
        for c in next.motion.clips.values_mut() {
            let mut tracks = std::mem::take(&mut c.joints);
            tracks.remove(&id);
            c.joints = tracks.into_iter().map(|(j, t)| (remap(j), t)).collect();
            for cue in &mut c.cues {
                cue.joint = cue.joint.map(remap);
            }
        }
        next.motion.graph.overlays.retain(|v| v.root != id);
        for layer in &mut next.motion.graph.overlays {
            layer.root = remap(layer.root);
        }
        next.motion.constraints.retain(|c| c.end != id);
        for c in &mut next.motion.constraints {
            c.end = remap(c.end);
        }
        next.motion.springs.retain(|s| s.joint != id);
        for s in &mut next.motion.springs {
            s.joint = remap(s.joint);
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
    pub fn mirror_branch(&mut self, root: u16, axis: f32, suffix: &str) -> Result<u16> {
        self.validate()?;
        require(
            (root as usize) < self.joints.len() && axis.is_finite() && !suffix.is_empty(),
            "Invalid mirror plane or joint",
        )?;
        let mut next = self.clone();
        let pose = self.pose(&self.rest())?;
        let mut ids = BTreeMap::new();
        let reflect = Transform::trs([axis * 2., 0.], 0., [-1., 1.]);
        let flip = Transform::trs([0.; 2], 0., [-1., 1.]);
        let first = self.joints.len() as u16;
        for (i, j) in self.joints.iter().enumerate() {
            if i != root as usize && j.parent.is_none_or(|p| !ids.contains_key(&p)) {
                continue;
            }
            let key = next.joints.len() as u16;
            let mut bone = j.clone();
            bone.name.push_str(suffix);
            bone.tip = flip.vector(j.tip);
            if i == root as usize {
                let parent = if let Some(p) = j.parent {
                    pose.world[p as usize]
                        .inverse()
                        .ok_or("Invalid mirrored parent")?
                } else {
                    Transform::default()
                };
                bone.rest = flip.then(pose.world[i]).then(reflect).then(parent);
            } else {
                bone.rest = flip.then(j.rest).then(flip);
                bone.parent = j.parent.and_then(|p| ids.get(&p).copied());
            }
            next.joints.push(bone);
            ids.insert(i as u16, key);
            for clip in next.motion.clips.values_mut() {
                if let Some(mut keys) = clip.joints.get(&(i as u16)).cloned() {
                    for k in &mut keys {
                        k.value.offset[0] *= -1.;
                        k.value.radians *= -1.;
                    }
                    clip.joints.insert(key, keys);
                }
            }
        }
        for c in &self.motion.constraints {
            let chain = c.chain(self)?;
            if chain.iter().all(|i| ids.contains_key(&(*i as u16))) {
                let mut mirror = c.clone();
                mirror.name.push_str(suffix);
                mirror.end = ids[&c.end];
                mirror.target = reflect.map(c.target);
                mirror.pole = reflect.map(c.pole);
                next.motion.constraints.push(mirror);
            }
        }
        for s in &self.motion.springs {
            if let Some(&joint) = ids.get(&s.joint) {
                next.motion.springs.push(Spring {
                    joint,
                    gravity: flip.vector(s.gravity),
                    ..*s
                });
            }
        }
        let hash = |p: Point| p.map(|v| (v as f64 * 1000.).round() as i64);
        let vertices = self
            .mesh
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| (hash(*p), i))
            .collect::<BTreeMap<_, _>>();
        for (k, p) in self.mesh.points.iter().enumerate() {
            if let Some(&other) = vertices.get(&hash(reflect.map(*p))) {
                let mut w = self.weights[k];
                if w.joints
                    .iter()
                    .zip(w.weight)
                    .any(|(j, v)| v > 0. && ids.contains_key(j))
                {
                    for j in &mut w.joints {
                        if let Some(q) = ids.get(j) {
                            *j = *q;
                        }
                    }
                    next.weights[other] = w;
                }
            }
        }
        next.validate()?;
        *self = next;
        Ok(first)
    }
    /// Smooth over topological neighbors, or rebind only vertices in the brush.
    pub fn refine(
        &mut self,
        center: Point,
        radius: f32,
        strength: f32,
        locked: &BTreeSet<u16>,
        rebind: bool,
    ) -> Result<usize> {
        self.validate()?;
        require(
            valid(center) && radius.is_finite() && radius > 0. && (0.0..=1.0).contains(&strength),
            "Invalid smoothing brush",
        )?;
        let mut adj = vec![BTreeSet::new(); self.weights.len()];
        let fresh = if rebind {
            Some(Self::bind(self.mesh.clone(), self.joints.clone(), 3.)?)
        } else {
            for &[a, b, c] in self.mesh.indices.as_chunks::<3>().0 {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    adj[i as usize].insert(j);
                    adj[j as usize].insert(i);
                }
            }
            None
        };
        let before = self.weights.clone();
        let mut changed = 0;
        for (i, &p) in self.mesh.points.iter().enumerate() {
            let d = len(sub(p, center)) / radius;
            if d >= 1. {
                continue;
            }
            let t = strength * (1. - d * d).powi(2);
            let mut values = BTreeMap::new();
            accumulate(&mut values, before[i], 1. - t);
            if let Some(f) = &fresh {
                accumulate(&mut values, f.weights[i], t);
            } else {
                for &j in &adj[i] {
                    accumulate(&mut values, before[j as usize], t / adj[i].len() as f32);
                }
            }
            let v = blend(before[i], values, locked);
            if v != before[i] {
                changed += 1;
                self.weights[i] = v;
            }
        }
        Ok(changed)
    }
    /// Reuse one motion library on rigs with the same joint names and
    /// parentage. The mesh and rest pose belong to the destination.
    pub fn retarget(&mut self, source: &Skin) -> Result<()> {
        self.validate()?;
        source.validate()?;
        let names = self
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| (&j.name, i as u16))
            .collect::<BTreeMap<_, _>>();
        let ids = source
            .joints
            .iter()
            .map(|j| {
                names
                    .get(&j.name)
                    .copied()
                    .ok_or_else(|| format!("Missing target joint {}", j.name))
            })
            .collect::<Result<Vec<_>>>()?;
        let map = |i: u16| ids[i as usize];
        for (i, j) in source.joints.iter().enumerate() {
            require(
                self.joints[ids[i] as usize].parent == j.parent.map(map),
                "Mismatched target hierarchy",
            )?;
        }
        let mut next = self.clone();
        next.motion = source.motion.clone();
        for layer in &mut next.motion.graph.overlays {
            layer.root = map(layer.root);
        }
        for c in next.motion.clips.values_mut() {
            c.joints = std::mem::take(&mut c.joints)
                .into_iter()
                .map(|(k, t)| (map(k), t))
                .collect();
            for e in &mut c.cues {
                e.joint = e.joint.map(map);
            }
        }
        for c in &mut next.motion.constraints {
            c.end = map(c.end);
        }
        for s in &mut next.motion.springs {
            s.joint = map(s.joint);
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
}
