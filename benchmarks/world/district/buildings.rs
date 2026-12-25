//! Fixed camera tour. Both modes render the same merged geometry, lighting,
//! texture atlases and pinned shadow silhouettes on the normal game window.
use super::{
    Authored, Cell, Duration, GameApp, Instant, Kind, Model, Object, Path, PersistentId,
    RenderStyle, STEP, Snapshot, WorldPosition, pose,
};
use crate::{Options, Recording};
use city_ui::CityProbe;
use std::{cell::RefCell, io, rc::Rc};
use xrack::{
    engine::{CompiledWorld, GameRuntime, GeometryBudget, GeometryChoice, GeometryPolicy},
    game::{
        content::{
            PixelFormat,
            geometry::{Geometry, Vertex},
            hlod::{BakeMaterial, Hlod, Layer, MergeLevel, MergeSettings},
        },
        partition::SimulationTier,
    },
    platform::{FrameProfileOptions, GameWindowOptions, PresentationProfile, run_game_window},
};
const START: Cell = [0, 0];
const BLOCKS: usize = 12;
const END: f64 = 16.;
pub fn cook(path: &Path, clustered: bool, dag: bool) -> io::Result<Snapshot> {
    let base = Snapshot::open(path)?;
    if base.revision().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "use a fresh geometry directory",
        ));
    }
    let mut edit = base.edit();
    let tower = Kind::Tower.seed();
    // Reuse the actual high-detail city geometry, including projecting bays.
    let vertices = city_load::tower_vertices()
        .into_iter()
        .map(|v| Vertex {
            position: v.position,
            normal: v.normal,
            uv: v.uv,
        })
        .collect::<Vec<_>>();
    let (_, blob) = Geometry::compile(base.cache(), "city-facade", &vertices)?;
    edit.bind_geometry(1, blob.blob)?;
    let mut image = vec![];
    for y in 0..8 {
        for x in 0..8 {
            image.extend_from_slice(if (x + y) % 4 == 0 {
                &[176, 185, 205, 255]
            } else {
                &[232, 244, 255, 255]
            });
        }
    }
    let surface = base
        .cache()
        .texture("block", PixelFormat::Rgba8, [8, 8], &image)?;
    for i in 0..BLOCKS {
        let cell = [(i % 2) as i64 - 1, -1 - (i / 2) as i64];
        let mut rows = vec![];
        for j in 0..8 {
            let actor = tower.actors[i * 8 + j];
            let mut row = Object::new(
                PersistentId::authored(i as u32 + 1, j as u32 + 1),
                1,
                [28. + (j % 2) as f64 * 69., 0., 18. + (j / 2) as f64 * 30.],
            );
            row.scale = f64::from(actor.scale);
            row.tint = actor.tint.map(|c| (c * 186.) as u8);
            row.yaw = if j % 2 == 1 { 90. } else { 0. };
            rows.push(row);
        }
        edit.set(cell, rows)?;
    }
    let snapshot = edit.commit()?;
    let settings = MergeSettings {
        first_asset: 200,
        tile_edge: 16,
        materials: [(
            1,
            BakeMaterial {
                albedo: [240, 232, 215],
                texture: Some(surface.blob),
            },
        )]
        .into_iter()
        .collect(),
        medium: MergeLevel {
            bins: 1,
            source_lod: 0,
        },
        far: MergeLevel {
            bins: 1,
            source_lod: 3,
        },
    };
    let bake = if dag {
        Hlod::bake_cluster_dag
    } else if clustered {
        Hlod::bake_clustered
    } else {
        Hlod::bake_merged
    };
    let h = bake(&snapshot, &Layer::new(), &Layer::new(), &settings)?;
    println!(
        "proxies={} triangles={}",
        h.merged().len(),
        h.merged().values().map(|p| p.triangles).sum::<usize>()
    );
    Ok(snapshot)
}
fn error(e: impl ToString) -> String {
    e.to_string()
}
struct Tour {
    runtime: GameRuntime,
    recording: Recording,
    start: Option<Instant>,
    failure: Option<String>,
    complete: bool,
    uploads: u32,
    pages: u32,
    auto_limits: std::collections::BTreeMap<u32, u32>,
    motion: xrack::engine::GeometryMotion,
    horizon: Duration,
    predicted: std::collections::BTreeSet<u32>,
    combined_pages: u64,
    streaming: bool,
    clusters: bool,
    saw_mixed: bool,
    virtual_shadows: bool,
    hiz: bool,
    shared: bool,
    global_limit: u32,
    prior_uploads: u64,
}
impl Tour {
    fn open(opt: &Options, handle: &tokio::runtime::Handle) -> Result<Self, String> {
        let start = Instant::now();
        let data = CompiledWorld::new(Snapshot::open(&opt.world).map_err(error)?);
        let snapshot = data.snapshot();
        let hlod = Hlod::open(snapshot).map_err(error)?;
        let mut runtime = GameRuntime::new(GameApp::new(STEP).map_err(error)?);
        let stream = (!opt.resident_geometry).then_some(GeometryBudget {
            pages: opt.geometry_pages,
            uploads_per_frame: opt.geometry_uploads,
        });
        let mut plans = std::collections::BTreeMap::new();
        if let Some(kib) = opt.geometry_total_kib {
            let mut active = Vec::new();
            for cell in snapshot.cells() {
                active.extend(
                    hlod.read(snapshot, cell.cell, SimulationTier::Reduced)
                        .map_err(error)?
                        .into_iter()
                        .map(|row| row.asset),
                );
            }
            plans = data.register_budgeted_hlod(
                &mut runtime.render,
                &hlod,
                active,
                GeometryPolicy {
                    vertex_bytes: u64::from(kib) * 1024,
                    uploads_per_frame: opt.geometry_uploads,
                    capacity: 1,
                    ..Default::default()
                },
            )?;
        } else if let Some(kib) = opt.geometry_kib {
            plans = data.register_adaptive_hlod(
                &mut runtime.render,
                &hlod,
                GeometryPolicy {
                    vertex_bytes: u64::from(kib) * 1024,
                    uploads_per_frame: opt.geometry_uploads,
                    max_error_pixels: 2.,
                    capacity: 1,
                },
            )?;
        } else if opt.clusters {
            data.register_clustered_hlod(
                &mut runtime.render,
                &hlod,
                stream.ok_or("missing cluster page budget")?,
                2.,
            )?;
        } else {
            data.register_hlod(&mut runtime.render, &hlod, stream, 2.)?;
        }
        let mut levels = std::collections::BTreeMap::new();
        let mut auto_limits = std::collections::BTreeMap::new();
        let mut selected = [0usize; 3];
        let mut vertex_storage = 0u64;
        let mut total = 0;
        for entry in snapshot.cells() {
            for row in hlod
                .read(snapshot, entry.cell, SimulationTier::Reduced)
                .map_err(error)?
            {
                let proxy = hlod
                    .merged()
                    .get(&row.asset)
                    .ok_or("expected a merged block")?;
                let geometry =
                    Geometry::decode(&snapshot.cache().read(&proxy.geometry).map_err(error)?)
                        .map_err(error)?;
                let plan = plans.get(&row.asset);
                if let Some(p) = plan {
                    auto_limits.insert(row.asset, p.detail_pages);
                    vertex_storage += p.vertex_bytes();
                    selected[match p.choice {
                        GeometryChoice::Resident { .. } => 0,
                        GeometryChoice::Levels => 1,
                        GeometryChoice::Clusters => 2,
                    }] += 1;
                }
                let clustered = plan.map_or(opt.clusters, |p| p.choice == GeometryChoice::Clusters);
                let one = clustered
                    || plan.is_some_and(|p| matches!(p.choice, GeometryChoice::Resident { .. }));
                levels.insert(row.asset, if one { 1 } else { geometry.levels() });
                total += if let Some(GeometryChoice::Resident { level }) = plan.map(|p| p.choice) {
                    geometry.bytes(level).ok_or("unknown selected level")?
                } else if clustered {
                    geometry
                        .clusters()
                        .ok_or("expected cluster index")?
                        .pages()
                        .map(|b| b.bytes)
                        .sum::<u64>()
                } else {
                    (0..geometry.levels())
                        .filter_map(|i| geometry.bytes(i))
                        .sum()
                };
                let position = WorldPosition {
                    cell: entry.cell,
                    local: row.position,
                }
                .relative_to(START);
                runtime.app.world.spawn((
                    Authored {
                        key: row.id,
                        cell: entry.cell,
                    },
                    Model {
                        prefab: row.asset,
                        transform: pose(position, 0., 1.),
                    },
                    RenderStyle {
                        layers: row.layers,
                        pickable: false,
                        ..Default::default()
                    },
                ));
                runtime
                    .render
                    .set_light_group(row.asset, Some("merged-city"))?;
            }
        }
        let streaming = if let Some(kib) = opt.geometry_kib.or(opt.geometry_total_kib) {
            let [resident, whole, clusters] = selected;
            println!(
                "automatic_kib={kib} resident={resident} whole={whole} clustered={clusters} vertex_storage={vertex_storage}"
            );
            auto_limits.values().any(|n| *n > 0)
        } else {
            stream.is_some()
        };
        let clusters = opt.clusters || selected[2] == BLOCKS;
        let page_limit = auto_limits
            .values()
            .copied()
            .max()
            .unwrap_or(opt.geometry_pages);
        let sample = runtime.advance(Duration::ZERO).map_err(error)?;
        if sample.render.visible != BLOCKS || sample.render.batches != BLOCKS {
            return Err("incomplete merged block set".into());
        }
        let combined_pages = if auto_limits.is_empty() {
            u64::from(page_limit) * BLOCKS as u64
        } else {
            auto_limits.values().map(|&n| u64::from(n)).sum()
        };
        let pooled = if let Some(limit) = opt.geometry_total_kib {
            if vertex_storage > u64::from(limit) * 1024 {
                return Err("world vertex budget exceeded".into());
            }
            let count = runtime.render.pool_geometry(&plans, opt.pool_uploads)?;
            println!("total_kib={limit} pooled_batches={count} combined_pages={combined_pages}");
            count > 1
        } else {
            false
        };
        let predicted = levels
            .keys()
            .copied()
            .filter(|key| {
                opt.clusters
                    || plans
                        .get(key)
                        .is_some_and(|p| p.choice == GeometryChoice::Clusters)
            })
            .collect::<std::collections::BTreeSet<_>>();
        if opt.lookahead_ms.is_some() && predicted.is_empty() {
            return Err("lookahead requires at least one clustered batch".into());
        }
        if opt.shared_pages {
            let batches = runtime
                .render
                .batches()
                .map(|(_, _, b)| b)
                .collect::<Vec<_>>();
            xrack::renderer::gpu_world::GpuWorld::share_cluster_pool(&batches, opt.pool_uploads)?;
        }
        for (key, _, gpu) in runtime.render.batches() {
            let last = (levels[&key] - 1) as u8;
            if opt.virtual_shadows {
                gpu.set_virtual_shadows(true)?;
            }
            if opt.cluster_hiz || opt.adaptive_hiz || opt.viewport_hiz {
                use xrack::renderer::gpu_world::ClusterOcclusion;
                gpu.set_cluster_occlusion(if opt.viewport_hiz {
                    ClusterOcclusion::Viewport
                } else if opt.adaptive_hiz {
                    ClusterOcclusion::Adaptive
                } else {
                    ClusterOcclusion::Always
                })?;
            }
            gpu.set_shadow_lod(last)?;
            gpu.set_voxel_lod(last)?;
        }
        println!(
            "setup_us={} blocks={} source_vertices_bytes={} reserved_buffers={} source_bytes={} paged={} clusters={} shared={} global_limit={}",
            start.elapsed().as_micros(),
            BLOCKS,
            total,
            runtime
                .render
                .batches()
                .map(|(_, _, b)| b.reservation().buffer_bytes)
                .sum::<u64>(),
            sample.memory.source_bytes,
            streaming,
            clusters,
            opt.shared_pages || pooled,
            opt.pool_uploads
        );
        let recording = Recording::start(
            handle,
            opt.report.as_deref(),
            concat!(
                "at_us,prior_draws,prior_visible,prior_triangles,geometry_feedback,",
                "reads,uploads,upload_bytes,evicted,fallback_instances,resident_pages,resident_levels,loading,failures,cache_bytes,callback_us,demanded_instances,cluster_nodes,selected,mixed,missing_splits,max_shard_pages,hidden_clusters,depth_builds,virtual_shadow_draws,receiver_shadow_pages,cluster_demand,predicted_uploads,predicted_hits,predicted_reads,predicted_read_hits"
            ),
        )?;
        Ok(Self {
            runtime,
            recording,
            start: None,
            failure: None,
            complete: false,
            uploads: opt.geometry_uploads,
            pages: page_limit,
            auto_limits,
            streaming,
            clusters,
            saw_mixed: false,
            virtual_shadows: opt.virtual_shadows,
            hiz: opt.cluster_hiz || opt.adaptive_hiz || opt.viewport_hiz,
            shared: opt.shared_pages || pooled,
            motion: Default::default(),
            horizon: Duration::from_millis(u64::from(opt.lookahead_ms.unwrap_or_default())),
            predicted,
            combined_pages,
            global_limit: opt.pool_uploads,
            prior_uploads: 0,
        })
    }
    fn frame(&mut self, ui: &mut CityProbe) -> Result<(), String> {
        let now = Instant::now();
        let elapsed = if self.recording.frames == 0 {
            Duration::ZERO
        } else {
            now - *self.start.get_or_insert(now)
        };
        let t = elapsed.as_secs_f64();
        let phase = std::f64::consts::TAU * ((t - 2.) / 12.).clamp(0., 1.);
        let z = 46. + 310. * (1. - phase.cos());
        let x = 25. * phase.sin();
        ui.set_travel(z);
        ui.set_track(x);
        ui.set_pan(x + 6. * (0.7 * t).sin());
        let mut lights = city_load::lights(t as f32);
        for p in &mut lights {
            p.position[2] -= z as f32;
        }
        let displacement = self
            .motion
            .sample(elapsed, [x, 58., 55. - z], self.horizon, 48.);
        let mut counters = [0u64; 27];
        let mut max_shard = 0;
        for (key, _, gpu) in self.runtime.render.batches() {
            if !self.horizon.is_zero() && self.predicted.contains(&key) {
                gpu.set_geometry_lookahead(displacement)?;
            }
            let s = gpu.statistics();
            if let Some(e) = s.last_error.or(s.geometry_error) {
                return Err(e);
            }
            if s.draws != self.recording.frames
                || (!self.shared
                    && s.geometry_resident_pages
                        > self.auto_limits.get(&key).copied().unwrap_or(self.pages))
            {
                return Err("lost a draw or exceeded geometry pool".into());
            }
            max_shard = max_shard.max(s.geometry_resident_pages);
            for (out, value) in counters.iter_mut().zip([
                u64::from(s.visible),
                s.color_triangles,
                s.geometry_feedback,
                s.geometry_requested,
                s.geometry_page_uploads,
                s.geometry_upload_bytes,
                s.geometry_evictions,
                u64::from(s.geometry_fallback_instances),
                u64::from(s.geometry_resident_pages),
                u64::from(s.geometry_resident_levels),
                u64::from(s.geometry_loading),
                s.geometry_failures,
                s.geometry_pool_bytes,
                u64::from(s.geometry_visible_instances),
                u64::from(s.cluster_nodes),
                u64::from(s.cluster_selected),
                u64::from(s.cluster_mixed_instances),
                u64::from(s.cluster_missing_splits),
                u64::from(s.rejected_hiz),
                s.depth_builds,
                s.virtual_shadow_draws,
                s.receiver_shadow_pages,
                s.predicted_uploads,
                s.predicted_hits,
                s.predicted_reads,
                s.predicted_read_hits,
                if s.cluster_nodes > 0 {
                    u64::from(s.geometry_visible_instances)
                } else {
                    0
                },
            ]) {
                *out += value;
            }
            gpu.set_lights(&lights)?;
            gpu.focus_lighting(Some([x as f32, 11., -z as f32 - 22.]))?;
        }
        let [
            visible,
            triangles,
            feedback,
            reads,
            uploads,
            bytes,
            evicted,
            missing,
            resident,
            levels,
            busy,
            errors,
            pool,
            demanded,
            nodes,
            selected,
            mixed,
            splits,
            hidden,
            builds,
            shadows,
            receivers,
            predicted_uploads,
            predicted_hits,
            predicted_reads,
            predicted_read_hits,
            cluster_demand,
        ] = counters;
        if resident > self.combined_pages
            || predicted_hits > predicted_uploads
            || predicted_read_hits > predicted_reads
            || predicted_reads > reads
            || predicted_uploads > uploads
            || (self.shared
                && self.clusters
                && uploads - self.prior_uploads > u64::from(self.global_limit))
        {
            return Err("shared pool exceeded the frame or residency budget".into());
        }
        self.prior_uploads = uploads;
        self.saw_mixed |= mixed > 0;
        if self.clusters && self.recording.frames > 8 && (selected == 0 || nodes == 0) {
            return Err("cluster cut disappeared".into());
        }
        let at = elapsed.as_micros();
        let prior = self.recording.frames;
        let callback = now.elapsed().as_micros();
        self.recording.push(format!(
            "{at},{prior},{visible},{triangles},{feedback},{reads},{uploads},{bytes},{evicted},{missing},{resident},{levels},{busy},{errors},{pool},{callback},{demanded},{nodes},{selected},{mixed},{splits},{max_shard},{hidden},{builds},{shadows},{receivers},{cluster_demand},{predicted_uploads},{predicted_hits},{predicted_reads},{predicted_read_hits}"
        ))?;
        if t >= END {
            if visible == 0
                || triangles == 0
                || self.hiz && builds == 0
                || self.virtual_shadows && shadows == 0
                || self.streaming && (feedback == 0 || uploads == 0)
                || self.clusters && self.pages >= 16 && !self.saw_mixed
            {
                return Err("geometry tour did not exercise the expected path".into());
            }
            println!(
                "frames={} gpu_page_uploads={uploads} gpu_upload_bytes={bytes} evictions={evicted} page_limit={} upload_limit={}",
                self.recording.frames, self.pages, self.uploads
            );
            self.complete = true;
            ui.set_finished(true);
        }
        Ok(())
    }
}
pub fn run(opt: Options) -> Result<(), String> {
    let pool = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(4)
        .build()
        .map_err(error)?;
    let tour = Tour::open(&opt, pool.handle())?;
    let mut ui = CityProbe::new();
    ui.set_grid(true);
    ui.set_playing(true);
    ui.set_uhd(opt.uhd);
    ui.set_extensions(tour.runtime.render.extensions());
    let state = Rc::new(RefCell::new(tour));
    let frames = state.clone();
    let _slot = ui.advance().connect_component(ui.as_weak(), move |ui, _| {
        let mut tour = frames.borrow_mut();
        if let Err(e) = tour.frame(ui) {
            tour.failure = Some(e);
            ui.set_finished(true);
        }
    });
    run_game_window(
        ui,
        GameWindowOptions::default(),
        FrameProfileOptions {
            output: opt.report,
            presentation: if opt.gpu {
                PresentationProfile::PresentedAndGpu
            } else {
                PresentationProfile::Presented
            },
            ..Default::default()
        },
    )?;
    let mut tour = state.borrow_mut();
    tour.recording.finish(&pool)?;
    tour.runtime.shutdown().map_err(error)?;
    if let Some(e) = tour.failure.take() {
        return Err(e);
    }
    if !tour.complete {
        return Err("interrupted geometry run".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use xrack::{
        engine::{GridBudget, WorldGrid},
        game::partition::StreamingSource,
        scene3d::Mesh3D,
    };

    #[test]
    fn prediction_cancels_on_cut_stop_pause_and_reverse() {
        let mut motion = xrack::engine::GeometryMotion::default();
        let mut sample = |ms, x| {
            motion.sample(
                Duration::from_millis(ms),
                [x, 0., 0.],
                Duration::from_millis(200),
                10.,
            )[0]
        };
        assert_eq!(sample(0, 0.), 0.);
        assert!((0.1..=10.).contains(&sample(16, 2.)));
        assert!(sample(32, 1.) < 0.);
        assert_eq!(sample(48, 1.), 0.);
        assert_eq!(sample(64, 50.), 0.);
        assert_eq!(sample(360, 53.), 0.);
        assert_eq!(sample(360, 55.), 0.);
        assert_eq!(sample(382, f64::NAN), 0.);
        assert_eq!(sample(414, 56.), 0.);
    }
    #[test]
    fn automatic_geometry_respects_expanded_buffers_and_rolls_back()
    -> Result<(), Box<dyn std::error::Error>> {
        use xrack::engine::{GeometryChoice, GeometryPolicy, PreparedMesh, RenderWorld};
        use xrack::renderer::gpu_world::VERTEX_BYTES;
        fn sendable<T: Send>() {}
        sendable::<PreparedMesh>();
        let dir = tempfile::tempdir()?;
        let base = Snapshot::open(dir.path())?;
        let v = |x: u32, y: u32| Vertex {
            position: [x as f32, y as f32, 0.],
            uv: [0.; 2],
            normal: [0., 0., 1.],
        };
        let mut patch = vec![];
        for i in 0..16 {
            for j in 0..16 {
                patch.extend([
                    v(i, j),
                    v(i + 1, j),
                    v(i, j + 1),
                    v(i + 1, j),
                    v(i + 1, j + 1),
                    v(i, j + 1),
                ]);
            }
        }
        let (plain, _) = Geometry::compile(base.cache(), "floor", &patch)?;
        let (mesh, blob) = Geometry::compile_streamable(base.cache(), "floor", &patch)?;
        let policy = |count: usize| GeometryPolicy {
            vertex_bytes: count as u64 * VERTEX_BYTES,
            ..Default::default()
        };
        assert_eq!(
            policy(patch.len()).select(&mesh)?.choice,
            GeometryChoice::Resident { level: 0 }
        );
        let (small_mesh, _) = Geometry::compile(base.cache(), "small", &patch[..6])?;
        let shares = policy(1000).distribute([&mesh, &small_mesh])?;
        assert_eq!(shares[1].vertex_bytes, 6 * VERTEX_BYTES);
        assert_eq!(shares[0].vertex_bytes, 994 * VERTEX_BYTES);
        assert!(policy(2).distribute([&mesh, &small_mesh]).is_err());
        let root = mesh.clusters().unwrap().root_vertices();
        let limited = policy(root + 384);
        let chosen = limited.select(&mesh)?;
        assert_eq!(chosen.choice, GeometryChoice::Clusters);
        assert!(chosen.vertex_bytes() <= limited.vertex_bytes);
        let levels = policy(patch.len() - 1).select(&plain)?;
        assert_eq!(levels.choice, GeometryChoice::Levels);
        assert!(levels.vertex_bytes() <= policy(patch.len() - 1).vertex_bytes);
        assert!(policy(1).select(&plain).is_err());
        let prepared = PreparedMesh::import(
            base.cache(),
            "primitive",
            Mesh3D::Box,
            GeometryPolicy::default(),
        )?;
        let mut world = RenderWorld::default();
        assert_eq!(
            world.add_prepared_mesh(77, prepared)?.choice,
            GeometryChoice::Resident { level: 0 }
        );
        let cache = base.cache().clone();
        let small = policy(1024);
        let imported = std::thread::spawn(move || {
            PreparedMesh::import(&cache, "globe", Mesh3D::Sphere, small)
        })
        .join()
        .map_err(|_| "geometry import worker failed")??;
        let plan = world.add_prepared_mesh(78, imported)?;
        assert!(plan.vertex_bytes() <= small.vertex_bytes);
        assert_ne!(plan.choice, GeometryChoice::Resident { level: 0 });
        let mut edit = base.edit();
        edit.bind_geometry(1, blob.blob.clone())?;
        edit.bind_geometry(77, blob.blob)?;
        let package = CompiledWorld::new(edit.commit()?);
        assert!(
            package
                .register_adaptive_geometry(&mut world, limited)
                .is_err()
        );
        assert!(world.unregister(1).is_err());
        world.unregister(77)?;
        let installed = package.register_adaptive_geometry(&mut world, limited)?;
        assert_eq!(installed[&1], chosen);
        assert_eq!(installed[&77], chosen);
        Ok(())
    }

    #[test]
    fn world_grid_crosses_from_original_mesh_to_both_merged_tiers_and_back()
    -> Result<(), Box<dyn std::error::Error>> {
        for clustered in [false, true] {
            round_trip(clustered)?;
        }
        Ok(())
    }
    fn round_trip(clustered: bool) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let base = Snapshot::open(dir.path())?;
        let vertices = Mesh3D::Box
            .vertices()
            .iter()
            .map(|v| Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
            })
            .collect::<Vec<_>>();
        let (_, mesh) = Geometry::compile(base.cache(), "box", &vertices)?;
        let mut edit = base.edit();
        edit.bind_geometry(1, mesh.blob)?;
        let rows = (0..6)
            .map(|i| Object::new(PersistentId(i + 1), 1, [i as f64 * 20., 0., 5.]))
            .collect();
        edit.set([0, 0], rows)?;
        let snap = edit.commit()?;
        let settings = MergeSettings {
            first_asset: 10,
            tile_edge: 8,
            medium: MergeLevel {
                bins: 2,
                source_lod: 0,
            },
            far: MergeLevel {
                bins: 1,
                source_lod: 0,
            },
            materials: [(
                1,
                BakeMaterial {
                    albedo: [255; 3],
                    texture: None,
                },
            )]
            .into_iter()
            .collect(),
        };
        let empty = Layer::new();
        let bake = if clustered {
            Hlod::bake_clustered
        } else {
            Hlod::bake_merged
        };
        let h = bake(&snap, &empty, &empty, &settings)?;
        let mut rt = GameRuntime::new(GameApp::new(STEP)?);
        let source = CompiledWorld::new(snap.clone());
        let mut preview = xrack::engine::RenderWorld::default();
        let key = *h.merged().keys().next().ok_or("missing HLOD key")?;
        let budget = GeometryPolicy::default();
        assert!(
            source
                .register_budgeted_hlod(&mut preview, &h, [key, u32::MAX], budget)
                .is_err()
        );
        let selected = source.register_budgeted_hlod(&mut preview, &h, [key, key], budget)?;
        assert_eq!(selected.len(), 1);
        assert!(selected[&key].vertex_bytes() <= budget.vertex_bytes);
        preview.unregister(key)?;
        let budget = GeometryBudget {
            pages: 2,
            uploads_per_frame: 1,
        };
        source.register_paged_geometry(&mut rt.render, budget, 1., 8)?;
        if clustered {
            source.register_clustered_hlod(&mut rt.render, &h, budget, 1.)?;
        } else {
            source.register_hlod(&mut rt.render, &h, Some(budget), 1.)?;
        }
        let mut grid = WorldGrid::new(
            Arc::new(snap),
            Some(h),
            START,
            GridBudget::default(),
            |_, _| Ok(RenderStyle::default()),
        )?;
        rt.advance(Duration::ZERO)?;
        let mut retired = vec![];
        for (x, n) in [(0, 6), (1, 2), (2, 1), (0, 6), (4, 0)] {
            let src = StreamingSource {
                center: [x, 0],
                full: 0,
                reduced: 1,
                background: 2,
                retain: 2,
            };
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let report = grid.update(&mut rt, &[src], None)?;
                assert!(report.failures.is_empty(), "{report:?}");
                if report.deferred == 0 {
                    assert_eq!(report.instances, n);
                    break;
                }
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(
                retired
                    .iter()
                    .all(|&e| !rt.app.world.contains(e) && rt.render.slot(e).is_none())
            );
            retired = rt.app.world.entities().collect();
            for &id in &retired {
                let key = rt.render.slot(id).unwrap().asset;
                assert_eq!(key == 1, x == 0);
                assert_eq!(
                    rt.app.world.get::<RenderStyle>(id).unwrap().pickable,
                    x == 0
                );
            }
            assert!(!rt.advance(STEP)?.render.reconciled);
        }
        assert_eq!(rt.render.batches().count(), 0);
        assert_eq!(rt.render.reservation().buffer_bytes, 0);
        Ok(())
    }
}
