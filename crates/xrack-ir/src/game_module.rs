//! A local kit.json import is a read-only module generated from validated data.
//! Only checked keys and integer fields become tokens. Strings are JSON quoted.
use serde::Deserialize;
use std::{collections::BTreeSet, fmt::Write, path::Path};
use xrack_syntax::game_catalog::{Catalog, Field, Resource, ability_keys, effect_keys, validate};

pub fn is_kit(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "kit.json")
}
#[derive(Deserialize)]
struct File {
    resources: Catalog,
}
const TYPES: &str = r#"
export enum GameEffectKind { Damage, Heal, Shield, Empower }
export enum GameEffectTarget { Target, Caster }
export struct EffectResource {duration-ms:int,power:int,operation:GameEffectKind,recipient:GameEffectTarget}
export struct DeliveryResource {projectile-speed:int,radius:int,knockback-cm:int,tick-damage:int,interval-ms:int,duration-ms:int,launch-sound:int,launch-particles:int,hit-sound:int,hit-particles:int}
export struct WeaponFrameResource {frame:int,grip:point3d,tip:point3d,root-offset:vector3d}
export struct AttackResource {clip:string,socket:string,motion-root:string,fps:int,hit-frame:int,hit-end:int,radius-cm:int,stagger-ms:int,combo-open:int,combo-close:int,combo-next:string,samples:[WeaponFrameResource]}
export struct AbilityResource {attack:AttackResource,delivery:DeliveryResource,damage:int,cooldown-ms:int,windup-ms:int,recovery-ms:int,range:int,cost:int,effect:EffectResource,effects:[EffectResource]}
export struct BehaviorResource {team:int,sight:int,leash:int,speed:int,navigate:bool}
export struct ItemResource {id:int,limit:int,slot:int,power:int,armor:int}
export struct LootResource {item:ItemResource,count:int}
export struct EnemyResource {health:int,ability:AbilityResource,abilities:[AbilityResource],behavior:BehaviorResource,loot:LootResource}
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
fn attack_literal(a: Option<&xrack_syntax::game_catalog::AttackSpec>) -> Result<String, String> {
    let empty = Default::default();
    let a = a.unwrap_or(&empty);
    let quoted = |s: &str| serde_json::to_string(s).map_err(|e| e.to_string());
    let combo = a.combo.clone().unwrap_or_default();
    let samples = a
        .samples
        .iter()
        .map(|k| {
            let point = |v: [i32; 3]| {
                format!(
                    "Point3D.new({},{},{})",
                    f64::from(v[0]) / 100.,
                    f64::from(v[1]) / 100.,
                    f64::from(v[2]) / 100.
                )
            };
            format!(
                "WeaponFrameResource {{frame:{},grip:{},tip:{},root-offset:Vector3D.new({},0,{})}}",
                k.frame,
                point(k.grip),
                point(k.tip),
                f64::from(k.root[0]) / 100.,
                f64::from(k.root[1]) / 100.
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!(
        "AttackResource {{clip:{},socket:{},motion-root:{},fps:{},hit-frame:{},hit-end:{},radius-cm:{},stagger-ms:{},combo-open:{},combo-close:{},combo-next:{},samples:[{samples}]}}",
        quoted(&a.clip)?,
        quoted(&a.socket)?,
        quoted(&a.motion_root)?,
        a.fps,
        a.hit_frame,
        a.hit_end,
        a.radius_cm,
        a.stagger.0,
        combo.open,
        combo.close,
        quoted(&combo.next)?
    ))
}

fn definition(resource: &Resource, catalog: &Catalog) -> Result<(String, String), String> {
    let value = |name: &str| definition(&catalog[name], catalog).map(|(_, v)| v);
    let (ty, fields) = match resource {
        Resource::Effect {
            duration,
            power,
            operation,
            recipient,
        } => (
            "EffectResource",
            format!(
                "duration-ms:{},power:{power},operation:GameEffectKind::{operation:?},recipient:GameEffectTarget::{recipient:?}",
                duration.0
            ),
        ),
        Resource::Behavior {
            team,
            sight,
            leash,
            speed,
            navigate,
        } => (
            "BehaviorResource",
            format!("team:{team},sight:{sight},leash:{leash},speed:{speed},navigate:{navigate}"),
        ),
        Resource::Ability {
            damage,
            cooldown,
            windup,
            effect,
            effects,
            range,
            cost,
            recovery,
            delivery,
            attack,
        } => {
            let attack = attack_literal(attack.as_ref())?;
            let d = delivery.unwrap_or_default();
            let delivery = format!(
                "DeliveryResource {{projectile-speed:{},radius:{},knockback-cm:{},tick-damage:{},interval-ms:{},duration-ms:{},launch-sound:{},launch-particles:{},hit-sound:{},hit-particles:{}}}",
                d.projectile_speed,
                d.radius,
                d.knockback_cm,
                d.tick_damage,
                d.interval.0,
                d.duration.0,
                d.launch_sound,
                d.launch_particles,
                d.hit_sound,
                d.hit_particles
            );
            let list = effect_keys(effect, effects)
                .map(value)
                .collect::<Result<Vec<_>, _>>()?;
            let first=list.first().map(String::as_str).unwrap_or("EffectResource {duration-ms:0,power:0,operation:GameEffectKind::Empower,recipient:GameEffectTarget::Caster}");
            (
                "AbilityResource",
                format!(
                    "attack:{attack},delivery:{delivery},damage:{damage},cooldown-ms:{},windup-ms:{},recovery-ms:{},range:{},cost:{},effect:{first},effects:[{}]",
                    cooldown.0,
                    windup.0,
                    recovery.map_or(240, |d| d.0),
                    range.unwrap_or(20),
                    cost.unwrap_or(0),
                    list.join(",")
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
            abilities,
            behavior,
            loot,
        } => {
            let slots = ability_keys(ability, abilities)
                .map(value)
                .collect::<Result<Vec<_>, _>>()?;
            let primary = slots.first().ok_or("Enemy requires an ability")?;
            let behavior = behavior
                .as_deref()
                .map(value)
                .transpose()?
                .unwrap_or_else(|| {
                    "BehaviorResource {team:0,sight:0,leash:0,speed:0,navigate:false}".into()
                });
            let loot = loot.as_deref().map(value).transpose()?.unwrap_or_else(|| {
                "LootResource {item:ItemResource {id:0,limit:0,slot:0,power:0,armor:0},count:0}"
                    .into()
            });
            (
                "EnemyResource",
                format!(
                    "health:{health},ability:{primary},abilities:[{}],behavior:{behavior},loot:{loot}",
                    slots.join(",")
                ),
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
