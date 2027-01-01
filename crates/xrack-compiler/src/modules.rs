use crate::{CompilerError, ast};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use xrack_ir::{FrontendSession, SourceContext};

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
    let mut frontend = FrontendSession::single_use();
    let document = frontend.resolve(
        source,
        Path::new(filename),
        SourceContext::File(declared_sources),
    )?;
    Ok((
        document,
        frontend.take_dependencies().inputs.into_keys().collect(),
    ))
}

/// Share one normalized overlay between module resolution and resource reads.
pub(crate) struct PreviewSources {
    pub document: ast::Document,
    pub inputs: BTreeSet<PathBuf>,
    pub buffers: BTreeMap<PathBuf, String>,
}

impl PreviewSources {
    pub fn resolve(
        frontend: &mut FrontendSession,
        source: &str,
        filename: &str,
        buffers: BTreeMap<PathBuf, String>,
        ui_modules: Option<&Path>,
    ) -> Result<Self, CompilerError> {
        let buffers: BTreeMap<_, _> = buffers
            .into_iter()
            .map(|(p, s)| (xrack_ir::modules::normalize_source_path(&p), s))
            .collect();
        let context = SourceContext::Preview {
            buffers: buffers
                .iter()
                .map(|(p, s)| (p.clone(), s.as_str()))
                .collect(),
            ui_modules,
        };
        let document = frontend.resolve(source, Path::new(filename), context)?;
        Ok(Self {
            document,
            inputs: frontend.take_dependencies().inputs.into_keys().collect(),
            buffers,
        })
    }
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
