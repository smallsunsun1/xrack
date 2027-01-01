//! Keep only fully checked, owned component bodies. Names and callback
//! resolution are always rebuilt. No borrowed scope escapes a document.
use super::*;
use crate::slots::PlacedComponent;

use std::sync::Arc;

/// The concrete declaration after inheritance and slot placement travels with
/// its checked body. Reusing one without the other can invalidate source spans.
#[derive(Clone)]
pub struct CheckedComponent(Arc<Body>);

#[derive(Clone)]
struct Body {
    syntax: PlacedComponent,
    members: Vec<LoweredMember>,
}

impl CheckedComponent {
    pub(super) fn new(syntax: PlacedComponent, members: Vec<LoweredMember>) -> Self {
        Self(Arc::new(Body { syntax, members }))
    }

    pub fn syntax(&self) -> &ast::Component {
        &self.0.syntax.component
    }

    pub fn members(&self) -> &[LoweredMember] {
        &self.0.members
    }

    /// Backend artifacts are reusable only for the exact body that produced
    /// them. Two independent sessions may have the same path and symbol.
    pub fn same_analysis(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(super) fn into_parts(self) -> (ast::Component, Vec<LoweredMember>) {
        let body = Arc::unwrap_or_clone(self.0);
        (body.syntax.component, body.members)
    }
}

#[derive(Default)]
pub(crate) struct AnalysisCache {
    files: Vec<String>,
    records: Vec<ast::RecordDef>,
    components: BTreeMap<String, CheckedComponent>,
    reused: BTreeSet<String>,
}

impl AnalysisCache {
    pub fn reused(&self) -> &BTreeSet<String> {
        &self.reused
    }

    pub(super) fn candidates(
        &self,
        doc: &ast::Document,
        placed: &[PlacedComponent],
        scopes: &BTreeMap<&str, Scope<'_>>,
    ) -> BTreeSet<String> {
        if self.records != doc.records
            || self.files != doc.source_files
            || self.components.len() != placed.len()
            || scopes
                .keys()
                .any(|name| !self.components.contains_key(*name))
        {
            return BTreeSet::new();
        }
        let mut invalid = BTreeSet::new();
        let mut dynamic = BTreeSet::new();
        let mut users = BTreeMap::<&str, Vec<&str>>::new();
        for current in placed {
            let name = current.component.name.as_str();
            // Include source positions, placed slot callers and lexical names.
            // Serialized ASTs omit these and cannot serve as cache keys.
            if self.components[name].syntax().global != current.component.global {
                return BTreeSet::new();
            }
            if self.components[name].0.syntax != *current {
                invalid.insert(name);
            }
            for owner in scopes[name].owners.values() {
                // A dynamic mount may name any type. Depend on the entire
                // document here, but preserve unrelated static subtrees.
                if matches!(
                    owner.kind.as_str(),
                    "DynamicContainer" | "Loader3D" | "Repeater3D"
                ) {
                    dynamic.insert(name);
                }
                for kind in [
                    Some(owner.kind.as_str()),
                    owner.placement.and_then(|p| p.source_component.as_deref()),
                ]
                .into_iter()
                .flatten()
                {
                    if scopes.contains_key(kind) {
                        users.entry(kind).or_default().push(name);
                    }
                }
            }
        }
        if !invalid.is_empty() {
            invalid.extend(dynamic);
        }
        // A child implementation can affect semantic constraints in a parent
        // even when its Rust interface is unchanged (e.g. two-way bindings).
        let mut valid: BTreeSet<_> = scopes.keys().copied().collect();
        while let Some(name) = invalid.pop_first() {
            if valid.remove(name)
                && let Some(parents) = users.remove(name)
            {
                invalid.extend(parents);
            }
        }
        valid.into_iter().map(str::to_owned).collect()
    }

    pub(super) fn get(&self, name: &str) -> Option<CheckedComponent> {
        self.components.get(name).cloned()
    }

    pub(crate) fn reset_reuse(&mut self) {
        self.reused.clear();
    }

    pub(super) fn publish(
        &mut self,
        doc: &ast::Document,
        validated: &[CheckedComponent],
        reused: BTreeSet<String>,
    ) {
        self.components = validated
            .iter()
            .map(|item| (item.syntax().name.clone(), item.clone()))
            .collect();
        self.reused = reused;
        if self.files != doc.source_files {
            self.files.clone_from(&doc.source_files);
        }
        if self.records != doc.records {
            self.records.clone_from(&doc.records);
        }
    }
}
