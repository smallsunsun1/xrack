//! Immutable clip schedules. Sampling never copies the authored channel lists.
use crate::world::*;
use ClipStatus as Status;
use std::collections::{HashMap, HashSet};

fn key_end(keys: &[CurveKey]) -> f64 {
    let mut end = -1.;
    for k in keys {
        if k.time < 0.
            || k.time <= end
            || ![k.time, k.value, k.incoming, k.outgoing]
                .into_iter()
                .all(f64::is_finite)
        {
            return -1.;
        }
        end = k.time;
    }
    end
}
pub fn duration(input: TrackKeys) -> f64 {
    key_end(&input.keys)
}
fn error(status: Status, i: usize) -> ClipSchedule {
    ClipSchedule {
        status,
        row: i as i64,
        ..Default::default()
    }
}
pub fn schedule(input: ClipLibrary) -> ClipSchedule {
    let mut out = ClipSchedule {
        row: -1,
        ..Default::default()
    };
    if input.segments.is_empty() {
        out.status = Status::Empty;
        return out;
    }
    let mut ids = HashMap::new();
    for (i, c) in input.clips.iter().enumerate() {
        if c.name.is_empty() || c.duration <= 0. || !c.duration.is_finite() {
            return error(Status::InvalidClip, i);
        }
        if ids.insert(&c.name, i).is_some() {
            return error(Status::DuplicateClip, i);
        }
        let mut names = HashSet::new();
        for ch in &c.channels {
            let end = key_end(&ch.keys);
            if ch.name.is_empty() || end < 0. || end > c.duration || !names.insert(&ch.name) {
                return error(Status::InvalidChannel, i);
            }
        }
        if c.cues
            .iter()
            .any(|cue| cue.name.is_empty() || !(0.0..=c.duration).contains(&cue.time))
        {
            return error(Status::InvalidCue, i);
        }
    }
    let mut available = 0.;
    for (i, s) in input.segments.into_iter().enumerate() {
        let Some(&source) = ids.get(&s.clip) else {
            return error(Status::MissingClip, i);
        };
        let clip = &input.clips[source];
        let (lo, hi) = (s.from.min(s.to), s.from.max(s.to));
        if !s.from.is_finite() || !s.to.is_finite() || lo < 0. || hi > clip.duration || lo == hi {
            return error(Status::InvalidTrim, i);
        }
        let length = (hi - lo) / s.speed;
        if !s.speed.is_finite() || length <= 0. || !length.is_finite() {
            return error(Status::InvalidSpeed, i);
        }
        if !(0.0..length).contains(&s.overlap) || s.overlap > available {
            return error(Status::InvalidOverlap, i);
        }
        let start = out.duration - s.overlap;
        let end = start + length;
        if !end.is_finite() || end <= out.duration {
            return error(Status::InvalidSpeed, i);
        }
        for cue in &clip.cues {
            if (lo..=hi).contains(&cue.time) {
                let time = if cue.time == s.to {
                    end
                } else {
                    start + (cue.time - s.from).abs() / s.speed
                };
                out.cues.push(AnimationCue {
                    name: out.events.len().to_string(),
                    time,
                });
                out.events.push(ClipEvent {
                    segment: i as i64,
                    clip: clip.name.clone(),
                    name: cue.name.clone(),
                    reversed: s.from > s.to,
                });
            }
        }
        available = length - s.overlap;
        out.duration = end;
        out.spans.push(ClipSpan {
            index: i as i64,
            source: source as i64,
            start,
            end,
            segment: s,
        });
    }
    out
}
fn local(span: &ClipSpan, t: f64) -> f64 {
    let s = &span.segment;
    if t <= span.start {
        return s.from;
    }
    if t >= span.end {
        return s.to;
    }
    let elapsed = (t - span.start) * s.speed;
    if s.from < s.to {
        (s.from + elapsed).min(s.to)
    } else {
        (s.from - elapsed).max(s.to)
    }
}
fn mix(previous: &ClipSpan, current: &ClipSpan, t: f64) -> ClipMix {
    let blend = current.index > 0 && current.segment.overlap > 0. && t < previous.end;
    let w = if blend {
        ((t - current.start) / current.segment.overlap).clamp(0., 1.)
    } else {
        0.
    };
    ClipMix {
        blend,
        weight: w * w * (3. - 2. * w),
        current: local(current, t),
        previous: if blend { local(previous, t) } else { 0. },
    }
}
pub fn times(previous: ClipSpan, current: ClipSpan, time: f64) -> ClipMix {
    mix(&previous, &current, time)
}
impl ClipSchedule {
    pub fn sample(&self, seconds: f64) -> Option<(usize, ClipMix)> {
        if self.status != Status::Ready
            || !seconds.is_finite()
            || !self.duration.is_finite()
            || self.duration <= 0.
        {
            return None;
        }
        let t = seconds.clamp(0., self.duration);
        let i = self
            .spans
            .partition_point(|s| s.start <= t)
            .checked_sub(1)?;
        Some((i, mix(&self.spans[i.saturating_sub(1)], &self.spans[i], t)))
    }
}
