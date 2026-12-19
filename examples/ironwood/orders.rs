use crate::battle::{Battle, Body, Kind::*, Order, Pos};
use crate::commands::{Intent, Page};
use crate::frontier::{HALF_X, HALF_Z};
use crate::routing::formation;

// Logical pixels per world unit. The stage uses an orthographic camera
// at (0, 30, 16), with a 16-unit vertical extent before zoom.
pub(crate) const SCALE: f64 = 720. / 16.;
pub(crate) const DEPTH: f64 = SCALE * 15. / 17.;
pub(crate) const HEIGHT: f64 = SCALE * 8. / 17.;
const CENTER: Pos = Pos(640., 296.);

pub(crate) const PAGE_SIZE: usize = 12;

impl Battle {
    pub fn inspected_unit(&self) -> Option<(xrack_ecs::Entity, &crate::battle::Unit)> {
        let id = self.inspected?;
        let unit = self.unit(id)?;
        (self.picked.is_empty()
            && !unit.kind.friendly()
            && unit.hp > 0
            && self.blue.vision.sees(*self.world.get::<Pos>(id)?))
        .then_some((id, unit))
    }

    fn pick_member(&mut self, code: &str, at: Pos) {
        if at.0 < 0. || at.0.fract() != 0. || self.picked.len() < 2 {
            return;
        }
        let Some(&id) = self.picked.get(at.0 as usize) else {
            return;
        };
        let Some(kind) = self
            .unit(id)
            .map(|u| u.kind)
            .filter(|k| k.friendly() && *k as i64 as f64 == at.1)
        else {
            return;
        };
        match code {
            "locate-member" => {
                if let Some(&p) = self.world.get::<Pos>(id) {
                    self.center(p);
                    self.marker = Some((p, self.tick + 22));
                }
                return;
            }
            "isolate-kind" => {
                self.picked = self
                    .picked
                    .iter()
                    .copied()
                    .filter(|&other| self.unit(other).is_some_and(|u| u.kind == kind))
                    .collect();
            }
            "remove-member" => self.picked.retain(|&other| other != id),
            _ => self.picked = vec![id],
        }
        self.refresh_selection();
        self.hint = format!(
            "Selected {} players  ·  Right-click to order",
            self.picked.len()
        );
    }

    pub fn center(&mut self, at: Pos) {
        self.pan = Pos(
            at.0,
            self.surface.depth(at) + (360. - CENTER.1) / (DEPTH * self.zoom),
        );
    }
    fn zoom_at(&mut self, p: Pos, value: f64) {
        let at = self.unproject(p);
        self.zoom = value.clamp(0.62, 1.14);
        let new = self.unproject(p);
        self.pan.0 += at.0 - new.0;
        self.pan.1 += at.1 - new.1;
    }
    pub fn ground(&self, p: Pos) -> Pos {
        self.surface.unproject(self.unproject(p)).clamp()
    }
    pub fn screen(&self, p: Pos) -> Pos {
        Pos(
            640. + (p.0 - self.pan.0) * SCALE * self.zoom,
            360. + (self.surface.depth(p) - self.pan.1) * DEPTH * self.zoom,
        )
    }
    fn unproject(&self, p: Pos) -> Pos {
        Pos(
            (p.0 - 640.) / (SCALE * self.zoom) + self.pan.0,
            (p.1 - 360.) / (DEPTH * self.zoom) + self.pan.1,
        )
    }
    pub(crate) fn pick(&self, at: Pos, bodies: &[Body]) -> Option<Body> {
        bodies
            .iter()
            .filter(|b| {
                b.kind.friendly()
                    || self.blue.vision.sees(b.pos)
                    || b.kind.resource() && self.blue.vision.explored(b.pos)
            })
            .filter_map(|b| {
                let mut foot = self.screen(b.pos);
                if b.kind.air() {
                    foot.1 -= crate::expedition::FLIGHT * HEIGHT * self.zoom;
                }
                let dx = (at.0 - foot.0).abs();
                let dy = (foot.1 - at.1).clamp(0., b.kind.height() * HEIGHT * self.zoom);
                let d = dx.hypot(at.1 - foot.1 + dy);
                (d < ((b.radius * SCALE + 4.) * self.zoom).max(12.))
                    .then_some((*b, (d * 10.) as u32))
            })
            .min_by_key(|(_, d)| *d)
            .map(|(b, _)| b)
    }
    fn select(&mut self, a: Pos, p: Pos, extend: bool, same: bool) {
        let bodies = self.bodies();
        self.inspected = None;
        if !extend {
            self.picked.clear();
        }
        if a.dist(p) < 6. {
            if let Some(b) = self.pick(p, &bodies) {
                if !b.kind.friendly() {
                    if !extend && self.field_orders && self.blue.vision.sees(b.pos) {
                        self.inspected = Some(b.id);
                        self.hint = "View target  ·  Intel updates with vision".into();
                        return;
                    }
                } else if same {
                    for unit in bodies.iter().filter(|u| u.kind == b.kind) {
                        let Pos(x, y) = self.screen(unit.pos);
                        if (unit.id == b.id
                            || (0.0..1280.).contains(&x) && (49.0..544.).contains(&y))
                            && !self.picked.contains(&unit.id)
                        {
                            self.picked.push(unit.id);
                        }
                    }
                } else if self.picked.contains(&b.id) {
                    self.picked.retain(|k| *k != b.id);
                } else {
                    self.picked.push(b.id);
                }
            }
        } else {
            for b in bodies
                .iter()
                .filter(|b| b.kind.mobile() && b.kind.friendly())
            {
                let Pos(x, mut y) = self.screen(b.pos);
                if b.kind.air() {
                    y -= crate::expedition::FLIGHT * HEIGHT * self.zoom;
                }
                if (a.0.min(p.0)..=a.0.max(p.0)).contains(&x)
                    && y >= a.1.min(p.1)
                    && y - b.kind.height() * HEIGHT * 0.5 * self.zoom <= a.1.max(p.1)
                    && !self.picked.contains(&b.id)
                {
                    self.picked.push(b.id);
                }
            }
        }
        self.hint = if self.picked.is_empty() {
            "Select units, or press 1 Select army. Press 2 Select worker"
        } else {
            "Right-click to move, Focus or gather. Hold Shift Queue order."
        }
        .into();
    }
    fn command(&mut self, p: Pos, queue: bool) {
        let intent = std::mem::take(&mut self.intent);
        if intent == Intent::Normal
            && !self.assault
            && self.hero().is_some_and(|h| self.picked.contains(&h.id))
            && let Some(id) = self
                .wilds
                .drops
                .iter()
                .filter(|d| (d.known || self.blue.vision.sees(d.pos)) && d.pos.dist(p) < 0.85)
                .min_by_key(|d| (d.pos.dist(p) * 100.) as i32)
                .map(|d| d.id)
        {
            self.recover(id, queue);
            return;
        }
        let at = self.screen(p);
        let bodies = self.bodies();
        let target = if matches!(intent, Intent::Move | Intent::Patrol) {
            None
        } else {
            self.pick(at, &bodies)
        };
        let repair = !self.classic
            && target.is_some_and(|b| {
                b.kind.friendly()
                    && !b.kind.mobile()
                    && b.complete
                    && self.unit(b.id).is_some_and(|u| u.hp < b.kind.max_hp())
            });
        let follow = target.filter(|b| {
            intent == Intent::Normal
                && !self.assault
                && b.kind.friendly()
                && b.kind.mobile()
                && !self.picked.contains(&b.id)
        });
        let units: Vec<Body> = bodies
            .iter()
            .filter(|b| {
                self.picked.contains(&b.id)
                    && b.kind.mobile()
                    && b.kind.friendly()
                    && (intent != Intent::Work || b.kind == Worker)
            })
            .copied()
            .collect();
        if intent == Intent::Work
            && !repair
            && !target.is_some_and(|b| b.kind.resource() || !b.complete)
        {
            self.hint = "Select trees, mine or unfinished building".into();
            return;
        }
        if units.is_empty() {
            if let Some(id) = self.picked.iter().copied().find(|id| {
                self.unit(*id)
                    .is_some_and(|n| matches!(n.kind, Keep | Hall | Altar))
            }) {
                let (rally, hint) = match target.filter(|_| self.field_orders) {
                    Some(b)
                        if b.kind.resource() && self.unit(id).is_some_and(|u| u.kind == Keep) =>
                    {
                        (
                            Order::Harvest(b.id),
                            if b.kind == Mine {
                                "New workers mine gold"
                            } else {
                                "New workers gather wood"
                            },
                        )
                    }
                    Some(b) if b.kind.friendly() && b.kind.mobile() => {
                        (Order::Follow(b.id), "Recruits follow the chosen ally")
                    }
                    _ => (
                        Order::Move(self.surface.landing(p, 0.43)),
                        "Rally point set",
                    ),
                };
                if let Some(u) = self.edit(id) {
                    u.rally = Some(rally);
                }
                self.hint = hint.into();
                self.marker = Some((p, self.tick + 30));
                return;
            }
            self.hint = "Select mobile units first".into();
            return;
        }
        let attack = std::mem::take(&mut self.assault);
        let mut text = if attack { "Attack move" } else { "Move" };
        let goals = if follow.is_some() || target.is_some_and(|b| b.kind.hostile()) {
            vec![p; units.len()]
        } else {
            formation(&units, p, &bodies, &self.surface, self.expedition)
        };
        if goals.is_empty() {
            self.hint = "No room to form up. Choose open ground".into();
            return;
        }
        let mut rejected = 0;
        let mut grounded = 0;
        for (body, goal) in units.iter().zip(goals) {
            if target.is_some_and(|b| b.kind.hostile() && !body.kind.can_hit(b.kind)) {
                grounded += 1;
                continue;
            }
            let Some(u) = self.edit(body.id) else {
                continue;
            };
            let order = match target {
                _ if intent == Intent::Patrol => {
                    text = "Patrol";
                    Order::Patrol(body.pos, goal)
                }
                Some(b) if follow.is_some() => {
                    text = "Follow";
                    Order::Follow(b.id)
                }
                Some(b) if b.kind.hostile() => {
                    text = "Focus fire";
                    Order::Focus(b.id)
                }
                Some(b) if b.kind.resource() && u.kind == Worker => {
                    text = if b.kind == Mine {
                        "Mine gold"
                    } else {
                        "Gather wood"
                    };
                    Order::Harvest(b.id)
                }
                Some(b) if repair && u.kind == Worker => {
                    text = "Repair";
                    Order::Build(b.id)
                }
                Some(b) if !b.complete && u.kind == Worker => {
                    text = "Help build";
                    Order::Build(b.id)
                }
                _ if attack => Order::AttackMove(goal),
                _ => Order::Move(goal),
            };
            if queue {
                if !u.enqueue(order) {
                    rejected += 1;
                }
            } else {
                u.command(order);
            }
        }
        let accepted = units.len() - rejected - grounded;
        if grounded > 0 && accepted == 0 {
            self.hint = "Cannot attack air. Use archers, mages or sentinels.".into();
            return;
        }
        if accepted > 0 {
            self.marker = Some((p, self.tick + 15));
        }
        self.hint = match (accepted, rejected) {
            (0, _) => "Order queue full  ·  Not queued, Queue limit 16 entries".into(),
            (_, 0) => format!(
                "{}{}  ·  {} players",
                if queue { "Queue order · " } else { "" },
                text,
                accepted
            ),
            _ => format!("{} queued {}  ·  {} queues full", accepted, text, rejected),
        };
    }

    pub fn pickup_nearest(&mut self) {
        let Some(hero) = self.hero() else {
            return;
        };
        if let Some(d) = self
            .wilds
            .drops
            .iter()
            .filter(|d| d.known || self.blue.vision.sees(d.pos))
            .min_by_key(|d| (d.pos.dist(hero.pos) * 100.) as i32)
        {
            self.recover(d.id, false);
        } else {
            self.hint = "No loot found  ·  C View camp".into();
        }
    }
    pub fn reset_mode(&mut self) {
        self.intent = Intent::Normal;
        self.page = Page::Main;
        self.pending = None;
        self.assault = false;
        self.blast = false;
    }
    pub fn input(&mut self, code: &str, a: Pos, p: Pos) {
        if ![a.0, a.1, p.0, p.1].iter().all(|x| x.is_finite()) {
            return;
        }
        let code = code.to_ascii_lowercase();
        let code = if self.classic {
            match code.as_str() {
                "all-army" => "1".to_string(),
                "all-workers" => "2".to_string(),
                _ => code,
            }
        } else {
            code
        };
        if self.expanded && code == "houses" && (self.tick == 0 || self.setup) {
            if let (Some(w), Some(e)) = (
                crate::realm::House::from_index(a.0),
                crate::realm::House::from_index(a.1),
            ) {
                if self.setup {
                    self.lineup = [w, e]
                } else {
                    self.set_houses([w, e]);
                }
            }
            return;
        }
        if code == "configure" {
            self.lineup = self.house_pair();
            self.choice = (self.arena, self.bot);
            self.setup = true;
            return;
        }
        if code == "match" && self.tick == 0 {
            if let Some((arena, bot)) = crate::skirmish::options(a)
                && (arena != crate::skirmish::Arena::Custom || self.scenario.is_some())
            {
                *self = self.new_round(self.wilds.seed, arena, bot);
            }
            return;
        }
        if self.setup {
            match code.as_str() {
                "options" => {
                    if let Some(choice) = crate::skirmish::options(a)
                        && (choice.0 != crate::skirmish::Arena::Custom || self.scenario.is_some())
                    {
                        self.choice = choice;
                    }
                }
                "begin" | "enter" => {
                    let seed = if self.tick == 0 {
                        self.wilds.seed
                    } else {
                        self.wilds.roll()
                    };
                    *self = self.new_round(seed, self.choice.0, self.choice.1);
                }
                "house-west" if self.expanded => self.lineup[0] = self.lineup[0].next(),
                "house-east" if self.expanded => self.lineup[1] = self.lineup[1].next(),
                "escape" | "close-setup" => {
                    self.setup = false;
                    self.lineup = self.house_pair();
                }
                _ => {}
            }
            return;
        }
        let repeat = self
            .last_group
            .take()
            .filter(|(_, tick)| self.tick.saturating_sub(*tick) <= 7);
        match code.as_str() {
            "restart" => {
                let seed = self.wilds.roll();
                *self = self.new_round(seed, self.arena, self.bot);
                return;
            }
            " " => {
                self.paused = !self.paused;
                return;
            }
            "f3" if self.expanded => {}
            "f3" | "i" => {
                self.debug = !self.debug;
                self.hint = if self.debug {
                    "Collision bounds  ·  [ / ] Adjust radius  ·  0 Reset  ·  I Close"
                } else {
                    "Debug off"
                }
                .into();
                return;
            }
            _ => {}
        }
        if !self.result.is_empty() {
            return;
        }
        match code.as_str() {
            "f5" => {
                if let Some(alert) = self.latest_alert() {
                    self.center(alert.at);
                    self.marker = Some((alert.at, self.tick + 30));
                    self.hint = format!("Attack site located · {}", alert.kind.name());
                } else {
                    self.hint = "No recent alerts".into();
                }
            }
            "f4" if !self.classic => self.journal = !self.journal,
            "idle-worker" if !self.classic => self.next_idle(),
            "f1" | "f2" | "f3" => {
                let i = match code.as_str() {
                    "f1" => 0,
                    "f2" => 1,
                    _ => 2,
                };
                let kind = crate::heroes::ROLES[i];
                if let Some(hero) = self.bodies().into_iter().find(|v| v.kind == kind) {
                    let locate = self.picked.as_slice() == [hero.id];
                    self.picked = vec![hero.id];
                    self.focus_group(kind);
                    if locate {
                        self.center(hero.pos);
                    }
                    self.hint = format!("{} · K Learn skill, double-tap to locate", kind.name());
                } else {
                    self.hint = if self.blue.heroes[i].revival > 0 {
                        format!("{} Reviving", kind.name())
                    } else {
                        if i == 2 {
                            "Upgrade to a fortress then at the altar press R Recruit".into()
                        } else if self.oracle_waiting() {
                            "Training Frostcaller".into()
                        } else {
                            "Research runecraft at the barracks, then press L to recruit a Frostcaller.".into()
                        }
                    };
                }
            }
            "subgroup" if a.0 >= 0. && a.0.fract() == 0. => {
                if let Some(&kind) = self.subgroups().get(a.0 as usize) {
                    self.focus_group(kind);
                }
            }
            "tab" => {
                let groups = self.subgroups();
                if let Some(i) = groups.iter().position(|&kind| Some(kind) == self.focused()) {
                    let kind = groups[(i + 1) % groups.len()];
                    self.focus_group(kind);
                    self.hint = format!("Current group · {}  ·  Tab Switch", kind.name());
                }
            }
            "hire" | "buy-veil" | "buy-bell" | "buy-red" | "buy-blue" | "buy-lens" | "buy-fang"
            | "buy-return" | "buy-drum" | "combine" | "sell" => self.trade(&code),
            "escape" => {
                self.inspected = None;
                self.training.open = false;
                self.training.selling = false;
                self.reset_mode();
                self.hint = "Canceled".into();
            }
            "member" | "remove-member" | "locate-member" | "isolate-kind" => {
                self.pick_member(&code, a);
            }
            "cancel-slot"
                if (0.0..5.).contains(&a.0)
                    && a.0.fract() == 0.
                    && a.1 >= 0.
                    && a.1.fract() == 0. =>
            {
                self.cancel_training(Some((a.0 as usize, a.1 as i64)));
            }
            "roster-next" if self.picked.len() > PAGE_SIZE => {
                self.roster_page = (self.roster_page + 1) % self.picked.len().div_ceil(PAGE_SIZE);
            }
            "select" | "extend" | "same" | "extend-same" => {
                let extend = code.starts_with("extend");
                let target = self.ground(p);
                if self.blast {
                    self.cast(target, false);
                } else if let Some(k) = self.pending {
                    self.build(k, target);
                } else if self.assault || self.intent != Intent::Normal {
                    self.command(target, extend);
                } else {
                    self.select(a, p, extend, code.ends_with("same"));
                    self.refresh_selection();
                }
            }
            "order" | "append" | "map-order" | "map-append" => {
                if self.pending.is_some() || self.blast || self.page != Page::Main {
                    self.reset_mode();
                    self.hint = "Canceled".into();
                    return;
                }
                let target = if code.starts_with("map-") {
                    p.clamp()
                } else {
                    self.ground(p)
                };
                self.command(target, code.ends_with("append"));
            }
            "1" | "2" | "all-army" | "all-workers"
                if self.classic
                    || code.starts_with("all-")
                    || self.groups[if code == "1" { 7 } else { 8 }].is_empty() =>
            {
                self.reset_mode();
                self.picked = self
                    .bodies()
                    .into_iter()
                    .filter(|b| {
                        if code == "1" || code == "all-army" {
                            matches!(
                                b.kind,
                                Guard
                                    | Mystic
                                    | Champion
                                    | Oracle
                                    | Breaker
                                    | Mender
                                    | Ranger
                                    | Kite
                                    | Archer
                                    | Rider
                            )
                        } else {
                            b.kind == Worker
                        }
                    })
                    .map(|b| b.id)
                    .collect();
                self.refresh_selection();
                self.hint = if code == "1" || code == "all-army" {
                    "Army ready  ·  Press A and click to attack move"
                } else {
                    "Worker ready  ·  Right-click to gather, B Open build menu"
                }
                .into();
            }
            "1" | "2" | "save1" | "save2" | "save0" | "0" | "3" | "4" | "5" | "6" | "7" | "8"
            | "9" | "save3" | "save4" | "save5" | "save6" | "save7" | "save8" | "save9"
            | "add1" | "add2" | "add3" | "add4" | "add5" | "add6" | "add7" | "add8" | "add9"
            | "add0" => {
                let n = usize::from(code.as_bytes()[code.len() - 1] - b'0');
                if n == 0 && (self.debug || self.classic) {
                    if code == "0" && self.debug {
                        for id in self.picked.clone() {
                            if let Some(u) = self.edit(id) {
                                u.radius = u.kind.radius();
                            }
                        }
                    }
                    return;
                }
                let idx = match n {
                    0 => 9,
                    1 => 7,
                    2 => 8,
                    _ => n - 3,
                };
                self.reset_mode();
                if code.starts_with("add") {
                    for &id in &self.picked {
                        if !self.groups[idx].contains(&id) {
                            self.groups[idx].push(id);
                        }
                    }
                    self.hint = format!(
                        "Expanded group {} team  ·  {} units",
                        n,
                        self.groups[idx].len()
                    );
                } else if code.starts_with("save") {
                    self.groups[idx].clone_from(&self.picked);
                    self.hint = format!("Saved slot {} team  ·  {} units", n, self.picked.len());
                } else {
                    self.inspected = None;
                    self.picked.clone_from(&self.groups[idx]);
                    self.refresh_selection();
                    if repeat.is_some_and(|(slot, _)| slot == idx) && !self.picked.is_empty() {
                        let mut center = Pos::default();
                        let mut count = 0.;
                        for id in &self.picked {
                            if let Some(p) = self.world.get::<Pos>(*id) {
                                center.0 += p.0;
                                center.1 += p.1;
                                count += 1.;
                            }
                        }
                        if count > 0. {
                            self.center(Pos(center.0 / count, center.1 / count));
                        }
                    }
                    self.last_group = Some((idx, self.tick));
                    self.hint = format!("No. {} team  ·  {} units", n, self.picked.len());
                }
            }
            "backspace" => {
                let mut undone = 0;
                for id in self.picked.clone() {
                    if self
                        .edit(id)
                        .is_some_and(|unit| unit.orders.pop_back().is_some())
                    {
                        undone += 1;
                    }
                }
                self.hint = if undone == 0 {
                    "No pending orders".into()
                } else {
                    format!("Recalled {} last queued orders", undone)
                };
            }
            "swap-slot" | "give-slot"
                if (0.0..6.0).contains(&a.0)
                    && a.0.fract() == 0.
                    && (0.0..6.0).contains(&p.0)
                    && p.0.fract() == 0.
                    && p.1 == self.active as f64 =>
            {
                self.move_item(a.0 as usize, a.1, p.0 as usize, code == "give-slot");
            }
            "use" | "drop"
                if self.focused().is_some_and(|k| k.hero_index().is_some())
                    && (0.0..6.0).contains(&a.0)
                    && a.0.fract() == 0. =>
            {
                self.use_slot(a.0 as usize, code == "drop")
            }
            "take" if self.focused().is_some_and(|k| k.hero_index().is_some()) => {
                self.recover(a.0 as u32, false)
            }
            "c" => {
                for _ in 0..self.wilds.camps.len() {
                    let camp = self.wilds.camps[self.wilds.next];
                    self.wilds.next = (self.wilds.next + 1) % self.wilds.camps.len();
                    if !camp.seen_cleared {
                        self.center(camp.pos);
                        self.marker = Some((camp.pos, self.tick + 40));
                        self.hint = format!(
                            "{}  ·  Tier {} camp  ·  Press A and click to attack. Press G for loot.",
                            camp.name,
                            camp.tier + 1
                        );
                        break;
                    }
                    self.hint = "All camps cleared".into();
                }
            }
            "map" => self.center(p),
            "home" => {
                if let Some(keep) = self.bodies().into_iter().find(|b| b.kind == Keep) {
                    self.picked = vec![keep.id];
                    self.refresh_selection();
                    self.center(keep.pos);
                }
            }
            "n" => {
                for _ in 0..self.sites.len() {
                    let site = self.sites[self.next_site];
                    self.next_site = (self.next_site + 1) % self.sites.len();
                    if !site.claimed() {
                        self.center(site.pos);
                        self.marker = Some((site.pos, self.tick + 45));
                        self.hint = if site.known {
                            format!("{}  ·  {}", site.name, site.benefit())
                        } else {
                            "Unknown outpost. Right-click to dispatch and hold for 2 s after clearing.".into()
                        };
                        break;
                    }
                    self.hint = "All outposts held  ·  Rally and destroy the east keep".into();
                }
            }
            "pan" => {
                self.pan.0 += (a.0 - p.0) / (SCALE * self.zoom);
                self.pan.1 += (a.1 - p.1) / (DEPTH * self.zoom);
            }
            "wheel" => self.zoom_at(p, self.zoom * (1. - a.0 * 0.0025).clamp(0.84, 1.16)),
            "z" => {
                let zoom = if self.zoom > 1. {
                    0.65
                } else if self.zoom < 0.8 {
                    0.86
                } else {
                    1.10
                };
                self.zoom_at(CENTER, zoom);
            }
            "arrowleft" | "arrowright" | "arrowup" | "arrowdown" => match code.as_str() {
                "arrowleft" => self.pan.0 -= 0.85,
                "arrowright" => self.pan.0 += 0.85,
                "arrowup" => self.pan.1 -= 0.85,
                _ => self.pan.1 += 0.85,
            },
            "[" | "]" if self.debug => {
                for id in self.picked.clone() {
                    if let Some(u) = self.edit(id) {
                        u.radius = match code.as_str() {
                            "0" => u.kind.radius(),
                            "]" => (u.radius + 0.05).min(2.),
                            _ => (u.radius - 0.05).max(0.15),
                        };
                    }
                }
            }
            _ => self.invoke(&code),
        }
        let dx = HALF_X - 640. / (SCALE * self.zoom);
        let top = -HALF_Z + (360. - 49.) / (DEPTH * self.zoom);
        let bottom = HALF_Z - (544. - 360.) / (DEPTH * self.zoom);
        self.pan = Pos(self.pan.0.clamp(-dx, dx), self.pan.1.clamp(top, bottom));
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    #[test]
    fn the_pointer_stays_over_its_target_and_navigation_preserves_zoom() {
        let mut game = Battle::new();
        game.input("map", Pos::default(), Pos(0., 0.));
        let pointer = Pos(890., 200.);
        let before = game.ground(pointer);
        game.input("wheel", Pos(-36., 0.), pointer);
        assert!(game.zoom > 0.86);
        assert!(game.screen(before).dist(pointer) < 1e-8);
        let zoom = game.zoom;
        game.input("pan", pointer, Pos(750., 300.));
        assert!(game.screen(before).dist(Pos(750., 300.)) < 1e-8);
        for key in ["n", "f1", "home", "map"] {
            game.input(key, Pos::default(), Pos(0., 0.));
            assert_eq!(game.zoom, zoom);
        }
        for _ in 0..15 {
            game.input("wheel", Pos(125., 0.), CENTER);
        }
        assert_eq!(game.zoom, 0.62);
        game.input("map", Pos::default(), Pos(30., 18.));
        assert!(game.unproject(Pos(1280., 544.)).dist(Pos(HALF_X, HALF_Z)) < 1e-8);
        game.input("map", Pos::default(), Pos(-30., -18.));
        assert!(game.unproject(Pos(0., 49.)).dist(Pos(-HALF_X, -HALF_Z)) < 1e-8);
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;

    fn issue(game: &mut Battle, key: &str, p: Pos) {
        game.input(key, Pos::default(), p);
    }

    #[test]
    fn focus_climbs_towards_a_scouted_camp_and_waits_for_personal_sight() {
        let mut b = Battle::seeded(1);
        let hero = b.hero().unwrap();
        let target = b
            .bodies()
            .into_iter()
            .find(|u| {
                u.kind.neutral()
                    && b.blue.vision.sees(u.pos)
                    && !b.blue.vision.line(hero.pos, u.pos, false)
            })
            .unwrap();
        issue(&mut b, "c", Pos::default());
        let p = b.screen(target.pos);
        issue(&mut b, "order", p);
        assert_eq!(b.edit(hero.id).unwrap().order, Order::Focus(target.id));
        b.step();
        assert_ne!(b.hero().unwrap().pos, hero.pos);
        assert_eq!(b.edit(target.id).unwrap().hp, target.kind.max_hp());
        for _ in 0..170 {
            b.step();
        }
        assert!(b.hero().unwrap().pos.dist(hero.pos) > 5.);
        assert!(
            b.edit(target.id)
                .is_none_or(|u| u.hp < target.kind.max_hp())
        );
    }

    #[test]
    fn full_queues_report_individual_rejections_and_preserve_the_oldest_order() {
        let mut b = Battle::seeded(1);
        let hero = b.hero().unwrap().id;
        issue(&mut b, "map-order", Pos(-5., 0.));
        for i in 0..16 {
            issue(&mut b, "map-append", Pos(-5. + 0.1 * i as f64, 0.));
        }
        let before = b.edit(hero).unwrap().orders.clone();
        issue(&mut b, "map-append", Pos(0., 0.));
        assert!(b.hint.contains("Not queued"));
        assert_eq!(b.edit(hero).unwrap().orders, before);
        issue(&mut b, "1", Pos::default());
        issue(&mut b, "map-append", Pos(4., 0.));
        assert!(b.hint.contains("3 queued") && b.hint.contains("1 queues full"));
        assert_eq!(b.edit(hero).unwrap().orders, before);
        issue(&mut b, "backspace", Pos::default());
        assert_eq!(b.edit(hero).unwrap().orders.len(), 15);
        assert_eq!(b.edit(hero).unwrap().orders.front(), before.front());
    }

    #[test]
    fn repeated_group_recall_centers_only_on_the_second_press() {
        let mut b = Battle::seeded(11);
        issue(&mut b, "save4", Pos::default());
        issue(&mut b, "map", Pos(10., 0.));
        let before = b.pan;
        issue(&mut b, "4", Pos::default());
        assert_eq!(b.pan, before);
        issue(&mut b, "4", Pos::default());
        assert!(b.screen(b.hero().unwrap().pos).dist(CENTER) < 0.01);
    }

    #[test]
    fn formations_cross_the_bridge_without_changing_banks_or_losing_orders() {
        for n in [12, 18, 24, 30] {
            let mut b = Battle::seeded(77);
            b.picked.clear();
            for body in b.bodies().into_iter().filter(|v| v.kind.mobile()) {
                b.world.despawn(body.id);
            }
            for i in 0..n {
                let id = b.spawn(
                    Guard,
                    Pos(
                        if n == 30 { -9.5 } else { -7. } + f64::from(i / 4),
                        -1.5 + f64::from(i % 4),
                    ),
                );
                b.picked.push(id);
            }
            issue(&mut b, "map-order", Pos(5., 0.));
            for _ in 0..if n == 30 { 300 } else { 200 } {
                b.step();
                let units: Vec<_> = b
                    .bodies()
                    .into_iter()
                    .filter(|u| b.picked.contains(&u.id))
                    .collect();
                for (i, u) in units.iter().enumerate() {
                    assert!(crate::frontier::on_land(u.pos, u.radius));
                    assert!(
                        units[..i]
                            .iter()
                            .all(|other| other.pos.dist(u.pos) + 1e-6 >= other.radius + u.radius)
                    );
                }
            }
            assert_eq!(b.picked.len(), n as usize);
            for body in b.bodies().into_iter().filter(|u| b.picked.contains(&u.id)) {
                assert!(body.pos.0 > 1.5, "{}: {:?}", n, body.pos);
                assert_eq!(b.unit(body.id).unwrap().order, Order::Idle);
            }
        }
    }
}
