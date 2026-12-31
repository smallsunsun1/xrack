use super::*;
use monitor::{Load, Monitor, Track};
use std::cmp::Reverse;
const ORDERS: [&str; 4] = ["severity", "peak", "events", "capacity"];

fn row(
    id: usize,
    name: &str,
    source: &str,
    limit: u32,
    live: u32,
    report: Option<&Load>,
    issues: u64,
) -> Row {
    let peak = report.map_or(live, |s| s.peak);
    let title = if issues > 0 {
        format!("!  {issues}      {name}")
    } else {
        name.into()
    };
    let detail = if let Some(stats) = report {
        format!(
            "{source}   ·   +{}    ↗{}    t{}",
            stats.born, stats.sent, stats.peak_at
        )
    } else {
        source.into()
    };
    let tone = if issues > 0 {
        WARM
    } else if peak > 0 && peak >= limit {
        PLUM
    } else {
        MINT
    };
    Row::new(id, title, detail, format!("{peak}  /  {limit}"), tone)
        .meter(peak.into(), limit.into())
}
fn counters(s: &mut Sheet, v: &Load) {
    s.reference(
        "high",
        format!("{}   ·   t{}", v.peak, v.peak_at),
        MINT,
        Link::Tick(v.peak_at),
    );
    s.pair(
        "born",
        format!("{}    /    {}    /    {}", v.born, v.impacts, v.sent),
    );
    s.line(
        "over",
        format!("{}    /    {}    /    {}", v.rejected, v.lost, v.invalid),
        if v.issues() > 0 { WARM } else { MINT },
    );
}
impl Session {
    fn track_index(&self) -> Option<usize> {
        if self.mode == Mode::Effect {
            return Some(0);
        }
        self.work
            .drill
            .or_else(|| self.work.key().ok()?.parse().ok())
    }
    fn track(&self) -> Option<&Track> {
        self.work.monitor.as_ref()?.tracks.get(self.track_index()?)
    }
    fn layer_index(&self) -> Option<usize> {
        (self.mode == Mode::Effect || self.work.drill.is_some())
            .then(|| self.work.key().ok()?.parse().ok())
            .flatten()
    }
    pub(super) fn monitor_rows(&self) -> Vec<Row> {
        let w = &self.work;
        let p = &self.production.player;
        let mut rows = vec![];
        let mut add = |line: Row, n: u32, live: u32, v: Option<&Load>, problems: u64| {
            let peak = v.map_or(live, |s| s.peak);
            let rank = match w.mode {
                1 => u64::from(peak),
                2 => v.map_or(0, |m| m.sent),
                3 => u64::from(n),
                _ => problems,
            };
            if w.facet == 0 || problems > 0 {
                rows.push((Reverse((rank, peak)), line));
            }
        };
        if self.mode == Mode::Effect || w.drill.is_some() {
            let clock = if self.mode == Mode::Effect {
                self.effect.timeline.state()
            } else {
                let Some(c) = w.drill.and_then(|i| p.instances().get(i)) else {
                    return vec![];
                };
                c
            };
            let track = if self.mode == Mode::Effect {
                w.monitor.as_ref().and_then(|v| v.tracks.first())
            } else {
                w.drill.and_then(|i| w.monitor.as_ref()?.tracks.get(i))
            };
            for (i, (v, now)) in clock
                .program()
                .emitters
                .iter()
                .zip(clock.emitter_stats())
                .enumerate()
            {
                let stats = track.and_then(|t| t.emitters.get(i)).map(|e| &e.load);
                let issues = stats.map_or(0, Load::issues);
                let desc = format!(
                    "{} / s    ·    {} Hz",
                    v.layer.rate,
                    clock.program().frequency
                );
                add(
                    row(i, &v.layer.name, &desc, v.count, now.alive, stats, issues),
                    v.count,
                    now.alive,
                    stats,
                    issues,
                );
            }
        } else {
            for (i, (v, c)) in p.plan.scene.casts.iter().zip(p.instances()).enumerate() {
                let track = w.monitor.as_ref().and_then(|v| v.tracks.get(i));
                let stats = track.map(|t| &t.load);
                let issues = track.map_or(0, Track::problems);
                let limit = c.program().count;
                let alive = c.stats().alive;
                add(
                    row(i, &v.id, &v.skill, limit, alive, stats, issues),
                    limit,
                    alive,
                    stats,
                    issues,
                );
            }
        }
        rows.sort_by_key(|(k, _)| *k);
        rows.into_iter().map(|(_, r)| r).collect()
    }
    pub(super) fn monitor_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        s.field = "range".into();
        s.mode = ORDERS[w.mode].into();
        s.facet = if w.facet == 0 { "systems" } else { "broken" }.into();
        let has = w.current().is_some();
        let stage = self.mode == Mode::Stage;
        s.preview = stage;
        s.action("capture", true);
        s.action("peak", has && self.track().is_some());
        s.action(
            "issue",
            has && self.track().is_some_and(|t| {
                self.layer_index()
                    .and_then(|i| t.emitters.get(i))
                    .map_or_else(|| t.problems() > 0, |e| e.load.issues() > 0)
            }),
        );
        if stage {
            s.action(
                if w.drill.is_some() { "up" } else { "drill" },
                has || w.drill.is_some(),
            );
            s.action(
                if w.solo.is_some() { "show-all" } else { "solo" },
                has || w.solo.is_some(),
            );
        }
        s.action("locate", has);
        if let Some(report) = &w.monitor {
            s.plot(
                report
                    .frames
                    .iter()
                    .map(|f| (f.tick, f.live as f32, f.problems > 0)),
            );
            let peak = report.frames.iter().map(|f| f.live).max().unwrap_or(0);
            s.line(
                "system",
                format!(
                    "{}    /    {peak}    /    {}",
                    report.tracks.len(),
                    report.total()
                ),
                if report.total() > 0 { WARM } else { MINT },
            );
        }
        if let Some(row) = w.current() {
            s.title = row.title.clone();
            s.subtitle = row.description.clone();
        }
        if let Some(i) = w.solo {
            s.line("solo", &self.production.player.plan.scene.casts[i].id, PLUM);
        }
        if let Some(t) = self.track() {
            if let Some(layer) = self.layer_index().and_then(|i| t.emitters.get(i)) {
                s.subtitle = format!("{}    ·    {}", t.name, t.path);
                counters(s, &layer.load);
                s.pair(
                    "capacity",
                    format!("{} / {}", layer.capacity, layer.requested),
                );
            } else {
                counters(s, &t.load);
            }
            if let Some(frame) = w
                .monitor
                .as_ref()
                .and_then(|r| r.frames.iter().find(|v| v.tick == self.tick))
            {
                s.line(
                    "instant",
                    format!(
                        "{}   /   {}   /   {}",
                        frame.live, frame.born, frame.problems
                    ),
                    if frame.problems > 0 { WARM } else { BLUE },
                );
            }
            s.pair("substeps", t.substeps);
            for (k, v) in &t.fallback {
                s.line("fallback", format!("{k}   ×{v}"), WARM);
            }
            for (k, v) in &t.received {
                s.pair("received", format!("{k}   ×{v}"));
            }
            for (k, v) in &t.outgoing {
                s.pair("sent", format!("{k}   ×{v}"));
            }
        } else if let Some(r) = w.current() {
            s.pair("now", &r.amount);
        }
    }
    pub(super) fn debug_system(&mut self, op: &str) -> Result<()> {
        let stage = self.mode == Mode::Stage;
        let track = self.track_index();
        match op {
            "work-capture" => {
                let (from, to) =
                    self.work
                        .range(if stage { self.duration() } else { 1_000_000 })?;
                let report = if stage {
                    Monitor::stage(&mut self.production.player, from as u32, to as u32)?
                } else {
                    Monitor::effect(&self.effect, from, to)?
                };
                self.work.monitor = Some(report);
                self.work.focus = None;
                self.work.page = 0;
            }
            "work-mode" => {
                self.work.mode = (self.work.mode + 1) % ORDERS.len();
                self.work.focus = None;
                self.work.page = 0;
            }
            "work-facet" => {
                self.work.facet = 1 - self.work.facet;
                self.work.focus = None;
                self.work.page = 0;
            }
            "work-peak" | "work-issue" => {
                let t = self.track().ok_or("Capture a range first")?;
                let layer = self.layer_index().and_then(|k| t.emitters.get(k));
                let tick = if op == "work-peak" {
                    layer.map_or(t.load.peak_at, |e| e.load.peak_at)
                } else {
                    layer
                        .and_then(|v| v.load.first_issue)
                        .unwrap_or_else(|| t.stop())
                };
                self.seek(tick)?;
            }
            "work-drill" | "work-up" if stage => {
                self.work.drill = if op == "work-drill" {
                    Some(track.ok_or("Choose a system")?)
                } else {
                    None
                };
                self.work.focus = None;
                self.work.query.clear();
                self.work.page = 0;
                self.work.facet = 0;
            }
            "work-solo" | "work-show-all" if stage => {
                self.work.solo = if op == "work-solo" {
                    Some(track.ok_or("Choose a system")?)
                } else {
                    None
                };
                if self.work.solo.is_none() {
                    self.production.player.draw()?;
                }
            }
            "work-locate" => {
                if stage {
                    let i = track.ok_or("Select a cast first")?;
                    self.production
                        .select(self.production.player.plan.scene.actors.len() + i + 1)?;
                } else {
                    let i = self.layer_index().ok_or("Select an emitter")?;
                    self.effect.select(i * 4)?;
                    self.inspect = true;
                }
                self.close_work()?;
            }
            _ => return Err("Unknown profiler operation".into()),
        }
        if let Some(i) = self.work.solo {
            self.production.player.draw_instances(|k| k == i)?;
        }
        Ok(())
    }
}
