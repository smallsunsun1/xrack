//! Confirm each walk, climb, drop or jump using the native runtime motor.
//! Multi-leg commands retain the approved inputs and segment boundaries.
//! Deterministic work limits replace wall-clock timeouts.
use super::*;
use serde::{Deserialize, Serialize};
use xrack_runtime::{
    TileSurfaces, TileTerrain,
    native::character,
    world::{PlatformInput2D, TrialInput},
};

const LIMIT: u16 = 240;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Action {
    Walk,
    Climb,
    Drop,
    Jump,
    Double(u16),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Leg {
    point: [u64; 2],
    action: Action,
    cursor: u16,
    ticks: u16,
}
impl Leg {
    pub(super) fn goal(&self) -> Point2D {
        let [x, z] = self.point.map(f64::from_bits);
        point(x, z)
    }
    pub(super) fn expired(&self) -> bool {
        self.cursor >= self.ticks
    }
    pub(super) fn valid(&self) -> bool {
        self.point
            .into_iter()
            .map(f64::from_bits)
            .all(f64::is_finite)
            && (1..=LIMIT).contains(&self.ticks)
            && self.cursor < self.ticks
            && !matches!(self.action,Action::Double(n) if n==0 || n>=self.ticks)
    }
    pub(super) fn controls(
        &mut self,
        config: &MotorConfig,
        at: Point2D,
        dt: f64,
    ) -> PlatformInput2D {
        let input = TrialInput {
            start: at,
            goal: self.goal(),
            climb: self.action == Action::Climb,
            drop: self.action == Action::Drop,
            jump: self.action == Action::Jump,
            second: if let Action::Double(n) = self.action {
                n.into()
            } else {
                -1
            },
            air_speed: config.air_jump_speed,
            seconds: dt,
            ticks: self.ticks.into(),
        };
        let result = character::controls(
            input,
            at,
            config.speed,
            config.climb_speed,
            self.cursor.into(),
        );
        self.cursor = self.cursor.saturating_add(1);
        result
    }
}

impl PlatformStage {
    fn destination(&self, goal: [f64; 2]) -> Option<Point2D> {
        let c = &self.config;
        let p = self.pixel(goal);
        if !(0. ..self.size[0]).contains(&p.x.0) || !(0. ..self.size[1]).contains(&p.y.0) {
            return None;
        }
        let size = [c.tile_width, c.tile_height];
        let half = Vector2D::new(Length(c.body_width.0 * 0.5), Length(c.body_height.0 * 0.5));
        let kinds = TileTerrain {
            surfaces: TileSurfaces {
                blocking: TileCells::Slice(&c.blocking),
                one_way: TileCells::Slice(&c.one_way),
                ignored_platform_row: -1,
            },
            rise_right: TileCells::Slice(&c.rise_right),
            rise_left: TileCells::Slice(&c.rise_left),
        };
        let top = (p.y.0 / c.tile_height.0).floor() * c.tile_height.0;
        let from = point(p.x.0, (top - half.y.0).max(half.y.0));
        let tiles = TileCells::Slice(&self.cells);
        if !xrack_runtime::tile_box_clear(tiles, c.map_columns, size, from, half, kinds) {
            return None;
        }
        let target = xrack_runtime::move_tile_terrain_box(
            tiles,
            c.map_columns,
            size,
            from,
            half,
            Vector2D::new(Length(0.), Length(self.size[1])),
            kinds,
        );
        if target.y.0 > self.size[1] || !c.motor(tiles).grounded(&MotorState::at(target)) {
            return None;
        }
        Some(target)
    }

    pub fn order(w: &mut World, actor: Entity, goal: [f64; 2]) -> io::Result<()> {
        let mut stage = w
            .remove_resource::<Self>()
            .ok_or_else(|| invalid("Missing platform grid"))?;
        let result = stage.issue(w, actor, goal);
        w.insert_resource(stage);
        result
    }

    fn issue(&mut self, w: &mut World, actor: Entity, goal: [f64; 2]) -> io::Result<()> {
        let time = *w
            .resource::<FixedTime>()
            .ok_or_else(|| invalid("Missing simulation clock"))?;
        let c = w
            .get::<PlatformController2D>(actor)
            .filter(|c| c.enabled)
            .ok_or_else(|| invalid("Missing platform controller"))?;
        c.configure(&mut self.config);
        let p = c
            .state
            .as_ref()
            .ok_or_else(|| invalid("Platform character is not ready"))?;
        let start = p.motion.clone();
        let layers = CollisionLayers::of(w, actor);
        self.config.moving_platforms = self
            .lifts(w, time.tick)
            .into_iter()
            .filter_map(|(filter, mut top)| {
                top.previous = top.position;
                layers.collides(filter).then_some(top)
            })
            .collect();
        let end = self
            .destination(goal)
            .ok_or_else(|| invalid("Select a reachable platform"))?;
        let plan = self
            .route(start, end, time.delta.as_secs_f64())
            .ok_or_else(|| invalid("No complete platform route within the movement budget"))?;
        let target = w
            .get_mut::<PlatformController2D>(actor)
            .and_then(|c| c.state.as_mut())
            .ok_or_else(|| invalid("Missing platform character"))?;
        target.order = Some(plan);
        Ok(())
    }

    fn trial(
        &self,
        start: &MotorState,
        end: Point2D,
        dt: f64,
        budget: &mut usize,
    ) -> Option<(Leg, MotorState)> {
        let config = &self.config;
        let motor = config.motor(TileCells::Slice(&self.cells));

        let mut options = vec![Action::Walk];
        if !config.ladders.is_empty() && (end.x.0 - start.position.x.0).abs() < 1e-5 {
            options.push(Action::Climb);
        }
        if end.y.0 > start.position.y.0 {
            options.push(Action::Drop);
        }
        options.push(Action::Jump);
        if config.air_jumps > 0 {
            let peak = (config.jump_speed.0 / config.gravity.0 / dt)
                .round()
                .clamp(1., 119.) as u16;
            for tick in [(peak / 2).max(1), peak, peak + peak / 2] {
                options.push(Action::Double(tick));
            }
        }

        for action in options {
            let mut state = start.clone();
            let mut order = Leg {
                point: [end.x.0.to_bits(), end.y.0.to_bits()],
                action,
                cursor: 0,
                ticks: LIMIT,
            };
            for _ in 0..LIMIT {
                *budget = budget.checked_sub(1)?;
                let before = state.position;
                let input = order.controls(config, before, dt);
                if input.drop && !motor.drop_through(&mut state) {
                    break;
                }
                let result = motor.advance(
                    state,
                    MotorInput {
                        seconds: dt,
                        horizontal: input.horizontal,
                        vertical: input.vertical,
                        jump: input.jump,
                        jump_released: false,
                    },
                );
                state = result.state;
                if distance(state.position, end) < 1e-4 && motor.grounded(&state) {
                    order.ticks = order.cursor;
                    order.cursor = 0;
                    if order.valid() {
                        return Some((order, state));
                    }
                    break;
                }
                if (distance(before, state.position) < 1e-8
                    && (motor.grounded(&state) || action == Action::Climb))
                    || state.position.y.0 > self.size[1] + config.body_height.0
                {
                    break;
                }
            }
        }
        None
    }
}

const MAX_NODES: usize = 64;
const BUDGET: usize = 16_384;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlatformOrder {
    current: Leg,
    /// Back to front. Finishing a leg never shifts the remainder.
    pending: Vec<Leg>,
}
impl PlatformOrder {
    pub fn remaining_legs(&self) -> usize {
        1 + self.pending.len()
    }
    pub fn remaining_ticks(&self) -> u32 {
        std::iter::once(&self.current)
            .chain(&self.pending)
            .map(|s| u32::from(s.ticks - s.cursor))
            .sum()
    }
    pub(super) fn goal(&self) -> Point2D {
        self.current.goal()
    }
    pub(super) fn valid(&self) -> bool {
        self.current.valid()
            && self.pending.len() < MAX_NODES
            && self.pending.iter().all(|l| l.valid() && l.cursor == 0)
    }
    pub(super) fn expired(&self) -> bool {
        self.current.expired()
    }
    pub(super) fn next_leg(&mut self) -> bool {
        if let Some(next) = self.pending.pop() {
            self.current = next;
            true
        } else {
            false
        }
    }
    pub(super) fn controls(&mut self, c: &MotorConfig, p: Point2D, dt: f64) -> PlatformInput2D {
        self.current.controls(c, p, dt)
    }
}

impl PlatformStage {
    fn stops(&self, start: Point2D, end: Point2D) -> Vec<Point2D> {
        let c = &self.config;
        let columns = c.map_columns as usize;
        let (dx, dy) = (c.tile_width.0, c.tile_height.0);
        let mut candidates = Vec::new();
        // Sample ledge edges, intermediate launch points and ladder mouths.
        // Only approach a tile from above. Never create a stop inside a wall.
        let surface = |id: i64| {
            c.blocking.contains(&id)
                || c.one_way.contains(&id)
                || c.rise_left.contains(&id)
                || c.rise_right.contains(&id)
        };
        let place = |x: f64, y: f64| {
            let p = point(x, y);
            let score = distance(p, start) + distance(p, end);
            (score, p)
        };
        for (row, tiles) in self.cells.chunks_exact(columns).enumerate().skip(1) {
            let open = |x: usize| {
                surface(tiles[x]) && !c.blocking.contains(&self.cells[(row - 1) * columns + x])
            };
            let mut x = 0;
            while x < columns {
                if !open(x) {
                    x += 1;
                    continue;
                }
                let lo = x;
                while x < columns && open(x) {
                    x += 1;
                }
                let y = (row as f64 + 0.5) * dy;
                let first = lo as f64 * dx + dx.max(c.body_width.0) * 0.5;
                let last = x as f64 * dx - dx.max(c.body_width.0) * 0.5;
                if first > last {
                    candidates.push(place((first + last) * 0.5, y));
                    continue;
                }
                let stride = (c.speed.0 * c.jump_speed.0 / c.gravity.0).max(dx * 2.);
                let count = ((last - first) / stride).ceil().clamp(1., 16.) as usize;
                for n in 0..=count {
                    candidates.push(place(first + (last - first) * n as f64 / count as f64, y));
                }
                for p in [start, end] {
                    if p.x.0 > first && p.x.0 < last {
                        candidates.push(place(p.x.0, y));
                    }
                }
            }
        }
        for ladder in &c.ladders {
            let x = ladder.origin.x.0 + ladder.width.0 * 0.5;
            for y in [ladder.origin.y.0, ladder.origin.y.0 + ladder.height.0] {
                candidates.push(place(x, y + dy * 0.5));
            }
        }
        candidates.sort_unstable_by(|(a, p), (b, q)| {
            a.total_cmp(b)
                .then(p.y.0.total_cmp(&q.y.0))
                .then(p.x.0.total_cmp(&q.x.0))
        });
        let mut stops = vec![start, end];
        for (_, p) in candidates.into_iter().take(MAX_NODES * 4) {
            if stops.len() >= MAX_NODES {
                break;
            }
            if let Some(target) = self.destination(self.world(p))
                && !stops.iter().any(|&old| distance(old, target) < 1e-4)
            {
                stops.push(target);
            }
        }
        stops
    }
    fn route(&self, start: MotorState, end: Point2D, dt: f64) -> Option<PlatformOrder> {
        use xrack_runtime::{
            Point3D,
            native::platform as graph,
            world::{NavigationPoint3D, PlatformInput, PlatformMotionProfile2D},
        };
        let mut budget = BUDGET;
        if let Some((current, _)) = self.trial(&start, end, dt, &mut budget) {
            return Some(PlatformOrder {
                current,
                pending: vec![],
            });
        }
        let points = self.stops(start.position, end);
        let mut search = graph::PlatformGraph::default();
        let c = &self.config;
        let profile = PlatformMotionProfile2D {
            speed: c.speed,
            jump_speed: c.jump_speed,
            climb_speed: c.climb_speed,
            gravity: c.gravity,
            max_fall_speed: c.max_fall_speed,
        };
        let input = PlatformInput {
            ticket: 1,
            start: 0,
            goal: 1,
            seconds: dt,
            profile,
            max_ticks: LIMIT.into(),
            width: Length(self.size[0]),
            height: c.tile_height,
            slopes: !c.rise_left.is_empty() || !c.rise_right.is_empty(),
            double_jump: c.air_jumps > 0,
            air_speed: if c.air_jump_speed.0 == 0. {
                c.jump_speed
            } else {
                c.air_jump_speed
            },
            points: points
                .iter()
                .map(|p| NavigationPoint3D {
                    position: Point3D::new(p.x.0, p.y.0, 0.),
                })
                .collect(),
        };
        if !graph::begin(&mut search, input) {
            return None;
        }
        loop {
            let pair = graph::next_pair(&mut search, 1);
            if pair.done {
                break;
            }
            if pair.from < 0 || pair.from == 1 || pair.to == 0 || (pair.from == 0 && pair.to == 1) {
                continue;
            }
            graph::queue_air(&mut search, 1, pair.from, pair.to);
        }
        let mut states = vec![None; points.len()];
        states[0] = Some(start);
        let mut legs = Vec::new();
        graph::path(&mut search, 1);
        // Advance only reachable edges, keeping the exact arrival state
        // (including carry and jump grace) for the next motor trial.
        while budget > 0 {
            let next = graph::next_air(&mut search, 1);
            if next.done {
                break;
            }
            if !next.active {
                continue;
            }
            let (i, j) = (next.from as usize, next.to as usize);
            let from = states.get(i)?.as_ref()?;
            if let Some((leg, reached)) = self.trial(from, points[j], dt, &mut budget) {
                let slot = graph::record(
                    &mut search,
                    1,
                    next.from,
                    next.to,
                    leg.ticks.into(),
                    distance(points[i], points[j]),
                    false,
                );
                if usize::try_from(slot).ok()? != legs.len() {
                    return None;
                }
                legs.push(leg);
                states[j] = Some(reached);
                if j == 1 {
                    break;
                }
            }
        }
        let result = graph::path(&mut search, 1);
        if !result.found {
            return None;
        }
        let mut pending = result
            .slots
            .into_iter()
            .rev()
            .map(|s| legs.get(s as usize).cloned())
            .collect::<Option<Vec<_>>>()?;
        Some(PlatformOrder {
            current: pending.pop()?,
            pending,
        })
    }
}
