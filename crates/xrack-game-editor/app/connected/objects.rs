//! Editor cache for one subscribed component page. No game-specific keys.
use super::{ConnectedPlayer, Request, invalid};
use connected_ui::{RemoteCall, RemoteField};
use std::{collections::BTreeSet, io};
use xrack_game_editor::ipc::objects::*;

#[derive(Default)]
pub(super) struct Panel {
    world: u64,
    catalog: Option<u64>,
    selected: Option<Object>,
    pub active: Option<Inspector>,
}
fn arguments(args: &[Value]) -> String {
    args.iter().map(Value::text).collect::<Vec<_>>().join(", ")
}
impl Panel {
    pub fn open(&mut self, ui: &mut ConnectedPlayer, view: View) -> io::Result<()> {
        *self = Self {
            world: view.world,
            ..Default::default()
        };
        ui.set_observation(String::new());
        self.clear(ui);
        ui.set_object_count(0);
        ui.set_object_number(0);
        self.frame(ui, view)?;
        Ok(())
    }
    pub fn clear(&mut self, ui: &mut ConnectedPlayer) {
        self.active = None;
        ui.set_fields(Vec::new());
        ui.set_components(Vec::new());
        ui.set_calls(Vec::new());
        ui.set_live(false);
        ui.set_page_count(0);
    }
    pub fn selection(&mut self, ui: &mut ConnectedPlayer, revision: u64, object: Option<Object>) {
        self.clear(ui);
        self.catalog = Some(revision);
        self.selected = object;
    }
    pub fn accept(
        &mut self,
        ui: &mut ConnectedPlayer,
        inspector: Inspector,
        edit: bool,
    ) -> io::Result<()> {
        let mut keys = BTreeSet::new();
        let total = inspector.total.saturating_sub(inspector.offset);
        if inspector.target.world != self.world
            || inspector.fields.len() > total.min(PAGE as u32) as usize
            || inspector
                .mixed
                .iter()
                .any(|key| !inspector.values.contains_key(key))
            || inspector.values.len() != inspector.fields.len()
            || inspector.fields.iter().any(|f| {
                !keys.insert(&f.path)
                    || !edit && !f.read_only
                    || f.path.len() > MAX_PATH
                    || inspector
                        .values
                        .get(&f.path)
                        .is_none_or(|v| v.kind() != f.kind || v.text().len() > MAX_TEXT)
            })
            || !edit && inspector.calls.iter().any(|c| !c.signal)
        {
            return Err(invalid("Inconsistent inspector schema"));
        }
        self.active = Some(inspector);
        self.publish(ui)
    }
    fn publish(&self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        let a = self
            .active
            .as_ref()
            .ok_or_else(|| invalid("No inspector"))?;
        let obj = self
            .selected
            .as_ref()
            .filter(|obj| {
                obj.id == a.target.object
                    && obj.components.get(&a.target.component) == Some(&a.target.version)
            })
            .ok_or_else(|| invalid("Unknown component in selection"))?;
        ui.set_live(obj.scope == Scope::Live);
        ui.set_components(obj.components.keys().cloned().collect());
        ui.set_component_index(
            obj.components
                .keys()
                .position(|k| k == &a.target.component)
                .unwrap_or_default() as i64,
        );
        ui.set_field_page((a.offset as usize / PAGE + 1) as i64);
        ui.set_page_count((a.total as usize).div_ceil(PAGE) as i64);
        ui.set_calls(
            a.calls
                .iter()
                .enumerate()
                .map(|(slot, c)| RemoteCall {
                    slot: slot as i64,
                    name: c.name.clone(),
                    event: c.signal,
                    args: c
                        .args
                        .iter()
                        .map(|(key, ty)| format!("{key} ({ty:?})"))
                        .collect::<Vec<_>>()
                        .join(", "),
                })
                .collect(),
        );
        self.fields(ui)
    }
    fn fields(&self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        let a = self
            .active
            .as_ref()
            .ok_or_else(|| invalid("Missing inspection"))?;
        let mut fields = Vec::new();
        for (slot, f) in a.fields.iter().enumerate() {
            let val = a
                .values
                .get(&f.path)
                .ok_or_else(|| invalid("Missing field value"))?;
            let range = match (&f.min, &f.max) {
                (Some(lo), Some(hi)) => format!("{}   ·   {lo} – {hi}", f.ty),
                _ => format!("{}   ·   {}", f.ty, f.path),
            };
            let mixed = a.mixed.contains(&f.path);
            let text = if mixed { "—".to_owned() } else { val.text() };
            fields.push(RemoteField {
                slot: slot as i64,
                key: f.path.clone(),
                label: f.label.clone(),
                value: f
                    .choices
                    .iter()
                    .find(|v| v.key == text)
                    .map(|v| v.label.clone())
                    .unwrap_or(text),
                range,
                count: match val {
                    Value::Length(n) => i64::from(*n),
                    _ => -1,
                },
                locked: f.read_only || mixed && f.kind == Kind::Length,
                cycle: matches!(f.kind, Kind::Bool | Kind::Optional | Kind::Choice),
            });
        }
        if ui.get_fields() != fields {
            ui.set_fields(fields);
        }
        Ok(())
    }
    pub fn frame(&mut self, ui: &mut ConnectedPlayer, view: View) -> io::Result<bool> {
        if view.world != self.world || view.signals.len() > MAX_SIGNALS {
            return Err(invalid("Unexpected simulation world or signal count"));
        }
        ui.set_tick(view.tick.try_into().map_err(|_| invalid("Invalid tick"))?);
        ui.set_units(view.visible.into());
        ui.set_selected(view.selected);
        ui.set_has_focus_object(view.focus.is_some());
        ui.set_writable(view.can_export);
        if let Some(s) = view.signals.last() {
            ui.set_observation(format!(
                "@{}  {}({})   ·   +{}",
                s.tick,
                s.name,
                arguments(&s.args),
                view.dropped as u64 + view.signals.len() as u64 - 1
            ));
        }
        if let Some(change) = view.change {
            let Some(a) = &mut self.active else {
                return Ok(true);
            };
            match change {
                Change::Values {
                    target,
                    base,
                    revision,
                    changed,
                    mixed,
                } if a.target == target && a.revision == base && revision > base => {
                    for (key, v) in changed {
                        if a.values.get(&key).is_none_or(|old| v.kind() != old.kind())
                            || v.text().len() > MAX_TEXT
                        {
                            return Err(invalid("Unexpected delta field"));
                        }
                        a.values.insert(key, v);
                    }
                    if mixed.iter().any(|k| !a.values.contains_key(k)) {
                        return Err(invalid("Unknown mixed field"));
                    }
                    a.mixed = mixed;
                    a.revision = revision;
                    self.fields(ui)?;
                }
                Change::Removed { .. } => {
                    self.clear(ui);
                    return Ok(true);
                }
                _ => return Ok(true),
            }
        }
        Ok(self
            .catalog
            .is_some_and(|revision| revision != view.catalog))
    }
    pub(super) fn has(&self, component: &str) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|o| o.components.contains_key(component))
    }
    pub fn edit(&self, path: String, text: &str) -> Option<Request> {
        let a = self.active.as_ref()?;
        let field = a.fields.iter().find(|f| f.path == path && !f.read_only)?;
        if let Some(Value::Length(count)) = a.values.get(&path) {
            if a.mixed.contains(&path) {
                return None;
            }
            let next = text.parse::<u32>().ok()?;
            let edit = if count.checked_add(1) == Some(next) {
                Edit::Insert {
                    path,
                    index: *count,
                }
            } else if count.checked_sub(1) == Some(next) {
                Edit::Remove { path, index: next }
            } else {
                return None;
            };
            return Some(Request::Patch {
                target: a.target.clone(),
                revision: a.revision,
                edits: vec![edit],
            });
        }
        let value = match a.values.get(&path)? {
            Value::Bool(b) => Value::Bool(!b),
            Value::Optional(b) => Value::Optional(!b),
            Value::Choice(key) => {
                let i = field.choices.iter().position(|c| &c.key == key)?;
                Value::Choice(
                    field
                        .choices
                        .get((i + 1) % field.choices.len())?
                        .key
                        .clone(),
                )
            }
            _ => Value::parse(field.kind, text)?,
        };
        Some(Request::Patch {
            target: a.target.clone(),
            revision: a.revision,
            edits: vec![Edit::Set { path, value }],
        })
    }
    pub fn invoke(&self, method: String, text: &str) -> Option<Request> {
        let a = self.active.as_ref()?;
        let sig = a.calls.iter().find(|c| !c.signal && c.name == method)?;
        let args = sig.parse_arguments(text)?;
        Some(Request::Invoke {
            target: a.target.clone(),
            revision: a.revision,
            method,
            args,
        })
    }
}
