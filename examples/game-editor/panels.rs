//! Authoring panels present the same data used by the running systems.
use crate::{Editor, invalid};
use std::io;
use studio_ui::{Entry, RuleCard, Studio};
use xrack_ecs::{FieldEdit, ListEdit};
use xrack_game::{
    animation::{Animator, Player},
    brain::{Brain, Condition, Decision, Task},
    combat::{Attributes, Skill, Vitals},
    map::WorldMap,
};

#[derive(Default)]
pub(super) struct Panels {
    pub review: super::review::Review,
    pub mode: u8,
    pub detached: bool,
    selected_frame: Option<u64>,
    render_stage: usize,
    pub last_view: Option<xrack_runtime::RenderStats3D>,
    pub capture: crate::profiler::Capture,
    pub graph: super::nodes::Selection,
    pub xr: super::logic::Canvas,
    pub rule: usize,
    pub asset: usize,
    pub scene_page: usize,
}
pub(super) fn condition(c: Condition) -> String {
    match c {
        Condition::Always => "总是".into(),
        Condition::Ready => "技能就绪".into(),
        Condition::InRange => "目标在范围".into(),
        Condition::LowHealth(n) => format!("生命低于 {n}%"),
        Condition::After(n) => format!("第 {n} 帧后"),
    }
}
pub(super) fn task(t: Task) -> &'static str {
    match t {
        Task::Wait => "等待",
        Task::Seek => "接近目标",
        Task::Withdraw => "远离目标",
        Task::Cast => "施放技能",
    }
}
fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    } else {
        s.to_owned()
    }
}
fn brain(map: &WorldMap, id: u32) -> Option<Brain> {
    super::play::read(map, id, "Brain")
}

impl Editor {
    pub(super) fn panel_action(&mut self, action: &str, a: [f64; 2]) -> io::Result<&'static str> {
        let index = a[0] as usize;
        match action {
            "sample" | "peak" | "follow" if self.panels.mode == 3 => {
                let session = self.session.as_ref().ok_or_else(|| invalid("请先试玩"))?;
                self.panels.selected_frame = match action {
                    "sample" => session
                        .runtime
                        .history
                        .samples()
                        .find(|s| s.frame == a[0] as u64),
                    "peak" => session.runtime.history.slowest_cpu(),
                    _ => None,
                }
                .map(|s| s.frame);
                return Ok("已更新性能时间轴");
            }
            "panel" => {
                self.panels.mode = if self.panels.mode == index as u8 {
                    0
                } else {
                    index.min(4) as u8
                };
                self.panels.rule = 0;
                if self.panels.mode == 2 {
                    self.properties = true;
                    self.catalog = false;
                    self.inspector.select_component("Brain")?;
                }
                if self.panels.mode == 4 {
                    self.properties = true;
                    self.catalog = false;
                    self.inspector.select_component("Animator")?;
                }
            }
            "render-graph" if matches!(self.panels.mode, 3 | 7) => {
                self.panels.mode = if self.panels.mode == 3 { 7 } else { 3 };
            }
            "render-node" if self.panels.mode == 7 => {
                self.panels.render_stage = index.saturating_sub(1);
            }
            "close-panel" => self.panels.mode = 0,
            "scene-page" => {
                self.panels.scene_page = self.panels.scene_page.saturating_add_signed(a[0] as isize)
            }
            "open-scene" => {
                self.switch_level(index)?;
                self.panels.mode = 0;
            }
            "browse-asset" => {
                let len = self.assets.len().max(1) as i64;
                self.panels.asset =
                    (self.panels.asset as i64 + a[0] as i64).rem_euclid(len) as usize;
            }
            "bind-asset" if self.session.is_none() => {
                let key = self
                    .assets
                    .keys()
                    .nth(self.panels.asset)
                    .cloned()
                    .ok_or_else(|| invalid("请先拖入模型"))?;
                let ids = self.targets(self.selected.ok_or_else(|| invalid("请先选择对象"))?);
                self.doc.edit(|m| {
                    for id in ids {
                        self.inspector.update(
                            m,
                            id,
                            "Visual",
                            Some(FieldEdit::Set("model", &key)),
                        )?;
                    }
                    Ok::<_, io::Error>(())
                })?;
                self.inspector.select_component("Visual")?;
                self.properties = true;
                self.panels.mode = 0;
            }
            "logic-view" => {
                self.panels.mode = 2;
                self.properties = true;
                self.inspector.select_component("Brain")?;
            }
            "animation-view" => {
                self.panels.mode = 4;
                self.properties = true;
                self.inspector.select_component("Animator")?;
            }
            "tune" => {
                self.properties = true;
                self.catalog = false;
                let name = match index {
                    5 => "EffectChain",
                    6 => "StatSheet",
                    1 => "Attributes",
                    2 => "Skill",
                    3 => "Behavior",
                    4 => "Animator",
                    _ => "Brain",
                };
                self.inspector.select_component(name)?;
                if name == "Animator" {
                    self.inspector.select_page(a[1] as usize / 3);
                }
            }
            "rule" | "condition" | "task" | "enable-rule" | "add-rule" | "remove-rule"
            | "raise-rule" | "lower-rule" => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("请先在场景树中选择对象"))?;
                self.properties = true;
                self.inspector.select_component("Brain")?;
                let map = self
                    .session
                    .as_ref()
                    .map_or(self.doc.current(), |s| &s.scene);
                let count = brain(map, id).map_or(0, |b| b.rules.len());
                let mut slot = if matches!(action, "rule" | "condition" | "task" | "enable-rule") {
                    index
                } else {
                    self.panels.rule
                };
                if action != "rule" {
                    if self.session.is_some() {
                        return Err(invalid("停止试玩后可以编辑行为树"));
                    }
                    let mut edits = Vec::new();
                    let field;
                    match action {
                        "add-rule" if count == 0 => {
                            slot = 0;
                            edits.push(FieldEdit::Set("rules.len", "1"));
                            edits.push(FieldEdit::Set("rules[0].enabled", "true"));
                        }
                        "add-rule" => {
                            slot = count;
                            edits.push(FieldEdit::List("rules", ListEdit::Insert(count)));
                            field = format!("rules[{slot}].enabled");
                            edits.push(FieldEdit::Set(&field, "true"));
                        }
                        "remove-rule" if slot < count => {
                            edits.push(FieldEdit::List("rules", ListEdit::Remove(slot)));
                            slot = slot.min(count.saturating_sub(2));
                        }
                        "raise-rule" | "lower-rule" => {
                            let to = if action == "raise-rule" {
                                slot.checked_sub(1)
                            } else {
                                slot.checked_add(1)
                            }
                            .filter(|n| *n < count)
                            .ok_or_else(|| invalid("规则已经在边界"))?;
                            edits.push(FieldEdit::List("rules", ListEdit::Move { from: slot, to }));
                            slot = to;
                        }
                        "condition" | "task" | "enable-rule" if slot < count => {
                            let key = if action == "enable-rule" {
                                "enabled"
                            } else {
                                action
                            };
                            field = format!("rules[{slot}].{key}");
                            edits.push(FieldEdit::Adjust(&field, 1));
                        }
                        _ => return Err(invalid("无效规则")),
                    }
                    self.doc
                        .edit(|map| self.inspector.edit_many(map, id, "Brain", &edits))?;
                }
                self.panels.rule = slot;
                let map = self
                    .session
                    .as_ref()
                    .map_or(self.doc.current(), |s| &s.scene);
                let fields = map.scene.components(id).and_then(|d| d.get("Brain"));
                let inspection = self
                    .inspector
                    .registry()
                    .inspect_fields("Brain", fields, None)
                    .map_err(io::Error::other)?;
                let prefix = format!("rules[{slot}].");
                let row = inspection
                    .iter()
                    .position(|(p, _, _)| p.starts_with(&prefix))
                    .unwrap_or(0);
                self.inspector.select_page(row / 3);
            }
            _ => return Err(invalid("此操作仅在编辑模式可用")),
        }
        if let Some(s) = &mut self.session {
            s.runtime
                .set_profiling(self.panels.mode == 3 || self.panels.detached);
        }
        Ok("已更新视图")
    }

    pub(super) fn draw_panel(&mut self, ui: &mut Studio) {
        let state = &mut self.panels;
        let levels = &self.levels;
        let count = levels.catalog.names().len();
        if state.detached != (ui.get_detached() || ui.get_profile_open()) {
            state.detached = ui.get_detached() || ui.get_profile_open();
            if let Some(session) = self.session.as_mut() {
                session
                    .runtime
                    .set_profiling(state.detached || state.mode == 3);
            }
        }
        let view = ui.get_view_sample();
        if self.session.is_none() {
            state.last_view = None;
        } else if view.valid && view.revision == ui.get_sample_revision() {
            state.last_view = Some(view);
        }
        ui.set_panel(state.mode as i64);
        let latest = self.session.as_ref().and_then(|s| s.sample.as_ref());
        let detailed = ui.get_profile_open();
        if detailed || state.mode == 3 || state.detached {
            state.capture.collect(ui, latest, state.last_view.as_ref());
        }
        ui.set_sample_revision(latest.map_or(0, |s| {
            1 + (s.time.tick / if detailed { 1 } else { 30 }) as i64
        }));
        let mut sample = latest;
        if state.mode == 3 || state.detached {
            let history: Vec<_> = self
                .session
                .iter()
                .flat_map(|s| s.runtime.history.samples())
                .collect();
            let pinned = history
                .iter()
                .copied()
                .find(|s| Some(s.frame) == state.selected_frame);
            if pinned.is_none() {
                state.selected_frame = None;
            }
            sample = pinned.or(latest);
            let peak = history
                .iter()
                .map(|s| s.simulation + s.extraction)
                .max()
                .unwrap_or_default()
                .as_secs_f64()
                .max(1e-9);
            ui.set_timeline(
                history
                    .iter()
                    .enumerate()
                    .map(|(i, s)| studio_ui::FrameBar {
                        index: i as i64,
                        frame: s.frame as i64,
                        fraction: (s.simulation + s.extraction).as_secs_f64() / peak,
                        active: sample.is_some_and(|f| f.frame == s.frame),
                    })
                    .collect(),
            );
            ui.set_following(state.selected_frame.is_none());
        }
        if state.mode == 3 || state.detached {
            ui.set_graphics_info(state.last_view.as_ref().map_or_else(
                || "进入 3D 试玩后采集视口统计".into(),
                |v| {
                    let gpu = if v.gpu_valid {
                        format!("{:.3} ms", v.gpu_nanos as f64 / 1e6)
                    } else {
                        "暂无时间戳".to_owned()
                    };
                    format!(
                        "视口帧 {}   ·   GPU {}   ·   绘制 {} 次   ·   网格与纹理 {:.2} MiB",
                        v.frame,
                        gpu,
                        v.draw_calls,
                        (v.cached_mesh_bytes + v.cached_texture_bytes) as f64 / 1048576.
                    )
                },
            ));
            ui.set_frame_info(sample.map_or_else(
                || "试玩后显示运行时统计".into(),
                |s| {
                    format!(
                        "步进 {}   ·   模拟 {} µs   ·   提取 {} µs   ·   网络收发 {} / {} B",
                        s.time.tick,
                        s.simulation.as_micros(),
                        s.extraction.as_micros(),
                        s.network.read_bytes,
                        s.network.written_bytes
                    )
                },
            ));
        }
        ui.set_pool_info(
            self.session
                .as_ref()
                .and_then(|s| {
                    let stats = s
                        .runtime
                        .app
                        .world
                        .resource::<super::play::SessionStats>()?;
                    Some(format!(
                        "生成 {}   回收 {}   复用 {}   施放 {}   击败 {}",
                        stats.spawned,
                        stats.retired,
                        s.pool.reused(),
                        stats.casts,
                        stats.defeats
                    ))
                })
                .unwrap_or_default(),
        );
        ui.set_scene_label(format!(
            "{}   {}/{}",
            short(&levels.catalog.names()[levels.index], 9),
            levels.index + 1,
            count
        ));
        ui.set_many_scenes(count > 1);
        let runtime = self.session.as_ref();
        let map = runtime.map_or(self.doc.current(), |s| &s.scene);
        let selected = self.selected.unwrap_or(0);
        let entity = runtime.and_then(|s| s.entity(selected));
        let world = runtime.map(|s| &s.runtime.app.world);
        let player = runtime.and_then(|s| s.hero());
        let hero = world.zip(player);
        ui.set_has_skill(hero.is_some_and(|(w, id)| w.has::<Skill>(id)));
        let result = hero.and_then(|(w, id)| {
            let skill = w.get::<Skill>(id)?;
            if !w.get::<Vitals>(id)?.alive() {
                return Some("角色已倒下");
            }
            if skill.kind == xrack_game::combat::SkillKind::Damage
                && let Some(target) = skill.target.id().and_then(|key| runtime?.entity(key))
                && w.get::<Vitals>(target).is_some_and(|v| !v.alive())
            {
                return Some("试炼完成");
            }
            None
        });
        ui.set_result(result.unwrap_or("").into());
        ui.set_hero_info(
            hero.and_then(|(w, id)| {
                let v = w.get::<Vitals>(id)?;
                let stats = w.get::<Attributes>(id)?;
                Some(format!(
                    "生命 {}/{}    法力 {}    护盾 {}    {}",
                    v.health,
                    stats.health,
                    v.mana,
                    v.shield.amount,
                    if !v.alive() {
                        "已倒下 · R 重来".into()
                    } else if v.cooldown > 0 {
                        format!("冷却 {:.1}s", v.cooldown as f64 / 50.)
                    } else {
                        "技能就绪".into()
                    }
                ))
            })
            .unwrap_or_default(),
        );
        ui.set_recent(
            runtime
                .and_then(|s| s.log.front())
                .cloned()
                .unwrap_or_default(),
        );
        if state.mode == 0 && !state.detached {
            return;
        }
        if state.mode == 1 {
            state.scene_page = state.scene_page.min((count - 1) / 7);
            ui.set_scene_page(format!("{}/{}", state.scene_page + 1, count.div_ceil(7)));
            ui.set_levels(
                levels
                    .catalog
                    .names()
                    .iter()
                    .enumerate()
                    .skip(state.scene_page * 7)
                    .take(7)
                    .enumerate()
                    .map(|(slot, (i, name))| {
                        let dirty = if levels.index == i {
                            self.doc.dirty()
                        } else {
                            levels.parked.get(&i).is_some_and(|d| d.doc.dirty())
                        };
                        Entry {
                            slot: slot as i64,
                            key: i as i64,
                            label: format!(
                                "{}  {}{}",
                                if levels.catalog.entry() == i {
                                    "★"
                                } else {
                                    "◇"
                                },
                                short(name, 15),
                                if dirty { "  •" } else { "" }
                            ),
                            chosen: i == levels.index,
                        }
                    })
                    .collect(),
            );
            let file = self.assets.iter().nth(state.asset);
            ui.set_browser_title(file.map_or_else(
                || "暂无模型".into(),
                |(k, _)| {
                    format!(
                        "{} / {}   {}",
                        state.asset + 1,
                        self.assets.len(),
                        short(k, 19)
                    )
                },
            ));
            let mut dependencies = Vec::new();
            if let Some((k, mesh)) = file {
                for (i, doc) in (0..count).map(|i| {
                    (
                        i,
                        if i == levels.index {
                            self.doc.current()
                        } else {
                            levels.parked[&i].doc.current()
                        },
                    )
                }) {
                    let uses = doc
                        .objects
                        .iter()
                        .filter(|p| {
                            let visual = super::play::visual(doc, p.id);
                            visual
                                .as_ref()
                                .and_then(|v| v.model.key())
                                .unwrap_or(&p.kind)
                                == k.as_str()
                        })
                        .count();
                    if uses != 0 {
                        dependencies.push(format!(
                            "{}   →   {uses} 个对象",
                            short(&levels.catalog.names()[i], 16)
                        ));
                    }
                }
                if let Some(source) = self.sources.source(k) {
                    for path in &source.inputs {
                        let n = self.sources.affected(path).count();
                        dependencies.push(format!(
                            "{} {}  ·  {} 个模型",
                            if path == &source.file { "◆" } else { "└" },
                            short(&path.file_name().unwrap_or_default().to_string_lossy(), 24),
                            n
                        ));
                    }
                }
                let clips = mesh.animation_clip_selectors().snapshot();
                if !clips.is_empty() {
                    dependencies.push(format!("动画  {}", clips.join("  ")));
                }
            }
            ui.set_asset_details(dependencies.join("\n"));
            let model = file.map(|(_, v)| v.clone()).unwrap_or_default();
            let bounds = model.bounds();
            let size = bounds.size();
            let k = if bounds.valid() {
                2.6 / size.x.max(size.y).max(size.z).max(0.001)
            } else {
                1.
            };
            ui.set_browser_scale(k);
            ui.set_browser_x(-bounds.center().x * k);
            ui.set_browser_y(-bounds.center().y * k);
            ui.set_browser_z(-bounds.center().z * k);
            ui.set_browser_model(model);
        }
        ui.set_panel_actor(map.objects.iter().find(|p| p.id == selected).map_or_else(
            || "未选择对象".into(),
            |p| format!("#{}   {}", p.id, short(&p.kind, 22)),
        ));
        if state.mode == 10 {
            levels.blueprints.display(ui, map, selected);
            state.xr.draw(
                ui,
                map,
                selected,
                runtime,
                self.inspector.registry(),
                runtime
                    .and_then(|s| s.transient_marks.get(&selected))
                    .or_else(|| {
                        self.prefs
                            .blueprints
                            .get(&levels.catalog.names()[levels.index])
                            .and_then(|scene| scene.get(&selected))
                    }),
            );
        }
        if state.mode == 7 {
            render_graph(ui, state.render_stage);
            return;
        }
        if matches!(state.mode, 5 | 6 | 9) {
            super::nodes::draw(
                ui,
                map,
                selected,
                state.mode,
                &mut state.graph,
                runtime,
                self.motion_monitor.cursor,
            );
            if state.mode == 6 {
                self.motion_monitor
                    .publish(ui, runtime, levels.index, selected, state.graph.node);
            }
        }
        let state_pair = world.zip(entity);
        if state.mode == 2 {
            let connected = map
                .scene
                .components(selected)
                .is_some_and(|d| d.contains_key("DecisionGraph"));
            let plan = brain(map, selected).unwrap_or_else(|| Brain {
                rules: Vec::new(),
                ..Default::default()
            });
            let active = state_pair
                .and_then(|(w, e)| w.get::<Decision>(e))
                .and_then(|d| d.active);
            let page = state.rule.min(plan.rules.len().saturating_sub(1)) / 4;
            ui.set_rule_status(format!(
                "{}{} 条规则   ·   {}/{}",
                if connected { "备用 · " } else { "" },
                plan.rules.len(),
                page + 1,
                plan.rules.len().div_ceil(4).max(1)
            ));
            ui.set_rules(
                plan.rules
                    .iter()
                    .enumerate()
                    .skip(page * 4)
                    .take(4)
                    .enumerate()
                    .map(|(slot, (i, r))| RuleCard {
                        slot: slot as i64,
                        index: i as i64,
                        condition: condition(r.condition),
                        task: task(r.task).into(),
                        enabled: r.enabled,
                        chosen: i == state.rule,
                        running: !connected && active == Some(i),
                    })
                    .collect(),
            );
        }
        if state.mode == 3 || state.detached {
            let mut lines = Vec::new();
            if let Some(s) = runtime {
                let mut list = sample.filter(|f| !f.systems.is_empty()).map_or_else(
                    || s.runtime.app.schedule.timings().to_vec(),
                    |f| f.systems.clone(),
                );
                list.sort_by_key(|t| std::cmp::Reverse(t.elapsed));
                for t in list.iter().take(8) {
                    lines.push(format!(
                        "{:<23} {:>7.1} µs  {}",
                        t.name,
                        t.elapsed.as_secs_f64() * 1e6,
                        if t.skipped {
                            "跳过".into()
                        } else {
                            t.rows.map_or(String::new(), |n| format!("{n} 行"))
                        }
                    ));
                }
                ui.set_event_log(s.log.iter().take(6).cloned().collect::<Vec<_>>().join("\n"));
            } else {
                ui.set_event_log("开始试玩后记录事件".into());
            }
            ui.set_timings(if lines.is_empty() {
                "试玩后运行一帧以采样".into()
            } else {
                lines.join("\n")
            });
            let data = if let Some((w, e)) = state_pair {
                let mut rows = w
                    .inspect(e)
                    .iter()
                    .map(|c| c.name.rsplit("::").next().unwrap_or(c.name).to_owned())
                    .collect::<Vec<_>>();
                rows.sort();
                format!(
                    "{} 个实体   ·   {} 个组件\n{}",
                    w.len(),
                    rows.len(),
                    rows.join("  ")
                )
            } else {
                format!(
                    "{} 个场景对象\n{}",
                    map.objects.len(),
                    map.scene
                        .components(selected)
                        .map(|d| d.keys().cloned().collect::<Vec<_>>().join("  "))
                        .unwrap_or_default()
                )
            };
            ui.set_entity_info(data);
        }
        if state.mode == 4 {
            let config = super::play::read::<Animator>(map, selected, "Animator");
            let fields = config
                .as_ref()
                .map(|a| [&a.idle, &a.travel, &a.cast, &a.hurt, &a.fallen].map(|s| short(s, 13)))
                .unwrap_or_default();
            ui.set_clips(fields.to_vec());
            if let Some((w, e)) = state_pair
                && let Some(p) = w.get::<Player>(e)
                && let Some(a) = config.as_ref()
            {
                let blend = p.sample_graph(
                    a,
                    w.get::<xrack_game::graph::MotionGraph>(e),
                    std::time::Duration::from_millis(20),
                );
                ui.set_animation_status(format!(
                    "{:?}  ·  {} 帧      {}  →  {}      混合 {:.0}%",
                    p.state,
                    p.ticks,
                    blend.source,
                    if blend.target.is_empty() {
                        "—"
                    } else {
                        blend.target
                    },
                    100. * blend.blend
                ));
                ui.set_pose(format!("{:?}", p.state));
            } else {
                ui.set_pose(String::new());
                ui.set_animation_status(if config.is_some() {
                    "选择节点可编辑对应动作片段".into()
                } else {
                    "请先挂载 Animator 组件".into()
                });
            }
        }
    }
}

/// Follow the actual stage DAG. The layout is fixed so the inspector remains
/// stable while captures or partial submissions change counts.
fn render_graph(ui: &mut Studio, selected: usize) {
    use Stage::*;
    use xrack_painter::renderer::graph::{Stage, submission_order};
    let card = |stage| match stage {
        Upload => (24, 22, "图像上传"),
        Rounded => (208, 22, "圆角遮罩"),
        OpacitySource => (388, 22, "透明层输入"),
        Opacity => (560, 22, "透明层合成"),
        Scene => (560, 143, "3D 与计算"),
        Coverage => (24, 143, "覆盖率遮罩"),
        Canvas => (388, 143, "画布与文字"),
        Transfer => (388, 258, "表面传输"),
        Readback => (560, 258, "离屏回读"),
    };
    let stages = submission_order();
    let selected = stages.get(selected).copied().unwrap_or(Scene);
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let (mut base, mut input, mut output) = (String::new(), String::new(), String::new());
    for (i, &stage) in stages.iter().enumerate() {
        let (x, y, title) = card(stage);
        nodes.push(studio_ui::GraphCard {
            key: i as i64 + 1,
            x,
            y,
            title: title.into(),
            tag: format!("{:02}   ·   {} 次", i + 1, stage.submissions()),
            chosen: stage == selected,
            running: false,
            output: false,
            swatch: xrack_runtime::Color(0),
        });
        for &from in stage.inputs() {
            let (a, b, _) = card(from);
            let path = if from == Upload && stage == Scene {
                "M80 72 V103 H616 V143 M611 136 L616 143 L621 136".into()
            } else if a == x {
                let mid = x + 56;
                format!(
                    "M{mid} {} V{y} M{} {} L{mid} {y} L{} {}",
                    b + 50,
                    mid - 5,
                    y - 7,
                    mid + 5,
                    y - 7
                )
            } else {
                let (start, end, back) = if x > a {
                    (a + 112, x, x - 7)
                } else {
                    (a, x + 112, x + 119)
                };
                format!(
                    "M{start} {} H{end} M{back} {} L{end} {} L{back} {}",
                    y + 25,
                    y + 20,
                    y + 25,
                    y + 30
                )
            };
            let dst = if selected == from {
                &mut output
            } else if selected == stage {
                &mut input
            } else {
                &mut base
            };
            dst.push_str(&path);
            dst.push(' ');
            edges.push(studio_ui::GraphEdge {
                index: edges.len() as i64,
                path,
                chosen: from == selected,
                lit: stage == selected,
                label: String::new(),
                x: 0,
                y: 0,
            });
        }
    }
    let deps = selected
        .inputs()
        .iter()
        .map(|s| card(*s).2)
        .collect::<Vec<_>>();
    let from = if deps.is_empty() {
        "无前置阶段".into()
    } else {
        deps.join("、")
    };
    ui.set_graph_info(format!(
        "{}    ·    输入   {}    ·    累计 {} 次",
        card(selected).2,
        from,
        selected.submissions()
    ));
    ui.set_graph_nodes(nodes);
    ui.set_graph_edges(edges);
    ui.set_base_lines(base);
    ui.set_lit_lines(input);
    ui.set_active_lines(output);
    ui.set_link_from(0);
    ui.set_graph_attached(false);
}
