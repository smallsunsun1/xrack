//! Typed test events never mutate the production graph. A baked timeline
//! persists their exact tick and payload independently of the authoring file.
use super::*;
use effect::Emitter;

#[derive(Clone)]
pub(super) struct EventInput {
    pub name: String,
    pub position: fx::V3,
    velocity: fx::V3,
    normal: fx::V3,
    impact: f32,
    payload: fx::Payload,
}
impl Default for EventInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            position: [0.; 3],
            velocity: [0.; 3],
            normal: [0., 1., 0.],
            impact: 0.,
            payload: Default::default(),
        }
    }
}
fn key(signal: &fx::Signal) -> String {
    match signal {
        fx::Signal::Birth => "@birth".into(),
        fx::Signal::Collision => "@collision".into(),
        fx::Signal::Death => "@death".into(),
        fx::Signal::Channel(k) => k.clone(),
    }
}

impl Emitter {
    fn preview_signals(&self) -> BTreeMap<String, fx::Signal> {
        self.doc
            .asset()
            .links
            .iter()
            .filter(|v| v.source.is_none())
            .map(|l| (key(&l.signal), l.signal.clone()))
            .collect()
    }
    pub fn test_routes(&self) -> Vec<String> {
        let mut names = self.preview_signals().into_keys().collect::<Vec<_>>();
        if self.program.flow.is_some() {
            names.insert(0, "@fluid".into());
        }
        names
    }
    pub fn input_for_selection(&mut self, explicit: Option<&str>) -> Result<()> {
        let names = self.test_routes();
        let layer = self.layer().map(|i| &self.program.emitters[i].layer.name);
        let preferred = self
            .doc
            .asset()
            .links
            .iter()
            .find(|l| l.source.is_none() && Some(&l.target) == layer)
            .map(|l| key(&l.signal));
        let choice = if let Some(k) = explicit {
            if !names.iter().any(|s| s == k) {
                return Err(format!("No external preview event '{k}'"));
            }
            k.to_string()
        } else if self.program.flow.is_some() {
            "@fluid".into()
        } else if let Some(k) = preferred {
            k
        } else {
            names.first().cloned().unwrap_or_default()
        };
        let mut payload = fx::Payload::new();
        if let Some(schema) = self.program.payloads.get(&choice) {
            for (field, kind) in schema {
                let default = kind.read(if *kind == fx::FieldType::Color {
                    [1.; 4]
                } else {
                    [0.; 4]
                })?;
                let value = self
                    .test_values
                    .get(&choice)
                    .and_then(|p| p.get(field))
                    .copied()
                    .filter(|v| v.kind() == *kind)
                    .unwrap_or(default);
                payload.insert(field.clone(), value);
            }
        }
        self.input.name = choice;
        self.input.payload = payload;
        Ok(())
    }
    pub fn cycle_input(&mut self, back: bool) -> Result<()> {
        let all = self.test_routes();
        if all.is_empty() {
            return Err("Connect an external event first".into());
        }
        let i = all.iter().position(|k| k == &self.input.name).unwrap_or(0);
        let next = if back { i + all.len() - 1 } else { i + 1 };
        self.input_for_selection(Some(&all[next % all.len()]))
    }
    pub fn input_rows(&self, rows: &mut Vec<FormValue>) {
        if self.input.name.is_empty() {
            return;
        }
        rows.push(field("preview-event", "Preview event", &self.input.name));
        let mut options = field(
            "event-names",
            "Available events",
            self.test_routes().join("  ·  "),
        );
        options.editable = false;
        rows.push(options);
        let unused = self.program.unread_fields(&self.input.name);
        if !unused.is_empty() {
            let mut item = field("event-unused", "No reader", unused.join(" · "));
            item.editable = false;
            rows.push(item);
        }
        rows.push(field(
            "event-position",
            "Event position (XYZ)",
            pose::json(&self.input.position),
        ));
        if self.input.name == "@fluid" {
            return;
        }
        rows.push(field(
            "event-velocity",
            "Velocity",
            pose::json(&self.input.velocity),
        ));
        rows.push(field(
            "event-normal",
            "Surface normal",
            pose::json(&self.input.normal),
        ));
        rows.push(field("event-impact", "Impact strength", self.input.impact));
        for (k, v) in &self.input.payload {
            let value = match v {
                fx::Datum::Scalar(x) => pose::json(x),
                fx::Datum::Integer(x) => pose::json(x),
                fx::Datum::Flag(x) => pose::json(x),
                fx::Datum::Direction(x) | fx::Datum::Point(x) => pose::json(x),
                fx::Datum::Color(x) | fx::Datum::Vector(x) => pose::json(x),
            };
            let mut item = field(
                format!("event-value/{k}"),
                format!("{}  ·  {:?}", k, v.kind()),
                value,
            );
            item.topic.clear();
            rows.push(item);
        }
    }
    pub fn edit_input(&mut self, k: &str, v: &str) -> Result<()> {
        let mut next = self.input.clone();
        match k {
            "preview-event" => return self.input_for_selection(Some(v.trim())),
            "event-position" => {
                next.position = serde_json::from_str(v).map_err(err)?;
                if !next
                    .position
                    .iter()
                    .all(|p| p.is_finite() && p.abs() <= 1e7)
                {
                    return Err("Invalid preview origin".into());
                }
            }
            "event-impact" => next.impact = fields::number(v, 0., 1e7)?,
            "event-velocity" => next.velocity = serde_json::from_str(v).map_err(err)?,
            "event-normal" => next.normal = serde_json::from_str(v).map_err(err)?,
            _ => {
                let name = k.strip_prefix("event-value/").ok_or("Unknown input")?;
                let dst = next.payload.get_mut(name).ok_or("Unknown input field")?;
                use fx::Datum::*;
                *dst = match dst {
                    Scalar(_) => Scalar(serde_json::from_str(v).map_err(err)?),
                    Integer(_) => Integer(serde_json::from_str(v).map_err(err)?),
                    Flag(_) => Flag(serde_json::from_str(v).map_err(err)?),
                    Direction(_) => Direction(serde_json::from_str(v).map_err(err)?),
                    Point(_) => Point(serde_json::from_str(v).map_err(err)?),
                    Color(_) => Color(serde_json::from_str(v).map_err(err)?),
                    Vector(_) => Vector(serde_json::from_str(v).map_err(err)?),
                };
            }
        }
        if next.name != "@fluid" {
            self.test_event(&next, next.position)?;
        }
        self.test_values
            .insert(next.name.clone(), next.payload.clone());
        self.input = next;
        Ok(())
    }
    pub fn test_event(&self, input: &EventInput, at: fx::V3) -> Result<fx::Event> {
        let signal = self
            .preview_signals()
            .remove(&input.name)
            .ok_or("Choose an external preview event")?;
        let e = if self.program.payloads.contains_key(&input.name) {
            fx::Event::message(&self.program, &input.name, at, &input.payload)?
        } else {
            fx::Event::external(&self.program, &signal, at)?
        };
        if !input
            .normal
            .iter()
            .chain(&input.velocity)
            .all(|v| v.is_finite() && v.abs() <= 1e7)
        {
            return Err("Invalid preview motion".into());
        }
        let e = e.with_motion(input.velocity, input.normal, input.impact);
        if !e.valid_input(self.doc.asset()) {
            return Err("Invalid event payload".into());
        }
        Ok(e)
    }
}
