//! Projection of typed commands and diagrams into the .xr window models.
use super::*;
use effect::Emitter;
use fx::{Attribute, Input, Operation as Op};
pub(super) const MINT: u32 = 0x7ae5c8ff;
pub(super) const BLUE: u32 = 0x8ab8ffff;
pub(super) const WARM: u32 = 0xffb572ff;
pub(super) const PLUM: u32 = 0xbd9ff6ff;
pub(super) fn title(op: &Op) -> String {
    match op {
        Op::Kernel { function, .. } => function.clone(),
        Op::Lookup(k) => format!("Read {k}"),
        Op::Curve(_) => "Curve".into(),
        Op::Include(name) | Op::Call { group: name, .. } => name.clone(),
        Op::Signal(k) => format!("Emit {k}"),
        Op::Field(k) => format!("Sample {k}"),
        Op::Swizzle(_) => "Swizzle".into(),
        Op::Store(attr) => format!("Write {}", attribute(attr)),
        _ => format!("{op:?}"),
    }
}
fn attribute(attr: &Attribute) -> String {
    if let Attribute::Custom(key) = attr {
        key.clone()
    } else {
        format!("{attr:?}")
    }
}
pub(super) fn binding(input: &Input) -> String {
    match input {
        Input::Parameter(k) => format!("$ {k}"),
        Input::Attribute(k) => attribute(k),
        Input::Time => "Age / time".into(),
        Input::Iteration => "Iteration".into(),
        Input::Random(n) => format!("Random {n}"),
        Input::Argument(k) => format!("In  ·  {k}"),
        Input::Socket(id) => format!("From #{id}"),
        Input::Output { call, port } => format!("#{call}.{port}"),
        Input::Value(v) => {
            if v.iter().all(|&q| q == v[0]) {
                format!("{:.3}", v[0])
            } else {
                format!("{:.2}  {:.2}  {:.2}  {:.2}", v[0], v[1], v[2], v[3])
            }
        }
    }
}
fn operation(op: &Op) -> (&'static str, String) {
    let key = match op {
        Op::Curve(_) => "op-curve",
        Op::Pass => "op-value",
        Op::Add => "op-add",
        Op::Multiply => "op-multiply",
        Op::Mix => "op-mix",
        Op::Subtract => "op-subtract",
        Op::Sin => "op-sin",
        Op::Cos => "op-cos",
        Op::Saturate => "op-saturate",
        Op::Curl => "op-curl",
        Op::Normalize => "op-normalize",
        Op::Greater => "op-greater",
        Op::Select => "op-select",
        Op::Swizzle(_) => "op-swizzle",
        Op::Min => "op-min",
        Op::Max => "op-max",
        Op::Dot => "op-dot",
        Op::Cross => "op-cross",
        Op::Abs => "op-abs",
        Op::Kill => "op-kill",
        Op::Store(attr) => return ("op-store", attribute(attr)),
        Op::Lookup(key) => return ("op-lookup", key.clone()),
        Op::Kernel { function, .. } => return ("op-formula", function.clone()),
        Op::Field(key) => return ("op-field", key.clone()),
        Op::Signal(key) => return ("op-signal", key.clone()),
        Op::Include(key) | Op::Call { group: key, .. } => return ("op-call", key.clone()),
    };
    (key, String::new())
}
fn tint(op: &Op) -> u32 {
    match op {
        Op::Store(_) | Op::Kill | Op::Signal(_) => WARM,
        Op::Include(_) | Op::Call { .. } => PLUM,
        Op::Curve(_) | Op::Field(_) | Op::Curl => MINT,
        _ => BLUE,
    }
}
#[derive(Default)]
pub(super) struct Diagram {
    pub cards: Vec<FxCard>,
    pub ports: Vec<FxPort>,
    pub paths: String,
}
impl Diagram {
    pub fn publish(self, ui: &mut AtelierDesk) {
        ui.set_canvas_width(self.cards.iter().map(|c| c.x + 188.).fold(800., f64::max));
        ui.set_canvas_height(
            self.cards
                .iter()
                .map(|c| c.y + c.height + 30.)
                .fold(234., f64::max),
        );
        ui.set_wiring(self.paths);
        ui.set_nodes(self.cards);
        ui.set_ports(self.ports);
    }
    pub fn block(
        &mut self,
        id: usize,
        name: &str,
        tag: &str,
        [x, y]: art::Point,
        active: bool,
        tone: u32,
    ) {
        self.cards.push(FxCard {
            id: id as i64,
            title: name.into(),
            detail: tag.into(),
            x: x as f64,
            y: y as f64,
            height: 54.,
            tone: Color(tone),
            active,
            armed: false,
            output: false,
        });
    }
    pub fn link(&mut self, source: usize, dest: usize) {
        if let (Some(a), Some(b)) = (self.cards.get(source), self.cards.get(dest)) {
            connect(
                &mut self.paths,
                [a.x as f32 + 174., a.y as f32 + 25.],
                [b.x as f32, b.y as f32 + 25.],
            );
        }
    }
}

impl Emitter {
    pub fn sections(&self) -> Vec<PanelItem> {
        let g = self.doc.asset();
        let mut items = vec![];
        for (i, page) in graph::pages(g).into_iter().enumerate() {
            let (title, detail, tone) = match &page {
                Page::Layer(name, stage) => {
                    let count = page.get(g).map_or(0, |v| v.nodes.len());
                    let detail = format!(
                        "{stage:?}   ·   {count} node{}",
                        if count == 1 { "" } else { "s" }
                    );
                    (
                        name.clone(),
                        detail,
                        match stage {
                            fx::Stage::Spawn => PLUM,
                            fx::Stage::Update => MINT,
                            fx::Stage::Impact => WARM,
                            fx::Stage::Death => BLUE,
                        },
                    )
                }
                Page::Group(name) => (name.clone(), "Reusable graph".into(), BLUE),
            };
            items.push(item(i, title, detail, i == self.page && !self.links, tone));
        }
        items
    }
    fn routes(&self) -> Diagram {
        let g = self.doc.asset();
        let mut d = Diagram::default();
        d.block(1, "Game", "External channels", [14., 34.], false, BLUE);
        let mut levels = [16f32; 2];
        for (i, e) in g.emitters.iter().enumerate() {
            let links: Vec<_> = g
                .links
                .iter()
                .enumerate()
                .filter(|(_, l)| l.target == e.name)
                .collect();
            let col = usize::from(links.iter().any(|(_, l)| l.source.is_some()));
            let x = 266. + col as f32 * 246.;
            let y = levels[col];
            let rows = links.len() + 1;
            let height = 56. + rows as f32 * 25.;
            levels[col] += height + 15.;
            d.block(
                i + 2,
                &e.name,
                &format!("{} slots", e.capacity),
                [x, y],
                false,
                MINT,
            );
            d.cards[i + 1].height = height as f64;
            for j in 0..rows {
                let (id, label) = if let Some((at, link)) = links.get(j) {
                    (*at as i64, format!("{:?} ×{}", link.signal, link.count))
                } else {
                    (g.links.len() as i64, "+ Connect event".into())
                };
                d.ports.push(FxPort {
                    id: i as i64 + 2,
                    input: id,
                    x: f64::from(x + 10.),
                    y: f64::from(y + 49. + 25. * j as f32),
                    title: label,
                    linked: j < links.len(),
                });
            }
        }
        for card in &mut d.cards {
            card.output = true;
            card.armed = card.id == i64::from(self.pin);
        }
        for pin in d.ports.iter().filter(|p| p.linked) {
            let link = &g.links[pin.input as usize];
            let from = link
                .source
                .as_ref()
                .and_then(|k| self.program.emitter(k))
                .map_or(0, |i| i + 1);
            let source = &d.cards[from];
            connect(
                &mut d.paths,
                [source.x as f32 + 158., source.y as f32 + 18.],
                [pin.x as f32 + 9., pin.y as f32 + 10.],
            );
        }
        d
    }
    pub fn diagram(&self) -> Result<Diagram> {
        if self.links {
            return Ok(self.routes());
        }
        let page = match self.page() {
            Ok(page) => page,
            Err(_) => return Ok(Diagram::default()),
        };
        let nodes = &page.get(self.doc.asset())?.nodes;
        let positions = self.doc.positions(&page)?;
        let mut diagram = Diagram::default();
        for node in nodes {
            let [x, y] = positions[&node.id];
            let n = node.inputs.len();
            let annotation = self.doc.annotation(&page, node.id);
            let mut detail = match &node.kind {
                Op::Curve(keys) => format!("#{}   ·   {} keys", node.id, keys.len()),
                Op::Call { .. } | Op::Include(_) => format!("#{}   ·   Subgraph", node.id),
                _ => format!(
                    "#{}   ·   {} input{}",
                    node.id,
                    n,
                    if n == 1 { "" } else { "s" }
                ),
            };
            if !annotation.note.is_empty() {
                detail = annotation.note;
            }
            if !annotation.group.is_empty() {
                detail = format!("{} / {detail}", annotation.group);
            }
            diagram.cards.push(FxCard {
                id: node.id.into(),
                title: title(&node.kind),
                detail,
                x: f64::from(x),
                y: f64::from(y),
                height: 56. + 25. * n as f64,
                active: self.selected == node.id || self.selection.contains(&node.id),
                armed: self.pin == node.id,
                output: !node.kind.writes(),
                tone: Color(tint(&node.kind)),
            });
            for (j, input) in node.inputs.iter().enumerate() {
                let px = x + 10.;
                let py = y + 49. + 25. * j as f32;
                if let Some(k) = input.source()
                    && let Some([a, b]) = positions.get(&k)
                {
                    connect(&mut diagram.paths, [a + 158., b + 18.], [px + 7., py + 10.]);
                }
                diagram.ports.push(FxPort {
                    id: node.id.into(),
                    input: j as i64,
                    x: f64::from(px),
                    y: f64::from(py),
                    title: match &node.kind {
                        Op::Call { group, .. } => self
                            .doc
                            .asset()
                            .subgraphs
                            .get(group)
                            .and_then(|g| g.arguments.get(j))
                            .map_or_else(
                                || binding(input),
                                |name| format!("{name} · {}", binding(input)),
                            ),
                        _ => binding(input),
                    },
                    linked: input.source().is_some(),
                });
            }
        }
        Ok(diagram)
    }
    pub fn panels(&self, ui: &mut AtelierDesk, debug: bool) -> Result<()> {
        self.chart(ui);
        ui.set_multi_select(self.multiple);
        ui.set_particle_table(self.table);
        ui.set_library_page(self.library_page);
        ui.set_query(self.query.clone());
        let label = if self.links {
            "Event routes".into()
        } else {
            self.page()
                .map_or_else(|_| "Fluid grid".into(), |p| p.label())
        };
        ui.set_scope(label);
        ui.set_sections(self.sections());
        ui.set_tools(
            self.palette()
                .iter()
                .enumerate()
                .filter(|(_, (op, _))| {
                    self.query.is_empty()
                        || title(op).to_lowercase().contains(&self.query)
                        || operation(op).0.contains(&self.query)
                })
                .map(|(i, (op, values))| {
                    let (topic, title) = operation(op);
                    PanelItem {
                        title,
                        sockets: values.len() as i64,
                        ..tool(i, topic, i == self.palette, tint(op))
                    }
                })
                .collect(),
        );
        ui.set_armed_id(self.pin.into());
        ui.set_routing(self.links);
        let title = if debug {
            format!("Slot {}   /   {}", self.slot, self.program.count)
        } else if self.links {
            "Event routes".into()
        } else {
            self.page()
                .ok()
                .and_then(|p| p.get(self.doc.asset()).ok())
                .and_then(|s| s.nodes.iter().find(|n| n.id == self.selected))
                .map_or_else(|| "Emitter".to_owned(), |n| title(&n.kind))
        };
        ui.set_subject(title);
        if !debug {
            ui.set_fields(self.properties()?);
        }
        self.diagram()?.publish(ui);
        Ok(())
    }
    pub fn telemetry(&self, ui: &mut AtelierDesk) {
        let state = self.timeline.state();
        let stats = state.stats();
        let active = self
            .program
            .emitters
            .iter()
            .filter(|e| e.count != 0)
            .count();
        ui.set_usage(metric("pool", stats.alive, self.program.count, active));
        ui.set_made(metric(
            "traffic",
            stats.born,
            stats.collisions,
            stats.events,
        ));
        ui.set_rate_info(if let Some(plan) = &self.program.flow {
            let [w, h, z] = plan.medium.grid.size;
            metric("fluid", w, h, z)
        } else {
            metric(
                "memory",
                format!("{:.2}", self.program.storage_bytes() as f32 / 1048576.),
                self.program.trail_points,
                "",
            )
        });
        ui.set_legend(note(if self.pencil.is_some() {
            "drag"
        } else if self.program.flow.is_some() {
            "inject"
        } else if self.doc.asset().links.iter().any(|l| l.source.is_none()) {
            "trigger"
        } else {
            "timeline"
        }));
        ui.set_telemetry(metric(
            "holes",
            stats.lost_events,
            stats.rejected,
            stats.invalid,
        ));
        ui.set_paused_at_event(self.timeline.until.is_some());
        ui.set_slot(self.slot as i64);
    }
}
pub(super) fn grid() -> String {
    let mut paths = String::new();
    for x in (0..800).step_by(40) {
        line(&mut paths, [x as f32, 0.], [x as f32, 308.]);
    }
    for y in (14..308).step_by(40) {
        line(&mut paths, [0., y as f32], [800., y as f32]);
    }
    paths
}
pub(super) fn curve(history: &[f32]) -> String {
    let mut path = String::from("M0 43");
    let spacing = 242. / history.len().saturating_sub(1).max(1) as f32;
    if let [sample] = history {
        let _ = write!(
            path,
            " L0 {:.1} L242 {:.1}",
            42. - sample * 40.,
            42. - sample * 40.
        );
    }
    for (i, x) in history.iter().enumerate().filter(|_| history.len() > 1) {
        let _ = write!(
            path,
            " L{:.1} {:.1}",
            spacing * i as f32,
            42. - x.clamp(0., 1.) * 40.
        );
    }
    path.push_str(" L242 43 Z");
    path
}
