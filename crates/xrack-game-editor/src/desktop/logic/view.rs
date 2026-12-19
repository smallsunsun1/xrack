use super::functions::FunctionRows;
use super::{
    ActorSource, Canvas, NAME,
    source::{EXAMPLE, Node},
};
use crate::desktop::play;
use crate::studio_ui::{Studio, XrCard};
use std::fmt::Write;
use xrack_game::map::WorldMap;
use xrack_runtime::Color;

fn wire(path: &mut String, (x, y): (i64, i64), (u, v): (i64, i64)) {
    let bend = ((u - x).abs() / 2).clamp(32, 100);
    let _ = write!(path, "M{x} {y} C{} {y} {} {v} {u} {v} ", x + bend, u - bend);
}
fn short(value: &str, n: usize) -> String {
    if value.chars().count() <= n {
        return value.into();
    }
    format!("{}…", value.chars().take(n - 1).collect::<String>())
}
impl Canvas {
    pub(super) fn position(&self, key: usize, node: &Node) -> (i64, i64) {
        self.positions
            .get(&key)
            .copied()
            .unwrap_or((28 + node.column as i64 * 224, 74 + node.row as i64 * 179))
    }
    pub(crate) fn draw(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        id: u32,
        session: Option<&play::Session>,
        reg: &xrack_ecs::Registry,
        marks: Option<&super::Marks>,
    ) {
        let asset = play::read::<ActorSource>(map, id, NAME);
        let text = asset.as_ref().map_or(EXAMPLE, |s| s.source.as_str());
        ui.set_xr_attached(asset.is_some());
        super::library::publish(ui, map, asset.as_ref().map_or("", |a| a.shared.as_str()));
        if self.actor != Some(id) || ui.get_xr_source() != text {
            self.load(ui, id, text, 0);
        }
        if ui.get_xr_palette() {
            let query = ui.get_xr_query().trim().to_lowercase();
            let mut rows = Vec::new();
            if matches!(ui.get_xr_mode(), 3 | 4) {
                if let Some(doc) = &self.doc {
                    rows = doc.browse(ui.get_xr_mode(), &query);
                }
            } else if matches!(ui.get_xr_mode(), 1 | 2) {
                for c in super::ports::attached(reg, map, id)
                    .filter(|c| c.port.event == (ui.get_xr_mode() == 2))
                {
                    let port = &c.port;
                    let sig = port.signature();
                    if !format!("{} {sig}", c.owner())
                        .to_lowercase()
                        .contains(&query)
                    {
                        continue;
                    }
                    let subscribed = c.port.event
                        && self
                            .doc
                            .as_ref()
                            .is_some_and(|d| d.ports.contains_key(&port.name));
                    let kind = if c.port.event {
                        "Event"
                    } else {
                        port.result.map_or("void", super::ports::spelling)
                    };
                    let value = if subscribed {
                        "Subscribed"
                    } else if c.port.event {
                        "Unsubscribed"
                    } else {
                        "Rust"
                    };
                    rows.push(crate::studio_ui::XrField {
                        slot: rows.len() as i64,
                        owner: c.owner(),
                        path: port.name.clone(),
                        kind: kind.into(),
                        caption: if c.via.is_some() {
                            super::ports::Port::of(&c.native).signature()
                        } else {
                            sig
                        },
                        value: value.into(),
                        writable: subscribed,
                        watching: false,
                    });
                }
            } else {
                let list = if ui.get_xr_mode() == 5 {
                    super::fields::linked(reg, map, id, session, None)
                } else {
                    super::fields::catalog(reg, map, id, session)
                };
                match list {
                    Ok(fields) => {
                        for field in fields {
                            let access = field.access;
                            let kind = access.kind.name();
                            if !query.is_empty()
                                && !format!("{} {} {kind}", access.full_name(), field.label)
                                    .to_lowercase()
                                    .contains(&query)
                            {
                                continue;
                            }
                            rows.push(crate::studio_ui::XrField {
                                slot: rows.len() as i64,
                                watching: marks.is_some_and(|m| {
                                    m.watches
                                        .iter()
                                        .any(|w| w.owner == access.owner && w.path == access.path)
                                }),
                                owner: access.display_owner(),
                                path: access.path,
                                kind: kind.into(),
                                caption: format!("{}   {}", field.label, field.limits),
                                value: field.value,
                                writable: field.writable,
                            });
                        }
                    }
                    Err(err) => {
                        ui.set_failed(true);
                        ui.set_notice(err.to_string());
                    }
                }
            }
            ui.set_xr_field_count(rows.len() as i64);
            ui.set_xr_fields(rows);
        }
        let Some(doc) = &self.doc else { return };
        self.positions.clear();
        if let Some(marks) = marks {
            for (key, name) in doc.anchors.iter().enumerate() {
                if let Some(&(x, y)) = marks.positions.get(name) {
                    self.positions
                        .insert(key, (x.clamp(4, 9400), y.clamp(4, 9450)));
                }
            }
        }
        let mut exec = String::new();
        let mut data = String::new();
        let mut hot = String::new();
        let mut active_edge = String::new();
        // A narrow card must distinguish two calls on the same route.
        // Keep the full alias in the source and selection inspector.
        let title = |n: &Node, limit| {
            if let Some(alias) = n.port.as_deref()
                && alias.starts_with("via-")
                && reg.callable(alias).is_none()
                && let Some(port) = doc.ports.get(alias).filter(|p| !p.pure)
                && let Ok(endpoint) = super::ports::Endpoint::resolve(reg, port)
                && endpoint.via.is_some()
            {
                let direction = if port.event { "←" } else { "→" };
                return short(&format!("{direction}  {}", endpoint.native.name()), limit);
            }
            short(&n.label, limit)
        };
        let mut cards = Vec::new();
        let live = self.draw_debug(ui, doc, id, marks, session);
        let trace = live.map(|pair| pair.0).or(self.trace.as_ref());
        let cursor = live.map(|pair| pair.1).or(self.cursor);
        let step = trace.and_then(|t| cursor.and_then(|i| t.steps.get(i)));
        let seen = |node: &Node| {
            trace.is_some_and(|t| {
                if node.parent.is_none() {
                    t.entry == node.port
                } else {
                    t.steps
                        .iter()
                        .take(cursor.map_or(usize::MAX, |i| i + 1))
                        .any(|s| s.highlights(node))
                }
            })
        };
        for (key, n) in doc.nodes.iter().enumerate() {
            let (x, y) = self.position(key, n);
            if let Some((from, pin)) = n.parent {
                let parent = &doc.nodes[from];
                let (a, b) = self.position(from, parent);
                let path = if step.is_some_and(|s| s.highlights(n)) {
                    &mut active_edge
                } else if seen(n) && seen(parent) {
                    &mut hot
                } else {
                    &mut exec
                };
                wire(path, (a + 162, b + [48, 77, 105][pin]), (x + 14, y + 48));
            }
            for (i, input) in n.inputs.iter().enumerate() {
                for &(from, index) in &input.links {
                    let data = if step.is_some_and(|s| s.highlights(n)) {
                        &mut active_edge
                    } else {
                        &mut data
                    };
                    let (a, b) = self.position(from, &doc.nodes[from]);
                    let from_y = b + if doc.nodes[from].parent.is_none() && index == 0 {
                        77
                    } else {
                        105
                    };
                    let to_y = y + 77 + i as i64 * 28;
                    if x - a > 250 {
                        let track = b + 155 + index as i64 * 12;
                        wire(data, (a + 162, from_y), (a + 214, track));
                        let _ = write!(data, "L{} {track} ", x - 31);
                        wire(data, (x - 31, track), (x + 14, to_y));
                    } else {
                        wire(data, (a + 162, from_y), (x + 14, to_y));
                    }
                }
            }
            let input = |i: usize| {
                n.inputs
                    .get(i)
                    .map(|v| short(&doc.text[v.text.clone()], if n.branch() { 12 } else { 18 }))
                    .unwrap_or_default()
            };
            let mut pin = -1;
            if let Some((k, p)) = self.order
                && k == key
            {
                pin = p as i64;
            }
            if let Some((k, p)) = self.data
                && k == key
            {
                pin = p as i64 + 3;
            }
            cards.push(XrCard {
                key: key as i64,
                x,
                y,
                line: n.span.line as i64,
                title: title(n, 15),
                entry: n.parent.is_none(),
                marked: marks.is_some_and(|m| m.stops.contains(&doc.anchors[key])),
                tone: Color(if n.parent.is_none() {
                    0x983949ff
                } else if n.port.is_some() {
                    0x5944a5ff
                } else if let Some(access) = &n.access {
                    if access.write { 0xaa6232ff } else { 0x1b777cff }
                } else if n.branch() {
                    0x7951a6ff
                } else if !n.outputs.is_empty() {
                    0x206961ff
                } else {
                    0x305f9fff
                }),
                branch: n.branch(),
                chosen: self.selected == key,
                visited: seen(n),
                current: step.is_some_and(|s| s.highlights(n)),
                pin,
                first: input(0),
                second: input(1),
                output: n.outputs.first().cloned().unwrap_or_default(),
                other: n.outputs.get(1).cloned().unwrap_or_default(),
            });
        }
        ui.set_xr_cards(cards);
        ui.set_xr_exec(exec);
        ui.set_xr_values(data);
        ui.set_xr_hot(hot);
        ui.set_xr_active_edge(active_edge);
        let n = &doc.nodes[self.selected];
        let port = n.port.as_ref().and_then(|name| doc.ports.get(name));
        ui.set_xr_field_detail(if let Some(p) = port {
            p.signature()
        } else {
            n.access.as_ref().map_or_else(String::new, |a| {
                format!("{}   /   {}", a.full_name(), a.kind.name())
            })
        });
        ui.set_xr_help(
            if n.parent.is_none() {
                "Select a triangle pin to append nodes. Trigger this event with the parameters below."
            } else if port.is_some() {
                "Run preview on a copy to inspect method results."
            } else {
                "Connect a round output to an expression or signal input. Run preview to inspect the value."
            }
            .into(),
        );
        let event = doc.event(self.selected);
        let caption = |i: usize| {
            if let Some(p) = event {
                p.parameters.get(i).map_or_else(String::new, |(name, ty)| {
                    format!("{} · {}", name, super::ports::spelling(*ty))
                })
            } else {
                ["frame  ·  Frame", "hp  ·  Health"][i].to_string()
            }
        };
        ui.set_xr_arg_a(caption(0));
        ui.set_xr_arg_b(caption(1));
        ui.set_xr_trigger(event.map_or("tick", |p| &p.name).to_string());
        let (x, y) = self.position(self.selected, n);
        ui.set_xr_selected_x(x);
        ui.set_xr_selected_y(y);
        ui.set_xr_key(self.selected as i64);
        ui.set_xr_statement(n.parent.is_some());
        ui.set_xr_inputs(n.inputs.len() as i64);
        ui.set_xr_selection(format!("{}    /    L{}", title(n, 18), n.span.line));
        let hint = if self.data.is_some() {
            "Click a round input to replace expression. Click a node to cancel".into()
        } else if let Some((_, pin)) = self.order {
            let port = ["After", "True branch", "False branch"][pin];
            format!(
                "Insert at    /    {port}     ·    Choose a node type above, or click another node's input to move it"
            )
        } else if asset.is_none() {
            "Template preview    /    Choose Attach or edit a node to add logic.".into()
        } else {
            "Drag nodes to arrange    ·    Triangle pins change order    ·    Round pins pass values    ·    Undo / Redo shared with scene".into()
        };
        ui.set_xr_info(hint);
        let mut message = String::new();
        let result = if let Some(trace) = trace {
            if let Some(step) = step {
                let _ = writeln!(
                    message,
                    "L{}:{}    {}",
                    step.line,
                    step.column,
                    step.locals
                        .iter()
                        .map(|(name, v)| format!("{name} = {v}"))
                        .collect::<Vec<_>>()
                        .join("   ")
                );
            } else {
                let _ = writeln!(
                    message,
                    "Trajectory    {}",
                    trace
                        .steps
                        .iter()
                        .map(|stop| format!("L{}", stop.line))
                        .collect::<Vec<_>>()
                        .join(" → ")
                );
            }
            for value in &trace.fields {
                let _ = writeln!(message, "{value}");
            }
            Some(trace.output)
        } else {
            session.and_then(|s| s.actors.get(id))
        };
        if let Some(out) = result {
            if let Some((yaw, scale)) = out.pose {
                let _ = writeln!(message, "pose     Rotation {yaw}°    Scale {scale}%");
            }
            if let Some((pitch, roll)) = out.tilt {
                let _ = writeln!(message, "tilt       Pitch {pitch}°    Roll {roll}°");
            }
            if let Some([vx, vz]) = out.drive {
                let _ = writeln!(message, "drive    X {vx}   Z {vz}   units / s");
            }
            if out.tilt.is_none()
                && out.pose.is_none()
                && out.drive.is_none()
                && trace.is_none_or(|t| t.fields.is_empty())
            {
                message.push_str("No signal emitted");
            }
        } else {
            message.push_str(
                "Preview shows execution, locals and signals without changing the scene.",
            );
        }
        let lines = message
            .lines()
            .map(|s| s.chars().count().div_ceil(27).max(1))
            .sum::<usize>();
        ui.set_xr_result_height((22 * lines).max(100) as i64);
        ui.set_xr_result(message);
    }
}
