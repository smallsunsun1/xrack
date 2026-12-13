//! Visibility used by picking, combat, scene projection and the tactical map.
use crate::battle::{Body, Kind, Pos};
use crate::frontier::{BANK, HALF_X, HALF_Z, Place, Site, channel, on_land};
use xrack_runtime::{Image, LoadedImage};

const W: usize = (2. * HALF_X * SCALE) as usize;
const H: usize = (2. * HALF_Z * SCALE) as usize;
const SCALE: f64 = 4.;
const SIZE: usize = W * H;

pub(crate) struct Vision {
    terrain: Vec<([u8; 3], u8)>,
    pub percent: usize,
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
            percent: 0,
            terrain: (0..SIZE)
                .map(|i| {
                    let (x, z) = (
                        (i % W) as f64 / SCALE - HALF_X,
                        (i / W) as f64 / SCALE - HALF_Z,
                    );
                    let grain = (x * 3.2 + z).sin() * (z * 2.4 - x).cos();
                    let shadow = (grain * 6.0 + 10.0) as u8;

                    let road = (z + 1. + x * 0.17 - (x * 0.34).sin() * 0.9).abs() < 1.0;
                    let color = if x.abs() > 28.6 || z.abs() > 16.6 {
                        [29, 42, 40]
                    } else if !on_land(Pos(x, z), 0.) {
                        [50, 128, 165]
                    } else if (x - channel(z)).abs() < BANK
                        || road
                        || ((z.abs() - 10.).abs() < 0.5 && x.abs() < 10.)
                    {
                        [165, 128, 74]
                    } else if x > 4. {
                        [107, 85, 68]
                    } else {
                        [77, 113, 72]
                    };
                    let relief = 0.94 + grain * 0.14 + 0.10 * (x * 14.7 + z * 7.35).cos();
                    (color.map(|c| (f64::from(c) * relief) as u8), shadow)
                })
                .collect(),
            light: vec![0; SIZE],
            charted: vec![false; SIZE],
            veil: Image::default(),
            map: Image::default(),
        }
    }
}
impl Vision {
    fn index(p: Pos) -> usize {
        let x = ((p.0 + HALF_X) * SCALE) as usize;
        let y = ((p.1 + HALF_Z) * SCALE) as usize;
        x.min(W - 1) + y.min(H - 1) * W
    }
    pub fn sees(&self, p: Pos) -> bool {
        self.light[Self::index(p)] >= 96
    }
    pub fn explored(&self, p: Pos) -> bool {
        self.charted[Self::index(p)]
    }
    pub fn update(&mut self, bodies: &[Body], sites: &[Site]) {
        let mut brightness = vec![0u8; SIZE];
        let units = bodies
            .iter()
            .filter(|b| b.kind.friendly() && b.complete)
            .map(|b| {
                (
                    b.pos,
                    match b.kind {
                        Kind::Keep => 10.4,
                        Kind::Champion | Kind::Tower => 8.8,
                        Kind::Worker => 5.,
                        _ => 6.,
                    },
                )
            });
        let beacons = sites
            .iter()
            .filter(|s| s.claimed() && s.place == Place::Beacon)
            .map(|s| (s.pos, 11.5));
        for (pos, radius) in units.chain(beacons) {
            let x = (pos.0 + HALF_X) * SCALE;
            let y = (pos.1 + HALF_Z) * SCALE;
            let r = SCALE * radius;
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
            let (color, shadow) = self.terrain[i];
            let alpha = if self.charted[i] {
                (255 - level) as u16 * 132 / 255
            } else {
                211 - u16::from(level) * 128 / 96
            };
            fog.extend_from_slice(&[shadow, shadow + 4, shadow + 9, alpha as u8]);
            let shade = if self.charted[i] {
                0.53 + f64::from(level) * 0.0018
            } else {
                0.26
            };
            map.extend(color.map(|c| (f64::from(c) * shade) as u8));
            map.push(255);
        }
        self.percent = self.charted.iter().filter(|&&v| v).count() * 100 / SIZE;
        self.veil = image(fog);
        self.map = image(map);
    }
}
