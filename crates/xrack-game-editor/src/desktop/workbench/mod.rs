//! One entry point for object, prefab, model and simulation tools. The window
//! only sends commands. Edits use the same document history as the viewport.
use super::{Editor, invalid, materials, play, project, watch};
use crate::studio_ui::{BenchData, Entry, Studio};
use std::{collections::BTreeSet, io, path::Path};
use xrack_ecs::{EntityRef, FieldEdit, Inspection};
use xrack_game::{map::WorldMap, view::OrbitRig};
pub(crate) mod blend;
pub(crate) mod effects;
mod geometry;
mod inspect;
pub(crate) mod motion;
mod search;
pub(super) use search::SearchIndex;
mod surface;
mod tabs;
pub(crate) use tabs::Pin;
pub(crate) mod transfer;
mod windows;

#[derive(Default)]
pub(super) struct Bench {
    study: Option<geometry::Study>,
    tabs: tabs::Tabs,
    rig: motion::Controls,
    space: xrack_game::animation::BlendSpace,
    blend_state: u32,
    direction: usize,
    effect: effects::Draft,
    surface: surface::Draft,
    mapping: transfer::Mapping,
    joint_slot: usize,
    level: usize,
    mode: i64,
    actor: Option<u32>,
    model: Option<String>,
    clip: usize,
    channel: usize,
    axis: Option<usize>,
    shape: play::Collider,
    gravity: bool,
    joint: play::JointLink,
    pub solo: Option<Isolation>,
}
pub(super) struct Isolation {
    root: u32,
    members: BTreeSet<u32>,
    hidden: BTreeSet<u32>,
    region: bool,
    preview: bool,
    camera: OrbitRig,
}
fn row(rows: &mut Vec<Entry>, key: i64, label: String, chosen: bool) {
    rows.push(Entry {
        slot: rows.len() as i64,
        key,
        label,
        chosen,
    });
}
fn title(map: &WorldMap, id: u32) -> String {
    let label = map
        .label(id)
        .or_else(|| {
            map.objects
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.kind.as_str())
        })
        .unwrap_or("Object");
    format!("#{id}   {label}")
}
fn members(map: &WorldMap, id: u32) -> io::Result<BTreeSet<u32>> {
    let instance = map
        .scene
        .parent(id)
        .ok_or_else(|| invalid("Select a prefab member, or create a prefab first"))?;
    let mut ids: BTreeSet<_> = instance.members().iter().copied().collect();
    for (key, _) in map.hierarchy() {
        if map
            .scene
            .parent_id(key)
            .is_some_and(|parent| ids.contains(&parent))
        {
            ids.insert(key);
        }
    }
    Ok(ids)
}
impl Editor {
    pub(super) fn leave_prefab(&mut self) {
        if let Some(s) = self.bench.solo.take() {
            self.work.hidden = s.hidden;
            self.work.isolate = s.region;
            self.preview = s.preview;
            self.camera = s.camera;
        }
    }
    pub(super) fn sync_isolation(&mut self, ui: &mut Studio) {
        if let Some(s) = self.bench.solo.as_ref() {
            let root = s.root;
            if self.session.is_some()
                || self.doc.current().scene.parent(root).is_none()
                || self.selected.is_some_and(|id| !s.members.contains(&id))
            {
                self.leave_prefab();
            } else {
                for p in &self.doc.current().objects {
                    if !s.members.contains(&p.id) {
                        self.work.hidden.insert(p.id);
                    }
                }
            }
        }
        ui.set_prefab_mode(self.bench.solo.is_some());
    }
    pub(super) fn in_scope(&self, id: u32) -> bool {
        self.bench
            .solo
            .as_ref()
            .is_none_or(|s| s.members.contains(&id))
    }
    fn isolate_prefab(&mut self, id: u32) -> io::Result<()> {
        let ids = members(self.doc.current(), id)?;
        self.leave_prefab();
        let map = self.doc.current();
        let p = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Object not found"))?;
        self.bench.solo = Some(Isolation {
            root: id,
            members: ids,
            hidden: std::mem::take(&mut self.work.hidden),
            region: self.work.isolate,
            camera: self.camera,
            preview: self.preview,
        });
        self.multiple = false;
        self.selected_set.clear();
        self.work.isolate = false;
        self.panels.mode = 0;
        self.preview = true;
        self.camera.focus(play::position(map, p));
        Ok(())
    }
    fn pick_actor(&mut self, id: u32) -> io::Result<()> {
        let map = self.doc.current();
        let point = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Object moved or deleted"))?;
        let center = play::position(map, point);
        if !self.in_scope(id) {
            self.leave_prefab();
        }
        self.camera.focus(center);
        self.deck.center(center);
        self.preview = true;
        self.selected = Some(id);
        self.selected_set.clear();
        self.multiple = false;
        self.work.hidden.remove(&id);
        self.work.isolate = false;
        self.brush = None;
        self.drag = None;
        Ok(())
    }
    pub(super) fn batch_reimport(&mut self, ui: &mut Studio) -> io::Result<&'static str> {
        let selected = self.marked_assets.clone();
        let key = selected.first().ok_or_else(|| invalid("Select a model"))?;
        self.review_models(key, selected.iter().map(String::as_str))?;
        self.open_page(ui, 3, Some(key.clone()))?;
        self.publish_work(ui)?;
        ui.set_drawer(false);
        Ok("Selected models and shared inputs collected · Confirm and reimport in background")
    }
    fn bench_tab(&mut self, ui: &mut Studio, mode: i64) -> io::Result<()> {
        self.open_page(ui, mode, None)
    }
    fn open_page(&mut self, ui: &mut Studio, mode: i64, model: Option<String>) -> io::Result<()> {
        if !(1..=10).contains(&mode) {
            return Err(invalid("Unknown workbench page"));
        }
        if self.selected.is_none() && !matches!(mode, 1 | 3) {
            return Err(invalid("Select an object first"));
        }
        let id = self.selected.unwrap_or_default();
        let map = self.doc.current();
        let name = play::visual(map, id)
            .and_then(|v| v.model.key().map(str::to_owned))
            .or_else(|| {
                map.objects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.kind.clone())
            });
        self.bench.remember(ui);
        self.bench = Bench {
            tabs: std::mem::take(&mut self.bench.tabs),
            level: self.levels.index,
            solo: self.bench.solo.take(),
            mode,
            actor: self.selected,
            model: model
                .or(name)
                .filter(|key| self.assets.contains_key(key))
                .or_else(|| self.assets.keys().next().cloned()),
            space: blend::initial(map, id),
            shape: play::collider(map, id).unwrap_or_default(),
            gravity: play::read::<play::Motion>(map, id, "Motion").is_some_and(|m| m.gravity),
            joint: play::read(map, id, "JointLink").unwrap_or_default(),
            ..Default::default()
        };
        if mode == 8 {
            self.bench.mapping = play::read(map, id, transfer::NAME).unwrap_or_else(|| {
                transfer::initial(
                    &self.assets,
                    self.bench.model.as_deref().unwrap_or_default(),
                )
            });
        }
        if mode == 9 {
            self.bench.effect = effects::Draft::new(map, id);
        }
        if mode == 10 {
            self.bench.surface = surface::Draft::new(map, id);
        }
        self.enter_asset(ui);
        ui.set_work_query(String::new());
        ui.set_work_text(String::new());
        Ok(())
    }

    pub(super) fn joint_handle(&self, map: &WorldMap) -> Option<([f64; 3], [f64; 3])> {
        if !self.colliders
            || self.session.is_some()
            || !self.preview
            || self.tool != 0
            || self.work.helpers_hidden
            || self.linking
            || self.multiple
        {
            return None;
        }
        let id = self.selected?;
        let link = play::read::<play::JointLink>(map, id, "JointLink")?;
        let target = link.target.id()?;
        if self.work.hidden.contains(&id) || self.work.hidden.contains(&target) {
            return None;
        }
        let obj = map
            .objects
            .iter()
            .find(|p| p.id == target && self.region().contains(p.at))?;
        let mut origin = play::position(map, obj);
        origin[1] += play::collider(map, target)?.extent();
        Some((link.anchor(origin), origin))
    }

    // Re-evaluate from the committed map for each move. The draft never
    // accumulates rounding errors and only pointer release enters history.
    pub(super) fn move_anchor(
        &mut self,
        action: &str,
        start: [f64; 2],
        end: [f64; 2],
    ) -> io::Result<Option<&'static str>> {
        let Some((at, _)) = self.joint_handle(self.doc.current()) else {
            return Ok(None);
        };
        let Some((id, tool)) = self.pick_handle(start) else {
            return Ok(None);
        };
        let delta = [end[0] - start[0], end[1] - start[1]];
        if delta[0].hypot(delta[1]) < 3. {
            return Ok(None);
        }
        let axis = usize::from(tool - 5);
        let mut map = self.doc.current().clone();
        let mut link = play::read::<play::JointLink>(&map, id, "JointLink")
            .ok_or_else(|| invalid("Joint removed"))?;
        let amount = self.camera.along_axis_at(at, axis, delta) * 100.;
        let step = if self.work.snap { 10. } else { 1. };
        let field = match axis {
            0 => &mut link.anchor_x,
            1 => &mut link.anchor_y,
            _ => &mut link.anchor_z,
        };
        let value =
            (f64::from(*field) + (amount / step).round() * step).clamp(-10000., 10000.) as i32;
        if *field == value {
            return Ok(Some("Anchor unchanged"));
        }
        *field = value;
        let mut components = map.scene.components(id).cloned().unwrap_or_default();
        components.insert("JointLink".into(), Inspection::collect(&link).stored);
        map.set_components(id, components)?;
        if action == "drag" {
            self.drag = Some((id, map));
            Ok(Some(
                "Drag joint anchor, Release to apply, Leave viewport to cancel",
            ))
        } else {
            self.doc.edit(|m| {
                *m = map;
                Ok::<_, io::Error>(())
            })?;
            Ok(Some("Joint anchor moved"))
        }
    }

    fn bench_physics(&mut self, id: u32) -> io::Result<()> {
        let mut draft = self.doc.current().clone();
        let mut data = draft.scene.components(id).cloned().unwrap_or_default();
        let reg = self.inspector.registry();
        let shape = Inspection::collect(&self.bench.shape).stored;
        let record = reg
            .inspect_fields("Collider", None, None)
            .map_err(io::Error::other)?;
        let mut fields = record.stored;
        fields.extend(shape);
        data.insert("Collider".into(), fields);
        if self.bench.gravity || data.contains_key("Motion") {
            let motion = reg
                .inspect_fields(
                    "Motion",
                    data.get("Motion"),
                    Some(FieldEdit::Set(
                        "gravity",
                        if self.bench.gravity { "true" } else { "false" },
                    )),
                )
                .map_err(io::Error::other)?;
            data.insert("Motion".into(), motion.stored);
        }
        if self.bench.joint.target.id().is_some() {
            data.insert(
                "JointLink".into(),
                Inspection::collect(&self.bench.joint).stored,
            );
        } else {
            data.remove("JointLink");
        }
        draft.set_components(id, data)?;
        self.inspector.validate(&draft)?;
        play::validate_bodies(&draft, reg)?;
        self.doc.edit(|m| {
            *m = draft;
            Ok::<_, io::Error>(())
        })?;
        self.colliders = true;
        self.preview = true;
        Ok(())
    }
    pub(super) fn refresh_asset_panel(&mut self, ui: &mut Studio) -> io::Result<()> {
        if self.bench.mode == 3 {
            self.publish_work(ui)?;
        }
        Ok(())
    }
    fn bench_relink(&mut self, ui: &Studio) -> io::Result<()> {
        if self.pending_import.is_some() || self.peer.is_some() || self.levels.directory.is_none() {
            return Err(invalid("Finish other local imports before relinking"));
        }
        let key = self
            .bench
            .model
            .as_ref()
            .ok_or_else(|| invalid("Select an existing model"))?;
        if !self.assets.contains_key(key) {
            return Err(invalid("Model changed"));
        }
        let mut db = self.sources.clone();
        let file = ui.get_work_text();
        if file.trim().is_empty() {
            return Err(invalid("Select a replacement file"));
        }
        let asset = project::load_replacement(&mut db, key, Path::new(file.trim()))?;
        let mut assets = self.assets.clone();
        assets.insert(key.clone(), asset);
        for (_, map) in self.documents() {
            motion::validate(map, &assets)?;
        }
        self.assets = assets;
        self.sources = db;
        self.levels.remapped.insert(key.clone());
        self.levels.imported = true;
        self.forest = Default::default();
        if self.watch.is_some() {
            self.watch = Some(watch::Watch::new(self.file.path(), &self.sources));
        }
        Ok(())
    }
    pub(super) fn sync_documents(&mut self, ui: &mut Studio, action: &str) -> io::Result<()> {
        let mode = self.bench.mode;
        if mode == 0 || action.starts_with("wb-") {
            return Ok(());
        }
        if self.session.is_some() || ui.get_player() || self.peer.is_some() {
            self.bench.remember(ui);
            self.bench.mode = 0;
            ui.set_work_mode(0);
            ui.set_work_floating(false);
        } else if self.bench.actor != self.selected
            || self.bench.level != self.levels.index
            || matches!(
                action,
                "undo"
                    | "redo"
                    | "load"
                    | "refresh-assets"
                    | "recover"
                    | "bind-asset"
                    | "history-jump"
                    | "plugin-run"
            )
        {
            let mode = if self.selected.is_none() && mode != 3 {
                1
            } else {
                mode
            };
            self.bench_tab(ui, mode)?;
            self.publish_work(ui)?;
        }
        Ok(())
    }
    fn bind_clip(&mut self, id: u32, clip: &str, index: i64) -> io::Result<()> {
        use xrack_game::{
            animation::Pose,
            graph::{Domain, MotionGraph, NodeKind},
        };
        let &(field, pose) = [
            ("idle", Pose::Idle),
            ("travel", Pose::Travel),
            ("cast", Pose::Cast),
            ("hurt", Pose::Hurt),
            ("fallen", Pose::Fallen),
        ]
        .get(index as usize)
        .ok_or_else(|| invalid("Unknown animation state"))?;
        let clip = clip.to_owned();
        if clip.is_empty() {
            return Err(invalid("Model has no usable clips"));
        }
        self.doc.edit(|map| {
            self.inspector
                .update(map, id, "Animator", Some(FieldEdit::Set(field, &clip)))?;
            if let Some(mut graph) = play::read::<MotionGraph>(map, id, "MotionGraph") {
                let mut matching = graph
                    .graph
                    .nodes
                    .iter_mut()
                    .filter_map(|n| match &mut n.kind {
                        NodeKind::State {
                            pose: current,
                            clip,
                            ..
                        } if *current == pose => Some(clip),
                        _ => None,
                    });
                let target = matching.next().ok_or_else(|| {
                    invalid("Pose not found in state graph, Configure in the animation node")
                })?;
                if matching.next().is_some() {
                    return Err(invalid(
                        "Multiple nodes for one pose, Configure each animation node",
                    ));
                }
                target.clone_from(&clip);
                graph.graph.validate(Domain::Motion).map_err(invalid)?;
                let mut data = map.scene.components(id).cloned().unwrap_or_default();
                data.insert("MotionGraph".into(), Inspection::collect(&graph).stored);
                map.set_components(id, data)?;
            }
            Ok::<_, io::Error>(())
        })?;
        Ok(())
    }

    pub(super) fn work_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        index: i64,
        pointer: [f64; 2],
    ) -> io::Result<&'static str> {
        if action == "wb-pin" || action.starts_with("wb-pin-") {
            return self.pin_action(ui, action, index, pointer[0] as i64);
        }
        if self.session.is_some() || ui.get_player() {
            return Err(invalid("Stop play first"));
        }
        if matches!(
            action,
            "wb-close" | "wb-exit" | "wb-material" | "wb-isolate" | "wb-references" | "wb-diff"
        ) {
            self.bench.remember(ui);
        }
        if action == "wb-shortcut" || (self.bench.mode == 1 && action.starts_with("wb-bind-")) {
            return self.shortcut(ui, index, action);
        }
        if action == "wb-close" {
            self.bench.study = None;
            self.save_pins()?;
            self.bench.mode = 0;
            ui.set_work_mode(0);
            return Ok("Workbench closed");
        }
        if action == "wb-exit" {
            self.leave_prefab();
            self.bench.mode = 0;
            ui.set_work_mode(0);
            return Ok("Scene view restored");
        }
        let id = self.selected.unwrap_or_default();
        let mode = self.bench.mode;
        if !matches!(action, "wb-tab" | "wb-open" | "wb-state-open")
            && (mode == 0 || self.selected != self.bench.actor)
        {
            return Err(invalid("Target changed. Reopen workbench"));
        }
        // Keep the repeated hit area alive for the entire pointer capture.
        // Replacing the bone list on press invalidates the grabbed row.
        if mode == 5 && action == "wb-rig-start" {
            if !ui.get_work_bones().iter().any(|m| m.node == index) {
                return Err(invalid("Joint changed"));
            }
            self.bench.rig.node = Some(index as usize);
            return Ok("Adjusting joint · Drag outside to cancel");
        }
        let mut message = "Workbench updated";
        if mode == 5 && matches!(action, "wb-rig-preview" | "wb-rig-bake") {
            let result = self.pose_drag(ui, id, pointer, action == "wb-rig-bake");
            if result.is_err() {
                self.publish_work(ui)?;
            }
            return result;
        }
        match (mode, action) {
            (5, verb) if verb.starts_with("wb-control-") => {
                message = self.control_action(ui, id, verb, index)?;
                if verb == "wb-control-preview" {
                    return Ok(message);
                }
            }
            (_, "wb-open") => {
                self.bench_tab(ui, 1)?;
                message = "Find tools or objects. Press Esc Scene";
            }
            (_, "wb-state-open") => {
                let node = self.panels.graph.node;
                let graph = play::read::<xrack_game::graph::MotionGraph>(
                    self.doc.current(),
                    id,
                    "MotionGraph",
                )
                .ok_or_else(|| invalid("Enable animation graph first"))?;
                let node =
                    if graph.graph.node(node).is_some() && self.panels.graph.object == Some(id) {
                        node
                    } else {
                        graph.graph.entry
                    };
                self.bench_tab(ui, 7)?;
                self.bench.blend_state = node;
                self.bench.direction = 0;
                self.bench.space = blend::load_space(self.doc.current(), id, node);
            }
            (_, "wb-tab") => self.bench_tab(ui, index)?,
            (_, "wb-search") => {}
            (5, "wb-undo" | "wb-redo") => {
                message = self.handle(
                    if action == "wb-undo" { "undo" } else { "redo" },
                    [0.; 2],
                    [0.; 2],
                )?;
                self.set_terrain(ui)?;
                ui.set_work_text(String::new());
                if self.selected != self.bench.actor {
                    self.bench_tab(ui, 1)?;
                }
            }
            (_, verb) if verb.starts_with("wb-doc-") => {
                message = self.asset_command(ui, verb)?;
            }
            (_, "wb-focus" | "wb-drop") => {
                self.select_asset(ui, index as usize, action == "wb-drop")?
            }
            (9, verb) if verb == "wb-pick" || verb.starts_with("wb-fx-") => {
                message = self.change_effect(ui, id, verb, index)?
            }
            (10, verb) if verb == "wb-pick" || verb.starts_with("wb-mi-") => {
                message = self.change_instance(ui, id, verb, index)?
            }
            (8, verb) if verb == "wb-pick" || verb.starts_with("wb-map-") => {
                message = self.transfer_action(ui, id, verb, index)?
            }
            (7, "wb-tree-undo" | "wb-tree-redo") => {
                message = self.tree_history(action == "wb-tree-redo")?;
            }
            (7, "wb-pick") => message = self.record_asset_edit(ui, index, action, pointer)?,
            (7, verb) if verb.starts_with("wb-space-") => {
                message = self.record_asset_edit(ui, index, verb, pointer)?
            }
            (_, "wb-pick") => {
                let rows = ui.get_work_rows();
                let item = rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("Options changed"))?;
                match mode {
                    1 if item.key <= -100 => return self.visit_match(ui, item),
                    1 if item.key < 0 => self.bench_tab(ui, -item.key)?,
                    1 => {
                        self.pick_actor(item.key as u32)?;
                        self.panels.mode = 0;
                        ui.set_work_mode(0);
                        self.bench.mode = 0;
                        return Ok("Scene object located");
                    }
                    2 | 4 => {
                        self.pick_actor(item.key as u32)?;
                        self.bench_tab(ui, mode)?;
                    }
                    3 => {
                        let name = self
                            .assets
                            .keys()
                            .nth(item.key as usize)
                            .ok_or_else(|| invalid("Asset list changed"))?;
                        if item.label != *name {
                            return Err(invalid("Model updated. Select again"));
                        }
                        self.open_page(ui, 3, Some(name.clone()))?;
                    }
                    5 => {
                        ui.set_work_seconds(0.);
                        ui.set_work_text(String::new());
                        self.bench.clip = item.key as usize;
                        self.bench.rig.node = None;
                        self.bench.channel = 0;
                        self.bench.axis = None;
                    }
                    6 => self.bench.joint.target = EntityRef::new(item.key as u32),
                    _ => return Err(invalid("Invalid workbench action")),
                }
            }
            (2, "wb-isolate") => {
                self.isolate_prefab(id)?;
                self.bench.mode = 0;
                ui.set_work_mode(0);
                ui.set_object_query(String::new());
                return Ok("Editing prefab in isolation. Save still includes the entire scene");
            }
            (2, "wb-variant") => {
                let name = ui.get_work_text();
                let reg = self.inspector.registry();
                self.doc
                    .edit(|map| map.create_prefab_variant(id, &name, reg).map(drop))?;
                ui.set_work_text(String::new());
                message = "Variant created from instance. Template and other instances unchanged.";
            }
            (2, "wb-reset") => {
                let group = self
                    .doc
                    .current()
                    .scene
                    .parent(id)
                    .ok_or_else(|| invalid("Select a variant"))?
                    .prefab();
                let reg = self.inspector.registry();
                self.doc.edit(|map| {
                    map.reset_variant(group)?;
                    map.validate_references(reg)?;
                    self.inspector.validate(map)
                })?;
                message = "Base template defaults restored. Keep instance overrides";
            }
            (1, "wb-blueprint") => {
                let result = self.xr_action(ui, "xr-open", [0.; 2], [0.; 2])?;
                self.bench.mode = 0;
                ui.set_work_mode(0);
                return Ok(result);
            }
            (1, "wb-arrange") => {
                let result = self.review_action(ui, "review-arrange", 0)?;
                self.bench.mode = 0;
                ui.set_work_mode(0);
                return Ok(result);
            }
            (1 | 2, "wb-diff") => {
                let result = self.review_action(ui, "review-prefab", 0)?;
                self.bench.mode = 0;
                ui.set_work_mode(0);
                return Ok(result);
            }
            (3, verb) if verb.starts_with("wb-geometry") => {
                return self.geometry_action(ui, verb, index);
            }
            (3, "wb-impact") => {
                let key = self
                    .bench
                    .model
                    .clone()
                    .ok_or_else(|| invalid("Select a model"))?;
                self.review_import(&key)?;
                message = "Shared dependencies analyzed, Reimport keeps the model key";
            }
            (3, "wb-reimport") => {
                let key = self
                    .bench
                    .model
                    .as_deref()
                    .ok_or_else(|| invalid("Select a model"))?;
                if self.impact.as_ref().is_none_or(|p| p.key != key) {
                    return Err(invalid("Inspect model dependencies"));
                }
                let path = self
                    .sources
                    .source(key)
                    .ok_or_else(|| invalid("Model removed"))?
                    .file
                    .clone();
                self.start_import(vec![path], super::imports::Kind::Reimport)?;
                ui.set_import_busy(true);
                ui.set_import_status("Reimporting shared dependencies".into());
                message = "Reimporting in background, Takes effect after validation";
            }
            (3, "wb-relink") => {
                self.bench_relink(ui)?;
                message = "Model updated. Saving copies dependencies and updates the manifest.";
            }
            (3, "wb-references") => {
                let key = self
                    .bench
                    .model
                    .as_ref()
                    .and_then(|name| self.palette.iter().position(|item| item == name))
                    .ok_or_else(|| invalid("Select a model"))?;
                ui.set_content_search(String::new());
                ui.set_content_filter(1);
                ui.set_content_key(key as i64);
                ui.set_drawer(true);
                self.draw_content(ui, self.doc.current());
                let result = self.show_references(ui)?;
                self.bench.mode = 0;
                ui.set_work_mode(0);
                return Ok(result);
            }
            (4, "wb-material") => {
                let result = self.graph_action("graph-material", [0.; 2], [0.; 2])?;
                self.bench.mode = 0;
                ui.set_work_mode(0);
                return Ok(result);
            }
            (5, "wb-rig-mode") if (0..=2).contains(&index) => self.bench.rig.mode = index,
            (5, "wb-rig-axis") if (0..3).contains(&index) => self.bench.rig.axis = index as usize,
            (5, "wb-rig-pole") => self.bench.rig.flip = !self.bench.rig.flip,
            (5, "wb-rig-length") => self.bench.rig.links = index.clamp(2, 8) as usize,
            (5, "wb-rig-cancel") => message = "Pose draft canceled",
            (5, "wb-bone") => {
                let bones = ui.get_work_bones();
                let bone = bones
                    .iter()
                    .find(|m| m.node == index)
                    .ok_or_else(|| invalid("Bone changed"))?;
                self.bench.rig.node = Some(index as usize);
                if bone.track >= 0 {
                    self.bench.channel = bone.track as usize;
                    self.bench.axis = None;
                }
                ui.set_work_text(String::new());
            }
            (5, "wb-channel") => {
                if !ui.get_work_lines().iter().any(|line| line.key == index) {
                    return Err(invalid("Track changed"));
                }
                ui.set_work_text(String::new());
                self.bench.channel = index as usize;
                self.bench.rig.node = None;
                self.bench.axis = None;
            }
            (5, "wb-axis") if (0..4).contains(&index) => {
                self.bench.axis = Some(index as usize);
                ui.set_work_text(String::new());
            }
            (5, verb) if verb.starts_with("wb-layer-") => {
                self.edit_loop_layer(ui, id, verb, index)?;
                message = "Masked layer updated";
            }
            (5, "wb-key-set" | "wb-key-delete" | "wb-key-reset") => {
                self.edit_key(ui, id, action)?;
                message = "Animation overrides updated, Undoable.";
            }
            (5, "wb-key-step") => {
                let data = ui.get_work_data();
                let track = motion::rig(&data.model)
                    .and_then(|rig| rig.clips().get(self.bench.clip))
                    .and_then(|c| c.tracks.get(self.bench.channel))
                    .ok_or_else(|| invalid("Select a transform track"))?;
                let time = ui.get_work_seconds() as f32;
                let next = if index < 0 {
                    track
                        .times
                        .iter()
                        .rev()
                        .find(|t| **t < time)
                        .or(track.times.last())
                } else {
                    track
                        .times
                        .iter()
                        .find(|t| **t > time)
                        .or(track.times.first())
                };
                if let Some(t) = next {
                    ui.set_work_seconds(f64::from(*t));
                    if let Some(v) = track
                        .sample_at(*t)
                        .and_then(|v| v.get(data.axis as usize).copied())
                    {
                        ui.set_work_text(v.to_string());
                    }
                }
            }
            (5, "wb-bind") => {
                self.bind_clip(id, &ui.get_work_data().clip, index)?;
                message = "Bound Animator Animation clip";
            }
            (6, "wb-radius") => self.bench.shape.radius = index.clamp(10, 400) as i32,
            (6, "wb-bounce") => self.bench.shape.bounce = index.clamp(0, 100) as i32,
            (6, "wb-sphere") => {
                self.bench.shape.shape = if index == 0 {
                    play::Geometry::Box
                } else {
                    play::Geometry::Sphere
                }
            }
            (6, "wb-spherical") => self.bench.joint.spherical = index != 0,
            (6, "wb-gravity") => self.bench.gravity = !self.bench.gravity,
            (6, "wb-anchor-reset") => {
                let link = &mut self.bench.joint;
                [link.anchor_x, link.anchor_y, link.anchor_z] = [0; 3];
            }
            (6, "wb-apply") => {
                self.bench_physics(id)?;
                message = "Collider, Gravity and joints committed together, Undoable.";
            }
            _ => return Err(invalid("Invalid workbench action")),
        }
        self.bench.sync_draft(matches!(
            action,
            "wb-apply"
                | "wb-space-apply"
                | "wb-space-remove"
                | "wb-map-reset"
                | "wb-map-apply"
                | "wb-fx-apply"
                | "wb-mi-apply"
        ));
        self.publish_work(ui)?;
        Ok(message)
    }
}
