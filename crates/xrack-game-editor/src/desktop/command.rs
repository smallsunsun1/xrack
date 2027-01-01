//! Decode and apply editor commands. Keep mutations behind the document history boundary.
use super::{
    Editor, FieldEdit, ListEdit, ViewDrag, dimensions, district, drag_object, invalid, io,
    materials, nodes, plane_translation, play, project, watch, workbench, workspace,
};

impl Editor {
    pub(super) fn handle(
        &mut self,
        action: &str,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        if action.starts_with("play-config-") {
            return self.play_config_action(action, a[0]);
        }
        if self
            .panels
            .setup
            .as_ref()
            .is_some_and(|draft| draft.dirty())
            && matches!(
                action,
                "play"
                    | "panel"
                    | "close-panel"
                    | "scene-change"
                    | "open-scene"
                    | "new-scene"
                    | "duplicate-scene"
                    | "bundle"
                    | "export"
            )
        {
            return Err(invalid("Apply or cancel the play settings first"));
        }
        if self.pending_import.is_some()
            && matches!(action, "save" | "save-all" | "play" | "bundle" | "export")
        {
            return Err(invalid("Wait for import or cancel the batch"));
        }
        let command = workspace::Command::decode(action, a, b)?;
        if self.bench.solo.is_some()
            && matches!(
                action,
                "show-all"
                    | "load"
                    | "recover"
                    | "cell-focus"
                    | "scene-change"
                    | "open-scene"
                    | "play"
            )
        {
            self.leave_prefab();
        }
        if let Some(peer) = self.peer.as_mut() {
            if matches!(action, "lease" | "release") {
                let key = self
                    .assets
                    .keys()
                    .nth(self.panels.asset)
                    .ok_or_else(|| invalid("Select an asset"))?;
                let record = self
                    .sources
                    .source(key)
                    .ok_or_else(|| invalid("Model not imported"))?;
                let root = self
                    .asset_cache
                    .as_ref()
                    .ok_or_else(|| invalid("Shared projects only"))?
                    .path()
                    .canonicalize()?;
                let name = record
                    .file
                    .strip_prefix(root)
                    .ok()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| invalid("Asset outside project"))?
                    .replace('\\', "/");
                peer.reserve_asset(&name, action == "lease")?;
                return Ok("Waiting for server asset lock");
            }
            if matches!(
                action,
                "watch"
                    | "load"
                    | "open-scene"
                    | "new-scene"
                    | "duplicate-scene"
                    | "scene-change"
                    | "restore-game"
                    | "save-game"
            ) {
                return Err(invalid("Only the shared map is editable"));
            }
        }
        self.drag = None;
        self.camera_drag = None;
        if !matches!(
            action,
            "select" | "canvas" | "road" | "tick" | "watch" | "drag"
        ) {
            self.road_start = None;
        }
        if self.preview
            && self.session.is_none()
            && matches!(action, "canvas" | "drag")
            && matches!(self.tool, 3 | 4)
            && !self.linking
        {
            let mut camera = self.camera;
            let delta = [b[0] - a[0], b[1] - a[1]];
            if self.tool == 3 {
                camera.orbit(delta);
            } else {
                camera.pan(delta);
            }
            if action == "drag" {
                self.camera_drag = Some(camera);
            } else {
                self.camera = camera;
            }
            return Ok("Camera updated");
        }
        if !matches!(action, "canvas" | "drag" | "waypoint" | "cancel-drag") {
            self.placing = false;
        }
        if matches!(action, "canvas" | "drag")
            && self.session.is_none()
            && !self.linking
            && self.brush.is_none()
            && self.road_start.is_none()
            && self.properties
            && self.inspector.name() == "Patrol"
            && let Some(message) = self.edit_route(action, a, b)?
        {
            return Ok(message);
        }
        if matches!(action, "drag" | "canvas")
            && self.brush.is_none()
            && self.road_start.is_none()
            && let Some(message) = self.move_anchor(action, a, b)?
        {
            return Ok(message);
        }
        if action == "drag" && self.brush.is_some() {
            return Ok("Release to place asset");
        }
        if action == "drag" && self.preview && self.session.is_none() && !self.linking {
            let (id, tool) = match self.pick_handle(a) {
                Some(v) => v,
                None => (
                    play::pick(
                        &self.pick_meshes,
                        self.doc.current(),
                        self.region(),
                        &self.layer_tools.hidden,
                        a,
                        self.camera,
                    )?,
                    self.tool,
                ),
            };
            let mut draft = self.doc.current().clone();
            drag_object(
                &self.inspector,
                &mut draft,
                id,
                &self.targets(id),
                ViewDrag {
                    vertex_delta: self.vertex_shift(id, a, b),
                    tool: Some(tool),
                    camera: self.camera,
                    gizmo: self.gizmo(),
                    start: a,
                    end: b,
                },
            )?;
            self.drag = Some((id, draft));
            return Ok("Release to apply transform. Drag outside to cancel");
        }
        if matches!(action, "drag" | "cancel-drag") {
            return Ok("Draft unchanged");
        }
        let confirm = std::mem::take(&mut self.confirm);
        if let Some(command) = command {
            let message = self.execute(command)?;
            self.reconcile_selection();
            return Ok(message);
        }
        let key = a[0] as u32;
        if action.starts_with("graph-") {
            return self.graph_action(action, a, b);
        }
        match action {
            "sample" | "peak" | "follow" | "render-graph" | "render-node" | "panel"
            | "close-panel" | "scene-page" | "open-scene" | "browse-asset" | "bind-asset"
            | "logic-view" | "animation-view" | "tune" | "rule" | "condition" | "task"
            | "enable-rule" | "add-rule" | "raise-rule" | "lower-rule" | "remove-rule" => {
                return self.panel_action(action, a);
            }
            "rule-page" => {
                let count = self
                    .selected
                    .and_then(|id| {
                        play::read::<xrack_game::brain::Brain>(self.doc.current(), id, "Brain")
                    })
                    .map_or(0, |b| b.rules.len());
                let pages = count.div_ceil(4).max(1);
                self.panels.rule = ((self.panels.rule / 4) as i64 + a[0] as i64)
                    .rem_euclid(pages as i64) as usize
                    * 4;
                return Ok("Rule page switched");
            }
            "scene-change" => {
                let index = self.levels.catalog.next(self.levels.index, a[0] as i32);
                self.switch_level(index)?;
                return Ok("Scene switched, Play starts at the first frame of the new scene");
            }
            "new-scene" | "duplicate-scene" if self.session.is_none() => {
                self.add_level(action == "duplicate-scene")?;
                return Ok("Scene created. Save to update project or export all scenes");
            }
            "bundle" if self.session.is_none() => {
                let dest = project::destination(self.file.path(), "desktop")?;
                project::bundle(self, &dest)?;
                return Ok("Desktop player built beside map");
            }
            "catalog" => {
                self.properties = true;
                self.catalog = !self.catalog;
                self.result_page = 0;
                return Ok("Find component or property, ◆ indicates attached");
            }
            "search" => {
                self.result_page = 0;
                return Ok("Components filtered");
            }
            "results-prev" => {
                self.result_page = self.result_page.saturating_sub(1);
                return Ok("Previous");
            }
            "results-next" => {
                self.result_page += 1;
                return Ok("Next");
            }
            "pick-component" => {
                self.inspector.choose(key as usize)?;
                self.catalog = false;
                self.properties = true;
                return Ok("Component selected");
            }
            "restore-game" => {
                let preview = self.session.as_ref().and_then(|s| s.preview_dir.clone());
                let path = preview
                    .as_ref()
                    .map_or_else(|| self.progress_path(), |d| d.path().join("preview.xrsave"));
                let mut restored =
                    self.inspector
                        .profile()
                        .load(self.doc.current(), &path, self.debug_plan())?;
                restored.preview_dir = preview;
                if let Some(c) = restored.campaign() {
                    if c.progress.route.current != self.level_name() {
                        return Err(invalid("Saved player progress belongs to another level"));
                    }
                } else {
                    restored.enter_level(self.level_name(), None)?;
                }
                self.inspector.validate(&restored.scene)?;
                self.keep_recording()?;
                if self.selected.is_none_or(|k| restored.entity(k).is_none()) {
                    self.selected = restored.scene.objects.first().map(|p| p.id);
                }
                let keep_graph = self.panels.mode == 6
                    && self.selected.is_some_and(|id| {
                        restored
                            .scene
                            .scene
                            .components(id)
                            .is_some_and(|data| data.contains_key("MotionGraph"))
                    });
                self.session = Some(restored);
                if !keep_graph {
                    self.panels.mode = 0;
                }
                self.multiple = false;
                self.selected_set.clear();
                self.brush = None;
                self.linking = false;
                return Ok("Save restored, Paused");
            }
            _ => {}
        }
        if matches!(
            action,
            "input-record" | "input-finish" | "input-replay" | "input-live" | "input-branch"
        ) {
            return self.replay_command(action, None);
        }
        if matches!(action, "stop" | "cancel") {
            self.keep_recording()?;
        }
        if let Some(session) = &mut self.session {
            if session.is_replaying()
                && matches!(
                    action,
                    "cast" | "cast-slot" | "canvas" | "choice-yes" | "choice-no"
                )
            {
                return Err(invalid("Take control before issuing new commands"));
            }
            if (session.is_recording() || session.is_replaying())
                && matches!(
                    action,
                    "ally" | "spawn" | "keep-spawn" | "retire" | "live" | "reload-logic"
                )
            {
                return Err(invalid(
                    "Finish the input recording or replay before changing actors",
                ));
            }
            match action {
                "ally" => {
                    let key = session
                        .hero()
                        .and_then(|e| {
                            session
                                .runtime
                                .app
                                .world
                                .get::<xrack_game::map::Placement>(e)
                        })
                        .ok_or_else(|| invalid("Missing player"))?
                        .id;
                    if session
                        .runtime
                        .app
                        .world
                        .query::<xrack_game::spawn::Spawned>()
                        .filter(|(_, s)| s.prototype == key)
                        .count()
                        >= 63
                    {
                        return Err(invalid("Formation full"));
                    }
                    let id = session.spawn(key)?;
                    self.selected = Some(id);
                    return Ok("Player copy created. Click ground to move formation");
                }
                "spawn" => {
                    let source = self.selected.ok_or_else(|| invalid("Select a prototype"))?;
                    let key = session.spawn(source)?;
                    self.selected = Some(key);
                    return Ok("Instance created, Recycled objects leave simulation");
                }
                "keep-spawn" => {
                    if self.peer.is_some() {
                        return Err(invalid("Keep spawned objects in a local draft only"));
                    }
                    let id = self
                        .selected
                        .ok_or_else(|| invalid("Select a spawned copy"))?;
                    let profile = self.inspector.profile();
                    let name = format!(
                        "Runtime {:02}",
                        self.doc.current().scene.prefabs().len() + 1
                    );
                    let (map, key) = session.keep_spawn(self.doc.current(), id, Some(name))?;
                    self.inspector.validate(&map)?;
                    profile.start(&map, Default::default())?;
                    self.doc.transaction("Keep spawned prefab", |draft| {
                        *draft = map;
                        Ok::<_, io::Error>(())
                    })?;
                    self.selected = Some(key);
                    self.session = None;
                    return Ok("Spawn saved to the draft as a prefab. Simulation stopped");
                }
                "retire" => {
                    let key = self
                        .selected
                        .ok_or_else(|| invalid("Select an object first"))?;
                    self.selected = Some(session.retire(key)?);
                    return Ok("Instance recycled");
                }
                "choice-yes" | "choice-no" => {
                    session.choose_dialogue(a[0] as u32, a[1] as u32, action == "choice-yes")?;
                    return Ok("Dialogue choice accepted");
                }
                "cast" | "cast-slot" => {
                    session
                        .cast_player_slot(if action == "cast" { 0 } else { a[0] as u32 }, None)?;
                    return Ok("Ability queued for next tick");
                }
                "reload-logic" => {
                    if self.doc.dirty() {
                        return Err(invalid("Save or undo draft edits first"));
                    }
                    let (file, doc) =
                        Self::document(self.file.path(), false, self.inspector.registry())?;
                    self.inspector.validate(doc.current())?;
                    session.reload_logic(self.doc.current(), doc.current())?;
                    self.file = file;
                    self.doc = doc;
                    if let Some(watch) = &mut self.watch {
                        watch.saved(self.file.path());
                    }
                    return Ok("Logic refreshed. Keep progress and active entities");
                }
                "save-game" => {
                    if let Some(d) = &session.preview_dir {
                        session.save(self.doc.current(), &d.path().join("preview.xrsave"))?;
                        return Ok("Cell preview progress saved temporarily");
                    }
                    if let Some(dir) = &self.levels.saves {
                        let slot = dir.join(format!(
                            "{}.xrsave",
                            self.levels.catalog.names()[self.levels.index]
                        ));
                        session.save(self.doc.current(), &slot)?;
                        crate::player::mark_scene(&slot)?;
                        return Ok("Player progress saved");
                    }
                    session.save(
                        self.doc.current(),
                        &self.file.path().with_extension("xrsave"),
                    )?;
                    return Ok("Saved beside map .xrsave Progress");
                }
                "live" => {
                    session.live = !session.live;
                    self.properties = true;
                    if session.live {
                        session.pause(true);
                    }
                    return Ok(if session.live {
                        "Debugging live world, Draft stays unchanged"
                    } else {
                        "Live debug ended"
                    });
                }
                "adjust" if session.live => {
                    let id = self
                        .selected
                        .ok_or_else(|| invalid("Select an object first"))?;
                    let path = self.inspector.field(key as usize)?;
                    play::edit(
                        session,
                        &self.inspector,
                        id,
                        FieldEdit::Adjust(&path, if a[1] < 0. { -1 } else { 1 }),
                    )?;
                    return Ok("Live world updated");
                }
                "cancel" | "stop" => {
                    self.levels.suspended.clear();
                    self.session = None;
                    if self
                        .selected
                        .is_some_and(|id| !self.doc.current().objects.iter().any(|p| p.id == id))
                    {
                        self.selected = self.doc.current().objects.first().map(|p| p.id);
                    }
                    return Ok("Play stopped, Draft unchanged");
                }
                "canvas" => {
                    let view = self
                        .preview
                        .then(|| session.follow_view([720., 480.]).unwrap_or(self.camera));
                    session.direct(self.doc.current(), view, b)?;
                    return Ok("Move target set");
                }
                "restart" => {
                    let plan = session.actors.monitor.plan.clone();
                    if let Some(d) = session.preview_dir.clone() {
                        let map = project::stream_map(
                            self.doc.current(),
                            self.inspector.registry(),
                            &d.path().join("preview.xrscene"),
                        )?;
                        let mut next =
                            self.inspector
                                .profile()
                                .start_level(self.level_name(), &map, plan)?;
                        next.preview_dir = Some(d);
                        self.session = Some(next);
                        self.panels.mode = 0;
                        return Ok("Cell preview restarted");
                    }
                    let next = self.inspector.profile().start_level(
                        self.level_name(),
                        self.doc.current(),
                        plan,
                    )?;
                    self.keep_recording()?;
                    self.levels.suspended.clear();
                    self.session = Some(next);
                    self.panels.mode = 0;
                    return Ok("Restarted play");
                }
                "pause" => {
                    session
                        .runtime
                        .app
                        .ensure_committed()
                        .map_err(io::Error::other)?;
                    session.pause(!session.runtime.app.paused());
                    if !session.runtime.app.paused() {
                        session.live = false;
                    }
                    return Ok(if session.runtime.app.paused() {
                        "Paused, Inspect frame by frame"
                    } else {
                        "Resume"
                    });
                }
                "tick" | "step" => {
                    session
                        .runtime
                        .app
                        .ensure_committed()
                        .map_err(io::Error::other)?;
                    if action == "step" {
                        session.pause(true);
                    } else if session.runtime.app.paused() {
                        return Ok("Paused");
                    }
                    session.audio_mode(if action == "tick" {
                        self.tick_audio
                    } else {
                        super::play::AudioMode::Silent
                    });
                    let step = if action == "tick" {
                        xrack_game::play::Realtime::pulse(session)
                    } else {
                        session.step().map(|_| true)
                    };
                    if let Err(e) = step {
                        session.pause(true);
                        return Err(io::Error::other(e));
                    }
                    if matches!(step, Ok(true)) && action == "tick" {
                        self.gameplay.fixed(session);
                    }
                    if let Some((id, node)) =
                        self.motion_monitor.collect(session, self.levels.index)
                    {
                        self.selected = Some(id);
                        self.panels.mode = 6;
                        self.panels.graph = nodes::Selection {
                            object: Some(id),
                            node,
                            ..Default::default()
                        };
                        return Ok("Animation breakpoint hit, Frame complete");
                    }
                    return Ok("");
                }
                "model" | "flat" | "select" | "properties" | "next" | "prev" | "component"
                | "field-page" | "colliders" | "ground-colliders" => {}
                _ => return Err(invalid("Stop play to edit draft")),
            }
        }
        self.handle_document(action, a, b, confirm)
    }

    fn handle_document(
        &mut self,
        action: &str,
        a: [f64; 2],
        b: [f64; 2],
        confirm: bool,
    ) -> io::Result<&'static str> {
        let key = a[0] as u32;
        match action {
            "multi" => {
                self.multiple = !self.multiple;
                self.selected_set.clear();
                if self.multiple
                    && let Some(id) = self.selected
                {
                    self.selected_set.insert(id);
                }
                return Ok(
                    "Select several objects to edit them together. Open Arrange to preview alignment, spacing and parenting.",
                );
            }
            "watch" => {
                self.watch = if self.watch.is_some() {
                    None
                } else {
                    Some(watch::Watch::new(self.file.path(), &self.sources))
                };
                return Ok(if self.watch.is_some() {
                    "Hot reload on, Unsaved map edits are kept as drafts"
                } else {
                    "Hot reload off"
                });
            }
            "refresh-assets" => {
                let models = project::models(&self.sources)?;
                let images = project::images(&self.sources)?;
                let sounds = project::sounds(&self.sources)?;
                for (_, map) in self.documents() {
                    crate::board::validate(map, &images)?;
                    crate::play::validate_audio(map, &sounds)?;
                    workbench::motion::validate(map, &models)?;
                }
                self.assets = models;
                self.images = images;
                self.inspector.sounds(&sounds)?;
                self.sounds = sounds;
                self.audition = None;
                self.forest = Default::default();
                self.edited_models = Default::default();
                self.surfaces = Default::default();
                return Ok("Model and materials reimported, Draft unchanged");
            }
            "play" => {
                self.levels.suspended.clear();
                self.audition = None;
                self.multiple = false;
                self.selected_set.clear();
                self.validate_playtest()?;
                if crate::board::flat(self.doc.current()) {
                    self.preview = false;
                }
                self.session = Some(self.inspector.profile().start_level(
                    self.level_name(),
                    self.doc.current(),
                    self.debug_plan(),
                )?);
                if let Some(s) = &mut self.session {
                    s.runtime
                        .set_profiling(self.panels.mode == 3 || self.panels.detached);
                }
                self.brush = None;
                self.linking = false;
                return Ok("");
            }
            "component" => self.inspector.turn(a[0] as i32),
            "field-page" => self.inspector.turn_page(a[0] as i32),
            "colliders" => {
                self.colliders = !self.colliders;
                self.preview = true;
            }
            "ground-colliders" => {
                self.colliders = !self.colliders;
                self.preview = false;
            }
            "zoom" => {
                self.camera.zoom(if a[0] > 0. { 0.8 } else { 1.25 });
            }
            "projection" => {
                self.camera.set_perspective(!self.camera.perspective());
            }
            "camera-reset" => {
                self.camera = Default::default();
                self.tool = 0;
            }
            "camera-focus" => {
                let map = self.doc.current();
                let p = map
                    .objects
                    .iter()
                    .find(|o| Some(o.id) == self.selected)
                    .ok_or_else(|| invalid("Select an object first"))?;
                self.work.hidden.remove(&p.id);
                let at = play::position(map, p);
                self.camera.focus(at);
                self.deck.center(at);
                self.tool = 0;
            }
            "tool" => {
                self.tool = key.min(7) as u8;
                self.linking = false;
                self.brush = None;
                return Ok(match self.tool {
                    1 => "Drag horizontally to rotate. Drag vertically to pitch",
                    3 => "Drag canvas to orbit",
                    4 => "Drag canvas to pan",
                    5..=7 => "Drag on the model along the selected world axis",
                    2 => "Drag horizontally on model to scale, per 2 pixels 1%",
                    _ => "Drag model to move subtree",
                });
            }
            "filter-assets" | "filter-fields" => return Ok("Filtered"),
            "properties" => {
                self.properties = !self.properties;
                self.catalog = false;
            }
            "export" => {
                let output = self.file.path().with_extension("xrgame");
                if output.exists() {
                    return Err(invalid(
                        "Export directory already exists. Move the package or choose a new folder with --export.",
                    ));
                }
                self.export(&output)?;
                return Ok("Created a .xrgame project beside the map. Open it with --project.");
            }
            "load" => {
                if self.doc.dirty() && !confirm {
                    self.confirm = true;
                    return Ok("Click again to reload, Discard unsaved changes");
                }
                let (file, h) = Self::document(self.file.path(), false, self.inspector.registry())?;
                self.inspector.validate(h.current())?;
                for point in &h.current().objects {
                    if !self.palette.contains(&point.kind) {
                        self.palette.push(point.kind.clone())
                    }
                }
                if let Some(watch) = &mut self.watch {
                    watch.saved(file.path());
                }
                self.file = file;
                self.doc = h;
                self.selected = None;
            }
            "districts" => {
                self.districts = !self.districts;
                self.road_start = None;
                return Ok(if self.districts {
                    "Show cells and lane directions"
                } else {
                    "Hide cells and roads"
                });
            }
            "road" => {
                if self.road_start.take().is_some() {
                    return Ok("Link canceled");
                }
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select a road start first"))?;
                self.road_start = Some(id);
                self.linking = false;
                self.brush = None;
                self.multiple = false;
                self.districts = true;
                return Ok("Select the end to create a one-way lane, Esc Cancel");
            }
            "flat" | "model" => {
                self.road_start = None;
                self.preview = action == "model";
            }
            "cancel" => {}
            "content-search" => return Ok(""),
            "content-users" => {
                self.locate_users(key as usize)?;
                return Ok("Objects using this asset selected");
            }
            "content-bind" => {
                let name = self
                    .palette
                    .get(key as usize)
                    .ok_or_else(|| invalid("Select a model"))?;
                self.panels.asset = self
                    .assets
                    .keys()
                    .position(|k| k == name)
                    .ok_or_else(|| invalid("Only model assets can be applied"))?;
                return self.panel_action("bind-asset", a);
            }
            "asset" => {
                if a[0] < 0.
                    || key as usize >= self.palette.len() + self.doc.current().scene.prefabs().len()
                {
                    return Err(invalid("Asset removed"));
                }
                self.brush = Some(key as usize);
                self.tool = 0;
                self.panels.mode = 0;
                self.linking = false;
                return Ok("Click canvas to place, Esc Cancel");
            }
            "drop" | "canvas" if action == "drop" || self.brush.is_some() => {
                let index = if action == "drop" {
                    key as usize
                } else {
                    self.brush.ok_or_else(|| invalid("Select an asset"))?
                };
                let prefab = index.checked_sub(self.palette.len());
                let map = self.doc.current();
                let spatial = self.preview
                    && prefab
                        .is_none_or(|i| map.scene.prefabs().get(i).is_some_and(|p| p.is_spatial()));
                let destination = spatial
                    .then(|| {
                        self.scene_ground(b)
                            .map(|point| super::spatial::floor(map, point))
                    })
                    .transpose()?;
                let at = if let Some(world) = destination {
                    map.project_position(world)
                } else {
                    self.ground_at(b)?
                };
                let mut id = None;
                self.doc.edit(|map| {
                    id = match (prefab, destination) {
                        (Some(index), Some(world)) => {
                            map.instantiate_3d(index, world)?.first().copied()
                        }
                        (Some(index), None) => map.instantiate(index, at)?.first().copied(),
                        (None, Some(world)) => {
                            Some(super::spatial::place(map, &self.palette[index], world)?)
                        }
                        (None, None) => Some(map.place(&self.palette[index], at)?),
                    };
                    map.validate()
                })?;
                self.selected = id;
                self.multiple = false;
                self.selected_set.clear();
            }
            "select" | "canvas" => {
                let target = if action == "select" {
                    key
                } else if self.preview {
                    if let Some((key, _)) = self.pick_handle(a) {
                        key
                    } else {
                        play::pick(
                            &self.pick_meshes,
                            self.doc.current(),
                            self.region(),
                            &self.layer_tools.hidden,
                            a,
                            self.camera,
                        )?
                    }
                } else {
                    let p = project(self.doc.current(), a)?;
                    let (_, _, scale) = dimensions(self.doc.current());
                    let region = self.region();
                    let dist = |o: &xrack_game::map::Placement| {
                        f64::from(o.at[0].abs_diff(p[0])).hypot(f64::from(o.at[1].abs_diff(p[1])))
                    };
                    self.doc
                        .current()
                        .objects
                        .iter()
                        .filter(|o| {
                            region.contains(o.at)
                                && !self.layer_tools.hidden.contains(&o.id)
                                && dist(o) < scale * 0.75
                        })
                        .min_by(|a, b| dist(a).total_cmp(&dist(b)))
                        .ok_or_else(|| invalid("Select the marker center"))?
                        .id
                };
                if let Some(start) = self.road_start.take() {
                    self.doc.edit(|map| district::link(map, start, target))?;
                    self.selected = Some(target);
                    return Ok("One-way lane added, available in Junction Edit in properties");
                }
                if self.multiple && action == "select" {
                    if !self.selected_set.insert(target) {
                        self.selected_set.remove(&target);
                        self.selected = self.selected_set.last().copied();
                    } else {
                        self.selected = Some(target);
                    }
                    return Ok("Selection updated. Edit components in bulk");
                }
                if self.linking {
                    let id = self.selected.ok_or_else(|| invalid("No object selected"))?;
                    self.doc.edit(|map| map.reparent(id, Some(target)))?;
                } else {
                    if action == "canvas" && (a[0] - b[0]).hypot(a[1] - b[1]) >= 3. {
                        let tool = self
                            .preview
                            .then(|| self.pick_handle(a).map_or(self.tool, |(_, tool)| tool));
                        let group = self.targets(target);
                        let gizmo = self.gizmo();
                        let vertex_delta = self.vertex_shift(target, a, b);
                        if matches!(tool, Some(1 | 2 | 6))
                            || (tool.is_some() && self.doc.current().transform3d(target)?.is_some())
                        {
                            self.doc.edit(|map| {
                                drag_object(
                                    &self.inspector,
                                    map,
                                    target,
                                    &group,
                                    ViewDrag {
                                        vertex_delta,
                                        tool,
                                        camera: self.camera,
                                        gizmo,
                                        start: a,
                                        end: b,
                                    },
                                )
                            })?;
                        } else {
                            let delta = plane_translation(
                                self.doc.current(),
                                tool,
                                self.camera,
                                target,
                                gizmo,
                                a,
                                b,
                            )?;
                            self.doc.translate(&group, delta)?;
                        }
                    }
                    self.selected = Some(target);
                }
            }
            _ => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select an object first"))?;
                match action {
                    "reset-field" => {
                        let path = self.inspector.field(key as usize)?;
                        let targets = self.targets(id);
                        self.doc.transaction(
                            format!("Reset {}.{path}", self.inspector.name()),
                            |map| {
                                for &target in &targets {
                                    if map.scene.components(target).is_some_and(|data| {
                                        data.contains_key(self.inspector.name())
                                    }) {
                                        self.inspector.reset(map, target, &path)?;
                                    }
                                }
                                Ok::<_, io::Error>(())
                            },
                        )?;
                    }
                    "waypoint" if self.properties && self.inspector.name() == "Patrol" => {
                        self.placing = !self.placing;
                        self.brush = None;
                        self.linking = false;
                        return Ok(if self.placing {
                            "Click ground to add waypoint, Esc End"
                        } else {
                            "Path editing finished"
                        });
                    }
                    "drop-point" | "earlier" | "later"
                        if self.properties && self.inspector.name() == "Patrol" =>
                    {
                        let i = self
                            .inspector
                            .page()
                            .checked_sub(1)
                            .ok_or_else(|| invalid("Open Waypoints"))?;
                        let (edit, next) = match action {
                            "drop-point" => (ListEdit::Remove(i), i),
                            "earlier" if i > 0 => (ListEdit::Move { from: i, to: i - 1 }, i - 1),
                            "later" => (ListEdit::Move { from: i, to: i + 1 }, i + 1),
                            _ => return Err(invalid("Already first point")),
                        };
                        self.doc.edit(|map| {
                            self.inspector.update(
                                map,
                                id,
                                "Patrol",
                                Some(FieldEdit::List("points", edit)),
                            )
                        })?;
                        self.inspector.select_page(next + 1);
                    }
                    "adjust" => {
                        let field = self.inspector.field(key as usize)?;
                        self.edit_field(
                            id,
                            FieldEdit::Adjust(&field, if a[1] < 0. { -1 } else { 1 }),
                        )?;
                    }
                    "toggle-component" => {
                        let ids = self.targets(id);
                        let name = self.inspector.name();
                        let remove = self
                            .doc
                            .current()
                            .scene
                            .components(id)
                            .is_some_and(|d| d.contains_key(name));
                        self.doc.edit(|map| {
                            for key in ids {
                                if map
                                    .scene
                                    .components(key)
                                    .is_some_and(|d| d.contains_key(name))
                                    == remove
                                {
                                    self.inspector.toggle(map, key)?;
                                }
                            }
                            materials::validate(map)
                        })?;
                    }
                    "copy-component" => {
                        let name = self.inspector.name();
                        let data = self
                            .doc
                            .current()
                            .scene
                            .components(id)
                            .and_then(|d| d.get(name))
                            .ok_or_else(|| invalid("No component to copy"))?;
                        self.clipboard = Some((name.into(), data.clone()));
                        return Ok("Component copied. Select target to paste");
                    }
                    "paste-component" => {
                        let (name, data) = self
                            .clipboard
                            .as_ref()
                            .ok_or_else(|| invalid("Copy a component first"))?;
                        let ids = self.targets(id);
                        let registry = self.inspector.registry();
                        self.doc.edit(|map| {
                            for target in ids {
                                let mut record =
                                    map.scene.components(target).cloned().unwrap_or_default();
                                registry
                                    .attach_data(&mut record, name)
                                    .map_err(io::Error::other)?;
                                record.insert(name.clone(), data.clone());
                                map.set_components(target, record)?;
                            }
                            map.validate_references(registry)
                        })?;
                    }
                    "attach" => {
                        self.linking = true;
                        self.brush = None;
                        return Ok("Select a new parent. Keep world coordinates.");
                    }
                    "detach" => {
                        self.doc.edit(|map| map.reparent(id, None))?;
                    }
                    "delete" => {
                        self.doc.edit(|map| {
                            map.remove(id);
                            materials::validate(map)?;
                            map.validate()
                        })?;
                        self.selected = None;
                    }
                    "prefab" => {
                        self.doc.edit(|map| {
                            map.capture_hierarchy(
                                format!("Prefab {:02}", map.scene.prefabs().len() + 1),
                                id,
                                self.inspector.registry(),
                            )?;
                            map.validate()
                        })?;
                    }
                    "apply" => {
                        self.doc
                            .edit(|m| m.apply_registered(id, self.inspector.registry()))?;
                    }
                    "revert" => {
                        self.doc.edit(|m| m.reset_instance(id))?;
                    }
                    "unlink" => {
                        self.doc.edit(|m| {
                            if !m.detach_prefab(id)? {
                                return Err(invalid("No prefab linked to this object"));
                            }
                            m.validate()
                        })?;
                    }
                    "copy" => {
                        let mut created = None;
                        self.doc.edit(|map| {
                            let src = map
                                .get_mut(id)
                                .ok_or_else(|| invalid("Object not found"))?
                                .clone();
                            let delta = map.tile_size[0];
                            let x = if src.at[0] >= delta {
                                src.at[0] - delta
                            } else {
                                src.at[0].saturating_add(delta)
                            };
                            let copy = map.place(&src.kind, [x, src.at[1]])?;
                            map.reparent(copy, map.scene.parent_id(id))?;
                            if let Some(mut data) = map.scene.components(id).cloned() {
                                if map.transform3d(id)?.is_some() {
                                    let offset =
                                        (f64::from(x) - f64::from(src.at[0])) / map.scene_units().2;
                                    let at = map.world_pose(id)?.then(
                                        xrack_game::transform::LocalTransform::at(offset, 0., 0.).0,
                                    );
                                    let pose =
                                        map.relative_pose(copy, at, map.scene.parent_id(copy))?;
                                    data.insert(
                                        xrack_game::scene::TRANSFORM.into(),
                                        pose.fields()?,
                                    );
                                }
                                map.set_components(copy, data)?;
                            }
                            created = Some(copy);
                            map.validate()
                        })?;
                        self.selected = created;
                    }
                    _ => return Err(invalid("Unknown action")),
                }
            }
        }
        self.reconcile_selection();
        // An empty notice lets Studio display a localized hint for the active mode.
        Ok("")
    }
}
