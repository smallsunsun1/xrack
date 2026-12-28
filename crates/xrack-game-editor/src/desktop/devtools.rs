//! Local draft inspection and single-use Studio-approved transforms.
//! Only the event-loop thread touches Editor, the UI or the undo stack.
use super::{Editor, PluginEvent, Studio, WorldMap, spatial};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
use xrack_devtools_bridge::{Call, Fault, Reply, Server, random_id};
use xrack_runtime::{ComponentLifetime, SceneScope, WeakComponent};

const READ: &[&str] = &["studio.selection@1", "scene.describe@1", "game.inspect@1"];
const EDIT: &[&str] = &[
    "scene.translate.preview@1",
    "scene.plan.status@1",
    "scene.apply@1",
    "scene.undo@1",
    "transaction.status@1",
];
const TTL: Duration = Duration::from_secs(60);

struct Owner {
    lifetime: ComponentLifetime,
    editor: Rc<RefCell<Editor>>,
}

pub(super) fn attach(editor: &Rc<RefCell<Editor>>, ui: &mut Studio, scope: &mut SceneScope) {
    let Some(root) = std::env::var_os("XRACK_DEVTOOLS_PROJECT") else {
        return;
    };
    let edit = std::env::var_os("XRACK_DEVTOOLS_EDIT").is_some_and(|v| v == "1");
    if let Err(err) = listen(editor, ui, scope, &PathBuf::from(root), edit) {
        eprintln!("Studio DevTools unavailable: {err}");
    }
}

fn listen(
    editor: &Rc<RefCell<Editor>>,
    ui: &mut Studio,
    scope: &mut SceneScope,
    path: &Path,
    edit: bool,
) -> io::Result<()> {
    let root = path.canonicalize()?;
    let mut ops = READ.to_vec();
    let state = editor.borrow();
    if state.peer.is_some() || state.playtest.is_some() || !inside(&state, &root) {
        return Ok(());
    }
    if edit {
        ops.extend_from_slice(EDIT);
    }
    let label = state.level_name().to_owned();
    drop(state);
    let owner = Rc::new(Owner {
        lifetime: ComponentLifetime::default(),
        editor: editor.clone(),
    });
    let weak = WeakComponent::new(&owner, &owner.lifetime, std::convert::identity);
    let window = ui.as_weak();
    let server = Server::start(&root, "studio.local", &label, &ops, move |call| {
        let (tx, rx) = mpsc::sync_channel(1);
        let target = window.clone();
        let deadline = call.deadline;
        weak.upgrade_in_event_loop(move |owner| {
            let reply = (|| {
                call.check_deadline()?;
                let mut ui = target.upgrade().ok_or_else(gone)?;
                let mut editor = owner.editor.try_borrow_mut().map_err(|_| busy())?;
                editor.devtools_call(&mut ui, call)
            })();
            let _ = tx.send(reply);
        })
        .map_err(|_| busy())?;
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| Fault::new("DEADLINE_EXCEEDED", "Studio did not confirm this operation"))?
    })?;
    eprintln!("XRack DevTools Studio session {}", server.info.session_id);
    editor.borrow_mut().devtools = Some(Review::new(root, edit));
    let state = editor.clone();
    scope.keep(
        ui.devtools_decision()
            .connect_component(ui.as_weak(), move |ui, choice| {
                if let Ok(mut editor) = state.try_borrow_mut() {
                    editor.review_decision(ui, *choice);
                }
            }),
    );
    scope.retain((server, owner));
    Ok(())
}

fn gone() -> Fault {
    Fault::new("SESSION_GONE", "Studio closed or changed project")
}
fn busy() -> Fault {
    Fault::new(
        "EDITOR_BUSY",
        "Finish the current editor operation before editing the draft",
    )
}
fn conflict() -> Fault {
    Fault::new(
        "REVISION_CONFLICT",
        "The document or selection changed. Preview again.",
    )
}
fn invalid(e: impl ToString) -> Fault {
    Fault::new("INVALID_ARGUMENT", e.to_string())
}
fn inside(editor: &Editor, root: &Path) -> bool {
    editor
        .file
        .path()
        .canonicalize()
        .is_ok_and(|p| p.starts_with(root))
}
fn id() -> Result<String, Fault> {
    random_id().map_err(|_| Fault::new("HOST_FAILED", "Cannot allocate operation ID"))
}

fn selected(editor: &Editor) -> Vec<u32> {
    editor
        .selected
        .map_or_else(Vec::new, |id| editor.targets(id))
}

fn can_edit(e: &Editor) -> bool {
    e.session.is_none()
        && e.peer.is_none()
        && e.playtest.is_none()
        && e.pending_import.is_none()
        && e.bench.solo.is_none()
        && !e.tools.has_preview()
        && e.drag.is_none()
        && !e.panels.setup.as_ref().is_some_and(|draft| draft.dirty())
        && e.pattern_draft.is_none()
        && e.camera_drag.is_none()
        && e.road_start.is_none()
        && !e.placing
        && !e.linking
        && e.lab.is_none()
        && !e.gameplay.transitioning()
}

fn position(map: &WorldMap, key: u32) -> Result<[f64; 3], Fault> {
    let p = map.world_pose(key).map_err(invalid)?.origin();
    Ok([p.x, p.y, p.z])
}

fn row(map: &WorldMap, object: &xrack_game::map::Placement) -> Value {
    let id = object.id;
    let pose = map
        .transform3d(id)
        .ok()
        .flatten()
        .and_then(|_| position(map, id).ok());
    json!({"id":id,"kind":object.kind,"label":map.label(id),"parent":map.scene.parent_id(id),
        "tile":object.at,"worldPosition":pose})
}

fn page(map: &WorldMap, args: &Value) -> Value {
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(32).clamp(1, 48) as usize;
    let rows: Vec<_> = map
        .objects
        .iter()
        .skip(offset)
        .take(limit)
        .map(|obj| row(map, obj))
        .collect();
    let next = offset.saturating_add(rows.len());
    json!({"objects":rows,"count":map.objects.len(),"offset":offset,"nextOffset":(next<map.objects.len()).then_some(next)})
}

#[derive(PartialEq)]
struct Stamp {
    identity: u64,
    revision: u64,
    level: usize,
    ids: Vec<u32>,
    editable: bool,
}
impl Stamp {
    fn capture(e: &Editor) -> Self {
        Self {
            identity: e.doc.identity(),
            revision: e.doc.revision(),
            level: e.levels.index,
            ids: selected(e),
            editable: can_edit(e),
        }
    }
}

enum Decision {
    Pending,
    Approved,
    Rejected,
}
struct Plan {
    id: String,
    caller: String,
    token: String,
    // Commit exactly the candidate whose changes were presented. Do not
    // re-run a transform after the user has approved a particular result.
    candidate: Option<WorldMap>,
    expires: Instant,
    decision: Decision,
}
struct Receipt {
    caller: String,
    key: String,
    operation: String,
    arguments: Value,
    result: Value,
    cursor: u64,
}
pub(super) struct Review {
    root: PathBuf,
    edit: bool,
    stamp: Option<Stamp>,
    serial: u64,
    play_world: Option<xrack_ecs::Revision>,
    play_serial: u64,
    plan: Option<Plan>,
    receipts: VecDeque<Receipt>,
}

impl Review {
    fn new(root: PathBuf, edit: bool) -> Self {
        Self {
            root,
            edit,
            stamp: None,
            serial: 0,
            play_world: None,
            play_serial: 0,
            plan: None,
            receipts: VecDeque::new(),
        }
    }

    fn observe(&mut self, e: &Editor) {
        let current = e.session.as_ref().map(|p| p.runtime.app.world.revision());
        if let Some(revision) = current
            && self.play_world.is_none_or(|old| !old.same_world(revision))
        {
            self.play_serial += 1;
        }
        self.play_world = current;
        let stamp = Stamp::capture(e);
        if self.stamp.as_ref() != Some(&stamp) {
            self.serial += 1;
            self.stamp = Some(stamp);
        }
        if let Some(plan) = &mut self.plan
            && (plan.token != format!("sel-{}", self.serial) || Instant::now() >= plan.expires)
        {
            plan.candidate = None;
        }
    }
    fn token(&self) -> String {
        format!("sel-{}", self.serial)
    }
    fn pending(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| {
            p.token == self.token()
                && Instant::now() < p.expires
                && matches!(p.decision, Decision::Pending)
        })
    }
    fn decide(&mut self, choice: i64) {
        if self.pending()
            && let Some(plan) = &mut self.plan
        {
            match choice {
                1 => plan.decision = Decision::Approved,
                2 => {
                    plan.candidate = None;
                    plan.decision = Decision::Rejected;
                }
                _ => {}
            }
        }
    }

    fn plan(&self, call: &Call) -> Result<&Plan, Fault> {
        let Some(plan) = &self.plan else {
            return Err(Fault::new("PLAN_EXPIRED", "Preview again"));
        };
        if plan.caller != call.caller || call.args["planId"] != plan.id {
            return Err(Fault::new("DENIED", "Plan is not owned by this client"));
        }
        if plan.token != self.token() {
            return Err(conflict());
        }
        if Instant::now() >= plan.expires {
            return Err(Fault::new("PLAN_EXPIRED", "Preview again"));
        }
        Ok(plan)
    }

    fn plan_status(&self, call: &Call) -> Reply {
        let plan = self.plan(call)?;
        let status = match plan.decision {
            Decision::Pending => "pending",
            Decision::Approved => "approved",
            Decision::Rejected => "rejected",
        };
        Ok(json!({"planId":plan.id,"approval":status,"committed":false,
            "expiresInMs":plan.expires.saturating_duration_since(Instant::now()).as_millis()}))
    }

    fn inspect(&self, e: &Editor, call: &Call) -> Reply {
        if call.op == "game.inspect@1" {
            let play = e
                .session
                .as_ref()
                .ok_or_else(|| Fault::new("NOT_CAPTURED", "No active Studio Play world"))?;
            let world_id = format!("play-{}", self.play_serial);
            let tick = play.runtime.app.time().tick.to_string();
            if call.args.get("worldId").is_some_and(|id| id != &world_id)
                || call.args.get("expectedTick").is_some_and(|t| t != &tick)
            {
                return Err(Fault::new(
                    "CURSOR_STALE",
                    "The active Play world or tick changed",
                ));
            }
            let mut state = page(&play.scene, &call.args);
            let world = &play.runtime.app.world;
            if let Some(rows) = state["objects"].as_array_mut() {
                for row in rows {
                    let entity = row["id"]
                        .as_u64()
                        .and_then(|id| play.entity(id as u32))
                        .filter(|&id| world.contains(id));
                    row["alive"] = json!(entity.is_some());
                    row["authoredWorldPosition"] = row["worldPosition"].take();
                    row["worldPosition"] = json!(
                        entity
                            .and_then(|id| world.get::<xrack_game::transform::GlobalTransform>(id))
                            .map(|pose| {
                                let p = pose.current.origin();
                                [p.x, p.y, p.z]
                            })
                    );
                }
            }
            state["tick"] = json!(tick);
            state["worldId"] = json!(world_id);
            state["scope"] = json!("play");
            state["sampleKind"] = json!("placementEntities");
            return Ok(state);
        }
        if call
            .args
            .get("expectedRevision")
            .is_some_and(|r| r != &e.doc.revision().to_string())
            || call
                .args
                .get("documentId")
                .is_some_and(|id| id != &e.doc.identity().to_string())
        {
            return Err(conflict());
        }
        let map = e.doc.current();
        let ids = selected(e);
        let mut result = if call.op == "scene.describe@1" {
            page(map, &call.args)
        } else {
            if ids.len() > 256 {
                return Err(Fault::new("LIMIT_EXCEEDED", "Select at most 256 objects"));
            }
            let rows: Vec<_> = map
                .objects
                .iter()
                .filter(|obj| ids.contains(&obj.id))
                .map(|o| row(map, o))
                .collect();
            json!({"objects":rows})
        };
        result["scope"] = json!("draft");
        result["documentId"] = json!(e.doc.identity().to_string());
        result["revision"] = json!(e.doc.revision().to_string());
        result["level"] = json!(e.level_name());
        result["dirty"] = json!(e.doc.dirty() || e.levels.imported);
        result["editable"] = json!(self.edit && can_edit(e));
        result["selectionToken"] = json!(self.token());
        result["ids"] = json!(ids);
        Ok(result)
    }

    fn preview(&mut self, e: &Editor, ui: &mut Studio, call: &Call) -> Reply {
        let args = &call.args;
        let ids = selected(e);
        if args["selectionToken"] != self.token() || args["ids"] != json!(ids) {
            return Err(conflict());
        }
        if ids.is_empty() || ids.len() > 256 || args["space"] != "world" {
            return Err(invalid(
                "Select 1 to 256 spatial objects and use world coordinates",
            ));
        }
        let delta: [f64; 3] = serde_json::from_value(args["delta"].clone()).map_err(invalid)?;
        if delta.iter().any(|v| !v.is_finite()) {
            return Err(invalid("Invalid displacement"));
        }
        if self.plan.as_ref().is_some_and(|p| {
            p.token == self.token()
                && Instant::now() < p.expires
                && !matches!(p.decision, Decision::Rejected)
        }) {
            return Err(busy());
        }
        let original = e.doc.current();
        let mut draft = original.clone();
        if delta != [0.; 3] {
            spatial::translate(&mut draft, &ids, delta).map_err(invalid)?;
        }
        e.check_tool(&draft).map_err(invalid)?;
        let mut changes = Vec::new();
        for key in &ids {
            if original.transform3d(*key).map_err(invalid)?.is_none() {
                return Err(invalid("Select only spatial objects"));
            }
            let from = position(original, *key)?;
            let to = position(&draft, *key)?;
            if from != to {
                changes.push(json!({"id":key,"from":from,"to":to}));
            }
        }
        call.check_deadline()?;
        if changes.is_empty() {
            return Ok(
                json!({"approval":"unneeded","changes":[],"writesDisk":false,"historyStepsOnApply":0}),
            );
        }
        let plan = id()?;
        let mut labels = ids
            .iter()
            .take(5)
            .map(|i| format!("#{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        if ids.len() > 5 {
            labels.push_str(&format!(" … (×{})", ids.len()));
        }
        ui.set_devtools_review(format!(
            "{labels}    Δ XYZ  [{}, {}, {}]    ·    {}",
            delta[0],
            delta[1],
            delta[2],
            &plan[..8]
        ));
        self.plan = Some(Plan {
            id: plan.clone(),
            caller: call.caller.clone(),
            token: self.token(),
            candidate: Some(draft),
            expires: Instant::now() + TTL,
            decision: Decision::Pending,
        });
        Ok(
            json!({"planId":plan,"documentId":args["documentId"],"revision":args["expectedRevision"],
                "expiresInMs":TTL.as_millis(),"changes":changes,"space":"world","approval":"required","writesDisk":false,"historyStepsOnApply":1}),
        )
    }

    fn execute(&mut self, e: &mut Editor, ui: &mut Studio, call: &Call) -> Reply {
        call.check_deadline()?;
        if !inside(e, &self.root) {
            return Err(gone());
        }
        self.observe(e);
        let args = &call.args;
        if READ.contains(&call.op.as_str()) {
            return self.inspect(e, call);
        }
        if !self.edit || !EDIT.contains(&call.op.as_str()) {
            return Err(Fault::new("DENIED", "Draft edits disabled"));
        }
        if call.op == "scene.plan.status@1" {
            return self.plan_status(call);
        }
        let key = args["operationKey"].as_str().unwrap_or_default();
        if call.op != "scene.translate.preview@1" {
            if key.is_empty() || key.len() > 1024 {
                return Err(invalid("Missing or invalid operation key"));
            }
            if let Some(done) = self
                .receipts
                .iter()
                .find(|r| r.caller == call.caller && r.key == key)
            {
                if call.op == "transaction.status@1"
                    || done.operation == call.op && &done.arguments == args
                {
                    return Ok(done.result.clone());
                }
                return Err(Fault::new(
                    "KEY_REUSED",
                    "This key already identifies a different operation",
                ));
            }
            if call.op == "transaction.status@1" {
                return Err(Fault::new(
                    "OUTCOME_UNKNOWN",
                    "No retained receipt for this caller and key",
                ));
            }
        }
        let revision = e.doc.revision().to_string();
        let document = e.doc.identity().to_string();
        if args["expectedRevision"] != revision
            || (call.op != "scene.apply@1" && args["documentId"] != document)
        {
            if call.op == "scene.undo@1" {
                return Err(Fault::new(
                    "HISTORY_DIVERGED",
                    "The document has changed since this edit",
                ));
            }
            return Err(conflict().details(
                json!({"actualRevision":revision,"documentId":document,"committed":false}),
            ));
        }
        if !can_edit(e) {
            return Err(busy());
        }
        if call.op == "scene.translate.preview@1" {
            return self.preview(e, ui, call);
        }
        let tx = id()?;
        let (ids, event) = if call.op == "scene.apply@1" {
            let plan = self.plan(call)?;
            match plan.decision {
                Decision::Pending => {
                    return Err(Fault::new(
                        "APPROVAL_REQUIRED",
                        "Review the move in Studio, then retry with the same key",
                    )
                    .details(json!({"planId":plan.id,"approval":"pending","committed":false})));
                }
                Decision::Rejected => {
                    return Err(
                        Fault::new("APPROVAL_DENIED", "The move was rejected in Studio").details(
                            json!({"planId":plan.id,"approval":"rejected","committed":false}),
                        ),
                    );
                }
                Decision::Approved => {}
            }
            let ids = selected(e);
            e.check_tool(plan.candidate.as_ref().ok_or_else(conflict)?)
                .map_err(invalid)?;
            call.check_deadline()?;
            if Instant::now() >= plan.expires {
                return Err(Fault::new("PLAN_EXPIRED", "Preview again"));
            }
            let draft = self
                .plan
                .as_mut()
                .and_then(|p| p.candidate.take())
                .ok_or_else(conflict)?;
            if !e.doc.transaction("DevTools move", |map| {
                *map = draft;
                Ok::<_, Fault>(())
            })? {
                return Err(conflict());
            }
            (json!(ids), PluginEvent::CommandApplied)
        } else {
            let prior = self
                .receipts
                .iter()
                .rev()
                .find(|r| r.result["transactionId"] == args["transactionId"])
                .ok_or_else(|| {
                    Fault::new("HISTORY_DIVERGED", "No matching retained transaction")
                })?;
            if prior.caller != call.caller
                || prior.operation != "scene.apply@1"
                || prior.cursor != e.doc.cursor()
                || prior.result["documentId"] != document
                || prior.result["revision"] != revision
                || !e.doc.undo()
            {
                return Err(Fault::new(
                    "HISTORY_DIVERGED",
                    "Only the caller's current top edit can be undone",
                ));
            }
            (prior.result["changedIds"].clone(), PluginEvent::Undo)
        };
        self.plan = None;
        e.reconcile_selection();
        let result = json!({"documentId":document,"beforeRevision":revision,"revision":e.doc.revision().to_string(),
            "operationKey":key,"transactionId":tx,"changedIds":ids,"historySteps":1,"dirty":e.doc.dirty() || e.levels.imported,"saved":false});
        if self.receipts.len() >= 64 {
            self.receipts.pop_front();
        }
        self.receipts.push_back(Receipt {
            caller: call.caller.clone(),
            key: key.into(),
            operation: call.op.clone(),
            arguments: args.clone(),
            result: result.clone(),
            cursor: e.doc.cursor(),
        });
        e.plugin_event(event);
        Ok(result)
    }
}

impl Editor {
    fn devtools_call(&mut self, ui: &mut Studio, call: Call) -> Reply {
        let mut review = self.devtools.take().ok_or_else(gone)?;
        let before = self.doc.revision();
        let result = review.execute(self, ui, &call);
        self.devtools = Some(review);
        if before != self.doc.revision() {
            self.refresh_pins(ui);
            self.draw(ui, false);
        }
        result
    }

    fn review_decision(&mut self, ui: &mut Studio, choice: i64) {
        if let Some(mut review) = self.devtools.take() {
            review.observe(self);
            review.decide(choice);
            if !review.pending() && !ui.get_devtools_review().is_empty() {
                ui.set_devtools_review(String::new());
            }
            self.devtools = Some(review);
        }
    }

    pub(super) fn refresh_devtools(&mut self, ui: &mut Studio) {
        self.review_decision(ui, 0);
    }
}
