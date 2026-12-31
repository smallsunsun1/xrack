//! Original generated examples. Their data can be saved as ordinary assets.
use xrack_game::vfx::*;

pub(super) fn aurora() -> EffectGraph {
    let mut fx = EffectGraph {
        space: Space::World,
        frequency: 60,
        seed: 3805,
        attributes: vec!["tint".into(), "phase".into()],
        channels: vec!["pulse".into()],
        ..Default::default()
    };
    fx.parameters.insert("sway".into(), [0., 0.93, 0.7, 0.]);
    fx.parameters.insert("speed".into(), [0., -1.5, -1.5, 0.]);
    fx.parameters.insert("sweep".into(), [8.2, 0., 0., 0.]);
    fx.subgraphs.insert("trajectory".into(), wave());
    let colors = [
        ("Jade", [0.07, 0.94, 0.74, 1.], [0.25, 0.48, 1.35, 1.], 0.),
        (
            "Ember",
            [1.42, 0.29, 0.13, 1.],
            [1.68, 1.14, 0.38, 1.],
            2.42,
        ),
        ("Iris", [0.21, 0.36, 1.52, 1.], [0.74, 0.36, 1.22, 1.], 4.6),
    ];
    for (name, first, last, phase) in colors {
        let mut layer = Layer {
            name: name.into(),
            rate: 67,
            capacity: 168,
            lifetime: 1.85,
            size: 0.034,
            priority: 3,
            outputs: vec![
                Output::Light {
                    range: 0.19,
                    intensity: 0.16,
                },
                Output::Ribbon {
                    samples: 18,
                    width: 0.72,
                    taper: 1.,
                },
                Output::Sprite {
                    sheet: None,
                    additive: true,
                },
            ],
            ..Default::default()
        };
        let spawn = &mut layer.spawn;
        let hue = spawn.push(
            Operation::Mix,
            [Input::Value(first), Input::Value(last), Input::Random(5)],
        );
        spawn.push(
            Operation::Store(Attribute::Custom("tint".into())),
            [Input::Socket(hue)],
        );
        let lane = spawn.push(
            Operation::Add,
            [
                Input::Value([0., phase, phase + std::f32::consts::FRAC_PI_2, 0.]),
                Input::Random(83),
            ],
        );
        spawn.push(
            Operation::Store(Attribute::Custom("phase".into())),
            [Input::Socket(lane)],
        );
        let update = &mut layer.update;
        update.push(Operation::Include("trajectory".into()), []);
        let opacity = update.push(
            Operation::Curve(vec![
                Key::linear(0., [1., 1., 1., 0.]),
                Key::linear(0.14, [1., 1., 1., 0.9]),
                Key::linear(0.74, [1., 1., 1., 0.86]),
                Key::linear(1., [1., 1., 1., 0.]),
            ]),
            [Input::Time],
        );
        let color = update.push(
            Operation::Multiply,
            [
                Input::Socket(opacity),
                Input::Attribute(Attribute::Custom("tint".into())),
            ],
        );
        update.push(Operation::Store(Attribute::Color), [Input::Socket(color)]);
        fx.emitters.push(layer);
    }
    fx.emitters.push(Layer {
        name: "Fireflies".into(),
        capacity: 304,
        rate: 96,
        lifetime: 1.5,
        spread: [3.5, 1.8, 0.9],
        color: [0.58, 0.89, 1., 0.7],
        size: 0.028,
        outputs: vec![Output::Sprite {
            sheet: None,
            additive: true,
        }],
        ..Default::default()
    });
    fx.links.push(Link::new(
        None,
        Signal::Channel("pulse".into()),
        "Fireflies",
        36,
    ));
    fx
}
fn wave() -> Graph {
    let mut g = Graph::default();
    let age = g.push(Operation::Swizzle([0, 0, 0, 1]), [Input::Time]);
    let clock = g.push(Operation::Swizzle([3; 4]), [Input::Time]);
    let time = g.push(
        Operation::Multiply,
        [Input::Socket(clock), Input::Parameter("speed".into())],
    );
    let arc = g.push(
        Operation::Multiply,
        [Input::Socket(age), Input::Value([0., 10.9, 10.9, 0.])],
    );
    let theta = g.push(Operation::Add, [Input::Socket(time), Input::Socket(arc)]);
    let angle = g.push(
        Operation::Add,
        [
            Input::Socket(theta),
            Input::Attribute(Attribute::Custom("phase".into())),
        ],
    );
    let wave = g.push(Operation::Sin, [Input::Socket(angle)]);
    let sine = g.push(
        Operation::Multiply,
        [Input::Socket(wave), Input::Parameter("sway".into())],
    );
    let centered = g.push(
        Operation::Subtract,
        [Input::Socket(age), Input::scalar(0.5)],
    );
    let axis = g.push(
        Operation::Multiply,
        [Input::Socket(centered), Input::Parameter("sweep".into())],
    );
    let path = g.push(Operation::Add, [Input::Socket(axis), Input::Socket(sine)]);
    let noise = g.push(Operation::Subtract, [Input::Random(73), Input::scalar(0.5)]);
    let drift = g.push(
        Operation::Multiply,
        [Input::Socket(noise), Input::Value([0.08, 0.23, 0.11, 0.])],
    );
    let point = g.push(Operation::Add, [Input::Socket(path), Input::Socket(drift)]);
    let keep_age = g.push(
        Operation::Multiply,
        [Input::Socket(age), Input::Value([0., 0., 0., 1.])],
    );
    let result = g.push(
        Operation::Add,
        [Input::Socket(point), Input::Socket(keep_age)],
    );
    g.push(
        Operation::Store(Attribute::Position),
        [Input::Socket(result)],
    );
    g
}

// Procedural cut-paper koi: three flowing fins, overlapping scales and gold
// markings. Generated on demand, so no demonstration pixels enter a player.
pub(super) fn koi() -> super::Result<Vec<u8>> {
    use xrack_game::art2d::Image;
    let mut image = Image::blank([184, 76])?;
    for y in 0..76 {
        for x in 0..184 {
            let u = x as f32;
            let v = y as f32;
            let t = (u - 8.) / 129.;
            let center = 39. + 1.6 * (t * 7.).sin();
            let r = v - center;
            let half = 23. * (1. - ((t - 0.4) / 0.6).powi(2)).max(0.).sqrt() * (1.18 - 0.63 * t);
            let mut pixel = [0; 4];
            if (113.0..181.).contains(&u) {
                let f = (u - 113.) / 68.;
                let d = (r + 2.5 * f).abs();
                let outer = 5. + 33. * f - 25. * ((f - 0.85) * 5.).max(0.).powi(2);
                let inside = 41. * (f - 0.49).max(0.);
                if d < outer && d >= inside {
                    let stripe = ((d / (f + 0.19) + 3. * f).sin() * 0.5 + 0.5).powi(4);
                    pixel = if d > outer - 2. || d < inside + 1. {
                        [131, 238, 231, 255]
                    } else {
                        [
                            (23. + 78. * stripe) as u8,
                            (104. + 98. * f + 36. * stripe) as u8,
                            (142. + 76. * f + 25. * stripe) as u8,
                            245,
                        ]
                    };
                }
            }
            let fin =
                (((u - 85.) / 38.).powi(2) + ((v - 23. + 0.24 * (u - 85.)) / 15.).powi(2)).sqrt();
            if fin < 1. && v < 28. {
                pixel = if fin > 0.87 {
                    [103, 226, 215, 255]
                } else {
                    [26, 140, 167, 255]
                };
            }
            let head = ((u - 36.) / 29.).powi(2) + ((v - 39.) / 21.).powi(2);
            if head < 1. || (0.2..=1.).contains(&t) && r.abs() < half {
                let q = (r / half.max(1.) * 0.45 + 0.5).clamp(0., 1.);
                let patch = ((u - 62.) * 0.09 + (v * 0.24).sin() * 0.5).sin()
                    + 0.28 * ((v + u) * 0.35).cos();
                let stripe = if patch > 0.18 && u > 32. || u < 28. && v < 36. {
                    [239., 87., 44.]
                } else {
                    [234., 213., 149.]
                };
                let scale_y = ((v - 7.) / 6.).floor() as i32;
                let scallop = (((u + (scale_y % 2) as f32 * 3.5) % 7. - 2.4) / 4.).powi(2)
                    + ((v % 6. - 2.5) / 3.).powi(2);
                let light = 1.12 - 0.46 * q
                    + if scallop > 0.78 && scallop < 1.18 && u > 43. && u < 118. {
                        0.19
                    } else {
                        0.
                    };
                pixel = [
                    (stripe[0] * light) as u8,
                    (stripe[1] * light) as u8,
                    (stripe[2] * light) as u8,
                    255,
                ];
                if r < -half + 1.5 && u > 36. {
                    pixel = [255, 236, 174, 255];
                }
                if ((u - 24.).hypot(v - 34.)) < 5.2 {
                    pixel = [255, 203, 106, 255];
                }
                if ((u - 24.).hypot(v - 34.)) < 3.6 {
                    pixel = [16, 32, 51, 255];
                }
                if ((u - 23.).hypot(v - 33.)) < 1.3 {
                    pixel = [252, 254, 249, 255];
                }
                if (35.0..45.).contains(&u) && ((u - 33.).hypot(v - 40.) - 10.).abs() < 0.85 {
                    pixel = [136, 59, 42, 255];
                }
                if u < 20. && (v - (44. - 0.15 * (u - 8.))).abs() < 0.9 {
                    pixel = [104, 52, 52, 255];
                }
            }
            let wing =
                (((u - 69.) / 22.).powi(2) + ((v - 56. - 0.42 * (u - 69.)) / 8.).powi(2)).sqrt();
            if wing < 1. {
                pixel = if wing > 0.86 {
                    [255, 200, 104, 255]
                } else {
                    [228, 73, 42, 255]
                };
            }
            image.put([x, y], pixel);
        }
    }
    let mut medallion = Image::blank([28, 34])?;
    let mut ribbon = Image::blank([28, 34])?;
    for y in 0..34 {
        for x in 0..28 {
            let u = x as f32 - 13.5;
            let v = y as f32 - 10.;
            let r = u.hypot(v);
            let border = [249, 208, 112, 255];
            if r < 9.5 {
                let color = if r > 7.8 {
                    border
                } else if r > 5.5 {
                    [36, 77, 118, 255]
                } else if (u + 2.).hypot(v + 2.) < 2. {
                    [214, 255, 250, 255]
                } else {
                    [65, 208, 204, 255]
                };
                medallion.put([x, y], color);
            }
            if v > 8. && u.abs() < 1. + (v - 8.) * 0.23 {
                medallion.put(
                    [x, y],
                    if x % 3 == 0 {
                        border
                    } else {
                        [221, 54, 38, 255]
                    },
                );
            }
            let cloth = (u.abs() - 0.33 * v).abs();
            if (v > 3. && cloth < 3. && v + u.abs() * 0.25 < 22.)
                || (v.abs() < 3. + 0.23 * u.abs() && u.abs() < 11.)
            {
                ribbon.put(
                    [x, y],
                    if cloth < 1. || v.abs() < 0.65 {
                        [255, 187, 127, 255]
                    } else {
                        [217, 37, 86, 255]
                    },
                );
            }
            if r < 4. {
                ribbon.put([x, y], border);
            }
        }
    }
    Ok(koi_layers([image, medallion, ribbon]))
}

fn terrain_tile(id: u32) -> super::Result<xrack_game::art2d::SpriteInput> {
    use xrack_game::art2d::{Image, SpriteInput};
    let mut image = Image::blank([48, 52])?;
    let (side, top, edge) = match id {
        1 => ([21, 54, 84], [32, 86, 129], [54, 120, 165]),
        2 => ([42, 89, 81], [74, 170, 123], [161, 226, 153]),
        3 => ([97, 56, 43], [231, 143, 73], [255, 210, 146]),
        4 => ([52, 43, 79], [94, 84, 151], [146, 144, 211]),
        _ => ([43, 82, 103], [43, 166, 177], [102, 243, 218]),
    };
    for y in 0..52 {
        for x in 0..48 {
            let dx = (x as f32 - 23.5).abs();
            let dy = y as f32 - 25.5;
            let side_y = 26. - dx * 13. / 24.;
            if dx >= 23.6 || dy.abs() > side_y - 0.4 {
                continue;
            }
            let grain = (scramble(91 * x + 619 * y + id * 3527) % 14) as i16 - 7;
            let c = if dy > side_y - 6. || dx > 22.6 {
                side
            } else if dy < 2. - side_y || dy > side_y - 7. {
                edge
            } else {
                top
            };
            let rgb = c.map(|k| (k as i16 + grain).clamp(0, 255) as u8);
            let mut pixel = [rgb[0], rgb[1], rgb[2], 255];
            if id == 1 {
                if (dy + 1. - (dx * 0.27).sin() * 2.).abs() < 0.6 && dx < 15. {
                    pixel = [74, 145, 178, 255];
                }
                if y == 33 && x > 25 && x < 35 {
                    pixel = [64, 131, 174, 255];
                }
            } else if id == 2 {
                if (x + 7 * y) % 71 == 0 && y > 15 && y < 32 {
                    pixel = [165, 219, 133, 255];
                }
            } else if id == 5 {
                if (dx * 1.55 + (dy + 3.).abs()) < 13. {
                    pixel = if x < 24 {
                        [154, 255, 239, 255]
                    } else {
                        [44, 108, 165, 255]
                    };
                }
            } else if id == 3 && dx < 15. && (-13.0..8.).contains(&dy) {
                if dx > 13. || dy < -11. || dy > 6. || (dx - ((dy + 3.) * 1.28).abs()).abs() < 1.7 {
                    pixel = [121, 70, 47, 255];
                } else if dx > 12. || dy < -10. {
                    pixel = [254, 210, 134, 255];
                }
            } else if id == 4
                && dx < 15.
                && dy.abs() < 10.
                && (y == 21 || x == 25 && y < 21 || x == 15 && y > 21)
            {
                pixel = [55, 55, 103, 255];
            }
            image.put([x, y], pixel);
        }
    }
    let mut sprite = SpriteInput::centered(format!("tile-{id}"), image);
    sprite.collision = Some(vec![]);
    Ok(sprite)
}
pub(super) fn island() -> super::Result<super::tiled::Imported> {
    use xrack_game::art2d::*;
    let layout = Layout {
        kind: GridKind::HexPointy,
        origin: [400., 154.],
        size: [48., 52.],
        hex_side: Some(26.),
    };
    let mut palette = std::collections::BTreeMap::new();
    let mut images = vec![];
    for (id, name) in ["Lagoon", "Moss", "Crate", "Basalt", "Crystal"]
        .into_iter()
        .enumerate()
    {
        let id = id as u32 + 1;
        let mut info = TileInfo::new(format!("tile-{id}"));
        info.material = Some(name.into());
        info.solid = id >= 3;
        info.occludes = id == 4;
        info.hit_points = if id == 1 { 0 } else { 1 };
        images.push(terrain_tile(id)?);
        palette.insert(id, info);
    }
    let mut map = WorldMap::new(layout, palette.clone())?;
    let mut edits = vec![];
    for y in -5i32..=5 {
        for x in -14i32..=14 {
            let p = layout.center([x, y]);
            if p[0] < -30. || p[0] > 830. {
                continue;
            }
            let r = ((p[0] - 400.) / 310.).powi(2) + ((p[1] - 154.) / 127.).powi(2);
            let salt = scramble((x * 197 + y * 37) as u32);
            let id = if r > 0.87 + (salt % 25) as f32 * 0.01 {
                1
            } else if y == 0 || y.abs() == 1 && x % 4 == 0 {
                if x % 3 == 0 { 3 } else { 2 }
            } else {
                match salt % 10 {
                    0 | 1 => 4,
                    2 => 3,
                    3 => 5,
                    _ => 2,
                }
            };
            edits.push(Edit {
                at: [x, y],
                layer: 1,
                value: Some(Tile::new(id)),
            });
        }
    }
    map.transaction(edits)?;
    Ok(super::tiled::Imported {
        partitions: Default::default(),
        surfaces: Default::default(),
        index: WorldIndex {
            irradiance: vec![],
            strips: vec![],
            layout,
            palette,
            layers: vec![MapLayer {
                key: 1,
                order: 0,
                name: "Breakwater".into(),
                visible: true,
                offset: [0.; 2],
                parallax: [1.; 2],
                parallax_origin: [0.; 2],
                blend: Default::default(),
                image: None,
                tint: [1.; 4],
                properties: Default::default(),
            }],
            atlas: None,
            light_map: None,
            lights: LightRig {
                ambient: [0.38, 0.51, 0.72],
                lamps: (0..14)
                    .map(|i| {
                        let x = 40. + (i % 7) as f32 * 120.;
                        let y = 84. + (i / 7) as f32 * 128.;
                        let color = match i % 3 {
                            0 => [0.32, 0.86, 1.12],
                            1 => [1.33, 0.8, 0.32],
                            _ => [0.56, 0.95, 0.76],
                        };
                        let mut lamp = Lamp::point([x, y], 176., color);
                        lamp.softness = 6.;
                        lamp.intensity = 0.69;
                        lamp
                    })
                    .collect(),
            },
            landmarks: vec![],
            properties: Default::default(),
            chunks: vec![],
        },
        map,
        images,
        warnings: vec![],
    })
}
pub(super) fn impact() -> EffectGraph {
    let layer = Layer {
        name: "shower".into(),
        rate: 0,
        capacity: 640,
        size: 0.035,
        lifetime: 0.7,
        velocity: [0., 1.8, 0.],
        gravity: [0., -7., 0.],
        spread: [2.2, 1.6, 0.3],
        color: [1.6, 0.72, 0.21, 0.9],
        outputs: vec![
            Output::Sprite {
                sheet: None,
                additive: true,
            },
            Output::Ribbon {
                samples: 7,
                width: 0.66,
                taper: 1.,
            },
        ],
        ..Default::default()
    };
    EffectGraph {
        // Tile debris and rigid fractures both place this emitter in the
        // Y-up preview plane. The map layer maps its rows to that plane.
        space: Space::World,
        frequency: 60,
        emitters: vec![layer],
        channels: vec!["break".into()],
        links: vec![Link::new(
            None,
            Signal::Channel("break".into()),
            "shower",
            36,
        )],
        ..Default::default()
    }
}

/// Build a small, editable, single-frame Aseprite document for the sample.
/// All three rasters live beside the saved recipe when the user exports it.
fn koi_layers(images: [xrack_game::art2d::Image; 3]) -> Vec<u8> {
    let mut out = vec![0; 128];
    out[4..14].copy_from_slice(&[0xe0, 0xa5, 1, 0, 184, 0, 76, 0, 32, 0]);
    out[14] = 1;
    out[18] = 100;
    out[33] = 1;
    out[34] = 1;
    out[35] = 1;
    let mut frame = vec![0, 0, 0, 0, 0xfa, 0xf1, 6, 0, 100, 0, 0, 0, 6, 0, 0, 0];
    let mut chunk = |kind: u16, body: Vec<u8>| {
        frame.extend((body.len() as u32 + 6).to_le_bytes());
        frame.extend(kind.to_le_bytes());
        frame.extend(body);
    };
    for (i, title) in ["Koi", "Pearl", "Ribbon"].iter().enumerate() {
        let mut layer = vec![0; 16];
        layer[0] = if i == 0 { 1 } else { 0 };
        layer[12] = 255;
        layer.extend((title.len() as u16).to_le_bytes());
        layer.extend(title.as_bytes());
        chunk(0x2004, layer);
    }
    for (i, image) in images.iter().enumerate() {
        let mut cel = vec![0; 16];
        cel[0] = i as u8;
        cel[6] = 255;
        if i > 0 {
            cel[2] = 83;
            cel[4] = 28;
        }
        for n in image.size() {
            cel.extend((n as u16).to_le_bytes());
        }
        cel.extend(image.pixels());
        chunk(0x2005, cel);
    }
    let size = frame.len() as u32;
    frame[..4].copy_from_slice(&size.to_le_bytes());
    out.extend(frame);
    out[..4].copy_from_slice(&(128 + size).to_le_bytes());
    out
}
