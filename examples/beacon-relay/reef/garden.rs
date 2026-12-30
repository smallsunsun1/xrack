//! Render one gameplay state as rigged artwork and as a stream of graph inputs.
use crate::{
    art::*,
    assets::Assets,
    course::{Course, EXIT, SIZE},
    effects, fx, view,
};
use std::{cell::RefCell, rc::Rc};
use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};

pub struct Garden {
    pub game: Course,
    pub viewport: Rc<RefCell<view::Stage>>,
    pub current: effects::Player,
    original: WorldMap,
    stored_light: Option<LightMap>,
    tiles: view::Mounted,
    koi: view::Mounted,
    wake: fx::Event,
    chips: fx::Event,
    pearl: fx::Event,
    next: u64,
    physics: PhysicsWorld3D,
    wall: Option<i64>,
    fragments: Vec<Debris>,
    angle: f32,
}
fn physics() -> PhysicsWorld3D {
    PhysicsWorld3D::new(Vector3D::new(0., 1.75, 0.), 1. / 60.)
}

impl Garden {
    pub fn load() -> Result<Self> {
        let Assets {
            course,
            art,
            tiles,
            koi,
            graph,
        } = Assets::load()?;
        let original = course.world.clone();
        let viewport = Rc::new(RefCell::new(view::Stage::new(art, Camera::new(SIZE))));
        let program = graph.compile(fx::Limits::desktop())?;
        let channel =
            |name: &str| fx::Event::external(&program, &fx::Signal::Channel(name.into()), [0.; 3]);
        let (wake, chips, pearl) = (channel("wake")?, channel("break")?, channel("pearl")?);
        let current =
            effects::Player::new(graph, effects::Assets::default(), fx::Limits::desktop())?;
        let mut garden = Self {
            game: course,
            viewport,
            current,
            tiles,
            koi,
            original,
            stored_light: None,
            wake,
            chips,
            pearl,
            next: 100_000,
            physics: physics(),
            wall: None,
            fragments: vec![],
            angle: 0.,
        };
        garden.rebuild()?;
        Ok(garden)
    }
    fn sync_light(&mut self) {
        let mut stage = self.viewport.borrow_mut();
        let current = &mut stage.art.baked;
        let g = &self.game;
        if g.indirect || g.crates != 0 || g.remaining.len() != g.total {
            if current.is_some() {
                self.stored_light = current.take();
            }
        } else if current.is_none() {
            *current = self.stored_light.take();
        }
    }
    fn rebuild(&mut self) -> Result<()> {
        self.sync_light();
        let g = &self.game;
        let outline = |shadow| {
            g.index
                .boundary(&g.world, &g.index.layers[0], [[0.; 2], SIZE], shadow)
        };
        let walls = outline(false)?;
        if let Some(handle) = self.wall.take() {
            self.physics.remove(handle);
        }
        if !walls.edges().is_empty() {
            let handle = self.physics.add_body(
                Point3D::new(0., 0., 0.),
                Vector3D::default(),
                walls.walls(0.01, 1., 10.)?,
                0.,
                0.62,
                0.35,
            );
            if handle == 0 {
                return Err("Cannot attach the lagoon walls".into());
            }
            self.physics.set_contact_reports(handle, true, false);
            self.wall = Some(handle);
        }
        self.viewport.borrow_mut().art.lighting.edges = outline(true)?.edges().to_vec();
        Ok(())
    }
    pub fn command(&mut self, op: &str) -> Result<()> {
        match op {
            "surge" => self.game.surge(),
            "outfit" => self.game.outfit = !self.game.outfit,
            "light" => {
                self.game.indirect = !self.game.indirect;
                self.sync_light();
            }
            "reset" => {
                let mut next = Course::new(self.game.index.clone(), self.original.clone())?;
                next.indirect = self.game.indirect;
                next.outfit = self.game.outfit;
                self.game = next;
                self.fragments.clear();
                self.physics = physics();
                self.wall = None;
                self.current.reset();
                self.angle = 0.;
                self.next = 100_000;
                self.rebuild()?;
            }
            _ => return Err("Unknown game command".into()),
        }
        Ok(())
    }
    fn emit(&self, mut event: fx::Event, pos: Point) -> Result<()> {
        let [x, y] = [pos[0] * 1040. / SIZE[0], pos[1] * 400. / SIZE[1]];
        event.particle.data[fx::POS] = [x, y, 0., 0.];
        event.particle.data[fx::CONTACT] = [x, y, 0., 1.];
        self.current.send(event)
    }
    fn burst(&mut self, hit: Shatter) -> Result<()> {
        if hit.tile.id == 5 {
            return self.emit(self.pearl, hit.position);
        }
        let burst = Burst {
            origin: hit.position,
            seed: self.next as u32,
            pieces: 8,
            speed: 102.,
            inherited: [0., -54.],
            ..Default::default()
        };
        let mut parts = hit.split(&burst)?;
        let id = &self.game.world.palette[&hit.tile.id].frame;
        let frame = self
            .tiles
            .atlas
            .frames
            .get(id)
            .ok_or("Missing crate frame")?;
        let size = self.tiles.atlas.pages[frame.page as usize].pixels.size();
        for shard in &mut parts {
            for uv in &mut shard.mesh.uv {
                *uv = frame.uv(
                    [uv[0] * frame.size[0] as f32, uv[1] * frame.size[1] as f32],
                    size,
                );
            }
        }
        let settings = DebrisSettings {
            ttl: 0.82,
            damping: 1.7,
            layer: 2,
            mask: 1,
            ..Default::default()
        };
        let material = Material {
            sheet: Some(self.tiles.first + frame.page),
            ..Default::default()
        };
        self.fragments.push(Debris::attach(
            &self.physics,
            parts,
            settings,
            self.next,
            material,
        )?);
        self.next += 128;
        self.emit(self.chips, hit.position)
    }
    pub fn step(&mut self, manual: Point) -> Result<()> {
        if self.game.won {
            return Ok(());
        }
        let hits = self.game.step(manual)?;
        if !hits.is_empty() {
            self.rebuild()?;
        }
        for hit in hits {
            self.burst(hit)?;
        }
        if !self.physics.step() {
            return Err("Debris simulation failed".into());
        }
        for pieces in &mut self.fragments {
            pieces.collect(1. / 60., 0.01)?;
        }
        self.fragments.retain(|v| !v.draws().is_empty());
        let g = &self.game;
        let [x, y] = g.heading;
        let turn = y.atan2(x) - self.angle;
        self.angle += turn.sin().atan2(turn.cos()) * 0.31;
        if g.speed > 1. && g.steps.is_multiple_of(2) {
            let tail = [
                g.at[0] - self.angle.cos() * 13.,
                g.at[1] - self.angle.sin() * 13.,
            ];
            self.emit(self.wake, tail)?;
        }
        self.current.seek(g.steps)?;
        if g.steps.is_multiple_of(240) {
            self.current.compact();
        }
        Ok(())
    }

    fn swim(&self, art: &mut view::Artwork) -> Result<()> {
        let g = &self.game;
        let offset = Transform::trs(
            self.koi.book.canvas.map(|side| -0.5 * side as f32),
            0.,
            [1.; 2],
        );
        let pos = g.at;
        let mirror = if self.angle.cos() < 0. { -1. } else { 1. };
        let mut actor = view::Actor::new(
            50_000,
            offset.then(Transform::trs(pos, self.angle, [-0.26, 0.26 * mirror])),
        );
        actor.plane = 8;
        let key = self
            .koi
            .book
            .wardrobes
            .keys()
            .next()
            .ok_or("Missing costume")?;
        let mut look = view::Appearance {
            outfit: Some(if g.outfit { "Ribbon" } else { "Pearl" }.into()),
            ..Default::default()
        };
        // The asset defines the timing, joint angles and body motion.
        // Gameplay only controls the influence according to swim speed.
        look.motion.weight = 0.45 + 0.55 * (g.speed / 180.).clamp(0., 1.);
        actor.layers.insert(key.clone(), look);
        self.koi.play(art, &actor, "default", g.steps * 1000 / 60)?;
        Ok(())
    }
    pub fn paint(&self) -> Result<()> {
        let g = &self.game;
        let time = g.steps as f32 / 60.;
        let mut stage = self.viewport.borrow_mut();
        let art = &mut stage.art;
        art.clear_draws();
        self.tiles
            .map(art, &g.index, &g.world, 1, g.steps * 1000 / 60)?;
        for parts in &self.fragments {
            art.draws.extend(parts.draws().iter().cloned().map(|mut d| {
                d.key.plane = 4;
                d
            }));
        }
        art.indirect = g.indirect.then_some(view::Indirect {
            size: [100, 39],
            reflectance: 0.42,
            ..Default::default()
        });
        g.index.lights.apply(
            &mut art.lighting,
            self.tiles.first,
            self.tiles.atlas.pages.len(),
        )?;
        let ready = g.remaining.is_empty();
        let mut light = |p, rgb, radius| {
            let mut lamp = Lamp::point(p, radius, rgb);
            lamp.softness = 4.;
            art.lighting.lights.push(lamp);
        };
        light(g.at, [1.6, 1.19, 0.88], 96.);
        light(EXIT, [2.45, 1.56, 0.54], if ready { 154. } else { 81. });
        for cell in &g.remaining {
            let p = g.world.layout.center(*cell);
            let wave = (time * 3.2 + p[0]).sin();
            light(p, [0.24, 1.35 + 0.22 * wave, 1.44], 82.);
        }
        markers(g, art, time);
        self.swim(art)
    }
}

// Geometric signals are unlit. Their colors stay legible under both light rigs.
fn markers(g: &Course, art: &mut view::Artwork, time: f32) {
    let mut id = 30_000;
    let mut arc = |at: Point, r: f32, n: u32, turn: f32, width: f32, tint: [f32; 4]| {
        let mut mesh = Mesh::default();
        for i in 0..=n {
            let (s, c) = (turn + i as f32 * std::f32::consts::TAU / n as f32).sin_cos();
            for radius in [r, (r - width).max(0.)] {
                mesh.points.push([c * radius, s * radius]);
                mesh.uv.push([0.; 2]);
            }
            if i < n {
                let k = i * 2;
                mesh.indices.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
            }
        }
        let mut item = Draw::new(id, mesh);
        item.transform.offset = at;
        item.key.plane = 3;
        item.material.lights = 0;
        item.material.tint = tint;
        art.draws.push(item);
        id += 1;
    };
    for (i, &cell) in g.remaining.iter().enumerate() {
        let [x, y] = g.world.layout.center(cell);
        let pulse = (time * 3.7 + i as f32 * 1.77).sin();
        arc(
            [x, y],
            16.5 + 1.2 * pulse,
            6,
            1.57,
            1.1,
            [0.55, 1., 0.95, 0.65 + 0.24 * pulse],
        );
        arc(
            [x + 8., y - 12. + 2. * pulse],
            2.6,
            4,
            0.,
            2.6,
            [0.94, 1., 1., 0.95],
        );
    }
    let gold = [1., 0.68, 0.22, 1.];
    let ready = g.remaining.is_empty();
    let radius = if ready {
        24. + (time * 3.).sin() * 2.
    } else {
        19.
    };
    arc(EXIT, radius, 6, time * 0.46, 2.1, gold);
    arc(
        EXIT,
        radius - 3.7,
        6,
        -time * 0.31,
        0.95,
        [1., 0.91, 0.42, 0.87],
    );
    arc(EXIT, 9., 4, 0., if ready { 9. } else { 2.6 }, gold);
    if let Some(&p) = g.target.back() {
        arc(
            p,
            9. + (time * 7.).sin() * 2.,
            24,
            0.,
            1.25,
            [1., 0.96, 0.71, 0.9],
        );
    }
}
