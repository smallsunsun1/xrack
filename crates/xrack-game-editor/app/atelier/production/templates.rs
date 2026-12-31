//! Template commands create normal editable external assets in the project.
use super::*;
use seq::{Action, Emission, Marker};
use xrack::game::liquid;

fn spray() -> fx::EffectGraph {
    let mut graph = demos::impact();
    graph.space = fx::Space::Canvas;
    graph.channels = vec!["splash".into()];
    let layer = &mut graph.emitters[0];
    layer.name = "Foam".into();
    layer.size = 8.;
    layer.color = [0.38, 0.83, 1., 1.];
    layer.velocity = [0., -220., 0.];
    layer.gravity = [0., 650., 0.];
    layer.spread = [150., 80., 0.];
    layer.canvas.plane = 90;
    layer.lifetime = 0.86;
    layer.shading = vec![fx::Paint::Fade {
        attack: 0.03,
        release: 0.48,
    }];
    layer.outputs = vec![
        fx::Output::Sprite {
            sheet: None,
            additive: false,
        },
        fx::Output::Ribbon {
            samples: 4,
            width: 0.36,
            taper: 1.,
        },
    ];
    graph.links = vec![fx::Link::new(
        None,
        fx::Signal::Channel("splash".into()),
        "Foam",
        38,
    )];
    graph
}
fn flame() -> fx::EffectGraph {
    let mut layer = fx::Layer {
        name: "Flame".into(),
        rate: 96,
        size: 17.,
        capacity: 128,
        lifetime: 0.72,
        velocity: [0., -63., 0.],
        gravity: [0., -184., 0.],
        spread: [20., 38., 0.],
        illumination: Some(fx::EmitterLight {
            anchor: fx::LightAnchor::Emitter,
            range: 162.,
            gain: 1.35,
            shadows: true,
            softness: 8.,
            color: [1., 0.36, 0.06],
            ..Default::default()
        }),
        canvas: fx::CanvasSlot {
            plane: 50,
            ..Default::default()
        },
        outputs: vec![
            fx::Output::Sprite {
                sheet: None,
                additive: true,
            },
            fx::Output::Light {
                range: 20.,
                intensity: 0.1,
            },
        ],
        shading: vec![
            fx::Paint::Life {
                start: [1.5, 0.92, 0.14, 0.86],
                end: [1., 0.03, 0., 0.],
            },
            fx::Paint::Fade {
                attack: 0.04,
                release: 0.51,
            },
        ],
        ..Default::default()
    };
    let s = layer.update.push(
        fx::Operation::Curve(vec![
            fx::Key::linear(0., [18., 0., 0., 0.]),
            fx::Key::linear(1., [3., 1., 0., 0.]),
        ]),
        [fx::Input::Time],
    );
    layer.update.push(
        fx::Operation::Store(fx::Attribute::Style),
        [fx::Input::Socket(s)],
    );
    fx::EffectGraph {
        space: fx::Space::Canvas,
        frequency: 60,
        emitters: vec![layer],
        ..Default::default()
    }
}
fn next(doc: &Document, root: &Path, prefix: &str) -> Result<String> {
    (1..=8192)
        .map(|n| format!("{prefix}-{n}"))
        .find(|k| {
            !doc.scene.casts.iter().any(|c| c.id == *k)
                && !doc.scene.actors.iter().any(|a| a.id == *k)
                && ["xrvfx", "xrskill", "xrwater"].into_iter().all(|ext| {
                    let path = format!("{k}.{ext}");
                    !root.join(&path).exists()
                        && !doc.generated.contains_key(&path)
                        && !doc.skills.contains_key(&path)
                })
        })
        .ok_or_else(|| "No available template file name".into())
}
fn stage_water(doc: &mut Document, root: &Path) -> Result<()> {
    if doc.scene.water.is_some() {
        return Ok(());
    }
    let name = next(doc, root, "lake")?;
    let data = liquid::Recipe {
        source: liquid::Source::Shore(liquid::Basin::lake([96, 6], 0.25, 0.68, |_, _| 0.)?),
        splashes: vec![],
        duration: 36000,
        material: Default::default(),
    };
    let file = format!("{name}.xrwater");
    doc.generated.insert(
        file.clone(),
        String::from_utf8(data.encode()?).map_err(err)?,
    );
    let scene = &mut doc.scene;
    scene.water = Some(seq::Water {
        file,
        left: scene.camera[0] - scene.view[0] * 0.5,
        width: scene.view[0],
        level: scene.camera[1] + scene.view[1] * 0.26,
        ..Default::default()
    });
    Ok(())
}
impl Desk {
    pub fn template(&mut self, kind: &str) -> Result<()> {
        let actor = self.actor();
        let root = self.root.clone();
        let tick = self.player.frame.tick;
        let mut selected = 0;
        self.change(|doc| {
            if matches!(kind, "wave" | "water" | "entry") {
                stage_water(doc, &root)?;
            }
            if kind == "water" {
                return Ok(());
            }
            let id = next(doc, &root, kind)?;
            let (skill_name, graph_name) = (format!("{id}.xrskill"), format!("{id}.xrvfx"));
            let s = &mut doc.scene;
            let mut cast = seq::Cast {
                id,
                skill: skill_name.clone(),
                offset: s.camera,
                start: tick.min(s.duration - 1),
                ..Default::default()
            };
            let mut script = seq::Skill {
                graph: graph_name.clone(),
                ..Default::default()
            };
            let graph = match kind {
                "fire" => {
                    cast.local = true;
                    if let Some(i) = actor {
                        cast.actor = Some(s.actors[i].id.clone());
                        cast.offset = [0.; 2];
                    }
                    flame()
                }
                "wave" | "entry" => {
                    let w = s.water.as_mut().ok_or("Choose a water scene")?;
                    if w.contact != "splash" {
                        return Err("Set the water event to 'splash' for this template".into());
                    }
                    cast.offset = [w.left + w.width * 0.5, w.level];
                    cast.target = Some(cast.offset);
                    let count = if kind == "wave" { 4 } else { 1 };
                    for index in 0..count {
                        let t = index * 24;
                        if cast.start + t >= s.duration {
                            break;
                        }
                        script.cues.push(Marker {
                            tick: t,
                            action: Action::Splash {
                                strength: if kind == "wave" { 1.55 } else { 0.7 },
                            },
                        });
                    }
                    spray()
                }
                "break" => {
                    let a = actor
                        .and_then(|i| s.actors.get(i))
                        .filter(|v| v.sprite.is_some())
                        .ok_or("Select a standalone sprite to fracture")?;
                    cast.offset = a.world(cast.start).offset;
                    script.cues.push(Marker {
                        tick: 0,
                        action: Action::Fracture {
                            actor: a.id.clone(),
                            pieces: 10,
                            speed: 170.,
                        },
                    });
                    script.cues.push(Marker {
                        tick: 0,
                        action: Action::Emit(Emission {
                            channel: "break".into(),
                            ..Default::default()
                        }),
                    });
                    let mut g = demos::impact();
                    g.space = fx::Space::Canvas;
                    let e = &mut g.emitters[0];
                    e.velocity = [0., -150., 0.];
                    e.gravity = [0., 500., 0.];
                    e.size = 5.;
                    e.spread = [125., 80., 0.];
                    e.canvas.plane = 70;
                    g
                }
                _ => return Err("Unknown stage template".into()),
            };
            doc.generated
                .insert(graph_name, String::from_utf8(graph.encode()?).map_err(err)?);
            doc.skills.insert(skill_name, script);
            s.casts.push(cast);
            selected = s.actors.len() + s.casts.len();
            Ok(())
        })?;
        self.select(selected)
    }
}
