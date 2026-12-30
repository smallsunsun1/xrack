//! World-space art. Only the HUD lives in the UI layer, and camera motion
//! uses the same projection for tessellated sprites and the particle graph.
use crate::{art::*, game::*, harbor::Harbor, view};
use std::f32::consts::TAU;
fn linear(hex: u32, a: f32) -> [f32; 4] {
    let c = |shift: u32| (((hex >> shift) & 255) as f32 / 255.).powf(2.2);
    [c(16), c(8), c(0), a]
}
struct Canvas<'a> {
    art: &'a mut view::Artwork,
    props: &'a view::Mounted,
    id: u64,
    cam: f32,
    light_sprite: u32,
}
impl Canvas<'_> {
    fn add(&mut self, mesh: Mesh, transform: Transform, material: Material, plane: i32) {
        self.id += 1;
        let mut d = Draw::new(self.id, mesh);
        d.transform = transform;
        d.key.plane = plane;
        d.key.at = transform.offset;
        d.material = material;
        self.art.draws.push(d);
    }
    fn rect(&mut self, p: Point, size: Point, c: [f32; 4], plane: i32) -> Result<()> {
        self.add(
            Mesh::grid(size, [1; 2])?,
            Transform::trs(p, 0., [1.; 2]),
            Material {
                lights: 0,
                tint: c,
                ..Default::default()
            },
            plane,
        );
        Ok(())
    }
    fn sprite(
        &mut self,
        key: &str,
        p: Point,
        size: Point,
        r: f32,
        plane: i32,
        tint: [f32; 4],
    ) -> Result<&mut Draw> {
        let f = self
            .props
            .atlas
            .frames
            .get(key)
            .ok_or_else(|| format!("No sprite '{key}'"))?;
        let factor = std::array::from_fn(|k| size[k] / f.size[k] as f32);
        self.id += 1;
        let d = self.art.sprite(
            self.id,
            &self.props.atlas,
            self.props.first,
            key,
            Transform::trs(p, r, factor),
        )?;
        d.key.plane = plane;
        d.material.tint = tint;
        d.material.cutoff = if f.page == 1 { 0.36 } else { 0.028 };
        d.material.lights = if plane < -150 { 0 } else { 1 };
        Ok(d)
    }
    fn arc(
        &mut self,
        center: Point,
        radius: Point,
        angles: Point,
        thick: f32,
        c: [f32; 4],
        plane: i32,
    ) {
        let mut m = Mesh::default();
        let n = if radius[0].abs() > 30. { 36 } else { 16 };
        for i in 0..=n {
            let f = i as f32 / n as f32;
            let (s, co) = (angles[0] + (angles[1] - angles[0]) * f).sin_cos();
            let alpha = if (angles[1] - angles[0]).abs() < 6.2 {
                (std::f32::consts::PI * f).sin().max(0.).sqrt()
            } else {
                1.
            };
            let cut = 1. - thick * alpha;
            for amount in [1., cut.max(0.)] {
                m.points.push([
                    center[0] + radius[0] * co * amount,
                    center[1] + radius[1] * s * amount,
                ]);
                m.uv.push([0.5, 0.5]);
            }
            if i > 0 {
                let j = 2 * i - 2;
                m.indices.extend([j, j + 1, j + 2, j + 1, j + 2, j + 3]);
            }
        }
        self.add(
            m,
            Transform::default(),
            Material {
                lights: 0,
                tint: c,
                ..Default::default()
            },
            plane,
        );
    }
    fn circle(&mut self, p: Point, size: Point, color: u32, opacity: f32, layer: i32) {
        self.arc(p, size, [0., TAU], 1., linear(color, opacity), layer);
    }
    fn glow(&mut self, p: Point, r: f32, color: u32, strength: f32, plane: i32) {
        let mut m = Mesh {
            points: vec![[-r, -r], [r, -r], [-r, r], [r, r]],
            uv: vec![[0., 0.], [1., 0.], [0., 1.], [1., 1.]],
            indices: vec![0, 1, 2, 2, 1, 3],
        };
        for v in &mut m.points {
            v[0] += p[0];
            v[1] += p[1];
        }
        self.add(
            m,
            Transform::default(),
            Material {
                sheet: Some(self.light_sprite),
                lights: 0,
                blend: Blend::Add,
                tint: linear(color, strength * 0.5),
                ..Default::default()
            },
            plane,
        );
    }
    fn lamp(&mut self, p: Point, r: f32, hue: [f32; 3], gain: f32, shadow: bool) {
        let mut v = Lamp::point(p, r, hue);
        v.intensity = gain;
        v.mask = 1;
        v.shadows = shadow;
        v.softness = 4.;
        v.elevation = r * 0.47;
        self.art.lighting.lights.push(v);
    }
    fn distance(&self, p: Point) -> bool {
        p[0] >= self.cam - 375. && p[0] <= self.cam + SCREEN[0] + 375.
    }
    fn arrival(&mut self, game: &Harbor, t: f32) -> Result<()> {
        let sky = game.level().sky;
        self.art.lighting.lights.clear();
        self.art.lighting.ambient = [0.95, 0.98, 1.];
        self.add(
            Mesh::grid([1920., 726.], [1; 2])?,
            Transform::trs([-285. + t.sin() * 4., -3.], 0., [1.; 2]),
            Material {
                sheet: Some(sky),
                lights: 0,
                ..Default::default()
            },
            -1000,
        );
        self.sprite(
            "ship",
            [584. + t.sin() * 9., 411. + (t * 1.9).sin() * 3.],
            [274., 212.],
            t.sin() * 0.015,
            -260,
            [0.74, 0.8, 0.95, 0.78],
        )?;
        self.sprite(
            "mast",
            [1232., 345.],
            [283., 447.],
            0.,
            -180,
            [0.64, 0.72, 0.87, 0.92],
        )?;
        self.sprite(
            "flags",
            [1092., 183. + 3. * t.cos()],
            [312., 123.],
            -0.12 + t.cos() * 0.025,
            -160,
            [0.92, 0.87, 0.82, 0.94],
        )?;
        self.sprite("lamp", [1148., 457.], [113., 174.], 0., -120, [1.; 4])?;
        self.glow([1148., 418.], 120., 0xff9438, 1.05, -100);
        for k in 0..4 {
            let ground = &game.shelf.ground;
            let f = &ground.atlas.frames[&format!("floor0-{k}")];
            let size = [181., 119.];
            let mut m = f.mesh(ground.atlas.pages[f.page as usize].pixels.size());
            for p in &mut m.points {
                let u = std::array::from_fn::<_, 2, _>(|j| (p[j] + f.pivot[j]) / f.size[j] as f32);
                *p = [
                    604. + k as f32 * 180. + u[0] * size[0],
                    535. + size[1] * u[1],
                ];
            }
            self.add(
                m,
                Transform::default(),
                Material {
                    sheet: Some(ground.first + f.page),
                    lights: 1,
                    ..Default::default()
                },
                1,
            );
        }
        self.circle([859., 546.], [119., 14.], 0x150819, 0.48, 4);
        let gold = game.run.jade;
        let mut actor = view::Actor::new(100_000, Transform::trs([859., 395.], 0., [0.30; 2]));
        actor.plane = 20;
        let mut look = view::Appearance {
            outfit: Some(if gold { "Jade" } else { "Dawn" }.into()),
            ..Default::default()
        };
        look.joints.insert(
            "visor".into(),
            Transform::trs([0.; 2], -0.13, [if gold { 0.84 } else { 1. }; 2]),
        );
        look.joints
            .insert("hilt".into(), Transform::trs([0.; 2], -0.16, [1.; 2]));
        look.joints
            .insert("rear".into(), Transform::trs([0.; 2], -0.27, [1.; 2]));
        look.joints
            .insert("front".into(), Transform::trs([0.; 2], 0.32, [1.; 2]));
        look.joints.insert(
            "knot".into(),
            Transform::trs([0.; 2], 0.1 * (t * 2.).sin(), [1.32; 2]),
        );
        actor.layers.insert("pilot".into(), look);
        game.shelf.pilot.play(
            self.art,
            &actor,
            if gold { "jade" } else { "default" },
            (t * 1000.) as u64,
        )?;
        self.lamp([1068., 414.], 251., [1., 0.65, 0.25], 0.47, false);
        self.lamp([680., 330.], 218., [0.21, 0.64, 0.87], 0.5, false);
        for i in 0..50 {
            let f = i as f32;
            let x = 550. + (f * 113.4 + 17. * t).rem_euclid(735.);
            let y = 552. - (f * 92.74 + 22. * t).rem_euclid(427.);
            let q = 0.57 + 0.42 * (t * 3. + f * 1.975).sin();
            self.circle([x, y], [1.2 * q + 0.7; 2], 0xfff7c5, q, 47);
            if i % 4 == 0 {
                self.glow([x, y], 12., 0xffd961, q, 46);
            }
        }
        self.sea(game, t)?;
        self.sprite(
            "rock",
            [612., 553.],
            [182., 148.],
            0.,
            72,
            [0.45, 0.57, 0.7, 1.],
        )?;
        self.sprite(
            "rock",
            [1277., 555.],
            [-251., 189.],
            0.,
            72,
            [0.62, 0.7, 0.76, 1.],
        )?;
        Ok(())
    }
    fn environment(&mut self, game: &Harbor, t: f32) -> Result<()> {
        let g = &game.run;
        let level = game.level();
        let sky = level.sky;
        let dim = self.art.textures[sky as usize].size();
        let span = dim[0] as f32 * 726. / dim[1] as f32;
        let pan = self.cam / (level.width - 1280.);
        let shade = match g.level {
            0 => [0.91, 0.95, 1., 1.],
            1 => [0.74, 0.87, 1., 1.],
            _ => [0.88, 0.76, 0.67, 1.],
        };
        self.add(
            Mesh::grid([span, 726.], [1; 2])?,
            Transform::trs(
                [self.cam - (span - 1280.) * (0.26 + 0.7 * pan), -3.],
                0.,
                [1.; 2],
            ),
            Material {
                sheet: Some(sky),
                tint: shade,
                lights: 0,
                ..Default::default()
            },
            -1000,
        );
        if g.level < 2 {
            for i in 0..3 {
                let x = 150. + 798. * i as f32 + self.cam * 0.55 + 8. * (t * 0.3).sin();
                if !self.distance([x, 0.]) {
                    continue;
                }
                let f = if i == 1 { 1. } else { 0.68 };
                self.sprite(
                    "ship",
                    [x, 413. + f * 8. + 4. * (t + i as f32).sin()],
                    [267. * f, 215. * f],
                    (t * 0.6).sin() * 0.013,
                    -420,
                    if g.level == 1 {
                        [0.25, 0.32, 0.51, 0.8]
                    } else {
                        [0.82, 0.91, 1., 0.81]
                    },
                )?;
            }
        }
        for (i, v) in g.things.iter().enumerate() {
            if !self.distance(v.at) {
                continue;
            }
            let [x, y] = v.at;
            let f = (i as f32 * 9. + t * 2.).sin();
            let color = [0.91, 0.91, 1., 1.];
            match v.tag {
                Kind::Roof => {
                    self.sprite("roof", [x, y - 138.], [315., 281.], 0., -101, color)?;
                }
                Kind::Mast => {
                    self.sprite("mast", [x, y - 120.], [154., 248.], 0., -97, color)?;
                }
                Kind::Reeds => {
                    self.sprite("rock", [x, y - 30.], [135., 88.], 0., -93, color)?;
                }
                Kind::Flags => {
                    self.sprite("flags", [x, y], [300., 114.], 0.08 + 0.018 * f, -96, color)?;
                }
                Kind::Gear => {
                    self.sprite("gear", [x, y - 53.], [202., 116.], 0., -93, color)?;
                }
                Kind::Lantern | Kind::Save => {
                    let checkpoint = v.tag == Kind::Save;
                    if !checkpoint
                        && g.things[..i].iter().any(|a| {
                            matches!(a.tag, Kind::Save | Kind::Lantern)
                                && distance(a.at, v.at) < 104.
                        })
                    {
                        continue;
                    }

                    let active = checkpoint && g.checkpoint[0] >= x;
                    let k = if checkpoint { 1.16 } else { 0.82 };
                    let flame = [x, y - 80. * k];
                    self.sprite(
                        "lamp",
                        [x, y - 59. * k],
                        [86. * k, 124. * k],
                        0.,
                        -72,
                        if active { [0.54, 1., 1.6, 1.] } else { color },
                    )?;
                    self.glow(
                        flame,
                        (74. + f * 3.) * k,
                        if active { 0x38fee5 } else { 0xff9a35 },
                        1.35,
                        -69,
                    );
                    if checkpoint {
                        self.sprite(
                            "seal",
                            [x, y - 157.],
                            [34., 34.],
                            t * 0.8,
                            -64,
                            [0.9, 1., 1., if active { 1. } else { 0.64 }],
                        )?
                        .material
                        .lights = 0;
                        self.lamp(
                            flame,
                            196.,
                            [0.22, 0.92, 1.],
                            if active { 1.4 } else { 0.75 },
                            false,
                        );
                    }
                }
                Kind::Gate => {
                    let open = g.charged(level);
                    let c = [x, y - 96.];
                    self.glow(
                        c,
                        135.,
                        if open { 0x24ffe0 } else { 0xf68737 },
                        if open { 1.45 } else { 0.31 },
                        -70,
                    );
                    if open {
                        self.circle(c, [81.; 2], 0x3efadb, 0.24, -68);
                    }
                    self.sprite(
                        "arch",
                        c,
                        [233., 205.],
                        0.,
                        -66,
                        if open {
                            [1.1, 1.25, 1.3, 1.]
                        } else {
                            [0.56, 0.62, 0.7, 1.]
                        },
                    )?;
                    self.sprite(
                        "seal",
                        [x, c[1] + f * 7.],
                        [63.; 2],
                        t * 0.6,
                        -60,
                        [1., 1., 1., if open { 1. } else { 0.7 }],
                    )?
                    .material
                    .lights = 0;
                    if open {
                        self.lamp(c, 238., [0.16, 1., 0.8], 1.4, true);
                    }
                }
                _ => {}
            }
        }
        game.shelf
            .ground
            .map(self.art, &level.index, &g.map, 11000, g.ticks * 1000 / 60)?;
        Ok(())
    }
    fn sea(&mut self, game: &Harbor, t: f32) -> Result<()> {
        let b = &game.ocean;
        let phase = 0.97 * t;
        let depth = if game.run.level == 0 {
            0x237b89
        } else if game.run.level == 1 {
            0x10385b
        } else {
            0x173142
        };
        let mut mesh = Mesh::default();
        let mut previous = 0.;
        for i in 0..=160 {
            let x = self.cam + i as f32 * 8.;
            let idx = b.cell([game.to_sea(x), 0.54]).unwrap_or(0);
            let crest = (b.cells[idx].level() - 0.68) * 52.;
            let y =
                SEA + (phase * 1.4 + x * 0.037).sin() * 3. + (x * 0.076 - phase * 2.2).cos() * 1.3
                    - crest.clamp(-12., 24.);
            mesh.points.extend([[x, y], [x, 729.]]);
            mesh.uv
                .extend([[i as f32 / 160., 0.], [i as f32 / 160., 1.]]);
            if i > 0 {
                let j = 2 * i - 2;
                mesh.indices.extend([j, j + 1, j + 2, j + 1, j + 2, j + 3]);
                if !(i / 4 + t as u32).is_multiple_of(5) {
                    let tr = Transform::trs([x - 8., previous], (y - previous).atan2(8.), [1., 1.]);
                    self.add(
                        Mesh::grid([8.6, 1.6], [1, 1])?,
                        tr,
                        Material {
                            tint: linear(0xc5fffa, 0.72),
                            lights: 0,
                            ..Default::default()
                        },
                        61,
                    );
                }
            }
            previous = y;
        }
        self.add(
            mesh,
            Transform::default(),
            Material {
                tint: linear(depth, 0.96),
                blend: Blend::Water,
                lights: 0,
                water: WaterSurface {
                    level: SEA,
                    phase: t * 0.94,
                    amplitude: 3.55,
                    wavelength: 63.,
                    transmit: 0.22,
                    reflect: 0.41,
                },
                ..Default::default()
            },
            60,
        );
        for step in 0..20 {
            self.rect(
                [self.cam, 610. + 5.6 * step as f32],
                [1280., 5.65],
                linear(0x031324, step as f32 * 0.039),
                63,
            )?;
        }
        for i in 0..54 {
            let f = i as f32;
            let x = self.cam + (f * 366.31 + t * 14. - self.cam * 0.9).rem_euclid(1300.);
            let y = 605. + ((f * 7.27).sin() + 1.) * 49. + (t * 1.7 + f).cos() * 2.;
            self.rect(
                [x, y],
                [6. + 17. * (0.5 + 0.5 * f.cos()), 1.65],
                linear(
                    if game.run.level == 2 {
                        0xff9a56
                    } else {
                        0x7fe6e6
                    },
                    0.20 + 0.11 * (t * 1.8 + f).sin(),
                ),
                64,
            )?;
        }
        let offset = self.cam * 1.28;
        for i in 0..12 {
            let x = 120. + i as f32 * 548. - offset + self.cam;
            if self.distance([x, 0.]) {
                self.sprite(
                    if i % 3 == 0 { "gear" } else { "rock" },
                    [x, 719. + 24. * (i as f32).sin()],
                    [275., 163.],
                    0.,
                    74,
                    [0.16, 0.24, 0.32, 1.],
                )?;
            }
        }

        Ok(())
    }

    fn character(&mut self, g: &Harbor, t: f32) -> Result<()> {
        let hero = &g.run.player;
        let [x, y] = hero.at;
        if hero.grounded {
            self.circle([x, y + 1.5], [42., 6.], 0x04101a, 0.46, 5);
        }
        let suit = &g.shelf.pilot;
        let gold = g.run.jade;
        let tint = if gold { 0xffb938 } else { 0x37fbeb };
        let origin = [x, y - 54.];
        if hero.dash > 0 {
            for (i, &[tx, ty]) in g.history.iter().rev().skip(1).step_by(2).enumerate() {
                let v = 0.19 - i as f32 * 0.023;
                self.sprite_shadow(
                    suit,
                    if gold { "wings" } else { "visor" },
                    [tx, ty - 80.],
                    hero.face,
                    26,
                    linear(tint, v),
                )?;
                self.glow([tx, ty - 43.], 27., tint, 0.49, 23);
            }
        }
        let mut actor = view::Actor::new(
            100_000,
            Transform::trs(origin, 0., [0.113 * hero.face, 0.113]),
        );
        actor.plane = 40;
        let mut style = view::Appearance {
            motion: hero.play.clone(),
            solved: g.frozen.clone(),
            outfit: Some(if gold { "Jade" } else { "Dawn" }.into()),
            ..Default::default()
        };
        style.material.lights = 2;
        if hero.hurt > 0 && hero.dash == 0 && (hero.hurt / 5) % 2 == 1 {
            style.opacity = Some(0.54);
        }
        actor.layers.insert("pilot".into(), style);
        suit.play(
            self.art,
            &actor,
            if gold { "jade" } else { "default" },
            g.run.ticks * 1000 / 60,
        )?;
        if let Some(s) = self.art.skins.get(&actor.base)
            && let Some(j) = s.pose.world.get(1)
        {
            let local = j.map(if gold { [118., -210.] } else { [151., -156.] });
            let eye = actor.world.map(local);
            self.glow(eye, 23., if gold { 0xe69e31 } else { 0x40e4d7 }, 0.63, 42);
        }
        if let Some(lamp) = self.art.lighting.lights.last_mut() {
            lamp.mask = 3;
            lamp.intensity *= 0.6;
        }
        if hero.hurt > 0 && hero.dash == 0 {
            self.arc(
                origin,
                [49., 59.],
                [0., TAU],
                0.025,
                linear(0xffffbe, 0.29 + 0.24 * (9. * t).sin()),
                42,
            );
        }
        self.lamp(
            [x + 25. * hero.face, y - 88.],
            183.,
            if gold {
                [1.19, 0.89, 0.29]
            } else {
                [0.4, 1., 1.05]
            },
            0.74,
            false,
        );
        if hero.attack > 2 {
            let fraction = (21 - hero.attack) as f32 / 19.;
            let fade = (std::f32::consts::PI * fraction).sin().max(0.);
            let end = (fraction * 5.0 - 1.89).min(1.43);
            let start = end - 2.32 * fade;
            let size = if g.run.heavy { 134. } else { 112. };
            let p = [x + 8. * hero.face, y - 59.];
            for (offset, thickness, color, a) in [
                (0., 0.4, tint, 0.18),
                (0., 0.14, tint, 0.91),
                (1., 0.032, 0xffffff, 1.),
                (-17., 0.038, tint, 0.74),
            ] {
                self.arc(
                    p,
                    [(size + offset) * hero.face, (size + offset) * 0.87],
                    [start, end],
                    thickness,
                    linear(color, a * fade),
                    49,
                );
            }
        }
        if hero.pulse > 0 {
            let k = 1. - hero.pulse as f32 / 26.;
            self.arc(
                origin,
                [30. + k * 115.; 2],
                [0., TAU],
                0.047,
                linear(tint, 1. - k),
                44,
            );
            self.glow(origin, 97., tint, 1. - k, 34);
        }
        Ok(())
    }
    fn sprite_shadow(
        &mut self,
        suit: &view::Mounted,
        key: &str,
        p: Point,
        face: f32,
        layer: i32,
        c: [f32; 4],
    ) -> Result<()> {
        let atlas = &suit.atlas;
        let mut m = atlas.mesh(key).ok_or("Missing trail frame")?;
        let f = &atlas.frames[key];
        for q in &mut m.points {
            q[0] += f.pivot[0] - f.size[0] as f32 * 0.5;
            q[1] += f.pivot[1] - f.size[1] as f32 * 0.5;
        }
        self.add(
            m,
            Transform::trs(p, 0., [0.103 * face, 0.103]),
            Material {
                sheet: Some(suit.first + f.page),
                blend: Blend::Add,
                lights: 0,
                tint: c,
                ..Default::default()
            },
            layer,
        );
        Ok(())
    }
    fn population(&mut self, g: &Harbor, t: f32) -> Result<()> {
        let state = &g.run;
        for (i, m) in state.things.iter().enumerate() {
            if !m.active || !self.distance(m.at) {
                continue;
            }
            let [x, y] = m.at;
            let b = (i as f32 + t * 3.6).sin();
            let f = if m.face > 0. { -1. } else { 1. };
            let tint = if m.flash > 0 {
                [2.6, 1.2, 1., 1.]
            } else {
                [1.; 4]
            };
            match m.tag {
                Kind::Ember | Kind::Compass => {
                    let seal = m.tag == Kind::Compass;
                    let size = if seal { [54.; 2] } else { [29., 36.] };
                    let color = if seal { 0x72ffe2 } else { 0xffcb42 };
                    self.glow(
                        m.at,
                        if seal { 57. } else { 34. },
                        color,
                        0.88 + 0.24 * b,
                        14,
                    );
                    if seal {
                        self.arc(
                            m.at,
                            [34. + 2. * b; 2],
                            [0., TAU],
                            0.028,
                            linear(0xccfff1, 0.73),
                            16,
                        );
                        self.lamp(m.at, 106., [0.18, 0.9, 0.87], 0.42, false);
                    }
                    let d = self.sprite(
                        if seal { "seal" } else { "drop" },
                        m.at,
                        size,
                        if seal { t * 0.58 } else { b * 0.085 },
                        17,
                        tint,
                    )?;
                    d.material.lights = 0;
                    self.rect(
                        [x + 13. + b * 4., y - 21.],
                        [1.5, 10.],
                        linear(0xffffd4, 0.84),
                        19,
                    )?;
                    self.rect(
                        [x + 9. + b * 4., y - 17.],
                        [9., 1.5],
                        linear(0xffffd4, 0.84),
                        19,
                    )?;
                }
                Kind::Chest => {
                    self.circle([x, y + 1.], [41., 5.], 0x060819, 0.44, 6);
                    self.sprite("crate", [x, y - 34.], [68., 69.], 0., 12, tint)?;
                }
                Kind::Crab => {
                    self.circle([x, y + 0.2], [49., 6.], 0x071425, 0.55, 9);
                    let warning = m.action > 60;
                    let c = [x, y - 31. + 2.6 * (t * 16. + i as f32).sin()];
                    self.sprite("crab", c, [92. * f, 64.], 0.035 * b, 26, tint)?;
                    self.glow(
                        [x - f * 9., c[1] - 5.],
                        if warning { 44. } else { 18. },
                        0xff3219,
                        if warning { 1.5 } else { 0.6 },
                        28,
                    );
                    if warning {
                        self.rect([x - 49., y - 84.], [98., 4.], linear(0xff5946, 0.9), 28)?;
                    }
                }
                Kind::Wasp => {
                    self.sprite(
                        "wasp",
                        m.at,
                        [89. * f, 61. + b * 5.],
                        0.14 * (t * 4.).cos(),
                        27,
                        tint,
                    )?;
                    self.glow([x - f * 24., y], 21., 0xff4520, 0.85, 29);
                    if m.action <= 20 {
                        self.arc(m.at, [47.; 2], [0., TAU], 0.04, linear(0xff734d, 0.85), 31);
                    }
                }
                Kind::Warden => {
                    let radius = 118. + b * 3.;
                    self.glow(m.at, 145., 0xf24824, 0.86, 6);
                    for j in 0..8 {
                        let a = t * 0.63 + j as f32 * TAU / 8.;
                        self.arc(
                            m.at,
                            [radius; 2],
                            [a, a + 0.62],
                            0.028,
                            linear(0xffc965, 0.93),
                            7,
                        );
                    }
                    self.sprite(
                        "bell",
                        m.at,
                        [198., 196.],
                        0.063 * (t * 2.4).cos(),
                        21,
                        tint,
                    )?;
                    self.lamp(m.at, 300., [1., 0.2, 0.06], 1.28, true);
                    self.glow(
                        [x, y - 10.],
                        if m.action < 27 { 72. } else { 38. },
                        0xff3714,
                        1.5,
                        27,
                    );
                }
                _ => {}
            }
        }
        for b in &state.bolts {
            if !self.distance(b.at) {
                continue;
            }
            let c = if b.ally { 0x5efff3 } else { 0xff4c24 };
            let size = if b.ally { 17. } else { 11. };
            self.glow(b.at, size * 2.8, c, 1.7, 48);
            for i in 0..6 {
                let f = i as f32;
                let pos = [
                    b.at[0] - b.velocity[0] * f * 0.6,
                    b.at[1] - b.velocity[1] * f * 0.6,
                ];
                self.circle(pos, [size * (1. - 0.1 * f); 2], c, 0.94 - f * 0.14, 49);
            }
            self.circle(b.at, [size * 0.62; 2], 0xfffede, 0.97, 50);
            self.lamp(
                b.at,
                135.,
                if b.ally {
                    [0.16, 1., 0.88]
                } else {
                    [1., 0.21, 0.11]
                },
                1.,
                false,
            );
        }
        for &(p, life, large) in &g.damage {
            let age = life as f32 / 16.;
            let r = 9. + (1. - age) * if large { 93. } else { 60. };
            self.arc(p, [r; 2], [0., TAU], 0.07 * age, linear(0xffea93, age), 52);
        }
        Ok(())
    }
}
pub fn frame(h: &Harbor, stage: &mut view::Stage) -> Result<()> {
    let g = &h.run;
    let clock = g.ticks as f32 / 60.;
    let shake = g.shake;
    let cam = g.scroll;
    stage.camera.center = [
        cam + 640. + (clock * 121.).sin() * shake,
        360. + (clock * 143.).cos() * shake * 0.47,
    ];
    let art = &mut stage.art;
    art.clear_draws();
    art.bounds = [[cam - 32., -24.], [cam + 1312., 744.]];
    let lv = h.level();
    lv.index.lights.apply(
        &mut art.lighting,
        h.shelf.ground.first,
        h.shelf.ground.atlas.pages.len(),
    )?;
    for lamp in &mut art.lighting.lights {
        lamp.mask = 1;
        lamp.intensity *= 0.83;
    }
    art.lighting.edges.clear();
    art.indirect = h.gi.then_some(view::Indirect {
        size: [96, 54],
        bounces: 4,
        reflectance: 0.55,
        ..Default::default()
    });
    let mut c = Canvas {
        art,
        props: &h.shelf.props,
        light_sprite: h.shelf.glow,
        id: 200_000,
        cam,
    };
    if g.mode == Mode::Arrival {
        c.arrival(h, clock)?;
        for d in &mut c.art.draws {
            d.material.smooth = d.material.sheet.is_some() && d.key.plane > -1000;
        }
        return Ok(());
    }
    c.environment(h, clock)?;
    c.population(h, clock)?;
    c.character(h, clock)?;
    for batch in &h.scraps {
        c.art
            .draws
            .extend(batch.draws().iter().cloned().map(|mut d| {
                d.key.plane = 46;
                d
            }));
    }
    c.sea(h, clock)?;
    if g.level == 1 {
        for i in 0..110 {
            let x = (i as f32 * 285.641 - clock * 285. - cam * 0.28).rem_euclid(1300.) + cam;
            let y = (i as f32 * 312.54 + clock * 735.).rem_euclid(740.);
            c.add(
                Mesh::grid([1.1, 13.], [1, 1])?,
                Transform::trs([x, y], 0.4, [1.; 2]),
                Material {
                    tint: linear(0xc0ebff, 0.24),
                    lights: 0,
                    ..Default::default()
                },
                79,
            );
        }
    }
    for d in &mut c.art.draws {
        d.material.smooth = d.material.sheet.is_some() && d.key.plane > -1000;
    }
    Ok(())
}
