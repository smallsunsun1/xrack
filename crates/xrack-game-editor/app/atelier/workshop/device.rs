//! Live samples from the registered players, independent of offline CPU
//! replay. Device intervals can arrive after the displayed simulation tick.
use super::*;
use effects::{DeviceProfile, Interval, Player};

#[derive(Default)]
pub(super) struct Live {
    pub device: bool,
    pub running: bool,
    pub drain: u8,
    pub profiles: Vec<DeviceProfile>,
    pub selected: Option<(usize, effects::SlotSample)>,
    pub reference: Option<Vec<u64>>,
}
fn time(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |ns| format!("{:.2} µs", ns * 0.001))
}
fn bytes(v: u64) -> String {
    if v >= 1 << 20 {
        format!("{:.2} MiB", v as f64 / 1048576.)
    } else {
        format!("{:.1} KiB", v as f64 / 1024.)
    }
}
fn profile_json(name: &str, r: &DeviceProfile) -> serde_json::Value {
    let b = r.bytes;
    let series = |scope| {
        let stats = r.stats(scope);
        json!({"count":stats.count,"total_ns":(stats.count>0).then_some(stats.total_ns),"min_ns":stats.min_ns,"max_ns":stats.max_ns,"mean_ns":stats.mean_ns()})
    };
    json!({
        "instance":name,"backend":r.backend.map(|v|format!("{v:?}")),"requested":r.requested,"simulated":r.simulated,
        "timestamps":r.supported,"pending":r.pending,"dropped":r.skipped,
        "simulation_mean_ns":r.average_ns(Interval::Simulation),"draw_mean_ns":r.average_ns(Interval::Draw),
    "statistics":{"simulation":series(Interval::Simulation),"draw":series(Interval::Draw)},
        "resident_bytes":{"particles":b.particles,"trails":b.trails,"events":b.events,"work":b.work,"tables":b.tables,"fluid":b.fluid,"meshes":b.meshes,"image_payload":b.images,"total":b.total()},
        "intervals":r.samples.iter().map(|s|json!({"sequence":s.sequence,"scope":format!("{:?}",s.scope),"from":s.from,"tick":s.tick,"ns":s.nanoseconds})).collect::<Vec<_>>(),
    })
}
impl Session {
    fn players(&self) -> &[Player] {
        if self.mode == Mode::Stage {
            &self.production.player.players
        } else {
            std::slice::from_ref(&self.effect.player)
        }
    }
    fn player_name(&self, i: usize) -> String {
        if self.mode == Mode::Stage {
            self.production.player.plan.scene.casts[i].id.clone()
        } else {
            self.effect.name()
        }
    }
    pub(super) fn stop_profile(&mut self) {
        if self.work.live.device {
            for p in self.players() {
                p.profile(false);
            }
            self.work.live = Live::default();
        }
    }
    pub(super) fn set_device(&mut self) -> Result<()> {
        if self.work.tab != Some(Tab::Monitor) {
            return Err("Open FX monitor to sample the device".into());
        }
        self.work.live.device = true;
        self.work.live.drain = 4;
        self.work.mode = 0;
        self.work.facet = 0;
        self.work.page = 0;
        self.work.drill = None;
        self.work.query.clear();
        for p in self.players() {
            p.profile(true);
        }
        self.gpu_refresh()
    }
    pub(super) fn gpu_refresh(&mut self) -> Result<()> {
        let rows = self
            .players()
            .iter()
            .map(Player::device_profile)
            .collect::<Result<_>>()?;
        self.work.live.profiles = rows;
        self.relist()?;
        self.work.live.selected = None;
        if let Ok(i) = self
            .work
            .key()
            .and_then(|v| v.parse::<usize>().map_err(err))
            && let Some(player) = self.players().get(i)
            && let Ok(slot) = self.work.extra.trim().parse::<u32>()
            && let Some(sample) = player.sample_slot(Some(slot))?
        {
            self.work.live.selected = Some((i, sample));
        }
        Ok(())
    }
    pub(super) fn gpu_rows(&self) -> Vec<Row> {
        let mut rows = self
            .work
            .live
            .profiles
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let a = r.average_ns(Interval::Simulation);
                let b = r.average_ns(Interval::Draw);
                let rank = match self.work.mode {
                    0 => a,
                    1 => b,
                    _ => Some(r.bytes.total() as f64),
                };
                let badge = if self.work.mode == 2 {
                    bytes(r.bytes.total())
                } else {
                    time(rank)
                };
                let desc = format!(
                    "{}   t{} / {}    ·    {}   +   {}    ·    {}",
                    r.backend.map_or("—".into(), |k| format!("{k:?}")),
                    r.simulated,
                    r.requested,
                    time(a),
                    time(b),
                    bytes(r.bytes.total())
                );
                (
                    rank,
                    Row::new(
                        i,
                        self.player_name(i),
                        desc,
                        badge,
                        if r.skipped != 0 {
                            WARM
                        } else if r.backend.is_none() {
                            BLUE
                        } else {
                            MINT
                        },
                    ),
                )
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| b.0.unwrap_or(-1.).total_cmp(&a.0.unwrap_or(-1.)));
        let max = rows.first().and_then(|v| v.0).unwrap_or_default().max(1.);
        rows.into_iter()
            .map(|(t, mut row)| {
                row.fraction = (t.unwrap_or_default() / max) as f32;
                row
            })
            .collect()
    }
    pub(super) fn gpu_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        let live = &w.live;
        s.preview = true;
        s.mode = ["compute-time", "draw-time", "residency"][w.mode % 3].into();
        s.extra = "slot".into();
        let active = w.current().is_some();
        s.action(if live.running { "freeze" } else { "live" }, true);
        s.action("probe", true);
        s.action("gpu-pin", active);
        if self.mode == Mode::Stage {
            s.action(
                if w.solo.is_some() { "show-all" } else { "solo" },
                active || w.solo.is_some(),
            );
        }
        s.action("locate", active);
        s.action("reset-device", true);
        let Ok(i) = w.key().and_then(|v| v.parse::<usize>().map_err(err)) else {
            return;
        };
        let Some(row) = live.profiles.get(i) else {
            return;
        };
        s.title = self.player_name(i);
        s.subtitle = format!(
            "t{} / {}    {}    ·    {}",
            row.simulated,
            row.requested,
            row.backend.map_or("—".into(), |v| format!("{v:?}")),
            bytes(row.bytes.total())
        );
        if !row.supported {
            s.line(
                if row.backend.is_some() {
                    "no-timestamps"
                } else {
                    "no-device"
                },
                "—",
                WARM,
            );
        }
        for (code, scope) in [
            ("compute-time", Interval::Simulation),
            ("draw-time", Interval::Draw),
        ] {
            let sample = row.latest(scope);
            let detail = if let Some(sample) = sample {
                format!(
                    "{}   ·   t{}–{}    ·   Ø {}  ×{}",
                    time(Some(sample.nanoseconds)),
                    sample.from,
                    sample.tick,
                    time(row.average_ns(scope)),
                    row.stats(scope).count
                )
            } else {
                "—".into()
            };
            s.line(
                code,
                detail,
                if scope == Interval::Simulation {
                    MINT
                } else {
                    PLUM
                },
            );
        }
        let b = row.bytes;
        s.line(
            "residency",
            format!(
                "{}    /    Σ {}",
                bytes(b.total()),
                bytes(live.profiles.iter().map(|v| v.bytes.total()).sum())
            ),
            MINT,
        );
        if let Some(before) = live.reference.as_ref().and_then(|v| v.get(i)) {
            s.pair(
                "delta",
                format!("{:+.1} KiB", (b.total() as f64 - *before as f64) / 1024.),
            );
        }
        if let Some((id, slot)) = &live.selected
            && *id == i
        {
            s.pair(
                "slot",
                format!(
                    "#{}    ·    t{}    ·    {} alive",
                    slot.slot.unwrap_or_default(),
                    slot.tick,
                    slot.stats.alive
                ),
            );
            if let Some(p) = &slot.particle {
                s.pair("world", format!("{:.2?}", p.position()));
                s.pair("velocity", format!("{:.2?}", p.velocity()));
            }
        }
        s.pair(
            "buffers",
            format!(
                "{}  /  {}  /  {}",
                bytes(b.particles),
                bytes(b.trails),
                bytes(b.events)
            ),
        );
        s.pair(
            "work-bytes",
            format!(
                "{}  /  {}  /  {}",
                bytes(b.work),
                bytes(b.tables),
                bytes(b.fluid)
            ),
        );
        s.pair(
            "art-bytes",
            format!("{}  /  {}", bytes(b.images), bytes(b.meshes)),
        );
        s.pair(
            "readbacks",
            format!(
                "{}   /   {}   /   {}",
                row.simulation.count + row.draw.count,
                row.pending,
                row.skipped
            ),
        );
        s.pair("clock", format!("t{} / t{}", row.simulated, row.requested));
    }
    pub(super) fn gpu_json(&self) -> serde_json::Value {
        let d = &self.work.live;
        json!({"scope":"GPU command intervals","players":d.profiles.iter().enumerate().map(|(i,p)|profile_json(&self.player_name(i),p)).collect::<Vec<_>>(),
            "baseline_bytes":d.reference,
            "probe":d.selected.as_ref().map(|(i,p)|json!({"index":i,"slot":p.slot,"tick":p.tick,"stats":p.stats,"particle":p.particle}))})
    }
    pub(super) fn advance_device(&mut self, steps: u32) -> Result<()> {
        let stage = self.mode == Mode::Stage;
        if stage {
            let t = (self.tick + u64::from(steps)).min(self.production.duration());
            self.production.seek(t)?;
            self.tick = self.production.tick();
            if self.tick >= self.production.duration() {
                self.work.live.running = false;
            }
            if let Some(solo) = self.work.solo {
                self.production.player.draw_instances(|i| i == solo)?;
            }
        } else {
            let stop = self.effect.play(steps)?;
            self.tick = self.effect.timeline.cursor();
            if stop {
                self.work.live.running = false;
            }
        }
        Ok(())
    }
    pub(super) fn live_pulse(&mut self, ui: &mut AtelierDesk, dt: f64) -> Result<()> {
        if self.work.live.running && dt > 0. && dt.is_finite() {
            self.work.fraction += dt.min(0.25) * f64::from(self.frequency());
            let steps = self.work.fraction.floor().min(16.) as u32;
            if steps == 0 {
                return Ok(());
            }
            self.work.fraction -= f64::from(steps);
            self.advance_device(steps)?;
            self.publish(ui, false)?;
        } else {
            self.work.live.drain = self.work.live.drain.saturating_sub(1);
        }
        self.gpu_refresh()?;
        self.publish_work(ui)
    }
    pub(super) fn device_command(&mut self, op: &str) -> Result<()> {
        let i = self.work.key().ok().and_then(|v| v.parse::<usize>().ok());
        match op {
            "work-live" => {
                if self.mode == Mode::Stage && self.tick == self.duration() {
                    self.scrub_work(0)?;
                }
                self.work.live.running = true;
                self.work.fraction = 0.;
            }
            "work-freeze" => self.work.live.running = false,
            "work-probe" => self.advance_device(1)?,
            "work-reset-device" => {
                self.stop_profile();
                self.set_device()?;
            }
            "work-gpu-pin" => {
                self.work.live.reference = Some(
                    self.work
                        .live
                        .profiles
                        .iter()
                        .map(|p| p.bytes.total())
                        .collect(),
                )
            }
            "work-mode" => {
                self.work.mode = (self.work.mode + 1) % 3;
                self.work.focus = None;
                self.work.page = 0;
            }
            "work-solo" | "work-show-all" if self.mode == Mode::Stage => {
                self.work.solo = if op == "work-solo" { i } else { None };
                self.production
                    .player
                    .draw_instances(|n| self.work.solo.is_none_or(|k| n == k))?;
            }
            "work-locate" => {
                if self.mode == Mode::Stage {
                    self.production.select(
                        1 + self.production.player.plan.scene.actors.len()
                            + i.ok_or("Choose an instance")?,
                    )?;
                }
                self.inspect = true;
                return self.close_work();
            }
            _ => return Err("Unknown device inspection command".into()),
        }
        self.work.live.drain = 4;
        self.gpu_refresh()
    }
}

impl Session {
    pub(in super::super) fn release_measurement(&self) {
        if let Some(p) = &self.work.gallery.preview {
            p.release();
        }
        if self.mode == Mode::Stage {
            self.production.registration.release_canvas();
            self.production.player.stage.borrow_mut().release_device();
            for p in self.players() {
                p.release_device();
            }
        } else if self.mode == Mode::Effect {
            self.effect.registration.release_canvas();
            self.effect.player.release_device();
        }
    }
    /// Explicit offscreen measurement runs the real UI render path, warming
    /// the resident players before advancing. Wait only for this offline read.
    pub(in super::super) fn measure_effects(&mut self, count: u32) -> Result<()> {
        use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
        if !(1..=240).contains(&count) {
            return Err("Measure between 1 and 240 presented samples".into());
        }
        self.set_device()?;
        let mut ui = AtelierDesk::new();
        self.language(&mut ui)?;
        self.publish(&mut ui, true)?;
        ui.set_playing(false);
        let weak = ui.as_weak();
        let mut renderer = pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
        .map_err(err)?;
        let mut scene = PreviewScene::new(Box::new(ui));
        scene.snapshot_at_scale(&mut renderer, 1).map_err(err)?;
        for p in self.players() {
            p.profile(false);
            p.profile(true);
        }
        for _ in 0..count {
            if self.mode == Mode::Stage && self.tick == self.duration() {
                break;
            }
            self.advance_device(1)?;
            let mut window = weak.upgrade().ok_or("Closed probe window")?;
            self.publish(&mut window, false)?;
            scene.snapshot_at_scale(&mut renderer, 1).map_err(err)?;
        }
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(err)?;
        self.gpu_refresh()?;
        if !self.work.extra.is_empty() {
            renderer
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(err)?;
            self.gpu_refresh()?;
        }

        self.work.live.drain = 0;
        self.release_measurement();
        Ok(())
    }
}
