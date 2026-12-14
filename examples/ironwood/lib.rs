mod battle;
mod frontier;
mod link;
mod orders;
mod routing;
mod terrain;
mod vision;
mod wilds;

use battle::{Battle, Kind, Order, Pos};
use ironwood_ui::{CampView, Effect, Figure, Ironwood, Landmark, Mark, PackSlot, Treasure};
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
    fn draw(&self, ui: &mut Ironwood) {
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
            self.vision.percent,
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
            self.wilds
                .bag
                .iter()
                .enumerate()
                .map(|(i, item)| PackSlot {
                    index: i as i64,
                    icon: item.map_or(-1, |v| v.relic as i64),
                    tier: item.map_or(0, |v| i64::from(v.tier)),
                    hint: item.map_or_else(
                        || "守望者背包  ·  空格".into(),
                        |v| format!("{}  ·  {}", v.relic.name(), v.relic.effect()),
                    ),
                })
                .collect(),
        );
        ui.set_treasures(
            self.wilds
                .drops
                .iter()
                .filter(|d| d.known || self.vision.sees(d.pos))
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
                .filter(|h| self.picked.contains(&h.id))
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
                        8.8 + height * 0.8 + self.wilds.sight() as f64,
                        3 * self.wilds.count(wilds::Relic::Hide)
                    )
                }),
        );
        ui.set_timer(format!(
            "{:02}:{:02}",
            self.tick / 1200,
            self.tick / 20 % 60
        ));
        let count = self.population() + usize::from(self.revival > 0);
        let cap = self.capacity();
        ui.set_treasury(format!("{count} / {cap}"));
        ui.set_stock_limit(cap.saturating_sub(count) as i64);
        ui.set_can_train(
            count < cap
                && self
                    .bodies()
                    .iter()
                    .any(|b| b.kind == Kind::Hall && b.complete),
        );
        ui.set_timber(i64::from(self.stock));
        ui.set_gold(i64::from(self.gold));
        ui.set_world_time(self.tick as f64 / 20.);
        ui.set_veil(self.vision.veil.clone());
        ui.set_mini(self.vision.map.clone());
        ui.set_hint(self.hint.clone());
        ui.set_raid(format!(
            "第 {} 波   ·   {} 秒后出发",
            self.tick / 700 + 1,
            35 - self.tick / 20 % 35
        ));
        ui.set_target(format!("攻破东堡    ◆    护盾 {} / 2", self.shields()));
        ui.set_mode(
            if self.blast {
                "e"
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
        ui.set_hero(if self.revival > 0 {
            format!("复苏中  {} 秒", self.revival.div_ceil(20))
        } else {
            format!("F1   守望者   Lv.{}", self.level())
        });
        ui.set_energy(f64::from(self.mana) / 100.);
        ui.set_experience(if self.level() == 5 {
            1.
        } else {
            f64::from(self.experience % 90) / 90.
        });
        let skill = |slot: usize, cost: u32| {
            if self.revival > 0 {
                "复苏中".into()
            } else if self.cooldowns[slot] > 0 {
                format!("{} 秒", self.cooldowns[slot].div_ceil(20))
            } else {
                format!("{cost} 法力")
            }
        };
        ui.set_blast_label(skill(0, 30));
        ui.set_heal_label(skill(1, 40));
        ui.set_can_blast(self.revival == 0 && self.cooldowns[0] == 0 && self.mana >= 30);
        ui.set_can_heal(self.revival == 0 && self.cooldowns[1] == 0 && self.mana >= 40);
        ui.set_upgrade_label(if self.research > 0 {
            format!("{} 秒", self.research.div_ceil(20))
        } else if self.tier == 3 {
            "满级".into()
        } else {
            "65 / 35".into()
        });
        let selected: Vec<_> = self
            .picked
            .iter()
            .filter_map(|&id| self.world.get(id))
            .map(|n| n.component())
            .collect();
        let primary = selected
            .iter()
            .copied()
            .find(|u| u.kind == Kind::Champion)
            .or_else(|| selected.first().copied());
        let rally = primary
            .and_then(|u| u.rally)
            .map(|p| self.screen(p))
            .unwrap_or(Pos(-500., -500.));
        ui.set_rally_x(rally.0);
        ui.set_rally_y(rally.1);
        ui.set_portrait(primary.map_or(11, |u| u.kind as i64));
        ui.set_selection(match primary {
            Some(u) if selected.len() == 1 => u.kind.name().into(),
            Some(_) => format!("混编部队   × {}", selected.len()),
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
                    + if u.kind.mobile() { self.tier * 4 } else { 0 }
                    + if u.kind == Kind::Champion {
                        (self.level() as i32 - 1) * 6 + self.wilds.attack()
                    } else {
                        0
                    }
            ),
            Some(_) => format!("生命 {hp} / {max}    锻造 {}", self.tier),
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
            Some(u) if u.kind == Kind::Champion => (
                format!(
                    "法力 {}    经验 {}/90",
                    self.mana,
                    if self.level() == 5 {
                        90
                    } else {
                        self.experience % 90
                    }
                ),
                if self.level() == 5 {
                    1.
                } else {
                    f64::from(self.experience % 90) / 90.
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
                        Order::Halt => "待命",
                        Order::Move(_) => "移动",
                        Order::AttackMove(_) => "进攻",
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
                self.vision.sees(Pos(x, z)).then_some(Effect {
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
                radius: (1. - (1. - phase).powi(5) * 0.6) * if fx.heal { 3.6 } else { 2.4 },
                kind: if fx.heal { 3 } else { 2 },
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
                        || self.vision.sees(pos)
                        || (k.resource() && self.vision.explored(pos))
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
                    }
                })
                .collect(),
        );
    }
}

/// The owner must outlive the event loop. Dropping it releases both signal slots.
pub fn launch(uhd: bool) -> (Ironwood, SceneScope) {
    launch_player(uhd, Battle::new(), None)
}

pub fn host(uhd: bool, port: u16) -> std::io::Result<(Ironwood, SceneScope)> {
    let game = Battle::new();
    let tx = link::serve(port, game.wilds.seed)?;
    Ok(launch_player(uhd, game, Some(tx)))
}

fn launch_player(
    uhd: bool,
    mut game: Battle,
    feed: Option<std::sync::mpsc::SyncSender<Event>>,
) -> (Ironwood, SceneScope) {
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);

    let mut landscape = Landscape::default();
    landscape.update(&game, &mut ui);
    game.draw(&mut ui);
    let mut feed = feed;
    let apply = Rc::new(RefCell::new(move |ui: &mut Ironwood, event: Event| {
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
