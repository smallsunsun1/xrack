//! Validated animation tables. Invalid replacements leave the previous pose usable.
use crate::world::*;
use std::collections::HashMap;

pub fn choices(input: GraphEdges) -> GraphOptions {
    let mut by_id = HashMap::new();
    for state in &input.states {
        by_id.entry(&state.id).or_insert(state);
    }
    let mut choices = Vec::new();
    for (i, e) in input.edges.into_iter().enumerate() {
        let specific = e.from == input.current;
        if !e.enabled
            || !specific && !e.from.is_empty()
            || e.on != input.on
            || e.blend < 0.
            || !e.blend.is_finite()
        {
            continue;
        }
        let Some(&s) = by_id.get(&e.to) else { continue };
        if s.id.is_empty() || s.clip.is_empty() || s.rate == 0. || !s.rate.is_finite() {
            continue;
        }
        choices.push(GraphChoice {
            index: i as i64,
            state: s.clone(),
            priority: e.priority,
            specific,
            blend: e.blend,
        });
    }
    GraphOptions { choices }
}
pub fn prefers(candidate: GraphChoice, previous: GraphChoice) -> bool {
    previous.state.id.is_empty()
        || (candidate.priority, candidate.specific) > (previous.priority, previous.specific)
}
impl GraphOptions {
    pub fn resolve(self, mut playable: impl FnMut(&AnimationState) -> bool) -> Option<GraphChoice> {
        let mut best = GraphChoice::default();
        for option in self.choices {
            if prefers(option.clone(), best.clone()) && playable(&option.state) {
                best = option;
            }
        }
        (!best.state.id.is_empty()).then_some(best)
    }
}

#[derive(Default)]
pub struct Line(Vec<AnimationBlendPoint1D>);
pub fn line(table: &mut Line, input: BlendLine) -> bool {
    let p = input.points;
    if p.is_empty()
        || p.iter()
            .any(|r| r.clip.is_empty() || !r.threshold.is_finite() || !valid_cycle(r.cycle_seconds))
        || p.windows(2)
            .any(|pair| !valid_cycle(pair[1].threshold - pair[0].threshold))
    {
        return false;
    }
    table.0 = p;
    true
}
fn valid_cycle(t: f64) -> bool {
    t > 0. && t.is_finite()
}
pub fn interval(table: &mut Line, axis: f64) -> AnimationBlendInterval1D {
    let i = table.0.partition_point(|p| p.threshold <= axis);
    let Some(a) = table.0.get(i.saturating_sub(1)) else {
        return Default::default();
    };
    let b = table.0.get(i).filter(|_| axis > a.threshold).unwrap_or(a);
    let weight = if b.threshold > a.threshold {
        ((axis - a.threshold) / (b.threshold - a.threshold)).clamp(0., 1.)
    } else {
        0.
    };
    AnimationBlendInterval1D {
        from: a.clone(),
        to: b.clone(),
        weight,
    }
}
pub fn pose(input: AnimationBlendInterval1D, phase: f64) -> AnimationBlendSample1D {
    let AnimationBlendInterval1D { from, to, weight } = input;
    let (a, b) = (from.cycle_seconds, to.cycle_seconds);
    let duration = (a * (1. - weight) + b * weight).max(a.min(b)).min(a.max(b));
    AnimationBlendSample1D {
        from_clip: from.clip,
        to_clip: if weight > 0. { to.clip } else { String::new() },
        weight,
        phase: if phase.is_finite() { phase % 1. } else { 0. },
        cycle_seconds: duration,
    }
}

#[derive(Default)]
pub struct Plane(Vec<BlendFace>);
fn edge(p: &AnimationBlendPoint2D, q: &AnimationBlendPoint2D) -> f64 {
    let (dx, dy) = (q.x - p.x, q.y - p.y);
    dx * dx + dy * dy
}
fn build(input: BlendPlane) -> Option<Plane> {
    let points = input.points;
    if points.len() < 3
        || points.iter().any(|p| {
            p.clip.is_empty()
                || !p.x.is_finite()
                || !p.y.is_finite()
                || !valid_cycle(p.cycle_seconds)
        })
    {
        return None;
    }
    let mut faces = Vec::with_capacity(input.triangles.len());
    for t in input.triangles {
        let mut ids = [t.a, t.b, t.c];
        ids.sort_unstable();
        let point = |i| points.get(usize::try_from(i).ok()?);
        let (a, b, c) = (point(ids[0])?, point(ids[1])?, point(ids[2])?);
        let determinant = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let span = edge(a, b).max(edge(b, c)).max(edge(c, a));
        if !determinant.is_finite() || !span.is_finite() || determinant.abs() <= span * 1e-12 {
            return None;
        }
        faces.push(BlendFace {
            a: a.clone(),
            b: b.clone(),
            c: c.clone(),
            determinant,
        });
    }
    Some(Plane(faces))
}
pub fn plane(table: &mut Plane, input: BlendPlane, x: f64, y: f64) -> AnimationBlendSample2D {
    let Some(mut next) = build(input) else {
        return Default::default();
    };
    let result = locate(&mut next, x, y);
    if result.valid {
        *table = next;
    }
    result
}
pub fn locate(table: &mut Plane, x: f64, y: f64) -> AnimationBlendSample2D {
    let mut best = None;
    let mut distance = f64::INFINITY;
    for (i, face) in table.0.iter().enumerate() {
        let w = super::animation::project_face(face, x, y);
        if w.distance < distance {
            distance = w.distance;
            best = Some((i, face, w));
            if distance == 0. {
                break;
            }
        }
    }
    let Some((i, f, w)) = best else {
        return Default::default();
    };
    let (a, b, c) = (&f.a, &f.b, &f.c);
    let cycle_seconds = w.a * a.cycle_seconds + w.b * b.cycle_seconds + w.c * c.cycle_seconds;
    let dominant = if w.a >= w.b && w.a >= w.c {
        a
    } else if w.b >= w.c {
        b
    } else {
        c
    };
    AnimationBlendSample2D {
        valid: valid_cycle(cycle_seconds),
        triangle: i as i64,
        x: w.a * a.x + w.b * b.x + w.c * c.x,
        y: w.a * a.y + w.b * b.y + w.c * c.y,
        clip_a: a.clip.clone(),
        clip_b: b.clip.clone(),
        clip_c: c.clip.clone(),
        weight_a: w.a.abs(),
        weight_b: w.b.abs(),
        weight_c: w.c.abs(),
        dominant_clip: dominant.clip.clone(),
        phase: 0.,
        cycle_seconds,
    }
}
