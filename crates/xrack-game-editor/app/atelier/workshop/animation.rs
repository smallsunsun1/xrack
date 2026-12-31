//! The probe reads the resolved result of the controller, skill overrides,
//! IK and secondary motion. Sampling never delivers gameplay notifications.
use super::*;
use effects::stage2d::Observer;
use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Probe {
    pub actor: String,
    pub layer: String,
    pub joint: String,
}
impl Probe {
    pub fn key(&self) -> String {
        pose::json(&(
            self.actor.as_str(),
            self.layer.as_str(),
            self.joint.as_str(),
        ))
    }
}
pub fn targets(book: &art::Book, actor: &str, layer: Option<&str>, sequence: &str) -> Vec<Probe> {
    let mut out = vec![];
    let mut distinct = BTreeSet::new();
    let Some(sequence) = book.sequences.get(sequence) else {
        return out;
    };
    for id in &sequence.frames {
        let Some(frame) = book.exposures.get(*id as usize) else {
            continue;
        };
        for part in &frame.parts {
            if layer.is_some_and(|k| k != part.layer) {
                continue;
            }
            if let Some(rig) = book.rigs.get(&part.sprite) {
                for joint in &rig.joints {
                    if distinct.insert((&part.layer, &joint.name)) {
                        out.push(Probe {
                            actor: actor.into(),
                            layer: part.layer.clone(),
                            joint: joint.name.clone(),
                        });
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Edge {
    pub region: Option<String>,
    pub hit: art::TransitionHit,
    pub rule: art::Transition,
}
#[derive(Clone, Debug, Serialize)]
pub(super) struct Joint {
    pub path: Vec<String>,
    pub regions: BTreeMap<String, art::RegionSample>,
    pub region_paths: BTreeMap<String, Vec<String>>,
    pub edges: Vec<Edge>,
    pub at: art::Point,
    pub tip: art::Point,
    pub angle: f32,
    pub state: String,
    pub elapsed_ms: u64,
    pub layers: Vec<art::LayerMix>,
    pub masks: Vec<Option<String>>,
    pub part: String,
    pub inputs: BTreeMap<String, f32>,
    pub constrained: bool,
    pub secondary: bool,
}
#[derive(Clone, Debug, Serialize)]
pub(super) struct Moment {
    pub slots: BTreeMap<String, seq::Slot>,
    pub tick: u64,
    pub joint: Option<Joint>,
    pub changed: bool,
    pub cues: Vec<seq::MotionCue>,
    pub actions: Vec<seq::AnimationEvent>,
}
impl Moment {
    pub fn breakpoint(&self, kind: usize) -> bool {
        match kind {
            1 => self.changed,
            2 => !self.cues.is_empty(),
            3 => !self.actions.is_empty(),
            _ => self.changed || !self.cues.is_empty() || !self.actions.is_empty(),
        }
    }
}
#[derive(Serialize)]
pub(super) struct Trace {
    pub target: Probe,
    pub frames: Vec<Moment>,
    #[serde(skip)]
    entries: usize,
}

fn joint(
    plan: &seq::Plan<'_>,
    frame: &seq::Sample,
    actor: &seq::Actor,
    target: &Probe,
) -> Result<Option<Joint>> {
    if frame.hidden.contains(&actor.id) {
        return Ok(None);
    }
    let ms = seq::millis(frame.tick);
    let book = plan
        .books
        .get(&actor.atlas)
        .ok_or("No atlas for the selected actor")?;
    let Some((_, exp)) = book.sample(&actor.sequence, ms) else {
        return Ok(None);
    };
    let Some(part) = exp.parts.iter().find(|v| v.layer == target.layer) else {
        return Ok(None);
    };
    let Some(rig) = plan.rigs.get(&(actor.atlas.clone(), part.sprite.clone())) else {
        return Ok(None);
    };
    let Some(j) = rig.joints.iter().position(|v| v.name == target.joint) else {
        return Ok(None);
    };
    let play = actor.motion(rig, &part.sprite, frame)?;
    let layers = rig.joint_mix(&play, ms, j as u16)?;
    let masks = layers
        .iter()
        .map(|v| v.layer.root.map(|k| rig.joints[k as usize].name.clone()))
        .collect();
    let bones = actor.posed(rig, &part.sprite, frame)?;
    let local = translate(part.origin, book.sprites[&part.sprite].pivot);
    let matrix = bones[j]
        .then(art::Transform::trs(local, 0., [1.; 2]))
        .then(actor.world(frame.tick));
    let controller = frame
        .controllers
        .get(&actor.id)
        .and_then(|v| v.get(&part.sprite));
    let inputs = actor
        .controller
        .as_ref()
        .and_then(|v| v.changes.range(..=u64::from(frame.tick)).next_back())
        .map(|(_, m)| m.clone())
        .unwrap_or_default();

    let mut edges = Vec::new();
    let graph = &rig.motion.graph;
    let mut path = Vec::new();
    let mut regions = BTreeMap::new();
    let mut region_paths = BTreeMap::new();
    if let Some(ctrl) = controller {
        path = graph
            .path(&ctrl.state)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut extend = |name: Option<&String>,
                          g: &art::MotionGraph,
                          hits: &[art::TransitionHit]|
         -> Result<()> {
            for hit in hits {
                let rule = g
                    .transitions
                    .get(usize::from(hit.edge))
                    .ok_or("Unknown controller edge")?
                    .clone();
                edges.push(Edge {
                    region: name.cloned(),
                    hit: *hit,
                    rule,
                });
            }
            Ok(())
        };
        extend(None, graph, &ctrl.transitions)?;
        for (k, r) in &ctrl.regions {
            let g = &graph.regions.get(k).ok_or("Missing motion region")?.graph;
            extend(Some(k), g, &r.transitions)?;
            region_paths.insert(
                k.clone(),
                g.path(&r.state).into_iter().map(str::to_owned).collect(),
            );
        }
        edges.sort_by_key(|e| e.hit.at_ms);
        regions.clone_from(&ctrl.regions);
    }
    Ok(Some(Joint {
        path,
        regions,
        region_paths,
        edges,
        at: matrix.offset,
        tip: matrix.map(rig.joints[j].tip),
        angle: matrix.x[1].atan2(matrix.x[0]).to_degrees(),
        state: controller.map_or_else(
            || {
                play.clip
                    .as_ref()
                    .or(rig.motion.active.as_ref())
                    .cloned()
                    .unwrap_or_default()
            },
            |v| v.state.clone(),
        ),
        elapsed_ms: controller.map_or(ms, |v| v.elapsed_ms),
        layers,
        masks,
        part: part.sprite.clone(),
        inputs,
        constrained: !rig.motion.constraints.is_empty(),
        secondary: !rig.motion.springs.is_empty(),
    }))
}
impl Trace {
    fn new(target: Probe) -> Self {
        Self {
            target,
            frames: vec![],
            entries: 0,
        }
    }
    pub fn stage(
        p: &mut effects::stage2d::Production<'_>,
        target: Probe,
        from: u32,
        to: u32,
    ) -> Result<Self> {
        let mut trace = Self::new(target);
        p.inspect_range(from, to, &mut trace)?;
        Ok(trace)
    }
    /// Drive the selected sprite as a one-actor sequence. It uses the
    /// mounted book, the same input take and the on-screen viewing matrix.
    pub fn sprite(desk: &SkinDesk, target: Probe, from: u32, to: u32) -> Result<Self> {
        let (book, transform, controller, clip) = desk.debug_motion()?;
        let mut inputs = desk.recording().clone();
        inputs.changes.retain(|k, _| *k <= u64::from(to));
        let scene = seq::Scene {
            duration: to.max(1),
            actors: vec![seq::Actor {
                id: target.actor.clone(),
                atlas: "preview.xratlas".into(),
                at: transform.offset,
                scale: [transform.x[0], transform.y[1]],
                controller: controller.then_some(inputs),
                clip,
                ..Default::default()
            }],
            ..Default::default()
        };
        let plan = seq::Plan::prepare(scene, fx::DeviceTier::Desktop, move |_| book.encode())?;
        let mut playback = plan.start()?;
        let mut trace = Self::new(target);
        loop {
            let t = playback.frame.tick;
            if t >= from {
                trace.sample(&plan, &playback.frame, &[])?;
            }
            if t >= to {
                break;
            }
            playback.step(&plan)?;
        }
        Ok(trace)
    }
}
impl Observer for Trace {
    fn sample(
        &mut self,
        plan: &seq::Plan<'_>,
        frame: &seq::Sample,
        _: &[fx::Instance],
    ) -> Result<()> {
        let actor = plan
            .scene
            .actors
            .iter()
            .find(|a| a.id == self.target.actor)
            .ok_or("Unknown actor")?;
        let joint = joint(plan, frame, actor, &self.target)?;
        let changed = joint.as_ref().is_some_and(|j| !j.edges.is_empty())
            || self
                .frames
                .last()
                .is_some_and(|before| match (&before.joint, &joint) {
                    (Some(a), Some(b)) => {
                        a.state != b.state || a.part != b.part || b.elapsed_ms < a.elapsed_ms
                    }
                    (None, None) => false,
                    _ => true,
                });
        let cues = frame
            .motion_cues
            .iter()
            .filter(|c| c.actor == actor.id && joint.as_ref().is_some_and(|v| v.part == c.part))
            .cloned()
            .collect::<Vec<_>>();
        let actions = frame
            .motion_events
            .iter()
            .filter(|c| c.actor == actor.id)
            .cloned()
            .collect::<Vec<_>>();
        self.entries += cues.len()
            + actions.len()
            + joint.as_ref().map_or(0, |v| {
                v.layers.len() + v.inputs.len() + v.edges.len() + v.regions.len() + v.path.len()
            });
        if self.entries > 262144 {
            return Err("Use a shorter motion inspection range".into());
        }
        self.frames.push(Moment {
            slots: frame.montages.get(&actor.id).cloned().unwrap_or_default(),
            tick: frame.tick.into(),
            joint,
            changed,
            cues,
            actions,
        });
        Ok(())
    }
}
