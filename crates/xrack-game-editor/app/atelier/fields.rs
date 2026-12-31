use super::*;
use effect::Emitter;
use fx::{Attribute, Input, Key, Node, Operation as Op};
use serde_json::{Value, json};

pub(super) fn number(value: &str, min: f32, max: f32) -> Result<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|x| (*x >= min) && (*x <= max))
        .ok_or_else(|| format!("Enter a number between {min} and {max}"))
}
pub(super) fn point(v: art::Point) -> String {
    format!("[{:.2}, {:.2}]", v[0], v[1])
}
fn vector(v: fx::V4) -> String {
    format!("{:.3}, {:.3}, {:.3}, {:.3}", v[0], v[1], v[2], v[3])
}
fn keyed(mut v: &mut Value, path: &str, value: &str) -> Result<()> {
    if !path.is_empty() {
        v = v.pointer_mut(path).ok_or("Property no longer exists")?;
    }
    *v = if v.is_string()
        && !value.starts_with('"')
        && !value.starts_with('{')
        && !value.starts_with('[')
    {
        json!(value)
    } else {
        serde_json::from_str(value).map_err(err)?
    };
    Ok(())
}
fn patch<T: serde::Serialize + serde::de::DeserializeOwned>(
    entry: &mut T,
    path: &str,
    value: &str,
) -> Result<()> {
    let mut draft = serde_json::to_value(&*entry).map_err(err)?;
    keyed(&mut draft, path, value)?;
    *entry = serde_json::from_value(draft).map_err(err)?;
    Ok(())
}
fn short_numbers(value: &mut Value) {
    match value {
        Value::Array(a) => {
            for entry in a {
                short_numbers(entry);
            }
        }
        Value::Object(m) => {
            for entry in m.values_mut() {
                short_numbers(entry);
            }
        }
        Value::Number(n) if n.is_f64() => {
            if let Some(v) = n.as_f64()
                && let Ok(compact) = serde_json::from_str(&(v as f32).to_string())
            {
                *value = compact;
            }
        }
        _ => {}
    }
}
fn row<T: serde::Serialize>(path: &str, label: &str, value: &T) -> FormValue {
    let mut data = serde_json::to_value(value).unwrap_or_default();
    short_numbers(&mut data);
    let text = if let Some(s) = data.as_str() {
        s.to_string()
    } else {
        data.to_string()
    };
    field(path, label, text)
}
fn inspector(out: &mut Vec<FormValue>, base: &str, data: &Value, skip: &[&str]) {
    if let Value::Object(values) = data {
        for (k, v) in values {
            if skip.contains(&k.as_str()) {
                continue;
            }
            let key = k.replace('~', "~0").replace('/', "~1");
            let label = k.replace('_', " ");
            out.push(row(&format!("{base}/{key}"), &label, v));
        }
    }
}
fn node_lines(node: &Node, out: &mut Vec<FormValue>) {
    for (i, arg) in node.inputs.iter().enumerate() {
        let title = format!("Input {}", i + 1);
        let path = format!("node/inputs/{i}");
        if let Input::Value(v) = arg {
            out.push(row(&format!("{path}/Value"), &title, v));
        }
        out.push(row(&path, &format!("{title} binding"), arg));
    }
    if let Op::Curve(keys) = &node.kind {
        for (i, key) in keys.iter().enumerate() {
            let path = format!("node/kind/Curve/{i}");
            out.push(row(
                &format!("{path}/time"),
                &format!("Key {}  ·  time", i + 1),
                &key.time,
            ));
            out.push(row(
                &format!("{path}/value"),
                &format!("Key {}  ·  values", i + 1),
                &key.value,
            ));
        }
        for (i, key) in keys.iter().enumerate() {
            let path = format!("node/kind/Curve/{i}");
            out.push(row(
                &format!("{path}/incoming"),
                &format!("Key {}  ·  in slope", i + 1),
                &key.incoming,
            ));
            out.push(row(
                &format!("{path}/outgoing"),
                &format!("Key {}  ·  out slope", i + 1),
                &key.outgoing,
            ));
            out.push(row(
                &format!("{path}/hold"),
                &format!("Key {}  ·  hold", i + 1),
                &key.hold,
            ));
        }
    }
    out.push(row("node/kind", "Operation definition", &node.kind));
}
impl Emitter {
    pub fn edit(&mut self, key: &str, text: &str) -> Result<()> {
        if key == "preview-event" || key.starts_with("event-") {
            return self.edit_input(key, text);
        }
        match key {
            "first-row" => {
                let value = text.parse::<usize>().map_err(err)?;
                if value >= self.program.count as usize {
                    return Err("Particle row outside pool".into());
                }
                self.row_start = value;
                return Ok(());
            }
            "attribute-column" => {
                self.column = match text {
                    "position" => fx::POS,
                    "velocity" => fx::VEL,
                    "color" => fx::COLOR,
                    "style" => fx::STYLE,
                    "hit" => fx::HIT,
                    _ => self
                        .program
                        .attribute(text)
                        .ok_or("Unknown particle attribute")?,
                };
                return Ok(());
            }
            "preview-scale" => {
                let scale = number(text, 0.01, 4096.)?;
                self.set_scale(scale);
                return Ok(());
            }
            "query" => {
                self.query = text.to_lowercase();
                return Ok(());
            }
            "annotation" | "node-group" => {
                let page = self.page()?;
                let ids = self.chosen(&page)?;
                if ids.is_empty() {
                    return Err("Select at least one card".into());
                }
                return self.doc.annotate(
                    &page,
                    &ids,
                    (key == "annotation").then_some(text),
                    (key == "node-group").then_some(text),
                );
            }
            "canvas-plane" | "canvas-order" | "canvas-mask" | "lamp-enabled" | "lamp-setup"
            | "halo-enabled" => {
                let i = self.layer().ok_or("Select an emitter")?;
                return self.doc.edit(|g| {
                    let l = &mut g.emitters[i];
                    match key {
                        "canvas-plane" => l.canvas.plane = text.parse().map_err(err)?,
                        "canvas-order" => l.canvas.order = text.parse().map_err(err)?,
                        "canvas-mask" => l.canvas.clip = serde_json::from_str(text).map_err(err)?,
                        "lamp-enabled" => {
                            if text.parse::<bool>().map_err(err)? {
                                if l.illumination.is_none() {
                                    l.illumination = Some(fx::EmitterLight {
                                        range: if g.space == fx::Space::World {
                                            3.
                                        } else {
                                            120.
                                        },
                                        anchor: if l.rate > 0 || l.burst > 0 {
                                            fx::LightAnchor::Emitter
                                        } else {
                                            fx::LightAnchor::Contact
                                        },
                                        ..Default::default()
                                    })
                                }
                            } else {
                                l.illumination = None;
                            }
                        }
                        "lamp-setup" => l.illumination = serde_json::from_str(text).map_err(err)?,
                        _ => {
                            let on = text.parse::<bool>().map_err(err)?;
                            let is_halo = |o: &fx::Output| matches!(o, fx::Output::Light { .. });
                            if on && !l.outputs.iter().any(is_halo) {
                                l.outputs.push(fx::Output::Light {
                                    range: l.size * 4.,
                                    intensity: 0.4,
                                });
                            } else if !on {
                                l.outputs.retain(|o| !is_halo(o));
                            }
                        }
                    }
                    Ok(())
                });
            }
            "particle-surface" => {
                let i = self.layer().ok_or("Select an emitter")?;
                return self.doc.edit(|g| {
                    g.emitters[i].shading = serde_json::from_str(text).map_err(err)?;
                    Ok(())
                });
            }
            "imports" => return self.relink(serde_json::from_str(text).map_err(err)?),
            "preset" => return self.doc.preset(text),
            "instantiate" => {
                let (template, name) = text.split_once('=').ok_or("Use module/emitter=name")?;
                return self.doc.instantiate(template.trim(), name.trim());
            }
            "kernels" | "tables" | "types" | "passes" => {
                let i = self.layer();
                return self.doc.edit(|g| {
                    match key {
                        "kernels" => g.kernels = serde_json::from_str(text).map_err(err)?,
                        "tables" => g.tables = serde_json::from_str(text).map_err(err)?,
                        "types" => g.types = serde_json::from_str(text).map_err(err)?,
                        _ => {
                            g.emitters[i.ok_or("Choose an emitter")?].passes =
                                serde_json::from_str(text).map_err(err)?
                        }
                    }
                    Ok(())
                });
            }
            _ => {}
        }
        if let Some(p) = &mut self.pencil {
            if key == "brush-radius" {
                p.radius = number(text, 8., 350.)?;
                return Ok(());
            }
            if key == "brush-force" {
                p.force = number(text, 0.01, 500.)?;
                return Ok(());
            }
        }
        if key == "slot" {
            let index = text.parse::<usize>().map_err(err)?;
            return self.watch(index);
        }
        let page = self.page().ok();
        let selected = self.selected;
        let layer = self.layer();
        let root = self.path.as_deref().map_or_else(|| Path::new("."), folder);
        self.doc.edit(|g| {
            if let Some(p) = key.strip_prefix("node/") {
                let tab = page.ok_or("Missing node page")?;
                let mut section = tab.get(g)?.clone();
                let n = section
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == selected)
                    .ok_or("No selected node")?;
                patch(n, &format!("/{p}"), text)?;
                match tab {
                    Page::Group(k) => {
                        g.subgraphs.insert(k, section);
                    }
                    Page::Layer(_, stage) => {
                        *g.emitters[layer.ok_or("Missing emitter")?].stage_mut(stage) = section
                    }
                }
            } else if let Some(path) = key.strip_prefix("layer/") {
                patch(
                    &mut g.emitters[layer.ok_or("Choose an emitter")?],
                    &format!("/{path}"),
                    text,
                )?;
            } else if let Some(path) = key.strip_prefix("graph/") {
                patch(g, &format!("/{path}"), text)?;
            } else {
                return Err("Unknown effect property".into());
            }
            g.validate()?;
            atelier::library::resolve(g, root)?;
            Ok(())
        })
    }
    pub fn properties(&self) -> Result<Vec<FormValue>> {
        let mut rows = vec![];
        let g = self.doc.asset();
        if self.library_page {
            let lib = self.doc.library();
            rows.extend([
                field("preview-scale", "Pixels per unit", self.scale),
                row("imports", "Shared modules", &lib.imports),
                field("instantiate", "Emitter (path=name)", ""),
                field("preset", "Apply preset", ""),
                row("types", "Parameter types", &g.types),
                row("graph/parameters", "Parameter defaults", &g.parameters),
                row("kernels", "Arithmetic kernels", &g.kernels),
                row("tables", "Data tables", &g.tables),
            ]);
            if let Some(i) = self.layer() {
                rows.push(row("passes", "Simulation order", &g.emitters[i].passes));
            }
            for name in lib.templates.keys() {
                rows.push(field("", "Emitter", name));
            }
            for name in lib.presets.keys() {
                rows.push(field("", "Preset", name));
            }
            for (name, k) in &g.kernels {
                rows.push(field("", name, &k.expression));
            }
            return Ok(rows);
        }
        if !self.links
            && self.selected != 0
            && let Ok(page) = self.page()
        {
            let note = self.doc.annotation(&page, self.selected);
            rows.push(field("annotation", "Note", note.note));
            rows.push(field("node-group", "Card group", note.group));
        }

        if let Some(p) = &self.pencil {
            rows.push(field("brush-radius", "Field brush radius / px", p.radius));
            rows.push(field("brush-force", "Acceleration", p.force));
        }
        if self.links {
            self.input_rows(&mut rows);
        }
        if self.links {
            rows.push(row("graph/channels", "Named channels", &g.channels));
            rows.push(row("graph/payloads", "Typed payload fields", &g.payloads));
            for (index, link) in g.links.iter().enumerate() {
                let k = format!("graph/links/{index}");
                let title = format!(
                    "{} → {}",
                    link.source.as_deref().unwrap_or("Game"),
                    link.target
                );
                rows.push(row(
                    &format!("{k}/signal"),
                    &format!("{title} · signal"),
                    &link.signal,
                ));
                rows.push(row(
                    &format!("{k}/count"),
                    "Children per event",
                    &link.count,
                ));
                rows.push(row(
                    &format!("{k}/velocity"),
                    "Inherit velocity",
                    &link.velocity,
                ));
                rows.push(row(
                    &format!("{k}/normal_speed"),
                    "Speed along normal",
                    &link.normal_speed,
                ));
                rows.push(row(&format!("{k}/tint"), "Inherit color", &link.tint));
                rows.push(row(
                    &format!("{k}/inherit"),
                    "Inherit attributes",
                    &link.inherit,
                ));
            }
            rows.push(row("graph/links", "Routes", &g.links));
        } else {
            if let Ok(page) = self.page()
                && let Some(n) = page.get(g)?.nodes.iter().find(|n| n.id == self.selected)
            {
                node_lines(n, &mut rows);
            }
            if let Some(index) = self.layer() {
                let layer = &g.emitters[index];
                rows.push(row(
                    "particle-surface",
                    "Material operations",
                    &layer.shading,
                ));
                rows.extend([
                    field("canvas-plane", "Canvas layer", layer.canvas.plane),
                    field("canvas-order", "Order", layer.canvas.order),
                    row("canvas-mask", "Canvas clip", &layer.canvas.clip),
                    field(
                        "halo-enabled",
                        "Halo",
                        layer
                            .outputs
                            .iter()
                            .any(|o| matches!(o, fx::Output::Light { .. })),
                    ),
                    field("lamp-enabled", "Scene light", layer.illumination.is_some()),
                    row("lamp-setup", "Light properties", &layer.illumination),
                ]);
                rows.push(row("layer/rate", "Particles per second", &layer.rate));
                rows.push(row("layer/burst", "Initial burst", &layer.burst));
                rows.push(row("layer/lifetime", "Lifetime  /  s", &layer.lifetime));
                rows.push(row("layer/capacity", "Slot capacity", &layer.capacity));
                inspector(
                    &mut rows,
                    "layer",
                    &serde_json::to_value(layer).map_err(err)?,
                    &[
                        "rate",
                        "burst",
                        "lifetime",
                        "capacity",
                        "spawn",
                        "update",
                        "impact",
                        "shading",
                        "death",
                        "illumination",
                        "canvas",
                    ],
                );
            }
        }
        inspector(&mut rows, "graph/parameters", &json!(&g.parameters), &[]);
        rows.push(row("graph/parameters", "Parameter defaults", &g.parameters));
        rows.push(row("graph/attributes", "Custom lanes", &g.attributes));
        rows.push(row(
            "graph/frequency",
            "Simulation rate  /  Hz",
            &g.frequency,
        ));
        rows.push(row("graph/seed", "Seed", &g.seed));
        rows.push(row(
            "graph/event_capacity",
            "Event capacity",
            &g.event_capacity,
        ));
        rows.push(row("graph/colliders", "Collision shapes", &g.colliders));
        if let Some(medium) = &g.medium {
            inspector(
                &mut rows,
                "graph/medium",
                &serde_json::to_value(medium).map_err(err)?,
                &[],
            );
        }
        Ok(rows)
    }
    pub fn probe(&self, ui: &mut AtelierDesk) -> Result<()> {
        if self.table {
            ui.set_probe_pending(false);
            ui.set_fields(self.debugger(None));
            return Ok(());
        }
        let slot = (self.program.count > 0).then_some(self.slot as u32);
        let sample = self.player.sample_slot(slot)?;
        ui.set_probe_pending(sample.is_none_or(|frame| frame.tick != self.timeline.cursor()));
        ui.set_fields(self.debugger(sample));
        Ok(())
    }
    fn debugger(&self, observed: Option<effects::SlotSample>) -> Vec<FormValue> {
        let mut rows = vec![];

        if self.table {
            let attrs = ["position", "velocity", "color", "style", "hit"];
            let channel = attrs
                .get(self.column)
                .copied()
                .or_else(|| {
                    self.program
                        .attributes
                        .get(self.column.saturating_sub(fx::EXTRA))
                        .map(String::as_str)
                })
                .unwrap_or("position");
            rows.push(field("first-row", "First slot", self.row_start));
            rows.push(field("attribute-column", "Attribute", channel));
            let table = self.timeline.state().particles();
            if let Some((pinned, before)) = &self.compare {
                let changed = table.iter().zip(before).filter(|(a, b)| a != b).count();
                rows.push(field(
                    "",
                    format!("CPU  {pinned} → {}", self.timeline.cursor()),
                    format!("{changed} / {} slots changed", table.len()),
                ));
            }
            for (i, v) in table.iter().enumerate().skip(self.row_start).take(128) {
                let live = if v.alive() { "•" } else { "–" };
                let delta = self
                    .compare
                    .as_ref()
                    .and_then(|(_, before)| before.get(i))
                    .map(|old| {
                        v.data[self.column]
                            .iter()
                            .zip(old.data[self.column])
                            .map(|(a, b)| (a - b).abs())
                            .fold(0f32, f32::max)
                    });
                let label = delta.map_or_else(
                    || format!("#{i} {live} {channel}"),
                    |d| format!("#{i} {live} Δ {d:.4}"),
                );
                rows.push(field("", label, vector(v.data[self.column])));
            }
            return rows;
        }
        let view = self.timeline.report();
        if self.program.count > 0 {
            rows.push(field(
                "slot",
                format!("Watch slot  /  {}", self.program.count),
                self.slot,
            ));
        }
        if let Some(frame) = observed {
            let backend = if frame.backend == effects::Backend::Compute {
                "GPU"
            } else {
                "CPU"
            };
            let stats = frame.stats;
            rows.push(field(
                "",
                format!("{backend}  ·  Tick {}  /  live", frame.tick),
                stats.alive,
            ));
            if let Some(p) = frame.particle {
                for (name, lane) in [
                    ("Position", fx::POS),
                    ("Velocity", fx::VEL),
                    ("Color", fx::COLOR),
                    ("Contact", fx::CONTACT),
                ] {
                    rows.push(field(
                        "",
                        format!("{backend}  ·  {name}"),
                        vector(p.data[lane]),
                    ));
                }
                for (i, name) in self.program.attributes.iter().enumerate() {
                    rows.push(field(
                        "",
                        format!("{backend}  ·  {name}"),
                        vector(p.data[fx::EXTRA + i]),
                    ));
                }
            }
            rows.push(field("", format!("{backend}  ·  Events"), stats.events));
            if let (Some(p), Some(q)) = (frame.particle, view.selected)
                && view.tick == frame.tick
            {
                let error = p
                    .data
                    .iter()
                    .flatten()
                    .zip(q.data.iter().flatten())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0f32, f32::max);
                let flags = p.status == q.status && p.tag == q.tag;
                rows.push(field(
                    "",
                    "Max |Δ|  /  equal flags",
                    format!("{error:.6}   /   {flags}"),
                ));
            }
        }
        rows.push(field("", "Reference  ·  Tick", view.tick));
        if let Some(p) = view.selected {
            rows.push(field(
                "",
                "Life",
                format!(
                    "{}  {:.3} / {:.3}",
                    if p.alive() { "Live" } else { "Free" },
                    p.age(),
                    p.lifetime()
                ),
            ));
            for (title, lane) in [
                ("Position", fx::POS),
                ("Velocity", fx::VEL),
                ("Color", fx::COLOR),
                ("Normal / impact", fx::HIT),
            ] {
                rows.push(field("", title, vector(p.data[lane])));
            }
        }
        for (k, v) in view.custom {
            rows.push(field("", k, vector(v)));
        }
        for t in view.trace {
            let group = t.group.as_deref().unwrap_or("stage");
            rows.push(field(
                "",
                format!("#{}  {group} / {:?}", t.node, t.stage),
                vector(t.result),
            ));
            for (k, v) in t.input.into_iter().enumerate() {
                rows.push(field("", format!("    input {}", k + 1), vector(v)));
            }
        }
        for (name, alive, total) in view.layer_counts {
            rows.push(field("", name, format!("{alive} / {total}")));
        }
        for event in view.events.iter().take(32) {
            let source = self
                .program
                .emitters
                .get(event.particle.tag[0] as usize)
                .map_or("external", |e| &e.layer.name);
            rows.push(field(
                "",
                format!("Event  ·  {source}"),
                format!(
                    "0x{:08X}  serial {}",
                    event.signals(),
                    event.particle.tag[1]
                ),
            ));
        }
        if let Some([a, b]) = view.flow_divergence {
            rows.push(field(
                "",
                "Divergence before / after",
                format!("{a:.4} / {b:.4}"),
            ));
        }
        rows
    }
    pub fn palette(&self) -> Vec<(Op, Vec<Input>)> {
        let input = if self.pin != 0 {
            Input::Socket(self.pin)
        } else {
            Input::Time
        };
        let mut entries = vec![
            (
                Op::Curve(vec![Key::linear(0., [0.; 4]), Key::linear(1., [1.; 4])]),
                vec![input.clone()],
            ),
            (Op::Pass, vec![Input::scalar(1.)]),
        ];
        for op in [
            Op::Add,
            Op::Multiply,
            Op::Mix,
            Op::Subtract,
            Op::Sin,
            Op::Cos,
            Op::Saturate,
            Op::Curl,
            Op::Normalize,
            Op::Greater,
            Op::Select,
            Op::Swizzle([0; 4]),
            Op::Min,
            Op::Max,
            Op::Dot,
            Op::Cross,
            Op::Abs,
            Op::Kill,
        ] {
            let mut args = vec![input.clone()];
            args.resize(op.arity(), Input::scalar(0.5));
            entries.push((op, args));
        }
        let g = self.doc.asset();
        for attr in [
            Attribute::Color,
            Attribute::Velocity,
            Attribute::Position,
            Attribute::Style,
        ]
        .into_iter()
        .chain(g.attributes.iter().cloned().map(Attribute::Custom))
        {
            entries.push((Op::Store(attr), vec![input.clone()]));
        }
        for name in &g.channels {
            entries.push((Op::Signal(name.clone()), vec![input.clone()]));
        }

        for key in g.tables.keys() {
            entries.push((Op::Lookup(key.clone()), vec![input.clone()]));
        }
        for (key, f) in &g.kernels {
            entries.push((
                Op::Kernel {
                    function: key.clone(),
                    sockets: f.inputs.len() as u8,
                },
                vec![input.clone(); f.inputs.len()],
            ));
        }
        for name in g.fields.keys() {
            entries.push((
                Op::Field(name.clone()),
                vec![Input::Attribute(Attribute::Position)],
            ));
        }
        for (name, group) in &g.subgraphs {
            if group.result.is_some() {
                let n = group.arguments.len();
                entries.push((
                    Op::Call {
                        group: name.clone(),
                        sockets: n as u8,
                    },
                    vec![input.clone(); n],
                ));
            } else {
                entries.push((Op::Include(name.clone()), vec![]));
            }
        }
        entries
    }
}
