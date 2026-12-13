//! Visibility used by picking, combat, scene projection and the tactical map.
use crate::battle::{Body, Kind, Pos};
use xrack_runtime::{Image, LoadedImage};

const W: usize = 160;
const H: usize = 96;
const SCALE: f64 = 4.;
const SIZE: usize = W * H;

pub(crate) struct Vision {
    light: Vec<u8>,
    charted: Vec<bool>,
    pub veil: Image,
    pub map: Image,
}

fn image(data: Vec<u8>) -> Image {
    LoadedImage::from_rgba8([W as u32, H as u32], data)
        .map(Image::Loaded)
        .unwrap_or_default()
}

impl Default for Vision {
    fn default() -> Self {
        Self {
            light: vec![0; SIZE],
            charted: vec![false; SIZE],
            veil: Image::default(),
            map: Image::default(),
        }
    }
}
impl Vision {
    fn index(p: Pos) -> usize {
        let x = ((p.0 + 20.) * SCALE) as usize;
        let y = ((p.1 + 12.) * SCALE) as usize;
        x.min(W - 1) + y.min(H - 1) * W
    }
    pub fn sees(&self, p: Pos) -> bool {
        self.light[Self::index(p)] >= 96
    }
    pub fn explored(&self, p: Pos) -> bool {
        self.charted[Self::index(p)]
    }
    pub fn update(&mut self, bodies: &[Body]) {
        let mut brightness = vec![0u8; SIZE];
        for b in bodies.iter().filter(|b| b.kind.friendly() && b.complete) {
            let x = (b.pos.0 + 20.) * SCALE;
            let y = (b.pos.1 + 12.) * SCALE;
            let r = SCALE
                * match b.kind {
                    Kind::Keep => 7.8,
                    Kind::Champion | Kind::Tower => 6.9,
                    Kind::Worker => 4.2,
                    _ => 5.4,
                };
            for v in (y - r) as usize..=((y + r) as usize).min(H - 1) {
                for u in (x - r) as usize..=((x + r) as usize).min(W - 1) {
                    let i = u + v * W;
                    let dx = u as f64 + 0.5 - x;
                    let dy = v as f64 + 0.5 - y;
                    let strength = ((r * r - dx * dx - dy * dy) * 255. / (r * 11.)) as u8;
                    brightness[i] = brightness[i].max(strength);
                }
            }
        }
        if self.light == brightness {
            return;
        }
        self.light = brightness;
        let mut fog = Vec::with_capacity(SIZE * 4);
        let mut map = Vec::with_capacity(SIZE * 4);
        for (i, &level) in self.light.iter().enumerate() {
            self.charted[i] |= level >= 96;
            let (x, z) = ((i % W) as f64 / SCALE - 20., (i / W) as f64 / SCALE - 12.);
            let alpha = if self.charted[i] {
                (255 - level) as u16 * 153 / 255
            } else {
                241 - u16::from(level) * 138 / 96
            };
            // Shade the explored frontier without changing the simulation's
            // visibility threshold. Retain a cool, mottled woodland haze.
            let grain = (x * 3.2 + z).sin() * (z * 2.4 - x).cos();
            let shadow = (grain * 6.0 + 10.0) as u8;
            fog.extend_from_slice(&[shadow, shadow + 4, shadow + 9, alpha as u8]);
            let road = (z + 1. + x * 0.17 - (x * 0.34).sin() * 0.9).abs() < 1.0;
            let color = if x.abs() > 17.5 || z.abs() > 8.3 {
                [29, 42, 40]
            } else if road {
                [165, 128, 74]
            } else if x > 4. {
                [107, 85, 68]
            } else {
                [77, 113, 72]
            };
            let shade = if self.charted[i] {
                0.53 + f64::from(level) * 0.0018
            } else {
                0.26
            };
            let relief = 0.94 + grain * 0.14 + 0.10 * (x * 14.7 + z * 7.35).cos();
            map.extend(color.map(|c| (f64::from(c) * shade * relief) as u8));
            map.push(255);
        }
        self.veil = image(fog);
        self.map = image(map);
    }
}
