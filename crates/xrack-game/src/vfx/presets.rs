use super::*;

fn fade(l: &mut Layer, end: f32) {
    let keys = vec![
        Key::linear(0., [l.size, 0., 0., 0.]),
        Key::linear(1., [end, 0., 0., 0.]),
    ];
    let f = l.update.push(Operation::Curve(keys), [Input::Time]);
    l.update
        .push(Operation::Store(Attribute::Style), [Input::Socket(f)]);
}
impl crate::effects::ParticleEffect {
    /// Authoring layers become a shared graph in metres. When targeting a
    /// canvas, scale the view in pixels per metre and invert Y at the root.
    pub fn graph(&self, space: Space) -> Result<EffectGraph, String> {
        self.validate()?;
        let mut graph = EffectGraph {
            space,
            ..Default::default()
        };
        for (i, layer) in self.layers.iter().enumerate() {
            let e = layer.resolved();
            let mut emitter = Layer {
                name: format!("layer-{i}"),
                enabled: e.enabled,
                rate: e.rate.max(0) as u32,
                burst: e.burst.max(0) as u32,
                delay: (e.delay.max(0) as u32 * graph.frequency) / 1000,
                capacity: e.capacity() as u32,
                position: e.offset.map(|v| v as f32 * 0.01),
                lifetime: e.lifetime as f32 * 0.001,
                size: e.size as f32 * 0.01,
                velocity: [0., e.lift as f32 * 0.01, 0.],
                gravity: [0., e.gravity as f32 * 0.01, 0.],
                spread: [1., 0.65, 1.].map(|x| x * e.spread as f32 * 0.01),
                color: std::array::from_fn(|j| {
                    e.rgba[j] as f32 / 255.
                        * if j == 3 {
                            1.
                        } else {
                            e.intensity as f32 * 0.01
                        }
                }),
                ..Layer::default()
            };
            graph.seed = graph.seed.rotate_left(7) ^ e.seed as u32;
            if e.trail > 0 {
                emitter.outputs.push(Output::Ribbon {
                    samples: (e.trail as u32 + 1).max(2),
                    width: 1.,
                    taper: 1.,
                });
            }
            fade(&mut emitter, e.end_size as f32 * 0.01);
            graph.emitters.push(emitter);
        }
        graph.validate()?;
        Ok(graph)
    }
}

/// A projectile cascade using named parameters, a collision, inherited
/// attributes and two types of child effect. One graph supports both views.
pub fn showcase(space: Space) -> EffectGraph {
    let mut graph = EffectGraph {
        space,
        seed: 9341,
        attributes: vec!["heat".into(), "end".into()],
        channels: vec!["flare".into(), "fire".into()],
        ..Default::default()
    };
    graph.parameters.insert("wind".into(), [0.012, 0., 0., 0.]);
    graph.parameters.insert("end".into(), [2.3, -1., 0., 0.]);
    graph.colliders.push(Collider::Plane {
        normal: [0., 1., 0.],
        offset: -1.,
    });
    let mut core = Layer {
        name: "comet".into(),
        rate: 2,
        burst: 1,
        capacity: 32,
        lifetime: 1.4,
        position: [-2., 1., 0.],
        velocity: [3.7, 0.45, 0.],
        gravity: [0., -8., 0.],
        size: 0.18,
        priority: 10,
        color: [1., 0.66, 0.18, 1.],
        collision: Some(Collision {
            kill: true,
            radius: 0.09,
            ..Default::default()
        }),
        ..Layer::default()
    };
    core.outputs.extend([
        Output::Ribbon {
            samples: 32,
            width: 1.,
            taper: 1.,
        },
        Output::Light {
            range: 0.62,
            intensity: 0.32,
        },
    ]);
    core.spawn.push(
        Operation::Store(Attribute::Custom("heat".into())),
        [Input::scalar(0.9)],
    );
    let mut sparks = Layer {
        name: "sparks".into(),
        rate: 0,
        capacity: 384,
        lifetime: 0.94,
        spread: [3.5, 1.5, 0.72],
        gravity: [0., -10., 0.],
        size: 0.055,
        priority: 6,
        collision: Some(Collision {
            radius: 0.026,
            ..Default::default()
        }),
        color: [1., 0.44, 0.09, 0.97],
        ..Layer::default()
    };
    sparks.outputs.push(Output::Ribbon {
        samples: 6,
        width: 0.75,
        taper: 1.,
    });
    fade(&mut sparks, 0.002);
    let mut gradient = Graph {
        arguments: vec!["age".into(), "tint".into()],
        ..Default::default()
    };
    let mut first = Key::linear(0., [1.85, 1.32, 0.72, 1.]);
    first.outgoing = Some([0.; 4]);
    let mut last = Key::linear(1., [0.92, 0.25, 0.08, 0.]);
    last.incoming = Some([0., 0., 0., -1.]);
    let heat = gradient.push(
        Operation::Curve(vec![first, last]),
        [Input::Argument("age".into())],
    );
    gradient.result = Some(gradient.push(
        Operation::Multiply,
        [Input::Socket(heat), Input::Argument("tint".into())],
    ));
    graph.subgraphs.insert("ember-tint".into(), gradient);
    let tint = sparks.update.push(
        Operation::Call {
            group: "ember-tint".into(),
            sockets: 2,
        },
        [Input::Time, Input::Value(sparks.color)],
    );
    sparks
        .update
        .push(Operation::Store(Attribute::Color), [Input::Socket(tint)]);
    let value = sparks
        .update
        .push(Operation::Greater, [Input::Time, Input::scalar(0.5)]);
    sparks
        .update
        .push(Operation::Signal("flare".into()), [Input::Socket(value)]);
    let mut puff = Layer {
        name: "mist".into(),
        capacity: 56,
        rate: 0,
        velocity: [0., 1., 0.],
        lifetime: 1.1,
        size: 0.2,
        spread: [0.52, 0.4, 0.21],
        color: [0.38, 0.53, 0.76, 0.3],
        outputs: vec![Output::Volume { density: 3. }],
        ..Layer::default()
    };
    let mut drift = Graph::default();
    let input = drift.push(Operation::Curl, [Input::Attribute(Attribute::Position)]);
    let rand = drift.push(
        Operation::Multiply,
        [Input::Socket(input), Input::scalar(0.006)],
    );
    let gust = drift.push(
        Operation::Add,
        [Input::Socket(rand), Input::Parameter("wind".into())],
    );
    let v = drift.push(
        Operation::Add,
        [Input::Attribute(Attribute::Velocity), Input::Socket(gust)],
    );
    drift.push(Operation::Store(Attribute::Velocity), [Input::Socket(v)]);
    graph.subgraphs.insert("drift".into(), drift);
    puff.update.push(Operation::Include("drift".into()), []);
    fade(&mut puff, 0.95);
    graph.emitters = vec![core, sparks, puff];
    let mut ignite = Link::new(Some("comet"), Signal::Collision, "sparks", 52);
    ignite.normal_speed = 3.25;
    ignite.inherit.push("heat".into());
    graph.links = vec![
        ignite,
        Link::new(Some("comet"), Signal::Collision, "mist", 6),
        Link::new(None, Signal::Channel("fire".into()), "comet", 1),
    ];
    graph
}

/// A fire jet with soot, burning fuel and entrained sparks. Move the plume or
/// turn it down with the xyz offset and w intensity of the burner parameter.
pub fn hearth(space: Space) -> EffectGraph {
    let down = space == Space::Canvas;
    let up = if down { -1. } else { 1. };
    let center = [0., -up * 1.2, 0.];
    let sparks = Layer {
        name: "embers".into(),
        rate: 42,
        capacity: 128,
        position: center,
        lifetime: 1.9,
        size: 0.045,
        velocity: [0., up * 1.6, 0.],
        spread: [1.24, 0.75, if down { 0. } else { 0.45 }],
        color: [2.4, 0.8, 0.14, 0.88],
        ..Default::default()
    };
    let mut medium = Medium {
        jets: (-2i32..=2)
            .map(|i| {
                let side = i as f32;
                Jet {
                    driver: Some("burner".into()),
                    injection: Injection {
                        center: [
                            side * 0.35,
                            center[1] - 0.08 * side.abs() * up,
                            if down { 0. } else { 0.18 * (side * 2.1).sin() },
                        ],
                        radius: 0.49 - 0.028 * side.abs(),
                        acceleration: [-0.8 * side, (6. - side.abs()) * up, 0.],
                        density: 2.9,
                        heat: 9.2 - 1.35 * side.abs(),
                        fuel: 9.8 - 1.4 * side.abs(),
                    },
                }
            })
            .collect(),
        cooling: 2.05,
        ignition: 0.33,
        soot_yield: 0.46,
        dissipation: 0.39,
        confinement: 3.6,
        turbulence: 13.,
        wave_number: 5.6,
        buoyancy: [0., up * 5., 0.],
        wind: [0.18, 0., 0.],
        optics: Optics {
            smoke: [0.14, 0.148, 0.188],
            flame: [2.4, 0.145, 0.012],
            core: [2.65, 1.2, 0.225],
            core_heat: 1.68,
            detail: 0.72,
            detail_frequency: 4.4,
            flame_extinction: 2.75,
            exposure: 1.18,
            ..Default::default()
        },
        emitters: [(
            "embers".into(),
            Coupling {
                density: 0.35,
                heat: 0.6,
                drag: 1.5,
                momentum: 0.25,
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    if down {
        medium.grid = Grid {
            size: [48, 48, 1],
            origin: [-47. / 24., -47. / 24., 0.],
            step: [1. / 12., 1. / 12., 0.4],
        };
        medium.optics.extinction = 2.;
    }
    EffectGraph {
        frequency: 60,
        space,
        medium: Some(medium),
        parameters: [("burner".into(), [0., 0., 0., 1.])].into(),
        emitters: vec![sparks],
        ..Default::default()
    }
}
