use crate::battle::{Battle, Body, Kind::*, Order, Pos};
use crate::frontier::{HALF_X, HALF_Z, HOME, landing};
use xrack_runtime::scene3d::ObjectId3D;

// Logical pixels per world unit. The stage uses an orthographic camera
// at (0, 30, 16), with a 16-unit vertical extent before zoom.
pub(crate) const SCALE: f64 = 720. / 16.;
pub(crate) const DEPTH: f64 = SCALE * 15. / 17.;
pub(crate) const HEIGHT: f64 = SCALE * 8. / 17.;
const CENTER: Pos = Pos(640., 296.);

impl Battle {
    fn center(&mut self, at: Pos) {
        self.pan = Pos(at.0, at.1 + (360. - CENTER.1) / (DEPTH * self.zoom));
    }
    fn zoom_at(&mut self, p: Pos, value: f64) {
        let at = self.unproject(p);
        self.zoom = value.clamp(0.62, 1.14);
        let new = self.unproject(p);
        self.pan.0 += at.0 - new.0;
        self.pan.1 += at.1 - new.1;
    }
    fn ground(&self, p: Pos) -> Pos {
        self.unproject(p).clamp()
    }
    pub fn screen(&self, p: Pos) -> Pos {
        Pos(
            640. + (p.0 - self.pan.0) * SCALE * self.zoom,
            360. + (p.1 - self.pan.1) * DEPTH * self.zoom,
        )
    }
    fn unproject(&self, p: Pos) -> Pos {
        Pos(
            (p.0 - 640.) / (SCALE * self.zoom) + self.pan.0,
            (p.1 - 360.) / (DEPTH * self.zoom) + self.pan.1,
        )
    }
    fn pick(&self, at: Pos, bodies: &[Body]) -> Option<Body> {
        bodies
            .iter()
            .filter(|b| {
                b.kind.friendly()
                    || self.vision.sees(b.pos)
                    || b.kind.resource() && self.vision.explored(b.pos)
            })
            .filter_map(|b| {
                let foot = self.screen(b.pos);
                let dx = (at.0 - foot.0).abs();
                let dy = (foot.1 - at.1).clamp(0., b.kind.height() * HEIGHT * self.zoom);
                let d = dx.hypot(at.1 - foot.1 + dy);
                (d < ((b.radius * SCALE + 4.) * self.zoom).max(12.))
                    .then_some((*b, (d * 10.) as u32))
            })
            .min_by_key(|(_, d)| *d)
            .map(|(b, _)| b)
    }
    fn select(&mut self, a: Pos, p: Pos, extend: bool) {
        let bodies = self.bodies();
        if !extend {
            self.picked.clear();
        }
        if a.dist(p) < 6. {
            if let Some(b) = self.pick(p, &bodies).filter(|b| b.kind.friendly()) {
                if self.picked.contains(&b.id) {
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
                let Pos(x, y) = self.screen(b.pos);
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
            "框选部队，或按 1 选择全军、按 2 选择工匠"
        } else {
            "右键移动、集火或采集。按住 Shift 追加指令。"
        }
        .into();
    }
    fn command(&mut self, p: Pos, queue: bool) {
        let at = self.screen(p);
        let bodies = self.bodies();
        let target = self.pick(at, &bodies);
        let units: Vec<ObjectId3D> = bodies
            .iter()
            .filter(|b| self.picked.contains(&b.id) && b.kind.mobile() && b.kind.friendly())
            .map(|b| b.id)
            .collect();
        if units.is_empty() {
            if let Some(id) = self.picked.iter().copied().find(|id| {
                self.world
                    .get(*id)
                    .is_some_and(|n| matches!(n.component().kind, Keep | Hall))
            }) {
                if let Some(u) = self.edit(id) {
                    u.rally = Some(landing(p, 0.43));
                }
                self.hint = "已设置新兵集结点".into();
                self.marker = Some((p, self.tick + 30));
                return;
            }
            self.hint = "请先选择可移动的单位".into();
            return;
        }
        let attack = std::mem::take(&mut self.assault);
        let mut text = if attack { "进攻移动" } else { "移动" };
        let cols = (units.len() as f64).sqrt().ceil() as usize;
        let rows = units.len().div_ceil(cols);
        for (i, id) in units.iter().enumerate() {
            let Some(u) = self.edit(*id) else {
                continue;
            };
            let goal = landing(
                Pos(
                    p.0 + ((i % cols) as f64 - (cols - 1) as f64 / 2.) * 0.88,
                    p.1 + ((i / cols) as f64 - (rows - 1) as f64 / 2.) * 0.88,
                ),
                u.radius,
            );
            let order = match target {
                Some(b) if b.kind.enemy() => {
                    text = "集中攻击";
                    Order::Focus(b.id)
                }
                Some(b) if b.kind.resource() && u.kind == Worker => {
                    text = if b.kind == Mine {
                        "开采赤金"
                    } else {
                        "采集铁木"
                    };
                    Order::Harvest(b.id)
                }
                Some(b) if !b.complete && u.kind == Worker => {
                    text = "协助建造";
                    Order::Build(b.id)
                }
                _ if attack => Order::AttackMove(goal),
                _ => Order::Move(goal),
            };
            if queue {
                u.enqueue(order);
            } else {
                u.command(order);
            }
        }
        self.marker = Some((p, self.tick + 15));
        self.hint = format!(
            "{}{}  ·  {} 人",
            if queue { "追加指令 · " } else { "" },
            text,
            units.len()
        );
    }

    fn reset_mode(&mut self) {
        self.pending = None;
        self.assault = false;
        self.blast = false;
    }
    pub fn input(&mut self, code: &str, a: Pos, p: Pos) {
        if ![a.0, a.1, p.0, p.1].iter().all(|x| x.is_finite()) {
            return;
        }
        let code = code.to_ascii_lowercase();
        match code.as_str() {
            "r" => {
                *self = Self::new();
                return;
            }
            "p" | " " => {
                self.paused = !self.paused;
                return;
            }
            "f3" | "i" => {
                self.debug = !self.debug;
                self.hint = if self.debug {
                    "碰撞范围  ·  [ / ] 调整选中半径  ·  0 重置  ·  I 关闭"
                } else {
                    "已关闭调试"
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
            "b" | "t" | "f" => {
                self.reset_mode();
                let k = match code.as_str() {
                    "b" => Hall,
                    "t" => Tower,
                    _ => Cabin,
                };
                if !self.afford(k) {
                    let (w, g) = k.cost();
                    self.hint = format!("{}需要 {} 木材、{} 赤金", k.name(), w, g);
                    return;
                }
                self.pending = Some(k);
                self.hint = format!("放置{}  ·  左键确认，右键或 Esc 取消", k.name());
            }
            "a" => {
                self.reset_mode();
                self.assault = true;
                self.hint = "选择进攻目的地，途中自动迎敌".into();
            }
            "e" => {
                self.reset_mode();
                if self.hero().is_none() || self.cooldowns[0] > 0 || self.mana < 30 || self.paused {
                    self.hint = "星落暂不可用，请检查法力、冷却和英雄状态".into();
                } else {
                    self.blast = true;
                    self.hint = "星落  ·  左键选择目标区域，右键取消".into();
                }
            }
            "d" => {
                self.reset_mode();
                self.cast(Pos::default(), true);
            }
            "f1" | "h" => {
                self.reset_mode();
                if let Some(hero) = self.hero() {
                    self.picked = vec![hero.id];
                    self.center(hero.pos);
                    self.hint = "守望者  ·  E 星落  ·  D 春潮".into();
                }
            }
            "u" => self.research(),
            "x" => self.cancel_training(),
            "escape" => {
                self.reset_mode();
                self.hint = "已取消".into();
            }
            "select" | "extend" => {
                let target = self.ground(p);
                if self.blast {
                    self.cast(target, false);
                } else if let Some(k) = self.pending {
                    self.build(k, target);
                } else if self.assault {
                    self.command(target, code == "extend");
                } else {
                    self.select(a, p, code == "extend");
                }
            }
            "order" | "append" | "map-order" | "map-append" => {
                if self.pending.is_some() || self.blast {
                    self.reset_mode();
                    self.hint = "已取消".into();
                    return;
                }
                let target = if code.starts_with("map-") {
                    p.clamp()
                } else {
                    self.ground(p)
                };
                self.command(target, code.ends_with("append"));
            }
            "1" | "2" => {
                self.reset_mode();
                self.picked = self
                    .bodies()
                    .into_iter()
                    .filter(|b| {
                        if code == "1" {
                            matches!(b.kind, Guard | Mystic | Champion)
                        } else {
                            b.kind == Worker
                        }
                    })
                    .map(|b| b.id)
                    .collect();
                self.hint = if code == "1" {
                    "全军待命  ·  按 A 后点击目的地，沿途迎敌"
                } else {
                    "工匠待命  ·  右键金矿或树林采集，B / F / T 建造"
                }
                .into();
            }
            "3" | "4" | "5" | "6" | "7" | "8" | "9" | "save3" | "save4" | "save5" | "save6"
            | "save7" | "save8" | "save9" => {
                let idx = usize::from(code.as_bytes()[code.len() - 1] - b'3');
                self.reset_mode();
                if code.starts_with("save") {
                    self.groups[idx].clone_from(&self.picked);
                    self.hint = format!("已保存第 {} 队  ·  {} 个单位", idx + 3, self.picked.len());
                } else {
                    self.picked.clone_from(&self.groups[idx]);
                    self.hint = format!("第 {} 队  ·  {} 个单位", idx + 3, self.picked.len());
                }
            }
            "s" => {
                self.reset_mode();
                for id in self.picked.clone() {
                    if let Some(u) = self.edit(id).filter(|u| u.kind.mobile()) {
                        u.command(Order::Halt);
                    }
                }
                self.hint = "原地待命  ·  已清空指令队列并停止自动攻击".into();
            }
            "w" => self.train(Worker),
            "q" => self.train(Guard),
            "m" => self.train(Mystic),
            "map" => self.center(p),
            "home" => self.center(HOME),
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
                            "未知据点  ·  右键派遣部队，清敌后驻留 2 秒".into()
                        };
                        break;
                    }
                    self.hint = "全部据点已控制  ·  集结部队攻破东堡".into();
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
            "[" | "]" | "0" if self.debug => {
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
            _ => {}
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
