//! Fixed-seed particle births. Keep expiry metadata in the emitter and only
//! publish removals and new rows so existing delegates retain their identity.
use crate::{Length, Point2D, Vector2D, world::*};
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
}
pub fn reset(emitter: &mut Emitter) -> bool {
    *emitter = Emitter::default();
    true
}
pub fn apply(e: &mut Emitter, input: ParticleCommand) -> ParticleChange {
    let mut w = input.window;
    let mut delta = ParticleChange::default();
    let limit = w.limit.clamp(0, 512) as usize;
    if input.advance {
        let next = e.time + input.seconds;
        if input.seconds <= 0. || !next.is_finite() {
            return e.finish(delta);
        }
        e.time = next;
        for i in (0..e.live.len()).rev() {
            let (born, life) = e.live[i];
            if next - born >= life {
                e.live.remove(i);
                delta.removed.push(i as i64);
            }
        }
        let rate = if w.rate.is_finite() && valid(w.at, w.style.clone()) && limit != 0 {
            w.rate.clamp(0., 4096.)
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
        let excess = (e.live.len() + delta.born.len()).saturating_sub(limit);
        e.live.drain(..excess);
        delta.removed.extend(std::iter::repeat_n(0, excess));
        e.live
            .extend(delta.born.iter().map(|r| (r.born, r.lifetime)));
    }
    e.finish(delta)
}
impl Emitter {
    fn finish(&self, mut change: ParticleChange) -> ParticleChange {
        change.size = self.live.len() as i64;
        change.sequence = self.sequence;
        change.time = self.time;
        change.remainder = self.remainder;
        change
    }
}
