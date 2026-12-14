//! Portal mapping is shared by physics observations and platform prediction.
use super::character::{near, steer};
use crate::{
    Length, Point2D, Point3D, Quaternion3D as Q, TileCells, VecModel, Vector2D, Vector3D as V,
    world::*,
};
use PlatformPortalState2D as State;

#[derive(Default)]
pub struct Tracker {
    last: Option<(i64, Point3D, PortalMouth3D, PortalMouth3D)>,
}
fn finite(p: Point3D) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}
fn valid(g: &PortalSettings, p: Point3D) -> bool {
    let valid = |m: &PortalMouth3D| {
        finite(m.center)
            && m.width.is_finite()
            && m.height.is_finite()
            && m.width * 0.5 > g.margin
            && m.height * 0.5 > g.margin
    };
    g.enabled
        && g.offset.is_finite()
        && g.offset >= 0.
        && g.margin.is_finite()
        && g.margin >= 0.
        && finite(p)
        && valid(&g.entrance)
        && valid(&g.exit)
}
fn spatial(p: Point2D) -> Point3D {
    Point3D::new(p.x.0 / 100., p.y.0 / 100., 0.)
}
fn planar(p: Point3D) -> Point2D {
    Point2D::new(Length(p.x * 100.), Length(p.y * 100.))
}
pub fn mouth(input: PortalMouth2D, margin: Length) -> PortalMouth3D {
    PortalMouth3D {
        center: spatial(input.center),
        orientation: Q::from_axis_angle(V::new(1., 0., 0.), 90.)
            .then(Q::from_axis_angle(V::new(0., 0., 1.), input.angle)),
        width: input.aperture.0 / 100.,
        height: 1. + 2. * (margin.0 / 100.),
    }
}
fn local(m: &PortalMouth3D, p: Point3D) -> V {
    m.orientation
        .inverse()
        .rotate(V::new(p.x - m.center.x, p.y - m.center.y, p.z - m.center.z))
}
fn crossing(
    a: &PortalMouth3D,
    b: &PortalMouth3D,
    start: Point3D,
    end: Point3D,
    margin: f64,
) -> Option<f64> {
    let (p, q) = (local(a, start), local(a, end));
    if !(p.x > 0. && q.x <= 0.) {
        return None;
    }
    let t = p.x / (p.x - q.x);
    ((p.y + (q.y - p.y) * t).abs() <= a.height.min(b.height) * 0.5 - margin
        && (p.z + (q.z - p.z) * t).abs() <= a.width.min(b.width) * 0.5 - margin)
        .then_some(t)
}
pub fn arm(gate: &mut Tracker, settings: PortalSettings, tick: i64, position: Point3D) -> bool {
    gate.last = (tick >= 0 && valid(&settings, position)).then_some((
        tick,
        position,
        settings.entrance,
        settings.exit,
    ));
    gate.last.is_some()
}
pub fn sample(gate: &mut Tracker, g: PortalSettings, tick: i64, p: Point3D) -> PortalPassage3D {
    if tick < 0 || !valid(&g, p) {
        gate.last = None;
        return Default::default();
    }
    let prev = gate
        .last
        .replace((tick, p, g.entrance.clone(), g.exit.clone()));
    let Some((last, before, entrance, exit)) = prev else {
        return Default::default();
    };
    if entrance != g.entrance || exit != g.exit {
        return Default::default();
    }
    if last == tick {
        gate.last = Some((last, before, entrance, exit));
        return Default::default();
    }
    if last.checked_add(1) != Some(tick) {
        return Default::default();
    }
    let direct = crossing(&entrance, &exit, before, p, g.margin);
    let reverse = if g.two_way {
        crossing(&exit, &entrance, before, p, g.margin)
    } else {
        None
    };
    let (from, to, t, transit) = match (direct, reverse) {
        (None, None) => return Default::default(),
        (forward, Some(t)) if forward.is_none_or(|f| t < f) => {
            (&exit, &entrance, t, PortalTransit::Reverse)
        }
        (Some(t), _) => (&entrance, &exit, t, PortalTransit::Forward),
        _ => return Default::default(),
    };
    let landing = |p| {
        let v = local(from, p);
        let u = to.orientation.rotate(V::new(-v.x + g.offset, v.y, -v.z));
        Point3D::new(to.center.x + u.x, to.center.y + u.y, to.center.z + u.z)
    };
    let hit = Point3D::new(
        before.x + (p.x - before.x) * t,
        before.y + (p.y - before.y) * t,
        before.z + (p.z - before.z) * t,
    );
    PortalPassage3D {
        transit,
        arrival: landing(hit),
        destination: landing(p),
        rotation: from
            .orientation
            .inverse()
            .then(Q::from_axis_angle(V::new(0., 1., 0.), 180.))
            .then(to.orientation),
    }
}

fn ends(trip: &PlatformPortalTrip2D) -> (Point2D, Point2D, &PortalMouth2D, &PortalMouth2D) {
    let l = &trip.link;
    if trip.reversed {
        (l.to, l.from, &l.exit, &l.entrance)
    } else {
        (l.from, l.to, &l.entrance, &l.exit)
    }
}
pub fn direction(input: PortalStart) -> f64 {
    let trip = &input.trip;
    let link = &trip.link;
    let (from, to, entry, exit) = ends(trip);
    let normal = |angle| {
        crate::Transform2D::rotation(angle).map_vector(Vector2D::new(Length(1.), Length(0.)))
    };
    let n = normal(entry.angle);
    let front = (input.position.x.0 - entry.center.x.0) * n.x.0;
    if link.enabled
        && !link.id.is_empty()
        && (!trip.reversed || link.two_way)
        && input.grounded
        && near(input.position, from)
        && !near(from, to)
        && front.is_finite()
        && front > 0.
        && n.y.0.abs() <= 1e-6
        && normal(exit.angle).y.0.abs() <= 1e-6
        && input.speed.0.is_finite()
        && input.speed.0 > 0.
        && (1. / 240. ..=1. / 20.).contains(&input.seconds)
        && (1..=240).contains(&input.ticks)
    {
        -n.x.0.signum()
    } else {
        0.
    }
}
pub fn progress(input: PortalProgress) -> State {
    let mut state = input.state;
    if state == State::Crossing {
        if input.transit == PortalTransit::Forward {
            state = State::Landing;
        } else if input.transit == PortalTransit::Rejected
            || !input.grounded
            || near(input.before, input.position)
        {
            return State::Failed;
        }
    }
    if state == State::Landing && input.grounded && near(input.position, input.goal) {
        State::Arrived
    } else if matches!(state, State::Landing | State::Crossing) && input.ticks >= input.limit {
        State::Failed
    } else {
        state
    }
}
pub fn trial(config: MotorConfig, tiles: VecModel<i64>, input: PortalTrial) -> i64 {
    let (start, goal, entry, exit) = ends(&input.trip);
    let motor = config.motor(TileCells::Model(&tiles));
    let mut s = MotorState::at(start);
    let dir = direction(PortalStart {
        trip: input.trip.clone(),
        position: start,
        grounded: motor.grounded(&s),
        speed: config.speed,
        seconds: input.seconds,
        ticks: input.ticks,
    });
    if dir == 0. {
        return 0;
    }
    let margin = input.trip.link.aperture_margin;
    let settings = PortalSettings {
        entrance: mouth(entry.clone(), margin),
        exit: mouth(exit.clone(), margin),
        enabled: entry.angle.is_finite() && exit.angle.is_finite(),
        two_way: false,
        margin: margin.0 / 100.,
        offset: input.trip.link.exit_offset.0 / 100.,
    };
    let mut gate = Tracker::default();
    if !arm(&mut gate, settings.clone(), 0, spatial(start)) {
        return 0;
    }
    let mut state = State::Crossing;
    for ticks in 1..=input.ticks {
        let before = s.position;
        let horizontal = if state == State::Crossing {
            dir
        } else {
            steer(goal.x.0 - before.x.0, config.speed, input.seconds)
        };
        s = motor
            .advance(
                s,
                MotorInput {
                    horizontal,
                    seconds: input.seconds,
                    ..Default::default()
                },
            )
            .state;
        let mut transit = PortalTransit::NoCrossing;
        if state == State::Crossing {
            let result = sample(&mut gate, settings.clone(), ticks, spatial(s.position));
            if result.transit == PortalTransit::Forward {
                let destination = planar(result.destination);
                if !motor.can_teleport(TeleportPlan {
                    arrival: planar(result.arrival),
                    destination,
                    velocity: Vector2D::default(),
                }) {
                    return 0;
                }
                s = MotorState::at(destination);
                transit = result.transit;
            }
        }
        state = progress(PortalProgress {
            before,
            position: s.position,
            goal,
            grounded: motor.grounded(&s),
            ticks,
            limit: input.ticks,
            transit,
            state,
        });
        if state == State::Arrived {
            return ticks;
        }
        if state == State::Failed {
            return 0;
        }
    }
    0
}
