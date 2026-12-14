//! One fixed-step motor for the player, route prediction and headless Rust games.
use crate::{
    Length as L, Point2D as P, TileCells, TileSurfaces, TileTerrain, VecModel, Vector2D as V,
    world::*,
};
const EPS: f64 = 1e-6;
fn v(x: f64, y: f64) -> V {
    V::new(L(x), L(y))
}
fn positive(n: f64) -> bool {
    n.is_finite() && n > 0.
}
pub(super) fn near(p: P, q: P) -> bool {
    (p.x.0 - q.x.0).abs() <= EPS && (p.y.0 - q.y.0).abs() <= EPS
}

impl MotorState {
    pub fn at(position: P) -> Self {
        Self {
            position,
            ignored_platform_row: -1,
            ground_age: -1.,
            pending_jump_age: -1.,
            pending_jump_factor: 1.,
            ..Default::default()
        }
    }
}
impl MotorConfig {
    pub fn standard() -> Self {
        Self {
            map_columns: 1,
            tile_width: L(32.),
            tile_height: L(32.),
            blocking: vec![1],
            body_width: L(20.),
            body_height: L(26.),
            speed: L(160.),
            gravity: L(900.),
            jump_speed: L(340.),
            jump_cut_factor: 1.,
            max_fall_speed: L(960.),
            drop_speed: L(88.),
            climb_speed: L(110.),
            wall_jump_lock_seconds: 0.12,
            ..Default::default()
        }
    }
    pub fn motor<'a>(&'a self, cells: TileCells<'a>) -> Motor<'a> {
        Motor {
            c: self,
            cells,
            half: v(self.body_width.0 / 2., self.body_height.0 / 2.),
        }
    }
}
pub struct Motor<'a> {
    c: &'a MotorConfig,
    cells: TileCells<'a>,
    half: V,
}

pub fn release(mut s: MotorState, factor: f64) -> MotorState {
    if (0.0..1.).contains(&factor) {
        let intrinsic = s.velocity.y.0 - s.departure_velocity.y.0;
        if s.pending_jump_age >= 0. {
            if s.pending_jump_factor == 1. {
                s.pending_jump_factor = factor;
            }
        } else if s.jump_release_open && intrinsic < 0. {
            s.jump_release_open = false;
            s.velocity.y = L(intrinsic * factor + s.departure_velocity.y.0);
        }
    }
    s
}

impl Motor<'_> {
    fn terrain(&self, row: Option<i64>) -> TileTerrain<'_> {
        let c = self.c;
        TileTerrain {
            surfaces: TileSurfaces {
                blocking: TileCells::Slice(&c.blocking),
                one_way: TileCells::Slice(if row.is_some() { &c.one_way } else { &[] }),
                ignored_platform_row: row.unwrap_or(-1),
            },
            rise_right: TileCells::Slice(&c.rise_right),
            rise_left: TileCells::Slice(&c.rise_left),
        }
    }
    fn contact(&self, at: P, dir: V, row: Option<i64>) -> i64 {
        crate::tile_terrain_contact_cell(
            self.cells,
            self.c.map_columns,
            [self.c.tile_width, self.c.tile_height],
            at,
            self.half,
            dir,
            self.terrain(row),
        )
    }
    fn sweep(&self, at: P, motion: V, row: Option<i64>) -> P {
        crate::move_tile_terrain_box(
            self.cells,
            self.c.map_columns,
            [self.c.tile_width, self.c.tile_height],
            at,
            self.half,
            motion,
            self.terrain(row),
        )
    }
    fn surface(&self, s: &MotorState) -> i64 {
        self.contact(s.position, v(0., 1.), Some(s.ignored_platform_row))
    }
    pub fn floor(&self, s: &MotorState) -> i64 {
        if !s.climbing_ladder.is_empty() {
            -1
        } else if s.velocity.y.0 < 0. {
            self.contact(s.position, v(0., 1.), None)
        } else {
            self.surface(s)
        }
    }
    pub fn grounded(&self, s: &MotorState) -> bool {
        !s.supporting_platform.is_empty() || self.floor(s) >= 0
    }
    fn wall(&self, s: &MotorState, x: f64) -> i64 {
        let side = if x < 0. || x == 0. && s.wall_side < 0 {
            -1
        } else {
            1
        };
        [side, -side]
            .into_iter()
            .find(|&a| self.contact(s.position, v(a as f64, 0.), None) >= 0)
            .unwrap_or(0)
    }
    fn spans(&self, p: P, left: f64, width: f64) -> bool {
        positive(width) && p.x.0 + self.half.x.0 > left && p.x.0 - self.half.x.0 < left + width
    }
    fn rests(&self, p: P, top: P, w: f64) -> bool {
        self.spans(p, top.x.0, w) && (p.y.0 + self.half.y.0 - top.y.0).abs() <= EPS
    }
    fn platform(&self, id: &str) -> Option<&PlatformTop2D> {
        if id.is_empty() {
            None
        } else {
            self.c.moving_platforms.iter().find(|r| r.id == id)
        }
    }
    fn ladder(&self, id: &str) -> Option<&LadderRegion2D> {
        if id.is_empty() {
            None
        } else {
            self.c.ladders.iter().find(|r| r.id == id)
        }
    }
    fn touches(&self, r: &LadderRegion2D, p: P) -> bool {
        let x = r.origin.x.0 + r.width.0;
        let y = r.origin.y.0 + r.height.0;
        let feet = p.y.0 + self.half.y.0;
        !r.id.is_empty()
            && r.width.0 > 0.
            && r.height.0 > 0.
            && x.is_finite()
            && y.is_finite()
            && p.x.0 >= r.origin.x.0
            && p.x.0 < x
            && feet >= r.origin.y.0 - EPS
            && feet <= y + EPS
    }
    fn landing(
        &self,
        s: &MotorState,
        from: P,
        to: P,
        carried: &str,
        leaving: &str,
    ) -> Option<&PlatformTop2D> {
        let mut best = None;
        for top in &self.c.moving_platforms {
            if top.id.is_empty()
                || top.id == s.ignored_platform
                || top.id == leaving
                || !self.spans(to, top.position.x.0, top.width.0)
            {
                continue;
            }
            let start = if top.id == carried {
                top.position
            } else {
                top.previous
            };
            let a = from.y.0 + self.half.y.0 - start.y.0;
            let b = to.y.0 + self.half.y.0 - top.position.y.0;
            let t = if b > a {
                (-a / (b - a)).clamp(0., 1.)
            } else {
                1.
            };
            if a <= EPS
                && b >= -EPS
                && (b > a || a.abs() <= EPS && b.abs() <= EPS)
                && self.spans(
                    to,
                    start.x.0 + (top.position.x.0 - start.x.0) * t,
                    top.width.0,
                )
                && best.is_none_or(|old: &PlatformTop2D| top.position.y.0 < old.position.y.0)
            {
                best = Some(top)
            }
        }
        best
    }
    pub fn drop_through(&self, s: &mut MotorState) -> bool {
        if !self.grounded(s) || self.contact(s.position, v(0., 1.), None) >= 0 {
            return false;
        }
        let c = self.c;
        let mut drift = 0.;
        if s.supporting_platform.is_empty() {
            let Some(row) = self.floor(s).checked_div(c.map_columns) else {
                return false;
            };
            s.ignored_platform_row = row;
        } else {
            if c.inherit_platform_velocity {
                drift = s.platform_velocity.x.0;
            }
            s.ignored_platform = std::mem::take(&mut s.supporting_platform);
        }
        let fall = if c.drop_speed.0.is_finite() {
            c.drop_speed.0.max(0.)
        } else {
            88.
        };
        s.velocity = v(s.velocity.x.0 + drift, s.velocity.y.0.max(fall));
        s.platform_velocity = V::default();
        s.departure_velocity = v(drift, 0.);
        clear_contact(s);
        true
    }
    fn climb(&self, s: &mut MotorState, region: &LadderRegion2D, axis: f64, dt: f64) {
        let before = s.position;
        let top = region.origin.y.0 - self.half.y.0;
        let bottom = top + region.height.0;
        let goal = (before.y.0 + axis * self.c.climb_speed.0 * dt)
            .max(top)
            .min(bottom);
        let next = self.sweep(before, v(0., goal - before.y.0), None);
        s.position = next;
        s.climbing_ladder.clone_from(&region.id);
        s.supporting_platform.clear();
        s.platform_velocity = V::default();
        s.departure_velocity = V::default();
        clear_contact(s);
        s.ignored_platform_row = -1;
        s.ignored_platform.clear();
        s.hit_wall = false;
        s.hit_ceiling = axis < 0. && next.y.0 > goal + EPS;
        if (axis < 0. && (next.y.0 - top).abs() <= EPS
            || axis > 0. && (next.y.0 - bottom).abs() <= EPS)
            && self.surface(s) >= 0
        {
            s.climbing_ladder.clear();
            s.ground_age = 0.;
        }
        s.velocity = v(
            0.,
            if s.climbing_ladder.is_empty() {
                0.
            } else {
                (next.y.0 - before.y.0) / dt
            },
        );
    }
    pub fn advance(&self, mut s: MotorState, input: MotorInput) -> MotorFrame {
        let MotorInput {
            seconds: dt,
            horizontal: x,
            vertical: y,
            jump,
            jump_released,
        } = input;
        let c = self.c;
        if !positive(dt) || !x.is_finite() || !y.is_finite() {
            return MotorFrame {
                state: s,
                ..Default::default()
            };
        }
        s.carried_motion = V::default();
        if jump_released && !jump {
            s = release(s, c.jump_cut_factor);
        }
        if y == 0.
            || !self
                .ladder(&s.ignored_ladder)
                .is_some_and(|r| self.touches(r, s.position))
        {
            s.ignored_ladder.clear();
        }
        let active = self
            .ladder(&s.climbing_ladder)
            .filter(|r| self.touches(r, s.position));
        let ladder_jump = active.is_some() && jump && positive(c.jump_speed.0);
        let region = active.or_else(|| {
            if y == 0. || jump {
                return None;
            }
            let feet = s.position.y.0 + self.half.y.0;
            c.ladders.iter().find(|r| {
                r.id != s.ignored_ladder
                    && self.touches(r, s.position)
                    && (y < 0. && feet > r.origin.y.0 + EPS
                        || y > 0. && feet < r.origin.y.0 + r.height.0 - EPS)
            })
        });
        if let Some(r) = region
            && !ladder_jump
            && (y != 0. || x == 0.)
            && positive(c.climb_speed.0)
        {
            self.climb(&mut s, r, y.clamp(-1., 1.), dt);
            return MotorFrame {
                state: s,
                ..Default::default()
            };
        }
        if !s.climbing_ladder.is_empty() {
            s.velocity = V::default();
            s.climbing_ladder.clear();
        }
        if ladder_jump && let Some(r) = active {
            s.ignored_ladder.clone_from(&r.id);
        }
        let factor = if jump && jump_released && (0.0..1.).contains(&c.jump_cut_factor) {
            c.jump_cut_factor
        } else {
            1.
        };
        self.walk(s, dt, x, jump, ladder_jump, factor)
    }

    fn walk(
        &self,
        mut s: MotorState,
        dt: f64,
        x: f64,
        jump: bool,
        ladder: bool,
        factor: f64,
    ) -> MotorFrame {
        let c = self.c;
        let before = s.position;
        let support = self.platform(&s.supporting_platform);
        let riding = support.filter(|t| {
            (t.previous == s.supported_at || t.position == s.supported_at)
                && self.rests(before, s.supported_at, t.width.0)
        });
        let grounded = riding.is_some() || self.floor(&s) >= 0;
        let grace =
            positive(c.coyote_seconds) && s.ground_age >= 0. && s.ground_age <= c.coyote_seconds;
        let valid = positive(c.jump_speed.0);
        let walls = positive(c.wall_slide_speed.0) || positive(c.wall_jump_speed.0);
        let side = if walls && !grounded && !ladder {
            self.wall(&s, x)
        } else {
            0
        };
        let locked = !grounded && !ladder && positive(c.wall_jump_speed.0) && s.wall_lock > 0.;
        let kick = valid
            && positive(c.wall_jump_speed.0)
            && !locked
            && side != 0
            && (jump || s.pending_jump_age >= 0.);
        let regular = valid
            && (ladder
                || kick
                || jump && (grounded || grace)
                || grounded && s.pending_jump_age >= 0.);
        let air = valid
            && jump
            && !regular
            && c.air_jump_speed.0 >= 0.
            && c.air_jump_speed.0.is_finite()
            && c.air_jumps > s.air_jumps_used;
        let jumping = regular || air;
        let launch = if jump || ladder {
            factor
        } else {
            s.pending_jump_factor
        };
        if jumping || !valid {
            s.pending_jump_age = -1.;
        } else if jump && positive(c.jump_buffer_seconds) {
            s.pending_jump_window = c.jump_buffer_seconds;
            s.pending_jump_age = 0.;
            s.pending_jump_factor = factor;
        }
        if s.pending_jump_age >= 0. {
            s.pending_jump_age += dt;
            if s.pending_jump_age > s.pending_jump_window {
                s.pending_jump_age = -1.;
            }
        }
        let row = Some(s.ignored_platform_row);
        let carrying = riding.filter(|_| !jumping);
        let carry = carrying.map_or(V::default(), |t| {
            v(
                t.position.x.0 - s.supported_at.x.0,
                t.position.y.0 - s.supported_at.y.0,
            )
        });
        let from = if carrying.is_some() {
            self.sweep(before, carry, row)
        } else {
            before
        };
        let (dx, dy) = (from.x.0 - before.x.0, from.y.0 - before.y.0);
        if carrying.is_some() && dx.is_finite() && dy.is_finite() {
            s.carried_motion = v(dx, dy);
        }
        let applied = if carrying.is_some() && (dx / dt).is_finite() && (dy / dt).is_finite() {
            v(dx / dt, (dy / dt).min(0.))
        } else {
            V::default()
        };
        let inherited = if !c.inherit_platform_velocity || kick {
            V::default()
        } else if jumping && riding.is_some() {
            s.platform_velocity
        } else {
            s.departure_velocity
        };
        let left = if kick {
            -(side as f64) * c.wall_jump_speed.0
        } else if locked {
            s.wall_kick.0
        } else {
            x.clamp(-1., 1.) * c.speed.0.max(0.)
        };
        let vx = left + inherited.x.0;
        let takeoff = if air && c.air_jump_speed.0 > 0. {
            c.air_jump_speed.0
        } else {
            c.jump_speed.0
        };
        let fall = if jumping {
            -takeoff * launch + inherited.y.0
        } else {
            (s.velocity.y.0 - s.departure_velocity.y.0 + inherited.y.0 + c.gravity.0.max(0.) * dt)
                .min(c.max_fall_speed.0.max(0.))
        };
        let vy = if positive(c.wall_slide_speed.0) && !locked && side as f64 * x > 0. && fall > 0. {
            fall.min(c.wall_slide_speed.0)
        } else {
            fall
        };
        let motion = v(vx * dt, vy * dt);
        let mut swept = self.sweep(from, motion, row);
        if grounded
            && !jumping
            && vy >= 0.
            && vx != 0.
            && positive(c.step_height.0)
            && (swept.x.0 - from.x.0 - motion.x.0).abs() > EPS
        {
            let raised = self.sweep(from, v(0., -c.step_height.0), row);
            let across = self.sweep(raised, v(motion.x.0, 0.), row);
            let candidate = self.sweep(
                across,
                v(0., (from.y.0 - across.y.0 + motion.y.0).max(0.)),
                row,
            );
            if (across.x.0 - from.x.0 - motion.x.0).abs() <= EPS
                && candidate.y.0 < from.y.0 - EPS
                && self.contact(candidate, v(0., 1.), None) >= 0
            {
                swept = candidate;
            }
        }
        let landing = self.landing(
            &s,
            from,
            swept,
            carrying.map_or("", |t| &t.id),
            support.filter(|_| jumping).map_or("", |t| &t.id),
        );
        let target = landing.map_or(0., |t| t.position.y.0 - self.half.y.0);
        let next = if landing.is_some() {
            self.sweep(swept, v(0., target - swept.y.0), row)
        } else {
            swept
        };
        let wall = (dx - carry.x.0).abs() > EPS
            || vx != 0.
                && ((swept.x.0 - from.x.0 - motion.x.0).abs() > EPS
                    || self.contact(swept, v(vx.signum(), 0.), None) >= 0);
        let ceiling = carry.y.0 < 0. && (dy - carry.y.0).abs() > EPS
            || vy < 0.
                && ((swept.y.0 - from.y.0 - motion.y.0).abs() > EPS
                    || self.contact(swept, v(0., -1.), None) >= 0)
            || landing.is_some() && next.y.0 > target + EPS;
        s.position = next;
        let mut floor = self.surface(&s);
        let landed = landing.filter(|t| floor < 0 && self.rests(next, t.position, t.width.0));
        s.supporting_platform.clear();
        if let Some(t) = landed {
            s.supported_at = t.position;
            s.supporting_platform.clone_from(&t.id);
        }
        s.platform_velocity = if landed.is_some_and(|t| support.is_some_and(|p| t.id == p.id)) {
            applied
        } else {
            V::default()
        };
        if s.ignored_platform_row >= 0
            && (floor >= 0 || next.y.0 > c.tile_height.0 * s.ignored_platform_row as f64)
        {
            s.ignored_platform_row = -1;
            floor = self.surface(&s);
        }
        if self
            .platform(&s.ignored_platform)
            .is_none_or(|p| next.y.0 > p.position.y.0)
            || floor >= 0
            || landed.is_some()
        {
            s.ignored_platform.clear();
        }
        s.hit_wall = wall;
        s.hit_ceiling = ceiling;
        let after = landed.is_some() || vy >= 0. && floor >= 0;
        if air {
            s.air_jumps_used += 1;
            s.air_jump_count = s.air_jump_count.saturating_add(1);
        }
        if after {
            s.air_jumps_used = 0;
        }
        let depart = if !c.inherit_platform_velocity || after {
            V::default()
        } else if carrying.is_some() {
            applied
        } else {
            inherited
        };
        s.departure_velocity = v(
            if wall { 0. } else { depart.x.0 },
            if ceiling { 0. } else { depart.y.0 },
        );
        s.velocity = v(
            if wall {
                0.
            } else {
                left + s.departure_velocity.x.0
            },
            if ceiling || after {
                0.
            } else {
                vy - inherited.y.0 + s.departure_velocity.y.0
            },
        );
        s.jump_release_open = !ceiling
            && !after
            && vy - inherited.y.0 < 0.
            && if jumping {
                launch == 1.
            } else {
                s.jump_release_open
            };
        if kick {
            s.wall_kick = L(left);
            s.wall_lock = if c.wall_jump_lock_seconds.is_finite() {
                c.wall_jump_lock_seconds
            } else {
                0.
            };
        }
        s.wall_lock = if after || wall || !(locked || kick) {
            0.
        } else {
            (s.wall_lock - dt).max(0.)
        };
        s.wall_side = if walls && !after { self.wall(&s, x) } else { 0 };
        s.wall_sliding = positive(c.wall_slide_speed.0)
            && s.wall_lock == 0.
            && s.wall_side as f64 * x > 0.
            && s.velocity.y.0 > 0.;
        if s.velocity.y.0 < 0. {
            floor = self.contact(s.position, v(0., 1.), None);
        }
        let on_floor = landed.is_some() || floor >= 0;
        if jumping {
            s.ground_age = -1.;
            s.jump_count = s.jump_count.saturating_add(1);
        } else if on_floor {
            s.ground_age = 0.;
        } else if grounded {
            s.ground_age = dt;
        } else if s.ground_age >= 0. {
            s.ground_age += dt;
        }
        MotorFrame {
            state: s,
            jumped: jumping,
            air,
            side: if kick { side } else { 0 },
            landed: !jumping && !grounded && (vy > 0. || landed.is_some()) && on_floor,
            cell: floor,
        }
    }
}
fn clear_contact(s: &mut MotorState) {
    s.wall_lock = 0.;
    s.wall_side = 0;
    s.wall_sliding = false;
    s.ground_age = -1.;
    s.pending_jump_age = -1.;
    s.jump_release_open = false;
}

pub fn step(
    config: MotorConfig,
    tiles: VecModel<i64>,
    state: MotorState,
    input: MotorInput,
) -> MotorFrame {
    config.motor(TileCells::Model(&tiles)).advance(state, input)
}
pub fn drop_through(
    config: MotorConfig,
    tiles: VecModel<i64>,
    mut state: MotorState,
) -> MotorState {
    config
        .motor(TileCells::Model(&tiles))
        .drop_through(&mut state);
    state
}

pub(super) fn steer(delta: f64, speed: L, dt: f64) -> f64 {
    if speed.0 > 0. && dt > 0. {
        (delta / (speed.0 * dt)).clamp(-1., 1.)
    } else {
        0.
    }
}
pub fn controls(
    input: TrialInput,
    position: P,
    speed: L,
    climb_speed: L,
    tick: i64,
) -> PlatformInput2D {
    PlatformInput2D {
        horizontal: if input.climb {
            0.
        } else {
            steer(input.goal.x.0 - position.x.0, speed, input.seconds)
        },
        vertical: if input.climb {
            steer(input.goal.y.0 - position.y.0, climb_speed, input.seconds)
        } else {
            0.
        },
        jump: tick == 0 && (input.jump || input.second > 0) || tick > 0 && tick == input.second,
        drop: tick == 0 && input.drop,
    }
}

pub fn trial(mut config: MotorConfig, tiles: VecModel<i64>, input: TrialInput) -> TrialResult {
    let mut result = TrialResult::default();
    if !positive(input.seconds) || !(1..=240).contains(&input.ticks) {
        return result;
    }
    let double = input.second > 0;
    config.air_jumps = i64::from(double);
    config.air_jump_speed = input.air_speed;
    let lift = if double {
        super::platform::jump_lift(input.air_speed, config.gravity, input.seconds).0
    } else {
        0.
    };
    let motor = config.motor(TileCells::Model(&tiles));
    let mut s = MotorState::at(input.start);
    if input.drop && !motor.drop_through(&mut s) {
        return result;
    }
    for tick in 0..input.ticks {
        let before = s.position;
        if tick > 0 && tick <= input.second && motor.grounded(&s) {
            break;
        }
        if tick == input.second {
            result.reached = true;
            if input.goal.y.0 < before.y.0 - lift {
                break;
            }
        }
        let control = controls(
            input.clone(),
            before,
            config.speed,
            config.climb_speed,
            tick,
        );
        s = motor
            .advance(
                s,
                MotorInput {
                    seconds: input.seconds,
                    horizontal: control.horizontal,
                    vertical: control.vertical,
                    jump: control.jump,
                    jump_released: false,
                },
            )
            .state;
        let reached = near(s.position, input.goal);
        if reached && input.climb {
            s.climbing_ladder.clear();
            s.velocity = V::default();
        }
        let low = if double {
            s.velocity.y.0 >= 0.
                && s.position.y.0
                    > input.goal.y.0
                        + if tick < input.second {
                            lift
                        } else {
                            config.body_height.0
                        }
        } else {
            s.position.y.0 > input.start.y.0.max(input.goal.y.0) + config.body_height.0
        };
        let grounded = motor.grounded(&s);
        if reached && grounded {
            if !double || s.jump_count == 2 && s.air_jump_count == 1 {
                result.arrival = tick + 1;
            }
            break;
        }
        if near(s.position, before) && (grounded || input.climb)
            || low
            || !input.jump
                && !double
                && !input.climb
                && !input.drop
                && input.start.y == input.goal.y
                && !grounded
        {
            break;
        }
    }
    result
}

pub fn lift_position(start: P, goal: P, tick: i64, ticks: i64) -> P {
    let t = (tick as f64 / ticks.max(1) as f64).clamp(0., 1.);
    P::new(
        L(start.x.0 + (goal.x.0 - start.x.0) * t),
        L(start.y.0 + (goal.y.0 - start.y.0) * t),
    )
}
pub fn lift_frame(
    trip: PlatformLiftTrip2D,
    goal: P,
    position: P,
    tick: i64,
    speed: L,
    seconds: f64,
) -> PlatformLiftFrame2D {
    let travel = tick.saturating_sub(trip.board_ticks);
    let riding = (0..trip.travel_ticks).contains(&travel);
    let platform = lift_position(
        trip.departure,
        trip.arrival,
        travel.saturating_add(1),
        trip.travel_ticks,
    );
    let target = if travel < 0 {
        trip.departure.x.0 + trip.width.0 / 2.
    } else {
        goal.x.0
    };
    PlatformLiftFrame2D {
        platform,
        riding,
        horizontal: if riding {
            0.
        } else {
            steer(target - position.x.0, speed, seconds)
        },
    }
}
pub fn lift(mut config: MotorConfig, tiles: VecModel<i64>, input: LiftTrial) -> LiftOutcome {
    let mut trip = input.trip;
    let limit = input.ticks;
    let dt = input.seconds;
    if !(1..=240).contains(&limit)
        || !(1..=limit).contains(&trip.travel_ticks)
        || !positive(dt)
        || !positive(trip.width.0)
    {
        return Default::default();
    }
    let cells = TileCells::Model(&tiles);
    let (width, height) = (trip.width.0, config.body_height.0);
    let passenger = |p: P| P::new(L(p.x.0 + width / 2.), L(p.y.0 - height / 2.));
    let drive = |c: &MotorConfig, s: MotorState, x: f64| {
        c.motor(cells)
            .advance(
                s,
                MotorInput {
                    horizontal: x,
                    seconds: dt,
                    ..Default::default()
                },
            )
            .state
    };
    let approach = |c: &MotorConfig, mut actor: MotorState, to: P, id: &str| {
        for t in 1..=limit {
            let before = actor.position;
            actor = drive(c, actor, steer(to.x.0 - before.x.0, c.speed, dt));
            if near(actor.position, to)
                && c.motor(cells).grounded(&actor)
                && actor.supporting_platform == id
            {
                return Some((t, actor));
            }
            if near(actor.position, before) || actor.position.y.0 > to.y.0 + height {
                break;
            }
        }
        None
    };
    let id = "probe-lift";
    config.moving_platforms = vec![PlatformTop2D {
        id: id.into(),
        position: trip.departure,
        previous: trip.departure,
        width: trip.width,
    }];
    let Some((board, mut actor)) = approach(
        &config,
        MotorState::at(input.start),
        passenger(trip.departure),
        id,
    ) else {
        return Default::default();
    };
    trip.board_ticks = board;
    for tick in 0..trip.travel_ticks {
        let frame = lift_frame(
            trip.clone(),
            input.goal,
            actor.position,
            board + tick,
            config.speed,
            dt,
        );
        let top = &mut config.moving_platforms[0];
        top.previous = top.position;
        top.position = frame.platform;
        actor = drive(&config, actor, frame.horizontal);
        if actor.supporting_platform != id || !near(actor.position, passenger(frame.platform)) {
            return Default::default();
        }
    }
    let Some((exit, _)) = approach(&config, actor, input.goal, "") else {
        return Default::default();
    };
    LiftOutcome {
        board,
        total: board + trip.travel_ticks + exit,
    }
}

impl Motor<'_> {
    pub fn can_teleport(&self, input: TeleportPlan) -> bool {
        let TeleportPlan {
            arrival,
            destination,
            velocity,
        } = input;
        let dx = destination.x.0 - arrival.x.0;
        let dy = destination.y.0 - arrival.y.0;
        let free = |center| {
            crate::tile_box_clear(
                self.cells,
                self.c.map_columns,
                [self.c.tile_width, self.c.tile_height],
                center,
                self.half,
                self.terrain(None),
            )
        };
        [dx, dy, velocity.x.0, velocity.y.0]
            .iter()
            .all(|n| n.is_finite())
            && free(arrival)
            && free(destination)
            && near(self.sweep(arrival, v(dx, dy), Some(-1)), destination)
            && !(dy > 0.
                && self.c.moving_platforms.iter().any(|p| {
                    !p.id.is_empty()
                        && self.spans(destination, p.position.x.0, p.width.0)
                        && arrival.y.0 + self.half.y.0 <= p.position.y.0 + EPS
                        && destination.y.0 + self.half.y.0 > p.position.y.0 + EPS
                }))
    }
}
pub fn clear(config: MotorConfig, tiles: VecModel<i64>, input: TeleportPlan) -> bool {
    config.motor(TileCells::Model(&tiles)).can_teleport(input)
}
