//! Pure motion segments. Physics queries, ownership and signals stay with the host.
use crate::{Point3D as P, Vector3D as V, world::*};
fn offset(p: P, q: P) -> V {
    V::new(p.x - q.x, p.y - q.y, p.z - q.z)
}
fn length(v: V) -> f64 {
    v.x.hypot(v.y).hypot(v.z)
}
fn mix(a: P, b: P, t: f64) -> P {
    P::new(
        a.x * (1. - t) + b.x * t,
        a.y * (1. - t) + b.y * t,
        a.z * (1. - t) + b.z * t,
    )
}

pub fn contact(start: V, finish: V, radius: f64) -> f64 {
    let scale = radius.max(length(start)).max(length(finish));
    if scale == 0. {
        return 0.;
    }
    let a = V::new(start.x / scale, start.y / scale, start.z / scale);
    let delta = V::new(
        finish.x / scale - a.x,
        finish.y / scale - a.y,
        finish.z / scale - a.z,
    );
    let r = radius / scale;
    let c = a.dot(a) - r * r;
    if c <= 0. {
        return 0.;
    }
    let b = a.dot(delta);
    let d = b * b - delta.dot(delta) * c;
    if d < 0. || b >= 0. {
        return -1.;
    }
    let t = c / (-b + d.sqrt());
    if (0.0..=1.).contains(&t) { t } else { -1. }
}

pub fn segment(current: GameProjectile, target: P, seconds: f64) -> FlightSegment {
    if !seconds.is_finite() || seconds <= 0. {
        return Default::default();
    }
    let duration = seconds.min(current.remaining);
    let goal = mix(current.target_position, target, duration / seconds);
    let p = current.position;
    let d = offset(goal, p);
    let distance = length(d);
    let amount = current.launch.speed * duration;
    let finish = if distance > 0. {
        P::new(
            p.x + d.x / distance * amount,
            p.y + d.y / distance * amount,
            p.z + d.z / distance * amount,
        )
    } else {
        p
    };
    let a = offset(p, current.target_position);
    let b = offset(finish, goal);
    if !distance.is_finite() || !length(a).is_finite() || !length(b).is_finite() {
        return Default::default();
    }
    let t = contact(a, b, current.launch.impact_radius);
    let travel = if t >= 0. { t } else { 1. };
    FlightSegment {
        valid: true,
        end: mix(p, finish, travel),
        goal,
        duration,
        travel,
        impact: t >= 0.,
    }
}
pub fn resolve(mut current: GameProjectile, segment: FlightSegment, obstacle: f64) -> FlightUpdate {
    let blocked = (0.0..=1.).contains(&obstacle);
    let amount = segment.travel * if blocked { obstacle } else { 1. };
    current.position = if blocked {
        mix(current.position, segment.end, obstacle)
    } else {
        segment.end
    };
    current.target_position = mix(current.target_position, segment.goal, amount);
    current.remaining = (current.remaining - segment.duration * amount).max(0.);
    FlightUpdate {
        blocked,
        ended: blocked || segment.impact || current.remaining == 0.,
        projectile: current,
    }
}

pub fn arc(velocity: V, gravity: V, seconds: f64) -> FlightArc {
    let step = |a: f64, b: f64| seconds * (a + b * seconds / 2.);
    let delta = V::new(
        step(velocity.x, gravity.x),
        step(velocity.y, gravity.y),
        step(velocity.z, gravity.z),
    );
    FlightArc {
        delta,
        distance: length(delta),
        velocity: V::new(
            velocity.x + gravity.x * seconds,
            velocity.y + gravity.y * seconds,
            velocity.z + gravity.z * seconds,
        ),
    }
}
pub fn travel(start: P, goal: P, speed: f64, seconds: f64, planar: bool) -> Travel3D {
    let mut d = offset(goal, start);
    if planar {
        d.y = 0.;
    }
    let distance = if planar { d.x.hypot(d.z) } else { length(d) };
    if !distance.is_finite()
        || !(speed > 0. && speed.is_finite() && seconds > 0. && seconds.is_finite())
        || !goal.y.is_finite()
        || !start.y.is_finite()
    {
        return Default::default();
    }
    let arrived = speed * seconds >= distance;
    let t = if arrived {
        1.
    } else {
        speed * seconds / distance
    };
    let position = if arrived && !planar {
        goal
    } else {
        P::new(start.x + d.x * t, start.y + d.y * t, start.z + d.z * t)
    };
    let rate = speed.min(distance / seconds);
    let velocity = if distance > 0. {
        V::new(
            d.x / distance * rate,
            d.y / distance * rate,
            d.z / distance * rate,
        )
    } else {
        V::default()
    };
    Travel3D {
        valid: true,
        arrived,
        position,
        velocity,
    }
}
