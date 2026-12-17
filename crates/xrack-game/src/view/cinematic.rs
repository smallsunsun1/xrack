//! Scene-owned presentation tracks on a 30 Hz clock. Seeking is pure.
//! Event delivery is a separate operation over a forward time interval.
use super::{CameraCurve, CameraPose, OrbitRig};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

pub const FPS: u32 = 30;
pub const MAX_FRAME: u32 = 18000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shot {
    center_mm: [i64; 3],
    angles: [i64; 2],
    height_mm: i64,
    perspective: bool,
    free: bool,
    pub curve: CameraCurve,
}
impl Shot {
    pub fn capture(p: CameraPose, curve: CameraCurve) -> Self {
        Self {
            center_mm: p.center.map(|v| (v * 1000.).round() as i64),
            angles: [p.yaw, p.pitch].map(|v| (v * 1e6).round() as i64),
            height_mm: (p.height * 1000.).round() as i64,
            perspective: p.perspective,
            free: p.free,
            curve,
        }
    }
    pub fn pose(&self) -> CameraPose {
        CameraPose {
            center: self.center_mm.map(|n| n as f64 / 1000.),
            yaw: self.angles[0] as f64 / 1e6,
            pitch: self.angles[1] as f64 / 1e6,
            height: self.height_mm as f64 / 1000.,
            perspective: self.perspective,
            free: self.free,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransformKey {
    pub mm: [i64; 3],
    pub yaw: i32,
    pub scale: i32,
    pub visible: bool,
    pub curve: CameraCurve,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacementSample {
    pub position: [f64; 3],
    pub yaw: f64,
    pub scale: f64,
    pub visible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipKey {
    pub name: String,
    pub looping: bool,
    pub fade: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActorTrack {
    pub muted: bool,
    pub poses: BTreeMap<u32, TransformKey>,
    pub clips: BTreeMap<u32, ClipKey>,
    pub cues: BTreeMap<u32, i32>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cinematic {
    /// Inclusive last frame. A loop includes both frame zero and this frame.
    pub end: u32,
    pub autoplay: bool,
    pub repeat: bool,
    pub camera: BTreeMap<u32, Shot>,
    pub actors: BTreeMap<u32, ActorTrack>,
}
impl Default for Cinematic {
    fn default() -> Self {
        Self {
            end: 300,
            autoplay: false,
            repeat: false,
            camera: BTreeMap::new(),
            actors: BTreeMap::new(),
        }
    }
}
fn span<T>(keys: &BTreeMap<u32, T>, at: f64) -> Option<(&T, &T, f64)> {
    if !at.is_finite() || at < 0. {
        return None;
    }
    let (&from, a) = keys.range(..=at.floor() as u32).next_back()?;
    let Some((&to, b)) = keys
        .range((std::ops::Bound::Excluded(from), std::ops::Bound::Unbounded))
        .next()
    else {
        return Some((a, a, 0.));
    };
    Some((a, b, (at - f64::from(from)) / f64::from(to - from)))
}
impl ActorTrack {
    pub fn placement(&self, at: f64) -> Option<PlacementSample> {
        if self.muted {
            return None;
        }
        let (a, b, t) = span(&self.poses, at)?;
        let t = match a.curve {
            CameraCurve::Cut => 0.,
            CameraCurve::Linear => t,
            CameraCurve::Smooth => t * t * (3. - 2. * t),
        };
        let yaw = (f64::from(b.yaw) - f64::from(a.yaw) + 180.).rem_euclid(360.) - 180.;
        Some(PlacementSample {
            position: std::array::from_fn(|i| {
                (a.mm[i] as f64 * (1. - t) + b.mm[i] as f64 * t) / 1000.
            }),
            yaw: (f64::from(a.yaw) + yaw * t).rem_euclid(360.),
            scale: (f64::from(a.scale) * (1. - t) + f64::from(b.scale) * t) / 100.,
            visible: a.visible,
        })
    }
    pub fn animation(&self, at: f64) -> Option<crate::animation::ClipSample<'_>> {
        if self.muted || !at.is_finite() || at < 0. {
            return None;
        }
        let mut clips = self.clips.range(..=at.floor() as u32).rev();
        let (&start, key) = clips.next()?;
        let elapsed = at - f64::from(start);
        if elapsed < f64::from(key.fade)
            && let Some((&old, prior)) = clips.next()
        {
            let t = elapsed / f64::from(key.fade);
            return Some(crate::animation::ClipSample {
                source: &prior.name,
                source_time: (at - f64::from(old)) / f64::from(FPS),
                source_loop: prior.looping,
                target: &key.name,
                target_time: elapsed / f64::from(FPS),
                target_loop: key.looping,
                blend: t * t * (3. - 2. * t),
            });
        }
        Some(crate::animation::ClipSample {
            source: &key.name,
            source_time: elapsed / f64::from(FPS),
            source_loop: key.looping,
            target: "",
            target_time: 0.,
            target_loop: false,
            blend: 0.,
        })
    }
}
impl Cinematic {
    pub fn validate(&self, exists: impl Fn(u32) -> bool) -> io::Result<()> {
        let check = |n: u32| n <= self.end;
        if !(1..=MAX_FRAME).contains(&self.end)
            || self.camera.len() > 1024
            || self.actors.len() > 256
            || self
                .camera
                .iter()
                .any(|(&n, k)| !check(n) || !OrbitRig::default().restore(k.pose()))
            || self.actors.iter().any(|(&id, t)| {
                !exists(id)
                    || t.poses.len() + t.clips.len() + t.cues.len() > 1024
                    || t.poses.iter().any(|(&n, k)| {
                        !check(n)
                            || !(1..=10000).contains(&k.scale)
                            || k.mm.iter().any(|x| x.unsigned_abs() > 10_000_000_000)
                    })
                    || t.clips.iter().any(|(&n, k)| {
                        !check(n) || k.name.is_empty() || k.name.len() > 256 || k.fade > MAX_FRAME
                    })
                    || t.cues.keys().any(|&n| !check(n))
            })
        {
            return Err(io::Error::other("无效的场景过场轨道、时间范围或对象引用"));
        }
        Ok(())
    }
    pub fn camera_at(&self, at: f64) -> Option<CameraPose> {
        let (a, b, t) = span(&self.camera, at)?;
        a.pose().sample(b.pose(), t, a.curve)
    }
    /// Absolute simulation time makes pause, save and restore deterministic.
    pub fn frame_at(&self, ms: u64) -> Option<f64> {
        if !self.autoplay {
            return None;
        }
        let n = u128::from(ms) * u128::from(FPS);
        let period = (u128::from(self.end) + 1) * 1000;
        if !self.repeat && n >= period {
            return None;
        }
        Some(((n % period) as f64 / 1000.).min(f64::from(self.end)))
    }
    /// Deliver cues in (previous, now], using None to include frame zero.
    /// At most 32 complete loops can be visited by one call.
    pub fn cues_between(&self, previous: Option<u64>, now: u64) -> io::Result<Vec<(u32, i32)>> {
        if !self.autoplay {
            return Ok(vec![]);
        }
        let frame = |ms: u64| u128::from(ms) * u128::from(FPS) / 1000;
        let first = previous.map_or(0, |t| frame(t) + 1);
        let last = frame(now);
        let period = u128::from(self.end) + 1;
        if previous.is_some_and(|t| t > now) || last.saturating_sub(first) > period * 32 {
            return Err(io::Error::other("无效的过场事件时间段"));
        }
        if first > last {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        for cycle in first / period..=last / period {
            if !self.repeat && cycle != 0 {
                break;
            }
            let base = cycle * period;
            let lo = first.saturating_sub(base) as u32;
            let hi = (last - base).min(period - 1) as u32;
            for (&id, t) in &self.actors {
                if !t.muted {
                    for (&n, &code) in t.cues.range(lo..=hi) {
                        out.push((base + u128::from(n), id, code));
                    }
                }
            }
        }
        out.sort_unstable();
        Ok(out.into_iter().map(|(_, key, code)| (key, code)).collect())
    }
}

#[test]
fn cutscene_blends_turns_sections_and_orders_crossed_cues() {
    let mut scene = Cinematic {
        end: 5,
        autoplay: true,
        repeat: true,
        ..Default::default()
    };
    let t = scene.actors.entry(3).or_default();
    let a = TransformKey {
        mm: [0; 3],
        yaw: 350,
        scale: 100,
        visible: true,
        curve: CameraCurve::Linear,
    };
    t.poses.insert(1, a);
    t.poses.insert(
        5,
        TransformKey {
            mm: [4000, 0, 0],
            yaw: 10,
            ..a
        },
    );
    assert!(t.placement(0.).is_none());
    assert_eq!(t.placement(3.).unwrap().yaw, 0.);
    assert_eq!(t.placement(3.).unwrap().position[0], 2.);
    t.clips.insert(
        0,
        ClipKey {
            name: "Idle".into(),
            looping: true,
            fade: 0,
        },
    );
    t.clips.insert(
        2,
        ClipKey {
            name: "Travel".into(),
            looping: true,
            fade: 2,
        },
    );
    let s = t.animation(3.).unwrap();
    assert_eq!((s.source, s.target, s.blend), ("Idle", "Travel", 0.5));
    t.cues.insert(0, 1);
    t.cues.insert(5, 3);
    scene.actors.entry(1).or_default().cues.insert(2, 2);
    assert_eq!(
        scene.cues_between(None, 200).unwrap(),
        vec![(3, 1), (1, 2), (3, 3), (3, 1)]
    );
    assert!(scene.cues_between(Some(200), 220).unwrap().is_empty());
    assert!(scene.validate(|_| false).is_err());
    scene.repeat = false;
    assert_eq!(scene.frame_at(200), None);
    assert_eq!(scene.cues_between(Some(100), 200).unwrap(), vec![(3, 3)]);
}
