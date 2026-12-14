//! The on-disk format stores each gate name in a separate token. Spaces and
//! arbitrary Unicode in names never participate in number parsing.
use super::MAX_SAMPLES;
use crate::{Point3D, Quaternion3D, parse_float, parse_int, world::*};

const VERSION: &str = "xrack-race-ghost-1";
const MAX_TOKENS: usize = 131_072;

fn token_count(frames: usize, splits: usize) -> Option<usize> {
    if !(2..=MAX_SAMPLES).contains(&frames) || !(1..=MAX_SAMPLES).contains(&splits) {
        return None;
    }
    let n = 4 + frames + 2 * splits;
    (n <= MAX_TOKENS).then_some(n)
}

fn flag(value: &str) -> Option<bool> {
    match parse_int(value)? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn read_frame(row: &str) -> Option<RaceGhostFrame> {
    let mut fields = row.split(' ');
    let mut read = || parse_float(fields.next()?);
    let time = read()?;
    let position = Point3D::new(read()?, read()?, read()?);
    let (x, y, z, w) = (read()?, read()?, read()?, read()?);
    let cut = flag(fields.next()?)?;
    // Reject invalid rotations before the constructor normalizes them.
    if fields.next().is_some() || (x * x + y * y + z * z + w * w - 1.).abs() > 1e-6 {
        return None;
    }
    Some(RaceGhostFrame {
        time,
        cut,
        pose: RaceGhostPose3D {
            position,
            orientation: Quaternion3D::new(x, y, z, w),
        },
    })
}

fn read_split(gate: &str, row: &str) -> Option<RaceSplit> {
    let mut fields = row.split(' ');
    let split = RaceSplit {
        gate: gate.into(),
        lap: parse_int(fields.next()?)?,
        elapsed: parse_float(fields.next()?)?,
        lap_time: parse_float(fields.next()?)?,
        lap_ended: flag(fields.next()?)?,
        finished: flag(fields.next()?)?,
    };
    fields.next().is_none().then_some(split)
}

impl RaceGhostRecording {
    pub fn encode(&self, key: &str) -> Vec<String> {
        let Some(n) = token_count(self.frames.len(), self.splits.len()) else {
            return vec![];
        };
        if key.is_empty() || self.finish_time(MAX_SAMPLES as i64, false).is_none() {
            return vec![];
        }
        let mut out = Vec::with_capacity(n);
        out.extend([
            VERSION.into(),
            key.into(),
            self.frames.len().to_string(),
            self.splits.len().to_string(),
        ]);
        for f in &self.frames {
            let p = f.pose.position;
            let [x, y, z, w] = f.pose.orientation.components();
            out.push(format!(
                "{} {} {} {} {x} {y} {z} {w} {}",
                f.time,
                p.x,
                p.y,
                p.z,
                u8::from(f.cut)
            ));
        }
        for s in &self.splits {
            out.push(s.gate.clone());
            out.push(format!(
                "{} {} {} {} {}",
                s.lap,
                s.elapsed,
                s.lap_time,
                u8::from(s.lap_ended),
                u8::from(s.finished)
            ));
        }
        out
    }
    pub fn decode(key: &str, tokens: &[String]) -> Option<Self> {
        let [version, course, n, m, body @ ..] = tokens else {
            return None;
        };
        if key.is_empty() || course != key || version != VERSION {
            return None;
        }
        let frames = usize::try_from(parse_int(n)?).ok()?;
        let splits = usize::try_from(parse_int(m)?).ok()?;
        if token_count(frames, splits)? != tokens.len() {
            return None;
        }
        let (frames, splits) = body.split_at(frames);
        let record = Self {
            frames: frames
                .iter()
                .map(|row| read_frame(row))
                .collect::<Option<_>>()?,
            splits: splits
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[gate, row]| read_split(gate, row))
                .collect::<Option<_>>()?,
        };
        record.finish_time(MAX_SAMPLES as i64, false)?;
        Some(record)
    }
}

pub fn encode_ghost(key: String, recording: RaceGhostRecording) -> Vec<String> {
    recording.encode(&key)
}
pub fn decode_ghost(key: String, tokens: Vec<String>) -> RaceGhostArchive {
    RaceGhostRecording::decode(&key, &tokens)
        .map(|recording| RaceGhostArchive {
            valid: true,
            recording,
        })
        .unwrap_or_default()
}
