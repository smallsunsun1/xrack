use crate::{CompilerError, ast, parse};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use xrack_ir::modules::{ModuleError, resolve_document, resolve_document_with_ui_modules};

pub fn parse_document(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
) -> Result<ast::Document, CompilerError> {
    parse_document_with_inputs(source, filename, declared_sources).map(|(document, _)| document)
}

pub(crate) fn parse_document_with_inputs(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
) -> Result<(ast::Document, BTreeSet<PathBuf>), CompilerError> {
    parse_document_with_overrides(source, filename, declared_sources, &BTreeMap::new(), None)
}

pub(crate) fn parse_document_with_overrides(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
    buffers: &BTreeMap<PathBuf, String>,
    ui_modules: Option<&Path>,
) -> Result<(ast::Document, BTreeSet<PathBuf>), CompilerError> {
    let file = Path::new(filename);
    let entry = parse(source).map_err(|errors| ModuleError::syntax(file, errors))?;
    let buffers = buffers
        .iter()
        .map(|(file, text)| (file.clone(), text.as_str()))
        .collect();
    let mut inputs = BTreeMap::new();
    let document = if let Some(ui_modules) = ui_modules.filter(|_| declared_sources.is_none()) {
        resolve_document_with_ui_modules(entry, file, &buffers, &mut inputs, ui_modules)
    } else {
        resolve_document(entry, file, declared_sources, &buffers, &mut inputs, None)
    }?;
    Ok((document, inputs.into_keys().collect()))
}

/// Select a public Rust entry before lowering. Keep shared records, catalogs
/// and globals. Component inheritance, nested delegates and slot fills all
/// contribute dependencies of the selected root.
#[doc(hidden)]
pub fn select_component(document: &mut ast::Document, name: &str) -> Result<(), CompilerError> {
    select_components(document, &[name])
}

/// Keep the union of the selected roots and their dependencies in declaration
/// order. Global state and shared records retain the document's normal scope.
pub fn select_components(
    document: &mut ast::Document,
    names: &[impl AsRef<str>],
) -> Result<(), CompilerError> {
    fn children<'a>(members: &'a [ast::Member], pending: &mut Vec<&'a str>) {
        for member in members {
            match member {
                ast::Member::Element(e) => {
                    pending.push(&e.ty);
                    children(&e.members, pending);
                }
                ast::Member::SlotFill { members, .. } => children(members, pending),
                _ => {}
            }
        }
    }
    let mut by_name = BTreeMap::new();
    let mut pending = vec![];
    for item in &document.components {
        if by_name.insert(item.name.as_str(), item).is_some() {
            return Err(CompilerError::Resources(format!(
                "duplicate component {}",
                item.name
            )));
        }
        if item.global {
            pending.push(item.name.as_str());
        }
    }
    if names.is_empty() {
        return Err(CompilerError::Resources("empty component selection".into()));
    }
    for name in names {
        let name = name.as_ref();
        let entry = by_name
            .get(name)
            .filter(|c| c.exported && !c.global)
            .ok_or_else(|| {
                CompilerError::Resources(format!("no exported component named {name:?}"))
            })?;
        pending.push(&entry.name);
    }
    let mut selected = std::collections::BTreeSet::new();
    while let Some(key) = pending.pop() {
        if let Some(item) = by_name.get(key)
            && selected.insert(item.name.clone())
        {
            pending.push(&item.base);
            children(&item.members, &mut pending);
        }
    }
    document
        .components
        .retain(|item| selected.contains(&item.name));
    Ok(())
}
