//! A local kit.json import is a read-only module generated from validated data.
//! Only checked keys and integer fields become tokens. Strings are JSON quoted.
use serde::Deserialize;
use std::{collections::BTreeSet, fmt::Write, path::Path};
use xrack_syntax::game_catalog::{Catalog, Field, Resource, validate};

pub fn is_kit(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "kit.json")
}
#[derive(Deserialize)]
struct File {
    resources: Catalog,
}
const TYPES: &str = r#"
export struct EffectResource {duration-ms:int,power:int}
export struct AbilityResource {damage:int,cooldown-ms:int,windup-ms:int,effect:EffectResource}
export struct ItemResource {id:int,limit:int,slot:int,power:int,armor:int}
export struct LootResource {item:ItemResource,count:int}
export struct EnemyResource {health:int,ability:AbilityResource,loot:LootResource}
"#;

fn symbol(name: &str) -> Result<String, String> {
    let cleaned = name.replace("::", "__").replace('.', "_");
    if !cleaned.starts_with(|ch: char| ch.is_ascii_alphabetic())
        || !cleaned
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("Invalid resource identifier {name:?}"));
    }
    Ok(cleaned)
}
fn definition(resource: &Resource, catalog: &Catalog) -> Result<(String, String), String> {
    let value = |name: &str| definition(&catalog[name], catalog).map(|(_, v)| v);
    let (ty, fields) = match resource {
        Resource::Effect { duration, power } => (
            "EffectResource",
            format!("duration-ms:{},power:{power}", duration.0),
        ),
        Resource::Ability {
            damage,
            cooldown,
            windup,
            effect,
        } => {
            let effect = effect
                .as_deref()
                .map(value)
                .transpose()?
                .unwrap_or_else(|| "EffectResource {duration-ms:0,power:0}".into());
            (
                "AbilityResource",
                format!(
                    "damage:{damage},cooldown-ms:{},windup-ms:{},effect:{effect}",
                    cooldown.0, windup.0
                ),
            )
        }
        Resource::Item {
            id,
            limit,
            slot,
            power,
            armor,
        } => (
            "ItemResource",
            format!(
                "id:{},limit:{limit},slot:{slot},power:{power},armor:{armor}",
                id.unwrap_or(0)
            ),
        ),
        Resource::Loot { item, count } => (
            "LootResource",
            format!("item:{},count:{count}", value(item)?),
        ),
        Resource::Enemy {
            health,
            ability,
            loot,
        } => {
            let loot = loot.as_deref().map(value).transpose()?.unwrap_or_else(|| {
                "LootResource {item:ItemResource {id:0,limit:0,slot:0,power:0,armor:0},count:0}"
                    .into()
            });
            (
                "EnemyResource",
                format!("health:{health},ability:{},loot:{loot}", value(ability)?),
            )
        }
        Resource::Data { .. } => return Err("Custom data must have a named declaration".into()),
    };
    Ok((ty.into(), format!("{ty} {{ {fields} }}")))
}

pub fn source(json: &str) -> Result<String, String> {
    if json.len() > 64 * 1024 {
        return Err("kit.json exceeds 64 KiB".into());
    }
    let File { resources } =
        serde_json::from_str(json).map_err(|err| format!("Invalid kit.json: {err}"))?;
    validate(&resources).map_err(|e| e.to_string())?;
    let mut names = BTreeSet::new();
    let mut declarations = TYPES.to_owned();
    let mut out = String::from("export global GameData {\n");
    for (name, resource) in &resources {
        let field = symbol(name)?;
        if !names.insert(field.clone()) {
            return Err(format!("Duplicate resource identifier {field}"));
        }
        let (ty, value) = if let Resource::Data { fields, .. } = resource {
            let ty = format!("GameData_{}", field.replace('-', "_"));
            let mut types = vec![];
            let mut values = vec![];
            for (key, v) in fields {
                let k = symbol(key)?;
                let quoted = |s: &str| serde_json::to_string(s).map_err(|e| e.to_string());
                let (kind, literal) = match v {
                    Field::Number(n) => ("int", n.to_string()),
                    Field::Flag(v) => ("bool", v.to_string()),
                    Field::Text(s) => ("string", quoted(s)?),
                    Field::Ref(link) => ("string", quoted(&link.target)?),
                };
                types.push(format!("{k}:{kind}"));
                values.push(format!("{k}:{literal}"));
            }
            writeln!(declarations, "export struct {ty} {{ {} }}", types.join(","))
                .map_err(|e| e.to_string())?;
            (ty.clone(), format!("{ty} {{ {} }}", values.join(",")))
        } else {
            definition(resource, &resources)?
        };
        writeln!(out, "out property <{ty}> {field}: {value};").map_err(|e| e.to_string())?;
    }
    Ok(format!("{declarations}{out}}}\n"))
}
