//! Author a controller or a shared skill with the same undo stack used
//! by the canvas. Drafts do not mutate preview or motion input recordings.
use super::*;
use seq::{Action, Marker, Montage, Section};

pub(super) struct Mapping {
    pub bank: art::MotionBank,
    pub report: art::RetargetReport,
    pub source: String,
}

fn draft<T: serde::Serialize>(t: &T) -> Result<String> {
    serde_json::to_string_pretty(t).map_err(err)
}
fn parse<T: serde::de::DeserializeOwned>(source: &str) -> Result<T> {
    serde_json::from_str(source).map_err(err)
}

impl Session {
    fn active_rig(&self) -> Result<&art::Skin> {
        self.skin
            .selected()
            .ok_or_else(|| "Select a bound sprite layer".into())
    }
    pub(super) fn change_author(&mut self, pane: &str) -> Result<()> {
        if !matches!(
            (self.mode, pane),
            (Mode::Stage, "sequencer") | (Mode::Skin, "machine" | "retarget")
        ) {
            return Err("Choose a matching motion document".into());
        }
        if self.mode == Mode::Skin {
            self.active_rig()?;
        }
        self.work.reset(Some(Tab::Motion));
        self.work.pane = pane.into();
        match pane {
            "machine" => {
                self.work.value = "Group".into();
                self.work.code = draft(&self.active_rig()?.motion.graph)?;
            }
            "retarget" => {
                self.work.code = draft(&art::Retarget {
                    prefix: "copy_".into(),
                    ..Default::default()
                })?;
            }
            _ => {
                self.work.value = "upper".into();
            }
        }
        self.relist()?;
        self.author_pick()
    }
    pub(super) fn author_pick(&mut self) -> Result<()> {
        if self.work.pane == "sequencer" {
            if let Some(i) = self.work.focus {
                let key = self.work.rows[i].key.clone();
                if key != self.work.cue_owner {
                    let index = self.cast_index()?;
                    self.work.code = draft(&self.production.player.plan.skills[index].script.cues)?;
                    self.work.cue_owner = key;
                    self.work.extra = self
                        .clip_names(index)
                        .keys()
                        .next()
                        .cloned()
                        .unwrap_or_default();
                }
            } else {
                self.work.cue_owner.clear();
                self.work.code.clear();
            }
        }
        Ok(())
    }
    fn cast_index(&self) -> Result<usize> {
        let id = self.work.key()?;
        self.production
            .player
            .plan
            .scene
            .casts
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| "Select an actor's skill".into())
    }
    fn clip_names(&self, index: usize) -> BTreeMap<String, u32> {
        let plan = &self.production.player.plan;
        let Some(actor) = plan
            .scene
            .actors
            .iter()
            .find(|a| Some(&a.id) == plan.scene.casts[index].actor.as_ref())
        else {
            return BTreeMap::new();
        };
        plan.rigs
            .iter()
            .filter(|((atlas, _), _)| atlas == &actor.atlas)
            .flat_map(|(_, rig)| {
                rig.motion
                    .clips
                    .iter()
                    .map(|(name, clip)| (name.clone(), clip.duration_ms))
            })
            .collect()
    }
    pub(super) fn author_rows(&self) -> Result<Vec<Row>> {
        match self.work.pane.as_str() {
            "machine" => {
                let rig = self.active_rig()?;
                let g = &rig.motion.graph;
                Ok(g.states
                    .iter()
                    .map(|(name, state)| {
                        Row::new(
                            name,
                            g.path(name).join("  /  "),
                            state
                                .points
                                .iter()
                                .map(|v| v.clip.as_str())
                                .collect::<Vec<_>>()
                                .join(" · "),
                            format!(
                                "→ {}",
                                g.transitions
                                    .iter()
                                    .filter(|t| g.matches(&t.from, name))
                                    .count()
                            ),
                            if g.leaf(&g.entry) == Some(name) {
                                MINT
                            } else {
                                BLUE
                            },
                        )
                    })
                    .collect())
            }
            "retarget" => {
                let rig = self.active_rig()?;
                Ok(rig
                    .joints
                    .iter()
                    .enumerate()
                    .map(|(i, j)| {
                        let pair = self
                            .work
                            .mapping
                            .as_ref()
                            .and_then(|m| m.report.joints.iter().find(|p| p.to == j.name));
                        let text = pair.map_or_else(
                            || {
                                j.parent
                                    .map_or("—".into(), |k| rig.joints[k as usize].name.clone())
                            },
                            |p| format!("{} → {}   ·   ×{:.3}", p.from, p.to, p.scale),
                        );
                        Row::new(
                            i,
                            &j.name,
                            text,
                            format!("#{i}"),
                            if pair.is_some() { MINT } else { BLUE },
                        )
                    })
                    .collect())
            }
            "sequencer" => {
                let p = &self.production.player.plan;
                Ok(p.scene
                    .casts
                    .iter()
                    .enumerate()
                    .filter_map(|(i, v)| {
                        let actor = v.actor.as_ref()?;
                        let count = p.skills[i].script.cues.len();
                        Some(Row::new(
                            &v.id,
                            format!("{actor}  /  {}", v.id),
                            &v.skill,
                            format!("t{}  ·  ×{count}", v.start),
                            if self.clip_names(i).is_empty() {
                                WARM
                            } else {
                                MINT
                            },
                        ))
                    })
                    .collect())
            }
            _ => Err("Unknown animation authoring panel".into()),
        }
    }

    pub(super) fn author_sheet(&self, s: &mut Sheet) -> Result<()> {
        let w = &self.work;
        let mut ready = true;
        match w.pane.as_str() {
            "machine" => {
                let rig = self.active_rig()?;
                s.title = self.skin.name();
                s.field = "group-key".into();
                s.extra = "branch-root".into();
                s.subtitle = rig
                    .joints
                    .iter()
                    .map(|j| j.name.as_str())
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                let status = parse::<art::MotionGraph>(&w.code).and_then(|g| {
                    g.validate(&rig.motion)?;
                    s.pair("state", format!("{}    ·    ×{}", g.entry, g.states.len()));
                    for (key, p) in &g.groups {
                        s.line(
                            "hierarchy",
                            format!("{} → {}    ·    ×{}", key, p.entry, p.children.len()),
                            MINT,
                        );
                    }
                    for (key, p) in &g.regions {
                        let mask = p
                            .root
                            .map_or(Some("*"), |id| {
                                rig.joints.get(id as usize).map(|j| j.name.as_str())
                            })
                            .ok_or("Missing mask joint")?;
                        s.line(
                            "parallel",
                            format!("{}    ·    {}    /    {}", key, p.graph.entry, mask),
                            PLUM,
                        );
                    }
                    for t in &g.transitions {
                        s.pair(
                            "transition",
                            format!("{} → {}    ·    {:?}", t.from, t.to, t.gate),
                        );
                    }
                    Ok(())
                });
                if let Err(e) = status {
                    s.line("problem", e, WARM);
                    ready = false;
                }
                s.action(
                    "wrap-states",
                    ready && !w.value.is_empty() && w.current().is_some(),
                );
                s.action(
                    "layer-states",
                    ready && !w.value.is_empty() && w.current().is_some(),
                );
            }
            "retarget" => {
                s.title = self.skin.name();
                s.field = "motion-source".into();
                s.extra = "motion-layer".into();
                if let Some(m) = &w.mapping {
                    let r = &m.report;
                    s.subtitle = m.source.clone();
                    s.line(
                        "mapped",
                        format!("{} / {}", r.joints.len(), self.active_rig()?.joints.len()),
                        MINT,
                    );
                    s.pair("keys", r.keys);
                    s.pair("cue-count", r.cues);
                    for key in &r.clips {
                        s.line(
                            if r.replaced.contains(key) {
                                "replace-clip"
                            } else {
                                "new-clip"
                            },
                            key,
                            if r.replaced.contains(key) { WARM } else { BLUE },
                        );
                    }
                } else {
                    ready = false;
                    if let Err(e) = parse::<art::Retarget>(&w.code) {
                        s.line("problem", e, WARM);
                    }
                    s.pair("source", &w.value);
                }
                s.action("open-rig", true);
                s.action("inspect-map", !w.value.is_empty());
            }
            "sequencer" => {
                s.field = "slot-name".into();
                s.extra = "section-clip".into();
                let Ok(i) = self.cast_index() else {
                    return Ok(());
                };
                let plan = &self.production.player.plan;
                let cast = &plan.scene.casts[i];
                s.title = format!("{}   /   {}", cast.id, cast.skill);
                let clips = self.clip_names(i);
                s.subtitle = clips.keys().cloned().collect::<Vec<_>>().join("  ·  ");
                s.pair(
                    "skill-users",
                    plan.scene
                        .casts
                        .iter()
                        .filter(|v| v.skill == cast.skill && cast.skill.ends_with(".xrskill"))
                        .count()
                        .max(1),
                );
                let status = parse::<Vec<Marker>>(&w.code).and_then(|cues| {
                    let mut skill = plan.skills[i].script.clone();
                    skill.cues = cues;
                    skill.validate()?;
                    for m in &skill.cues {
                        match &m.action {
                            Action::Montage(v) => {
                                s.line(
                                    "montage",
                                    format!(
                                        "t{}  /  {}    →    {}",
                                        m.tick + cast.start,
                                        v.slot,
                                        v.entry
                                    ),
                                    MINT,
                                );
                                for (name, sec) in &v.sections {
                                    s.pair(
                                        "section",
                                        format!(
                                            "{name} / {}    ·    {}t ×{:.2}    →    {}",
                                            sec.clip,
                                            sec.ticks,
                                            sec.speed,
                                            sec.next.as_deref().unwrap_or("—")
                                        ),
                                    );
                                    for b in &sec.branches {
                                        s.line("rule", format!("{:?} → {}", b.gate, b.to), PLUM);
                                    }
                                }
                            }
                            Action::StopSlot { slot, fade_ticks } => s.pair(
                                "stop-slot",
                                format!(
                                    "t{} / {}   ·   {}t",
                                    m.tick + cast.start,
                                    slot,
                                    fade_ticks
                                ),
                            ),
                            _ => s.pair(
                                "marker",
                                format!("t{}   ·   {}", cast.start + m.tick, pose::json(&m.action)),
                            ),
                        }
                    }
                    Ok(())
                });
                if let Err(e) = status {
                    s.line("problem", e, WARM);
                    ready = false;
                }
                s.action("append-section", ready && clips.contains_key(&w.extra));
                s.action("stop-action", ready);
            }
            _ => return Err("Unknown motion page".into()),
        }
        s.action(
            "apply-motion",
            ready && !(self.mode == Mode::Stage && self.production.player.baked()),
        );
        s.action("reload-def", true);
        s.action("undo", true);
        s.action("redo", true);
        Ok(())
    }

    fn group_motion(&mut self, parallel: bool) -> Result<()> {
        let w = &self.work;
        let mut g: art::MotionGraph = parse(&w.code)?;
        let mut children = w.checked.clone();
        let entry = w.key()?.to_string();
        children.insert(entry.clone());
        let name = w.value.trim().to_owned();
        let rig = self.active_rig()?;
        g.validate(&rig.motion)?;
        if children.iter().any(|k| !g.states.contains_key(k)) {
            return Err("Select existing states".into());
        }
        if parallel {
            if g.regions.contains_key(&name) {
                return Err("Choose a new parallel region name".into());
            }
            let root = if w.extra.trim().is_empty() {
                None
            } else {
                Some(
                    rig.joints
                        .iter()
                        .position(|j| j.name == w.extra)
                        .ok_or("Choose a valid joint mask")? as u16,
                )
            };
            let sub = art::MotionGraph {
                entry,
                states: g
                    .states
                    .iter()
                    .filter(|(k, _)| children.contains(*k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                transitions: g
                    .transitions
                    .iter()
                    .filter(|e| children.contains(&e.from) && children.contains(&e.to))
                    .cloned()
                    .collect(),
                ..Default::default()
            };
            g.regions.insert(
                name,
                art::MotionRegion {
                    graph: sub,
                    root,
                    parameter: None,
                    mode: art::MixMode::CrossFade,
                },
            );
        } else {
            if g.contains_node(&name) {
                return Err("Choose a new group name".into());
            }
            for parent in g.groups.values_mut() {
                if !parent.children.is_disjoint(&children) {
                    if !children.is_subset(&parent.children) {
                        return Err("Group direct siblings together".into());
                    }
                    parent.children.retain(|k| !children.contains(k));
                    parent.children.insert(name.clone());
                    if children.contains(&parent.entry) {
                        parent.entry = name.clone();
                    }
                }
            }
            if children.contains(&g.entry) {
                g.entry = name.clone();
            }
            g.groups.insert(name, art::StateGroup { entry, children });
        }
        g.validate(&rig.motion)?;
        self.work.code = draft(&g)?;
        Ok(())
    }
    fn prepare_transfer(&mut self) -> Result<()> {
        let w = &self.work;
        let spec: art::Retarget = parse(&w.code)?;
        let source = sprites::Project::open_document(Path::new(&w.value))?.0;
        let (key, rig) = source
            .recipe
            .layers
            .iter()
            .find_map(|(k, l)| {
                l.skin
                    .as_ref()
                    .filter(|_| w.extra.is_empty() || w.extra == *k)
                    .map(|s| (k, s))
            })
            .ok_or("Choose a source layer with a skeleton")?;
        let (bank, report) = spec.prepare(rig, self.active_rig()?)?;
        self.work.mapping = Some(Mapping {
            bank,
            report,
            source: key.clone(),
        });
        Ok(())
    }
    fn add_section(&mut self, stop: bool) -> Result<()> {
        let i = self.cast_index()?;
        let w = &self.work;
        let skill = &self.production.player.plan.scene.casts[i];
        if w.cue_owner != skill.id {
            return Err("Reload the selected skill".into());
        }
        let tick = (self.tick as u32).saturating_sub(skill.start);
        let slot = w.value.trim().to_owned();
        let mut cues: Vec<Marker> = parse(&w.code)?;
        if stop {
            cues.push(Marker {
                tick,
                action: Action::StopSlot {
                    slot,
                    fade_ticks: 5,
                },
            });
        } else {
            let ms = self
                .clip_names(i)
                .get(&w.extra)
                .copied()
                .ok_or("Choose an available clip")?;
            let ticks = (u64::from(ms) * u64::from(seq::HZ))
                .div_ceil(1000)
                .clamp(1, 36000) as u32;
            let mut section = Section {
                clip: w.extra.clone(),
                ticks,
                fade_out: 4,
                ..Default::default()
            };
            let latest = cues.iter_mut().rev().find_map(|q| match &mut q.action {
                Action::Montage(v) if q.tick == tick && v.slot == slot => Some(v),
                _ => None,
            });
            if let Some(m) = latest {
                let mut tail = m.entry.clone();
                let mut seen = BTreeSet::new();
                loop {
                    if !seen.insert(tail.clone()) {
                        return Err("Choose a different slot or edit the loop directly".into());
                    }
                    let s = m.sections.get(&tail).ok_or("Missing section")?;
                    if let Some(t) = &s.next {
                        tail = t.clone();
                    } else {
                        break;
                    }
                }
                let key = (1..=129)
                    .map(|i| format!("part{i}"))
                    .find(|k| !m.sections.contains_key(k))
                    .ok_or("Too many sections")?;
                section.fade_in = ticks.min(4);
                m.sections.get_mut(&tail).ok_or("Missing section")?.next = Some(key.clone());
                m.sections.insert(key, section);
            } else {
                cues.push(Marker {
                    tick,
                    action: Action::Montage(Montage {
                        slot,
                        priority: 0,
                        entry: "part1".into(),
                        sections: [("part1".into(), section)].into(),
                    }),
                });
            }
        }
        cues.sort_by_key(|v| v.tick);
        self.work.code = draft(&cues)?;
        Ok(())
    }

    pub(super) fn author_command(&mut self, op: &str) -> Result<()> {
        let pane = self.work.pane.clone();
        match (pane.as_str(), op) {
            ("machine", "work-wrap-states" | "work-layer-states") => {
                self.group_motion(op == "work-layer-states")?
            }
            ("retarget", "work-inspect-map") => {
                self.work.mapping = None;
                self.prepare_transfer()?;
            }
            ("sequencer", "work-append-section" | "work-stop-action") => {
                self.add_section(op == "work-stop-action")?
            }
            (_, "work-apply-motion") => {
                match pane.as_str() {
                    "machine" => {
                        let graph = parse(&self.work.code)?;
                        self.skin.rig_edit(move |skin| {
                            skin.motion.graph = graph;
                            Ok(())
                        })?;
                        self.work.checked.clear();
                    }
                    "retarget" => {
                        let motion = self
                            .work
                            .mapping
                            .as_ref()
                            .ok_or("Preview joint mapping first")?
                            .bank
                            .clone();
                        self.skin.rig_edit(move |skin| {
                            skin.motion = motion;
                            Ok(())
                        })?;
                        self.work.mapping = None;
                    }
                    "sequencer" => {
                        let id = self.cast_index()?;
                        if self.work.cue_owner != self.work.key()? {
                            return Err("Reload the selected skill".into());
                        }
                        let cues = parse(&self.work.code)?;
                        self.production.script(id, move |skill| {
                            skill.cues = cues;
                            Ok(())
                        })?;
                    }
                    _ => return Err("Unknown motion authoring operation".into()),
                }
                self.work.message = "motion-updated".into();
            }
            (_, "work-reload-def") => return self.change_author(&pane),
            _ => return Err("Invalid animation authoring command".into()),
        }
        Ok(())
    }
}
