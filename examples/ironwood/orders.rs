use crate::battle::{Battle, Body, Kind::*, Order, Pos};
use xrack_runtime::scene3d::ObjectId3D;

impl Battle {
    pub fn screen(&self, p: Pos) -> Pos {
        Pos(
            640. + (p.0 - self.pan.0) * 45. * self.zoom,
            360. + (p.1 - self.pan.1) * 36. * self.zoom,
        )
    }
    fn ground(&self, p: Pos) -> Pos {
        Pos(
            (p.0 - 640.) / (45. * self.zoom) + self.pan.0,
            (p.1 - 360.) / (36. * self.zoom) + self.pan.1,
        )
        .clamp()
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
                let dy = (foot.1 - at.1).clamp(0., b.kind.height() * 27. * self.zoom);
                let d = dx.hypot(at.1 - foot.1 + dy);
                (d < ((b.radius * 45. + 4.) * self.zoom).max(18.)).then_some((*b, (d * 10.) as u32))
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
                    && y - 24. * self.zoom <= a.1.max(p.1)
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
                    u.rally = Some(p);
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
            let goal = Pos(
                p.0 + ((i % cols) as f64 - (cols - 1) as f64 / 2.) * 0.88,
                p.1 + ((i / cols) as f64 - (rows - 1) as f64 / 2.) * 0.88,
            )
            .clamp();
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
                    self.pan = Pos(hero.pos.0, hero.pos.1 + 1.6);
                    self.zoom = 1.48;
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
            "map" => {
                self.zoom = self.zoom.max(1.28);
                self.pan = Pos(p.0, p.1 + 1.4);
            }
            "z" => {
                self.zoom = if self.zoom > 1.55 {
                    0.98
                } else if self.zoom < 1.2 {
                    1.28
                } else {
                    1.72
                };
                if let Some(b) = self.bodies().iter().find(|b| self.picked.contains(&b.id)) {
                    self.pan = Pos(b.pos.0, b.pos.1 + 1.45);
                }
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
        let dx = 19. - 14.2 / self.zoom;
        let top = -10. + 8.6 / self.zoom;
        let bottom = 9.5 - 5.4 / self.zoom;
        self.pan = Pos(self.pan.0.clamp(-dx, dx), self.pan.1.clamp(top, bottom));
    }
}
