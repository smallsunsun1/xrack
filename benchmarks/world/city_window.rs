//! Native-window combined simulation, streaming and presentation benchmark.
mod district;
use clap::Parser;
use std::{path::PathBuf, time::Instant};

#[derive(Clone, Copy, clap::ValueEnum, PartialEq)]
enum Effect {
    Wind,
    Transmission,
    Sheen,
    Indirect,
    SoftShadows,
}
#[derive(Parser)]
struct Options {
    /// Fresh directory for --cook, existing city package otherwise.
    #[arg(long)]
    world: PathBuf,
    #[arg(long)]
    cook: bool,
    /// Persistent drive on a contiguous map (also specify when cooking).
    #[arg(long,conflicts_with_all=["synchronous","cuts","interval"])]
    travel: bool,
    /// Publish a ring of height fields with matching rigid collision.
    #[arg(long,requires_all=["travel","cook"])]
    relief: bool,
    /// Two independent observers in an irregular-density 2D world.
    #[arg(long, conflicts_with_all=["travel","cuts","interval","synchronous"])]
    grid: bool,
    /// Fly through merged city blocks using GPU-selected geometry pages.
    #[arg(long, conflicts_with_all=["travel","grid","cuts","interval","synchronous"])]
    geometry: bool,
    /// Select a resident, whole-level or clustered path per proxy. Includes
    /// pinned vertices, in KiB of expanded GPU vertices per batch.
    #[arg(long,requires="geometry",conflicts_with_all=["cook","clusters","resident_geometry","geometry_pages"],value_parser=clap::value_parser!(u32).range(1..=164063))]
    geometry_kib: Option<u32>,
    /// Combine the pinned and detail vertex budgets of all merged blocks.
    #[arg(long,requires="geometry",conflicts_with_all=["cook","clusters","resident_geometry","geometry_pages","geometry_kib"],value_parser=clap::value_parser!(u32).range(1..=164063))]
    geometry_total_kib: Option<u32>,
    /// Predict translation for clustered meshes. Never changes the drawn pose.
    #[arg(long, requires="geometry", conflicts_with_all=["cook","resident_geometry"],value_parser=clap::value_parser!(u32).range(1..=500))]
    lookahead_ms: Option<u32>,
    /// Use independently refinable, boundary-preserving cluster groups.
    #[arg(long, requires = "geometry", conflicts_with = "resident_geometry")]
    clusters: bool,
    /// Pool physical refinement slots across all twelve blocks.
    #[arg(long, requires = "clusters", conflicts_with = "cook")]
    shared_pages: bool,
    /// Build same-frame depth from the exact selected cluster geometry.
    #[arg(long, requires = "clusters", conflicts_with = "cook")]
    cluster_hiz: bool,
    /// Amortize cluster Hi-Z using GPU rejection feedback.
    #[arg(long, requires = "clusters", conflicts_with_all = ["cook","cluster_hiz"])]
    adaptive_hiz: bool,
    /// One prepass and reduction for all visible cluster batches.
    #[arg(long, requires = "clusters", conflicts_with_all = ["cook","cluster_hiz","adaptive_hiz"])]
    viewport_hiz: bool,
    /// Request fine directional shadow pages at the lighting focus.
    #[arg(long, requires = "clusters", conflicts_with = "cook")]
    virtual_shadows: bool,
    /// Bake co-parent groups where a single proxy would break a seam.
    #[arg(long, requires_all = ["clusters","cook"])]
    cluster_dag: bool,
    /// Upper bound for all page writes in this pool per renderer frame.
    #[arg(long,requires="geometry",default_value_t=192,value_parser=clap::value_parser!(u32).range(1..=768))]
    pool_uploads: u32,
    /// A/B control. Install every LOD before the first frame.
    #[arg(long, requires = "geometry", conflicts_with = "cook")]
    resident_geometry: bool,
    /// Fine pages per merged asset. The coarse root always stays resident.
    #[arg(long,requires="geometry",default_value_t=160,value_parser=clap::value_parser!(u32).range(1..=4096))]
    geometry_pages: u32,
    #[arg(long,requires="geometry",default_value_t=16,value_parser=clap::value_parser!(u32).range(1..=64))]
    geometry_uploads: u32,
    /// Disable HLOD on the same route; keep streaming boundaries unchanged.
    #[arg(long, requires = "grid", conflicts_with = "cook")]
    full_detail: bool,
    /// Keep the row limit fixed instead of using frame feedback.
    #[arg(long, requires = "grid", conflicts_with = "cook")]
    fixed_budget: bool,
    /// Predict the scripted sources 200 ms ahead. Never activates them early.
    #[arg(long, requires = "grid", conflicts_with = "cook")]
    predict: bool,
    /// GPU wind, leaf transmission, fabric sheen, filtered local shadows and responsive indirect light.
    #[arg(long, requires = "travel", conflicts_with = "cook")]
    enhanced: bool,
    /// Reuse four GPU visibility masks per receiver cell for local soft shadows.
    #[arg(long, requires = "travel", conflicts_with = "cook")]
    cached_soft_shadows: bool,
    /// Conservative per-light bins. Uncertain directions keep all four pixel samples.
    /// Default for enhanced quality is 12. Set 0 to disable the cache.
    #[arg(long,requires="travel",conflicts_with_all=["cook","cached_soft_shadows"],value_parser=city_load::parse_shadow_bins)]
    shadow_bins: Option<u8>,
    /// Use the color index in directional shadow passes for comparison.
    #[arg(long)]
    color_shadow_indices: bool,
    /// Select enhanced passes independently for quality and cost comparisons.
    #[arg(long, requires="travel", conflicts_with_all=["cook","enhanced"],value_enum,value_delimiter=',')]
    effects: Vec<Effect>,
    /// Number of outstanding native frames on the driving route.
    #[arg(long,requires="travel",conflicts_with="cook",default_value_t=2,value_parser=clap::value_parser!(u8).range(1..=2))]
    in_flight: u8,
    /// Wait for a GPU slot before preparing the next frame.
    #[arg(long, requires = "travel", conflicts_with = "cook")]
    late_prepare: bool,
    /// Schedule the next input sample using recent GPU retirement and CPU costs on Metal.
    #[arg(long)]
    late_input: bool,
    /// Optional window frame-rate cap. Zero follows display cadence.
    #[arg(long,requires="travel",conflicts_with="cook",default_value_t=0,value_parser=clap::value_parser!(u16).range(0..=1000))]
    limit_hz: u16,
    /// Sample the scripted camera from a periodic input clock just before drawing.
    #[arg(long,requires="travel",conflicts_with="cook",value_parser=clap::value_parser!(u32).range(1..=1000))]
    input_hz: Option<u32>,
    /// Add 3,072 runtime pedestrians and simulate suspension on 128 vehicles.
    #[arg(long, requires = "travel", conflicts_with = "cook")]
    stress: bool,
    /// Mark this measurement as user-initiated without keeping the Mac awake.
    #[cfg(target_os = "macos")]
    #[arg(long, conflicts_with = "cook")]
    activity: bool,
    /// Compare the normal membership-change rebuild with retained GPU slots.
    #[arg(long, requires = "travel", conflicts_with = "pages")]
    rebuild: bool,
    /// Number of 128 metre boundaries in one direction.
    #[arg(long,requires="travel",default_value_t=4,value_parser=clap::value_parser!(u32).range(1..=41))]
    span: u32,
    #[arg(long,requires="travel",default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=100))]
    laps: u32,
    /// Camera vehicle speed in metres per second.
    #[arg(long,requires="travel",default_value_t=96,value_parser=clap::value_parser!(u32).range(1..=128))]
    speed: u32,
    /// Bound scenery commits per frame. Eight commits an entire section.
    #[arg(long,requires="travel",default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=8))]
    pages: u8,
    #[arg(long)]
    report: Option<PathBuf>,
    #[arg(long = "4k")]
    uhd: bool,
    /// Load on the owner thread at the boundary for an A/B control.
    #[arg(long)]
    synchronous: bool,
    /// Also log Metal command-buffer timings on macOS.
    #[arg(long)]
    gpu: bool,
    /// One cut every N seconds, then one last interval after the last cut.
    #[arg(long,default_value_t=4,value_parser=clap::value_parser!(u32).range(2..=20))]
    interval: u32,
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u32).range(0..=9))]
    cuts: u32,
}
fn main() -> Result<(), String> {
    let mut opt = Options::parse();
    opt.shadow_bins =
        city_load::shadow_bins(opt.shadow_bins, opt.enhanced, opt.cached_soft_shadows);
    if opt.cook {
        let t = Instant::now();
        let world = if opt.geometry {
            district::buildings::cook(&opt.world, opt.clusters, opt.cluster_dag)
        } else if opt.grid {
            district::grid::cook(&opt.world)
        } else if opt.travel {
            route::cook(&opt.world, opt.relief)
        } else {
            district::bake(&opt.world, district::DISTRICTS)
        }
        .map_err(|e| e.to_string())?;
        println!(
            "cells={} objects={} bytes={} cook_ms={}",
            world.cells().len(),
            world.cells().iter().map(|c| c.objects.len()).sum::<usize>(),
            world.cells().iter().map(|c| c.payload.bytes).sum::<u64>(),
            t.elapsed().as_millis()
        );
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if opt.activity {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let process = NSProcessInfo::processInfo();
        let activity = process.beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            &NSString::from_str("Measuring the XRack city window"),
        );
        let result = run(opt);
        // SAFETY: this is exactly the retained token returned above by
        // the same NSProcessInfo object, ended once on this thread.
        unsafe {
            process.endActivity(&activity);
        }
        return result;
    }
    run(opt)
}
use city_ui::CityProbe;
use district::{Ready, Simulation, route};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, mpsc},
    time::Duration,
};
use tokio::runtime::{Builder, Handle};
use xrack::{
    engine::{Authored, GameRuntime, MemoryLimits, RenderWorld},
    game::{GameHost, content::Snapshot},
    platform::{FrameProfileOptions, GameWindowOptions, PresentationProfile, run_game_window},
};

// Bound the telemetry queue, including multi-minute drives. Never block
// a frame on file I/O and never silently discard samples.
struct Recording {
    channel: Option<mpsc::SyncSender<String>>,
    writer: Option<tokio::task::JoinHandle<Result<(), String>>>,
    frames: u64,
}
impl Recording {
    fn start(
        handle: &Handle,
        path: Option<&std::path::Path>,
        header: &'static str,
    ) -> Result<Self, String> {
        let Some(dir) = path else {
            return Ok(Self {
                channel: None,
                writer: None,
                frames: 0,
            });
        };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = std::fs::File::create(dir.join("city.csv")).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::sync_channel::<String>(256);
        let task = handle.spawn_blocking(move || {
            use std::io::Write;
            let mut writer = std::io::BufWriter::new(file);
            writeln!(writer, "{header}").map_err(|e| e.to_string())?;
            for row in rx {
                writeln!(writer, "{row}").map_err(|e| e.to_string())?;
            }
            writer.flush().map_err(|e| e.to_string())
        });
        Ok(Self {
            channel: Some(tx),
            writer: Some(task),
            frames: 0,
        })
    }
    fn push(&mut self, record: String) -> Result<(), String> {
        if let Some(channel) = &self.channel {
            channel
                .try_send(record)
                .map_err(|e| format!("recording incomplete: {e}"))?;
        }
        self.frames += 1;
        Ok(())
    }
    fn finish(&mut self, pool: &tokio::runtime::Runtime) -> Result<(), String> {
        self.channel.take();
        if let Some(writer) = self.writer.take() {
            pool.block_on(writer).map_err(|e| e.to_string())??;
        }
        Ok(())
    }
}

type Loading = mpsc::Receiver<Result<Ready, String>>;
struct Session {
    origin: Instant,
    start: Option<Instant>,
    last: Option<Instant>,
    current: u32,
    travel: Option<route::Travel>,
    previous_bytes: u64,
    previous_writes: u64,
    snapshot: Arc<Snapshot>,
    runtime: GameRuntime<Simulation>,
    pool: Handle,
    loading: Option<Loading>,
    spare: Option<xrack::ecs::World>,
    target: Duration,
    opt: Options,
    report: Recording,
    previous_static: u64,
    finished: bool,
    error: Option<String>,
    contacts: usize,
    last_draw: u64,
}

fn note(scene: &Ready) {
    println!(
        "district={} cells={} bytes={} read_us={} build_us={} project_us={}",
        scene.index,
        scene.cells,
        scene.source_bytes,
        scene.read.as_micros(),
        scene.build.as_micros(),
        scene.project.as_micros()
    );
}
impl Session {
    fn open(opt: Options, pool: Handle) -> Result<Self, String> {
        let start = Instant::now();
        let snapshot = Arc::new(Snapshot::open(&opt.world).map_err(|e| e.to_string())?);
        if snapshot
            .cells()
            .iter()
            .map(|e| e.objects.len())
            .sum::<usize>()
            != district::DISTRICTS as usize * city_load::POPULATION
        {
            return Err("expected a complete city package".into());
        }
        let mut render = RenderWorld::default();
        if opt.cached_soft_shadows && !opt.enhanced && !opt.effects.contains(&Effect::SoftShadows) {
            return Err("Enable soft shadows before selecting the shadow cache".into());
        }
        let shadows = district::ShadowSettings {
            bins: opt.shadow_bins,
            cached: opt.cached_soft_shadows,
            color_indices: opt.color_shadow_indices,
        };
        district::register(&mut render, "moving-city", opt.travel, opt.stress, shadows)?;
        let (runtime, travel) = if opt.travel {
            let (rt, drive) = route::Travel::open(
                &snapshot,
                render,
                route::Course {
                    stress: opt.stress,
                    span: opt.span,
                    laps: opt.laps,
                    speed: opt.speed,
                },
            )?;
            (rt, Some(drive))
        } else {
            let scene = district::load(&snapshot, 0, render.schema())?;
            note(&scene);
            let host = Simulation::new(scene.drivers).map_err(|e| e.to_string())?;
            render.publish(&scene.app.world, scene.projection, MemoryLimits::default())?;
            let mut rt = GameRuntime::new(scene.app.attach_host(host));
            rt.render = render;
            (rt, None)
        };
        println!(
            "initial_us={} residents={} batches={} reservation={:?}",
            start.elapsed().as_micros(),
            runtime.app.world.len() - 1,
            runtime.render.batches().count(),
            runtime.render.reservation()
        );
        let columns = concat!(
            "at_us,district,elapsed_us,switch_us,admit_us,late_us,tick,steps,dropped_us,",
            "simulation_us,extract_us,visible_slots,inspected,updated,bodies,grounded,",
            "draws,visible,poses,casters,buffer_bytes,callback_us,",
            "position_mm,center,applied,waiting_frames,prepare_us,prior_actor_bytes,prior_actor_writes,reconciled,prior_static_bytes,simulation_start_us,camera_input_us,camera_sample_us,input_hz,terrain_tiles,translated"
        );
        let report = Recording::start(&pool, opt.report.as_deref(), columns)?;
        Ok(Self {
            origin: Instant::now(),
            start: None,
            last: None,
            current: 0,
            travel,
            previous_bytes: 0,
            previous_writes: 0,
            snapshot,
            runtime,
            pool,
            loading: None,
            spare: None,
            target: Duration::from_secs(u64::from(opt.interval)),
            opt,
            report,
            previous_static: 0,
            finished: false,
            error: None,
            contacts: 0,
            last_draw: 0,
        })
    }
    fn transition(&mut self, elapsed: Duration) -> Result<(u128, u128, u128), String> {
        if self.current >= self.opt.cuts {
            return Ok((0, 0, 0));
        }
        let index = self.current + 1;
        if !self.opt.synchronous
            && self.loading.is_none()
            && elapsed + Duration::from_secs(1) >= self.target
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let snapshot = self.snapshot.clone();
            let schema = self.runtime.render.schema();
            let spare = self.spare.take().unwrap_or_default();
            self.pool.spawn_blocking(move || {
                let _ = tx.send(district::load_into(&snapshot, index, schema, spare));
            });
            self.loading = Some(rx);
        }
        if elapsed < self.target {
            return Ok((0, 0, 0));
        }
        if self.contacts != 8 {
            return Err(format!(
                "district {} has only {} grounded vehicles",
                self.current, self.contacts
            ));
        }
        let start = Instant::now();
        let scene = if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(result) => result?,
                Err(mpsc::TryRecvError::Empty) => return Ok((0, 0, 0)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("city loading worker stopped".into());
                }
            }
        } else {
            district::load_into(
                &self.snapshot,
                index,
                self.runtime.render.schema(),
                self.spare.take().unwrap_or_default(),
            )?
        };
        self.loading = None;
        note(&scene);
        let admit = Instant::now();
        let host = Simulation::new(scene.drivers).map_err(|e| e.to_string())?;
        let old_id = self
            .runtime
            .app
            .world
            .query::<Authored>()
            .next()
            .ok_or("empty old world")?
            .0;
        let stats = self.runtime.render.publish(
            &scene.app.world,
            scene.projection,
            self.runtime.limits(),
        )?;
        if stats.inserted != city_load::POPULATION
            || stats.removed != city_load::POPULATION
            || stats.allocated != 0
            || stats.released != 0
            || self.runtime.render.slot(old_id).is_some()
        {
            return Err(format!("unexpected cross-district residency: {stats:?}"));
        }
        let mut previous = std::mem::replace(&mut self.runtime.app, scene.app.attach_host(host));
        previous.host.shutdown();
        self.spare = Some(previous.world.recycle());
        let late = elapsed.saturating_sub(self.target);
        self.contacts = 0;
        self.current = index;
        self.target += Duration::from_secs(u64::from(self.opt.interval));
        Ok((
            start.elapsed().as_micros(),
            admit.elapsed().as_micros(),
            late.as_micros(),
        ))
    }

    fn frame(&mut self, ui: &mut CityProbe) -> Result<(), String> {
        if self.finished {
            for (_, _, stats) in self.runtime.render.statistics() {
                if let Some(reason) = stats.last_error {
                    return Err(reason);
                }
                if self.travel.is_some() && stats.draws != self.report.frames {
                    return Err("Road simulation ended without its last GPU submission".into());
                }
            }
            println!("road_complete frames={}", self.report.frames);
            ui.set_finished(true);
            return Ok(());
        }
        let now = Instant::now();
        // The first draw can synchronously create driver pipelines. Keep it
        // in the raw window trace, but start the simulation clock afterwards.
        let (elapsed, dt) = match (self.start, self.last.replace(now)) {
            (Some(start), Some(last)) => (now.duration_since(start), now.duration_since(last)),
            (None, Some(_)) => {
                self.start = Some(now);
                (Duration::ZERO, Duration::ZERO)
            }
            _ => (Duration::ZERO, Duration::ZERO),
        };
        let (switch, admit, late) = if let Some(route) = &mut self.travel {
            let start = Instant::now();
            let n = route.update(
                &mut self.runtime,
                &self.snapshot,
                &self.pool,
                self.opt.rebuild,
                self.opt.pages as usize,
            )?;
            self.current = route.completed;
            let us = if n > 0 {
                start.elapsed().as_micros()
            } else {
                0
            };
            (us, us, 0)
        } else {
            self.transition(elapsed)?
        };
        let frame = self.runtime.advance(dt).map_err(|e| e.to_string())?;
        let mut distance = 0.;
        let mut center = 0;
        let mut applied = 0;
        let mut waiting = 0;
        let mut loaded = 0;
        let mut count = city_load::POPULATION;
        let mut bodies = 9;
        let mut tiles = 0;
        let finished = if let Some(route) = &mut self.travel {
            route.check(&self.runtime, frame.step.alpha)?;
            distance = route.distance;
            center = route.center;
            applied = route.applied;
            waiting = route.waited;
            loaded = route.loaded_us;
            tiles = route.terrain_count();
            bodies = route.course.dynamic() + 2 + tiles;
            count = route.course.active() + tiles;
            ui.set_travel(distance);
            if frame.render.reconciled && !self.opt.rebuild {
                return Err("unexpected full projection on road".into());
            }
            frame.time.tick as f64 * frame.time.delta.as_secs_f64()
                >= route.course.duration().as_secs_f64()
        } else {
            elapsed >= self.target && self.current == self.opt.cuts
        };
        let t = elapsed.as_secs_f32();
        let mut lights = city_load::lights(t);
        for light in &mut lights {
            light.position[2] -= distance as f32;
        }
        for (asset, _, gpu) in self.runtime.render.batches() {
            if self.opt.enhanced || !self.opt.effects.is_empty() {
                let enabled = |effect| self.opt.enhanced || self.opt.effects.contains(&effect);
                let effects = city_load::Effects {
                    wind: enabled(Effect::Wind),
                    transmission: enabled(Effect::Transmission),
                    sheen: enabled(Effect::Sheen),
                    indirect: enabled(Effect::Indirect),
                    soft_shadows: enabled(Effect::SoftShadows),
                };
                let kind = (asset as usize)
                    .checked_sub(1)
                    .and_then(|i| district::GROUPS.get(i))
                    .copied();
                effects.apply(gpu, kind, t)?;
            }
            if self.travel.is_some() {
                gpu.focus_lighting(Some([0., 11.5, -25. - distance as f32]))?;
            }
            gpu.set_lights(&lights)?;
        }
        ui.set_track(f64::from((0.49 * t).sin() * 1.65));
        let sample = self.origin.elapsed();
        let input = self.opt.input_hz.map(|hz| camera_input_time(sample, hz));
        let camera_time = input.map_or(t, |stamp| {
            let epoch = self
                .start
                .map(|s| s.duration_since(self.origin))
                .unwrap_or(sample);
            stamp.saturating_sub(epoch).as_secs_f32()
        });
        ui.set_pan(f64::from((0.68 * camera_time).sin() * 3.7));
        let mut visible = 0;
        let mut poses = 0;
        let mut casters = 0;
        let mut draws = u64::MAX;
        let mut static_bytes = 0;
        let mut bytes = 0;
        let mut writes = 0;
        for (key, _, s) in self.runtime.render.statistics() {
            if let Some(error) = s.last_error {
                return Err(error);
            }
            if (3..=6).contains(&key) {
                static_bytes += s.actor_bytes;
            }
            bytes += s.actor_bytes;
            writes += s.actor_uploads;
            visible += s.visible;
            if key <= 2 {
                poses += s.sampled_poses;
            }
            casters += s.native_shadow_casters;
            draws = draws.min(s.draws);
        }
        if self.travel.is_some() && draws != self.report.frames {
            return Err(format!(
                "GPU world did not draw every road frame: {draws} draws for {} frames at {distance} m",
                self.report.frames
            ));
        }
        let host = &self.runtime.app.host;
        self.contacts = self.contacts.max(host.grounded);
        if frame.render.visible != count
            || frame.render.batches != 7 + usize::from(tiles != 0)
            || frame.entities != count + 1
        {
            return Err(format!("incomplete city: {:?}", frame.render));
        }
        self.report.push(format!(
            concat!(
                "{},{},{},{},{},{},{},{},{},{},{},{},",
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}"
            ),
            elapsed.as_micros(),
            self.current,
            dt.as_micros(),
            switch,
            admit,
            late,
            frame.time.tick,
            frame.step.steps,
            frame.step.dropped.as_micros(),
            frame.simulation.as_micros(),
            frame.extraction.as_micros(),
            frame.render.visible,
            frame.render.inspected,
            frame.render.updated,
            host.physics.body_count(),
            host.grounded,
            draws,
            visible,
            poses,
            casters,
            frame.memory.buffer_bytes,
            now.elapsed().as_micros(),
            (distance * 1000.).round() as i64,
            center,
            applied,
            waiting,
            loaded,
            bytes.saturating_sub(self.previous_bytes),
            writes.saturating_sub(self.previous_writes),
            u8::from(frame.render.reconciled),
            static_bytes.saturating_sub(self.previous_static),
            now.duration_since(self.origin).as_micros(),
            input.unwrap_or_default().as_micros(),
            sample.as_micros(),
            self.opt.input_hz.unwrap_or_default(),
            tiles,
            frame.render.translated
        ))?;
        self.previous_static = static_bytes;
        self.previous_bytes = bytes;
        self.previous_writes = writes;
        if finished {
            if let Some(route) = &self.travel {
                route.finish(&self.runtime)?;
                println!(
                    "crossings={} ticks={} waited={} actor_bytes={} writes={}",
                    route.completed, route.route_tick, route.waited, bytes, writes
                );
            }
            let stats = self.runtime.render.statistics();
            let mut terrain_triangles = 0;
            for (key, _, s) in stats {
                println!(
                    "asset={key} device={} draws={} visible={} poses={} triangles={} shadows={} grid_updates={} bound_updates={}",
                    s.device,
                    s.draws,
                    s.visible,
                    s.sampled_poses,
                    s.color_triangles,
                    s.native_shadow_casters,
                    s.light_grid_updates,
                    s.shadow_bound_updates
                );
                // Terrain is a ring of individual tiles. A resident tile
                // behind the camera can have zero visible triangles.
                let tile = key >= 8;
                if tile {
                    terrain_triangles += s.color_triangles;
                }
                if s.draws < 2
                    || s.light_grid_updates == 0
                    || (!tile
                        && self.opt.shadow_bins.is_some()
                        && (s.shadow_bound_updates == 0 || s.shadow_grid_updates != 0))
                    || (!tile && (s.visible == 0 || s.light_peers != 6 || s.color_triangles == 0))
                {
                    return Err(format!("missing city GPU activity on {key}"));
                }
            }
            if (tiles > 0 && terrain_triangles == 0)
                || poses == 0
                || casters == 0
                || self.contacts != if self.opt.stress { 128 } else { 8 }
                || host.physics.body_count() != bodies
                || draws <= self.last_draw
            {
                return Err(format!(
                    "incomplete simulation: poses={poses} casters={casters} grounded={}",
                    self.contacts
                ));
            }
            // A close request can cancel the draw for this callback.
            // Verify its counters on the following animation pulse.
            self.finished = true;
            if self.travel.is_none() {
                ui.set_finished(true);
            }
        }
        self.last_draw = draws;
        Ok(())
    }
}

// Keep only the most recent sample, even if simulation missed several periods.
fn camera_input_time(elapsed: Duration, hz: u32) -> Duration {
    let hz = u128::from(hz);
    let tick = elapsed.as_nanos() * hz / 1_000_000_000;
    Duration::from_nanos((tick * 1_000_000_000).div_ceil(hz) as u64)
}

#[test]
fn camera_samples_never_lead_the_input_clock() {
    for hz in [1, 60, 120, 144, 1000] {
        for ns in [0, 1, 8_333_333, 8_333_334, 99_999_999_999, 100_000_000_000] {
            let now = Duration::from_nanos(ns);
            let sample = camera_input_time(now, hz);
            assert!(sample <= now);
            assert!((now - sample).as_nanos() * u128::from(hz) < 1_000_000_000);
        }
    }
}

fn run(opt: Options) -> Result<(), String> {
    if opt.geometry {
        return district::buildings::run(opt);
    }
    if opt.grid {
        return district::grid::run(opt);
    }
    let workers = Builder::new_current_thread()
        .max_blocking_threads(2)
        .build()
        .map_err(|e| e.to_string())?;
    let mut ui = CityProbe::new();
    ui.set_playing(true);
    ui.set_uhd(opt.uhd);
    ui.set_corridor(opt.travel);
    let window = GameWindowOptions {
        max_frames_in_flight: opt.in_flight,
        prepare_ahead: !opt.late_prepare,
        late_input: opt.late_input,
        frame_rate_limit: opt.limit_hz,
    };
    let mut profile = FrameProfileOptions {
        output: opt.report.clone(),
        presentation: if opt.gpu {
            PresentationProfile::PresentedAndGpu
        } else {
            PresentationProfile::Presented
        },
        ..Default::default()
    };
    let session = Session::open(opt, workers.handle().clone())?;
    profile.origin = Some(session.origin);
    ui.set_extensions(session.runtime.render.extensions());
    let data = Rc::new(RefCell::new(session));
    let state = data.clone();
    let _slot = ui.advance().connect_component(ui.as_weak(), move |ui, _| {
        let mut session = state.borrow_mut();
        if let Err(e) = session.frame(ui) {
            session.error = Some(e);
            ui.set_finished(true);
        }
    });
    run_game_window(ui, window, profile)?;
    let mut s = data.borrow_mut();
    s.report.finish(&workers)?;
    s.runtime.shutdown().map_err(|e| e.to_string())?;
    if let Some(e) = s.error.take() {
        return Err(e);
    }
    println!(
        "shutdown batches={} physics={}",
        s.runtime.render.batches().count(),
        s.runtime.app.host.physics.body_count()
    );
    if !s.finished
        || s.runtime.render.batches().count() != 0
        || s.runtime.app.host.physics.body_count() != 0
    {
        return Err("interrupted session or unreleased simulation".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack::{Value, engine::Model, game::transform::LocalTransform};
    use xrack_testing::{Size, UiDriver};

    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn window_clock_matches_interpreter_and_aot() -> Test {
        let prepared = xrack_compiler::prepare_preview(
            include_str!("../../tests/support/city/viewport.xr"),
            "city/viewport.xr",
            Default::default(),
        )?;
        let interpreted =
            xrack_interpreter::Program::from_module(&prepared.module)?.create("CityProbe")?;
        let mut native = CityProbe::new();
        assert!(!native.get_playing());
        let a = Rc::new(RefCell::new(vec![]));
        let b = Rc::new(RefCell::new(vec![]));
        let left = a.clone();
        let right = b.clone();
        let _one = native
            .advance()
            .connect(move |&dt| left.borrow_mut().push(dt));
        let _two = interpreted.connect("advance", move |args| {
            let [Value::Float(dt)] = args else {
                panic!("wrong frame signal")
            };
            right.borrow_mut().push(*dt);
        })?;
        native.set_playing(true);
        native.set_uhd(true);
        interpreted.set("playing", Value::Bool(true))?;
        interpreted.set("uhd", Value::Bool(true))?;
        let size = Size::new(1280., 720.);
        let mut compiled = UiDriver::headless(native, size);
        let mut dynamic = UiDriver::headless(interpreted, size);
        for ms in [1, 16, 32, 15] {
            compiled.advance_frame(Duration::from_millis(ms));
            dynamic.advance_frame(Duration::from_millis(ms));
            assert_eq!(*a.borrow(), *b.borrow());
        }
        assert!(a.borrow().len() >= 3);
        Ok(())
    }

    #[test]
    fn district_ids_traffic_and_residency_move_together() -> Test {
        let dir = tempfile::tempdir()?;
        let snapshot = district::bake(dir.path(), 2)?;
        assert_eq!(
            snapshot
                .cells()
                .iter()
                .map(|e| e.objects.len())
                .sum::<usize>(),
            200_000
        );
        assert!(district::bake(dir.path(), 2).is_err());
        let mut render = RenderWorld::default();
        district::register(&mut render, "city-test", false, false, Default::default())?;
        let first = district::load(&snapshot, 0, render.schema())?;
        let driver = first.drivers.dynamic[0];
        let start = first
            .app
            .world
            .get::<LocalTransform>(driver)
            .unwrap()
            .0
            .origin();
        let count = render.publish(&first.app.world, first.projection, MemoryLimits::default())?;
        assert_eq!((count.visible, count.allocated), (100_000, 7));
        let names = render.extensions();
        let mut runtime = GameRuntime::new(first.app.attach_host(Simulation::new(first.drivers)?));
        runtime.render = render;
        for _ in 0..8 {
            let f = runtime.step()?;
            assert!(!f.render.reconciled);
            assert!(f.render.inspected <= 1524);
            assert!(f.render.updated >= 1500);
        }
        assert_eq!(runtime.app.host.grounded, 8);
        assert_eq!(runtime.app.host.physics.body_count(), 9);
        let end = runtime
            .app
            .world
            .get::<LocalTransform>(driver)
            .unwrap()
            .0
            .origin();
        assert!((start.z - end.z).abs() > 0.001);
        assert_eq!(runtime.render.slot(driver).unwrap().asset, 7);
        assert!(district::load(&snapshot, 2, runtime.render.schema()).is_err());
        assert!(runtime.render.slot(driver).is_some());
        let second = district::load(&snapshot, 1, runtime.render.schema())?;
        let fresh = runtime.render.publish(
            &second.app.world,
            second.projection,
            MemoryLimits::default(),
        )?;
        assert_eq!(
            (
                fresh.inserted,
                fresh.removed,
                fresh.allocated,
                fresh.released
            ),
            (100_000, 100_000, 0, 0)
        );
        assert!(runtime.render.slot(driver).is_none());
        assert_eq!(names, runtime.render.extensions());
        assert!(
            second
                .app
                .world
                .query::<Authored>()
                .all(|(id, marker)| marker.key.0 >> 32 == 2
                    && runtime.render.slot(id).unwrap().asset
                        == second.app.world.get::<Model>(id).unwrap().prefab)
        );
        runtime.shutdown()?;
        assert_eq!(runtime.app.host.physics.body_count(), 0);
        assert_eq!(runtime.render.batches().count(), 0);
        Ok(())
    }

    #[test]
    fn cameras_and_receivers_survive_world_travel_in_both_backends() -> Test {
        use xrack::Component;
        let preview = xrack_compiler::prepare_preview(
            include_str!("../../tests/support/city/viewport.xr"),
            "city/viewport.xr",
            Default::default(),
        )?;
        let dynamic =
            xrack_interpreter::Program::from_module(&preview.module)?.create("CityProbe")?;
        let mut native = CityProbe::new();
        native.set_corridor(true);
        dynamic.set("corridor", Value::Bool(true))?;
        for distance in [0., 192., 256., 5400., 192., 17000.] {
            native.set_travel(distance);
            dynamic.set("travel", Value::Float(distance))?;
            for scene in [native.render_shared(), dynamic.render_shared()] {
                let view = scene.child_at(0).ok_or("missing viewport")?;
                let Some(xrack::PropertyRef::SceneObjects(m)) = view.properties.get("model") else {
                    return Err("missing hierarchy".into());
                };
                if distance > 16384. {
                    assert!(m.camera("camera", [1280., 720.]).is_none());
                    continue;
                }
                let camera = m.camera("camera", [1280., 720.]).ok_or("camera dropped")?;
                assert_eq!(
                    m.node_position("look").ok_or("lost camera target")?.z,
                    -20. - distance
                );
                assert_eq!(
                    m.node_position("park").ok_or("lost ground plane")?.z,
                    -190. - distance
                );
                assert_eq!(f64::from(camera.eye_position()[2]), 8. - distance);
                assert_eq!(m.objects().len(), 4);
            }
        }
        Ok(())
    }

    #[test]
    fn incompatible_pages_and_unpublished_ecs_writes_cannot_evict_live_actors() -> Test {
        use xrack::{
            ecs::World,
            engine::{RenderStyle, StaticPage, StaticPlacement},
            game::{FixedTime, partition::PersistentId},
        };
        let mut render = RenderWorld::default();
        district::register(&mut render, "route-test", false, false, Default::default())?;
        let schema = render.schema();
        let item = |id, prefab| StaticPlacement {
            source: Authored {
                key: PersistentId(id),
                cell: [0, 0],
            },
            model: Model {
                prefab,
                transform: district::pose([id as f64, 0., 0.], 0., 1.),
            },
            style: RenderStyle::default(),
        };
        let time = FixedTime {
            tick: 0,
            delta: district::STEP,
        };
        let mut w = World::new();
        assert!(schema.prepare_page(vec![item(1, 5), item(1, 5)]).is_err());
        let mut page =
            StaticPage::spawn(&mut w, schema.prepare_page(vec![item(1, 5), item(2, 5)])?);
        let second = StaticPage::spawn(&mut w, schema.prepare_page(vec![item(7, 5)])?);
        render.extract(&w, time, 0., Default::default())?;
        let old = page.members()[0].0;
        let neighbor = second.members()[0].0;
        let before = render.slot(neighbor).unwrap();
        let address = render.slot(old).unwrap();
        let mut invalid = item(4, 5);
        invalid.style.binding.mesh = 1000;
        for rows in [
            vec![item(3, 5), invalid],
            vec![item(3, 5), item(4, 6)],
            vec![item(3, 5)],
        ] {
            let rejected = render.exchange_page(&mut w, &mut page, schema.prepare_page(rows)?);
            assert!(rejected.is_err());
            assert!(w.contains(old));
            assert_eq!(render.slot(old), Some(address));
        }
        w.get_mut::<RenderStyle>(neighbor).unwrap().tint = [0.5; 3];
        let staged = || schema.prepare_page(vec![item(3, 5), item(4, 5)]);
        assert!(render.exchange_page(&mut w, &mut page, staged()?).is_err());
        assert_eq!(render.extract(&w, time, 0., Default::default())?.updated, 1);
        let stats = render.exchange_page(&mut w, &mut page, staged()?)?;
        assert_eq!((stats.inserted, stats.removed, stats.visible), (2, 2, 3));
        assert_eq!(render.slot(page.members()[0].0), Some(address));
        assert_eq!(render.slot(neighbor), Some(before));
        assert!(!w.contains(old));
        assert!(render.slot(old).is_none());
        let after = render.extract(&w, time, 0., Default::default())?;
        assert!(!after.reconciled);
        assert_eq!(after.inspected, 0);
        Ok(())
    }
}
