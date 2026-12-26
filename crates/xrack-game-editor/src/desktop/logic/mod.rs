//! Visual editing of an XRack Object. Source is the only serialized logic.
pub(crate) mod assets;
mod debug;
mod optimization;
pub(super) use crate::logic::fields;
pub(crate) mod files;
mod functions;
mod library;
mod marks;
pub(super) use crate::logic::host;
pub(super) use crate::logic::ports;
pub(super) use crate::logic::source;
pub(crate) use marks::{Marks, SceneMarks};
mod variables;
mod view;
use crate::desktop::{Editor, invalid};
pub(super) use crate::logic::{ActorSource, NAME};
use crate::studio_ui::Studio;
use functions::FunctionRows;
use source::{EXAMPLE, Projection};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::PathBuf,
};

#[derive(Default)]
pub(super) struct Canvas {
    actor: Option<u32>,
    doc: Option<Projection>,
    selected: usize,
    // Output selected by click. Drag and drop uses the same (node,pin) pair.
    order: Option<(usize, usize)>,
    data: Option<(usize, usize)>,
    positions: BTreeMap<usize, (i64, i64)>,
    pub(super) follow: bool,
    review: Option<debug::Review>,
    baseline: Option<debug::Review>,
    trace: Option<host::Trace>,
    cursor: Option<usize>,
}
fn read_file(ui: &Studio) -> io::Result<PathBuf> {
    let path = PathBuf::from(ui.get_xr_file().trim());
    if path.extension().is_none_or(|s| s != "xr") {
        return Err(invalid("Enter .xr File path"));
    }
    Ok(path)
}
fn token(raw: f64, pending: Option<(usize, usize)>) -> io::Result<(usize, usize)> {
    if raw == -1. {
        return pending.ok_or_else(|| invalid("Connect matching pin shapes"));
    }
    if !raw.is_finite()
        || raw.fract() != 0.
        || !(0.0..(source::MAX_NODES * 4) as f64).contains(&raw)
    {
        return Err(invalid("Invalid output pin"));
    }
    Ok((raw as usize / 4, raw as usize % 4))
}
impl Canvas {
    fn choose(&mut self, ui: &mut Studio, key: usize) {
        if let Some(doc) = &self.doc {
            let event = doc.event(key);
            let trigger = event.map_or("tick", |p| p.name.as_str());
            if trigger != ui.get_xr_trigger() {
                if let Some(p) = event {
                    let arg = |i: usize| {
                        p.parameters
                            .get(i)
                            .map_or("", |(_, ty)| ports::default(*ty))
                            .to_string()
                    };
                    ui.set_xr_frame(arg(0));
                    ui.set_xr_hp(arg(1));
                } else if !ui.get_xr_trigger().is_empty() {
                    ui.set_xr_frame("24".into());
                    ui.set_xr_hp("45".into());
                }
                self.trace = None;
                self.cursor = None;
            }
        }
        self.selected = key;
        self.order = None;
        self.data = None;
        let value = |i: usize| {
            self.doc
                .as_ref()
                .and_then(|d| {
                    d.nodes
                        .get(key)?
                        .inputs
                        .get(i)
                        .map(|p| d.text[p.text.clone()].to_string())
                })
                .unwrap_or_default()
        };
        ui.set_xr_left(value(0));
        ui.set_xr_right(value(1));
        ui.set_xr_third(value(2));
        ui.set_xr_fourth(value(3));
    }
    fn load(&mut self, ui: &mut Studio, id: u32, text: &str, key: usize) {
        *self = Self {
            follow: self.follow,
            actor: Some(id),
            ..Default::default()
        };
        ui.set_xr_source(text.into());
        ui.set_xr_buffer(text.into());
        let key = match Projection::for_editor(text) {
            Ok(doc) => {
                if let Some(reason) = &doc.source_only {
                    ui.set_xr_result(format!("Source view · read-only graph · {reason}"));
                }
                let selected = key.min(doc.nodes.len() - 1);
                self.doc = Some(doc);
                selected
            }
            Err(e) => {
                ui.set_xr_result(e.to_string());
                ui.set_xr_cards(vec![]);
                ui.set_xr_exec(String::new());
                ui.set_xr_values(String::new());
                ui.set_xr_hot(String::new());
                ui.set_xr_selection("Switch to source view".into());
                ui.set_xr_inputs(0);
                ui.set_xr_hint(-2);
                0
            }
        };
        self.choose(ui, key);
    }
}
pub(crate) fn validate_template(source: &str, registry: &xrack_ecs::Registry) -> io::Result<()> {
    host::check(&Projection::for_editor(source)?, registry)
}
impl Editor {
    pub(super) fn debug_plan(&self) -> host::live::Plan {
        host::live::Plan::new(
            self.scene_marks(self.levels.index),
            self.panels.xr.follow.then_some(self.selected).flatten(),
        )
    }
    pub(super) fn xr_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        let id = self
            .selected
            .ok_or_else(|| invalid("Select an object to edit"))?;
        if action == "xr-open" {
            self.panels.mode = 10;
            ui.set_xr_shelf(false);
            ui.set_asset_shelf(false);
            ui.set_xr_component_name(String::new());
            self.panels.xr.order = None;
            self.panels.xr.data = None;
            if let Some(s) = self.session.as_mut() {
                s.runtime.set_profiling(self.panels.detached);
            }
            if self.panels.xr.follow {
                self.monitor_actor(ui, true)?;
            } else {
                ui.set_xr_debug(false);
            }
            return Ok(
                "Drag from a pin, or click output then input. Graph edits update the scene draft.",
            );
        }
        let canvas = &mut self.panels.xr;
        if self.panels.mode != 10 || canvas.actor != Some(id) {
            return Err(invalid("Reopen the blueprint"));
        }
        if action == "xr-search" {
            return Ok("");
        }
        let key = a[0] as usize;
        let pin = a[1] as usize;
        let mut select = 0;
        let source = ui.get_xr_source();
        let draft = ui.get_xr_buffer();
        if action == "xr-optimizations" {
            return optimization::show(ui, &draft);
        }
        if source != draft
            && !matches!(
                action,
                "xr-apply" | "xr-export" | "xr-preview" | "xr-select" | "xr-layout"
            )
        {
            return Err(invalid(
                "Unapplied source. Check and apply first, or revert text",
            ));
        }
        if matches!(action, "xr-file-link" | "xr-file-write" | "xr-file-reload") {
            return self.file_action(ui, id, action);
        }
        if action.starts_with("xr-bp-") {
            return self.asset_logic(ui, id, action, key);
        }
        if action == "xr-locate" {
            let doc = canvas
                .doc
                .as_ref()
                .ok_or_else(|| invalid("Fix source first"))?;
            if !a[0].is_finite()
                || a[0] < 0.
                || a[0].fract() != 0.
                || !doc.text.is_char_boundary(key)
            {
                return Err(invalid("Invalid cursor position"));
            }
            // The graph is pre-order. Prefer the most deeply nested statement.
            let (target, _) = doc
                .nodes
                .iter()
                .enumerate()
                .rev()
                .find(|(_, n)| n.range.contains(&key) || key == n.range.end)
                .ok_or_else(|| invalid("Place cursor on tick function or event handler"))?;
            canvas.choose(ui, target);
            return Ok("Blueprint node at cursor located");
        }
        if action == "xr-find" {
            let doc = canvas
                .doc
                .as_ref()
                .ok_or_else(|| invalid("No searchable nodes"))?;
            let target = doc.search_key(&ui.get_xr_query(), key)?;
            canvas.choose(ui, target);
            ui.set_xr_palette(false);
            return Ok("Node located");
        }
        if action == "xr-edit-function" {
            let doc = canvas
                .doc
                .as_ref()
                .ok_or_else(|| invalid("No editable function"))?;
            let port = doc.function_row(ui, key)?;
            let def = doc
                .defs
                .get(&port.name)
                .ok_or_else(|| invalid("Function removed"))?;
            ui.set_xr_function(port.name.clone());
            ui.set_xr_expression(doc.text[def.body.clone()].trim().into());
            return Ok("Editing the expression updates all calls on this object");
        }
        if action == "xr-debug" {
            if !ui.get_xr_attached() {
                return Err(invalid("Attach a blueprint first"));
            }
            let enabled = !ui.get_xr_debug();
            self.monitor_actor(ui, enabled)?;
            return Ok(if enabled {
                "Play debugging on, Record calls on this object"
            } else {
                "Tracking off, Existing breakpoints still active"
            });
        }
        if action == "xr-watch" {
            let message = self.edit_marks(ui, action, key, b)?;
            self.monitor_actor(ui, true)?;
            ui.set_xr_palette(true);
            return Ok(message);
        }
        if action == "xr-rule-edit" {
            let key = canvas
                .doc
                .as_ref()
                .and_then(|doc| doc.anchors.get(canvas.selected))
                .cloned()
                .ok_or_else(|| invalid("Select a node first"))?;
            let rule = self
                .session
                .as_ref()
                .and_then(|s| s.transient_marks.get(&id))
                .or_else(|| self.scene_marks(self.levels.index).and_then(|m| m.get(&id)))
                .and_then(|m| m.rules.get(&key));
            ui.set_xr_rule_source(rule.map_or_else(|| "tick".to_owned(), |r| r.source.clone()));
            ui.set_xr_rule_limit(rule.map_or(1, |r| r.threshold).to_string());
            ui.set_xr_rule_every(rule.map_or(1, |r| r.every).to_string());
            ui.set_xr_rule_op(rule.map_or(0, |r| i64::from(r.comparison)));
            return Ok("Conditions only read debug snapshots. No additional scripts run");
        }
        if matches!(
            action,
            "xr-line" | "xr-break" | "xr-clear-breaks" | "xr-rule-apply" | "xr-rule-reset"
        ) {
            if action == "xr-line" {
                canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("Missing source"))?
                    .node(key)?;
                canvas.choose(ui, key);
            }
            let message = self.edit_marks(
                ui,
                if action == "xr-line" {
                    "xr-break"
                } else {
                    action
                },
                key,
                b,
            )?;
            self.monitor_actor(ui, true)?;
            return Ok(message);
        }
        if matches!(
            action,
            "xr-goto"
                | "xr-older"
                | "xr-newer"
                | "xr-history"
                | "xr-pin-sample"
                | "xr-previous-hit"
                | "xr-next-hit"
                | "xr-watch-back"
                | "xr-over"
                | "xr-out"
                | "xr-latest"
                | "xr-prev"
                | "xr-step"
        ) && ui.get_xr_debug()
        {
            if let Some(s) = self.session.as_mut() {
                return canvas.inspect_history(ui, s, id, action, key);
            }
            if action == "xr-goto" {
                let rows = ui.get_xr_stack();
                let target = rows
                    .get(key)
                    .ok_or_else(|| invalid("Breakpoint not found"))?
                    .key as usize;
                canvas.choose(ui, target);
                return Ok("Breakpoint located");
            }
        }
        match action {
            "xr-export" => {
                let path = read_file(ui)?;
                let mut file = std::fs::File::create_new(path)?;
                file.write_all(draft.as_bytes())?;
                return Ok("Saved as .xr File");
            }
            "xr-layout" => {
                return self.edit_marks(ui, action, key, b);
            }
            "xr-select" => {
                canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("No available nodes"))?
                    .node(key)?;
                canvas.choose(ui, key);
                if b[0].abs().max(b[1].abs()) > 2. {
                    return self.edit_marks(ui, action, key, b);
                }
                return Ok("Choose an output to append nodes, or edit input expressions");
            }
            "xr-preview" => {
                if source != draft {
                    return Err(invalid(
                        "Apply changes first. Keep graph and source in sync",
                    ));
                }
                let doc = canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("Fix source first"))?;
                if let Some(s) = self.session.as_mut()
                    && s.actors.monitor.plan.focus.is_some()
                {
                    let mut plan = s.actors.monitor.plan.clone();
                    plan.focus = None;
                    s.actors
                        .monitor
                        .configure(plan, &s.scene, self.inspector.registry())?;
                }
                ui.set_xr_debug(false);
                canvas.follow = false;
                canvas.review = None;
                canvas.trace = None;
                canvas.cursor = None;
                canvas.trace = Some(host::preview(
                    doc,
                    canvas.selected,
                    [ui.get_xr_frame(), ui.get_xr_hp()],
                    self.inspector.registry(),
                    self.session
                        .as_ref()
                        .map_or(self.doc.current(), |s| &s.scene),
                    id,
                    self.session.as_ref(),
                )?);
                return Ok(
                    "The XRack interpreter ran the selected entry. Click Next to inspect the trace.",
                );
            }
            "xr-step" => {
                let n = canvas.trace.as_ref().map_or(0, |t| t.steps.len());
                if n == 0 {
                    return Err(invalid(
                        "Run preview first, and check for executable statements",
                    ));
                }
                canvas.cursor = Some(canvas.cursor.map_or(0, |i| (i + 1) % n));
                return Ok("Inspect interpreter statements and locals");
            }
            _ => {}
        }
        if self.session.is_some() {
            return Err(invalid("Stop play to edit logic"));
        }
        let current = crate::desktop::play::read::<ActorSource>(self.doc.current(), id, NAME);
        if current.as_ref().map_or(EXAMPLE, |s| s.source.as_str()) != source {
            return Err(invalid("Object source changed. Select again"));
        }
        if current.as_ref().is_some_and(|s| !s.blueprint.is_empty()) && action != "xr-detach" {
            return Err(invalid(
                "Override parameters in Project Blueprints, or detach before editing",
            ));
        }
        let mut shared = current
            .as_ref()
            .map(|a| a.shared.clone())
            .unwrap_or_default();
        let next = match action {
            "xr-publish" if current.is_some() && shared.is_empty() => {
                shared = library::named(self.doc.current(), &ui.get_xr_component_name())?;
                source
            }
            "xr-unique" if !shared.is_empty() => {
                shared.clear();
                source
            }
            "xr-mount" => {
                let template = library::instance(self.doc.current(), ui, key as u32)?;
                if template.shared == shared {
                    return Err(invalid("Already using this component"));
                }
                shared = template.shared;
                template.source
            }
            "xr-detach" => {
                self.doc.edit(|map| {
                    let mut data = map.scene.components(id).cloned().unwrap_or_default();
                    self.inspector
                        .registry()
                        .detach_data(&mut data, NAME)
                        .map_err(io::Error::other)?;
                    map.set_components(id, data)
                })?;
                canvas.load(ui, id, EXAMPLE, 0);
                return Ok("Logic removed from object, Undoable");
            }
            "xr-create" if current.is_none() => EXAMPLE.to_owned(),
            "xr-apply" => draft,
            "xr-import" => {
                let path = read_file(ui)?;
                if !path.is_file() {
                    return Err(invalid("Select a local .xr File"));
                }
                let mut text = String::new();
                std::fs::File::open(path)?
                    .take(source::LIMIT as u64 + 1)
                    .read_to_string(&mut text)?;
                text
            }
            _ => {
                let doc = canvas
                    .doc
                    .as_ref()
                    .ok_or_else(|| invalid("Fix first XRack Source"))?;
                if let Some(reason) = &doc.source_only {
                    return Err(io::Error::other(format!(
                        "Edit this component in source view · {reason}"
                    )));
                }
                let selected = canvas.selected;
                match action {
                    "xr-pin" | "xr-data" => {
                        let node = doc.node(key)?;
                        if action == "xr-pin" {
                            node.insert(pin)?;
                        } else if pin >= node.outputs.len() {
                            return Err(invalid("Data output not found"));
                        }
                        canvas.choose(ui, key);
                        if action == "xr-pin" {
                            canvas.order = Some((key, pin));
                            return Ok(
                                "Click an execution input to move a statement or use the toolbar to insert a node.",
                            );
                        }
                        canvas.data = Some((key, pin));
                        return Ok("Click a target input, Replace expression with variable");
                    }
                    "xr-bind" => {
                        let (from, which) = token(b[0], canvas.data)?;
                        let name = doc
                            .node(from)?
                            .outputs
                            .get(which)
                            .ok_or_else(|| invalid("Data output not found"))?;
                        if doc.event(from) != doc.event(key) {
                            return Err(invalid("Locals cannot cross event boundaries"));
                        }
                        if from >= key {
                            return Err(invalid(
                                "Define variables before use, Cycles are not allowed",
                            ));
                        }
                        select = key;
                        doc.replace(key, &[(pin, name)])?
                    }
                    "xr-connect" => doc.remove(key, Some(token(b[0], canvas.order)?))?,
                    "xr-duplicate" => {
                        let (source, copy) = doc.duplicate(selected)?;
                        select = copy;
                        source
                    }
                    "xr-guard" => {
                        select = selected;
                        doc.guard(selected)?
                    }
                    "xr-delete" => doc.remove(selected, None)?,
                    "xr-set" => {
                        select = selected;
                        let left = ui.get_xr_left();
                        let right = ui.get_xr_right();
                        let node = doc.node(selected)?;
                        let third = ui.get_xr_third();
                        let fourth = ui.get_xr_fourth();
                        let changes = [
                            (0, left.as_str()),
                            (1, right.as_str()),
                            (2, third.as_str()),
                            (3, fourth.as_str()),
                        ];
                        if node.inputs.is_empty() {
                            return Err(invalid("Select a node with inputs"));
                        }
                        let values = changes
                            .get(..node.inputs.len())
                            .ok_or_else(|| invalid("Edit additional arguments in source"))?;
                        doc.replace(selected, values)?
                    }
                    "xr-extract" => {
                        select = selected;
                        doc.extract(selected, &ui.get_xr_function())?
                    }
                    "xr-update-function" => {
                        select = selected;
                        doc.change_function(
                            ui.get_xr_function().trim(),
                            Some(&ui.get_xr_expression()),
                        )?
                    }
                    "xr-remove-function" => {
                        select = selected;
                        let port = doc.function_row(ui, key)?;
                        doc.change_function(&port.name, None)?
                    }
                    "xr-use-function" => {
                        let port = doc.function_row(ui, key)?;
                        let (anchor, pin) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, pin)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        doc.call(anchor, pin, port)?
                    }
                    "xr-call" | "xr-subscribe" | "xr-unsubscribe" => {
                        let rows = ui.get_xr_fields();
                        let row = rows
                            .get(key)
                            .filter(|_| ui.get_xr_palette())
                            .ok_or_else(|| invalid("Select a component interface"))?;
                        let native =
                            ports::attached(self.inspector.registry(), self.doc.current(), id)
                                .find(|c| {
                                    c.port.name == row.path
                                        && c.owner() == row.owner
                                        && c.port.event == (action != "xr-call")
                                })
                                .ok_or_else(|| invalid("Interface changed"))?;
                        let port = native.port;
                        if action == "xr-call" {
                            let (anchor, pin) = canvas.order.unwrap_or((selected, 0));
                            let at = doc.insertion(anchor, pin)?.0;
                            select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                            doc.call(anchor, pin, &port)?
                        } else if let Some(key) = doc
                            .nodes
                            .iter()
                            .position(|n| n.parent.is_none() && n.port.as_ref() == Some(&port.name))
                        {
                            if action == "xr-subscribe" {
                                canvas.choose(ui, key);
                                ui.set_xr_palette(false);
                                return Ok("Event entry located");
                            }
                            doc.remove(key, None)?
                        } else if action == "xr-subscribe" {
                            select = doc.nodes.len();
                            doc.subscribe(&port)?
                        } else {
                            return Err(invalid("No subscription"));
                        }
                    }
                    "xr-variable-edit" => {
                        variables::edit(ui, doc, key)?;
                        return Ok("");
                    }
                    "xr-variable-save" => {
                        select = selected;
                        variables::save(ui, doc)?
                    }
                    "xr-variable-remove" => {
                        select = selected;
                        let name = variables::selected(ui, doc, key)?;
                        doc.remove_variable(&name)?
                    }
                    "xr-variable-read" | "xr-variable-write" => {
                        let name = variables::selected(ui, doc, key)?;
                        let (anchor, port) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, port)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        doc.use_variable(&name, action == "xr-variable-write", anchor, port)?
                    }
                    "xr-read" | "xr-write" => {
                        let rows = ui.get_xr_fields();
                        let row = rows
                            .get(key)
                            .filter(|_| ui.get_xr_palette())
                            .ok_or_else(|| invalid("Reselect the field"))?;
                        let catalog = if ui.get_xr_mode() == 5 {
                            fields::linked(
                                self.inspector.registry(),
                                self.doc.current(),
                                id,
                                None,
                                None,
                            )?
                        } else {
                            fields::catalog(
                                self.inspector.registry(),
                                self.doc.current(),
                                id,
                                None,
                            )?
                        };
                        let field = catalog
                            .iter()
                            .find(|f| {
                                f.access.display_owner() == row.owner
                                    && f.access.path == row.path
                                    && f.access.kind.name() == row.kind
                            })
                            .ok_or_else(|| invalid("Component or type changed. Select again"))?;
                        let (anchor, port) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, port)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        let (access, statement) =
                            field.statement(action == "xr-write", &doc.local()?)?;
                        doc.add_field(anchor, port, &access, &statement)?
                    }
                    "xr-assign" => {
                        select = selected + 1;
                        doc.assignment_after(selected)?
                    }
                    "xr-mut" | "xr-let" | "xr-if" | "xr-pose" | "xr-tilt" | "xr-drive" => {
                        let (anchor, port) = canvas.order.unwrap_or((selected, 0));
                        let at = doc.insertion(anchor, port)?.0;
                        select = doc.nodes.iter().take_while(|n| n.range.start < at).count();
                        let event = doc.event(anchor).is_some();
                        let statement = match action {
                            "xr-mut" => format!(
                                "let mut {} = {};",
                                doc.local()?,
                                if event { "0" } else { "frame" }
                            ),
                            "xr-let" if event => format!("let {} = 0;", doc.local()?),
                            "xr-if" if event => "if true {\n} else {\n}".into(),
                            "xr-pose" if event => "root.pose.emit(0, 100);".into(),
                            "xr-let" => format!("let {} = frame;", doc.local()?),
                            "xr-if" => "if hp < 50 {\n} else {\n}".into(),
                            "xr-pose" => "root.pose.emit(frame, 100);".into(),
                            "xr-drive" => "root.drive.emit(2, 0);".into(),
                            _ => "root.tilt.emit(15, 0);".into(),
                        };
                        match action {
                            "xr-pose" | "xr-tilt" | "xr-drive" => {
                                doc.add_output(anchor, port, &action[3..], &statement)?
                            }
                            _ => doc.add(anchor, port, &statement)?,
                        }
                    }
                    _ => return Err(invalid("Invalid blueprint action")),
                }
            }
        };
        let checked = Projection::for_editor(&next)?;
        let instances = library::targets(self.doc.current(), id, &shared);
        for &target in &instances {
            library::check_member(
                self.inspector.registry(),
                self.doc.current(),
                target,
                &checked,
            )
            .map_err(|e| io::Error::other(format!("#{target} cannot use this blueprint · {e}")))?;
        }
        host::check(&checked, self.inspector.registry())?;
        let registry = self.inspector.registry();
        let changes = if action == "xr-mount" {
            vec![id]
        } else {
            instances
        };
        self.doc.edit(|map| {
            for &target in &changes {
                self.inspector.edit_many(
                    map,
                    target,
                    NAME,
                    &[
                        xrack_ecs::FieldEdit::Set("source", &next),
                        xrack_ecs::FieldEdit::Set("shared", &shared),
                    ],
                )?;
            }
            map.validate_references(registry)
        })?;
        if matches!(action, "xr-mount" | "xr-unique" | "xr-publish") {
            ui.set_xr_component_name(String::new());
            ui.set_xr_shelf(false);
        }
        canvas.load(ui, id, &next, select);
        if matches!(
            action,
            "xr-read"
                | "xr-variable-read"
                | "xr-variable-write"
                | "xr-write"
                | "xr-call"
                | "xr-subscribe"
                | "xr-unsubscribe"
                | "xr-use-function"
                | "xr-extract"
        ) {
            ui.set_xr_palette(false);
        }
        Ok(if changes.len() > 1 {
            "Instances checked and shared blueprint synced. Undo in one step"
        } else {
            "XRack Compiled, Object draft updated. Save the scene to persist."
        })
    }
}
