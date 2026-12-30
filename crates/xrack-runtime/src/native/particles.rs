//! Fixed-seed particle births. Keep expiry metadata in the emitter and only
//! publish removals and new rows so existing delegates retain their identity.
use crate::{Length, Point2D, Vector2D, world::*};
const MAX_ROWS: i64 = 16_384;
const MAX_RATE: f64 = 65_536.;
const MOD: i64 = 2_147_483_647;

pub fn valid(at: Point2D, style: ParticleStyle2D) -> bool {
    style.lifetime > 0.
        && [
            style.lifetime,
            style.lifetime_variation,
            style.direction,
            style.spread,
            style.speed_min.0,
            style.speed_max.0,
            style.acceleration.x.0,
            style.acceleration.y.0,
            style.start_size.0,
            style.end_size.0,
            at.x.0,
            at.y.0,
        ]
        .iter()
        .all(|v| v.is_finite())
}
pub fn sample(seed: i64, index: i64, channel: i64) -> f64 {
    let m = i128::from(MOD);
    let channel = i128::from(channel);
    let key = (i128::from(seed.rem_euclid(MOD)) + i128::from(index) * 104729 + channel * 8191)
        % (m - 1)
        + 1;
    let salted = (key * key % m + channel * 48271 + 69621) % m;
    ((salted * salted % m) * 48271 % m) as f64 / MOD as f64
}
pub fn birth(
    at: Point2D,
    style: ParticleStyle2D,
    born: f64,
    index: i64,
    seed: i64,
) -> ParticleBirth2D {
    let angle = (style.direction % 360.
        + (sample(seed, index, 1) - 0.5) * style.spread.clamp(0., 360.))
    .to_radians();
    let low = style.speed_min.0.max(0.);
    let speed = low + (style.speed_max.0.max(low) - low) * sample(seed, index, 2);
    ParticleBirth2D {
        born,
        // Birth order, not delegate index, survives expiry and capacity eviction.
        variation: sample(seed, index, 4),
        position: at,
        lifetime: style.lifetime
            * (1. - style.lifetime_variation.clamp(0., 0.95) * sample(seed, index, 3)),
        velocity: Vector2D::new(Length(speed * angle.cos()), Length(speed * angle.sin())),
        acceleration: style.acceleration,
        start_size: Length(style.start_size.0.max(0.)),
        end_size: Length(style.end_size.0.max(0.)),
        tint: style.tint,
    }
}

#[derive(Default)]
pub struct Emitter {
    time: f64,
    remainder: f64,
    sequence: i64,
    live: Vec<(f64, f64)>,
    anchor: Option<Point2D>,
    distance: f64,
    spacing: f64,
}
pub fn reset(emitter: &mut Emitter) -> bool {
    *emitter = Emitter::default();
    true
}
pub fn apply(e: &mut Emitter, input: ParticleCommand) -> ParticleChange {
    let mut w = input.window;
    let mut delta = ParticleChange::default();
    let limit = w.limit.clamp(0, MAX_ROWS) as usize;
    if input.advance {
        if !e.elapse(input.seconds, &mut delta) {
            return e.finish(delta);
        }
        e.anchor = None;
        e.distance = 0.;
        let rate = if w.rate.is_finite() && valid(w.at, w.style.clone()) && limit != 0 {
            w.rate.clamp(0., MAX_RATE)
        } else {
            0.
        };
        let total = e.remainder + rate * input.seconds;
        w.count = 0;
        if rate > 0. && total.is_finite() {
            w.count = total.floor() as i64;
            e.remainder = total % 1.;
            w.tail = e.remainder;
            w.rate = rate;
        }
    }
    let emitting = w.count > 0
        && limit > 0
        && valid(w.at, w.style.clone())
        && w.rate >= 0.
        && w.rate.is_finite()
        && (0.0..1.).contains(&w.tail);
    if emitting {
        let retained = w.count.min(limit as i64);
        for i in 0..retained {
            let order = w.count - retained + i;
            let index = (e.sequence + order % MOD) % MOD;
            let age = if w.rate > 0. {
                ((retained - 1 - i) as f64 + w.tail) / w.rate
            } else {
                0.
            };
            let row = birth(w.at, w.style.clone(), e.time - age, index, w.seed);
            if age < row.lifetime {
                delta.born.push(row);
            }
        }
        e.sequence = (e.sequence + w.count % MOD) % MOD;
    }
    if emitting || input.advance {
        e.append(&mut delta, limit);
    }
    e.finish(delta)
}
impl Emitter {
    // Remove expired entries in one stable pass. Reverse only the indices
    // so the matching reactive model can erase rows from back to front.
    fn elapse(&mut self, seconds: f64, change: &mut ParticleChange) -> bool {
        let next = self.time + seconds;
        if seconds <= 0. || !next.is_finite() {
            return false;
        }
        self.time = next;
        let mut index = 0i64;
        self.live.retain(|&(born, life)| {
            let keep = next - born < life;
            if !keep {
                change.removed.push(index);
            }
            index += 1;
            keep
        });
        change.removed.reverse();
        true
    }

    fn append(&mut self, change: &mut ParticleChange, limit: usize) {
        let excess = (self.live.len() + change.born.len()).saturating_sub(limit);
        self.live.drain(..excess);
        change.removed.extend(std::iter::repeat_n(0, excess));
        self.live
            .extend(change.born.iter().map(|row| (row.born, row.lifetime)));
    }
    fn finish(&self, mut change: ParticleChange) -> ParticleChange {
        change.size = self.live.len() as i64;
        change.sequence = self.sequence;
        change.time = self.time;
        change.remainder = self.remainder;
        change
    }
}

// A stream is walked newest first. Large time jumps and very dense
// effects still require at most one iteration per retained particle.
#[derive(Default)]
struct Stream {
    left: usize,
    serials: i64,
    tail: f64,
    amount: f64,
}
impl Stream {
    fn schedule(carry: &mut f64, amount: f64, capacity: usize) -> Self {
        if !(amount > 0. && amount.is_finite()) {
            return Self::default();
        }
        let total = *carry + amount;
        let nearest = total.round();
        let total = if nearest > 0. && (total - nearest).abs() <= 8. * f64::EPSILON * total.max(1.)
        {
            nearest
        } else {
            total
        };
        let count = total.floor();
        *carry = total - count;
        Self {
            left: (count as usize).min(capacity),
            serials: (count % MOD as f64) as i64,
            tail: *carry,
            amount,
        }
    }
    fn latest(&self) -> f64 {
        if self.left == 0 {
            f64::INFINITY
        } else {
            (self.tail / self.amount).min(1.)
        }
    }
    fn take(&mut self) {
        self.left -= 1;
        self.tail += 1.;
    }
}

/// Restart distance sampling without changing time, live rows or the seed.
pub fn reanchor(emitter: &mut Emitter, at: Point2D) -> bool {
    if !at.x.0.is_finite() || !at.y.0.is_finite() {
        return false;
    }
    emitter.anchor = Some(at);
    emitter.distance = 0.;
    true
}

pub fn along(e: &mut Emitter, input: ParticleCommand, path: ParticlePath2D) -> ParticleChange {
    let w = input.window;
    let seconds = input.seconds;
    let end = w.at;
    let mut delta = ParticleChange::default();
    if !input.advance
        || !end.x.0.is_finite()
        || !end.y.0.is_finite()
        || !e.elapse(seconds, &mut delta)
    {
        return e.finish(delta);
    }
    let from = e.anchor.replace(end).unwrap_or(end);
    let limit = w.limit.clamp(0, MAX_ROWS) as usize;
    let enabled = limit > 0 && valid(end, w.style.clone());
    let rate = if enabled && w.rate.is_finite() {
        w.rate.clamp(0., MAX_RATE)
    } else {
        0.
    };
    let mut timed = Stream::schedule(&mut e.remainder, rate * seconds, limit);
    let dx = end.x.0 - from.x.0;
    let dy = end.y.0 - from.y.0;
    let length = dx.hypot(dy);
    let jump = !length.is_finite() || (path.teleport.0 > 0. && length > path.teleport.0);
    let step = path.spacing.0;
    let travel = enabled && !jump && step > 0. && step.is_finite() && (length / step).is_finite();
    if !travel || e.spacing != step {
        e.distance = 0.;
    }
    e.spacing = step;
    let mut distance = if travel {
        Stream::schedule(&mut e.distance, length / step, limit)
    } else {
        Stream::default()
    };
    let inheritance = if !jump && path.inheritance.is_finite() {
        path.inheritance.clamp(0., 1.)
    } else {
        0.
    };
    let inherit = |d: f64| {
        let v = d * inheritance / seconds;
        if v.is_finite() { v } else { 0. }
    };
    let inherited = [inherit(dx), inherit(dy)];
    let count = limit.min(timed.left + distance.left);
    let next = (e.sequence + timed.serials + distance.serials) % MOD;
    for offset in 0..count {
        // Time births precede distance births at identical timestamps.
        let stream = if timed.latest() < distance.latest() {
            &mut timed
        } else {
            &mut distance
        };
        let fraction = stream.latest();
        let age = fraction * seconds;
        stream.take();
        let at = if jump || age == 0. {
            end
        } else {
            Point2D::new(
                Length(end.x.0 - dx * fraction),
                Length(end.y.0 - dy * fraction),
            )
        };
        let index = (next - 1 - offset as i64).rem_euclid(MOD);
        let mut row = birth(at, w.style.clone(), e.time - age, index, w.seed);
        if age < row.lifetime {
            let vx = row.velocity.x.0 + inherited[0];
            let vy = row.velocity.y.0 + inherited[1];
            if vx.is_finite() && vy.is_finite() {
                row.velocity = Vector2D::new(Length(vx), Length(vy));
            }
            delta.born.push(row);
        }
    }
    delta.born.reverse();
    e.sequence = next;
    e.append(&mut delta, limit);
    e.finish(delta)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64) -> Point2D {
        Point2D::new(Length(x), Length(32.))
    }

    fn sweep(e: &mut Emitter, x: f64, seconds: f64, step: f64, limit: i64) -> ParticleChange {
        let style = ParticleStyle2D {
            lifetime: 3.,
            lifetime_variation: 0.5,
            speed_min: Length(12.),
            speed_max: Length(55.),
            spread: 360.,
            ..Default::default()
        };
        let window = ParticleWindow {
            at: at(x),
            style,
            rate: 8.,
            seed: -17,
            limit,
            ..Default::default()
        };
        let path = ParticlePath2D {
            spacing: Length(step),
            teleport: Length(0.),
            inheritance: 0.25,
        };
        along(
            e,
            ParticleCommand {
                window,
                seconds,
                advance: true,
            },
            path,
        )
    }

    #[test]
    fn mixed_birth_times_and_random_channels_do_not_depend_on_step_size() {
        let mut e = Emitter::default();
        assert!(reanchor(&mut e, at(0.)));
        let joined = sweep(&mut e, 128., 1., 8., 64);
        assert_eq!(joined.born.len(), 24);
        reset(&mut e);
        assert!(reanchor(&mut e, at(0.)));
        let mut split = Vec::new();
        for i in 1..=32 {
            split.extend(sweep(&mut e, 4. * i as f64, 1. / 32., 8., 64).born);
        }
        assert_eq!(joined.born, split);
        assert_eq!(joined.sequence, e.sequence);
        assert!(!reanchor(&mut e, at(f64::NAN)));
        let ignored = sweep(&mut e, 192., -1., 8., 64);
        assert!(ignored.born.is_empty());
        assert_eq!(ignored.time, 1.);
        assert_eq!(e.anchor, Some(at(128.)));
        let smaller = sweep(&mut e, 144., 0.125, 8., 2);
        assert_eq!(smaller.removed, vec![0; 24]);
        assert_eq!(smaller.born.len(), 2);
        assert_eq!(smaller.born[0].variation, sample(-17, 25, 4));
        assert_eq!(smaller.born[1].variation, sample(-17, 26, 4));
    }

    #[test]
    fn dense_paths_bound_work_but_advance_the_full_random_sequence() {
        let mut e = Emitter::default();
        reanchor(&mut e, at(0.));
        let last = sweep(&mut e, 1_000_000., 1., 0.000001, 4);
        let sequence = (1_000_000_000_000 + 8) % MOD;
        assert_eq!(last.size, 4);
        assert_eq!(last.sequence, sequence);
        assert_eq!(last.born[3].variation, sample(-17, sequence - 1, 4));
        let expired = sweep(&mut e, 1_000_000., 4., 32., 0);
        assert_eq!(expired.removed, [3, 2, 1, 0]);
        assert_eq!(expired.size, 0);
        assert_eq!(expired.sequence, sequence);
    }

    #[test]
    fn expiry_indices_apply_to_original_rows_before_capacity_trim() {
        let mut e = Emitter {
            live: vec![(0., 3.), (0., 1.), (0., 1.), (0., 2.), (0., 0.5)],
            ..Default::default()
        };
        let mut delta = ParticleChange::default();
        assert!(e.elapse(1., &mut delta));
        e.append(&mut delta, 1);
        assert_eq!(delta.removed, [4, 2, 1, 0]);
        assert_eq!(e.live, [(0., 2.)]);
    }
}
