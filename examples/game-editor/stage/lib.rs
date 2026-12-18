//! Companion panel for the game editor. All persisted data is shared with
//! the headless game runtime. The window owns only selection and playback.
use stage_ui::{Marker, Parcel, StagePanel};
use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use xrack::{
    Quaternion3D, SceneScope,
    engine::{Force, GameRuntime, Model, Particle, ParticleProgram, ParticleSystem, RenderAsset},
    game::{
        GameApp,
        content::{
            Snapshot,
            geometry::{Geometry, Vertex},
            mix::{Bus, Mixer, Voice},
            studio::{Channel, Key, Modifier, Project, Session, Tool, Tween},
        },
    },
    scene3d::{Mesh3D, Point3D, Transform3D, Vector3D},
};
const SCRIPT: u32 = u32::MAX;
const AUDIO: u32 = u32::MAX - 1;
const SHADER: u32 = u32::MAX - 2;
const LANES: [(Channel, &str, f64); 4] = [
    (Channel::CameraYaw, "Camera rotation", 5.),
    (Channel::ActorX, "Actor position", 0.1),
    (Channel::Light, "Light intensity", 0.2),
    (Channel::Volume, "Volume", 0.05),
];
struct Palette;
impl Tool for Palette {
    fn key(&self) -> &str {
        "palette"
    }
    fn apply(&self, p: &mut Project) -> io::Result<()> {
        for color in &mut p.finish.colors {
            color.rotate_left(1);
        }
        Ok(())
    }
}
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
fn program(p: &Project) -> Result<ParticleProgram> {
    let ops =
        p.fx.iter()
            .map(|op| match *op {
                Modifier::Wind(v) => Force::Wind(v),
                Modifier::Drag(v) => Force::Drag(v),
                Modifier::Speed(v) => Force::SpeedLimit(v),
                Modifier::Attract {
                    center,
                    radius,
                    strength,
                } => Force::Attract {
                    center,
                    radius,
                    strength,
                },
                Modifier::Vortex {
                    center,
                    radius,
                    strength,
                } => Force::Vortex {
                    center,
                    radius,
                    strength,
                },
            })
            .collect::<Vec<_>>();
    ParticleProgram::compile(&ops)
}
fn preview(p: &Project) -> Result<GameRuntime> {
    let mut rt = GameRuntime::new(GameApp::new(Duration::from_millis(20)).map_err(err)?);
    let particles = (0..256)
        .map(|i| {
            let t = i as f32 * 2.4;
            let (x, z) = (t.sin(), t.cos());
            Particle {
                position: [x * 1.4, 0.1 * (i % 19) as f32 - 0.8, z * 1.4],
                velocity: [-z * 0.35, 0.1, x * 0.35],
                radius: 0.02,
                lifetime: 32.,
                color: [1., 0.55, 0.16],
            }
        })
        .collect();
    let asset = RenderAsset::mesh(Mesh3D::Box)?
        .capacity(1)
        .particles(ParticleSystem {
            particles,
            gravity: [0., -0.02, 0.],
            drag: 0.,
            restitution: 0.5,
        })
        .particle_program(program(p)?);
    rt.render.add_asset(1, asset)?;
    rt.app.world.spawn((Model {
        prefab: 1,
        transform: Transform3D::from_trs(
            Point3D::new(0., 0., 0.),
            Quaternion3D::IDENTITY,
            Vector3D::new(0.01, 0.01, 0.01),
        ),
    },));
    rt.step().map_err(err)?;
    Ok(rt)
}

struct Host {
    session: Session,
    path: PathBuf,
    saved: Option<Project>,
    rt: GameRuntime,
    world: Option<GameRuntime<(), xrack::engine::Regions<xrack::engine::CompiledWorld>>>,
    cursor: f64,
    lane: usize,
    playing: bool,
}
impl Host {
    fn unload(&mut self, ui: &mut StagePanel) {
        self.world = None;
        ui.set_cell_extensions(Vec::new());
        ui.set_compiled(false);
        ui.set_loading(false);
    }
    fn load(&mut self, ui: &mut StagePanel) -> Result<()> {
        use xrack::{ecs::Registry, engine::CompiledWorld, game::partition::StreamingSource};
        let path = if self.path.join("world/world.json").is_file() {
            self.path.join("world")
        } else {
            self.path.join("installed")
        };
        let snapshot = Snapshot::open(&path).map_err(err)?;
        if snapshot.revision().is_none() {
            return Err("Build or install an asset package".into());
        }
        let source = CompiledWorld::new(snapshot);
        let mut stage = source.regions(Registry::default(), 32 << 20, 2);
        stage.sources = vec![StreamingSource {
            center: [0, 0],
            full: 0,
            reduced: 0,
            background: 0,
            retain: 0,
        }];
        let mut runtime =
            GameRuntime::with_stage(GameApp::new(Duration::from_millis(20)).map_err(err)?, stage);
        source.register_geometry(&mut runtime.render, 64 << 20, 1.)?;
        for (key, _) in source.snapshot().assets() {
            if source.snapshot().is_geometry(key) {
                runtime.render.set_lighting(
                    key,
                    xrack::engine::SceneLighting {
                        ambient: [0.15, 0.18, 0.22],
                        ..Default::default()
                    },
                )?;
            }
        }
        self.unload(ui);
        self.world = Some(runtime);
        ui.set_loading(true);
        ui.set_status("Loading cells asynchronously".into());
        Ok(())
    }
    fn poll(&mut self, ui: &mut StagePanel) -> Result<()> {
        if !ui.get_loading() {
            return Ok(());
        }
        let rt = self.world.as_mut().ok_or("Cell not open")?;
        let sample = rt.step().map_err(err)?;
        if let Some((_, error)) = rt.stage.report().and_then(|r| r.failures.first()) {
            return Err(error.clone());
        }
        if rt.stage.cell([0, 0]).is_some() {
            ui.set_cell_extensions(rt.render.extensions());
            ui.set_compiled(true);
            ui.set_district(true);
            ui.set_loading(false);
            ui.set_status(format!(
                "Cells loaded (0, 0)  ·  {} entities  ·  {} items GPU Batch",
                sample.render.visible, sample.render.batches
            ));
            self.seek(ui)?;
        }
        Ok(())
    }

    fn refresh(&self, ui: &mut StagePanel) -> Result<()> {
        let p = self.session.project();
        let s = p.finish.compile().map_err(err)?;
        ui.set_finish(s.material([255; 3]));
        ui.set_roughness(p.finish.roughness.to_string());
        ui.set_metallic(p.finish.metallic.to_string());
        ui.set_glow(p.finish.glow.to_string());
        ui.set_stripes(p.finish.stripes);
        ui.set_density(format!("{}%", p.district.density));
        ui.set_force("—".into());
        ui.set_drag("—".into());
        for op in &p.fx {
            match *op {
                Modifier::Vortex { strength, .. } => ui.set_force(format!("{strength:.1}")),
                Modifier::Drag(v) => ui.set_drag(format!("{v:.1}")),
                _ => {}
            }
        }
        let compiled = program(p)?;
        for (_, _, gpu) in self.rt.render.batches() {
            gpu.set_particle_program(compiled.clone())?;
        }
        let parcels = p.district.generate([0, 0], 1).map_err(err)?;
        ui.set_counts(format!(
            "GPU    /    {} material nodes    ·    {} force operators    ·    {} block objects",
            s.active_nodes,
            p.fx.len(),
            parcels.len()
        ));
        ui.set_parcels(
            parcels
                .iter()
                .map(|o| Parcel {
                    x: o.position[0] - 64.,
                    z: o.position[2] - 64.,
                    size: o.scale,
                    tree: o.asset == p.district.trees,
                })
                .collect(),
        );
        let mut keys = vec![];
        for (lane, (ch, _, _)) in LANES.iter().enumerate() {
            if let Some(track) = p.sequence.tracks.get(ch) {
                for k in track.keys() {
                    keys.push(Marker {
                        lane: lane as i64,
                        progress: k.at as f64 / p.sequence.duration_ms as f64,
                    })
                }
            }
        }
        ui.set_markers(keys);
        self.seek(ui)
    }
    fn seek(&self, ui: &mut StagePanel) -> Result<()> {
        let seq = &self.session.project().sequence;
        let t = self.cursor;
        ui.set_yaw(seq.sample(Channel::CameraYaw, t, 0.));
        ui.set_actor(seq.sample(Channel::ActorX, t, 0.));
        let intensity = seq.sample(Channel::Light, t, 1.);
        ui.set_light(intensity);
        if let Some(rt) = &self.world {
            let key = xrack::engine::PointLight {
                position: [18., 92., 34.],
                radius: 230.,
                power: [8500., 7500., 6000.].map(|v| v * intensity as f32),
            };
            for (_, _, gpu) in rt.render.batches() {
                gpu.set_lights(&[key])?;
            }
        }
        ui.set_progress(t / f64::from(seq.duration_ms));
        ui.set_time_label(format!(
            "{:.2} s  /  {:.2} s",
            t / 1000.,
            seq.duration_ms as f64 / 1000.
        ));
        ui.set_channel(self.lane as i64);
        ui.set_channel_label(LANES[self.lane].1.into());
        ui.set_value_label(format!("{:.2}", seq.sample(LANES[self.lane].0, t, 0.)));
        ui.set_playing(self.playing);
        for (_, _, gpu) in self.rt.render.batches() {
            gpu.set_time((t / 1000.) as f32)?;
        }
        ui.set_revision(ui.get_revision().wrapping_add(1));
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        let file = self.path.join("scene.json");
        let disk = match Project::load(&file) {
            Ok(p) => Some(p),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(err(e)),
        };
        if disk != self.saved {
            return Err("File changed on disk. Reload project".into());
        }
        self.session.project().save(&file).map_err(err)?;
        self.saved = Some(self.session.project().clone());
        Ok(())
    }
    fn handle(&mut self, ui: &mut StagePanel, code: &str, v: f64) -> Result<()> {
        if !v.is_finite() {
            return Err("Invalid parameter".into());
        }
        let time = self.cursor.round() as u32;
        let (ch, _, step) = LANES[self.lane];
        if matches!(
            code,
            "seed" | "density" | "undo" | "redo" | "publish" | "unload"
        ) {
            self.unload(ui);
        }
        match code {
            "load" => return self.load(ui),
            "unload" => return Ok(()),
            "play" => self.playing = !self.playing,
            "home" => {
                self.cursor = 0.;
                self.playing = false;
            }
            "channel" => self.lane = (v as usize).min(3),
            "seek" => {
                self.playing = false;
                self.cursor =
                    (v.clamp(0., 1.) * self.session.project().sequence.duration_ms as f64).round();
            }
            "save" => {
                self.save()?;
                ui.set_status("Project saved".into());
                return Ok(());
            }
            "publish" => {
                self.save()?;
                let count = publish(self.session.project(), &self.path).map_err(err)?;
                ui.set_status(format!("Published {count} objects and their geometry"));
                return Ok(());
            }
            "wave" => {
                audio(self.session.project(), &self.path).map_err(err)?;
                ui.set_status("Generated mix.wav · Stereo 48 kHz".into());
                return Ok(());
            }
            "undo" => {
                self.session.undo();
            }
            "redo" => {
                self.session.redo();
            }
            "palette" => {
                self.session.invoke("palette").map_err(err)?;
            }
            _ => {
                self.playing = false;
                self.session
                    .edit(|p| {
                        let adjust = |x: u8| (x as f64 + v * 5.).clamp(0., 100.) as u8;
                        match code {
                            "pattern" => p.finish.stripes = !p.finish.stripes,
                            "metal" => p.finish.metallic = adjust(p.finish.metallic),
                            "rough" => p.finish.roughness = adjust(p.finish.roughness),
                            "glow" => p.finish.glow = adjust(p.finish.glow),
                            "seed" => p.district.seed = p.district.seed.wrapping_add(1),
                            "density" => p.district.density = adjust(p.district.density),
                            "force" | "drag" => {
                                let op = p.fx.iter_mut().find(|op| {
                                    matches!(
                                        (code, op),
                                        ("force", Modifier::Vortex { .. })
                                            | ("drag", Modifier::Drag(_))
                                    )
                                });
                                match op {
                                    Some(Modifier::Vortex { strength, .. }) => {
                                        *strength = (*strength + v as f32 * 0.5).clamp(-10., 10.)
                                    }
                                    Some(Modifier::Drag(d)) => {
                                        *d = (*d + v as f32 * 0.1).clamp(0., 5.)
                                    }
                                    _ => {
                                        return Err(io::Error::other(
                                            "Force field missing from project",
                                        ));
                                    }
                                }
                            }
                            "insert" | "key" => {
                                let raw = p.sequence.sample(ch, time as f64, 0.) + step * v;
                                let value = match ch {
                                    Channel::Light => raw.clamp(0., 10.),
                                    Channel::Volume => raw.clamp(0., 1.),
                                    Channel::ActorX => raw.clamp(-2., 2.),
                                    _ => raw,
                                };
                                p.sequence.tracks.entry(ch).or_default().insert(Key {
                                    at: time,
                                    value,
                                    interpolation: Tween::Smooth,
                                })?;
                            }
                            "remove" => {
                                p.sequence.tracks.entry(ch).or_default().remove(time);
                            }
                            _ => return Err(io::Error::other("Unknown action")),
                        }
                        Ok(())
                    })
                    .map_err(err)?;
            }
        }
        ui.set_status(if self.saved.as_ref() == Some(self.session.project()) {
            "Saved".into()
        } else {
            "Unsaved project · Use the timeline to seek or adjust tracks".into()
        });
        if matches!(code, "play" | "home" | "channel" | "seek") {
            self.seek(ui)
        } else {
            self.refresh(ui)
        }
    }
}

pub fn open(path: &Path) -> Result<(StagePanel, SceneScope)> {
    let saved = match Project::load(&path.join("scene.json")) {
        Ok(p) => Some(p),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    let project = if let Some(p) = &saved {
        p.clone()
    } else if path.join("installed/world.json").exists() {
        let snapshot = Snapshot::open(path.join("installed")).map_err(err)?;
        decode(&snapshot).map_err(err)?
    } else {
        Project::default()
    };
    let session = Session::open(project).map_err(err)?;
    let rt = preview(session.project())?;
    let mut host = Host {
        session,
        rt,
        world: None,
        saved,
        path: path.to_owned(),
        cursor: 0.,
        lane: 0,
        playing: false,
    };
    host.session.register(Box::new(Palette)).map_err(err)?;
    let mut ui = StagePanel::new();
    ui.set_extensions(host.rt.render.extensions());
    host.refresh(&mut ui)?;
    ui.set_status(format!("Project folder  {}", path.display()));
    let shared = Rc::new(RefCell::new(host));
    let mut scope = SceneScope::new();
    let events = shared.clone();
    scope.keep(
        ui.command()
            .connect_component(ui.as_weak(), move |ui, (code, n)| {
                let Ok(mut host) = events.try_borrow_mut() else {
                    return;
                };
                if let Err(e) = host.handle(ui, code, *n) {
                    ui.set_status(e);
                }
            }),
    );
    scope.keep(
        ui.frame()
            .connect_component(ui.as_weak(), move |ui, delta| {
                let Ok(mut host) = shared.try_borrow_mut() else {
                    return;
                };
                if let Err(message) = host.poll(ui) {
                    host.unload(ui);
                    ui.set_status(message);
                }
                if host.playing {
                    let duration = f64::from(host.session.project().sequence.duration_ms);
                    host.cursor = (host.cursor + *delta * 1000.).rem_euclid(duration);
                    if let Err(e) = host.seek(ui) {
                        ui.set_status(e);
                    }
                }
            }),
    );
    Ok((ui, scope))
}
pub fn publish(p: &Project, path: &Path) -> io::Result<usize> {
    Ok(cook(p, path, "desktop", None)?.objects)
}
pub fn decode(s: &Snapshot) -> io::Result<Project> {
    let blob = s
        .asset(SCRIPT)
        .ok_or_else(|| io::Error::other("missing scene document"))?;
    Project::decode(&s.cache().read(blob)?)
}
pub fn cook(
    p: &Project,
    path: &Path,
    target: &str,
    base: Option<&Snapshot>,
) -> io::Result<xrack::game::content::Review> {
    p.validate()?;
    if p.district.buildings == p.district.trees
        || p.district.buildings >= SHADER
        || p.district.trees >= SHADER
    {
        return Err(io::Error::other("district asset IDs collide"));
    }
    let source = Snapshot::open(path.join("world"))?;
    let mut edit = source.edit();
    for (id, mesh) in [
        (p.district.buildings, Mesh3D::Box),
        (p.district.trees, Mesh3D::Sphere),
    ] {
        let vertices = mesh
            .vertices()
            .iter()
            .map(|v| Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
            })
            .collect::<Vec<_>>();
        let (_, artifact) = Geometry::compile(source.cache(), target, &vertices)?;
        edit.bind_geometry(id, artifact.blob)?;
    }
    let rows = p.district.generate([0, 0], 1)?;
    edit.set([0, 0], rows)?;
    let document = p.encode()?;
    let soundtrack = source
        .cache()
        .derive(target, "mix-pcm-s16-v1", &[&document], || mix(p))?;
    let shader = source
        .cache()
        .derive(target, "surface-wgsl-v1", &[&document], || {
            Ok(p.finish.compile()?.source.as_bytes().to_vec())
        })?;
    edit.bind(SCRIPT, Some(source.cache().store(&document)?))?;
    edit.bind(AUDIO, Some(soundtrack.blob))?;
    edit.bind(SHADER, Some(shader.blob))?;
    let world = edit.commit()?;
    let dir = if base.is_some() { "patch" } else { "package" };
    world.publish(target, base, &path.join(dir))
}
pub fn audio(p: &Project, path: &Path) -> io::Result<()> {
    p.validate()?;
    let data = mix(p)?;
    std::fs::create_dir_all(path)?;
    std::fs::write(path.join("mix.wav"), data)
}
fn mix(p: &Project) -> io::Result<Vec<u8>> {
    let mut mixer = Mixer::new(48000, 1, 8)?;
    let seq = &p.sequence;
    if seq.duration_ms > 60_000 {
        return Err(io::Error::other("Offline preview limit 60 s"));
    }
    let pulse: Arc<[f32]> = (0..12000)
        .map(|i| {
            let t = i as f32 / 48000.;
            (t * std::f32::consts::TAU * 440.).sin() * (-t * 18.).exp()
        })
        .collect();
    for (i, cue) in seq.cues.iter().enumerate() {
        if cue.key != "pulse" {
            continue;
        }
        mixer.enqueue(
            i as u64,
            u64::from(cue.at) * 48,
            Voice {
                mono: pulse.clone(),
                position: [
                    seq.sample(Channel::ActorX, cue.at as f64, 0.) as f32,
                    0.,
                    1.,
                ],
                gain: 1.,
                radius: 8.,
                obstruction: 0.,
                bus: 0,
                repeat: false,
            },
        )?;
    }
    let mut output = vec![[0.; 2]; seq.duration_ms as usize * 48];
    for (i, block) in output.chunks_mut(256).enumerate() {
        let gain = seq.sample(Channel::Volume, i as f64 * 256. / 48., 1.) as f32;
        mixer.bus(
            0,
            Bus {
                gain,
                muted: false,
                send: 0.2,
            },
        )?;
        mixer.render([0.; 3], [1., 0., 0.], block)?;
    }
    mixer.wave(&output)
}
