//! Present existing XRack actor properties and prepare ordinary source edits.
use super::{Projection, Studio, host, invalid, ports};
use crate::{play::Session, studio_ui::XrField};
use std::io;
use xrack_ecs::ScalarType;

const KINDS: [ScalarType; 5] = [
    ScalarType::Int,
    ScalarType::Float,
    ScalarType::Bool,
    ScalarType::Text,
    ScalarType::Vector3D,
];
const ACCESS: [&str; 4] = ["private", "in", "in-out", "out"];

pub(super) fn rows(
    doc: &Projection,
    query: &str,
    id: u32,
    map: &xrack_game::map::WorldMap,
    session: Option<&Session>,
) -> Vec<XrField> {
    let inputs = crate::play::read::<host::ActorInputs>(map, id, "ActorInputs");
    let mut rows = Vec::new();
    for (name, variable) in &doc.variables {
        let kind = ports::spelling(variable.kind);
        let caption = format!("{} property <{}>", variable.visibility, kind);
        if !format!("{name} {caption}").to_lowercase().contains(query) {
            continue;
        }
        let value = session
            .and_then(|s| {
                s.actors
                    .display_property(&s.runtime.app.world, s.entity(id)?, name)
            })
            .or_else(|| {
                inputs
                    .as_ref()?
                    .values
                    .iter()
                    .find(|input| input.name == *name)
                    .map(|input| input.value.clone())
            })
            .unwrap_or_else(|| variable.initial.clone());
        rows.push(XrField {
            slot: rows.len() as i64,
            owner: "root".into(),
            path: name.clone(),
            kind: kind.into(),
            caption,
            value,
            writable: variable.writable(),
            watching: false,
        });
    }
    rows
}

pub(super) fn selected(ui: &Studio, doc: &Projection, index: usize) -> io::Result<String> {
    let rows = ui.get_xr_fields();
    let row = rows
        .get(index)
        .filter(|row| {
            ui.get_xr_palette()
                && ui.get_xr_mode() == 6
                && row.owner == "root"
                && doc
                    .variables
                    .get(&row.path)
                    .is_some_and(|v| ports::spelling(v.kind) == row.kind)
        })
        .ok_or_else(|| invalid("Reselect an actor property"))?;
    Ok(row.path.clone())
}

pub(super) fn edit(ui: &mut Studio, doc: &Projection, index: usize) -> io::Result<()> {
    let name = selected(ui, doc, index)?;
    let v = &doc.variables[&name];
    let kind = KINDS
        .iter()
        .position(|&kind| kind == v.kind)
        .ok_or_else(|| invalid("Unknown property type"))?;
    let access = ACCESS
        .iter()
        .position(|&visibility| visibility == v.visibility)
        .ok_or_else(|| invalid("Unknown property visibility"))?;
    ui.set_xr_variable_name(name);
    ui.set_xr_variable_type(kind as i64);
    ui.set_xr_variable_access(access as i64);
    ui.set_xr_variable_value(v.initial.clone());
    Ok(())
}
pub(super) fn save(ui: &Studio, doc: &Projection) -> io::Result<String> {
    let kind = KINDS
        .get(ui.get_xr_variable_type() as usize)
        .ok_or_else(|| invalid("Select a property type"))?;
    let visibility = ACCESS
        .get(ui.get_xr_variable_access() as usize)
        .ok_or_else(|| invalid("Select a property visibility"))?;
    doc.set_variable(
        ui.get_xr_variable_name().trim(),
        *kind,
        visibility,
        ui.get_xr_variable_value().trim(),
    )
}
