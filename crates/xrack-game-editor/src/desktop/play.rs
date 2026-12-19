//! Studio-specific picking, document staging and live inspector edits.
use super::{invalid, logic::host::live::Plan};
pub use crate::play::*;
use std::io;
use xrack_ecs::FieldEdit;
use xrack_game::map::WorldMap;
pub fn pick(
    map: &WorldMap,
    region: super::district::Region,
    hidden: &std::collections::BTreeSet<u32>,
    at: [f64; 2],
    camera: xrack_game::view::OrbitRig,
) -> io::Result<u32> {
    map.objects
        .iter()
        .filter(|p| region.contains(p.at) && !hidden.contains(&p.id))
        .filter_map(|p| {
            let [x, y, z] = position(map, p);
            let depth = camera.depth([x, y, z]);
            if !(0.01..=1000.).contains(&depth) {
                return None;
            }
            let k = camera.scale_at([x, y, z]);
            let scale = f64::from(appearance(map, p.id).scale) * 0.01;
            let [sx, sy] = camera.project([x, y + 0.4 * scale, z]);
            let dy = if matches!(p.kind.as_str(), "oak" | "wood" | "camp") {
                at[1].clamp(sy - 0.76 * k * scale, sy) - at[1]
            } else {
                sy - at[1]
            };
            let d = (sx - at[0]).hypot(dy);
            (d < (0.92 * k * scale.clamp(0.7, 2.5)).max(9.)).then_some((p.id, d, depth))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
        .map(|r| r.0)
        .ok_or_else(|| invalid("Select the model center"))
}
pub fn partition_preview(map: &WorldMap, reg: &GameProfile, plan: Plan) -> io::Result<Session> {
    let folder = std::sync::Arc::new(tempfile::tempdir()?);
    let packed = super::project::stream_map(map, reg, &folder.path().join("preview.tmj"))?;
    let mut session = reg.start(&packed, plan)?;
    session.preview_dir = Some(folder);
    Ok(session)
}
pub fn edit(
    session: &mut Session,
    inspector: &super::inspector::Inspector,
    id: u32,
    edit: FieldEdit<'_>,
) -> io::Result<()> {
    if !session.live || !session.runtime.app.paused() {
        return Err(invalid("Pause and enable live debug"));
    }
    let e = session
        .entity(id)
        .ok_or_else(|| invalid("Object not found"))?;
    let name = inspector.name();
    let path = match edit {
        FieldEdit::Set(k, _) | FieldEdit::Adjust(k, _) | FieldEdit::List(k, _) => k,
    };
    if !session.editable(id, name, path) {
        return Err(invalid("Stop play to edit this field"));
    }
    let mut draft = session.scene.clone();
    let before = inspector
        .registry()
        .capture_checked(&session.runtime.app.world, e)
        .map_err(io::Error::other)?;
    if !before.contains_key(name) {
        return Err(invalid("Attach the component to the draft"));
    }
    draft.set_components(id, before)?;
    inspector.update(&mut draft, id, name, Some(edit))?;
    draft.validate_references(inspector.registry())?;
    inspector.validate(&draft)?;
    let value = draft
        .scene
        .components(id)
        .and_then(|d| d.get(name))
        .and_then(|f| f.get(path))
        .ok_or_else(|| invalid("Field not found"))?;
    session
        .runtime_registry
        .write(&mut session.runtime.app.world, e, name, path, value)
        .map_err(io::Error::other)?;
    session.scene = draft;
    Ok(())
}
