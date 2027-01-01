//! Group the same input across receivers for the scene and Rust generators.
//! This is a build-time view of the catalog, never a runtime property index.
use super::{ItemKind, PropertyDecl};
use crate::property::PropertyId;
use std::collections::BTreeMap;

pub struct FieldGroup {
    pub owners: Vec<ItemKind>,
    pub fields: Vec<&'static PropertyDecl>,
}

// Defaults, effects and contextual reads are resolved on the actual receiver.
// Only the wire type, preparation and permissions have to be shared.
fn same_input(a: &PropertyDecl, b: &PropertyDecl) -> bool {
    a.access == b.access && a.rule == b.rule && a.plan == b.plan && a.ty() == b.ty()
}

pub fn groups() -> Vec<FieldGroup> {
    let mut named = BTreeMap::<&'static str, Vec<(&'static PropertyDecl, Vec<ItemKind>)>>::new();
    for kind in ItemKind::language_items() {
        for decl in kind.declaration().properties() {
            let entries = named.entry(decl.name).or_default();
            if let Some((_, kinds)) = entries.iter_mut().find(|(d, _)| same_input(d, decl)) {
                kinds.push(kind);
            } else {
                entries.push((decl, vec![kind]));
            }
        }
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (decl, kinds) in named.into_values().flatten() {
        groups.entry(kinds).or_default().push(decl);
    }
    groups
        .into_iter()
        .map(|(owners, fields)| FieldGroup { owners, fields })
        .collect()
}

/// Source-level names shared by the generated scene API, native widgets
/// and AOT emission. Process-local property ordinals never enter an artifact.
pub fn module_name(kind: ItemKind) -> String {
    let mut out = String::new();
    let mut previous_lower = false;
    for c in kind.name().chars() {
        if previous_lower && (c.is_ascii_uppercase() || c.is_ascii_digit()) {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
        previous_lower = c.is_ascii_lowercase();
    }
    out
}

pub fn field_name(id: PropertyId) -> String {
    id.name().replace('-', "_").to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[test]
    fn grouping_a_field_never_changes_its_type_or_access() {
        let mut covered = BTreeSet::new();
        for group in groups() {
            assert!(!group.owners.is_empty() && !group.fields.is_empty());
            for kind in group.owners {
                for &decl in &group.fields {
                    let own = kind.declaration().property(decl.name).unwrap();
                    assert!(same_input(own, decl));
                    assert!(covered.insert((kind, decl.name)));
                }
            }
        }
        for kind in ItemKind::language_items() {
            for p in kind.declaration().properties() {
                assert!(covered.remove(&(kind, p.name)));
            }
        }
        assert!(covered.is_empty());
    }
}
