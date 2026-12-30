//! Rewindable liquid workbench. Only the initial world, timed impulses,
//! material and simulation settings are saved.
use super::*;
use panel::{BLUE, Diagram, MINT, PLUM};
use xrack::game::liquid::{self as fluid, Recipe, Reservoir, Source, Splash};
use xrack_runtime::{
    MeshAsset3D, Point3D, RecordList, Vector3D,
    scene3d::{Mesh3D, MeshAsset, record_objects},
};

pub(super) struct Wet {
    history: History<Recipe>,
    current: fluid::Playback,
    path: Option<PathBuf>,
    pub stage: Rc<RefCell<view::Stage>>,
    pub binding: String,
    _paint: effects::Binding,
    pub spray: f32,
    pub radius: f32,
    pub probes: bool,
}
fn recipe(choice: usize) -> Result<Recipe> {
    let mut splashes = vec![];
    let source = if choice == 2 {
        let mut b = fluid::Basin::lake([50, 32], 0.11, -0.05, |x, z| {
            let (u, v) = (x as f32 - 24., z as f32 - 15.);
            -0.74 + 1.22 * (-(u * u + v * v) / 55.).exp()
        })?;
        b.origin = [-2.75, -1.76];
        for t in [4, 84, 164, 244] {
            splashes.push(Splash {
                tick: t,
                at: [-1.7, 0., -0.9],
                radius: 0.34,
                velocity: [0.065, 0., 0.05],
                volume: 0.055,
            });
        }
        Source::Shore(b)
    } else {
        let (cells, spacing, top) = if choice == 0 {
            ([64, 26, 1], 0.12, [28, 21, 1])
        } else {
            ([24, 14, 12], 0.18, [9, 11, 10])
        };
        let domain = fluid::Tank {
            cells,
            spacing,
            origin: cells.map(|n| -(n as f32) * spacing * 0.5),
            iterations: 18,
            flip: 0.92,
            ..Default::default()
        };
        let mut obstacles = vec![];
        if choice == 0 {
            obstacles.push(fluid::Object::fixed(
                1,
                [0.5, -1.05, 0.],
                fluid::Shape::Ball { radius: 0.48 },
            ));
        }
        if choice == 1 {
            obstacles.push(fluid::Object::fixed(
                2,
                [0.32, -0.82, 0.08],
                fluid::Shape::Ball { radius: 0.42 },
            ));
        }
        splashes.push(Splash {
            tick: 54,
            at: [0.2, -0.9, 0.],
            radius: 1.05,
            velocity: [0.8, 3.8, 0.],
            volume: 0.,
        });
        Source::Tank {
            domain,
            fill: vec![fluid::Fill {
                from: [0; 3],
                to: top,
                velocity: [1.2, 0., 0.],
            }],
            obstacles,
        }
    };
    Ok(Recipe {
        source,
        duration: 360,
        material: Default::default(),
        splashes,
    })
}
impl Wet {
    pub fn new(path: Option<&Path>, sample: Sample, tick: u64) -> Result<Self> {
        let asset = if let Some(path) = path {
            Recipe::decode(&atelier::read(path, 32 << 20)?)?
        } else {
            recipe(match sample {
                Sample::Tide => 2,
                Sample::Reservoir => 1,
                _ => 0,
            })?
        };
        let mut current = asset.start()?;
        current.seek(&asset, tick.min(u64::from(asset.duration)) as u32)?;
        let (stage, binding, paint) = session::stage(view::Artwork::new([800., 308.]))?;
        Ok(Self {
            history: History::new(asset)?,
            current,
            path: path.map(Path::to_owned),
            stage,
            binding,
            _paint: paint,
            spray: 3.,
            radius: 0.6,
            probes: true,
        })
    }
    pub fn name(&self) -> String {
        self.path
            .as_deref()
            .map_or_else(|| "cove.xrwater".into(), name)
    }
    pub fn dirty(&self) -> bool {
        self.history.dirty()
    }
    pub fn duration(&self) -> u64 {
        u64::from(self.history.get().duration)
    }
    pub fn seek(&mut self, tick: u64) -> Result<()> {
        self.current
            .seek(self.history.get(), tick.min(self.duration()) as u32)
    }
    pub fn details(&self) -> serde_json::Value {
        serde_json::json!({"solver":self.kind(),"tick":self.current.cursor,"volume":self.current.volume(),
            "particles":self.count(),"substeps":self.current.subdivisions,"metric":self.current.metric,"pulses":self.history.get().splashes.len()})
    }
    pub fn save(&mut self, path: &Path, edited: bool) -> Result<()> {
        required(path, "xrwater")?;
        atelier::publish(path, &self.history.get().encode()?)?;
        if edited {
            self.path = Some(path.to_owned());
            self.history.mark_saved()?;
        }
        Ok(())
    }
    fn apply(&mut self, next: Recipe, tick: u64) -> Result<()> {
        let mut state = next.start()?;
        state.seek(&next, tick.min(u64::from(next.duration)) as u32)?;
        self.history.edit(|r| {
            *r = next;
            Ok(())
        })?;
        self.current = state;
        Ok(())
    }
    pub fn history(&mut self, undo: bool, tick: u64) -> Result<()> {
        if if undo {
            self.history.undo()?
        } else {
            self.history.redo()?
        } {
            self.current = self.history.get().start()?;
            self.seek(tick)?;
        }
        Ok(())
    }
    pub fn sample(&mut self, index: usize) -> Result<()> {
        if index > 2 {
            return Err("Unknown liquid sample".into());
        }
        self.apply(recipe(index)?, 0)
    }
    pub fn edit(&mut self, key: &str, value: &str, tick: u64) -> Result<()> {
        let mut asset = self.history.get().clone();
        match key {
            "liquid-radius" => {
                self.radius = fields::number(value, 0.01, 10.)?;
                return Ok(());
            }
            "liquid-spray" => {
                self.spray = fields::number(value, 0., 20.)?;
                return Ok(());
            }
            "liquid-ior" => asset.material.ior = fields::number(value, 1., 3.)?,
            "liquid-tint" => asset.material.color = serde_json::from_str(value).map_err(err)?,
            "liquid-rough" => asset.material.roughness = fields::number(value, 0., 1.)?,
            "liquid-light" => asset.material.transmission = fields::number(value, 0., 1.)?,
            "liquid-level" => asset.material.threshold = fields::number(value, 0.01, 1.5)?,
            "liquid-cues" => asset.splashes = serde_json::from_str(value).map_err(err)?,
            _ => match &mut asset.source {
                Source::Tank {
                    domain,
                    fill,
                    obstacles,
                } => match key {
                    "liquid-flip" => domain.flip = fields::number(value, 0., 1.)?,
                    "liquid-solve" => domain.iterations = value.parse().map_err(err)?,
                    "liquid-body" => *obstacles = serde_json::from_str(value).map_err(err)?,
                    "liquid-fill" => *fill = serde_json::from_str(value).map_err(err)?,
                    "liquid-pool" => *domain = serde_json::from_str(value).map_err(err)?,
                    _ => return Err("Unknown water property".into()),
                },
                Source::Shore(b) => match key {
                    "liquid-gravity" => b.gravity = fields::number(value, 0.01, 100.)?,
                    "liquid-drag" => b.friction = fields::number(value, 0., 100.)?,
                    _ => return Err("Unknown shallow-water property".into()),
                },
            },
        }
        self.apply(asset, tick)
    }
    pub fn pulse(&mut self, tick: u64, p: art::Point) -> Result<()> {
        let at = match &self.current.water {
            Reservoir::Flip(v) => {
                let t = v.state().tank;
                let [x, y] = project(t).inverse().ok_or("Bad tank dimensions")?.map(p);
                [
                    x,
                    y,
                    t.origin[2] + (t.cells[2] / 2) as f32 * t.spacing + t.spacing * 0.5,
                ]
            }
            Reservoir::Sea(b) => [
                b.origin[0] + p[0] / 800. * b.size[0] as f32 * b.spacing,
                0.,
                b.origin[1] + p[1] / 308. * b.size[1] as f32 * b.spacing,
            ],
        };
        self.world_pulse(tick, at)
    }
    pub fn world_pulse(&mut self, tick: u64, mut at: [f32; 3]) -> Result<()> {
        let time = tick.min(self.duration() - 1) as u32;
        let mut recipe = self.history.get().clone();
        let (velocity, volume) = match &self.current.water {
            Reservoir::Flip(v) => {
                let t = v.state().tank;
                if t.dimensions() == 2 {
                    at[2] = t.origin[2] + t.spacing * 0.5;
                }
                if (0..t.dimensions())
                    .any(|k| at[k] < t.origin[k] - 1e-4 || at[k] > t.max()[k] + 1e-4)
                {
                    return Err("Select a point in the water domain".into());
                }
                ([self.spray * 0.25, self.spray, 0.], 0.)
            }
            Reservoir::Sea(_) => (
                [0.015 * self.spray, 0., 0.02 * self.spray],
                0.02 * self.spray,
            ),
        };
        recipe.splashes.push(Splash {
            tick: time,
            at,
            velocity,
            volume,
            radius: self.radius,
        });
        recipe.splashes.sort_by_key(|p| p.tick);
        self.apply(recipe, u64::from(time) + 1)
    }
    pub fn clear(&mut self, tick: u64) -> Result<()> {
        let mut recipe = self.history.get().clone();
        recipe.splashes.clear();
        self.apply(recipe, tick)
    }
    fn count(&self) -> usize {
        match &self.current.water {
            Reservoir::Flip(v) => v.particles().len(),
            Reservoir::Sea(b) => b.cells.iter().filter(|v| v.depth > 1e-6).count(),
        }
    }
    fn kind(&self) -> usize {
        match &self.current.water {
            Reservoir::Flip(v) => v.state().tank.dimensions() - 2,
            Reservoir::Sea(_) => 2,
        }
    }
    pub fn panels(&self, ui: &mut AtelierDesk) {
        let config = self.history.get();
        ui.set_heading(self.name());
        ui.set_guide(self.probes);
        ui.set_sections(
            ["liquid-planar", "liquid-space", "liquid-shore"]
                .into_iter()
                .enumerate()
                .map(|(i, key)| tool(i, key, i == self.kind(), MINT))
                .collect(),
        );
        ui.set_tools(
            ["liquid-inject", "liquid-mark", "liquid-clear"]
                .into_iter()
                .enumerate()
                .map(|(i, key)| tool(i, key, i == 1 && self.probes, BLUE))
                .collect(),
        );
        ui.set_subject(["FLIP   /   2D", "FLIP   /   3D", "SWE   /   XZ"][self.kind()].into());
        ui.set_scope(self.name());
        let mut forms = vec![
            field("liquid-radius", "Radius", self.radius),
            field("liquid-spray", "Kick", self.spray),
        ];
        match &config.source {
            Source::Tank {
                domain,
                fill,
                obstacles,
            } => forms.extend([
                field("liquid-flip", "FLIP", domain.flip),
                field("liquid-solve", "Pressure iterations", domain.iterations),
                field("liquid-body", "Obstacles", pose::json(obstacles)),
                field("liquid-fill", "Seed blocks", pose::json(fill)),
                field("liquid-pool", "Domain", pose::json(domain)),
            ]),
            Source::Shore(b) => forms.extend([
                field("liquid-gravity", "Gravity", b.gravity),
                field("liquid-drag", "Bed friction", b.friction),
            ]),
        }
        forms.extend([
            field("liquid-level", "Surface", config.material.threshold),
            field("liquid-ior", "IOR", config.material.ior),
            field("liquid-rough", "Roughness", config.material.roughness),
            field("liquid-light", "Transmission", config.material.transmission),
            field("liquid-tint", "Color", pose::json(&config.material.color)),
            field("liquid-cues", "Pulses", pose::json(&config.splashes)),
        ]);
        ui.set_fields(forms);
        let mut diagram = Diagram::default();
        let labels = if self.kind() == 2 {
            ["bed", "flux", "gravity", "wave"]
        } else {
            ["particles", "grid", "pressure", "surface"]
        };
        for (i, l) in labels.into_iter().enumerate() {
            diagram.block(
                i,
                l,
                ["01", "02", "03", "04"][i],
                [18. + i as f32 * 196., 56. + (i % 2) as f32 * 54.],
                false,
                if i == 2 { PLUM } else { MINT },
            );
            if i > 0 {
                diagram.link(i - 1, i);
            }
        }
        diagram.publish(ui);
        ui.set_telemetry(metric(
            "water-stats",
            config.splashes.len(),
            config.duration,
            "",
        ));
    }
    pub fn pose(&mut self, tick: u64, world: bool, ui: &mut AtelierDesk) -> Result<f32> {
        self.seek(tick)?;
        let mut stage = self.stage.borrow_mut();
        let a = &mut stage.art;
        a.clear_draws();
        a.textures.clear();
        let config = self.history.get();
        let mut dots = vec![];
        if world {
            ui.set_scenery(space(&self.current.water, config, self.current.cursor)?);
        } else {
            match &self.current.water {
                Reservoir::Flip(v) => {
                    paint(a, v, config, self.current.cursor, &mut dots, self.probes)?
                }
                Reservoir::Sea(b) => lake(a, b)?,
            }
        }
        ui.set_rate_info(metric(
            "water-volume",
            format!("{:.3}", self.current.volume()),
            "",
            "",
        ));
        ui.set_usage(metric(
            "water-load",
            self.count(),
            self.current.subdivisions,
            "",
        ));
        ui.set_made(metric(
            if self.kind() == 2 {
                "water-speed"
            } else {
                "water-div"
            },
            format!("{:.5}", self.current.metric),
            "",
            "",
        ));
        ui.set_mesh_path(String::new());
        ui.set_dots(dots);
        ui.set_legend(note(if world { "water-pick" } else { "water-click" }));
        Ok(self.current.metric.min(1.))
    }
}
fn project(t: fluid::Tank) -> art::Transform {
    let size = t.cells.map(|n| n as f32 * t.spacing);
    let k = (770. / size[0]).min(276. / size[1]);
    art::Transform::trs(
        [
            400. - k * (t.origin[0] + size[0] * 0.5),
            154. + k * (t.origin[1] + size[1] * 0.5),
        ],
        0.,
        [k, -k],
    )
}
fn panel_rect(
    art: &mut view::Artwork,
    id: u64,
    at: art::Point,
    size: art::Point,
    color: [f32; 4],
) -> Result<()> {
    let mut d = art::Draw::new(id, art::Mesh::grid(size, [1; 2])?);
    d.transform.offset = at;
    d.material.tint = color;
    d.material.lights = 0;
    art.draws.push(d);
    Ok(())
}
fn paint(
    a: &mut view::Artwork,
    fluid: &fluid::Liquid,
    config: &Recipe,
    tick: u32,
    dots: &mut Vec<StrokeDot>,
    show: bool,
) -> Result<()> {
    let domain = fluid.state().tank;
    let t = project(domain);
    for i in 0..32 {
        let f = i as f32 / 32.;
        panel_rect(
            a,
            i + 1,
            [0., i as f32 * 9.625],
            [800., 9.7],
            [0.006 + 0.024 * f, 0.019 + 0.09 * f, 0.046 + 0.11 * f, 1.],
        )?;
    }
    for i in 0..20 {
        let x = 18. + i as f32 * 40.;
        let y = 92. + 45. * (i as f32 * 2.08).sin();
        panel_rect(
            a,
            i + 40,
            [x, y],
            [22., 280. - y],
            [0.014, 0.047, 0.085, 1.],
        )?;
        panel_rect(
            a,
            i + 60,
            [x + 5., y + 3.],
            [12., 2.],
            [0.32, 0.72, 0.79, 1.],
        )?;
    }
    let layer = domain.cells[2] / 2;
    if let Some(mesh) = fluid.section(layer, config.material.threshold)? {
        let mut draw = art::Draw::new(120, mesh);
        let elevation = draw
            .mesh
            .points
            .iter()
            .map(|&p| t.map(p)[1])
            .fold(314., f32::min);
        draw.transform = t;
        draw.material.tint = config.material.color;
        draw.material.lights = 0;
        draw.material.blend = art::Blend::Water;
        draw.material.water = art::WaterSurface {
            level: elevation,
            phase: tick as f32 / 50.,
            amplitude: 3.6,
            wavelength: 44.,
            ..Default::default()
        };
        a.draws.push(draw);
    }
    if show {
        for p in fluid
            .particles()
            .iter()
            .filter(|p| p.foam > 0.14 || p.velocity[1] > 0.75)
            .take(1600)
        {
            let [x, y] = t.map([p.position[0], p.position[1]]);
            dots.push(StrokeDot {
                x: x.into(),
                y: y.into(),
                radius: (1.2 + p.foam).into(),
                tone: Color(0xd3fffbc0),
            });
        }
    }
    if let Source::Tank { obstacles, .. } = &config.source {
        for (i, o) in obstacles.iter().enumerate() {
            let object = o.pose_at(tick as f32 / 60.)?;
            let z = if domain.dimensions() == 2 {
                object.center[2]
            } else {
                domain.origin[2] + (layer as f32 + 0.5) * domain.spacing
            };
            let Some(mesh) = object.section(z)? else {
                continue;
            };
            let mut d = art::Draw::new(130 + i as u64, mesh);
            d.transform = t;
            d.material.lights = 0;
            d.material.tint = [0.95, 0.42, 0.12, 1.];
            a.draws.push(d);
        }
    }
    for i in 0..2 {
        let k = t.x[0];
        let size = [
            domain.cells[0] as f32 * domain.spacing * k,
            domain.cells[1] as f32 * domain.spacing * k,
        ];
        let left = 400. - size[0] * 0.5;
        panel_rect(
            a,
            500 + i,
            [left + i as f32 * size[0] - 1., 154. - size[1] * 0.5],
            [2., size[1]],
            [0.24, 0.6, 0.8, 1.],
        )?;
        if i == 0 {
            panel_rect(
                a,
                505,
                [left, 154. + size[1] * 0.5],
                [size[0], 2.],
                [0.24, 0.6, 0.8, 1.],
            )?;
        }
    }
    Ok(())
}
fn lake(a: &mut view::Artwork, b: &fluid::Basin) -> Result<()> {
    let mut image = art::Image::blank(b.size)?;
    let w = b.size[0] as usize;
    for (i, c) in b.cells.iter().enumerate() {
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        let level = c.level() + 0.05;
        let u = c.velocity();
        let highlight = (level * 230. + u[0].hypot(u[1]) * 90.).clamp(0., 115.);
        let color = if c.wall || c.depth < 1e-5 {
            [182, 120, 56, 255]
        } else {
            let sea = (1. - c.depth).clamp(0., 1.);
            [
                (12. + highlight) as u8,
                (78. + sea * 104. + highlight) as u8,
                (136. + sea * 72. + highlight) as u8,
                255,
            ]
        };
        image.put([x, y], color);
    }
    a.textures.push(image);
    let mut d = art::Draw::new(1, art::Mesh::grid([800., 308.], [1, 1])?);
    d.material.sheet = Some(0);
    d.material.lights = 0;
    a.draws.push(d);
    Ok(())
}
fn space(
    reservoir: &Reservoir,
    config: &Recipe,
    tick: u32,
) -> Result<std::sync::Arc<xrack_runtime::scene3d::SceneModel>> {
    let (lower, upper) = match reservoir {
        Reservoir::Flip(v) => {
            let t = v.state().tank;
            (t.origin, t.max())
        }
        Reservoir::Sea(b) => {
            let lo = b.cells.iter().map(|c| c.bed).fold(f32::INFINITY, f32::min);
            let hi = b
                .cells
                .iter()
                .map(|c| c.level())
                .fold(f32::NEG_INFINITY, f32::max);
            let [x, z] = b.center(0);
            let [u, w] = b.center(b.cells.len() - 1);
            ([x, lo, z], [u, hi.max(lo + b.spacing), w])
        }
    };
    let dims: [f32; 3] = std::array::from_fn(|k| (upper[k] - lower[k]).max(0.01));
    let anchor: [f32; 3] = std::array::from_fn(|k| (upper[k] + lower[k]) * 0.5);
    let factor = (6.25 / dims[0]).min(2.85 / dims[1]).min(4.15 / dims[2]);
    let mut rows = vec![];
    let mut object = |mesh: Mesh3D, name: &str, pos: [f32; 3], size: [f32; 3], color| {
        let [x, y, z] = std::array::from_fn(|k| f64::from((pos[k] - anchor[k]) * factor));
        let pose = rupture::Pose {
            at: Point3D::new(x, y, z),
            rotation: Vector3D::default(),
        };
        rows.push(rupture::model(
            &MeshAsset3D::new(MeshAsset::Static(mesh)),
            name.into(),
            pose,
            size.map(|v| f64::from(v * factor)),
            Color(color),
        ));
    };
    let planar = matches!(reservoir,Reservoir::Flip(f) if f.state().tank.dimensions()==2);
    let depth = if planar { dims[0] * 0.19 } else { dims[2] };
    let rim = 0.048 / factor;
    let base = lower[1] - rim;
    object(
        Mesh3D::Box,
        "base",
        [anchor[0], base, anchor[2]],
        [dims[0] + rim * 3., rim * 2., depth + rim * 3.],
        0x33576bff,
    );
    if let Reservoir::Sea(b) = reservoir {
        if let Some(v) = b.bed_mesh([0.012, 0.13, 0.17, 1.], [0.9, 0.55, 0.21, 1.])? {
            object(v, "bed", [0.; 3], [1.; 3], 0xffffffff);
        }
    } else if let Source::Tank { obstacles, .. } = &config.source {
        for (i, b) in obstacles.iter().enumerate() {
            let mesh = b.pose_at(tick as f32 / 60.)?.mesh()?;
            object(mesh, &format!("obstacle-{i}"), [0.; 3], [1.; 3], 0xffb459ff);
        }
    }
    // Thin measurement rails show the domain without hiding the surface.
    for side in 0..2 {
        let s = if side == 0 { -1. } else { 1. };
        object(
            Mesh3D::Box,
            &format!("depth-{side}"),
            [
                anchor[0],
                base + rim * 1.25,
                anchor[2] + s * (depth + rim) * 0.5,
            ],
            [dims[0] + rim * 1.5, rim * 0.65, rim * 0.75],
            0x5db9b9ff,
        );
        object(
            Mesh3D::Box,
            &format!("width-{side}"),
            [
                anchor[0] + s * (dims[0] + rim) * 0.5,
                base + rim * 1.25,
                anchor[2],
            ],
            [rim * 0.75, rim * 0.65, depth + rim * 1.5],
            0x5db9b9ff,
        );
        if !matches!(reservoir, Reservoir::Sea(_)) {
            object(
                Mesh3D::Box,
                &format!("rod-{side}"),
                [
                    anchor[0] + s * (dims[0] + rim) * 0.5,
                    anchor[1],
                    anchor[2] - depth * 0.5,
                ],
                [rim * 0.72, dims[1], rim * 0.72],
                0x5db9b9ff,
            );
        }
    }
    for i in 0..=20 {
        let scale = if i % 5 == 0 { 2.5 } else { 1.2 };
        object(
            Mesh3D::Box,
            &format!("scale-{i}"),
            [
                lower[0] + dims[0] * i as f32 / 20.,
                base + rim * 1.6,
                anchor[2] + depth * 0.5 + rim * 0.45,
            ],
            [rim * 0.55, rim * 0.4, scale * rim],
            0xebecceff,
        );
    }
    let style = config.material;
    let mesh = match reservoir {
        Reservoir::Flip(fluid) if fluid.state().tank.dimensions() == 3 => fluid.mesh(style)?,
        Reservoir::Sea(b) => b.mesh(style)?,
        Reservoir::Flip(f) => f.sheet(style)?,
    };
    if let Some(v) = mesh {
        object(v, "water", [0.; 3], [1.; 3], 0xffffffff);
    }
    Ok(record_objects(
        &RecordList::new("Shard", rows),
        |_| None,
        |_| None,
    ))
}
