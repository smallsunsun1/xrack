//! Intrinsic names shared by tools. Per-kind descriptors live in builtin_schema.
pub fn builtin_property_names() -> impl Iterator<Item = &'static str> {
    xrack_syntax::property::PropertyId::public().map(xrack_syntax::property::PropertyId::name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::builtin_property_info;
    use std::collections::BTreeSet;
    use xrack_syntax::builtins::ItemKind;

    #[test]
    fn catalog_covers_the_compilers_builtin_property_spellings() {
        // Include every module so moving a property to a new file preserves coverage.
        let directory =
            std::env::var_os("XRACK_SEMANTIC_DIR").unwrap_or_else(|| "src/semantic".into());
        let mut source = String::from(include_str!("semantic.rs"));
        source.push_str(include_str!("../../xrack-syntax/src/builtins.rs"));
        let mut directories = vec![std::path::PathBuf::from(directory)];
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    directories.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    source.push('\n');
                    source.push_str(&std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let candidates: BTreeSet<_> = source
            .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
            .filter(|name| name.starts_with(|c: char| c.is_ascii_lowercase()))
            .collect();
        let mut expected: BTreeSet<_> = candidates
            .into_iter()
            .filter(|name| {
                ItemKind::language_items()
                    .any(|kind| builtin_property_info(kind.name(), name).is_some())
            })
            .collect();
        for kind in ItemKind::language_items() {
            expected.extend(kind.declaration().properties.iter().map(|p| p.name));
        }
        let catalog: BTreeSet<_> = builtin_property_names().collect();
        let missing: Vec<_> = expected.difference(&catalog).copied().collect();
        let obsolete: Vec<_> = catalog.difference(&expected).copied().collect();
        assert!(
            missing.is_empty() && obsolete.is_empty(),
            "missing: {}; obsolete: {}",
            missing.join(" "),
            obsolete.join(" "),
        );
    }
}
