//! Fixed-step rules for the Breakwater integration scene.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use xrack::game::{art2d::*, physics::Projection};

pub const SIZE: Point = [800., 308.];
pub const EXIT: Point = [759., 154.];
const START: Point = [48., 154.];
const DT: f32 = 1. / 60.;
const RADIUS: f32 = 8.;

pub fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
pub fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn unit([x, y]: Point) -> Point {
    let n = x.hypot(y).max(0.0001);
    [x / n, y / n]
}
fn inside(p: Point) -> bool {
    (0..2).all(|i| p[i] >= RADIUS && p[i] <= SIZE[i] - RADIUS)
}

pub struct Course {
    pub world: WorldMap,
    pub index: WorldIndex,
    pub target: VecDeque<Point>,
    pub at: Point,
    pub heading: Point,
    pub remaining: BTreeSet<Cell>,
    pub total: usize,
    pub crates: usize,
    pub steps: u64,
    pub recharge: u32,
    pub won: bool,
    pub outfit: bool,
    pub indirect: bool,
    pub speed: f32,
    walls: Boundary,
    layout: Layout,
    layer: i32,
    dash: u32,
    dash_requested: bool,
}
impl Course {
    pub fn new(index: WorldIndex, world: WorldMap) -> Result<Self> {
        let layout = world.layout;
        let layer = index.layers.first().ok_or("Missing course layer")?.key;
        let mut remaining = BTreeSet::new();
        world.visit(layer, layout.window([[0.; 2], SIZE])?, |cell, tile, _| {
            if tile.id == 5 && inside(layout.center(cell)) {
                remaining.insert(cell);
            }
        })?;
        if remaining.is_empty() {
            return Err("No crystals on the course".into());
        }
        let walls = index.boundary(&world, &index.layers[0], [[0.; 2], SIZE], false)?;
        Ok(Self {
            world,
            index,
            layer,
            layout,
            walls,
            total: remaining.len(),
            remaining,
            at: START,
            heading: [1., 0.],
            steps: 0,
            recharge: 0,
            won: false,
            crates: 0,
            dash: 0,
            dash_requested: false,
            indirect: false,
            outfit: false,
            speed: 0.,
            target: VecDeque::new(),
        })
    }
    /// Waypoints are tile centers. Avoid basalt, turn at channel entrances
    /// and let the same swept-collision path handle pointer and keyboard input.
    pub fn aim(&mut self, pos: Point) -> bool {
        if self.won || !inside(pos) {
            return false;
        }
        let (Some(start), Some(goal)) = (self.layout.pick(self.at), self.layout.pick(pos)) else {
            return false;
        };
        let mut queue = VecDeque::from([start]);
        let mut seen = BTreeMap::from([(start, start)]);
        while let Some(cell) = queue.pop_front() {
            if cell == goal {
                break;
            }
            for neighbor in self.layout.neighbors(cell) {
                if seen.contains_key(&neighbor) || !inside(self.layout.center(neighbor)) {
                    continue;
                }
                let Some(tile) = self.world.get(self.layer, neighbor) else {
                    continue;
                };
                if tile.id == 4 || tile.id == 3 && neighbor != goal {
                    continue;
                }
                seen.insert(neighbor, cell);
                queue.push_back(neighbor);
            }
        }
        if !seen.contains_key(&goal) {
            return false;
        }
        let mut waypoints = VecDeque::from([pos]);
        let mut next = goal;
        while next != start {
            waypoints.push_front(self.layout.center(next));
            next = seen[&next];
        }
        self.target = waypoints;
        true
    }
    pub fn surge(&mut self) {
        self.dash_requested = true;
    }
    fn steer(&mut self, manual: Point) -> Point {
        if manual[0].hypot(manual[1]) > 0.05 {
            self.target.clear();
            return unit(manual);
        }
        while self
            .target
            .front()
            .is_some_and(|&p| distance(p, self.at) < 3.2)
        {
            self.target.pop_front();
            if self.target.is_empty() {
                self.dash = 0;
            }
        }
        if let Some(&goal) = self.target.front() {
            if let Some(cell) = self.layout.pick(goal)
                && self.world.get(self.layer, cell).is_some_and(|v| v.id == 3)
                && distance(self.at, goal) < 57.
            {
                self.dash_requested = true;
            }
            unit(delta(goal, self.at))
        } else {
            [0.; 2]
        }
    }
    fn collect(&mut self, p: Point) -> Result<Vec<Shatter>> {
        let cell = self.layout.pick(p).ok_or("Player outside the course")?;
        let mut nearby = self.layout.neighbors(cell);
        nearby.push(cell);
        let mut hits = vec![];
        for c in nearby {
            let Some(tile) = self.world.get(self.layer, c) else {
                continue;
            };
            if !(tile.id == 5 || self.dash > 0 && tile.id == 3)
                || distance(self.layout.center(c), p) > 36.
            {
                continue;
            }
            if let Some(shatter) = self.world.damage(self.layer, c, u16::MAX)? {
                if tile.id == 5 {
                    self.remaining.remove(&c);
                } else {
                    self.crates += 1;
                }
                self.world.transaction([Edit {
                    layer: self.layer,
                    at: c,
                    value: Some(Tile::new(2)),
                }])?;
                hits.push(shatter);
            }
        }
        if !hits.is_empty() {
            self.walls =
                self.index
                    .boundary(&self.world, &self.index.layers[0], [[0.; 2], SIZE], false)?;
        }
        Ok(hits)
    }
    pub fn step(&mut self, manual: Point) -> Result<Vec<Shatter>> {
        if self.won {
            return Ok(vec![]);
        }
        if manual.iter().any(|x| !x.is_finite()) {
            return Err("Invalid pilot input".into());
        }
        self.steps += 1;
        self.recharge = self.recharge.saturating_sub(1);
        let desired = self.steer(manual);
        if desired != [0.; 2] {
            self.heading = desired;
        }
        if self.dash_requested && self.recharge == 0 {
            self.dash = 10;
            self.recharge = 52;
        }
        self.dash_requested = false;
        let mut speed: f32 = if self.dash > 0 {
            510.
        } else if desired != [0.; 2] {
            164.
        } else {
            0.
        };
        if let Some(&p) = self.target.front() {
            speed = speed.min(distance(self.at, p) / DT);
        }
        let velocity = self.heading.map(|v| v * speed);
        let guess = std::array::from_fn(|i| {
            (self.at[i] + velocity[i] * DT).clamp(RADIUS, SIZE[i] - RADIUS)
        });
        let events = self.collect(guess)?;
        let body = Projection::circle(self.at.map(f64::from), RADIUS as f64)
            .ok_or("Invalid player circle")?;
        let travel = self.walls.travel(body, velocity, DT, 0., 0.)?;
        let next = std::array::from_fn(|i| travel.position[i].clamp(RADIUS, SIZE[i] - RADIUS));
        self.speed = distance(self.at, next) / DT;
        self.at = next;
        self.dash = self.dash.saturating_sub(1);
        self.won = self.remaining.is_empty() && distance(self.at, EXIT) < 22.;
        Ok(events)
    }
}
