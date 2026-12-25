//! Portable, reviewable tuning rows. All edits go through the same registry
//! and component validation as the Inspector. No source files are rewritten.
use super::{Editor, GameProfile, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::Path,
};
use xrack_ecs::{FieldEdit, FieldKind, Reflect};
use xrack_game::campaign::{
    catalog::{BINDING, EnemyResource},
    overrides,
};
pub(super) const MAX_ROWS: usize = 65536;
const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    level: String,
    actor: u32,
    kind: String,
    field: String,
    original: String,
    value: String,
    /// Present only for a pinned field. Compare this too when detecting stale edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inherited: Option<String>,
    #[serde(default)]
    inherit: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    version: u32,
    component: String,
    rows: Vec<Row>,
}
pub(super) fn editable(component: &str, path: &str, meta: &xrack_ecs::Property) -> bool {
    !meta.read_only
        && !crate::nodes::locked(component, path)
        && matches!(meta.kind, FieldKind::Number | FieldKind::Toggle)
}

impl Editor {
    /// One validation path for the UI and the portable JSON sheet. A failure
    /// at any row leaves the whole document and its redo history untouched.
    pub(super) fn apply_values<'a>(
        &mut self,
        component: &str,
        values: impl IntoIterator<Item = (u32, &'a str, Option<&'a str>)>,
    ) -> io::Result<bool> {
        let inspector = &self.inspector;
        self.doc.transaction("Apply balance sheet", |map| {
            for (actor, field, value) in values {
                let Some(value) = value else {
                    let mut data = map
                        .scene
                        .components(actor)
                        .cloned()
                        .ok_or_else(|| invalid("Missing binding"))?;
                    overrides::reset(&mut data, component, field)?;
                    map.set_components(actor, data)?;
                    continue;
                };
                inspector
                    .update(map, actor, component, Some(FieldEdit::Set(field, value)))
                    .map_err(|e| {
                        io::Error::other(format!("#{actor} · {component}.{field} · {e}"))
                    })?;
            }
            inspector.validate(map)?;
            crate::board::validate(map, &self.images)?;
            crate::play::validate_audio(map, &self.sounds)?;
            inspector.profile().start(map, Default::default())?;
            Ok::<_, io::Error>(())
        })
    }
    fn sheet(&self, component: &str) -> io::Result<Sheet> {
        let mut rows = Vec::new();
        for (level, (_, map)) in self.levels.catalog.names().iter().zip(self.documents()) {
            for actor in &map.objects {
                let Some(fields) = map
                    .scene
                    .components(actor.id)
                    .and_then(|c| c.get(component))
                else {
                    continue;
                };
                let binding = map
                    .scene
                    .components(actor.id)
                    .and_then(|c| c.get(BINDING))
                    .map(EnemyResource::from_fields)
                    .transpose()
                    .map_err(io::Error::other)?;
                let record = self
                    .inspector
                    .registry()
                    .inspect_fields(component, Some(fields), None)
                    .map_err(io::Error::other)?;
                for (field, meta, value) in record.iter() {
                    if !editable(component, field, meta) {
                        continue;
                    }
                    if rows.len() >= MAX_ROWS {
                        return Err(invalid("The component sheet exceeds 65536 rows"));
                    }
                    rows.push(Row {
                        level: level.clone(),
                        actor: actor.id,
                        kind: actor.kind.clone(),
                        field: field.into(),
                        inherited: binding
                            .as_ref()
                            .and_then(|b| overrides::inherited(b, component, field))
                            .map(String::from),
                        inherit: false,
                        original: value.into(),
                        value: value.into(),
                    });
                }
            }
        }
        if rows.is_empty() {
            return Err(invalid(
                "No editable numeric or toggle fields for this component",
            ));
        }
        Ok(Sheet {
            version: 1,
            component: component.to_owned(),
            rows,
        })
    }
}
/// JSON preserves full-width integers by storing displayed values as strings.
pub fn balance_sheet(project: &Path, profile: GameProfile, component: &str) -> io::Result<String> {
    let editor = Editor::project_levels(&project.canonicalize()?, profile, false)?;
    let text = serde_json::to_string_pretty(&editor.sheet(component)?)?;
    if text.len() > LIMIT {
        return Err(invalid("Balance sheet exceeds 16 MiB"));
    }
    Ok(text)
}
pub fn apply_balance_sheet(
    project: &Path,
    profile: GameProfile,
    sheet: &Path,
    export: Option<&Path>,
) -> io::Result<usize> {
    let root = project.canonicalize()?;
    let mut bytes = Vec::new();
    fs::File::open(sheet)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(invalid("Balance sheet exceeds 16 MiB"));
    }
    let patch: Sheet = serde_json::from_slice(&bytes)?;
    if patch.version != 1 || !(1..=MAX_ROWS).contains(&patch.rows.len()) {
        return Err(invalid("Invalid balance sheet version or row count"));
    }
    let mut editor = Editor::project_levels(&root, profile, false)?;
    let original = editor.sheet(&patch.component)?;
    let lookup: BTreeMap<_, _> = original
        .rows
        .iter()
        .map(|r| ((&r.level, r.actor, &r.field), r))
        .collect();
    let mut seen = BTreeSet::new();
    let mut changes = BTreeMap::<usize, Vec<&Row>>::new();
    for row in &patch.rows {
        let key = (&row.level, row.actor, &row.field);
        let before = lookup.get(&key).filter(|b| {
            b.kind == row.kind && b.original == row.original && b.inherited == row.inherited
        });
        if before.is_none() || !seen.insert(key) {
            return Err(io::Error::other(format!(
                "Missing, stale or duplicate field {} #{} {}",
                row.level, row.actor, row.field
            )));
        }
        if row.inherit && (row.inherited.is_none() || row.value != row.original) {
            return Err(invalid(
                "Restore only an overridden field, without changing its value",
            ));
        }
        if !row.inherit && row.value == row.original {
            continue;
        }
        let i = editor
            .levels
            .catalog
            .names()
            .iter()
            .position(|level| level == &row.level)
            .ok_or_else(|| invalid("Missing level"))?;
        changes.entry(i).or_default().push(row);
    }
    let count = changes.values().map(Vec::len).sum();
    for (index, rows) in changes {
        editor.switch_level(index)?;
        editor.apply_values(
            &patch.component,
            rows.into_iter().map(|r| {
                (
                    r.actor,
                    r.field.as_str(),
                    (!r.inherit).then_some(r.value.as_str()),
                )
            }),
        )?;
    }
    if let Some(dest) = export {
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .canonicalize()?;
        if parent.starts_with(&root) || dest.symlink_metadata().is_ok() {
            return Err(invalid("Use a new export path outside the source project"));
        }
        editor.export(dest)?;
    }
    Ok(count)
}
