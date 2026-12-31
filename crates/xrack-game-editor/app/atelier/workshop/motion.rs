use super::*;
use animation::{Moment, Trace};

const BREAKS: [&str; 4] = ["any-stop", "transition", "marker", "action"];
fn description(frame: &Moment) -> String {
    let mut values = Vec::new();

    if frame.changed {
        if let Some(j) = &frame.joint {
            if j.edges.is_empty() {
                values.push(j.part.clone());
            }
            for v in &j.edges {
                values.push(format!(
                    "{} → {}    ·    {:?}",
                    v.rule.from, v.rule.to, v.rule.gate
                ));
            }
        } else {
            values.push("—".into());
        }
    }
    for marker in &frame.cues {
        values.push(format!(
            "{} / {}",
            marker.marker.clip, marker.marker.cue.name
        ));
    }
    for action in &frame.actions {
        values.push(format!("{} / {:?}", action.clip, action.phase));
    }
    values.join("    ·    ")
}
impl Session {
    pub(super) fn prepare_motion(&mut self) -> Result<()> {
        self.work.probes = if self.mode == Mode::Skin {
            let choices = self.skin.probe_targets();
            if !choices.is_empty() {
                self.skin.begin_probe()?;
            }
            choices
        } else {
            let p = &self.production.player.plan;
            let mut out = Vec::new();
            for a in &p.scene.actors {
                if a.sprite.is_none()
                    && let Some(book) = p.books.get(&a.atlas)
                {
                    out.extend(targets(book, &a.id, None, &a.sequence));
                }
            }
            out
        };
        Ok(())
    }
    pub(super) fn active_trace(&self) -> Option<&Trace> {
        self.work.motion.as_ref().filter(|t| {
            self.work.facet == 1 || self.work.current().is_some_and(|r| r.key == t.target.key())
        })
    }
    pub(super) fn motion_rows(&self) -> Vec<Row> {
        let w = &self.work;
        if w.facet == 1
            && let Some(trace) = &w.motion
        {
            return trace
                .frames
                .iter()
                .filter(|f| f.breakpoint(w.mode))
                .map(|f| {
                    let name = f.joint.as_ref().map_or("—", |v| v.state.as_str());
                    Row::new(
                        f.tick,
                        format!("t{}    {name}", f.tick),
                        description(f),
                        format!("{} ms", f.tick * 1000 / 60),
                        if !f.cues.is_empty() { WARM } else { MINT },
                    )
                })
                .collect();
        }
        w.probes
            .iter()
            .map(|p| {
                let count = w
                    .motion
                    .as_ref()
                    .filter(|v| &v.target == p)
                    .map(|v| v.frames.iter().filter(|v| v.breakpoint(w.mode)).count());
                Row::new(
                    p.key(),
                    &p.joint,
                    format!("{}   /   {}", p.actor, p.layer),
                    count.map_or(String::new(), |n| format!("◆   {n}")),
                    if count.is_some() { MINT } else { BLUE },
                )
            })
            .collect()
    }
    pub(super) fn motion_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        let t = self.active_trace();
        let target = if w.facet == 1 {
            t.map(|v| &v.target)
        } else {
            w.focus.and_then(|i| w.probes.get(i))
        };
        let Some(target) = target else {
            return;
        };
        s.title = format!("{}    /    {}", target.actor, target.joint);
        s.subtitle = target.layer.clone();
        s.preview = true;
        s.facet = if w.facet == 0 { "joints" } else { "stops" }.into();
        s.field = "range".into();
        s.mode = BREAKS[w.mode].into();
        s.action("capture", true);
        let points = |f: &&Moment| f.breakpoint(w.mode);
        s.action(
            "previous-stop",
            t.is_some_and(|t| t.frames.iter().filter(points).any(|f| f.tick < self.tick)),
        );
        s.action(
            "next-stop",
            t.is_some_and(|t| t.frames.iter().filter(points).any(|f| f.tick > self.tick)),
        );
        let sample = t.and_then(|t| t.frames.iter().find(|f| f.tick == self.tick));
        s.action("pin", sample.is_some_and(|f| f.joint.is_some()));
        s.action("at-pin", w.reference.is_some());
        s.action("locate", true);
        let Some(trace) = t else {
            s.pair("source", &target.actor);
            s.pair("joint", &target.joint);
            return;
        };
        s.plot(trace.frames.iter().map(|v| {
            (
                v.tick,
                v.joint.as_ref().map_or(0., |j| j.angle),
                v.breakpoint(w.mode),
            )
        }));
        let mut previous = None;
        let stride = trace.frames.len().div_ceil(180).max(1);
        for f in trace.frames.iter().step_by(stride) {
            let next = f.joint.as_ref().map(|j| self.project(j.at));
            if let (Some(old), Some(at)) = (previous, next) {
                line(&mut s.overlay, old, at);
            }
            previous = next;
        }
        if let Some(f) = sample {
            for (name, slot) in &f.slots {
                let text = slot.active.as_ref().map_or_else(
                    || format!("{name}   ·   ×{}", slot.layers()),
                    |q| {
                        format!(
                            "{name} / {}    ·    {}    ·    {}/{}",
                            q.name,
                            q.section.clip,
                            f.tick.saturating_sub(u64::from(q.start)),
                            q.section.ticks
                        )
                    },
                );
                s.line("montage", text, PLUM);
            }
            if let Some(j) = &f.joint {
                let at = self.project(j.at);
                let end = self.project(j.tip);
                line(&mut s.overlay, at, end);
                s.dot(at, MINT, 4.);
                s.dot(end, WARM, 3.);
                s.line(
                    "state",
                    format!(
                        "{}   ·   {} ms",
                        if j.path.len() > 1 {
                            j.path.join(" / ")
                        } else {
                            j.state.clone()
                        },
                        j.elapsed_ms
                    ),
                    MINT,
                );
                for (name, profile) in &j.regions {
                    s.line(
                        "parallel",
                        format!(
                            "{}   ·   {}   ·   {} ms    ×{:.2}",
                            name,
                            j.region_paths[name].join(" / "),
                            profile.elapsed_ms,
                            profile.weight
                        ),
                        PLUM,
                    );
                }
                s.pair(
                    "world",
                    format!("{:.2}, {:.2} px    ·    {:.2}°", j.at[0], j.at[1], j.angle),
                );
                if let Some(pin) = &w.reference
                    && let Some(other) = &pin.joint
                {
                    let q = self.project(other.at);
                    s.dot(q, PLUM, 4.);
                    let [x, y] = difference(j.at, other.at);
                    let deg = (j.angle - other.angle + 180.).rem_euclid(360.) - 180.;
                    s.line(
                        "delta",
                        format!("t{}   Δ {:.2}, {:.2} px   /   {deg:.2}°", pin.tick, x, y),
                        PLUM,
                    );
                }

                for edge in &j.edges {
                    let v = &edge.rule;
                    s.line(
                        if edge.hit.interrupted {
                            "interrupted"
                        } else {
                            "transition"
                        },
                        format!(
                            "{}{} → {}    ·    {} ms    ·    #{}",
                            edge.region
                                .as_ref()
                                .map_or_else(String::new, |r| format!("{r} / ")),
                            v.from,
                            v.to,
                            edge.hit.at_ms,
                            edge.hit.edge
                        ),
                        WARM,
                    );
                    s.pair("rule", format!("{:?}", v.gate));
                    s.pair(
                        "fade",
                        format!("{} / {} ms / {:?}", v.priority, v.fade_ms, v.interrupt),
                    );
                }
                for cue in &f.cues {
                    let owner = cue
                        .cast
                        .and_then(|i| self.production.player.plan.scene.casts.get(i))
                        .map_or(&target.actor, |a| &a.id);

                    let detail = match &cue.marker.track {
                        art::CueTrack::Clip => cue.slot.as_ref().map_or_else(String::new, |s| {
                            format!(" / {s} / {}", cue.section.as_deref().unwrap_or(""))
                        }),
                        art::CueTrack::Region(region) => format!(" / {region}"),
                        art::CueTrack::Overlay(layer) => format!(" / #{layer}"),
                    };
                    s.line(
                        "marker",
                        format!(
                            "{owner}{detail}   ·   {:?}   /   {}",
                            cue.marker.cue.kind, cue.marker.cue.name
                        ),
                        WARM,
                    );
                }
                for a in &f.actions {
                    s.line("action", format!("{}  ·   {:?}", a.clip, a.phase), WARM);
                }
                for (v, mask) in j.layers.iter().zip(&j.masks) {
                    let key = if v.masked {
                        "masked"
                    } else if !v.keyed {
                        "unkeyed"
                    } else {
                        "mix"
                    };
                    s.line(
                        key,
                        format!(
                            "{}    {} ms    {:.0}% → {:.0}%    {}    {:?}",
                            v.layer.clip,
                            v.layer.time_ms,
                            v.layer.weight * 100.,
                            v.contribution * 100.,
                            mask.as_deref().unwrap_or("*"),
                            v.layer.mode
                        ),
                        if v.masked { WARM } else { MINT },
                    );
                }
                for (k, value) in &j.inputs {
                    s.pair("parameter", format!("{k}   {value:.3}"));
                }
                s.pair(
                    "solve",
                    format!(
                        "IK {}    ·    Spring {}",
                        u8::from(j.constrained),
                        u8::from(j.secondary)
                    ),
                );
            } else {
                s.line("gap", format!("t{}", f.tick), WARM);
            }
        }
        s.pair("stops", trace.frames.iter().filter(points).count());
    }
    pub(super) fn motion_pick(&mut self) -> Result<()> {
        if self.work.facet == 1 {
            let t = self.work.key()?.parse().map_err(err)?;
            self.seek(t)?;
        } else if self.active_trace().is_none() {
            self.work.reference = None;
        }
        Ok(())
    }
    pub(super) fn debug_motion(&mut self, op: &str) -> Result<()> {
        let w = &self.work;
        let trace = self.active_trace();
        match op {
            "work-capture" => {
                let target = if w.facet == 1 {
                    trace.map(|t| &t.target)
                } else {
                    w.focus.and_then(|i| w.probes.get(i))
                }
                .ok_or("Choose a rig joint")?
                .clone();
                let (from, to) = w.range(if self.mode == Mode::Stage {
                    self.duration()
                } else {
                    36000
                })?;
                let trace = if self.mode == Mode::Stage {
                    Trace::stage(&mut self.production.player, target, from as u32, to as u32)?
                } else {
                    Trace::sprite(&self.skin, target, from as u32, to as u32)?
                };
                self.work.motion = Some(trace);
                self.work.reference = None;
                if !(from..=to).contains(&self.tick) {
                    self.seek(from)?;
                }
            }
            "work-mode" => self.work.mode = (w.mode + 1) % BREAKS.len(),
            "work-facet" => {
                let key = trace
                    .ok_or("Capture the selected joint first")?
                    .target
                    .key();
                self.work.facet = 1 - self.work.facet;
                self.work.query.clear();
                self.work.page = 0;
                self.relist()?;
                if self.work.facet == 0 {
                    self.work.focus_key(&key)?;
                }
            }
            "work-previous-stop" | "work-next-stop" => {
                let trace = trace.ok_or("Capture a joint first")?;
                let mut candidates = trace.frames.iter().filter(|v| v.breakpoint(w.mode));
                let next = if op == "work-next-stop" {
                    candidates.find(|v| v.tick > self.tick)
                } else {
                    candidates.rfind(|v| v.tick < self.tick)
                };
                let tick = next.ok_or("No breakpoint in this direction")?.tick;
                self.seek(tick)?;
                if self.work.facet == 1 {
                    let _ = self.work.focus_key(&tick.to_string());
                }
            }
            "work-pin" => {
                self.work.reference = Some(
                    trace
                        .and_then(|t| {
                            t.frames
                                .iter()
                                .find(|f| f.tick == self.tick && f.joint.is_some())
                        })
                        .ok_or("Seek to a visible joint")?
                        .clone(),
                )
            }
            "work-at-pin" => self.seek(w.reference.as_ref().ok_or("Pin a pose first")?.tick)?,
            "work-locate" => {
                let target = if w.facet == 1 {
                    trace.map(|t| &t.target)
                } else {
                    w.focus.and_then(|i| w.probes.get(i))
                }
                .ok_or("Choose a joint")?
                .clone();
                if self.mode == Mode::Stage {
                    self.production.locate(&target.actor)?;
                } else {
                    let rig = self
                        .skin
                        .batch_source()
                        .0
                        .recipe
                        .layers
                        .get(&target.layer)
                        .and_then(|r| r.skin.as_ref())
                        .ok_or("Missing active rig")?;
                    self.skin.joint = rig
                        .joints
                        .iter()
                        .position(|v| v.name == target.joint)
                        .ok_or("Missing selected bone")?;
                }
                self.close_work()?;
            }
            _ => return Err("Unknown motion command".into()),
        }
        Ok(())
    }
}
