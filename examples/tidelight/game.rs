//! Tidelight. Simulation uses fixed ticks. Every keyboard, touch and replay
//! input follows the same path. Neither camera refresh nor GPU events score.
use crate::Result;
use crate::art::{Animator, CueKind, MotionBank, Point, RigPlayback, WorldIndex, WorldMap};
use xrack::game::fracture::{Bond, JointMaterial, Member, Structure};

pub const SCREEN: Point = [1280., 720.];
pub const SEA: f32 = 592.;
pub const LIFE: i32 = 5;
pub fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ember,
    Compass,
    Gate,
    Save,
    Chest,
    Crab,
    Wasp,
    Warden,
    Mast,
    Flags,
    Reeds,
    Gear,
    Roof,
    Lantern,
    Bridge,
}
#[derive(Clone, Debug)]
pub struct Thing {
    pub tag: Kind,
    pub home: Point,
    pub at: Point,
    pub span: f32,
    pub hp: i32,
    pub action: i32,
    pub flash: i32,
    pub face: f32,
    pub active: bool,
}
impl Thing {
    pub fn new(tag: Kind, home: Point, span: f32) -> Self {
        Self {
            tag,
            home,
            at: home,
            span,
            hp: match tag {
                Kind::Warden => 18,
                Kind::Crab => 2,
                Kind::Wasp => 1,
                _ => 1,
            },
            action: match tag {
                Kind::Warden => 82,
                Kind::Wasp => 100,
                _ => 0,
            },
            flash: 0,
            face: -1.,
            active: true,
        }
    }
    pub fn enemy(&self) -> bool {
        matches!(self.tag, Kind::Crab | Kind::Wasp | Kind::Warden)
    }
    pub fn center(&self) -> Point {
        [
            self.at[0],
            self.at[1]
                - match self.tag {
                    Kind::Crab => 28.,
                    Kind::Chest => 35.,
                    _ => 0.,
                },
        ]
    }
}
pub struct Chapter {
    pub index: WorldIndex,
    pub map: WorldMap,
    pub sky: u32,
    pub spawn: Point,
    pub width: f32,
    pub quota: usize,
    pub population: Vec<Thing>,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys {
    pub x: f32,
    pub jump: bool,
    pub held: bool,
    pub strike: bool,
    pub rush: bool,
    pub wave: bool,
    pub drop: bool,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Mode {
    #[default]
    Arrival,
    Active,
    Paused,
    Lost,
    Clear,
    Won,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Sound {
    Leap = 1,
    Strike,
    Dash,
    Chime,
    Impact,
    Hurt,
    Splash,
    Pulse,
    Gate,
}
#[derive(Clone, Copy, Debug)]
pub enum Event {
    Puff(&'static str, Point),
    Sound(Sound),
    Water(Point, f32),
    Debris(Point, bool),
}
#[derive(Clone, Copy, Debug)]
pub struct Bolt {
    pub at: Point,
    pub velocity: Point,
    pub age: i32,
    pub ally: bool,
}
pub struct Pilot {
    pub at: Point,
    pub speed: Point,
    pub face: f32,
    pub hp: i32,
    pub grounded: bool,
    pub jump_left: u8,
    pub attack: i32,
    pub pulse: i32,
    pub dash: i32,
    pub hurt: i32,
    pub recharge: i32,
    pub mana: i32,
    pub animator: Animator,
    pub play: RigPlayback,
    buffer: i32,
    coyote: i32,
    ignore: Option<f32>,
    swing: i32,
}
impl Pilot {
    fn new(at: Point) -> Self {
        Self {
            at,
            speed: [0.; 2],
            face: 1.,
            hp: LIFE,
            grounded: true,
            jump_left: 1,
            attack: 0,
            pulse: 0,
            dash: 0,
            hurt: 0,
            recharge: 0,
            mana: 100,
            animator: Default::default(),
            play: Default::default(),
            buffer: 0,
            coyote: 5,
            ignore: None,
            swing: 0,
        }
    }
    pub fn center(&self) -> Point {
        [self.at[0], self.at[1] - 46.]
    }
    pub fn lock(&self) -> bool {
        self.attack > 0 || self.pulse > 0 || self.dash > 0
    }
}

struct Bridge {
    support: Structure,
    at: f32,
    sections: usize,
    elapsed: i32,
}
impl Bridge {
    fn new(at: f32, span: f32) -> Result<Self> {
        let n = (span / 96.).round() as usize;
        if !(3..=64).contains(&n) {
            return Err("Bridge has no supports".into());
        }
        let members = (0..n)
            .map(|i| Member {
                center: [at + 48. + i as f32 * 96., 552., 0.],
                mass: 1.,
                anchored: i == 0 || i + 1 == n,
            })
            .collect();
        let bonds = (1..n)
            .map(|i| {
                Bond::between(
                    [i - 1, i],
                    1.,
                    [at + i as f32 * 96., 552., 0.],
                    JointMaterial {
                        strength: 36.,
                        toughness: 12.,
                        transfer: 0.08,
                    },
                )
            })
            .collect();
        Ok(Self {
            support: Structure::new(members, bonds)?,
            at,
            sections: n,
            elapsed: -1,
        })
    }
}
#[derive(Default, Clone, Copy)]
struct Crossings {
    score: u32,
    total: u64,
    hits: u32,
    broken: u32,
    defeats: u32,
    sigils: u32,
    gold: usize,
}

pub struct Run {
    bank: Crossings,
    pub level: usize,
    pub mode: Mode,
    pub player: Pilot,
    pub map: WorldMap,
    pub things: Vec<Thing>,
    pub bolts: Vec<Bolt>,
    pub gold: usize,
    pub previous: usize,
    pub score: u32,
    pub defeats: u32,
    pub ticks: u64,
    pub total: u64,
    pub checkpoint: Point,
    pub scroll: f32,
    pub jade: bool,
    pub sigils: u32,
    pub shake: f32,
    pub chain: i32,
    pub streak: i32,
    pub hits: u32,
    pub broken: u32,
    pub notice: i32,
    pub near_gate: bool,
    pub events: Vec<Event>,
    pub sound: Option<Sound>,
    pub heavy: bool,
    bridge: Option<Bridge>,
}
pub fn floor(map: &WorldMap, at: Point, previous: f32, ignored: Option<f32>) -> Option<f32> {
    let mut y = f32::INFINITY;
    for x in [at[0] - 13., at[0] + 13.] {
        let Some([col, row]) = map.layout.pick([x, at[1] + 0.1]) else {
            continue;
        };
        for r in row - 1..=row + 1 {
            let cell = [col, r];
            let Some(t) = map.get(1, cell) else { continue };
            if !map.palette.get(&t.id).is_some_and(|v| v.solid) {
                continue;
            }
            let top = map.layout.center(cell)[1] - map.layout.size[1] * 0.5;
            if ignored.is_some_and(|k| (top - k).abs() < 0.5) {
                continue;
            }
            if previous <= top + 0.2 && at[1] >= top - 0.1 {
                y = y.min(top);
            }
        }
    }
    y.is_finite().then_some(y)
}
impl Run {
    pub fn begin(level: usize, chapter: &Chapter) -> Result<Self> {
        let bridge = chapter
            .population
            .iter()
            .find(|a| a.tag == Kind::Bridge)
            .map(|m| Bridge::new(m.at[0], m.span))
            .transpose()?;
        Ok(Self {
            level,
            bank: Default::default(),
            mode: Mode::Arrival,
            player: Pilot::new(chapter.spawn),
            map: chapter.map.clone(),
            things: chapter.population.clone(),
            bolts: vec![],
            gold: 0,
            previous: 0,
            score: 0,
            defeats: 0,
            checkpoint: chapter.spawn,
            ticks: 0,
            total: 0,
            scroll: 0.,
            jade: false,
            sigils: 0,
            shake: 0.,
            chain: 0,
            streak: 0,
            hits: 0,
            broken: 0,
            notice: 0,
            events: vec![],
            sound: None,
            heavy: false,
            near_gate: false,
            bridge,
        })
    }
    pub fn next(&self, level: usize, chapter: &Chapter) -> Result<Self> {
        let mut next = Self::begin(level, chapter)?;
        next.jade = self.jade;
        next.mode = Mode::Active;
        next.bank = if level == self.level {
            self.bank
        } else if level == self.level + 1 && self.mode == Mode::Clear {
            Crossings {
                gold: self.previous + self.gold,
                score: self.score,
                total: self.total,
                hits: self.hits,
                broken: self.broken,
                defeats: self.defeats,
                sigils: self.sigils,
            }
        } else {
            return Err("Finish the current crossing before continuing".into());
        };
        next.previous = next.bank.gold;
        next.score = next.bank.score;
        next.total = next.bank.total;
        next.hits = next.bank.hits;
        next.broken = next.bank.broken;
        next.defeats = next.bank.defeats;
        next.sigils = next.bank.sigils;
        Ok(next)
    }
    pub fn charged(&self, chapter: &Chapter) -> bool {
        self.gold >= chapter.quota && self.boss().is_none()
    }
    pub fn boss(&self) -> Option<&Thing> {
        self.things
            .iter()
            .find(|v| v.tag == Kind::Warden && v.active)
    }
    pub fn respawn(&mut self) {
        self.player = Pilot::new(self.checkpoint);
        self.player.hurt = 96;
        self.bolts.clear();
        self.scroll = (self.player.at[0] - 400.).max(0.);
        self.mode = Mode::Active;
        self.events.clear();
        self.shake = 0.;
        self.chain = 0;
        self.streak = 0;
        self.notice = 0;
        self.sound = None;
    }
    fn controls(&mut self, keys: Keys, width: f32) {
        let p = &mut self.player;
        let old = p.at;
        for counter in [
            &mut p.hurt,
            &mut p.attack,
            &mut p.pulse,
            &mut p.recharge,
            &mut p.dash,
            &mut p.buffer,
            &mut p.coyote,
            &mut p.swing,
        ] {
            *counter = (*counter - 1).max(0);
        }
        if self.ticks.is_multiple_of(4) {
            p.mana = (p.mana + 1).min(100);
        }
        if keys.x.abs() > 0.1 && p.dash == 0 {
            p.face = keys.x.signum();
        }
        if keys.drop && p.grounded && p.at[1] < 551. {
            p.ignore = Some(p.at[1]);
            p.at[1] += 1.;
            p.grounded = false;
        }
        if keys.jump {
            p.buffer = 7;
        }
        if p.buffer > 0 && p.dash == 0 && (p.grounded || p.coyote > 0 || p.jump_left > 0) {
            let air = !p.grounded && p.coyote == 0;
            if air {
                p.jump_left -= 1;
            }
            p.buffer = 0;
            p.coyote = 0;
            p.grounded = false;
            p.speed[1] = if air { -15.3 } else { -17.5 };
            self.events.push(Event::Puff("step", old));
            self.events.push(Event::Sound(Sound::Leap));
        }
        if keys.rush && p.recharge == 0 {
            p.dash = 11;
            p.attack = 0;
            p.pulse = 0;
            p.recharge = 43;
            p.hurt = p.hurt.max(14);
            self.events.push(Event::Sound(Sound::Dash));
        }
        if !p.lock() && p.animator.state() != "Surge" {
            if keys.wave && p.mana >= 45 {
                p.pulse = 26;
                p.mana -= 45;
            } else if keys.strike && p.swing == 0 {
                self.chain = if self.streak > 0 {
                    (self.chain + 1) % 3
                } else {
                    0
                };
                self.heavy = self.chain == 2;
                self.streak = 54;
                p.attack = 21;
                p.swing = if self.heavy { 25 } else { 21 };
            }
        }
        if p.dash > 0 {
            p.speed = [p.face * 16., 0.];
            self.events.push(Event::Puff("trail", p.center()));
        } else {
            let speed = keys.x * 6.25;
            p.speed[0] += (speed - p.speed[0]).clamp(-1.65, 1.65);
            p.speed[1] = (p.speed[1]
                + if !keys.held && p.speed[1] < 0. {
                    1.48
                } else {
                    0.80
                })
            .min(16.);
        }
        p.at[0] = (p.at[0] + p.speed[0]).clamp(24., width - 32.);
        p.at[1] = (p.at[1] + p.speed[1]).max(104.);
        if p.ignore.is_some_and(|y| p.at[1] > y + 10.) {
            p.ignore = None;
        }
        if p.speed[1] >= 0.
            && let Some(y) = floor(&self.map, p.at, old[1], p.ignore)
        {
            if !p.grounded && p.speed[1] > 6. {
                self.events.push(Event::Puff("step", [p.at[0], y]));
            }
            p.grounded = true;
            p.at[1] = y;
            p.speed[1] = 0.;
            p.jump_left = 1;
            p.coyote = 6;
        } else {
            p.grounded = false;
        }
        if p.at[1] > SEA + 35. {
            self.events.push(Event::Water([p.at[0], SEA], 1.));
            self.events.push(Event::Sound(Sound::Splash));
            p.hp -= 1;
            p.at = self.checkpoint;
            p.speed = [0.; 2];
            p.hurt = 100;
            p.jump_left = 1;
            p.grounded = true;
            p.dash = 0;
            p.attack = 0;
            p.pulse = 0;
            p.animator.reset();
            self.scroll = (p.at[0] - 400.).max(0.);
            self.shake = 6.;
        }
    }
    fn animation(&mut self, rig: &MotionBank) -> Result<()> {
        let p = &mut self.player;
        for (name, value) in [
            ("dash", p.dash == 11),
            ("attack", p.attack == 21),
            ("pulse", p.pulse == 26),
            ("air", !p.grounded),
        ] {
            p.animator
                .parameters
                .insert(name.into(), if value { 1. } else { 0. });
        }
        p.animator
            .parameters
            .insert("speed".into(), (p.speed[0].abs() / 6.25).min(1.));
        let millis = ((self.ticks + 1) * 1000 / 60 - self.ticks * 1000 / 60) as u32;
        let frame = p.animator.advance(rig, millis)?;
        p.play = frame.play;
        for event in frame.events {
            let name = event.cue.name.as_str();
            match event.cue.kind {
                CueKind::Foot if p.grounded => self.events.push(Event::Puff("step", p.at)),
                CueKind::Sound => self.events.push(Event::Sound(if name == "pulse" {
                    Sound::Pulse
                } else {
                    Sound::Strike
                })),
                CueKind::Effect => self.events.push(Event::Puff(
                    "slash",
                    [p.at[0] + p.face * 55., p.at[1] - 62.],
                )),
                CueKind::Hit if name == "wave" => {
                    let origin = p.center();
                    self.events.push(Event::Puff("spell", origin));
                    let mut vy = 0.;
                    let mut nearest = 520.;
                    for m in &self.things {
                        if !m.active || !m.enemy() {
                            continue;
                        }
                        let [x, y] = m.center();
                        let dx = (x - origin[0]) * p.face;
                        if dx > 0. && dx < nearest {
                            nearest = dx;
                            vy = ((y - origin[1]) * 12. / dx).clamp(-9., 9.);
                        }
                    }
                    self.bolts.push(Bolt {
                        at: origin,
                        velocity: [p.face * 12., vy],
                        age: 65,
                        ally: true,
                    });
                }
                CueKind::Hit => {
                    for item in &mut self.things {
                        let at = item.center();
                        if !item.active || !(item.enemy() || item.tag == Kind::Chest) {
                            continue;
                        }
                        let dx = (at[0] - p.at[0]) * p.face;
                        let range = if item.tag == Kind::Warden { 176. } else { 122. };
                        if dx >= -30.
                            && dx <= range
                            && (at[1] - p.center()[1]).abs()
                                < if item.tag == Kind::Warden { 148. } else { 91. }
                        {
                            let damage = if self.heavy { 4 } else { 2 };
                            hit(
                                item,
                                damage,
                                &mut self.events,
                                &mut self.score,
                                &mut self.defeats,
                                &mut self.broken,
                            );
                            self.hits += 1;
                            self.shake = if self.heavy { 7. } else { 4. };
                            p.mana = (p.mana + 11).min(100);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn population(&mut self, chapter: &Chapter) -> Result<()> {
        let p = &mut self.player;
        let t = self.ticks as f32 / 60.;
        let ready = self.gold >= chapter.quota
            && !self
                .things
                .iter()
                .any(|m| m.active && m.tag == Kind::Warden);
        self.near_gate = false;
        for (i, m) in self.things.iter_mut().enumerate() {
            if !m.active {
                continue;
            }
            let phase = i as f32 * 1.31;
            let mut d = sub2(p.center(), m.center());
            let near = d[0].abs() < 810.;
            m.flash = (m.flash - 1).max(0);
            if near && m.action > 0 {
                m.action -= 1;
            }
            match m.tag {
                Kind::Crab => {
                    let span = m.span.max(32.);
                    let alerted = d[0].abs() < 305. && d[1].abs() < 98.;
                    if m.action == 0 && alerted && d[0].abs() < 128. {
                        m.face = d[0].signum();
                        m.action = 76;
                    }
                    if (43..=60).contains(&m.action) {
                        m.at[0] += m.face * 3.4;
                    } else if m.action < 43 {
                        let patrol = m.home[0] + (t * 1.9 + phase).sin() * span;
                        let goal = if alerted { p.at[0] } else { patrol };
                        let step = (goal - m.at[0]).clamp(-1.64, 1.64);
                        if step.abs() > 0.08 {
                            m.face = step.signum();
                        }
                        m.at[0] += step;
                    }
                    m.at[0] = m.at[0].clamp(m.home[0] - span, m.home[0] + span);
                    d = sub2(p.center(), m.center());
                    if near && d[0].abs() < 45. && d[1].abs() < 60. && m.flash == 0 {
                        if p.speed[1] > 0. && p.at[1] < m.at[1] - 20. {
                            hit(
                                m,
                                2,
                                &mut self.events,
                                &mut self.score,
                                &mut self.defeats,
                                &mut self.broken,
                            );
                            p.speed[1] = -13.;
                            p.jump_left = 1;
                        } else {
                            hurt(p, d[0], &mut self.events, &mut self.shake);
                        }
                    }
                }
                Kind::Wasp | Kind::Warden => {
                    let boss = m.tag == Kind::Warden;
                    let frenzy = boss && m.hp < 10;
                    let angry = d[0].abs() < if boss { 576. } else { 451. };
                    m.at[0] =
                        m.home[0] + (t * (if boss { 0.94 } else { 1.53 }) + phase).sin() * m.span;
                    m.at[1] = m.home[1] + (t * 2.11 + phase).cos() * if boss { 69. } else { 44. };
                    if boss && angry {
                        m.at[1] += 89. * (t * 0.94).sin().max(0.);
                    }
                    d = sub2(p.center(), m.at);
                    m.face = d[0].signum();
                    if angry && m.action == 0 {
                        let a = d[1].atan2(d[0]);
                        let speed = if boss { 4.65 } else { 3.9 };
                        let shots = if frenzy {
                            5
                        } else if boss {
                            3
                        } else {
                            1
                        };
                        for j in 0..shots {
                            let offset = (j as f32 - (shots as f32 - 1.) * 0.5) * 0.23;
                            self.bolts.push(Bolt {
                                at: m.at,
                                age: 144,
                                velocity: [speed * (a + offset).cos(), speed * (a + offset).sin()],
                                ally: false,
                            });
                        }
                        self.events.push(Event::Puff("impact", m.at));
                        m.action = if frenzy {
                            68
                        } else if boss {
                            90
                        } else {
                            136
                        };
                    }
                    if boss && near && d[0].hypot(d[1]) < 69. && m.flash == 0 {
                        hurt(p, d[0], &mut self.events, &mut self.shake);
                    }
                }
                Kind::Ember | Kind::Compass => {
                    let compass = m.tag == Kind::Compass;
                    m.at[1] = m.home[1] + 5. * (t * 3.5 + phase).sin();
                    let gap = distance(p.center(), m.at);
                    if gap < 100. && !compass {
                        for (value, delta) in m.at.iter_mut().zip(d) {
                            *value += delta * 0.17;
                        }
                    }
                    if gap < if compass { 58. } else { 68. } {
                        if compass {
                            self.sigils |= 1 << self.level;
                            self.score += 450;
                            p.hp = (p.hp + 2).min(LIFE);
                            p.mana = 100;
                        } else {
                            self.gold += 1;
                            self.score += 50;
                            p.mana = (p.mana + 9).min(100);
                        }
                        m.active = false;
                        self.events.push(Event::Puff("pickup", m.at));
                        self.events.push(Event::Sound(Sound::Chime));
                    }
                }
                Kind::Save => {
                    if !m.active || m.at[0] <= self.checkpoint[0] {
                        continue;
                    }
                    if p.at[0] >= m.at[0] {
                        self.checkpoint = m.at;
                        self.notice = 108;
                        p.hp = LIFE;
                        self.events
                            .push(Event::Puff("pickup", [m.at[0], m.at[1] - 110.]));
                        self.events.push(Event::Sound(Sound::Gate));
                    }
                }
                Kind::Gate => {
                    self.near_gate = d[0].abs() < 162.;
                    if near && self.ticks.is_multiple_of(6) {
                        self.events
                            .push(Event::Puff("light", [m.at[0], m.at[1] - 60.]));
                    }
                    if ready && d[0].abs() < 72. && p.at[1] > m.at[1] - 149. && p.hp > 0 {
                        self.mode = if self.level == 2 {
                            Mode::Won
                        } else {
                            Mode::Clear
                        };
                        self.score += 1000 + (p.hp as u32) * 50;
                        self.events.push(Event::Sound(Sound::Gate));
                    }
                }
                Kind::Lantern if near && (self.ticks + i as u64).is_multiple_of(21) => self
                    .events
                    .push(Event::Puff("light", [m.at[0], m.at[1] - 77.])),
                Kind::Chest if p.dash > 0 && d[0].abs() < 64. && d[1].abs() < 65. => {
                    hit(
                        m,
                        1,
                        &mut self.events,
                        &mut self.score,
                        &mut self.defeats,
                        &mut self.broken,
                    );
                    self.shake = 4.;
                }
                _ => {}
            }
        }
        for bolt in &mut self.bolts {
            bolt.age -= 1;
            for axis in 0..2 {
                bolt.at[axis] += bolt.velocity[axis];
            }
            if bolt.ally {
                if bolt.age % 2 == 0 {
                    self.events.push(Event::Puff("trail", bolt.at));
                }
                for m in &mut self.things {
                    if m.active
                        && (m.enemy() || m.tag == Kind::Chest)
                        && distance(bolt.at, m.center())
                            < if m.tag == Kind::Warden { 112. } else { 57. }
                    {
                        hit(
                            m,
                            5,
                            &mut self.events,
                            &mut self.score,
                            &mut self.defeats,
                            &mut self.broken,
                        );
                        self.hits += 1;
                        self.shake = 6.;
                        bolt.age = 0;
                        break;
                    }
                }
            } else if distance(bolt.at, p.center()) < 43. {
                if p.attack > 7 || p.dash > 0 {
                    self.events.push(Event::Puff("slash", bolt.at));
                    bolt.ally = true;
                    bolt.velocity = [10. * p.face, -3.8];
                    bolt.age = 54;
                    p.mana = (p.mana + 12).min(100);
                } else {
                    hurt(p, p.at[0] - bolt.at[0], &mut self.events, &mut self.shake);
                    bolt.age = 0;
                }
            }
            if bolt.at[1] > SEA {
                self.events.push(Event::Water(bolt.at, 0.4));
                bolt.age = 0;
            }
        }
        self.bolts.retain(|s| s.age > 0);
        if let Some(b) = &mut self.bridge {
            if b.elapsed < 0 && p.at[0] > b.at + 92. {
                b.elapsed = 0;
            }
            if b.elapsed >= 0 {
                b.elapsed += 1;
                if b.elapsed % 16 == 0 && b.elapsed <= 16 * (b.sections as i32 - 1) {
                    let j = b.elapsed / 16;
                    let at = [b.at + j as f32 * 96., 552., 0.];
                    let damaged = b.support.strike(at, 32., 31., 9.8)?;
                    for group in damaged.fallen {
                        for part in group {
                            let x = b.at + part as f32 * 96. + 48.;
                            let cell = self
                                .map
                                .layout
                                .pick([x, 562.])
                                .ok_or("Bridge outside level")?;
                            if self.map.damage(1, cell, u16::MAX)?.is_some() {
                                self.broken += 1;
                                self.events.push(Event::Debris([x, 580.], true));
                                self.events.push(Event::Puff("impact", [x, 539.]));
                                self.events.push(Event::Water([x, SEA], 0.76));
                                self.events.push(Event::Sound(Sound::Impact));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn step(&mut self, chapter: &Chapter, rig: &MotionBank, input: Keys) -> Result<()> {
        if self.mode != Mode::Active {
            return Ok(());
        }
        if !input.x.is_finite() || input.x.abs() > 1. {
            return Err("Invalid movement input".into());
        }
        self.events.clear();
        self.sound = None;
        self.shake = (self.shake - 0.65).max(0.);
        self.streak = (self.streak - 1).max(0);
        self.notice = (self.notice - 1).max(0);
        self.controls(input, chapter.width);
        self.animation(rig)?;
        self.population(chapter)?;
        if self.player.hp <= 0 {
            self.mode = Mode::Lost;
        }
        for e in &self.events {
            if let Event::Sound(s) = *e
                && self.sound.is_none_or(|v| v as i64 <= s as i64)
            {
                self.sound = Some(s);
            }
        }
        let desired = (self.player.at[0] - if self.player.face > 0. { 402. } else { 788. })
            .clamp(0., chapter.width - SCREEN[0]);
        self.scroll += ((desired - self.scroll) * 0.075).clamp(-13., 13.);
        self.scroll = self.scroll.clamp(0., chapter.width - SCREEN[0]);
        self.ticks += 1;
        self.total += 1;
        Ok(())
    }
}
fn sub2(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn hit(
    m: &mut Thing,
    amount: i32,
    out: &mut Vec<Event>,
    score: &mut u32,
    kills: &mut u32,
    broken: &mut u32,
) {
    m.hp -= amount;
    m.flash = 10;
    out.push(Event::Puff("impact", m.center()));
    out.push(Event::Sound(Sound::Impact));
    if m.hp <= 0 {
        *score += match m.tag {
            Kind::Chest => 45,
            Kind::Warden => 1800,
            _ => 160,
        };
        if m.tag == Kind::Chest {
            *broken += 1;
        } else {
            *kills += 1;
        }
        if m.tag == Kind::Warden {
            out.push(Event::Puff("spell", m.at));
        }
        out.push(Event::Debris(m.center(), false));
        m.active = false;
    }
}
fn hurt(p: &mut Pilot, dx: f32, ev: &mut Vec<Event>, shake: &mut f32) {
    if p.hurt > 0 || p.dash > 0 {
        return;
    }
    p.hp -= 1;
    p.hurt = 80;
    p.speed = [dx.signum() * 7., -7.];
    p.grounded = false;
    *shake = 8.;
    ev.push(Event::Sound(Sound::Hurt));
    ev.push(Event::Puff("impact", p.center()));
}
