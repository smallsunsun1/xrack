//! The inspector clock is a silent scrub. It never advances through an
//! armed stop, even if several simulation ticks fall in one UI pulse.
use super::*;

impl Session {
    fn inspect_span(&self) -> Result<(u64, u64)> {
        let w = &self.work;
        match w.tab {
            Some(Tab::Motion) => {
                if let Some(trace) = self.active_trace()
                    && let (Some(a), Some(b)) = (trace.frames.first(), trace.frames.last())
                {
                    return Ok((a.tick, b.tick));
                }
            }
            Some(Tab::Space) => return Ok((0, self.duration())),
            Some(Tab::Monitor) => {
                if let Some(report) = &w.monitor {
                    return Ok((report.from, report.to));
                }
            }
            _ => {}
        }
        Err("Capture a range first".into())
    }
    fn next_stop(&self, end: u64) -> u64 {
        let w = &self.work;
        let after = self.tick;
        match w.tab {
            Some(Tab::Motion) => self.active_trace().and_then(|t| {
                t.frames
                    .iter()
                    .find(|v| v.tick > after && v.breakpoint(w.mode))
                    .map(|v| v.tick)
            }),
            Some(Tab::Monitor) => w.monitor.as_ref().and_then(|t| {
                t.frames
                    .iter()
                    .find(|v| v.tick > after && v.problems != 0)
                    .map(|v| v.tick)
            }),
            Some(Tab::Space) => w.focus.and_then(|i| w.spatial.get(i)).and_then(|p| {
                let plan = &self.production.player.plan;
                let start = plan.scene.casts[p.cast].start;
                plan.skills[p.cast]
                    .script
                    .cues
                    .iter()
                    .map(|c| u64::from(start + c.tick + 1))
                    .filter(|&t| t > after)
                    .min()
            }),
            _ => None,
        }
        .unwrap_or(end)
        .min(end)
    }
    pub(super) fn scrub_work(&mut self, t: u64) -> Result<()> {
        self.seek(t)?;
        if let Some(solo) = self.work.solo {
            self.production.player.draw_instances(|i| i == solo)?;
        }
        if self.work.tab == Some(Tab::Motion) && self.work.facet == 1 {
            let _ = self.work.focus_key(&t.to_string());
        }
        Ok(())
    }
    pub(super) fn transport(&mut self, op: &str) -> Result<()> {
        let (from, to) = self.inspect_span()?;
        if op == "work-run" {
            if self.work.goal.take().is_some() {
                return Ok(());
            }
            if !(from..to).contains(&self.tick) {
                self.scrub_work(from)?;
            }
            if self.tick < to {
                self.work.goal = Some(self.next_stop(to));
            }
            self.work.fraction = 0.;
            return Ok(());
        }
        let next = if op == "work-step-back" {
            self.tick.saturating_sub(1)
        } else {
            self.tick.saturating_add(1)
        };
        self.scrub_work(next.clamp(from, to))
    }
    pub(in super::super) fn pulse_work(&mut self, ui: &mut AtelierDesk, dt: f64) -> Result<()> {
        self.poll_assets(ui)?;
        self.poll_gallery(ui)?;
        if self.work.gallery_running() {
            return self.pulse_gallery(ui, dt);
        }
        self.poll_copy(ui)?;
        match self.poll_catalog() {
            Ok(true) => self.publish_work(ui)?,
            Err(e) => {
                ui.set_work_busy(false);
                return Err(e);
            }
            _ => {}
        }

        if self.work.live.device && (self.work.live.running || self.work.live.drain > 0) {
            return self.live_pulse(ui, dt);
        }
        let Some(goal) = self.work.goal else {
            return Ok(());
        };
        if !dt.is_finite() || dt <= 0. {
            return Ok(());
        }
        self.work.fraction += dt.min(0.25) * f64::from(self.frequency());
        let n = (self.work.fraction.floor() as u64).min(16);
        if n == 0 {
            return Ok(());
        }
        self.work.fraction -= n as f64;
        let next = (self.tick + n).min(goal);
        self.work.goal = None;
        self.scrub_work(next)?;
        if next < goal {
            self.work.goal = Some(goal);
        }
        self.publish(ui, false)?;
        self.publish_work(ui)
    }
}
