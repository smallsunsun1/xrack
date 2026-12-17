//! Versioned show documents shared by authoring, previews and playback.
//! Coordinates and cue time are independent of the window tick rate.
use super::*;
use crate::graph::{Domain, MaterialGraph, NodeKind, SurfaceProgram, Wire};
use std::collections::VecDeque;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    CameraYaw,
    CameraPitch,
    CameraRange,
    ActorX,
    ActorY,
    ActorZ,
    ActorYaw,
    Light,
    Emission,
    Volume,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Tween {
    Step,
    Linear,
    Smooth,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Key {
    pub at: u32,
    pub value: f64,
    pub interpolation: Tween,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    keys: Vec<Key>,
}
impl Curve {
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }
    pub fn insert(&mut self, key: Key) -> io::Result<()> {
        if !key.value.is_finite() {
            return Err(bad("invalid key"));
        }
        match self.keys.binary_search_by_key(&key.at, |k| k.at) {
            Ok(i) => self.keys[i] = key,
            Err(i) if self.keys.len() < 8192 => self.keys.insert(i, key),
            _ => return Err(bad("too many keys")),
        }
        Ok(())
    }
    pub fn remove(&mut self, at: u32) -> bool {
        if let Ok(i) = self.keys.binary_search_by_key(&at, |k| k.at) {
            self.keys.remove(i);
            true
        } else {
            false
        }
    }
    pub fn sample(&self, at: f64) -> Option<f64> {
        if !at.is_finite() {
            return None;
        }
        let i = self.keys.partition_point(|k| k.at as f64 <= at);
        if i == 0 {
            return self.keys.first().map(|k| k.value);
        }
        let a = self.keys[i - 1];
        let Some(b) = self.keys.get(i) else {
            return Some(a.value);
        };
        let t = (at - f64::from(a.at)) / f64::from(b.at - a.at);
        let s = match a.interpolation {
            Tween::Step => 0.,
            Tween::Linear => t,
            Tween::Smooth => t * t * (3. - 2. * t),
        };
        Some(a.value * (1. - s) + b.value * s)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub at: u32,
    pub key: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub duration_ms: u32,
    pub tracks: BTreeMap<Channel, Curve>,
    pub cues: Vec<Cue>,
}
impl Sequence {
    pub fn sample(&self, channel: Channel, at_ms: f64, fallback: f64) -> f64 {
        self.tracks
            .get(&channel)
            .and_then(|c| c.sample(at_ms.clamp(0., self.duration_ms as f64)))
            .unwrap_or(fallback)
    }
    /// Visit (start,end] on the unwrapped clock. Seeking uses sample alone
    /// and never fires cues. The caller owns the playback cursor.
    pub fn events(&self, start: u64, end: u64, repeat: bool) -> io::Result<Vec<(u64, &str)>> {
        let period = u64::from(self.duration_ms);
        if start > end || period == 0 || end.saturating_sub(start) > period * 32 {
            return Err(bad("invalid sequence interval"));
        }
        let mut out = vec![];
        for cycle in (start / period)..=(end / period) {
            if !repeat && cycle > 0 {
                break;
            }
            for cue in &self.cues {
                let Some(time) = (cycle * period).checked_add(u64::from(cue.at)) else {
                    continue;
                };
                if time > start && time <= end {
                    out.push((time, cue.key.as_str()));
                }
            }
        }
        out.sort_by_key(|v| v.0);
        Ok(out)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Finish {
    pub colors: [[u8; 3]; 2],
    pub frequency: u8,
    pub stripes: bool,
    pub roughness: u8,
    pub metallic: u8,
    pub glow: u8,
}
impl Finish {
    pub fn compile(&self) -> io::Result<SurfaceProgram> {
        let mut material = MaterialGraph::default();
        let g = &mut material.graph;
        let [a, b] = self.colors;
        let first = g.add(NodeKind::Color(a), 0, 0).map_err(bad)?;
        let second = g.add(NodeKind::Color(b), 0, 80).map_err(bad)?;
        let mask = g
            .add(
                if self.stripes {
                    NodeKind::Stripes(self.frequency)
                } else {
                    NodeKind::Checker(self.frequency)
                },
                160,
                0,
            )
            .map_err(bad)?;
        let finish = g
            .add(
                NodeKind::Finish {
                    roughness: self.roughness,
                    metal: self.metallic,
                    glow: self.glow,
                },
                340,
                0,
            )
            .map_err(bad)?;
        g.entry = finish;
        for (from, to) in [(mask, first), (mask, second), (finish, mask)] {
            g.connect(
                Domain::Material,
                Wire {
                    from,
                    to,
                    ..Default::default()
                },
            )
            .map_err(bad)?;
        }
        material.surface_program().map_err(bad)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Modifier {
    Wind([f32; 3]),
    Attract {
        center: [f32; 3],
        strength: f32,
        radius: f32,
    },
    Vortex {
        center: [f32; 3],
        strength: f32,
        radius: f32,
    },
    Drag(f32),
    Speed(f32),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct District {
    pub seed: u64,
    pub streets: u8,
    pub density: u8,
    pub buildings: u32,
    pub trees: u32,
}
impl District {
    /// Street centers coincide at cell borders. Slot identities stay stable
    /// under density changes. Assign a unique namespace to each district.
    pub fn generate(&self, cell: Cell, namespace: u32) -> io::Result<Vec<Object>> {
        use crate::partition::CELL_METERS;
        if !(1..=8).contains(&self.streets)
            || self.density > 100
            || self.buildings == 0
            || self.trees == 0
        {
            return Err(bad("invalid district recipe"));
        }
        let count = u32::from(self.streets) * 4;
        let step = CELL_METERS / f64::from(count);
        let mut objects = vec![];
        for z in 0..count {
            for x in 0..count {
                // Leave the outer half-lanes and a cross every fourth parcel.
                if x % 4 == 0 || z % 4 == 0 {
                    continue;
                }
                let id = 1 + z * count + x;
                let mut rnd = self.seed
                    ^ (cell[0] as u64).rotate_left(23)
                    ^ (cell[1] as u64).rotate_left(45)
                    ^ u64::from(id);
                let mut random = || {
                    rnd = rnd.wrapping_add(0x9e3779b97f4a7c15);
                    let mut v = rnd;
                    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
                    v ^ (v >> 31)
                };
                if random() % 100 >= u64::from(self.density) {
                    continue;
                }
                let tree = random() % 5 == 0;
                let size = step
                    * (if tree {
                        0.18
                    } else {
                        0.45 + 0.002 * (random() % 150) as f64
                    });
                let mut row = Object::new(
                    PersistentId::authored(namespace, id),
                    if tree { self.trees } else { self.buildings },
                    [
                        (f64::from(x) + 0.5) * step,
                        size * 0.5,
                        (f64::from(z) + 0.5) * step,
                    ],
                );
                row.scale = size;
                row.yaw = (random() % 4) as f64 * 90.;
                row.collision = Some([0.5; 3]);
                row.tint = if tree {
                    [56, 118, 83]
                } else {
                    [100 + (random() % 100) as u8, 144, 170]
                };
                row.check(cell)?;
                objects.push(row);
            }
        }
        Ok(objects)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub finish: Finish,
    pub fx: Vec<Modifier>,
    pub sequence: Sequence,
    pub district: District,
}
impl Default for Project {
    fn default() -> Self {
        let tracks = [
            (Channel::CameraYaw, 15., 105.),
            (Channel::ActorX, -1., 1.),
            (Channel::Light, 1., 3.),
            (Channel::Volume, 0.5, 0.25),
        ]
        .into_iter()
        .map(|(ch, a, b)| {
            (
                ch,
                Curve {
                    keys: vec![
                        Key {
                            at: 0,
                            value: a,
                            interpolation: Tween::Smooth,
                        },
                        Key {
                            at: 3000,
                            value: b,
                            interpolation: Tween::Smooth,
                        },
                        Key {
                            at: 6000,
                            value: a,
                            interpolation: Tween::Smooth,
                        },
                    ],
                },
            )
        })
        .collect();
        Self {
            version: 1,
            finish: Finish {
                colors: [[36, 106, 160], [194, 139, 68]],
                frequency: 6,
                stripes: false,
                roughness: 48,
                metallic: 35,
                glow: 4,
            },
            fx: vec![
                Modifier::Vortex {
                    center: [0.; 3],
                    strength: 4.,
                    radius: 2.,
                },
                Modifier::Drag(0.2),
            ],
            sequence: Sequence {
                duration_ms: 6000,
                tracks,
                cues: vec![
                    Cue {
                        at: 1000,
                        key: "pulse".into(),
                    },
                    Cue {
                        at: 3000,
                        key: "pulse".into(),
                    },
                ],
            },
            district: District {
                seed: 1,
                streets: 3,
                density: 60,
                buildings: 1,
                trees: 2,
            },
        }
    }
}
impl Project {
    pub fn validate(&self) -> io::Result<()> {
        let seq = &self.sequence;
        if self.version != 1
            || !(1..=86400000).contains(&seq.duration_ms)
            || seq.cues.len() > 4096
            || self.fx.len() > 16
        {
            return Err(bad("invalid project"));
        }
        for (ch, c) in &seq.tracks {
            if c.keys.len() > 8192
                || !c.keys.windows(2).all(|a| a[0].at < a[1].at)
                || c.keys.iter().any(|k| {
                    k.at > seq.duration_ms
                        || !k.value.is_finite()
                        || match ch {
                            Channel::Volume => !(0.0..=1.).contains(&k.value),
                            Channel::CameraRange => !(0.01..=1e6).contains(&k.value),
                            Channel::Light | Channel::Emission => !(0.0..=1e5).contains(&k.value),
                            _ => k.value.abs() > 1e6,
                        }
                })
            {
                return Err(bad("invalid animation curve"));
            }
        }
        if seq
            .cues
            .iter()
            .any(|c| c.at >= seq.duration_ms || c.key.trim().is_empty() || c.key.len() > 256)
        {
            return Err(bad("invalid cue"));
        }
        let valid = |x: &f32| x.is_finite() && x.abs() <= 1e6;
        for op in &self.fx {
            if !match op {
                Modifier::Wind(v) => v.iter().all(valid),
                Modifier::Attract {
                    center,
                    strength,
                    radius,
                }
                | Modifier::Vortex {
                    center,
                    strength,
                    radius,
                } => center.iter().all(valid) && valid(strength) && valid(radius) && *radius > 0.,
                Modifier::Speed(v) | Modifier::Drag(v) => valid(v) && *v >= 0.,
            } {
                return Err(bad("invalid particle modifier"));
            }
        }
        self.finish.compile()?;
        if self.district.buildings == self.district.trees {
            return Err(bad("district meshes require distinct keys"));
        }
        self.district.generate([0, 0], 1)?;
        Ok(())
    }
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() > 4 << 20 {
            return Err(bad("project exceeds size limit"));
        }
        let p: Self = serde_json::from_slice(data)?;
        p.validate()?;
        Ok(p)
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let raw = serde_json::to_vec_pretty(self)?;
        if raw.len() > 4 << 20 {
            return Err(bad("project exceeds size limit"));
        }
        Ok(raw)
    }
    pub fn load(path: &Path) -> io::Result<Self> {
        let data = limited(path, 4 << 20)?;
        Self::decode(&data)
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        replace(path, &self.encode()?)
    }
}

/// Host code registers tools explicitly. Project documents contain data
/// only, never native library paths or executable callbacks.
pub trait Tool {
    fn key(&self) -> &str;
    fn apply(&self, project: &mut Project) -> io::Result<()>;
}
#[derive(Default)]
pub struct Session {
    pub(crate) project: Project,
    undo: VecDeque<Project>,
    redo: Vec<Project>,
    plugins: BTreeMap<String, Box<dyn Tool>>,
}
impl Session {
    pub fn open(project: Project) -> io::Result<Self> {
        project.validate()?;
        Ok(Self {
            project,
            ..Default::default()
        })
    }
    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn edit(&mut self, apply: impl FnOnce(&mut Project) -> io::Result<()>) -> io::Result<bool> {
        let mut next = self.project.clone();
        apply(&mut next)?;
        self.adopt(next)
    }
    fn adopt(&mut self, next: Project) -> io::Result<bool> {
        next.validate()?;
        if next == self.project {
            return Ok(false);
        }
        if self.undo.len() == 64 {
            self.undo.pop_front();
        }
        self.undo
            .push_back(std::mem::replace(&mut self.project, next));
        self.redo.clear();
        Ok(true)
    }
    pub fn undo(&mut self) -> bool {
        let Some(old) = self.undo.pop_back() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.project, old));
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(old) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push_back(std::mem::replace(&mut self.project, old));
        true
    }
    pub fn register(&mut self, tool: Box<dyn Tool>) -> io::Result<()> {
        if tool.key().trim().is_empty() || self.plugins.contains_key(tool.key()) {
            return Err(bad("invalid tool name"));
        }
        self.plugins.insert(tool.key().into(), tool);
        Ok(())
    }
    pub fn invoke(&mut self, key: &str) -> io::Result<bool> {
        let mut next = self.project.clone();
        self.plugins
            .get(key)
            .ok_or_else(|| bad("missing tool"))?
            .apply(&mut next)?;
        self.adopt(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_undo_scrub_and_regenerate() -> io::Result<()> {
        let mut s = Session::default();
        let src = s.project().clone();
        src.validate()?;
        assert!(
            s.edit(|p| {
                p.fx.push(Modifier::Drag(-1.));
                Ok(())
            })
            .is_err()
        );
        assert_eq!(&src, s.project());
        s.edit(|p| {
            p.district.seed = 99;
            p.finish.metallic = 80;
            Ok(())
        })?;
        assert!(s.undo());
        assert_eq!(&src, s.project());
        assert!(s.redo());
        let t = &s.project().sequence;
        assert_eq!(t.sample(Channel::ActorX, 1500., 0.), 0.);
        assert_eq!(
            t.events(1000, 7100, true)?,
            [(3000, "pulse"), (7000, "pulse")]
        );
        let props = s.project().district.generate([0, 0], 100)?;
        assert_eq!(props, s.project().district.generate([0, 0], 100)?);
        assert_ne!(props, src.district.generate([0, 0], 100)?);
        Ok(())
    }
}
