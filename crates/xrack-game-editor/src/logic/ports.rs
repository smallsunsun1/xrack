//! Mirror declared XRack callback and signal signatures in the Rust registry.
//! Source cannot supply a function address or look up arbitrary world data.
#[cfg(not(target_arch = "wasm32"))]
use super::invalid;
#[cfg(not(target_arch = "wasm32"))]
use super::source::Projection;
use std::{collections::BTreeMap, io};
use xrack_ecs::{Callable, Registry, Scalar, ScalarType};
use xrack_game::map::WorldMap;
#[cfg(not(target_arch = "wasm32"))]
use xrack_parser::ast::{Callback, Type};
use xrack_runtime::Value;

#[cfg(not(target_arch = "wasm32"))]
pub fn kind(ty: &Type) -> Option<ScalarType> {
    match ty {
        Type::Record(name) if name.as_ref() == "EntityRef" => Some(ScalarType::EntityRef),
        Type::Int => Some(ScalarType::Int),
        Type::Bool => Some(ScalarType::Bool),
        Type::Float => Some(ScalarType::Float),
        Type::Vector3D => Some(ScalarType::Vector3D),
        Type::String => Some(ScalarType::Text),
        _ => None,
    }
}
pub fn spelling(k: ScalarType) -> &'static str {
    match k {
        ScalarType::EntityRef => "EntityRef",
        ScalarType::Int => "int",
        ScalarType::Float => "float",
        ScalarType::Vector3D => "vector3d",
        ScalarType::Bool => "bool",
        ScalarType::Text => "string",
    }
}
pub fn default(k: ScalarType) -> &'static str {
    match k {
        ScalarType::EntityRef => "EntityRef { id: 0 }",
        ScalarType::Int => "1",
        ScalarType::Float => "1.0",
        ScalarType::Vector3D => "Vector3D.new(0.0, 0.0, 0.0)",
        ScalarType::Bool => "true",
        ScalarType::Text => "\"\"",
    }
}
pub fn entity_value(id: i64) -> Value {
    Value::Record(xrack_runtime::RecordValue::new(
        "EntityRef",
        [("id".into(), Value::Int(id))].into(),
    ))
}
pub fn entity_id(record: &xrack_runtime::RecordValue) -> Option<i64> {
    if record.name() != "EntityRef" || record.fields().len() != 1 {
        return None;
    }
    match record.field("id")? {
        Value::Int(id) if u32::try_from(*id).is_ok() => Some(*id),
        _ => None,
    }
}
pub fn from_host(s: Scalar) -> Value {
    match s {
        Scalar::EntityRef(v) => entity_value(i64::from(v.id().unwrap_or_default())),
        Scalar::Int(x) => Value::Int(x),
        Scalar::Text(s) => Value::String(s),
        Scalar::Float(x) => Value::Float(x),
        Scalar::Bool(x) => Value::Bool(x),
        Scalar::Vector3D([x, y, z]) => Value::Vector3D(xrack_runtime::Vector3D::new(x, y, z)),
    }
}
pub fn to_host(v: &Value) -> Result<Scalar, String> {
    match v {
        Value::Record(r) => entity_id(r)
            .map(|id| Scalar::EntityRef(xrack_ecs::EntityRef::new(id as u32)))
            .ok_or_else(|| "Invalid EntityRef".to_string()),
        Value::Int(x) => Ok(Scalar::Int(*x)),
        Value::String(s) if Scalar::valid_text(s) => Ok(Scalar::Text(s.clone())),
        Value::Float(x) if x.is_finite() => Ok(Scalar::Float(*x)),
        Value::Bool(x) => Ok(Scalar::Bool(*x)),
        Value::Vector3D(v) if [v.x, v.y, v.z].into_iter().all(f64::is_finite) => {
            Ok(Scalar::Vector3D([v.x, v.y, v.z]))
        }
        _ => Err("Expected an integer, finite float, vector3d, boolean or short string".into()),
    }
}
pub(super) fn identifier(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
pub fn available(s: &str) -> bool {
    identifier(s)
        && !matches!(
            s,
            "pose"
                | "drive"
                | "tick"
                | "tilt"
                | "linked-read-int"
                | "linked-read-float"
                | "linked-read-bool"
                | "read-int"
                | "read-bool"
                | "read-float"
                | "write-int"
                | "write-bool"
                | "write-float"
        )
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub event: bool,
    pub pure: bool,
    pub parameters: Vec<(String, ScalarType)>,
    pub result: Option<ScalarType>,
}
// Events also have a two-field manual trigger in the debugger.
fn argument_limit(event: bool) -> usize {
    if event { 2 } else { 4 }
}

impl Port {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn parse(cb: &Callback) -> io::Result<Self> {
        let bad = || {
            io::Error::other(format!(
                "L{} · {} Use up to {} typed parameters and an optional return value",
                cb.span.line,
                cb.name,
                argument_limit(cb.signal)
            ))
        };
        let pure = cb.method && cb.pure && cb.private && cb.return_type.is_some() && !cb.signal;
        if !available(&cb.name)
            || cb.parameters.len() > argument_limit(cb.signal)
            || (!pure && (cb.private || cb.pure || cb.method))
            || cb.alias.is_some()
            || cb.observation.is_some()
            || (cb.signal && cb.return_type.is_some())
        {
            return Err(bad());
        }
        let parameters = cb
            .parameters
            .iter()
            .map(|p| Ok((p.name.clone(), kind(&p.ty).ok_or_else(bad)?)))
            .collect::<io::Result<_>>()?;
        let result = cb
            .return_type
            .as_ref()
            .map(|ty| kind(ty).ok_or_else(bad))
            .transpose()?;
        Ok(Self {
            name: cb.name.clone(),
            event: cb.signal,
            pure,
            parameters,
            result,
        })
    }
    pub fn of(c: &Callable) -> Self {
        Self {
            name: c.name().into(),
            event: c.is_event(),
            pure: false,
            parameters: c
                .parameters()
                .iter()
                .map(|p| (p.name.clone(), p.ty))
                .collect(),
            result: c.result(),
        }
    }
    pub fn signature(&self) -> String {
        let params = self
            .parameters
            .iter()
            .map(|(p, t)| format!("{p}: {}", spelling(*t)))
            .collect::<Vec<_>>()
            .join(", ");
        let returns = self
            .result
            .map_or_else(String::new, |t| format!(" -> {}", spelling(t)));
        format!("{}({params}){returns}", self.name)
    }
    pub fn example(&self) -> String {
        self.parameters
            .iter()
            .map(|(name, ty)| {
                if name == "percent" && *ty == ScalarType::Int {
                    "100"
                } else {
                    default(*ty)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn arguments(&self, text: [String; 2]) -> io::Result<Vec<Value>> {
        if self.parameters.len() > text.len() {
            return Err(io::Error::other("Not enough event arguments"));
        }
        self.parameters
            .iter()
            .zip(text)
            .map(|((name, ty), s)| {
                let s = s.trim();
                match ty {
                    ScalarType::EntityRef => s
                        .trim()
                        .parse()
                        .ok()
                        .map(|id| from_host(Scalar::EntityRef(xrack_ecs::EntityRef::new(id)))),
                    ScalarType::Int => s.parse().ok().map(Value::Int),
                    ScalarType::Text => crate::ipc::objects::text_argument(s).map(Value::String),
                    ScalarType::Float => s
                        .parse::<f64>()
                        .ok()
                        .filter(|x| x.is_finite())
                        .map(Value::Float),
                    ScalarType::Bool => s.parse().ok().map(Value::Bool),
                    ScalarType::Vector3D => {
                        use crate::ipc::objects::{Kind, Value as Wire};
                        let text = s
                            .strip_prefix("Vector3D.new(")
                            .and_then(|v| v.strip_suffix(')'))
                            .unwrap_or(s);
                        match Wire::parse(Kind::Vector3D, text) {
                            Some(Wire::Vector3D(v)) => Some(from_host(Scalar::Vector3D(v))),
                            _ => None,
                        }
                    }
                }
                .ok_or_else(|| {
                    io::Error::other(format!("{name} Requires {} preview value", spelling(*ty)))
                })
            })
            .collect()
    }
}

/// A normal XRack callback/signal alias. Only a *reflected entity field*
/// can route it. Never store an entity number in the source or a compiled binding.
#[derive(Clone)]
pub struct Endpoint {
    pub native: Callable,
    pub port: Port,
    pub via: Option<(String, String)>,
}
impl Endpoint {
    fn new(native: &Callable, via: Option<(String, String)>) -> Self {
        let mut port = Port::of(native);
        if let Some((component, path)) = &via {
            port.name = format!(
                "via-{}-{path}-{}",
                component.to_ascii_lowercase(),
                native.name()
            );
        }
        Self {
            native: native.clone(),
            port,
            via,
        }
    }
    pub fn resolve(reg: &Registry, port: &Port) -> io::Result<Self> {
        let bad = || {
            io::Error::other(format!(
                "Interface missing or signature mismatch {}",
                port.name
            ))
        };
        let mut parts = port
            .name
            .strip_prefix("via-")
            .unwrap_or_default()
            .splitn(3, '-');
        let (name, via) = if reg.callable(&port.name).is_some() {
            (port.name.as_str(), None)
        } else if let (Some(c), Some(p), Some(n)) = (parts.next(), parts.next(), parts.next()) {
            let mut owners = reg.names().filter(|name| name.eq_ignore_ascii_case(c));
            let owner = owners.next().ok_or_else(bad)?;
            if owners.next().is_some() || !identifier(p) {
                return Err(bad());
            }
            (n, Some((owner.to_string(), p.to_string())))
        } else {
            return Err(bad());
        };
        let endpoint = Self::new(reg.callable(name).ok_or_else(bad)?, via);
        if endpoint.port != *port {
            return Err(bad());
        }
        Ok(endpoint)
    }
    pub fn owner(&self) -> String {
        let owner = self.native.owner();
        self.via
            .as_ref()
            .map_or_else(|| owner.to_owned(), |(c, p)| format!("{c}.{p} → {owner}"))
    }
    pub fn target(&self, reg: &Registry, map: &WorldMap, id: u32) -> io::Result<u32> {
        let target = if let Some((c, path)) = &self.via {
            let fields = map
                .scene
                .components(id)
                .and_then(|m| m.get(c))
                .ok_or_else(|| io::Error::other(format!("#{id} Missing component {c}")))?;
            let record = reg
                .inspect_fields(c, Some(fields), None)
                .map_err(io::Error::other)?;
            reference(&record, c, path)?
        } else {
            id
        };
        if !map
            .scene
            .components(target)
            .is_some_and(|m| m.contains_key(self.native.owner()))
        {
            return Err(io::Error::other(format!(
                "#{target} Missing component {}",
                self.native.owner()
            )));
        }
        Ok(target)
    }
}

pub fn reference(record: &xrack_ecs::Inspection, c: &str, path: &str) -> io::Result<u32> {
    record
        .iter()
        .find(|(p, t, _)| *p == path && t.kind == xrack_ecs::FieldKind::Entity)
        .and_then(|(_, _, s)| s.parse().ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| io::Error::other(format!("Linked fields {c}.{path} No valid target")))
}

pub fn attached(reg: &Registry, map: &WorldMap, id: u32) -> impl Iterator<Item = Endpoint> {
    let mut list = Vec::new();
    let mut add = |target, via: Option<(String, String)>| {
        for native in reg.callables().filter(|c| {
            available(c.name())
                && c.parameters().len() <= argument_limit(c.is_event())
                && c.parameters().iter().all(|p| identifier(&p.name))
                && map
                    .scene
                    .components(target)
                    .is_some_and(|m| m.contains_key(c.owner()))
        }) {
            let item = Endpoint::new(native, via.clone());
            if available(&item.port.name)
                && (via.is_none() || reg.callable(&item.port.name).is_none())
            {
                list.push(item);
            }
        }
    };
    add(id, None);
    for (c, fields) in map.scene.components(id).into_iter().flatten() {
        if !identifier(c)
            || c.contains('-')
            || reg
                .names()
                .filter(|name| name.eq_ignore_ascii_case(c))
                .count()
                != 1
        {
            continue;
        }
        let Ok(record) = reg.inspect_fields(c, Some(fields), None) else {
            continue;
        };
        for (path, meta, value) in record.iter() {
            if meta.kind == xrack_ecs::FieldKind::Entity
                && identifier(path)
                && !path.contains('-')
                && let Ok(target) = value.parse::<u32>()
                && target > 0
            {
                add(target, Some((c.clone(), path.to_owned())));
            }
        }
    }
    list.into_iter()
}
#[cfg(not(target_arch = "wasm32"))]
pub fn validate(doc: &Projection, reg: &Registry, map: &WorldMap, id: u32) -> io::Result<()> {
    for port in doc.ports.values().filter(|p| !p.pure) {
        Endpoint::resolve(reg, port)?.target(reg, map, id)?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Projection {
    pub fn event(&self, selected: usize) -> Option<&Port> {
        self.nodes
            .get(..=selected)?
            .iter()
            .rev()
            .find(|n| n.parent.is_none())
            .and_then(|n| n.port.as_ref())
            .and_then(|name| self.ports.get(name))
    }
    pub fn subscribe(&self, port: &Port) -> io::Result<String> {
        if self.ports.contains_key(&port.name) {
            return Err(invalid("Already subscribed"));
        }
        let args = port
            .parameters
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut text = self.text.clone();
        text.insert_str(
            self.end,
            &format!(
                "\n    signal {};\n    on root.{}({args}) => {{\n    }}\n",
                port.signature(),
                port.name
            ),
        );
        Ok(text)
    }
    pub fn call(&self, key: usize, pin: usize, port: &Port) -> io::Result<String> {
        let mut statement = String::new();
        if port.result.is_some() {
            statement = format!("let {} = ", self.local()?);
        }
        statement.push_str(&format!("root.{}({});", port.name, port.example()));
        let mut text = self.add(key, pin, &statement)?;
        if !self.ports.contains_key(&port.name) {
            text.insert_str(
                self.header,
                &format!("\n    callback {};", port.signature()),
            );
        }
        Ok(text)
    }
}
pub type Ports = BTreeMap<String, Port>;
