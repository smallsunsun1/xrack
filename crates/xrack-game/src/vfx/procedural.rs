//! Deterministic procedural effects. A recipe expands to an ordinary graph
//! that can be edited, inspected, recorded or cooked without a recipe host.
use super::*;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    #[default]
    Orbit,
    Ring,
    Fountain,
    Fireflies,
    Meteor,
    Bloom,
    Cinders,
    Smoke,
    Inferno,
    Nebula,
}
impl Pattern {
    pub const ALL: [Self; 10] = [
        Self::Orbit,
        Self::Ring,
        Self::Fountain,
        Self::Fireflies,
        Self::Meteor,
        Self::Bloom,
        Self::Cinders,
        Self::Smoke,
        Self::Inferno,
        Self::Nebula,
    ];
    pub fn volume(self) -> bool {
        matches!(self, Self::Smoke | Self::Inferno | Self::Nebula)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Orbit => "Orbit",
            Self::Ring => "Ring",
            Self::Fountain => "Fountain",
            Self::Fireflies => "Fireflies",
            Self::Meteor => "Meteor",
            Self::Bloom => "Bloom",
            Self::Cinders => "Cinders",
            Self::Smoke => "Smoke",
            Self::Inferno => "Inferno",
            Self::Nebula => "Nebula",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EffectRecipe {
    pub pattern: Pattern,
    pub seed: u32,
    pub space: Space,
    pub arms: u32,
    pub density: f32,
    pub scale: f32,
    pub speed: f32,
    pub twist: f32,
    pub spread: f32,
    pub trails: u32,
    /// HDR ramp at birth, midlife and extinction.
    pub palette: [V3; 3],
}
impl Default for EffectRecipe {
    fn default() -> Self {
        Pattern::Orbit.recipe(Space::World)
    }
}
impl Pattern {
    pub fn recipe(self, space: Space) -> EffectRecipe {
        let (arms, twist, spread, trails, palette) = match self {
            Self::Orbit => (
                3,
                1.25,
                0.25,
                22,
                [[0.84, 2.55, 2.4], [0.06, 0.64, 1.72], [0.5, 0.04, 1.2]],
            ),
            Self::Ring => (
                32,
                0.1,
                0.12,
                8,
                [[3., 2.6, 1.3], [1.9, 0.58, 0.12], [0.98, 0.09, 0.12]],
            ),
            Self::Fountain => (
                5,
                0.22,
                0.35,
                12,
                [[1.4, 2., 2.7], [0.18, 1.2, 2.1], [0.06, 0.24, 1.2]],
            ),
            Self::Fireflies => (
                6,
                0.48,
                0.8,
                0,
                [[1., 1.8, 0.2], [1.2, 0.75, 0.05], [0.05, 0.56, 0.3]],
            ),
            Self::Meteor => (
                9,
                0.,
                0.55,
                19,
                [[3.2, 2.8, 2.3], [1.9, 0.22, 0.25], [0.36, 0.04, 0.41]],
            ),
            Self::Bloom => (
                7,
                0.9,
                0.19,
                20,
                [[2.3, 1.22, 1.7], [1.4, 0.08, 0.64], [0.45, 0.14, 1.1]],
            ),
            Self::Cinders => (
                12,
                0.45,
                0.48,
                7,
                [[3.1, 1.23, 0.28], [1.38, 0.28, 0.02], [0.65, 0.03, 0.01]],
            ),
            Self::Smoke => (
                3,
                0.7,
                0.38,
                0,
                [[0.31, 0.44, 0.67], [0.61, 0.83, 1.65], [0.62, 0.25, 0.8]],
            ),
            Self::Inferno => (
                4,
                1.2,
                0.5,
                4,
                [[4.4, 2.6, 0.64], [2.3, 0.23, 0.02], [0.08, 0.06, 0.09]],
            ),
            Self::Nebula => (
                6,
                1.6,
                0.82,
                6,
                [[0.68, 0.51, 0.94], [0.95, 0.08, 1.73], [0.02, 0.85, 2.2]],
            ),
        };
        EffectRecipe {
            pattern: self,
            seed: scramble(73 + arms),
            space,
            arms,
            twist,
            spread,
            trails,
            palette,
            density: 1.,
            speed: 1.,
            scale: 1.,
        }
    }
}
impl EffectRecipe {
    pub fn validate(&self) -> Result<(), String> {
        check(
            (1..=48).contains(&self.arms)
                && (0.05..=8.).contains(&self.density)
                && (0.05..=16.).contains(&self.scale)
                && (0.1..=6.).contains(&self.speed)
                && (-8.0..=8.).contains(&self.twist)
                && (0.0..=3.).contains(&self.spread)
                && (self.trails == 0 || (2..=MAX_TRAIL as u32).contains(&self.trails))
                && self
                    .palette
                    .iter()
                    .flatten()
                    .all(|c| (0.0..=64.).contains(c)),
            "Check procedural effect dimensions, motion and palette",
        )?;
        check(
            !self.pattern.volume() || self.arms <= 32,
            "Volumes accept up to 32 jets",
        )
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        serde_json::to_vec_pretty(self).map_err(|e| e.to_string())
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        check(bytes.len() <= 64 << 10, "Recipe exceeds 64 KiB")?;
        let r: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        r.validate()?;
        Ok(r)
    }
    /// Independent variations never depend on the order of previews.
    pub fn variant(&self, index: u32) -> Self {
        if index == 0 {
            return self.clone();
        }
        let mut v = self.clone();
        v.seed = scramble(self.seed ^ index.wrapping_mul(0x9e3779b9));
        let n = random(v.seed);
        v.twist = (self.twist * (0.7 + n[0] * 0.65)).clamp(-8., 8.);
        v.spread = (self.spread * (0.6 + n[1] * 0.8)).min(3.);
        v.speed = (self.speed * (0.78 + n[2] * 0.5)).clamp(0.1, 6.);
        for c in &mut v.palette {
            let old = *c;
            for (i, k) in c.iter_mut().enumerate() {
                *k = (*k * (0.74 + 0.42 * n[i]) + old[(i + 1) % 3] * 0.31 * n[3]).min(64.);
            }
        }
        v
    }
    pub fn build(&self) -> Result<EffectGraph, String> {
        self.validate()?;
        let g = if self.pattern.volume() {
            self.plume()
        } else {
            self.particles(if self.space == Space::Canvas { 72. } else { 1. }, 60)?
        };
        g.validate()?;
        Ok(g)
    }
    fn up(&self) -> f32 {
        if self.space == Space::Canvas { -1. } else { 1. }
    }
    /// A medium-only variation, scaled to the destination simulation units.
    pub fn volume_profile(&self, units: f32) -> Result<Medium, String> {
        self.validate()?;
        check(
            self.pattern.volume() && units.is_finite() && units > 0.,
            "Choose a volume recipe and a positive scale",
        )?;
        let mut local = self.clone();
        local.scale *= units;
        let g = local.plume();
        g.validate()?;
        g.medium.ok_or_else(|| "Missing procedural volume".into())
    }
    fn plume(&self) -> EffectGraph {
        let up = self.up();
        let mut g = hearth(self.space);
        g.seed = self.seed;
        let mut m = g.medium.take().unwrap_or_default();
        let fire = self.pattern == Pattern::Inferno;
        let nebula = self.pattern == Pattern::Nebula;
        m.jets.clear();
        m.transport = Transport {
            method: Advection::MacCormack,
            substeps: 2,
            viscosity: 0.0002,
            diffusivity: 0.0015,
            expansion: if fire { 0.16 } else { 0. },
            edge_loss: 11.,
        };
        m.buoyancy = [0., up * if fire { 4.3 } else { 0.6 }, 0.];
        m.turbulence = if fire {
            6.2
        } else if nebula {
            3.6
        } else {
            4.2
        };
        if self.space == Space::Canvas {
            m.grid.size = [96, 96, 1];
            m.grid.step = [1. / 24., 1. / 24., 0.4];
            m.grid.origin = [-95. / 48., -95. / 48., 0.];
        }

        m.wind = if nebula {
            [0.; 3]
        } else {
            [0.07, up * 0.9, 0.]
        };
        m.confinement = 2. + self.twist.abs() * 2.;
        m.dissipation = if nebula { 0.48 } else { 0.62 };
        let span = self.scale;
        for i in 0..self.arms {
            let [a, b, c, d] = random(self.seed ^ scramble(i + 1));
            let theta = (i as f32 + (a - 0.5) * 0.75) * TAU / self.arms as f32;
            let (sn, cs) = crate::math2d::sin_cos(theta);
            let r = span * (0.48 + 0.67 * b) * self.spread;
            let side = (i as f32 + 0.5) * 2. / self.arms as f32 - 1.;
            let x = if nebula {
                cs * r
            } else {
                side * self.spread * 1.9 * span
            };
            let point = [
                x,
                if nebula {
                    sn * r
                } else {
                    up * (-1.38 + 0.11 * c - 0.09 * side.abs()) * span
                },
                if self.space == Space::World {
                    (d - 0.5) * span * 0.42
                } else {
                    0.
                },
            ];
            let push = if nebula {
                [-sn * self.twist, cs * self.twist, 0.]
            } else {
                [
                    -1.2 * side + self.twist * sn * 0.45,
                    up * (3.8 + b * 2.7),
                    0.,
                ]
            };
            let rate = self.density * (1. + b * 0.5) * self.speed / (self.arms as f32).sqrt();
            m.jets.push(Jet {
                injection: Injection {
                    center: point,
                    radius: span * (if nebula { 0.52 } else { 0.39 } + c * 0.15),
                    acceleration: scale(push, self.speed * span),
                    density: rate * if fire { 1.36 } else { 4.7 },
                    heat: if fire {
                        (7.8 - 2.4 * side.abs()) * rate
                    } else {
                        0.
                    },
                    fuel: if fire { 5.4 * rate } else { 0. },
                },
                driver: Some("burner".into()),
            });
        }
        m.grid.origin = scale(m.grid.origin, span);
        m.grid.step = scale(m.grid.step, span);
        m.wind = scale(m.wind, self.speed * span);
        m.buoyancy = scale(m.buoyancy, self.speed * span);
        m.turbulence *= self.speed * span;
        m.speed_limit = (m.speed_limit * span * self.speed).clamp(0.001, 1e5);
        m.transport.diffusivity = (m.transport.diffusivity * span * span).min(4096.);
        m.transport.viscosity = (m.transport.viscosity * span * span).min(4096.);
        m.wave_number /= span;
        let optics = &mut m.optics;
        optics.smoke = if fire {
            self.palette[2]
        } else {
            scale(self.palette[0], if nebula { 0.29 } else { 0.56 })
        };
        optics.flame = self.palette[1];
        optics.core = scale(self.palette[0], 0.69);
        optics.core_heat = 3.6;
        optics.exposure = 0.96;
        optics.thermal = if fire { 0.67 } else { 0. };
        optics.kelvin = [980., 2450.];
        optics.phase = if nebula { -0.14 } else { 0.11 };
        optics.feather = if self.space == Space::Canvas {
            0.13
        } else {
            0.085
        };
        optics.flame_extinction = if fire { 2. / span } else { 0. };
        optics.extinction = if fire { 1.7 / span } else { 2.5 / span };
        optics.detail = 0.64;
        optics.detail_frequency = 3.6 / span;
        optics.secondary = 0.48;
        optics.backward = 0.18;
        optics.jitter = if self.space == Space::World { 0.42 } else { 0. };
        for (i, &color) in self.palette[1..].iter().enumerate() {
            let side = if i == 0 { -1. } else { 1. };
            m.lights.push(VolumeLight {
                position: scale(
                    [
                        side * 0.85,
                        up * (if fire { -0.74 } else { side * 0.43 }),
                        0.15,
                    ],
                    span,
                ),
                range: span * 2.8,
                color,
                intensity: if fire {
                    0.91
                } else if nebula {
                    7.1
                } else {
                    2.4
                },
                driver: Some("burner".into()),
                ..Default::default()
            });
        }
        if let Some(layer) = g.emitters.first_mut() {
            layer.position = scale(layer.position, span);
            layer.velocity = scale(layer.velocity, self.speed * span);
            layer.spread = scale(layer.spread, span);
            layer.size *= span;
            if nebula {
                layer.position = [0.; 3];
                layer.velocity = [0.; 3];
                layer.spread = [span * 1.5, span * 1.5, 0.];
                layer.size *= 0.64;
            }
            layer.rate = if fire {
                (36. * self.density) as u32
            } else if nebula {
                (21. * self.density) as u32
            } else {
                0
            };
            layer.capacity = layer.rate * 2 + 32;
            self.colorize(layer, 0.8);
        }
        if !fire {
            m.emitters.clear();
        }
        g.medium = Some(m);
        g
    }

    fn colorize(&self, e: &mut Layer, gain: f32) {
        let [birth, body, end] = self.palette;
        e.color = v4(birth, 0.2);
        let curve = vec![
            Key::linear(0., v4(birth, 0.05 * gain)),
            Key::linear(0.11, v4(birth, gain)),
            Key::linear(0.49, v4(body, 0.82 * gain)),
            Key::linear(0.86, v4(end, 0.29 * gain)),
            Key::linear(1., v4(end, 0.)),
        ];
        let id = e.update.push(Operation::Curve(curve), [Input::Time]);
        e.update
            .push(Operation::Store(Attribute::Color), [Input::Socket(id)]);
        let shape = vec![
            Key::linear(0., [e.size * 0.35, 0., 0., 0.]),
            Key::linear(0.19, [e.size, 0.3, 0., 0.]),
            Key::linear(1., [e.size * 0.14, self.twist, 0., 0.]),
        ];
        let id = e.update.push(Operation::Curve(shape), [Input::Time]);
        e.update
            .push(Operation::Store(Attribute::Style), [Input::Socket(id)]);
        if self.trails > 0 {
            e.outputs.push(Output::Ribbon {
                samples: self.trails,
                width: 0.55,
                taper: 1.,
            });
        }
    }
    fn particles(&self, units: f32, frequency: u32) -> Result<EffectGraph, String> {
        let mut g = EffectGraph {
            seed: self.seed,
            space: self.space,
            frequency,
            ..Default::default()
        };
        let unit = self.scale * units;
        let depth = if self.space == Space::World { 1. } else { 0. };
        let up = self.up();
        let path = match self.pattern {
            Pattern::Orbit => Some(ORBIT),
            Pattern::Bloom => Some(BLOOM),
            Pattern::Ring => Some(RING),
            Pattern::Fireflies => Some(DRIFT),
            _ => None,
        };
        if let Some(code) = path {
            g.kernels
                .insert("trajectory".into(), Kernel::from_wgsl(code)?);
        }
        for i in 0..self.arms {
            let [a, b, c, d] = random(self.seed ^ scramble(i + 1));
            let r = (i as f32 + 0.5) / self.arms as f32;
            let phase = r * TAU;
            let gain = self.density / self.arms as f32;
            let (rate, life, size, opacity) = match self.pattern {
                Pattern::Ring => (130., 1., 0.052, 0.94),
                Pattern::Fireflies => (52., 3.1, 0.038 + 0.039 * d, 0.88),
                Pattern::Bloom => (360., 2.3, 0.049, 0.66),
                Pattern::Orbit => (280., 2.1, 0.058, 0.88),
                Pattern::Meteor => (42., 1.32, 0.022 + 0.088 * d, 0.96),
                Pattern::Cinders => (145., 2., 0.024 + 0.032 * c, 0.9),
                _ => (218., 1.65, 0.026 + 0.044 * d, 0.85),
            };
            let rate = (rate * gain * self.speed).ceil().max(1.) as u32;
            let lifetime = life / self.speed;
            let burst = if self.pattern == Pattern::Ring {
                (210. * gain).ceil() as u32
            } else {
                (0.04 * rate as f32).ceil() as u32
            };
            let mut e = Layer {
                name: format!("{}-{:02}", self.pattern.name(), i + 1),
                rate,
                burst,
                lifetime,
                capacity: (rate as f32 * lifetime).ceil() as u32 + burst + 8,
                size: size * unit,
                outputs: vec![Output::Sprite {
                    sheet: None,
                    additive: true,
                }],
                ..Default::default()
            };
            if path.is_some() {
                // The last lane is age. Keeping it preserves expiration, child
                // notifications and time-based ramps after storing position.
                let node = e.update.push(
                    Operation::Kernel {
                        function: "trajectory".into(),
                        sockets: 4,
                    },
                    [
                        Input::Time,
                        Input::Random(self.seed.rotate_left(7)),
                        Input::Value([phase, self.twist * TAU, self.spread, unit]),
                        Input::Value([up, depth, self.speed, self.arms as f32]),
                    ],
                );
                e.update
                    .push(Operation::Store(Attribute::Position), [Input::Socket(node)]);
                if self.pattern == Pattern::Fireflies {
                    e.outputs.push(Output::Light {
                        range: 0.27 * unit,
                        intensity: 0.12,
                    });
                }
            } else {
                let x = r * 2. - 1.;
                let (p, v, fall, jitter) = match self.pattern {
                    Pattern::Meteor => (
                        [x * 3.65 + 1.45, up * 2.4, (d - 0.5) * depth],
                        [-2.3 - a, -up * (2.8 + 1.5 * b), 0.],
                        -1.,
                        [0.64, 0.45, 0.4 * depth],
                    ),
                    Pattern::Cinders => (
                        [x * 1.68, -up * 1.84, (d - 0.5) * depth],
                        [(a - 0.45) * 0.46, up * (1.2 + b), 0.],
                        -0.35,
                        [0.56, 0.84, 0.36 * depth],
                    ),
                    _ => (
                        [x * 0.12, -up * 1.65, 0.],
                        [
                            x * 1.85,
                            up * (5.7 + b * 0.66 - 0.74 * x * x),
                            depth * (d - 0.5),
                        ],
                        -7.24,
                        [0.68, 0.96, 0.64 * depth],
                    ),
                };
                e.position = scale(p, unit);
                e.velocity = scale(v, unit * self.speed);
                e.gravity = [
                    unit * self.twist * (a - 0.5),
                    fall * up * unit * self.speed * self.speed,
                    0.,
                ];
                e.spread = scale(jitter, self.spread * unit * self.speed);
                if self.pattern == Pattern::Cinders {
                    let field = e.update.push(
                        Operation::Multiply,
                        [
                            Input::Attribute(Attribute::Position),
                            Input::Value([2. / unit, 2. / unit, 2. / unit, 1.]),
                        ],
                    );
                    let n = e.update.push(Operation::Curl, [Input::Socket(field)]);
                    let k = unit * self.twist * self.speed / frequency.max(1) as f32;
                    let dv = e.update.push(
                        Operation::Multiply,
                        [Input::Socket(n), Input::Value([k, k * 0.5, k * depth, 0.])],
                    );
                    let v = e.update.push(
                        Operation::Add,
                        [Input::Attribute(Attribute::Velocity), Input::Socket(dv)],
                    );
                    e.update
                        .push(Operation::Store(Attribute::Velocity), [Input::Socket(v)]);
                }
            }
            self.colorize(&mut e, opacity);
            g.emitters.push(e);
        }
        Ok(g)
    }
}

// Each built-in trajectory goes through the same checked WGSL importer as
// artist code. Time is (normalized age, age, delta, effect time).
const ORBIT: &str = r#"fn orbit(t:vec4f,n:vec4f,p:vec4f,c:vec4f)->vec4f {
    let angle=p.x+p.y*t.x+t.w*c.z*0.52+(n.x-0.5)*p.z;
    let r=p.w*(0.12+1.9*t.x+(n.y-0.5)*p.z);
    let x=r*cos(angle);
    let y=r*sin(angle);
    return vec4f(x, c.x*(0.62*y+0.22*p.w*sin(angle*2.0+t.w)),c.y*y*0.67,t.y);
}"#;
const BLOOM: &str = r#"fn bloom(t:vec4f,n:vec4f,p:vec4f,c:vec4f)->vec4f {
    let a=p.x+0.4*p.y*t.x+0.32*c.z*t.w;
    let phase=sin(6.283185*t.x);
    let petal=sin(3.141592*t.x);
    let center=p.w*(0.18+1.5*petal+(n.y-0.5)*p.z);
    let side=p.w*phase*0.31;
    return vec4f(center*cos(a)-side*sin(a),c.x*(center*sin(a)+side*cos(a)),c.y*phase*0.28*p.w,t.y);
}"#;
const RING: &str = r#"fn ring(t:vec4f,n:vec4f,p:vec4f,c:vec4f)->vec4f {
    let a=p.x+p.y*t.x+(n.x-0.5)*p.z;
    let r=p.w*(1.0-(1.0-t.x)*(1.0-t.x))*(1.55+0.55*n.y);
    return vec4f(r*cos(a),c.x*r*sin(a),c.y*(n.z-0.5)*p.w*0.55,t.y);
}"#;
const DRIFT: &str = r#"fn drift(t:vec4f,n:vec4f,p:vec4f,c:vec4f)->vec4f {
    let a=p.x+t.w*c.z*(0.6+0.74*n.w)+p.y*t.x;
    let x=p.w*((n.x-0.5)*6.4+p.z*0.45*cos(a));
    let y=c.x*p.w*((n.y-0.5)*3.2+p.z*0.36*sin(1.21*a));
    return vec4f(x,y,c.y*p.w*(n.z-0.5),t.y);
}"#;

/// Additive composition includes only generated nodes and their local
/// dependencies. Existing seeds, clock, colliders and user tracks survive.
impl EffectRecipe {
    pub fn append_to(&self, asset: &mut EffectGraph, prefix: &str) -> Result<(), String> {
        check(
            !prefix.trim().is_empty() && prefix.len() <= 48,
            "Choose a short recipe namespace",
        )?;
        check(
            self.space == asset.space,
            "Choose the same space as the receiving effect",
        )?;
        check(
            !self.pattern.volume() || asset.medium.is_none(),
            "This graph already has a fluid. Edit its volume or replace the graph",
        )?;
        let mut next = asset.clone();

        self.validate()?;
        let mut add = if self.pattern.volume() {
            let mut r = self.clone();
            if asset.space == Space::Canvas {
                r.scale *= 72.;
            }
            r.plume()
        } else {
            let units = if asset.space == Space::World {
                1.
            } else if let Some(m) = &asset.medium {
                m.grid.step[1] * m.grid.size[1] as f32 / 4.
            } else {
                72.
            };
            self.particles(units, asset.frequency)?
        };
        let bind = |name: &str| format!("{prefix}/{name}");
        for (name, def) in add.kernels {
            check(
                next.kernels.insert(bind(&name), def).is_none(),
                "This recipe kernel already exists",
            )?;
        }
        for (name, value) in add.parameters {
            check(
                next.parameters.insert(bind(&name), value).is_none(),
                "This parameter name already exists",
            )?;
        }
        if let Some(m) = &mut add.medium {
            for jet in &mut m.jets {
                jet.driver = jet.driver.as_deref().map(bind);
            }
            for light in &mut m.lights {
                light.driver = light.driver.as_deref().map(bind);
            }
            m.emitters = std::mem::take(&mut m.emitters)
                .into_iter()
                .map(|(k, c)| (bind(&k), c))
                .collect();
        }
        if add.medium.is_some() {
            next.medium = add.medium;
        }
        for mut emitter in add.emitters {
            emitter.name = bind(&emitter.name);
            for stage in [Stage::Spawn, Stage::Update, Stage::Impact, Stage::Death] {
                for op in &mut emitter.stage_mut(stage).nodes {
                    if let Operation::Kernel { function, .. } = &mut op.kind {
                        *function = bind(function);
                    }
                    for value in &mut op.inputs {
                        match value {
                            Input::Parameter(k) => *k = bind(k),
                            Input::Random(salt) => *salt ^= asset.seed ^ self.seed,
                            _ => {}
                        }
                    }
                }
            }
            next.emitters.push(emitter);
        }
        next.validate()?;
        *asset = next;
        Ok(())
    }
}
