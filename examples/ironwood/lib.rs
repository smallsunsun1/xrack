mod battle;
mod commands;
mod director;
mod doctrine;
mod frontier;
mod heroes;
mod link;
mod orders;
mod quartermaster;
mod routing;
mod terrain;
mod vision;
mod wilds;

use battle::{Battle, Kind, Order, Pos};
use ironwood_ui::Squad;
use ironwood_ui::{
    CampView, CardEntry, Effect, Figure, Guide, Ironwood, Landmark, Mark, PackSlot, Remnant,
    Treasure,
};
#[cfg(feature = "live-ui")]
use ironwood_ui_live as ironwood_ui;
use link::Event;
use std::{cell::RefCell, rc::Rc};
use xrack_assets::{TerrainCell, TerrainStream};
use xrack_runtime::SceneScope;

const CELL_SIZE: f64 = 5.;

#[derive(Default)]
struct Landscape {
    cells: Option<TerrainStream<Vec<Figure>>>,
    view: Option<(Pos, f64)>,
}
impl Landscape {
    fn update(&mut self, game: &Battle, ui: &mut Ironwood) {
        let view = (game.pan, game.zoom);
        if self.view == Some(view) {
            return;
        }
        let mut keys = Vec::new();
        let cell = |coord: f64| (coord / CELL_SIZE).floor() as i64;
        let half_width = 14.3 / game.zoom + 1.5;
        let half_depth = 8. / game.zoom + 2.;
        for z in cell(game.pan.1 - half_depth)..=cell(game.pan.1 + half_depth) {
            for x in cell(game.pan.0 - half_width)..=cell(game.pan.0 + half_width) {
                keys.push(TerrainCell { x, z, lod: 0 });
            }
        }
        let cells = self
            .cells
            .get_or_insert_with(|| TerrainStream::new(128 * 1024));
        match cells.update(&keys, keys.len(), |cell| {
            let props = scenery(cell);
            let bytes = std::mem::size_of::<Vec<Figure>>()
                + props.capacity() * std::mem::size_of::<Figure>();
            Ok((props, bytes))
        }) {
            Ok(changed) => {
                self.view = Some(view);
                if changed {
                    ui.set_scenery(cells.cells().flat_map(|(_, v)| v.iter().cloned()).collect());
                }
            }
            Err(message) => ui.set_hint(message),
        }
    }
}

fn scenery(cell: TerrainCell) -> Vec<Figure> {
    let mut props = Vec::new();
    let mut add = |kind, x: f64, z: f64, size, yaw| {
        if (x / CELL_SIZE).floor() as i64 != cell.x || (z / CELL_SIZE).floor() as i64 != cell.z {
            return;
        }
        props.push(Figure {
            kind,
            x,
            z,
            altitude: terrain::elevation(Pos(x, z)),
            size,
            yaw,
            clip: String::new(),
            phase: 0.,
            radius: 0.,
            health: 0.,
            height: 0.,
            chosen: false,
            enemy: false,
            flash: false,
            warded: false,
            chilled: false,
            inspired: false,
        })
    };
    for i in 0..44 {
        let f = i as f64;
        let x = f * 1.42 - 30.5;
        add(
            12,
            x,
            -19.2 + f.sin() * 0.45,
            1.35 + 0.22 * f.cos(),
            f * 41.,
        );
        add(
            10 + i % 2,
            x,
            -17.9 + f.cos() * 0.38,
            1.25 + 0.44 * f.sin(),
            f * 76.,
        );
        add(
            10 + i % 2,
            x,
            18. + f.sin() * 0.40,
            1.42 + 0.46 * f.cos(),
            f * 65.,
        );
    }
    for j in 0..32 {
        let f = j as f64;
        for sign in [-1., 1.] {
            add(
                10 + j % 2,
                sign * (29.8 + 0.22 * f.cos()),
                f * 1.15 - 17.8,
                1.53 + 0.52 * f.sin(),
                f * 77.,
            );
        }
    }
    // Distant trees stand outside the navigation grid. Vary length and
    // spacing of each copse to break up the straight map edges.
    for i in 0..84 {
        let t = i as f64;
        let a = 1.86 * t;
        let x = (t - 41.5) * 0.74;
        for side in [-1., 1.] {
            add(
                10 + i % 2,
                x + 0.45 * a.cos(),
                side * (18.35 + 0.56 * a.sin()),
                1.72 + 0.62 * (7.74 * t + side).cos(),
                t * 73.,
            );
        }
    }
    for (x, z) in [
        (-18.7, 4.2),
        (-11.3, -4.8),
        (9., 3.9),
        (17.6, 2.),
        (-18.7, -2.5),
        (15.6, -5.2),
        (-20.35, 0.),
        (-22.6, -2.2),
        (-17.7, -3.4),
        (10., -11.75),
        (-10., -12.),
        (-5., -8.),
        (-11.5, 10.),
        (11., 12.),
    ] {
        for i in 0..7 {
            let t = f64::from(i) * 2.4;
            add(
                13,
                x + t.cos() * (0.72 + 0.05 * f64::from(i)),
                z + t.sin() * 0.7,
                0.75 + 0.5 * t.sin(),
                t * 62.,
            );
        }
    }
    props
}

impl Battle {
    fn order_position(&self, order: Order) -> Option<Pos> {
        match order {
            Order::Move(p) | Order::AttackMove(p) | Order::Patrol(_, p) => Some(p),
            Order::Focus(id) | Order::Harvest(id) | Order::Build(id) | Order::Follow(id) => {
                let node = self.world.get(id)?;
                let p = node.local().origin();
                let p = Pos(p.x, p.z);
                (!matches!(order, Order::Focus(_)) || self.blue.vision.sees(p)).then_some(p)
            }
            Order::Loot(id) => self.wilds.drops.iter().find(|d| d.id == id).map(|d| d.pos),
            Order::Idle | Order::Halt | Order::Hold => None,
        }
    }

    fn draw_orders(&self, ui: &mut Ironwood) {
        let mut guides = Vec::new();
        let mut note = String::new();
        let focus = self.focused();
        let lead = self
            .picked
            .iter()
            .filter_map(|id| self.world.get(*id))
            .filter(|node| node.component().kind.mobile())
            .max_by_key(|n| {
                (
                    Some(n.component().kind) == focus,
                    n.component().orders.len(),
                )
            });
        if let Some(node) = lead {
            let unit = node.component();
            let p = node.local().origin();
            let mut from = Pos(p.x, p.z);
            let mut budget = 60;
            for (i, order) in std::iter::once(&unit.order).chain(&unit.orders).enumerate() {
                let Some(dest) = self.order_position(*order) else {
                    continue;
                };
                let hostile = matches!(order, Order::AttackMove(_) | Order::Focus(_));
                let route = unit.route.waypoints().take_while(|_| {
                    i == 0 && matches!(order, Order::Move(_) | Order::AttackMove(_))
                });
                for goal in route.chain(std::iter::once(dest)) {
                    let count = (from.dist(goal) * self.zoom * 3.).ceil() as usize;
                    for j in 1..count.min(budget + 1) {
                        let t = j as f64 / count as f64;
                        let Pos(x, y) = self.screen(Pos(
                            from.0 + (goal.0 - from.0) * t,
                            from.1 + (goal.1 - from.1) * t,
                        ));
                        if (0.0..1280.).contains(&x) && (49.0..544.).contains(&y) {
                            guides.push(Guide {
                                x,
                                y,
                                label: String::new(),
                                hostile,
                            });
                        }
                        budget -= 1;
                    }
                    from = goal;
                }
                let Pos(x, y) = self.screen(dest);
                let label = if i > 0 {
                    i.to_string()
                } else if hostile {
                    "×".into()
                } else {
                    "◆".into()
                };
                guides.push(Guide {
                    x,
                    y,
                    label,
                    hostile,
                });
            }
            if !unit.orders.is_empty() {
                note = format!(
                    "排队  {} / 16    ·    退格撤回末条    S 停止",
                    unit.orders.len()
                );
            }
        }
        ui.set_guides(guides);
        ui.set_queue_note(note);
        let aim = self.ground(Pos(ui.get_aim_x(), ui.get_aim_y()));
        let reason = if self.blast {
            self.spell_error(aim)
        } else {
            self.pending.and_then(|kind| self.build_error(kind, aim))
        };
        ui.set_aim_error(reason.unwrap_or_default().into());
    }

    fn draw(&self, ui: &mut Ironwood) {
        self.draw_orders(ui);
        ui.set_darkness(self.night());
        ui.set_season(
            match self.tick % 3600 {
                1200..1600 => "黄昏",
                1600..2600 => "夜幕",
                2600..3000 => "黎明",
                _ => "白昼",
            }
            .into(),
        );
        ui.set_cue(if self.horn {
            3
        } else if self.fallen.iter().any(|f| f.age <= 1) {
            2
        } else if self.numbers.iter().any(|n| n.age == 0 && n.amount < 0) {
            1
        } else {
            0
        });
        ui.set_fallen(
            self.fallen
                .iter()
                .filter(|f| self.blue.vision.sees(f.pos))
                .map(|f| {
                    let t = (f64::from(f.age) / 9.).min(1.);
                    let sink = f64::from(f.age.saturating_sub(10)) / 8.;
                    Remnant {
                        kind: f.kind as i64,
                        x: f.pos.0,
                        z: f.pos.1,
                        yaw: f.yaw,
                        size: f.kind.size(),
                        floor: terrain::elevation(f.pos) + 0.16 * t - 0.72 * sink * sink,
                        tilt: -86. * t * t,
                    }
                })
                .collect(),
        );
        ui.set_paused(self.paused);
        ui.set_result(self.result.into());
        ui.set_debug(self.debug);
        ui.set_pan_x(self.pan.0);
        ui.set_pan_z(self.pan.1);
        ui.set_zoom(self.zoom);
        ui.set_ground_px(orders::DEPTH);
        ui.set_height_px(orders::HEIGHT);
        ui.set_map_scale(230. / (2. * frontier::HALF_X));
        ui.set_expedition(format!(
            "探索 {}%   ·   据点 {}/{}   N",
            self.blue.vision.percent,
            self.sites.iter().filter(|s| s.claimed()).count(),
            self.sites.len()
        ));
        ui.set_sites(
            self.sites
                .iter()
                .map(|s| Landmark {
                    x: s.pos.0,
                    z: s.pos.1,
                    altitude: terrain::elevation(s.pos),
                    kind: s.place as i64,
                    known: s.known,
                    claimed: s.claimed(),
                    progress: f64::from(s.held) / f64::from(frontier::Site::CAPTURE),
                    label: s.name.into(),
                })
                .collect(),
        );
        ui.set_hunt(format!(
            "营地 {}/6    C",
            self.wilds.camps.iter().filter(|c| c.seen_cleared).count()
        ));
        ui.set_camps(
            self.wilds
                .camps
                .iter()
                .map(|c| CampView {
                    x: c.pos.0,
                    z: c.pos.1,
                    altitude: terrain::elevation(c.pos),
                    tier: i64::from(c.tier),
                    known: c.known,
                    cleared: c.seen_cleared,
                    label: format!("{}   ·   {}级", c.name, c.tier + 1),
                })
                .collect(),
        );
        ui.set_pack(
            self.profile()
                .bag
                .iter()
                .enumerate()
                .map(|(i, item)| PackSlot {
                    index: i as i64,
                    icon: item.map_or(-1, |v| v.relic as i64),
                    tier: item.map_or(0, |v| i64::from(v.tier)),
                    hint: item.map_or_else(
                        || format!("{}背包  ·  空格", self.hero_name()),
                        |v| format!("{}  ·  {}", v.relic.name(), v.relic.effect()),
                    ),
                })
                .collect(),
        );
        ui.set_treasures(
            self.wilds
                .drops
                .iter()
                .filter(|d| d.known || self.blue.vision.sees(d.pos))
                .map(|d| Treasure {
                    x: d.pos.0,
                    z: d.pos.1,
                    altitude: terrain::elevation(d.pos),
                    left: self.screen(d.pos).0 - 33.,
                    top: self.screen(d.pos).1 + 11.,
                    serial: i64::from(d.id),
                    tier: i64::from(d.item.tier),
                    name: d.item.relic.name().into(),
                    icon: d.item.relic as i64,
                })
                .collect(),
        );
        ui.set_altitude_label(
            self.hero()
                .filter(|h| self.picked.contains(&h.id) && self.focused() == Some(h.kind))
                .map_or_else(String::new, |h| {
                    let height = terrain::elevation(h.pos);
                    format!(
                        "{}   视野 {:.1}   减伤 {}",
                        if height > 1. {
                            "高地"
                        } else if height > 0.1 {
                            "坡地"
                        } else {
                            "平地"
                        },
                        (8.8 + self.profile().sight() as f64) * (1. - 0.27 * self.night())
                            + height * 0.8,
                        self.profile().armor()
                    )
                }),
        );
        ui.set_timer(format!(
            "{:02}:{:02}",
            self.tick / 1200,
            self.tick / 20 % 60
        ));
        let count = self.population() + self.reserved();
        let cap = self.capacity();
        ui.set_treasury(format!("{count} / {cap}"));
        ui.set_timber(i64::from(self.blue.stock));
        ui.set_gold(i64::from(self.blue.gold));
        ui.set_world_time(self.tick as f64 / 20.);
        ui.set_veil(self.blue.vision.veil.clone());
        ui.set_mini(self.blue.vision.map.clone());
        ui.set_hint(self.hint.clone());
        ui.set_raid(format!(
            "第 {} 波   ·   {} 秒后集结",
            self.tick / director::PERIOD + 1,
            (director::PERIOD - self.tick % director::PERIOD).div_ceil(20)
        ));
        ui.set_target(format!("攻破东堡    ◆    护盾 {} / 2", self.shields()));
        ui.set_mode(
            if self.blast {
                "q"
            } else if self.assault {
                "a"
            } else {
                match self.pending {
                    Some(Kind::Hall) => "b",
                    Some(Kind::Tower) => "t",
                    Some(Kind::Cabin) => "f",
                    _ => "",
                }
            }
            .into(),
        );
        ui.set_cursor_radius(if self.blast {
            2.4
        } else {
            self.pending.map_or(0., Kind::radius)
        });
        ui.set_council(self.training.open);
        ui.set_selling(self.training.selling);
        ui.set_market(self.market_open());
        let focus = self.focused();
        let hero_selected = focus.is_some_and(|k| k.hero_index().is_some());
        ui.set_hero_selected(hero_selected);
        ui.set_frost(self.active == 1);
        ui.set_points(i64::from(self.profile().skill_points()));
        ui.set_command_title(match self.page {
            commands::Page::Build => "建造目录".into(),
            commands::Page::Skills => format!("技能点   {}", self.profile().skill_points()),
            commands::Page::Research => "兵营科技".into(),
            commands::Page::Main if hero_selected => "英雄属性".into(),
            commands::Page::Main => focus.map_or("等待选择", Kind::name).into(),
        });
        ui.set_commands(
            self.commands()
                .into_iter()
                .map(|c| {
                    let cooldown = match c.action {
                        commands::Action::Skill(i) if i != 2 => {
                            self.profile().cooldowns[i.min(2)].div_ceil(20)
                        }
                        _ => 0,
                    };
                    let badge = if cooldown > 0 {
                        format!("{cooldown}s")
                    } else if c.action == commands::Action::Menu(commands::Page::Skills)
                        && self.profile().skill_points() > 0
                    {
                        format!("+{}", self.profile().skill_points())
                    } else {
                        match c.blocked {
                            Some(reason) if reason.chars().count() > 4 => "未解锁".to_owned(),
                            Some(reason) => reason.to_owned(),
                            None => String::new(),
                        }
                    };
                    CardEntry {
                        slot: c.index as i64,
                        icon: c.icon,
                        key: c.key.into(),
                        cap: if c.key == "escape" {
                            "Esc".into()
                        } else {
                            c.key.to_ascii_uppercase()
                        },
                        title: c.name.into(),
                        note: c.blocked.map_or_else(
                            || c.note.clone(),
                            |reason| format!("{reason}  ·  {}", c.note),
                        ),
                        ready: c.blocked.is_none(),
                        badge,
                    }
                })
                .collect(),
        );
        let heroes = self.bodies();
        for (i, kind) in heroes::ROLES.into_iter().enumerate() {
            let profile = &self.blue.heroes[i];
            let body = heroes.iter().find(|u| u.kind == kind);
            let hp = body
                .and_then(|b| self.world.get(b.id))
                .map_or(0, |n| n.component().hp);
            let health = f64::from(hp) / f64::from(kind.max_hp());
            let mana = f64::from(profile.mana) / 100.;
            let title = if profile.revival > 0 {
                format!("复苏中  {} 秒", profile.revival.div_ceil(20))
            } else if body.is_none() {
                if self.oracle_waiting() {
                    "训练中".into()
                } else {
                    "未招募".into()
                }
            } else {
                format!(
                    "F{}   {}   Lv.{}",
                    i + 1,
                    if i == 0 { "守望者" } else { "霜语者" },
                    profile.level()
                )
            };
            if i == 0 {
                ui.set_hero(title);
                ui.set_health_one(health);
                ui.set_energy(mana);
            } else {
                ui.set_companion(title);
                ui.set_health_two(health);
                ui.set_mana_two(mana);
                ui.set_has_companion(
                    body.is_some() || profile.revival > 0 || self.oracle_waiting(),
                );
            }
        }
        ui.set_study_status(if let Some((study, ticks)) = self.blue.academy.project {
            if self.has_hall() {
                format!("{}  ·  {} 秒", study.name(), ticks.div_ceil(20))
            } else {
                "缺少兵营 · 暂停".into()
            }
        } else {
            format!("锻造   {}/3", self.blue.academy.forge)
        });
        let groups = self.subgroups();
        ui.set_mixed(groups.len() > 1);
        ui.set_roster_hint(if groups.len() > 1 {
            "Tab  切换分组".into()
        } else if hero_selected {
            format!("技能点  {}    [ K ]", self.profile().skill_points())
        } else {
            focus.map_or("", Kind::matchup).into()
        });
        ui.set_squads(
            groups
                .iter()
                .enumerate()
                .map(|(i, &kind)| {
                    let members = self
                        .picked
                        .iter()
                        .filter_map(|&id| self.world.get(id))
                        .filter(|n| n.component().kind == kind);
                    let count = members.count();
                    Squad {
                        idx: i as i64,
                        kind: kind as i64,
                        number: count as i64,
                        chosen: Some(kind) == focus,
                    }
                })
                .collect(),
        );
        let (a, b, c) = match focus {
            Some(k) if k.hero_index().is_some() => {
                let profile = self.profile();
                let status = self
                    .world
                    .iter()
                    .find(|(_, o)| o.component().kind == k)
                    .map(|(_, node)| node.component());
                let note = match status {
                    Some(u) if u.ward_time > 0 => {
                        format!("护盾 {}   {}s", u.barrier, u.ward_time.div_ceil(20))
                    }
                    Some(u) if u.inspiration > 0 => {
                        format!("战吼   {}s", u.inspiration.div_ceil(20))
                    }
                    _ => format!("背包   {} / 6", profile.bag.iter().flatten().count()),
                };
                (
                    format!("攻击距离   {:.1}", k.reach()),
                    format!(
                        "移速   {:.2}",
                        2.3 * (1. + profile.count(wilds::Relic::Boots) as f64 * 0.15)
                    ),
                    note,
                )
            }
            Some(Kind::Hall) => (
                "Y   科技研究".into(),
                "L   招募霜语者".into(),
                "J   训练破阵者".into(),
            ),
            Some(Kind::Keep) => (
                "W   训练工匠".into(),
                "F   指定集结点".into(),
                "X   撤销生产".into(),
            ),
            Some(Kind::Worker) => (
                "B   建造目录".into(),
                "G   采集资源".into(),
                "右键工地可协建".into(),
            ),
            Some(k) if k.mobile() => (
                "A   进攻移动".into(),
                "H   原地坚守".into(),
                "P   往返巡逻".into(),
            ),
            _ => ("1   全军".into(), "2   工匠".into(), "Home   主堡".into()),
        };
        let panel = match focus {
            Some(Kind::Worker) => [
                "工事  金 / 木",
                "兵营   35 / 60",
                "民居   10 / 35",
                "哨塔   25 / 45",
            ],
            Some(Kind::Hall) if self.page == commands::Page::Research => [
                "研究路线",
                "锻造 › 列阵 › 重构",
                "符文 › 灵泉",
                "X  撤回研究",
            ],
            Some(Kind::Hall) => [
                "训练  金 / 木",
                "铁卫   40 / 10",
                "术师   60 / 20",
                "破阵   75 / 30",
            ],
            Some(Kind::Keep) => [
                "领地指令",
                "招募工匠  25 金",
                "右键设集结点",
                "工匠可建造兵营",
            ],
            Some(Kind::Tower | Kind::Cabin) | None => {
                ["快速选择", "1    全军", "2    工匠", "Home    主堡"]
            }
            _ => [
                "兵 种 克 制",
                "步兵   ›   术师",
                "术师   ›   重装",
                "重装   ›   步兵",
            ],
        };
        ui.set_guide_title(panel[0].into());
        ui.set_guide_a(panel[1].into());
        ui.set_guide_b(panel[2].into());
        ui.set_guide_c(panel[3].into());
        ui.set_line_one(a);
        ui.set_line_two(b);
        ui.set_line_three(c);
        let selected: Vec<_> = self
            .picked
            .iter()
            .filter_map(|&id| self.world.get(id))
            .map(|n| n.component())
            .collect();
        let primary = selected
            .iter()
            .copied()
            .find(|u| Some(u.kind) == focus)
            .or_else(|| selected.first().copied());
        let rally = primary
            .and_then(|u| u.rally)
            .map(|p| self.screen(p))
            .unwrap_or(Pos(-500., -500.));
        ui.set_rally_x(rally.0);
        ui.set_rally_y(rally.1);
        ui.set_portrait(primary.map_or(-1, |u| u.kind as i64));
        ui.set_selection(match primary {
            Some(u) if selected.len() == 1 => u.kind.name().into(),
            Some(u) => format!(
                "{}  × {}",
                if self.subgroups().len() > 1 {
                    "混编部队"
                } else {
                    u.kind.name()
                },
                selected.len()
            ),
            None => "未选择单位".into(),
        });
        let hp: i32 = selected.iter().map(|u| u.hp).sum();
        let max: i32 = selected.iter().map(|u| u.kind.max_hp()).sum();
        ui.set_hp(f64::from(hp) / f64::from(max.max(1)));
        ui.set_detail(match primary {
            Some(u) if self.debug => format!("碰撞半径   {:.2}", u.radius),
            Some(u) if selected.len() == 1 && u.kind.power() > 0 => format!(
                "生命 {hp}/{max}   攻击 {}",
                u.kind.power()
                    + if u.inspiration > 0 { 12 } else { 0 }
                    + if u.kind.mobile() {
                        self.blue.academy.forge * 4
                    } else {
                        0
                    }
                    + if u.kind == self.active_kind() {
                        self.profile().bonus()
                    } else {
                        0
                    }
            ),
            Some(_) => format!("生命 {hp} / {max}    锻造 {}", self.blue.academy.forge),
            None => "拖动鼠标框选部队".into(),
        });
        let (status, progress) = match primary {
            Some(u) if u.remaining > 0 => (
                format!("建造中  {}%", 100 - u.remaining),
                1. - u.remaining as f64 / 100.,
            ),
            Some(u) if !u.queue.is_empty() => {
                let (k, t) = u.queue[0];
                (
                    format!("训练{}   ·   队列 {}", k.name(), u.queue.len()),
                    1. - t as f64 / 80.,
                )
            }
            Some(u) if u.kind == self.active_kind() => (
                format!(
                    "法力 {}    经验 {}/90",
                    self.profile().mana,
                    if self.level() == 5 {
                        90
                    } else {
                        self.profile().experience % 90
                    }
                ),
                if self.level() == 5 {
                    1.
                } else {
                    f64::from(self.profile().experience % 90) / 90.
                },
            ),
            Some(u) if u.kind == Kind::Worker && u.cargo > 0 => (
                format!(
                    "运送{}  {}",
                    if u.gold_cargo { "赤金" } else { "木材" },
                    u.cargo
                ),
                1.,
            ),
            Some(u) if !u.kind.mobile() => (
                if matches!(u.kind, Kind::Hall | Kind::Keep) {
                    "右键设置集结点".into()
                } else {
                    "驻地防御".into()
                },
                0.,
            ),
            Some(u) => (
                format!(
                    "{}   ·   待执行 {}",
                    match u.order {
                        Order::Idle => "警戒",
                        Order::Halt => "停止",
                        Order::Hold => "坚守",
                        Order::Patrol(..) => "巡逻",
                        Order::Move(_) => "移动",
                        Order::AttackMove(_) => "进攻",
                        Order::Follow(_) => "跟随",
                        Order::Focus(_) => "集火",
                        Order::Build(_) => "施工",
                        Order::Harvest(_) => "采集",
                        Order::Loot(_) => "拾取",
                    },
                    u.orders.len()
                ),
                0.,
            ),
            None => ("按 F1 定位英雄".into(), 0.),
        };
        ui.set_status(status);
        ui.set_progress(progress);
        let mut effects: Vec<_> = self
            .bolts
            .iter()
            .filter_map(|bolt| {
                let t = 1. - f64::from(bolt.flight) / 7.;
                let x = bolt.from.0 + (bolt.to.0 - bolt.from.0) * t;
                let z = bolt.from.1 + (bolt.to.1 - bolt.from.1) * t;
                self.blue.vision.sees(Pos(x, z)).then_some(Effect {
                    x,
                    altitude: terrain::elevation(bolt.from) * (1. - t)
                        + terrain::elevation(bolt.to) * t,
                    z: z - 0.64 - 1.4 * t * (1. - t),
                    radius: 0.11,
                    phase: 0.,
                    kind: i64::from(bolt.enemy),
                })
            })
            .collect();
        effects.extend(self.pulses.iter().map(|fx| {
            let phase = f64::from(fx.age) / 14.;
            Effect {
                x: fx.at.0,
                z: fx.at.1,
                altitude: terrain::elevation(fx.at),
                radius: (1. - (1. - phase).powi(5) * 0.6)
                    * if fx.ultimate {
                        4.8
                    } else if fx.heal {
                        3.6
                    } else {
                        2.4
                    },
                kind: if fx.frost {
                    4
                } else if fx.heal {
                    3
                } else {
                    2
                },
                phase,
            }
        }));
        ui.set_effects(effects);
        ui.set_marks(
            self.numbers
                .iter()
                .map(|n| Mark {
                    x: n.pos.0,
                    z: terrain::projected_z(n.pos),
                    text: format!("{:+}", n.amount),
                    heal: n.amount > 0,
                    phase: n.age as f64 / 16.,
                })
                .collect(),
        );
        let ping = self
            .marker
            .filter(|(_, end)| *end > self.tick)
            .map(|(p, _)| self.screen(p))
            .unwrap_or(Pos(-100., -100.));
        ui.set_beacon_x(ping.0);
        ui.set_beacon_y(ping.1);
        ui.set_glow(1.1 + (self.tick as f64 * 0.23).sin() * 0.35);
        ui.set_figures(
            self.world
                .iter()
                .filter(|(_, node)| {
                    let p = node.local().origin();
                    let pos = Pos(p.x, p.z);
                    let k = node.component().kind;
                    k.friendly()
                        || self.blue.vision.sees(pos)
                        || (k.resource() && self.blue.vision.explored(pos))
                })
                .map(|(id, node)| {
                    let pos = node.local().origin();
                    let u = node.component();
                    let k = u.kind;
                    let scale = 1. - u.remaining as f64 / 105.;
                    Figure {
                        kind: k as i64,
                        x: pos.x,
                        z: pos.z,
                        altitude: pos.y,
                        size: k.size()
                            * scale
                            * if k == Kind::Wood {
                                1.12 + 0.24 * (pos.x * 15.7 - pos.z * 2.71).sin()
                            } else {
                                1.
                            },
                        yaw: if k.mobile() {
                            u.yaw
                        } else if k == Kind::Wood {
                            pos.x * 225. + pos.z * 147.
                        } else if k == Kind::Citadel {
                            -32.
                        } else {
                            25.
                        },
                        clip: if k.mobile() {
                            u.motion.clip().into()
                        } else {
                            String::new()
                        },
                        phase: f64::from(u.phase) * 0.05,
                        radius: u.radius,
                        health: f64::from(u.hp) / f64::from(k.max_hp()),
                        height: k.height() * scale,
                        chosen: self.picked.contains(&id),
                        enemy: k.enemy(),
                        flash: u.flash > 0,
                        warded: u.barrier > 0,
                        chilled: u.chill > 0,
                        inspired: u.inspiration > 0,
                    }
                })
                .collect(),
        );
    }
}

/// The owner must outlive the event loop. Dropping it releases both signal slots.
pub fn launch(uhd: bool) -> (Ironwood, SceneScope) {
    launch_player(uhd, Battle::new(), None, None)
}

pub fn host(uhd: bool, port: u16) -> std::io::Result<(Ironwood, SceneScope)> {
    play(uhd, Some(port), None, None)
}

pub fn play(
    uhd: bool,
    port: Option<u16>,
    seed: Option<u64>,
    record: Option<&std::path::Path>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    let game = seed.map_or_else(Battle::new, Battle::seeded);
    let seed = game.wilds.seed;
    let file = record
        .map(|path| link::Tape::create(path, seed))
        .transpose()?;
    let feed = port.map(|port| link::serve(port, seed)).transpose()?;
    Ok(launch_player(uhd, game, feed, file))
}

pub fn resume(uhd: bool, path: &std::path::Path) -> std::io::Result<(Ironwood, SceneScope)> {
    let (mut game, mut tape) = link::Tape::open(path)?;
    while let Some(event) = tape.next_event()? {
        event.apply(&mut game);
    }
    Ok(launch_player(uhd, game, None, None))
}

pub fn replay(uhd: bool, path: &std::path::Path) -> std::io::Result<(Ironwood, SceneScope)> {
    let (game, tape) = link::Tape::open(path)?;
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    ui.set_spectator(true);
    let mut landscape = Landscape::default();
    landscape.update(&game, &mut ui);
    game.draw(&mut ui);
    let state = RefCell::new((game, tape, landscape));
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        let mut state = state.borrow_mut();
        let (game, tape, landscape) = &mut *state;
        let mut end = None;
        // Never advance more than one simulation step per playback frame.
        for _ in 0..128 {
            match tape.next_event() {
                Ok(Some(event)) => {
                    event.apply(game);
                    if event == Event::Step {
                        break;
                    }
                }
                Ok(None) => {
                    end = Some("回放结束".to_owned());
                    break;
                }
                Err(e) => {
                    end = Some(format!("回放中断 · {e}"));
                    break;
                }
            }
        }
        game.draw(ui);
        landscape.update(game, ui);
        if let Some(message) = end {
            ui.set_playing(false);
            ui.set_hint(message);
        }
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}

fn launch_player(
    uhd: bool,
    mut game: Battle,
    feed: Option<std::sync::mpsc::SyncSender<Event>>,
    mut record: Option<std::fs::File>,
) -> (Ironwood, SceneScope) {
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    // Resolve loose PCM files both in a signed .app and in Bazel runfiles.
    let app_assets = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("../Resources/assets")));
    let runfiles = std::env::current_dir()
        .ok()
        .map(|dir| dir.join("examples/ironwood/assets"));
    if let Some(path) = [app_assets, runfiles]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("horn.wav").is_file())
    {
        ui.set_sounds(format!("{}/", path.display()));
    }

    let mut landscape = Landscape::default();
    landscape.update(&game, &mut ui);
    game.draw(&mut ui);
    let mut feed = feed;
    let apply = Rc::new(RefCell::new(move |ui: &mut Ironwood, event: Event| {
        if let Some(file) = &mut record
            && let Err(e) = event.write(file)
        {
            record = None;
            eprintln!("Recording stopped: {e}");
            game.hint = "录像写入失败，已停止录制".into();
        }
        if feed.as_ref().is_some_and(|tx| tx.try_send(event).is_err()) {
            // Never omit an event and continue an already divergent replay.
            feed = None;
            eprintln!("Spectator disconnected. Continuing locally.");
        }
        event.apply(&mut game);
        game.draw(ui);
        landscape.update(&game, ui);
    }));
    let input = apply.clone();
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (code, x, y, tx, ty)| {
                if let Some(event) = Event::input(code, Pos(*x, *y), Pos(*tx, *ty)) {
                    input.borrow_mut()(ui, event);
                }
            }),
    );
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        apply.borrow_mut()(ui, Event::Step)
    }));
    ui.set_playing(true);
    (ui, scope)
}

/// Read-only observer. The local clock drains network input even while the host
/// has paused the match or is waiting on the results screen.
pub fn watch(uhd: bool, port: u16) -> std::io::Result<(Ironwood, SceneScope)> {
    let (seed, rx) = link::watch(port)?;
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    ui.set_spectator(true);
    let state = RefCell::new((Battle::seeded(seed), Landscape::default()));
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        let mut state = state.borrow_mut();
        let (game, landscape) = &mut *state;
        let mut disconnected = false;
        for _ in 0..64 {
            match rx.try_recv() {
                Ok(event) => event.apply(game),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        game.draw(ui);
        landscape.update(game, ui);
        if disconnected {
            ui.set_playing(false);
            ui.set_hint("观战连接已关闭".into());
        }
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}
