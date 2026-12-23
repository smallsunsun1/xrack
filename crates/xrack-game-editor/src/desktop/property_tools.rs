//! The same reflection data drives the inspector and a searchable, independent
//! Details window. Plugins only customize presentation, never field access.
use super::{Editor, Studio, invalid, plugins::EditorPlugin};
use std::{collections::BTreeSet, io};
use xrack_ecs::{FieldEdit, FieldKind, Property, Registry};

#[derive(Clone, Copy)]
pub struct PropertyEditor {
    pub component: &'static str,
    pub path: &'static str,
    pub title: &'static str,
    pub control: PropertyControl,
}
#[derive(Clone, Copy)]
pub enum PropertyControl {
    Slider { min: i32, max: i32, step: i32 },
    Presets(&'static [(&'static str, &'static str)]),
    Meter { min: i32, max: i32 },
    Text,
}
#[derive(Clone, Copy)]
struct FieldWidget<'a> {
    component: &'a str,
    path: &'a str,
    title: &'a str,
    control: PropertyControl,
    guide: Option<crate::plugin_api::Guide>,
}
fn widgets(plugin: &dyn EditorPlugin) -> impl Iterator<Item = FieldWidget<'_>> {
    use crate::plugin_api::Widget;
    plugin
        .property_editors()
        .iter()
        .map(|p| FieldWidget {
            component: p.component,
            path: p.path,
            title: p.title,
            control: p.control,
            guide: None,
        })
        .chain(plugin.external_inspectors().iter().map(|p| FieldWidget {
            component: &p.component,
            path: &p.path,
            title: &p.title,
            guide: p.guide,
            control: match p.widget {
                Widget::Slider { min, max, step } => PropertyControl::Slider { min, max, step },
                Widget::Meter { min, max } => PropertyControl::Meter { min, max },
                Widget::Text => PropertyControl::Text,
            },
        }))
}
pub(super) fn validate(plugins: &[Box<dyn EditorPlugin>], reg: &Registry) -> io::Result<()> {
    let mut seen = BTreeSet::new();
    for e in plugins.iter().flat_map(|p| widgets(p.as_ref())) {
        let field = reg
            .properties(e.component)
            .and_then(|ps| ps.iter().find(|p| p.name == e.path))
            .ok_or_else(|| invalid("Extension properties must be registered fields"))?;
        if e.title.trim().is_empty() || !seen.insert((e.component, e.path)) {
            return Err(invalid("Empty or duplicate property editor title"));
        }
        if let Some(guide) = e.guide {
            use crate::plugin_api::Guide;
            let scale = match guide {
                Guide::Heading { length } => length,
                Guide::Radius { units } | Guide::Height { units } => units,
            };
            if field.kind != FieldKind::Number || !(0.000_001..=10_000.).contains(&scale) {
                return Err(invalid(
                    "Viewport guides require a numeric field and a positive finite scale",
                ));
            }
        }
        match e.control {
            PropertyControl::Slider { min, max, step }
                if min >= max
                    || step <= 0
                    || field.kind != FieldKind::Number
                    || field
                        .min
                        .and_then(|n| n.parse::<i32>().ok())
                        .is_some_and(|v| v > min)
                    || field
                        .max
                        .and_then(|n| n.parse::<i32>().ok())
                        .is_some_and(|v| v < max)
                    || field.read_only =>
            {
                return Err(invalid("Invalid property slider"));
            }
            PropertyControl::Meter { min, max }
                if min >= max || field.kind != FieldKind::Number =>
            {
                return Err(invalid("Invalid property meter"));
            }
            PropertyControl::Presets(items) => {
                if items.is_empty() || items.len() > 64 || field.read_only {
                    return Err(invalid("Invalid presets or access rights"));
                }
                for &(title, value) in items {
                    if title.trim().is_empty() {
                        return Err(invalid("Preset title cannot be blank"));
                    }
                    reg.inspect_fields(e.component, None, Some(FieldEdit::Set(e.path, value)))
                        .map_err(io::Error::other)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Details {
    selection: Option<(u32, String, String)>,
    copied: Option<(String, String, String)>,
    selection_ids: Vec<u32>,
    rows: Vec<(u32, String, String)>,
    choices: Vec<String>,
    only_stars: bool,
}
fn widget(p: &Property) -> PropertyControl {
    if p.kind == FieldKind::Number
        && let (Some(min), Some(max)) = (
            p.min.and_then(|n| n.parse::<i32>().ok()),
            p.max.and_then(|n| n.parse::<i32>().ok()),
        )
        && min < max
    {
        return PropertyControl::Slider {
            min,
            max,
            step: p.step.max(1),
        };
    }
    PropertyControl::Text
}
impl Editor {
    /// Render one inspected value. The Details window has already selected
    /// the correct authored or live field and checked its access policy.
    pub(super) fn detail_guides(
        &self,
        ui: &Studio,
        markers: &[super::Marker],
        rows: &mut Vec<crate::studio_ui::ShapeView>,
    ) {
        use crate::plugin_api::Guide;
        use xrack_runtime::{Color, Point3D, Quaternion3D, Vector3D};
        if !ui.get_details_open() || ui.get_details_mixed() || !ui.get_details_active() {
            return;
        }
        let Some((id, name, path)) = self.details_window.selection.as_ref() else {
            return;
        };
        let Some(guide) = self
            .plugins
            .iter()
            .flat_map(|p| widgets(p.as_ref()))
            .find(|w| w.component == name && w.path == path)
            .and_then(|w| w.guide)
        else {
            return;
        };
        let Some(marker) = markers.iter().find(|m| m.actor_key == i64::from(*id)) else {
            return;
        };
        let Ok(value) = ui.get_details_value().parse::<f64>() else {
            return;
        };
        if !value.is_finite() {
            return;
        }
        let mut draw = |mesh: &str, offset: Vector3D, orientation, extent: Vector3D, alpha| {
            rows.push(crate::studio_ui::ShapeView {
                guide: true,
                mesh: mesh.to_owned(),
                position: Point3D::new(
                    marker.x + marker.ox + offset.x,
                    marker.oy + offset.y,
                    marker.z + marker.oz + offset.z,
                ),
                orientation,
                extent,
                tint: Color(0xffbf55ff),
                alpha,
            });
        };
        match guide {
            Guide::Heading { length } => {
                let rotation = Quaternion3D::from_euler(Vector3D::new(0., value % 360., 0.));
                let at = |distance| rotation.rotate(Vector3D::new(0., 0., distance));
                let width = (length * 0.025).clamp(0.01, 0.25);
                draw(
                    "primitive:box",
                    at(length * 0.5),
                    rotation,
                    Vector3D::new(width, width, length),
                    0.9,
                );
                let tip = width * 1.75;
                draw(
                    "primitive:sphere",
                    at(length),
                    rotation,
                    Vector3D::new(tip, tip, tip),
                    1.,
                );
            }
            Guide::Radius { units } => {
                let r = value * units;
                if (0.000_001..=10_000.).contains(&r) {
                    draw(
                        "primitive:sphere",
                        Vector3D::new(0., 0., 0.),
                        Quaternion3D::IDENTITY,
                        Vector3D::new(r, r, r),
                        0.22,
                    );
                }
            }
            Guide::Height { units } => {
                let h = value * units;
                if (0.000_001..=10_000.).contains(&h.abs()) {
                    draw(
                        "primitive:box",
                        Vector3D::new(0., h * 0.5, 0.),
                        Quaternion3D::IDENTITY,
                        Vector3D::new(0.08, h.abs(), 0.08),
                        0.9,
                    );
                }
            }
        }
    }
    pub(super) fn show_details_window(&mut self, ui: &mut Studio) {
        if !ui.get_details_open() {
            return;
        }
        let mut list = Vec::new();
        let mut found = None;
        let query = ui.get_details_search().trim().to_lowercase();
        let mut keys = vec![];
        let current = self.selected;
        if let Some(id) = current {
            let session = self.session.as_ref();
            let scene = session.map_or(self.doc.current(), |s| &s.scene);
            let components = scene.scene.components(id);
            for name in self.inspector.registry().names() {
                let live = session.and_then(|s| s.inspect(id, name));
                let Some(data) = live.or_else(|| {
                    if session.is_some() {
                        return None;
                    }
                    self.inspector
                        .registry()
                        .inspect_fields(name, Some(components?.get(name)?), None)
                        .ok()
                }) else {
                    continue;
                };
                for (path, prop, value) in data.iter() {
                    if matches!(
                        prop.kind,
                        FieldKind::Group | FieldKind::Array(_) | FieldKind::List
                    ) {
                        continue;
                    }
                    let custom = self
                        .plugins
                        .iter()
                        .flat_map(|p| widgets(p.as_ref()))
                        .find(|e| e.component == name && e.path == path);
                    let caption = custom.map_or(prop.label, |e| e.title);
                    let identity = format!("{name}.{path}");
                    let pinned = self.prefs.favorite_fields.contains(&identity);
                    if self.details_window.only_stars && !pinned {
                        continue;
                    }
                    let text = format!("{identity} {caption}").to_lowercase();
                    if !query.split_whitespace().all(|s| text.contains(s)) {
                        continue;
                    }
                    let row = (id, name.to_string(), path.to_string());
                    let selected = Some(&row) == self.details_window.selection.as_ref();
                    if found.is_none() || selected {
                        let control = custom.map_or_else(|| widget(prop), |e| e.control);
                        let locked = prop.read_only
                            || super::nodes::locked(name, path)
                            || matches!(control, PropertyControl::Meter { .. })
                            || session.is_some_and(|s| {
                                !s.live || !s.runtime.app.paused() || !s.editable(id, name, path)
                            });
                        found = Some((
                            keys.len(),
                            control,
                            *prop,
                            caption.to_owned(),
                            value.to_owned(),
                            locked,
                            pinned,
                        ));
                    }
                    list.push(crate::studio_ui::Entry {
                        key: keys.len() as i64,
                        slot: keys.len() as i64,
                        label: format!(
                            "{}{}  ·  {}",
                            if pinned { "★ " } else { "" },
                            name,
                            caption
                        ),
                        chosen: false,
                    });
                    keys.push(row);
                }
            }
        }
        self.details_window.rows = keys;
        self.details_window.choices.clear();
        let mut choices = vec![];
        ui.set_details_active(found.is_some());
        ui.set_details_only_stars(self.details_window.only_stars);
        if let Some((i, control, prop, title, value, locked, pinned)) = found {
            list[i].chosen = true;
            let row = &self.details_window.rows[i];
            let targets = if self.session.is_some() {
                vec![row.0]
            } else {
                self.targets(row.0)
            };
            let mut mixed = false;
            let mut incomplete = false;
            let mut modified = 0;
            let mut defaults = true;
            if self.session.is_none() {
                for &id in &targets {
                    let m = self.doc.current();
                    let Some(data) =
                        m.scene
                            .components(id)
                            .and_then(|c| c.get(&row.1))
                            .and_then(|fields| {
                                self.inspector
                                    .registry()
                                    .inspect_fields(&row.1, Some(fields), None)
                                    .ok()
                            })
                    else {
                        incomplete = true;
                        continue;
                    };
                    let Some((_, field, actual)) = data.iter().find(|(k, _, _)| *k == row.2) else {
                        incomplete = true;
                        continue;
                    };
                    incomplete |= field.read_only;
                    mixed |= actual != value;
                    if let Ok(v) = baseline(self.inspector.registry(), m, id, &row.1, &row.2) {
                        modified += usize::from(v != actual);
                    } else {
                        defaults = false;
                    }
                }
            }
            let locked = locked || incomplete;
            let can_reset = defaults && modified > 0 && !locked && self.session.is_none();
            ui.set_details_resettable(can_reset);
            ui.set_details_incomplete(incomplete);
            ui.set_details_runtime(self.session.is_some());
            ui.set_details_defaults(defaults);
            ui.set_details_objects(targets.len() as i64);
            ui.set_details_overrides(modified as i64);
            ui.set_details_pasteable(
                !locked
                    && self
                        .details_window
                        .copied
                        .as_ref()
                        .is_some_and(|(component, key, _)| *component == row.1 && *key == row.2),
            );
            if self.details_window.selection.as_ref() != Some(row)
                || ui.get_details_value() != value
                || targets != self.details_window.selection_ids
                || ui.get_details_mixed() != mixed
            {
                ui.set_details_draft(if mixed { String::new() } else { value.clone() });
            }
            self.details_window.selection_ids = targets;
            ui.set_details_mixed(mixed);
            ui.set_details_value(value.clone());
            ui.set_details_field(format!("#{}    {}.{}", row.0, row.1, row.2));
            ui.set_details_caption(format!("{title}   ·   {}", prop.ty));
            self.details_window.selection = Some(row.clone());
            ui.set_details_lock(locked);
            ui.set_details_starred(pinned);
            let mut choice = |caption: &str, v: &str| {
                let slot = choices.len() as i64;
                choices.push(crate::studio_ui::Entry {
                    slot,
                    key: slot,
                    label: caption.to_string(),
                    chosen: !mixed && v == value,
                });
                self.details_window.choices.push(v.to_string());
            };
            let mut kind = 0;
            match control {
                PropertyControl::Slider { min, max, .. } | PropertyControl::Meter { min, max } => {
                    kind = if locked { 2 } else { 1 };
                    ui.set_details_min(min.into());
                    ui.set_details_max(max.into());
                    ui.set_details_step(if let PropertyControl::Slider { step, .. } = control {
                        step.into()
                    } else {
                        1
                    });
                    ui.set_details_scalar(value.parse::<f64>().unwrap_or_default());
                }
                PropertyControl::Presets(p) => {
                    for &(label, v) in p {
                        choice(label, v);
                    }
                }
                PropertyControl::Text => match prop.kind {
                    FieldKind::Toggle => {
                        choice("On", "true");
                        choice("Close", "false");
                    }
                    FieldKind::Choice(items) => {
                        for item in items {
                            choice(item.label, item.key);
                        }
                    }
                    _ => {}
                },
            }
            ui.set_details_kind(kind);
        } else {
            self.details_window.selection = None;
            ui.set_details_lock(true);
        }
        ui.set_details_choices(choices);
        ui.set_details_rows(list);
    }
    pub(super) fn detail_command(
        &mut self,
        ui: &mut Studio,
        action: &str,
        value: f64,
    ) -> io::Result<&'static str> {
        if action == "details-open" {
            ui.set_details_open(true);
            return Ok("Object properties");
        }
        if action == "details-close" {
            ui.set_details_open(false);
            return Ok("");
        }
        if !ui.get_details_open() {
            return Err(invalid("Properties window closed"));
        }
        let state = &mut self.details_window;
        match action {
            "details-filter" => return Ok("Property filter updated"),
            "details-stars" => {
                state.only_stars = !state.only_stars;
                return Ok("Favorites filter toggled");
            }
            "details-select" => {
                state.selection = Some(
                    state
                        .rows
                        .get(value as usize)
                        .cloned()
                        .ok_or_else(|| invalid("Property changed"))?,
                );
                return Ok("Property selected");
            }
            _ => {}
        }
        let (id, name, path) = state
            .selection
            .clone()
            .filter(|(id, _, _)| Some(*id) == self.selected)
            .ok_or_else(|| invalid("Current object changed"))?;
        if action == "details-copy" {
            if ui.get_details_mixed() {
                return Err(invalid("Mixed values. Select an object first"));
            }
            state.copied = Some((name, path, ui.get_details_value()));
            return Ok("Field copied, Paste into the same field of another object");
        }
        if action == "details-star" {
            let mut next = self.prefs.clone();
            let token = format!("{name}.{path}");
            if !next.favorite_fields.remove(&token) {
                next.favorite_fields.insert(token);
            }
            self.persist(next)?;
            return Ok("Favorites updated");
        }
        if !value.is_finite() || (action == "details-option" && (value < 0. || value.fract() != 0.))
        {
            return Err(invalid("Invalid property argument"));
        }
        let reset = action == "details-reset";
        let new = match action {
            "details-reset" if self.session.is_none() && ui.get_details_resettable() => {
                String::new()
            }
            "details-paste" => state
                .copied
                .as_ref()
                .filter(|(c, k, _)| c == &name && k == &path)
                .map(|(_, _, v)| v.clone())
                .ok_or_else(|| invalid("Copy the same property first"))?,
            "details-option" => state
                .choices
                .get(value as usize)
                .cloned()
                .ok_or_else(|| invalid("Preset changed"))?,
            "details-number"
                if ui.get_details_kind() == 1
                    && value.is_finite()
                    && (ui.get_details_min()..=ui.get_details_max())
                        .contains(&(value.round() as i64)) =>
            {
                format!("{value:.0}")
            }
            "details-commit"
                if state.choices.is_empty()
                    && !(ui.get_details_mixed() && ui.get_details_draft().is_empty()) =>
            {
                ui.get_details_draft()
            }
            _ => return Err(invalid("Invalid property value")),
        };
        if !reset
            && let Some(custom) = self
                .plugins
                .iter()
                .flat_map(|p| widgets(p.as_ref()))
                .find(|c| c.component == name && c.path == path)
        {
            match custom.control {
                PropertyControl::Meter { .. } => return Err(invalid("Read-only meter")),
                PropertyControl::Slider { min, max, step } => {
                    let n = new
                        .trim()
                        .parse::<i32>()
                        .map_err(|_| invalid("Enter an integer"))?;
                    if !(min..=max).contains(&n)
                        || (i64::from(n) - i64::from(min)) % i64::from(step) != 0
                    {
                        return Err(invalid("Value out of range or invalid step"));
                    }
                }
                PropertyControl::Presets(items) if !items.iter().any(|(_, v)| *v == new) => {
                    return Err(invalid("Select a registered preset"));
                }
                _ => {}
            }
        }
        if ui.get_details_lock() || super::nodes::locked(&name, &path) {
            return Err(invalid("Read-only property"));
        }
        if let Some(session) = self.session.as_mut() {
            self.inspector.select_component(&name)?;
            crate::desktop::play::edit(session, &self.inspector, id, FieldEdit::Set(&path, &new))?;
        } else {
            let ids = self.targets(id);
            self.doc.transaction(format!("Edit {name}.{path}"), |map| {
                for target in ids {
                    let fields = map
                        .scene
                        .components(target)
                        .and_then(|c| c.get(&name))
                        .ok_or_else(|| invalid("Component missing from selection"))?;
                    let data = self
                        .inspector
                        .registry()
                        .inspect_fields(&name, Some(fields), None)
                        .map_err(io::Error::other)?;
                    if !data
                        .iter()
                        .any(|(field, prop, _)| field == path && !prop.read_only)
                    {
                        return Err(invalid("Field missing or read only"));
                    }
                    let default;
                    let value = if reset {
                        default = baseline(self.inspector.registry(), map, target, &name, &path)?;
                        &default
                    } else {
                        &new
                    };
                    self.inspector.update(
                        map,
                        target,
                        &name,
                        Some(FieldEdit::Set(&path, value)),
                    )?;
                }
                self.inspector.validate(map)?;
                super::workbench::motion::validate(map, &self.assets)?;
                for extension in &self.plugins {
                    extension.validate(map)?;
                }
                Ok::<_, io::Error>(())
            })?;
        }
        Ok("Property changes applied")
    }
}

fn baseline(
    reg: &Registry,
    map: &xrack_game::map::WorldMap,
    id: u32,
    name: &str,
    key: &str,
) -> io::Result<String> {
    let defaults = map.scene.resolved_defaults(id);
    let data = reg
        .inspect_fields(name, defaults.as_ref().and_then(|c| c.get(name)), None)
        .map_err(io::Error::other)?;
    data.stored
        .get(key)
        .cloned()
        .ok_or_else(|| invalid("Field has no default"))
}
