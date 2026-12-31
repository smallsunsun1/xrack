//! Authoring panels present the same data used by the running systems.
use crate::desktop::{Editor, invalid};
use crate::studio_ui::{Entry, RuleCard, Studio};
use std::io;
use xrack_ecs::{FieldEdit, ListEdit};
use xrack_game::{
    animation::{Animator, Player},
    brain::{Brain, Condition, Decision, Task},
    combat::{Attributes, Vitals},
    graph::MotionGraph,
    map::WorldMap,
};

#[derive(Default)]
pub(super) struct Panels {
    pub setup: Option<super::play_settings::Draft>,
    pub review: super::review::Review,
    pub mode: u8,
    pub detached: bool,
    selected_frame: Option<u64>,
    render_stage: usize,
    pub rdg: super::render_inspector::Inspector,
    pub last_view: Option<xrack_runtime::RenderStats3D>,
    pub capture: crate::desktop::profiler::Capture,
    pub graph: super::nodes::Selection,
    pub xr: super::logic::Canvas,
    pub rule: usize,
    pub asset: usize,
    pub scene_page: usize,
}
pub(super) fn condition(c: Condition) -> String {
    match c {
        Condition::Always => "Always".into(),
        Condition::Remembered(n) => format!("Flag {n} is set"),
        Condition::HasItem(n) => format!("Has item {n}"),
        Condition::Ready => "Ability ready".into(),
        Condition::InRange => "Target in range".into(),
        Condition::LowHealth(n) => format!("Health below {n}%"),
        Condition::After(n) => format!("After {n} frames"),
    }
}
pub(super) fn task(t: Task) -> &'static str {
    match t {
        Task::Wait => "Wait",
        Task::Seek => "Approach target",
        Task::Withdraw => "Avoid target",
        Task::Cast => "Cast ability",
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
                let session = self
                    .session
                    .as_ref()
                    .ok_or_else(|| invalid("Start play first"))?;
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
                return Ok("Performance timeline updated");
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
                    .ok_or_else(|| invalid("Drop a model first"))?;
                let ids = self.targets(
                    self.selected
                        .ok_or_else(|| invalid("Select an object first"))?,
                );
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
                if name == "Animator"
                    && self.panels.mode == 4
                    && let Some(&pose) = super::nodes::POSES.get(a[1] as usize)
                    && let Some(actor) = self.selected
                    && let Some(graph) = super::play::read::<MotionGraph>(
                        self.session
                            .as_ref()
                            .map_or(self.doc.current(), |s| &s.scene),
                        actor,
                        "MotionGraph",
                    )
                {
                    self.graph_action("graph-open", [0.; 2], [0.; 2])?;
                    if let Some((node, _)) = super::nodes::pose_state(&graph, pose) {
                        self.graph_action("graph-node", [f64::from(node), 0.], [0.; 2])?;
                    }
                    return Ok("");
                }
                self.inspector.select_component(name)?;
                if name == "Animator" {
                    self.inspector.select_page(a[1] as usize / 3);
                }
            }
            "rule" | "condition" | "task" | "enable-rule" | "add-rule" | "remove-rule"
            | "raise-rule" | "lower-rule" => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select an object in the outliner"))?;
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
                        return Err(invalid("Stop play to edit behavior trees"));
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
                            .ok_or_else(|| invalid("Rule already at boundary"))?;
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
                        _ => return Err(invalid("Invalid rule")),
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
            _ => return Err(invalid("Edit mode only")),
        }
        if let Some(s) = &mut self.session {
            s.runtime
                .set_profiling(self.panels.mode == 3 || self.panels.detached);
        }
        Ok("")
    }

    pub(super) fn draw_panel(&mut self, ui: &mut Studio) {
        if self.panels.mode != 1 || self.session.is_some() {
            ui.set_organizing_scene(false);
        }
        if self.panels.mode == 1 {
            let key = self.level_name();
            if key != ui.get_organizing_id() {
                ui.set_organizing_scene(false);
                ui.set_organizing_id(key.into());
            }
            ui.set_play_setup(self.play_setup());
        } else {
            self.panels.setup = None;
        }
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
        if state.mode != 7 {
            state.rdg.close(ui);
        }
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
                    .map(|(i, s)| crate::studio_ui::FrameBar {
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
                || "Enter 3D Capture viewport stats during play".into(),
                |v| {
                    let gpu = if v.gpu_valid {
                        format!("{:.3} ms", v.gpu_nanos as f64 / 1e6)
                    } else {
                        "No timestamp".to_owned()
                    };
                    format!(
                        "Viewport frame {}   ·   GPU {}   ·   Paint {} times   ·   Meshes and textures {:.2} MiB",
                        v.frame,
                        gpu,
                        v.draw_calls,
                        (v.cached_mesh_bytes + v.cached_texture_bytes) as f64 / 1048576.
                    )
                },
            ));
            ui.set_frame_info(sample.map_or_else(
                || "Play to see runtime statistics".into(),
                |s| {
                    format!(
                        "Step {}   ·   Simulation {} µs   ·   Extract {} µs   ·   Network I/O {} / {} B",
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
                        "Generate {}   Recycle {}   Reuse {}   Cast {}   Defeat {}",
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
        let skill = hero.and_then(|(world, id)| xrack_game::combat::equipped_skill(world, id).ok());
        let vitals = hero.and_then(|(world, id)| world.get::<Vitals>(id));
        ui.set_has_skill(skill.is_some());
        ui.set_skill_labels(runtime.map(|s| s.skill_labels()).unwrap_or_default());
        ui.set_hero_down(skill.is_some() && vitals.is_some_and(|v| !v.alive()));
        ui.set_trial_complete(skill.is_some_and(|skill| {
            skill.kind == xrack_game::combat::SkillKind::Damage
                && skill
                    .target
                    .id()
                    .and_then(|key| runtime?.entity(key))
                    .and_then(|target| world?.get::<Vitals>(target))
                    .is_some_and(|target| !target.alive())
        }));
        if let Some(vitals) = vitals
            && let Some(stats) = hero.and_then(|(world, id)| world.get::<Attributes>(id))
        {
            ui.set_hero_health(vitals.health as i64);
            ui.set_hero_max(stats.health as i64);
            ui.set_hero_mana(vitals.mana as i64);
            ui.set_hero_shield(vitals.shield.amount as i64);
            ui.set_skill_seconds(if vitals.cooldown > 0 {
                format!("{:.1}", vitals.cooldown as f64 / 50.)
            } else {
                String::new()
            });
        }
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
                || "No models".into(),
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
                            "{}   →   {uses} objects",
                            short(&levels.catalog.names()[i], 16)
                        ));
                    }
                }
                if let Some(source) = self.sources.source(k) {
                    for path in &source.inputs {
                        let n = self.sources.affected(path).count();
                        dependencies.push(format!(
                            "{} {}  ·  {} models",
                            if path == &source.file { "◆" } else { "└" },
                            short(&path.file_name().unwrap_or_default().to_string_lossy(), 24),
                            n
                        ));
                    }
                }
                let clips = mesh.animation_clip_selectors().snapshot();
                if !clips.is_empty() {
                    dependencies.push(format!("Animation  {}", clips.join("  ")));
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
            || "No object selected".into(),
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
            if state.mode == 6 {
                self.motion_monitor
                    .focus(runtime, selected, &mut state.graph);
            }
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
                "{}{} rules   ·   {}/{}",
                if connected { "Spare · " } else { "" },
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
                            "Skip".into()
                        } else {
                            t.rows.map_or(String::new(), |n| format!("{n} rows"))
                        }
                    ));
                }
                ui.set_event_log(s.log.iter().take(6).cloned().collect::<Vec<_>>().join("\n"));
            } else {
                ui.set_event_log("Start play to record events".into());
            }
            ui.set_timings(if lines.is_empty() {
                "Advance one frame to sample".into()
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
                    "{} entities   ·   {} components\n{}",
                    w.len(),
                    rows.len(),
                    rows.join("  ")
                )
            } else {
                format!(
                    "{} objects\n{}",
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
            let stored = state_pair
                .is_none()
                .then(|| super::play::read::<MotionGraph>(map, selected, "MotionGraph"))
                .flatten();
            let graph = state_pair
                .and_then(|(w, e)| w.get::<MotionGraph>(e))
                .or(stored.as_ref());
            let fields = super::nodes::POSES.map(|pose| {
                match graph {
                    Some(g) => super::nodes::pose_state(g, pose).map(|(_, clip)| clip),
                    None => config.as_ref().map(|a| a.clip(pose)),
                }
                .unwrap_or_default()
                .to_owned()
            });
            ui.set_clips(fields.to_vec());
            ui.set_has_animator(config.is_some());
            ui.set_has_motion_graph(graph.is_some());
            if let Some((w, e)) = state_pair
                && let Some(p) = w.get::<Player>(e)
                && let Some(a) = config.as_ref()
            {
                let blend = p.sample_graph(a, graph, std::time::Duration::from_millis(20));
                ui.set_animation_source(blend.source.to_owned());
                ui.set_animation_target(if blend.target.is_empty() {
                    "—".into()
                } else {
                    blend.target.to_owned()
                });
                ui.set_animation_step(i64::from(p.ticks));
                ui.set_animation_weight((blend.blend * 100.).round() as i64);
                ui.set_pose(format!("{:?}", p.state));
            } else {
                ui.set_pose(String::new());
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
        Upload => (24, 22, "Image upload"),
        Rounded => (208, 22, "Rounded mask"),
        OpacitySource => (388, 22, "Transparency input"),
        Opacity => (560, 22, "Transparency composite"),
        Scene => (560, 143, "3D and computation"),
        Coverage => (24, 143, "Coverage mask"),
        Canvas => (388, 143, "Canvas and text"),
        Transfer => (388, 258, "Surface transfer"),
        Readback => (560, 258, "Offscreen readback"),
    };
    let stages = submission_order();
    let selected = stages.get(selected).copied().unwrap_or(Scene);
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let (mut base, mut input, mut output) = (String::new(), String::new(), String::new());
    for (i, &stage) in stages.iter().enumerate() {
        let (x, y, title) = card(stage);
        nodes.push(crate::studio_ui::GraphCard {
            key: i as i64 + 1,
            x,
            y,
            title: title.into(),
            tag: format!("{:02}   ·   {} times", i + 1, stage.submissions()),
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
            edges.push(crate::studio_ui::GraphEdge {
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
        "No prerequisites".into()
    } else {
        deps.join("、")
    };
    ui.set_graph_info(format!(
        "{}    ·    Input   {}    ·    Total {} times",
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
