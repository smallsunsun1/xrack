//! Build the VSIX grammar from the same public names used by completion.
//! The development copy remains valid TextMate JSON between regenerations.
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};
use xrack_syntax::{ast::Type, builtins::ItemKind};

fn alternatives(names: impl Iterator<Item = &'static str>) -> String {
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    names.dedup();
    names.join("|")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut json = include_str!("syntaxes/xrack.tmLanguage.json").to_owned();
    let grammar: serde_json::Value = serde_json::from_str(&json)?;
    let rules = grammar["repository"]["references"]["patterns"]
        .as_array()
        .ok_or("missing reference patterns")?;
    let mut updated = std::collections::BTreeSet::new();
    for rule in rules {
        let pattern = match rule["comment"].as_str() {
            Some("XRack generated items") => format!(
                r"(?<![A-Za-z_0-9.-])(?:{})(?=\s*\{{)",
                alternatives(ItemKind::language_items().map(ItemKind::name))
            ),
            Some("XRack generated types") => format!(
                "(?<![A-Za-z_0-9-])(?:{})(?![A-Za-z_0-9-])",
                alternatives(
                    Type::SOURCE_NAMES
                        .iter()
                        .copied()
                        .filter(|name| !name.starts_with('['))
                )
            ),
            _ => continue,
        };
        if !updated.insert(rule["comment"].as_str()) {
            return Err("duplicate generated grammar pattern".into());
        }
        // Preserve the formatting and key order of handwritten TextMate rules.
        let original = serde_json::to_string(rule["match"].as_str().ok_or("missing match")?)?;
        if json.matches(&original).count() != 1 {
            return Err("ambiguous generated grammar pattern".into());
        }
        json = json.replacen(&original, &serde_json::to_string(&pattern)?, 1);
    }
    if updated.len() != 2 {
        return Err("missing or duplicate generated grammar patterns".into());
    }
    if env::args().nth(1).as_deref() == Some("--update") {
        let path = PathBuf::from(env::var("BUILD_WORKSPACE_DIRECTORY")?)
            .join("crates/xrack-lsp/vscode/syntaxes/xrack.tmLanguage.json");
        fs::write(path, json)?;
    } else {
        io::stdout().write_all(json.as_bytes())?;
    }
    Ok(())
}
