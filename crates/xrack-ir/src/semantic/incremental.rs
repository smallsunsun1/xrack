//! Keep only fully checked, owned component bodies. Names and callback
//! resolution are always rebuilt. No borrowed scope escapes a document.
use super::*;
use crate::slots::PlacedComponent;

#[derive(Default)]
pub struct AnalysisCache {
    files: Vec<String>,
    records: Vec<ast::RecordDef>,
    components: BTreeMap<String, (PlacedComponent, Vec<LoweredMember>)>,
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
            if self.components[name].0.component.global != current.component.global {
                return BTreeSet::new();
            }
            if self.components[name].0 != *current {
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

    pub(super) fn get(&self, name: &str) -> Vec<LoweredMember> {
        self.components[name].1.clone()
    }

    pub(super) fn publish(
        &mut self,
        doc: &ast::Document,
        placed: &[PlacedComponent],
        validated: &[(&ast::Component, Vec<LoweredMember>)],
        reused: BTreeSet<String>,
    ) {
        let mut previous = std::mem::take(&mut self.components);
        self.components = placed
            .iter()
            .zip(validated)
            .map(|(p, (c, members))| {
                debug_assert_eq!(p.component.name, c.name);
                let value = if reused.contains(&c.name) {
                    previous.remove(&c.name)
                } else {
                    None
                };
                (
                    c.name.clone(),
                    value.unwrap_or_else(|| (p.clone(), members.clone())),
                )
            })
            .collect();
        self.reused = reused;
        self.files.clone_from(&doc.source_files);
        self.records.clone_from(&doc.records);
    }
}
