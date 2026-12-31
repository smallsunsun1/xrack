use super::*;
use std::sync::Arc;
mod snapshot;
pub use snapshot::Snapshot;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Particle {
    pub data: [V4; LANES],
    /// Emitter index, birth serial, generation depth and bounce count.
    pub tag: [u32; 4],
    /// Live flag, emitted signals, edge latches and number of valid trail samples.
    pub status: [u32; 4],
}
impl Particle {
    pub fn alive(&self) -> bool {
        self.status[0] != 0
    }
    pub fn position(&self) -> V3 {
        xyz(self.data[POS])
    }
    pub fn velocity(&self) -> V3 {
        xyz(self.data[VEL])
    }
    pub fn color(&self) -> V4 {
        self.data[COLOR]
    }
    pub fn diameter(&self) -> f32 {
        self.data[STYLE][0].max(0.)
    }
    pub fn age(&self) -> f32 {
        self.data[POS][3]
    }
    pub fn lifetime(&self) -> f32 {
        self.data[VEL][3]
    }
    pub fn attribute(&self, program: &Compiled, name: &str) -> Option<V4> {
        Some(self.data[program.attribute(name)?])
    }
    pub fn valid(&self) -> bool {
        self.data.iter().flatten().all(|&x| finite(x))
    }
    pub fn words(&self) -> [u32; EVENT_WORDS] {
        let mut a = [0; EVENT_WORDS];
        for (i, v) in self.data.iter().flatten().enumerate() {
            a[i] = v.to_bits();
        }
        a[LANES * 4..LANES * 4 + 4].copy_from_slice(&self.tag);
        a[LANES * 4 + 4..].copy_from_slice(&self.status);
        a
    }
    pub fn from_words(words: &[u32]) -> Option<Self> {
        if words.len() != EVENT_WORDS {
            return None;
        }
        let mut p = Self::default();
        for (i, v) in p.data.iter_mut().flatten().enumerate() {
            *v = f32::from_bits(words[i]);
        }
        p.tag.copy_from_slice(&words[LANES * 4..LANES * 4 + 4]);
        p.status.copy_from_slice(&words[LANES * 4 + 4..]);
        Some(p)
    }
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct TrailPoint {
    pub position: V3,
    pub width: f32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
    pub alive: u32,
    pub born: u32,
    pub collisions: u32,
    pub expired: u32,
    pub events: u32,
    pub lost_events: u32,
    pub rejected: u32,
    pub invalid: u32,
}
impl Statistics {
    /// Combine emitters from one tick. Live counts must not be summed
    /// across time, where the same particle can appear in many samples.
    fn together(items: &[Self]) -> Self {
        let mut totals = [0u32; HEADER_WORDS];
        for item in items {
            for (sum, n) in totals.iter_mut().zip(item.words()) {
                *sum = sum.saturating_add(n);
            }
        }
        Self::from_words(totals)
    }

    pub fn words(self) -> [u32; HEADER_WORDS] {
        [
            self.alive,
            self.born,
            self.collisions,
            self.expired,
            self.events,
            self.lost_events,
            self.rejected,
            self.invalid,
        ]
    }
    pub fn from_words(a: [u32; HEADER_WORDS]) -> Self {
        let [
            alive,
            born,
            collisions,
            expired,
            events,
            lost_events,
            rejected,
            invalid,
        ] = a;
        Self {
            alive,
            born,
            collisions,
            expired,
            events,
            lost_events,
            rejected,
            invalid,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Tick {
    pub index: u64,
    pub events: Vec<Event>,
    pub stats: Statistics,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inspect {
    pub slot: usize,
    pub stage: Option<Stage>,
    pub node: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct Trace {
    pub slot: usize,
    pub stage: Stage,
    pub node: u32,
    pub group: Option<String>,
    pub input: [V4; 3],
    pub result: V4,
    pub state: Particle,
}

pub fn scramble(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^ (x >> 16)
}
pub fn random(seed: u32) -> V4 {
    std::array::from_fn(|i| {
        ((scramble(seed.wrapping_add((i as u32).wrapping_mul(0x9e3779b9))) >> 8) as f32)
            * (1. / 16777216.)
    })
}
/// Curl of a periodic vector potential. The axial components are independent
/// of their own coordinate, so the field has zero divergence.
pub fn curl(p: V4) -> V3 {
    let [x, y, z, t] = p;
    [
        (y + t).cos() - (z - t * 0.7).sin(),
        (z + t * 0.7).cos() - (x - t * 0.3).sin(),
        (x + t * 0.3).cos() - (y - t).sin(),
    ]
}

pub(crate) fn curve(keys: &[Key], t: f32) -> V4 {
    let i = keys.partition_point(|k| k.time <= t);
    if i == 0 {
        return keys[0].value;
    }
    if i >= keys.len() {
        return keys[i - 1].value;
    }
    let (a, b) = (keys[i - 1], keys[i]);
    a.between(b, t)
}

struct Context<'a> {
    program: &'a Compiled,
    fields: &'a [(String, VectorField)],
    uniforms: &'a [V4],
    data: &'a BTreeMap<usize, DataGrid>,
    tick: u64,
    inspect: Option<Inspect>,
    trace: &'a mut Vec<Trace>,
    scratch: [V4; MAX_NODES],
}
impl Context<'_> {
    fn evaluate(&mut self, slot: usize, p: &mut Particle, stage: Stage) -> bool {
        let program = self.program;
        let emitter = p.tag[0] as usize;
        let code = &program.emitters[emitter].stages[stage as usize];
        let age = p.age();
        let time = [
            (age / p.lifetime().max(1e-6)).clamp(0., 1.),
            age,
            program.step(),
            self.tick as f32 * program.step(),
        ];
        let mut kill = false;
        for (i, node) in code.operations.iter().enumerate() {
            let resolve = |input| match input {
                Operand::Constant(x) => x,
                Operand::Uniform(id) => self.uniforms[id],
                Operand::Lane(id) => p.data[id],
                Operand::Temp(id) => self.scratch[id],
                Operand::Time => time,
                Operand::Random(salt) => {
                    random(p.tag[1] ^ program.seed ^ p.tag[0].wrapping_mul(0x85ebca6b) ^ salt)
                }
            };
            let [a, b, c] = node.input.map(resolve);
            let binary = |f: fn(f32, f32) -> f32| std::array::from_fn(|k| f(a[k], b[k]));
            use Operation as O;
            let v = match &node.op {
                O::Lookup(_) => self
                    .data
                    .get(&node.address)
                    .map_or_else(|| program.tables[node.address].sample(a), |g| g.sample(a)),
                O::Kernel { .. } => {
                    program.kernels[node.address].compute(|i| resolve(node.kernel_args[i]))
                }
                O::Pass => a,
                O::Add => binary(|x, y| x + y),
                O::Subtract => binary(|x, y| x - y),
                O::Multiply => binary(|x, y| x * y),
                O::Min => binary(f32::min),
                O::Max => binary(f32::max),
                O::Dot => [dot(xyz(a), xyz(b)); 4],
                O::Cross => v4(cross(xyz(a), xyz(b)), 0.),
                O::Normalize => v4(unit(xyz(a)), a[3]),
                O::Sin => a.map(f32::sin),
                O::Cos => a.map(f32::cos),
                O::Abs => a.map(f32::abs),
                O::Saturate => a.map(|v| v.clamp(0., 1.)),
                O::Mix => std::array::from_fn(|k| a[k] + (b[k] - a[k]) * c[k]),
                O::Greater => binary(|x, y| if x > y { 1. } else { 0. }),
                O::Select => std::array::from_fn(|k| if a[k] > 0. { b[k] } else { c[k] }),
                O::Curve(keys) => curve(keys, a[0]),
                O::Field(_) => v4(self.fields[node.address].1.sample(xyz(a)), 0.),
                O::Curl => v4(curl(a), 0.),
                O::Swizzle(idx) => idx.map(|k| a[k as usize]),
                O::Store(_) => {
                    p.data[node.address] = a;
                    a
                }
                O::Signal(_) => {
                    let bit = node.address as u32;
                    if a[0] > 0. {
                        if p.status[2] & bit == 0 {
                            p.status[1] |= bit
                        }
                        p.status[2] |= bit;
                    } else {
                        p.status[2] &= !bit
                    }
                    a
                }
                O::Kill => {
                    kill |= a[0] > 0.;
                    a
                }
                O::Call { .. } | O::Include(_) => unreachable!("groups were inlined"),
            };
            self.scratch[i] = v;
            if self.inspect.is_some_and(|query| {
                query.slot == slot
                    && query.stage.is_none_or(|s| s == stage)
                    && query.node.is_none_or(|id| id == node.id)
            }) {
                self.trace.push(Trace {
                    slot,
                    stage,
                    node: node.id,
                    group: node.group.clone(),
                    input: [a, b, c],
                    result: v,
                    state: *p,
                });
            }
            if !v.into_iter().all(finite) {
                p.status = [0; 4];
                return true;
            }
        }
        kill
    }
}

impl CompiledEmitter {
    pub fn births(&self, tick: u64, hz: u32) -> u32 {
        let Some(t) = tick.checked_sub(self.layer.delay as u64) else {
            return 0;
        };
        if self.layer.duration.is_some_and(|n| t >= u64::from(n)) {
            return 0;
        }
        let t = (t % u64::from(hz)) as u32;
        let rate = self.layer.rate;
        let burst = if tick == self.layer.delay as u64 {
            self.layer.burst
        } else {
            0
        };
        (t + 1) * rate / hz - t * rate / hz + burst
    }
}

fn launch(
    program: &Compiled,
    emitter: usize,
    serial: u32,
    source: Option<(&Event, &compile::Route)>,
) -> Particle {
    let layer = &program.emitters[emitter].layer;
    let mut p = Particle::default();
    let seed = serial ^ program.seed ^ (emitter as u32).wrapping_mul(0x85ebca6b);
    let noise = random(seed);
    let mut velocity =
        std::array::from_fn(|k| layer.velocity[k] + layer.spread[k] * (noise[k] * 2. - 1.));
    let mut pos = layer.position;
    let mut color = layer.color;
    if let Some((event, link)) = source {
        let parent = &event.particle;
        pos = add(
            pos,
            if link.mask == IMPACT {
                xyz(parent.data[CONTACT])
            } else {
                parent.position()
            },
        );
        velocity = add(
            velocity,
            add(
                scale(parent.velocity(), link.velocity),
                scale(xyz(parent.data[HIT]), link.normal_speed),
            ),
        );
        if link.tint {
            for (i, c) in color.iter_mut().enumerate() {
                *c *= parent.data[COLOR][i];
            }
        }
        for i in 0..CUSTOM {
            if link.inherit & (1 << i) != 0 {
                p.data[EXTRA + i] = parent.data[EXTRA + i]
            }
        }
        p.data[HIT] = parent.data[HIT];
        p.data[CONTACT] = parent.data[CONTACT];
        p.tag[2] = parent.tag[2] + 1;
    }
    p.data[POS] = v4(pos, 0.);
    p.data[PREVIOUS] = p.data[POS];
    p.data[VEL] = v4(velocity, layer.lifetime);
    p.data[COLOR] = color;
    p.data[STYLE] = [layer.size, 0., 0., 0.];
    p.tag[0] = emitter as u32;
    p.tag[1] = serial;
    p.status = [2, SPAWN, 0, 0];
    p
}

fn move_particle(p: &mut Particle, layer: &Layer, scene: &Scene, dt: f32, space: Space) {
    let mut velocity = add(p.velocity(), scale(layer.gravity, dt));
    let mut position = p.position();
    if space == Space::Canvas {
        velocity[2] = 0.;
        position[2] = 0.;
    }
    if let Some(response) = layer.collision {
        let mut remaining = dt;
        for _ in 0..4 {
            let delta = scale(velocity, remaining);
            let Some((t, n, push)) = scene.cast(position, delta, response.radius) else {
                position = add(position, delta);
                break;
            };
            position = add(add(position, scale(delta, t)), scale(n, push));
            let incoming = dot(velocity, n).min(0.);
            let bounce = if p.tag[3] < response.bounces {
                response.restitution
            } else {
                0.
            };
            velocity = add(
                scale(sub(velocity, scale(n, incoming)), 1. - response.friction),
                scale(n, -incoming * bounce),
            );
            if space == Space::Canvas {
                position[2] = 0.;
                velocity[2] = 0.;
            }
            p.tag[3] = p.tag[3].saturating_add(1);
            p.data[HIT] = v4(n, -incoming);
            p.data[CONTACT] = v4(sub(position, scale(n, response.radius)), 1.);
            p.status[1] |= IMPACT;
            remaining *= 1. - t;
            if response.kill || remaining <= 1e-7 || dot(velocity, velocity) < 1e-12 {
                break;
            }
        }
    } else {
        position = add(position, scale(velocity, dt))
    }
    p.data[POS] = v4(position, p.age() + dt);
    p.data[VEL] = v4(velocity, p.lifetime());
}

/// Live state with deterministic, fixed-step replay. All event routing reads
/// the last committed tick, so a cyclic system cannot recurse within a step.
pub struct Instance {
    program: Arc<Compiled>,
    state: Vec<Particle>,
    trails: Vec<TrailPoint>,
    sequence: Vec<u32>,
    admissions: Vec<u32>,
    pending: Vec<Event>,
    external: Vec<Event>,
    uniforms: Vec<V4>,
    data: BTreeMap<usize, DataGrid>,
    scene: Scene,
    flow: Option<Flow>,
    fields: Vec<(String, VectorField)>,
    cursor: u64,
    carry: f64,
    backlog: u64,
    pub inspect: Option<Inspect>,
    trace: Vec<Trace>,
    stats: Statistics,
    by_emitter: Vec<Statistics>,
}
impl Instance {
    pub fn new(program: Arc<Compiled>) -> Self {
        Self {
            state: vec![Particle::default(); program.count as usize],
            trails: vec![TrailPoint::default(); program.trail_points],
            sequence: vec![0; program.emitters.len()],
            admissions: program.admissions(program.count),
            pending: vec![],
            external: vec![],
            trace: vec![],
            stats: Statistics::default(),
            by_emitter: vec![Statistics::default(); program.emitters.len()],
            uniforms: program.uniforms(),
            data: BTreeMap::new(),
            scene: program.scene.clone(),
            flow: program
                .flow
                .as_ref()
                .map(|plan| Flow::new(plan, &program.scene)),
            fields: program.fields.clone(),
            cursor: 0,
            carry: 0.,
            backlog: 0,
            inspect: None,
            program,
        }
    }
    pub fn program(&self) -> &Arc<Compiled> {
        &self.program
    }
    pub fn tick(&self) -> u64 {
        self.cursor
    }
    pub fn stats(&self) -> Statistics {
        self.stats
    }
    /// Exact counters for the latest committed tick, in compiled emitter order.
    pub fn emitter_stats(&self) -> &[Statistics] {
        &self.by_emitter
    }
    pub fn particles(&self) -> &[Particle] {
        &self.state
    }
    pub fn traces(&self) -> &[Trace] {
        &self.trace
    }
    pub fn events(&self) -> &[Event] {
        &self.pending
    }

    pub fn write_data(&mut self, write: &DataWrite) -> Result<(), String> {
        let (index, layout) = self.program.grid(&write.name)?;
        write.validate(layout)?;
        write.apply(self.data.entry(index).or_insert_with(|| layout.clone()))
    }
    pub fn pull(
        &mut self,
        name: &str,
        source: &mut (impl DataInterface + ?Sized),
    ) -> Result<(), String> {
        let write = self.program.read_data(name, self.cursor, source)?;
        self.write_data(&write)
    }
    pub fn data_overrides(&self) -> &BTreeMap<usize, DataGrid> {
        &self.data
    }
    pub fn sample_data(&self, name: &str, coords: V4) -> Result<V4, String> {
        let (index, default) = self.program.grid(name)?;
        Ok(self.data.get(&index).unwrap_or(default).sample(coords))
    }
    pub fn parameter(&mut self, name: &str, value: V4) -> Result<(), String> {
        self.program.check_parameter(name, value)?;
        let i = self
            .program
            .parameter(name)
            .ok_or_else(|| format!("Unknown parameter '{name}'"))?;
        self.uniforms[i] = value;
        Ok(())
    }
    pub fn scene(&mut self, scene: Scene) -> Result<(), String> {
        self.scene = Scene::new(scene.shapes)?;
        if let (Some(plan), Some(flow)) = (&self.program.flow, &mut self.flow) {
            flow.scene(plan, &self.scene);
        }
        Ok(())
    }
    pub fn field(&mut self, name: &str, field: VectorField) -> Result<(), String> {
        field.validate()?;
        let f = self
            .fields
            .iter_mut()
            .find(|(n, _)| n == name)
            .ok_or_else(|| format!("Unknown field '{name}'"))?;
        f.1 = field;
        Ok(())
    }
    pub fn feed(&mut self, event: Event) -> bool {
        if event.particle.tag[0] != u32::MAX
            || !event.valid(&self.program)
            || self.external.len() >= self.program.event_capacity as usize
        {
            return false;
        }
        self.external.push(event);
        true
    }
    pub fn admit(&mut self, slots: u32) {
        self.admissions = self.program.admissions(slots);
    }
    pub fn admitted(&self) -> u32 {
        self.admissions.iter().sum()
    }
    pub fn flow(&self) -> Option<&Flow> {
        self.flow.as_ref()
    }
    pub fn inject(&mut self, source: Injection) -> Result<(), String> {
        self.flow
            .as_mut()
            .ok_or("This effect has no fluid grid")?
            .inject(source)
    }
    /// Start a new empty pool at a global time. Scheduled bursts before
    /// this time stay expired. Use restore for an exact simulation history.
    pub fn restart_at(&mut self, tick: u32) {
        self.reset();
        self.cursor = u64::from(tick);
    }
    pub fn reset(&mut self) {
        if let Some(flow) = &mut self.flow {
            flow.reset();
        }
        self.cursor = 0;
        self.carry = 0.;
        self.backlog = 0;
        self.sequence.fill(0);
        self.data.clear();
        self.trace.clear();
        self.stats = Statistics::default();
        self.by_emitter.fill(Statistics::default());
        self.state.fill(Particle::default());
        self.trails.fill(TrailPoint::default());
        self.external.clear();
        self.pending.clear();
    }
    pub fn trail(&self, slot: usize) -> Vec<TrailPoint> {
        let Some(p) = self.state.get(slot).filter(|p| p.alive()) else {
            return Vec::new();
        };
        let emitter = &self.program.emitters[p.tag[0] as usize];
        let len = emitter.trail_count;
        let base = emitter.trail_base + (slot - emitter.start as usize) * len;
        (0..p.status[3] as usize)
            .rev()
            .map(|i| self.trails[base + ((self.cursor - 1 - i as u64) % len as u64) as usize])
            .collect()
    }
    /// Replay a closed effect from the beginning if the requested time is earlier.
    /// For externally driven effects feed the corresponding inputs at each step.
    pub fn seek(&mut self, tick: u64, max_steps: u64) -> Result<(), String> {
        let count = tick.checked_sub(self.cursor).unwrap_or(tick);
        check(count <= max_steps, "Seek exceeds step budget")?;
        if tick < self.cursor {
            self.reset()
        }
        while self.cursor < tick {
            self.step();
        }
        Ok(())
    }
    /// Outstanding fixed steps, excluding the fractional time accumulator.
    pub fn backlog(&self) -> u64 {
        self.backlog
    }

    pub(super) fn accrue(&mut self, seconds: f64) -> Result<(), String> {
        check(
            seconds.is_finite() && (0.0..=60.).contains(&seconds),
            "Invalid elapsed time",
        )?;
        self.carry += seconds * f64::from(self.program.frequency);
        let full = (self.carry + 1e-9).floor() as u64;
        self.carry = (self.carry - full as f64).max(0.);
        self.backlog = self.backlog.saturating_add(full);
        Ok(())
    }
    /// Time before the frame end at which the next fixed step completes.
    /// Quantize only for ordering coincident boundaries of different clocks.
    pub(super) fn deadline(&self) -> Option<i64> {
        let preceding = self.backlog.checked_sub(1)?;
        Some(
            (-1e9 * (preceding as f64 + self.carry) / f64::from(self.program.frequency)).round()
                as i64,
        )
    }
    pub(super) fn commit_due(&mut self) -> Tick {
        self.backlog -= 1;
        let index = self.cursor;
        self.step();
        Tick {
            index,
            events: self.pending.clone(),
            stats: self.stats,
        }
    }
    pub fn advance(&mut self, seconds: f64) -> Result<Vec<Tick>, String> {
        self.accrue(seconds)?;
        let n = self.backlog.min(u64::from(MAX_STEPS_PER_FRAME));
        Ok((0..n).map(|_| self.commit_due()).collect())
    }
    pub fn step(&mut self) -> Statistics {
        self.trace.clear();
        self.by_emitter.fill(Statistics::default());
        let program = &self.program;
        let mut context = Context {
            program,
            uniforms: &self.uniforms,
            data: &self.data,
            fields: &self.fields,
            tick: self.cursor,
            inspect: self.inspect,
            trace: &mut self.trace,
            scratch: [[0.; 4]; MAX_NODES],
        };
        for (i, emitter) in program.emitters.iter().enumerate() {
            if emitter.count == 0 {
                continue;
            }
            let slots = &mut self.state
                [emitter.start as usize..(emitter.start + self.admissions[i]) as usize];
            let mut first = 0;
            let serial = &mut self.sequence[i];
            let stats = &mut self.by_emitter[i];
            let mut birth = |amount: u32, source: Option<(&Event, &compile::Route)>| {
                let mut remaining = amount;
                while remaining != 0 && first < slots.len() {
                    let local = first;
                    first += 1;
                    if slots[local].alive() {
                        continue;
                    }
                    *serial = serial.wrapping_add(1);
                    slots[local] = launch(program, i, *serial, source);
                    remaining -= 1;
                }
                stats.rejected = stats.rejected.saturating_add(remaining);
            };
            birth(emitter.births(self.cursor, program.frequency), None);
            for route in &emitter.links {
                let events = if route.from.is_none() {
                    &self.external
                } else {
                    &self.pending
                };
                for ev in events {
                    if ev.matches(route.from, route.mask) && ev.particle.tag[2] < MAX_DEPTH {
                        birth(route.count, Some((ev, route)))
                    }
                }
            }
        }
        self.external.clear();
        self.pending.clear();
        for (slot, p) in self.state.iter_mut().enumerate() {
            if !p.alive() {
                p.status = [0; 4];
                continue;
            }
            let emitter = &program.emitters[p.tag[0] as usize];
            let stats = &mut self.by_emitter[p.tag[0] as usize];
            let birth = p.status[0] == 2;
            p.status[0] = 1;
            let mut kill = false;
            if birth {
                stats.born += 1;
                kill = context.evaluate(slot, p, Stage::Spawn);
            } else {
                p.status[1] = 0;
            }
            p.data[PREVIOUS] = p.data[POS];
            if !kill {
                kill = context.evaluate(slot, p, Stage::Update);
            }
            if !kill {
                move_particle(
                    p,
                    &emitter.layer,
                    &self.scene,
                    program.step(),
                    program.space,
                );
                if p.status[1] & IMPACT != 0 {
                    stats.collisions += 1;
                    kill = context.evaluate(slot, p, Stage::Impact)
                        || emitter.layer.collision.is_some_and(|c| c.kill);
                }
            }
            if !p.alive() || !p.valid() {
                p.status = [0; 4];
                stats.invalid += 1;
                continue;
            }
            if kill || p.age() + 1e-6 >= p.lifetime() {
                context.evaluate(slot, p, Stage::Death);
                if !p.alive() || !p.valid() {
                    p.status = [0; 4];
                    stats.invalid += 1;
                    continue;
                }
                stats.expired += 1;
                p.status[1] |= EXPIRE;
                p.status[0] = 0;
            } else {
                stats.alive += 1;
                let n = emitter.trail_count;
                if n > 0 {
                    let base = emitter.trail_base + (slot - emitter.start as usize) * n;
                    self.trails[base + (self.cursor % n as u64) as usize] = TrailPoint {
                        position: p.position(),
                        width: p.diameter(),
                    };
                    p.status[3] = (p.status[3] + 1).min(n as u32);
                }
            }
            if p.status[1] != 0 {
                for (i, name) in program.channels.iter().enumerate() {
                    let bit = 1 << (FIRST_USER + i as u32);
                    if p.status[1] & bit != 0
                        && program.payloads.get(name).is_some_and(|fields| {
                            fields.iter().any(|(k, ty)| {
                                p.attribute(program, k).is_none_or(|v| ty.read(v).is_err())
                            })
                        })
                    {
                        p.status[1] &= !bit;
                        stats.invalid += 1;
                    }
                }
            }
            if p.status[1] != 0 {
                if self.pending.len() >= program.event_capacity as usize {
                    stats.lost_events += 1
                } else {
                    self.pending.push(Event { particle: *p });
                    stats.events += 1
                }
            }
        }
        if let (Some(plan), Some(flow)) = (&program.flow, &mut self.flow) {
            flow.step(
                plan,
                program.step(),
                &self.uniforms,
                &mut self.state,
                self.cursor,
            );
        }
        self.cursor += 1;
        self.stats = Statistics::together(&self.by_emitter);
        self.stats
    }
}
