//! Remote authoring state. Scene bytes remain opaque to the editor. Cursor
//! movement is deferred until the corresponding player reply is accepted.
use super::{ConnectedPlayer, Request, invalid, objects::Panel};
use connected_ui::{TreeItem, ViewMark};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
use xrack_game::map::History;
use xrack_game_editor::ipc::{
    objects::{Object, Target, View},
    scene::{Action, MAX_SELECTION, Timeline, Tree},
};

#[derive(Clone, PartialEq)]
struct Snapshot {
    scene: Arc<[u8]>,
    project: Option<super::tools::Bundle>,
}
pub(super) struct Outliner {
    tree: Option<Tree>,
    pub world: u64,
    live: bool,
    focus: bool,
    selected: Vec<u64>,
    collapsed: BTreeSet<(bool, u64)>,
    pub targets: Vec<Target>,
    component: String,
    history: History<Snapshot>,
    selections: BTreeMap<u64, Vec<u64>>,
    timeline: Timeline,
    projection: Vec<[u32; 3]>,
    stroke: Option<[u16; 2]>,
}
impl Outliner {
    /// Observe only the latest acknowledged host projection. Do not subscribe or step.
    pub(super) fn devtools(
        &self,
        call: &xrack_devtools_bridge::Call,
    ) -> xrack_devtools_bridge::Reply {
        use serde_json::{Value, json};
        use xrack_devtools_bridge::Fault;
        let tree = self
            .tree
            .as_ref()
            .filter(|t| t.world == self.world)
            .ok_or_else(|| Fault::new("NOT_CAPTURED", "Waiting for an acknowledged scene tree"))?;
        let revision = self.history.revision().to_string();
        if call
            .args
            .get("worldId")
            .is_some_and(|id| id != &tree.world.to_string())
        {
            return Err(Fault::new("CURSOR_STALE", "The connected world changed"));
        }
        if call
            .args
            .get("expectedRevision")
            .is_some_and(|v| v != &revision)
            || call
                .args
                .get("documentId")
                .is_some_and(|id| id != &self.history.identity().to_string())
        {
            return Err(Fault::new(
                "REVISION_CONFLICT",
                "The connected scene changed",
            ));
        }
        let mut result = json!({"worldId":tree.world.to_string(),"documentId":self.history.identity().to_string(),
            "revision":revision,"catalog":tree.catalog.to_string(),"dirty":self.history.dirty(),
            "scope":if self.live {"live"} else {"draft"},"editable":false,
            "ids":self.selected.iter().map(u64::to_string).collect::<Vec<_>>()});
        let selected_only = call.op == "studio.selection@1";
        let live = call.op == "game.inspect@1" || selected_only && self.live;
        let offset = call.args["offset"].as_u64().unwrap_or(0) as usize;
        let limit = if selected_only {
            MAX_SELECTION
        } else {
            call.args["limit"].as_u64().unwrap_or(32).clamp(1, 48) as usize
        };
        let rows: Vec<Value> = if live {
            tree.live
                .iter()
                .filter(|o| !selected_only || self.selected.contains(&o.object.id))
                .skip(offset)
                .take(limit)
                .map(|o| {
                    json!({"id":o.object.id.to_string(),
                    "parent":o.parent.map(|id|id.to_string()), "label":o.object.label,
                    "components":o.object.components})
                })
                .collect()
        } else {
            tree.nodes
                .iter()
                .filter(|o| !selected_only || self.selected.contains(&u64::from(o.id)))
                .skip(offset)
                .take(limit)
                .map(|o| {
                    json!({"id":o.id.to_string(),"kind":o.kind,
                    "parent":o.parent.map(|id|id.to_string()),"label":o.label,
                    "tile":o.at,"worldPosition":o.position,"prefab":o.prefab})
                })
                .collect()
        };
        let count = if selected_only {
            rows.len()
        } else if live {
            tree.live.len()
        } else {
            tree.nodes.len()
        };
        let next = offset.saturating_add(rows.len());
        result["objects"] = Value::Array(rows);
        result["count"] = json!(count);
        result["nextOffset"] = json!((next < count).then_some(next));
        result["scope"] = json!(if live { "live" } else { "draft" });
        result["sampleKind"] = json!(if live {
            "acknowledgedLiveTree"
        } else {
            "acknowledgedSceneTree"
        });
        Ok(result)
    }

    pub fn new(document: &super::Document) -> Self {
        let mut history = History::new(
            Snapshot {
                scene: Arc::from(document.bytes.as_slice()),
                project: document
                    .workspace
                    .clone()
                    .map(super::tools::Bundle::existing),
            },
            32,
        );
        history.mark_saved();
        Self {
            tree: None,
            world: 0,
            live: false,
            focus: false,
            selected: Vec::new(),
            collapsed: BTreeSet::new(),
            targets: Vec::new(),
            component: String::new(),
            history,
            selections: BTreeMap::new(),
            timeline: Timeline::default(),
            projection: Vec::new(),
            stroke: None,
        }
    }
    pub fn request(&self) -> Request {
        Request::Outliner { world: self.world }
    }
    fn buttons(&self, ui: &mut ConnectedPlayer) {
        ui.set_can_undo(if self.live {
            self.timeline.undo
        } else {
            ui.get_writable() && self.history.can_undo()
        });
        ui.set_can_redo(if self.live {
            self.timeline.redo
        } else {
            ui.get_writable() && self.history.can_redo()
        });
        ui.set_dirty(self.history.dirty());
    }
    fn project(&self, ui: &mut ConnectedPlayer) {
        ui.set_marks(
            self.projection
                .iter()
                .filter_map(|&[id, x, y]| {
                    let key = u64::from(id);
                    (self.selected.contains(&key)
                        && x < xrack_game_editor::ipc::WIDTH
                        && y < xrack_game_editor::ipc::HEIGHT)
                        .then_some(ViewMark {
                            screen_x: x.into(),
                            screen_y: y.into(),
                            active: self.selected.last() == Some(&key),
                        })
                })
                .collect(),
        );
    }
    pub fn observe(&mut self, ui: &mut ConnectedPlayer, view: &View) {
        if let Some(projection) = &view.projection {
            self.projection = projection.clone();
            self.project(ui);
        }
        self.timeline = view.history.unwrap_or_default();
        self.buttons(ui);
    }
    pub fn start(&mut self, ui: &mut ConnectedPlayer, view: &View) {
        if view.world != self.world {
            self.collapsed.retain(|(live, _)| !*live);
            if self.live {
                self.selected.clear();
                self.component.clear();
            }
            self.live = false;
            self.focus = false;
        }
        self.world = view.world;
        self.stroke = None;
        self.targets.clear();
        self.tree = None;
        ui.set_tree(vec![]);
        ui.set_live(self.live);
        ui.set_confirm_delete(false);
        ui.set_primary_name(String::new());
        ui.set_position(String::new());
        ui.set_writable(view.can_export);
        self.observe(ui, view);
    }
    pub fn cursor(&self) -> u64 {
        self.history.cursor()
    }
    pub fn dirty(&self) -> bool {
        self.history.dirty()
    }
    pub fn rebase(&mut self, bytes: &[u8], clean: bool) -> io::Result<()> {
        self.record(bytes, None)?;
        self.history.invalidate_saved_revision();
        if clean {
            self.history.mark_saved();
        }
        Ok(())
    }
    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }
    pub fn saved(&mut self, ui: &mut ConnectedPlayer) {
        self.history.mark_saved();
        self.buttons(ui);
    }
    pub fn bundle_path(&self) -> Option<&std::path::Path> {
        self.history
            .current()
            .project
            .as_ref()
            .map(|v| v.path.as_path())
    }
    pub fn selected(&self) -> Option<u32> {
        if self.live {
            None
        } else {
            self.selected.last().and_then(|id| (*id).try_into().ok())
        }
    }
    pub fn record(&mut self, bytes: &[u8], ids: Option<Vec<u32>>) -> io::Result<()> {
        self.commit(bytes, ids, None)
    }
    pub fn commit(
        &mut self,
        bytes: &[u8],
        ids: Option<Vec<u32>>,
        bundle: Option<super::tools::Bundle>,
    ) -> io::Result<()> {
        self.selections
            .insert(self.history.cursor(), self.selected.clone());
        self.history.transaction("Remote edit", |snapshot| {
            snapshot.scene = Arc::from(bytes);
            if bundle.is_some() {
                snapshot.project = bundle;
            }
            Ok::<_, io::Error>(())
        })?;
        if let Some(ids) = ids {
            self.selected = ids.into_iter().map(u64::from).collect();
        }
        self.selections
            .insert(self.history.cursor(), self.selected.clone());
        self.selections
            .retain(|id, _| self.history.points().any(|p| p.id == *id));
        Ok(())
    }
    pub fn snapshot(&self, point: u64) -> io::Result<(Vec<u8>, Option<&std::path::Path>)> {
        [false, true]
            .into_iter()
            .filter_map(|redo| self.history.adjacent_snapshot(redo))
            .find(|(cursor, _)| *cursor == point)
            .map(|(_, bytes)| {
                (
                    bytes.scene.to_vec(),
                    bytes.project.as_ref().map(|p| p.path.as_path()),
                )
            })
            .ok_or_else(|| invalid("Stale history cursor"))
    }
    pub fn restored(&mut self, point: u64) -> io::Result<Vec<u8>> {
        if !self.history.seek(point) {
            return Err(invalid("Unknown history cursor"));
        }
        self.selected = self.selections.get(&point).cloned().unwrap_or_default();
        Ok(self.history.current().scene.to_vec())
    }
    fn travel(&self, redo: bool) -> Option<Request> {
        if self.live {
            if !(if redo {
                self.timeline.redo
            } else {
                self.timeline.undo
            }) {
                return None;
            }
            Some(Request::Travel {
                world: self.world,
                revision: self.timeline.revision,
                redo,
            })
        } else {
            let (point, _) = self.history.adjacent_snapshot(redo)?;
            Some(Request::Restore {
                world: self.world,
                point,
            })
        }
    }
    fn exists(tree: &Tree, live: bool, id: u64) -> bool {
        if live {
            tree.live.iter().any(|n| n.object.id == id)
        } else {
            tree.nodes.iter().any(|n| u64::from(n.id) == id)
        }
    }
    pub fn install(
        &mut self,
        ui: &mut ConnectedPlayer,
        panel: &mut Panel,
        tree: Tree,
    ) -> io::Result<Request> {
        if tree.world != self.world {
            return Err(invalid("Scene world changed"));
        }
        let mut options = tree.palette.clone();
        options.extend(tree.prefabs.iter().map(|(name, _)| format!("◇  {name}")));
        if ui.get_asset_index() as usize >= options.len() {
            ui.set_asset_index(0);
        }
        ui.set_palette_items(options);
        ui.set_viewport_tools(tree.viewport.is_some());
        ui.set_brushes(
            tree.viewport
                .as_ref()
                .map(|v| v.brushes.clone())
                .unwrap_or_default(),
        );
        if self.focus {
            self.live = true;
            self.selected = tree.focus.into_iter().collect();
            self.focus = false;
            ui.set_query(String::new());
        }
        self.selected
            .retain(|&id| Self::exists(&tree, self.live, id));
        if self.selected.is_empty() {
            let first = if self.live {
                tree.focus
                    .or_else(|| tree.live.first().map(|n| n.object.id))
            } else {
                tree.nodes
                    .iter()
                    .find(|n| n.object.is_some())
                    .or_else(|| tree.nodes.first())
                    .map(|n| u64::from(n.id))
            };
            self.selected.extend(first);
        }
        let old = ui.get_observation();
        let previous = self.targets.clone();
        self.tree = Some(tree);
        let request = self.subscribe(ui, panel)?;
        if !previous.is_empty() && previous == self.targets {
            ui.set_observation(old);
        }
        Ok(request)
    }
    pub fn rows(&self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        let Some(tree) = &self.tree else {
            return Ok(());
        };
        let mut names = BTreeMap::new();
        let mut children: BTreeMap<Option<u64>, Vec<u64>> = BTreeMap::new();
        if self.live {
            for row in &tree.live {
                children.entry(row.parent).or_default().push(row.object.id);
                names.insert(row.object.id, row.object.label.clone());
            }
        } else {
            for row in &tree.nodes {
                children
                    .entry(row.parent.map(u64::from))
                    .or_default()
                    .push(u64::from(row.id));
                let label = if row.label.is_empty() {
                    row.kind.clone()
                } else {
                    format!("{} · {}", row.label, row.kind)
                };
                names.insert(u64::from(row.id), label);
            }
        }
        let filter = ui.get_query().trim().to_lowercase();
        let mut stack: Vec<_> = children
            .remove(&None)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .map(|k| (k, 0, false))
            .collect();
        let mut seen = BTreeSet::new();
        let mut rows = Vec::new();
        while let Some((id, level, hidden)) = stack.pop() {
            if !seen.insert(id) {
                return Err(invalid("Repeated scene node"));
            }
            let folded = self.collapsed.contains(&(self.live, id));
            let kids = children.remove(&Some(id)).unwrap_or_default();
            let title = format!(
                "{}  ·  #{}",
                names.get(&id).ok_or_else(|| invalid("Invalid scene row"))?,
                id
            );
            if (filter.is_empty() && !hidden)
                || (!filter.is_empty() && title.to_lowercase().contains(&filter))
            {
                rows.push(TreeItem {
                    key: id.try_into().map_err(|_| invalid("Invalid scene ID"))?,
                    slot: rows.len() as i64,
                    level,
                    title,
                    branch: !kids.is_empty(),
                    folded,
                    marked: self.selected.contains(&id),
                    primary: self.selected.last() == Some(&id),
                });
            }
            stack.extend(
                kids.into_iter()
                    .rev()
                    .map(|k| (k, level + 1, hidden || folded)),
            );
        }
        if !children.is_empty() || seen.len() != names.len() {
            return Err(invalid("Missing parent or cyclic scene"));
        }
        ui.set_tree(rows);
        Ok(())
    }
    fn subscribe(&mut self, ui: &mut ConnectedPlayer, panel: &mut Panel) -> io::Result<Request> {
        self.rows(ui)?;
        let tree = self
            .tree
            .as_ref()
            .ok_or_else(|| invalid("Waiting for scene"))?;
        ui.set_confirm_delete(false);
        ui.set_live(self.live);
        ui.set_selection_size(self.selected.len() as i64);
        ui.set_observation(String::new());
        ui.set_linked(false);
        ui.set_position(String::new());
        ui.set_primary_name(String::new());
        ui.set_rename_text(String::new());
        self.buttons(ui);
        self.project(ui);
        let primary = self.selected.last().copied();
        let (count, index) = if self.live {
            (
                tree.live.len(),
                tree.live.iter().position(|r| Some(r.object.id) == primary),
            )
        } else {
            (
                tree.nodes.len(),
                tree.nodes
                    .iter()
                    .position(|r| Some(u64::from(r.id)) == primary),
            )
        };
        ui.set_object_count(count as i64);
        ui.set_object_number(index.map(|i| i as i64 + 1).unwrap_or_default());
        if let Some(id) = primary {
            if self.live {
                if let Some(n) = tree.live.iter().find(|r| r.object.id == id) {
                    ui.set_primary_name(format!("{} · #{id}", n.object.label));
                }
            } else if let Some(n) = tree.nodes.iter().find(|n| u64::from(n.id) == id) {
                ui.set_primary_name(format!(
                    "{} · #{id}",
                    if n.label.is_empty() {
                        &n.kind
                    } else {
                        &n.label
                    }
                ));
                ui.set_rename_text(n.label.clone());
                ui.set_linked(n.prefab && self.selected.len() == 1);
                let coord = |axis: usize| {
                    let value = |node: &xrack_game_editor::ipc::scene::Node| {
                        node.position
                            .map_or(f64::from(node.at[axis]), |p| p[axis * 2])
                    };
                    if tree.nodes.iter().any(|r| {
                        self.selected.contains(&u64::from(r.id))
                            && (r.position.is_some() != n.position.is_some()
                                || value(r) != value(n))
                    }) {
                        "—".into()
                    } else {
                        value(n).to_string()
                    }
                };
                ui.set_position(format!(
                    "X  {}       Z  {}    {}",
                    coord(0),
                    coord(1),
                    if n.overridden { "◆" } else { "" }
                ));
            }
        }
        let objects: Vec<&Object> = self
            .selected
            .iter()
            .rev()
            .filter_map(|&id| {
                if self.live {
                    tree.live
                        .iter()
                        .find(|n| n.object.id == id)
                        .map(|n| &n.object)
                } else {
                    tree.nodes
                        .iter()
                        .find(|n| u64::from(n.id) == id)
                        .and_then(|n| n.object.as_ref())
                }
            })
            .collect();
        let mut common = objects.first().map(|row| (*row).clone());
        if let Some(row) = &mut common {
            row.components.retain(|k, v| {
                objects.len() == self.selected.len()
                    && objects.iter().all(|o| o.components.get(k) == Some(v))
            });
        }
        self.targets.clear();
        if let Some(row) = &common {
            if !row.components.contains_key(&self.component) {
                self.component = row.components.keys().next().cloned().unwrap_or_default();
            }
            if let Some(version) = row.components.get(&self.component) {
                self.targets = objects
                    .iter()
                    .map(|o| Target {
                        world: self.world,
                        object: o.id,
                        component: self.component.clone(),
                        version: *version,
                    })
                    .collect();
            }
        }
        panel.selection(ui, tree.catalog, common);
        ui.set_live(self.live);
        Ok(self.inspect(0))
    }
    pub fn inspect(&self, offset: u32) -> Request {
        match self.targets.as_slice() {
            [] => Request::Unsubscribe,
            [target] => Request::Inspect {
                target: target.clone(),
                offset,
            },
            _ => Request::InspectMany {
                targets: self.targets.clone(),
                offset,
            },
        }
    }
    pub fn patch(&self, req: Request) -> Request {
        match req {
            Request::Patch {
                revision, edits, ..
            } if self.targets.len() > 1 => Request::PatchMany {
                targets: self.targets.clone(),
                revision,
                edits,
            },
            req => req,
        }
    }
    pub fn pick(
        &mut self,
        ui: &mut ConnectedPlayer,
        panel: &mut Panel,
        key: u64,
        mode: &str,
    ) -> io::Result<Option<Request>> {
        if self
            .tree
            .as_ref()
            .is_none_or(|tree| !Self::exists(tree, self.live, key))
        {
            return Ok(None);
        }
        match mode {
            "fold" => {
                if !self.collapsed.remove(&(self.live, key)) {
                    self.collapsed.insert((self.live, key));
                }
                self.rows(ui)?;
                return Ok(None);
            }
            "toggle" => {
                if self.selected.contains(&key) {
                    self.selected.retain(|&id| id != key);
                } else if self.selected.len() < MAX_SELECTION {
                    self.selected.push(key);
                } else {
                    return Err(invalid("Selection limit reached"));
                }
            }
            "pick" => self.selected = vec![key],
            _ => return Ok(None),
        }
        self.subscribe(ui, panel).map(Some)
    }
    pub fn prefer(&mut self, name: String) {
        self.component = name;
    }
    pub fn component(
        &mut self,
        ui: &mut ConnectedPlayer,
        panel: &mut Panel,
        name: String,
    ) -> io::Result<Option<Request>> {
        self.component = name;
        self.subscribe(ui, panel).map(Some)
    }
    pub(super) fn author(&self, ui: &ConnectedPlayer, action: Action) -> Option<Request> {
        if self.live || !ui.get_writable() || !ui.get_paused() {
            return None;
        }
        Some(Request::Author {
            world: self.world,
            ids: self.selected.iter().map(|id| *id as u32).collect(),
            action,
        })
    }
    pub fn tool(
        &self,
        ui: &ConnectedPlayer,
        op: i64,
        x: &str,
        z: &str,
        kind: i64,
    ) -> io::Result<Option<Request>> {
        let number = |s: &str| {
            s.trim()
                .parse::<i32>()
                .map_err(|_| invalid("Expected a map coordinate"))
        };
        let positive = |s: &str| {
            s.trim()
                .parse::<u32>()
                .map_err(|_| invalid("Expected an unsigned coordinate"))
        };
        let spatial = self
            .tree
            .as_ref()
            .and_then(|t| t.nodes.iter().find(|node| Some(node.id) == self.selected()))
            .and_then(|node| node.position);
        let meters = |text: &str| {
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| invalid("Expected a finite world coordinate"))
        };
        if op == 2
            && let Some(tree) = &self.tree
            && let Some(index) = (kind as usize).checked_sub(tree.palette.len())
        {
            let (_, spatial) = tree
                .prefabs
                .get(index)
                .ok_or_else(|| invalid("Select a prefab"))?;
            let action = if *spatial {
                Action::PlaceSpatialPrefab {
                    index,
                    position: [meters(x)?, 0., meters(z)?],
                }
            } else {
                Action::PlacePrefab {
                    index,
                    at: [positive(x)?, positive(z)?],
                }
            };
            return Ok(self.author(ui, action));
        }
        let action = match op {
            0 | 1 if spatial.is_some() => {
                let delta = [meters(x)?, 0., meters(z)?];
                if op == 0 {
                    Action::TranslateSpatial { delta }
                } else {
                    Action::DuplicateSpatial { delta }
                }
            }
            2 if spatial.is_some() => Action::CreateSpatial {
                kind: self
                    .tree
                    .as_ref()
                    .and_then(|t| t.palette.get(kind as usize))
                    .ok_or_else(|| invalid("Invalid object class"))?
                    .clone(),
                local: xrack_game::scene::SceneTransform::at([meters(x)?, 0., meters(z)?]),
                parent: None,
            },
            11 | 12 if spatial.is_some() => {
                let position = spatial.ok_or_else(|| invalid("Missing position"))?;
                let mut delta = [0.; 3];
                let axis = if op == 11 { 0 } else { 2 };
                delta[axis] = meters(if op == 11 { x } else { z })? - position[axis];
                Action::TranslateSpatial { delta }
            }
            0 => Action::Translate {
                delta: [number(x)?, number(z)?],
            },
            1 => Action::Duplicate {
                delta: [number(x)?, number(z)?],
            },
            2 => Action::Create {
                kind: self
                    .tree
                    .as_ref()
                    .and_then(|t| t.palette.get(kind as usize))
                    .ok_or_else(|| invalid("Invalid object class"))?
                    .clone(),
                at: [positive(x)?, positive(z)?],
                parent: None,
            },
            3 | 4 => Action::Align {
                axis: (op - 3) as usize,
            },
            5 | 6 => Action::Distribute {
                axis: (op - 5) as usize,
            },
            7 | 8 => Action::Rotate { clockwise: op == 7 },
            9 => Action::Snap { step: positive(x)? },
            10 => Action::Scale {
                percent: positive(x)?,
            },
            11 | 12 => Action::Position {
                axis: (op - 11) as usize,
                value: positive(if op == 11 { x } else { z })?,
            },
            _ => return Err(invalid("Invalid layout operation")),
        };
        Ok(self.author(ui, action))
    }
    /// Return None for any contact owned by the game HUD. Once an editor
    /// gesture starts, cancellation or leaving the work area discards it.
    pub fn pointer(
        &mut self,
        ui: &ConnectedPlayer,
        phase: i64,
        at: [u16; 2],
        extend: bool,
    ) -> Option<io::Result<Option<Request>>> {
        let tree = self.tree.as_ref()?;
        let [l, t, r, b] = tree.viewport.as_ref()?.bounds;
        let inside = (l..=r).contains(&at[0]) && (t..=b).contains(&at[1]);
        let edit = ui.get_paused() && !self.live && ui.get_viewport_mode() != 3;
        if phase == 0 {
            self.stroke = None;
            if !edit || !inside {
                return None;
            }
            self.stroke = Some(at);
            return Some(Ok(None));
        }
        let from = self.stroke?;
        if phase == 1 {
            return Some(Ok(None));
        }
        self.stroke = None;
        if phase != 2 || !edit || !inside {
            return Some(Ok(None));
        }
        Some((|| {
            use xrack_game_editor::ipc::scene::Tool;
            let tool = match ui.get_viewport_mode() {
                0 => Tool::Pick,
                1 => Tool::Place {
                    kind: tree
                        .palette
                        .get(ui.get_asset_index() as usize)
                        .ok_or_else(|| invalid("Invalid asset"))?
                        .clone(),
                },
                2 => Tool::Paint {
                    brush: ui
                        .get_brush_index()
                        .try_into()
                        .map_err(|_| invalid("Invalid brush"))?,
                    radius: ui
                        .get_brush_size()
                        .trim()
                        .parse()
                        .map_err(|_| invalid("Expected a brush radius in half-units"))?,
                },
                _ => return Ok(None),
            };
            Ok(Some(Request::Gesture {
                world: self.world,
                ids: self.selected.iter().map(|id| *id as u32).collect(),
                tool,
                from,
                to: at,
                extend,
            }))
        })())
    }
    pub fn command(
        &mut self,
        ui: &mut ConnectedPlayer,
        panel: &mut Panel,
        cmd: &str,
    ) -> io::Result<Option<Request>> {
        if cmd != "delete" {
            ui.set_confirm_delete(false);
        }
        match cmd {
            "center" if !self.live => {
                return Ok(self.selected.last().map(|id| Request::Center {
                    world: self.world,
                    id: *id as u32,
                }));
            }
            "focus-object" => {
                self.focus = true;
                return Ok(Some(self.request()));
            }
            "draft-tab" | "live-tab" => {
                self.live = cmd == "live-tab";
                self.focus = self.live;
                self.selected.clear();
                self.component.clear();
                ui.set_query(String::new());
                return Ok(Some(self.request()));
            }
            "select-visible" => {
                let rows = ui.get_tree();
                if rows.len() > MAX_SELECTION {
                    return Err(invalid(
                        "Filter the hierarchy before selecting this many objects",
                    ));
                }
                self.selected = rows.iter().map(|r| r.key as u64).collect();
            }
            "clear-selection" => self.selected.clear(),
            "next-page" => {
                let Some(current) = &panel.active else {
                    return Ok(None);
                };
                let next = current.offset + xrack_game_editor::ipc::objects::PAGE as u32;
                return Ok(Some(self.inspect(if next < current.total {
                    next
                } else {
                    0
                })));
            }
            "undo" | "redo" => {
                ui.set_paused(true);
                return Ok(self.travel(cmd == "redo"));
            }
            "parent" | "unparent" if self.live && ui.get_paused() && !self.selected.is_empty() => {
                let Some(tree) = &self.tree else {
                    return Ok(None);
                };
                let mut ids = self.selected.clone();
                let parent = if cmd == "parent" { ids.pop() } else { None };
                if ids.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(Request::Relink {
                    world: self.world,
                    catalog: tree.catalog,
                    ids,
                    parent,
                }));
            }
            "parent" if self.selected.len() > 1 => {
                let mut ids = self.selected.clone();
                let parent = ids.pop().map(|id| id as u32);
                let mut req = self.author(ui, Action::Parent { parent });
                if let Some(Request::Author { ids: items, .. }) = &mut req {
                    *items = ids.into_iter().map(|id| id as u32).collect();
                }
                return Ok(req);
            }
            "unparent" => return Ok(self.author(ui, Action::Parent { parent: None })),
            "capture-prefab" if ui.get_cargo_project() => {
                return Ok(self.author(
                    ui,
                    Action::CapturePrefab {
                        name: ui.get_rename_text().trim().to_owned(),
                    },
                ));
            }
            "rename" => {
                return Ok(self.author(
                    ui,
                    Action::Rename {
                        label: ui.get_rename_text(),
                    },
                ));
            }
            "delete" if !ui.get_confirm_delete() => {
                ui.set_confirm_delete(true);
                return Ok(None);
            }
            "delete" => {
                ui.set_confirm_delete(false);
                return Ok(self.author(ui, Action::Delete));
            }
            "prefab-apply" => return Ok(self.author(ui, Action::ApplyPrefab)),
            "prefab-reset" => return Ok(self.author(ui, Action::ResetPrefab)),
            "prefab-detach" => return Ok(self.author(ui, Action::DetachPrefab)),
            _ => return Ok(None),
        }
        self.subscribe(ui, panel).map(Some)
    }
}
