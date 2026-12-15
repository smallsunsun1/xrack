//! Deterministic planar reservations. Only the world-specific predicate crosses
//! the callback boundary. No service borrow is held while game code runs.
use super::navigation::{separated_pair, turn};
use crate::{Vector3D as V, world::*};
use std::collections::HashSet;
const ANGLES: [f64; 7] = [0., 30., -30., 60., -60., 90., -90.];

#[derive(Default)]
pub struct CrowdSolver {
    frame: CrowdInput,
    peers: Vec<u64>,
    moves: Vec<PlanarCrowdMove>,
    cursor: usize,
    pending: Option<V>,
}
fn valid(a: &PlanarCrowdActor) -> bool {
    let p = a.position;
    !a.id.is_empty()
        && p.x.is_finite()
        && p.y.is_finite()
        && p.z.is_finite()
        && a.preferred.x.hypot(a.preferred.z).is_finite()
        && a.radius > 0.
        && a.segment_height >= 0.
        && (a.segment_height + 2. * a.radius).is_finite()
}
/// A peer can move at most preferred speed in either pass. Include stationary
/// actors and keep equal bounds, including actors that already overlap.
fn neighbors(f: &CrowdInput) -> Vec<u64> {
    let mut masks = vec![0; f.actors.len()];
    let dt = f.seconds.max(f.lookahead);
    let mut bounds = f
        .actors
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let r = (a.preferred.x.hypot(a.preferred.z) * dt + a.radius + f.margin) * (1. + 1e-12);
            (
                a.position.x - r,
                a.position.x + r,
                a.position.z - r,
                a.position.z + r,
                i,
            )
        })
        .collect::<Vec<_>>();
    bounds.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for (k, &(_, right, low, high, i)) in bounds.iter().enumerate() {
        for &(left, _, bottom, top, j) in &bounds[k + 1..] {
            if left > right {
                break;
            }
            if low <= top && high >= bottom {
                masks[i] |= 1 << j;
                masks[j] |= 1 << i;
            }
        }
    }
    masks
}
impl CrowdSolver {
    pub fn plan(
        &mut self,
        input: CrowdInput,
        mut clear: impl FnMut(&PlanarCrowdActor, V, f64) -> bool,
    ) -> Vec<PlanarCrowdMove> {
        if !begin(self, input) {
            return Vec::new();
        }
        let mut allow = false;
        while let Some((i, v)) = self.candidate(allow) {
            allow = clear(&self.frame.actors[i], v, self.frame.seconds);
        }
        finish(self).moves
    }
    fn clear(&self, i: usize, v: V, predict: bool) -> bool {
        let f = &self.frame;
        let mut bits = self.peers[i];
        while bits != 0 {
            let j = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let a = &f.actors[i];
            let b = &f.actors[j];
            let prior = self.moves.get(j).map_or(V::default(), |m| m.velocity);
            if !separated_pair(a, v, b, prior, f.seconds, f.margin)
                || predict
                    && !separated_pair(
                        a,
                        v,
                        b,
                        if j < i { prior } else { b.preferred },
                        f.lookahead,
                        f.margin,
                    )
            {
                return false;
            }
        }
        true
    }
    fn commit(&mut self, v: V) {
        let a = &self.frame.actors[self.moves.len()];
        self.moves.push(PlanarCrowdMove {
            id: a.id.clone(),
            velocity: v,
            diverted: v.x != a.preferred.x || v.z != a.preferred.z,
        });
        self.cursor = 0;
    }
    fn candidate(&mut self, allow: bool) -> Option<(usize, V)> {
        if let Some(v) = self.pending.take()
            && allow
        {
            self.commit(v);
        }
        while self.moves.len() < self.frame.actors.len() {
            let i = self.moves.len();
            let a = self.frame.actors[i].preferred;
            if a.x != 0. || a.z != 0. {
                if self.frame.lookahead <= self.frame.seconds {
                    self.cursor = self.cursor.max(ANGLES.len());
                }
                while self.cursor < 2 * ANGLES.len() {
                    let k = self.cursor;
                    self.cursor += 1;
                    let v = turn(a, ANGLES[k % ANGLES.len()]);
                    if self.clear(i, v, k < ANGLES.len()) {
                        self.pending = Some(v);
                        return Some((i, v));
                    }
                }
            }
            self.commit(V::default());
        }
        None
    }
}
pub fn begin(s: &mut CrowdSolver, input: CrowdInput) -> bool {
    let mut ids = HashSet::new();
    if input.actors.len() > 64
        || !(input.seconds > 0.
            && input.seconds.is_finite()
            && input.margin >= 0.
            && input.margin.is_finite()
            && input.lookahead >= 0.
            && input.lookahead.is_finite())
        || input.actors.iter().any(|a| !valid(a) || !ids.insert(&a.id))
    {
        *s = Default::default();
        return false;
    }
    s.peers = neighbors(&input);
    s.moves.clear();
    s.cursor = 0;
    s.pending = None;
    s.frame = input;
    true
}
pub fn next(s: &mut CrowdSolver, allow: bool) -> CrowdProbe {
    s.candidate(allow).map_or(
        CrowdProbe {
            index: -1,
            ..Default::default()
        },
        |(i, velocity)| CrowdProbe {
            index: i as i64,
            velocity,
        },
    )
}
pub fn finish(s: &mut CrowdSolver) -> CrowdResult {
    let moves = if s.moves.len() == s.frame.actors.len() {
        std::mem::take(&mut s.moves)
    } else {
        Vec::new()
    };
    *s = Default::default();
    CrowdResult { moves }
}

#[test]
fn broad_phase_keeps_first_fit_and_world_query_order() {
    for (gap, dt, lookahead) in [
        (1.05, 0.016, 0.45),
        (2.4, 0.5, 0.12),
        (0.7, 0.01, 1.5),
        (100., 0.3, 4.),
    ] {
        let input = CrowdInput {
            actors: (0..64)
                .map(|i| PlanarCrowdActor {
                    id: i.to_string(),
                    position: crate::Point3D::new(
                        (i % 8) as f64 * gap,
                        (i % 3) as f64 * 0.5,
                        (i / 8) as f64 * gap,
                    ),
                    preferred: V::new((i % 5) as f64 - 2., 0., (i % 7) as f64 - 3.),
                    radius: 0.25 + 0.08 * (i % 4) as f64,
                    segment_height: 0.5,
                })
                .collect(),
            margin: 0.06,
            seconds: dt,
            lookahead,
        };
        let run = |filtered: bool| {
            let mut solver = CrowdSolver::default();
            assert!(begin(&mut solver, input.clone()));
            if !filtered {
                for (i, mask) in solver.peers.iter_mut().enumerate() {
                    *mask = !(1u64 << i);
                }
            }
            let mut calls = Vec::new();
            let mut allow = false;
            while let Some((i, v)) = solver.candidate(allow) {
                calls.push((i, v));
                allow = calls.len() % 3 != 1;
            }
            (calls, finish(&mut solver))
        };
        assert_eq!(run(true), run(false));
    }
}
