//! Field nodes are ordinary typed XRack callbacks and signals. Only literal
//! paths on the actor or one declared EntityRef may cross the boundary.
#[cfg(target_arch = "wasm32")]
use super::host::portable::Instance;
use crate::{invalid, play};
use std::{cell::RefCell, collections::BTreeSet, io, rc::Rc};
use xrack_ecs::{Entity, FieldEdit, FieldKind, Property, Registry, World};
use xrack_game::map::WorldMap;
#[cfg(not(target_arch = "wasm32"))]
use xrack_interpreter::Instance;
#[cfg(not(target_arch = "wasm32"))]
use xrack_parser::ast::{Call, Callback, Expr, ExprKind, Type};
use xrack_runtime::{Connection, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Int,
    Float,
    Bool,
}
impl Kind {
    fn of(prop: &Property) -> Option<Self> {
        match (prop.kind, prop.ty) {
            (FieldKind::Toggle, _) => Some(Self::Bool),
            (FieldKind::Number, "f32" | "f64") => Some(Self::Float),
            (FieldKind::Number, _) => Some(Self::Int),
            _ => None,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn ty(self) -> Type {
        match self {
            Self::Int => Type::Int,
            Self::Bool => Type::Bool,
            Self::Float => Type::Float,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Bool => "bool",
            Self::Float => "float",
        }
    }
    fn decode(self, text: &str) -> io::Result<Value> {
        let value = match self {
            Self::Int => text.parse().ok().map(Value::Int),
            Self::Bool => text.parse().ok().map(Value::Bool),
            Self::Float => text
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map(Value::Float),
        };
        value.ok_or_else(|| invalid("Field value exceeds XRack Scalar range"))
    }
    fn channel(self, write: bool) -> String {
        format!("{}-{}", if write { "write" } else { "read" }, self.name())
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn from_channel(name: &str, write: bool) -> Option<Self> {
        [Self::Int, Self::Float, Self::Bool]
            .into_iter()
            .find(|k| k.channel(write) == name)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn valid_declaration(cb: &Callback) -> bool {
    let linked = cb.name.starts_with("linked-");
    if linked && cb.signal {
        return false;
    }
    let Some(kind) = Kind::from_channel(
        cb.name.strip_prefix("linked-").unwrap_or(&cb.name),
        cb.signal,
    ) else {
        return false;
    };
    !cb.method
        && !cb.private
        && cb.alias.is_none()
        && !cb.pure
        && cb.observation.is_none()
        && cb.parameters.len()
            == if cb.signal {
                3
            } else if linked {
                4
            } else {
                2
            }
        && cb.parameters[..if linked { 4 } else { 2 }]
            .iter()
            .all(|p| p.ty == Type::String)
        && if cb.signal {
            cb.return_type.is_none() && cb.parameters[2].ty == kind.ty()
        } else {
            cb.return_type == Some(kind.ty())
        }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub via: Option<(String, String)>,
    pub owner: String,
    pub path: String,
    pub kind: Kind,
    pub write: bool,
}
impl Access {
    pub fn channel(&self) -> String {
        if self.via.is_some() {
            format!("linked-{}", self.kind.channel(false))
        } else {
            self.kind.channel(self.write)
        }
    }
    pub fn declaration(&self) -> String {
        let channel = self.channel();
        let ty = self.kind.name();
        if self.via.is_some() {
            format!(
                "callback {channel}(via: string, link: string, owner: string, path: string) -> {ty};"
            )
        } else if self.write {
            format!("signal {channel}(owner: string, path: string, value: {ty});")
        } else {
            format!("callback {channel}(owner: string, path: string) -> {ty};")
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn parse(call: &Call, write: bool) -> io::Result<Self> {
        let bad = || {
            io::Error::other(format!(
                "L{} · Use only declared ECS Field accessors use static fields",
                call.span.line
            ))
        };
        let name = call.callee.strip_prefix("root.").ok_or_else(bad)?;
        let name = if write {
            name.strip_suffix(".emit").ok_or_else(bad)?
        } else {
            name
        };
        let linked = name.starts_with("linked-");
        if linked && write {
            return Err(invalid("Linked objects are read only"));
        }
        let kind = Kind::from_channel(name.strip_prefix("linked-").unwrap_or(name), write)
            .ok_or_else(bad)?;
        if call.arguments.len()
            != if write {
                3
            } else if linked {
                4
            } else {
                2
            }
        {
            return Err(bad());
        }
        let literal = |arg: &Expr| -> io::Result<String> {
            let ExprKind::Literal {
                value,
                ty: Type::String,
            } = &arg.kind
            else {
                return Err(bad());
            };
            let text = value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .filter(|s| representable(s))
                .ok_or_else(bad)?;
            Ok(text.into())
        };
        let at = if linked { 2 } else { 0 };
        Ok(Self {
            via: if linked {
                Some((literal(&call.arguments[0])?, literal(&call.arguments[1])?))
            } else {
                None
            },
            owner: literal(&call.arguments[at])?,
            path: literal(&call.arguments[at + 1])?,
            kind,
            write,
        })
    }
    pub fn display_owner(&self) -> String {
        if let Some((component, path)) = &self.via {
            format!("{component}.{path} → {}", self.owner)
        } else {
            self.owner.clone()
        }
    }
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.display_owner(), self.path)
    }
}

// Avoid encoding names as executable fragments or accepting alternate paths.
fn representable(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_alphanumeric() || "._-[]:".contains(c))
}

pub struct Field {
    pub access: Access,
    pub label: String,
    pub value: String,
    pub writable: bool,
    pub limits: String,
}
impl Field {
    pub fn statement(&self, write: bool, local: &str) -> io::Result<(Access, String)> {
        if write && !self.writable {
            return Err(invalid("Field is read only at runtime"));
        }
        let mut access = self.access.clone();
        access.write = write;
        let (owner, path, channel) = (&access.owner, &access.path, access.channel());
        let text = if let Some((via, link)) = &access.via {
            format!(r#"let {local} = root.{channel}("{via}", "{link}", "{owner}", "{path}");"#)
        } else if write {
            let mut literal = self.value.clone();
            access.kind.decode(&literal)?;
            if access.kind == Kind::Float && !literal.contains(['.', 'e', 'E']) {
                literal.push_str(".0");
            }
            format!("root.{channel}.emit(\"{owner}\", \"{path}\", {literal});")
        } else {
            format!("let {local} = root.{channel}(\"{owner}\", \"{path}\");")
        };
        Ok((access, text))
    }
}

fn writable(owner: &str, path: &str, p: &Property) -> bool {
    if p.read_only || crate::nodes::locked(owner, path) {
        return false;
    }
    match owner {
        // Structural changes require rebuilding the corresponding native systems.
        "Groups" | "MotionPlayback" | "Collider" | "JointLink" | "Motion" | "MotionGraph"
        | "DecisionGraph" | "MaterialGraph" | "MaterialInstance" | "CharacterMotor" | "Vehicle"
        | "Junction" | "Traveler" | "Sequence" | "Behavior" | "Brain" | "Animator" => false,
        "Attributes" => !matches!(path, "health" | "mana"),
        "Patrol" => path == "speed",
        _ => true,
    }
}

pub fn catalog(
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    live: Option<&play::Session>,
) -> io::Result<Vec<Field>> {
    let mut rows = Vec::new();
    for (name, fields) in map.scene.components(id).into_iter().flatten() {
        if matches!(name.as_str(), super::NAME | crate::motion::NAME) || !representable(name) {
            continue;
        }
        let inspection = if let Some(s) = live {
            s.inspect(id, name)
                .ok_or_else(|| invalid("Live object lacks a component"))?
        } else {
            reg.inspect_fields(name, Some(fields), None)
                .map_err(io::Error::other)?
        };
        for (path, prop, value) in inspection.iter() {
            let Some(kind) = Kind::of(prop) else { continue };
            if !representable(path) || kind.decode(value).is_err() {
                continue;
            }
            let limits = if prop.min.is_some() || prop.max.is_some() {
                format!("{} … {}", prop.min.unwrap_or("−∞"), prop.max.unwrap_or("∞"))
            } else {
                String::new()
            };
            rows.push(Field {
                access: Access {
                    via: None,
                    owner: name.clone(),
                    path: path.into(),
                    kind,
                    write: false,
                },
                label: prop.label.into(),
                value: value.into(),
                writable: writable(name, path, prop),
                limits,
            });
        }
    }
    Ok(rows)
}

pub fn validate(requests: &[Access], rows: &[Field]) -> io::Result<()> {
    for req in requests {
        let Some(field) = rows.iter().find(|r| {
            r.access.owner == req.owner && r.access.path == req.path && r.access.via == req.via
        }) else {
            return Err(io::Error::other(format!(
                "No available fields {}",
                req.full_name()
            )));
        };
        if field.access.kind != req.kind {
            return Err(io::Error::other(format!(
                "{} Requires {} API",
                req.full_name(),
                field.access.kind.name()
            )));
        }
        if req.write && !field.writable {
            return Err(io::Error::other(format!("{} Read only", req.full_name())));
        }
    }
    Ok(())
}

/// Cache decoded inputs only. Receivers, writes, subscriptions and all
/// callbacks remain local to the current evaluation.
#[derive(Default)]
pub(crate) struct ReadCache {
    rows: std::collections::BTreeMap<Entity, Vec<CachedRead>>,
    last: xrack_ecs::Revision,
    #[cfg(test)]
    pub(crate) decodes: usize,
}
struct CachedRead {
    access: Access,
    link: Option<(xrack_ecs::Revision, u32)>,
    target: Entity,
    revision: xrack_ecs::Revision,
    value: Value,
}
impl ReadCache {
    pub(crate) fn reconcile(&mut self, world: &World) {
        if world.structure_changed(self.last) {
            self.rows
                .retain(|id, _| world.has::<super::ActorSource>(*id));
        }
        self.last = world.revision();
    }
}

#[derive(Default)]
pub struct Frame {
    values: Vec<(Access, Value)>,
    pub receivers: Vec<xrack_ecs::Receiver>,
    pub routes: std::collections::BTreeMap<String, usize>,
    pub changes: Vec<Change>,
    log: Vec<String>,
    recording: bool,
    error: Option<String>,
}
pub struct Change {
    pub owner: String,
    pub path: String,
    pub value: String,
}
impl Change {
    pub fn edit(&self) -> FieldEdit<'_> {
        FieldEdit::Set(&self.path, &self.value)
    }
}
pub fn display(value: &Value) -> Option<String> {
    match value {
        Value::Int(i) => Some(i.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Float(v) if v.is_finite() => Some(v.to_string()),
        Value::String(s) if xrack_ecs::Scalar::valid_text(s) => serde_json::to_string(s).ok(),
        Value::Vector3D(v) if [v.x, v.y, v.z].into_iter().all(f64::is_finite) => {
            Some(format!("Vector3D.new({}, {}, {})", v.x, v.y, v.z))
        }
        _ => None,
    }
}

impl Frame {
    pub fn prepare(
        requests: &[Access],
        mut fetch: impl FnMut(&Access) -> io::Result<String>,
        recording: bool,
    ) -> io::Result<Self> {
        let mut values = Vec::new();
        for req in requests {
            if !req.write {
                values.push((req.clone(), req.kind.decode(&fetch(req)?)?));
            }
        }
        Ok(Self {
            values,
            recording,
            ..Default::default()
        })
    }
    pub fn preview(requests: &[Access], rows: &[Field]) -> io::Result<Self> {
        validate(requests, rows)?;
        Self::prepare(
            requests,
            |req| {
                rows.iter()
                    .find(|r| &r.access == req)
                    .map(|r| r.value.clone())
                    .ok_or_else(|| invalid("Missing preview field"))
            },
            true,
        )
    }
    pub(crate) fn live(
        requests: &[Access],
        reg: &Registry,
        world: &World,
        entity: Entity,
        layer: &xrack_game::map::ObjectLayer,
        cache: &mut ReadCache,
    ) -> io::Result<Self> {
        if requests.is_empty() {
            return Ok(Self::default());
        }
        let rows = cache.rows.entry(entity).or_default();
        let mut frame = Self::default();
        for req in requests.iter().filter(|q| !q.write) {
            let i = frame.values.len();
            let cached = rows.get(i).filter(|c| &c.access == req);
            let link = if let Some((owner, path)) = &req.via {
                let revision = reg
                    .row_revision(world, entity, owner)
                    .ok_or_else(|| invalid("Missing linked owner"))?;
                let key = if let Some((_, key)) = cached
                    .and_then(|c| c.link)
                    .filter(|(rev, _)| *rev == revision)
                {
                    key
                } else {
                    let reference = reg
                        .inspect_live(world, entity, owner)
                        .map_err(io::Error::other)?;
                    super::ports::reference(&reference, owner, path)?
                };
                Some((revision, key))
            } else {
                None
            };
            let target = match link {
                Some((_, key)) => layer
                    .entity(key)
                    .filter(|e| world.contains(*e))
                    .ok_or_else(|| io::Error::other(format!("Target #{key} Detached")))?,
                None => entity,
            };
            let missing = || io::Error::other(format!("Load {} Failed", req.full_name()));
            let revision = reg
                .row_revision(world, target, &req.owner)
                .ok_or_else(missing)?;
            if let Some(c) =
                cached.filter(|c| c.target == target && c.revision == revision && c.link == link)
            {
                frame.values.push((req.clone(), c.value.clone()));
                continue;
            }
            let text = if link.is_some() {
                let fields = reg
                    .inspect_live(world, target, &req.owner)
                    .map_err(io::Error::other)?;
                let (_, _, text) = fields
                    .iter()
                    .find(|(path, meta, _)| *path == req.path && Kind::of(meta) == Some(req.kind))
                    .ok_or_else(|| invalid("Linked field type changed"))?;
                text.to_owned()
            } else {
                reg.read(world, target, &req.owner, &req.path)
                    .ok_or_else(missing)?
            };
            let value = req.kind.decode(&text)?;
            #[cfg(test)]
            {
                cache.decodes += 1;
            }
            let entry = CachedRead {
                access: req.clone(),
                link,
                target,
                revision,
                value: value.clone(),
            };
            if i < rows.len() {
                rows[i] = entry
            } else {
                rows.push(entry)
            }
            frame.values.push((req.clone(), value));
        }
        rows.truncate(frame.values.len());
        Ok(frame)
    }
    pub fn record(&mut self) {
        self.recording = true;
    }
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(error) = self.error.take() {
            return Err(io::Error::other(error));
        }
        Ok(())
    }
    pub fn inspect(self, reg: &Registry, map: &WorldMap, id: u32) -> io::Result<Vec<String>> {
        for change in self.changes {
            let fields = map
                .scene
                .components(id)
                .and_then(|c| c.get(&change.owner))
                .ok_or_else(|| invalid("Component removed"))?;
            reg.inspect_fields(&change.owner, Some(fields), Some(change.edit()))
                .map_err(|e| io::Error::other(format!("{}.{} · {e}", change.owner, change.path)))?;
        }
        Ok(self.log)
    }
}

pub fn bind(
    instance: &Instance,
    requests: &[Access],
    frame: &Rc<RefCell<Frame>>,
) -> io::Result<Vec<Connection>> {
    let mut slots = Vec::new();
    let mut bound = BTreeSet::new();
    for req in requests {
        let channel = req.channel();
        if !bound.insert(channel.clone()) {
            continue;
        }
        let state = frame.clone();
        if req.write {
            let slot = instance
                .connect(&channel, move |args| {
                    let mut frame = state.borrow_mut();
                    let [Value::String(owner), Value::String(path), value] = args else {
                        frame.error = Some("Invalid field signal".into());
                        return;
                    };
                    let Some(text) = display(value) else {
                        frame.error = Some("Field must be a valid scalar".into());
                        return;
                    };
                    if let Some(slot) = frame.routes.get(owner).copied() {
                        let receiver = &mut frame.receivers[slot];
                        if let Err(e) = receiver.write(path, &text) {
                            frame.error = Some(format!("{owner}.{path} · {e}"));
                        } else if frame.recording {
                            frame.log.push(format!("Write  {owner}.{path} ← {text}"));
                        }
                        return;
                    }
                    for (key, cached) in &mut frame.values {
                        if key.via.is_none() && &key.owner == owner && &key.path == path {
                            *cached = value.clone();
                        }
                    }
                    if frame.recording {
                        frame.log.push(format!("Write  {owner}.{path} ← {text}"));
                    }
                    frame.changes.push(Change {
                        owner: owner.clone(),
                        path: path.clone(),
                        value: text,
                    });
                })
                .map_err(io::Error::other)?;
            slots.push(slot);
        } else {
            instance
                .on_mut(&channel, move |args| {
                    let (via, owner, path) = match args {
                        [Value::String(owner), Value::String(path)] => (None, owner, path),
                        [
                            Value::String(c),
                            Value::String(k),
                            Value::String(owner),
                            Value::String(path),
                        ] => (Some((c.clone(), k.clone())), owner, path),
                        _ => return Err("Invalid field callback".into()),
                    };
                    let mut frame = state.borrow_mut();
                    let (access, cached) = frame
                        .values
                        .iter()
                        .find(|(key, _)| &key.owner == owner && &key.path == path && key.via == via)
                        .ok_or_else(|| format!("Field {owner}.{path} not found"))?;
                    let value = if via.is_none()
                        && let Some(slot) = frame.routes.get(owner)
                    {
                        let r = &frame.receivers[*slot];
                        let text = r
                            .read(path)
                            .ok_or_else(|| format!("Field {owner}.{path} not found"))?;
                        access.kind.decode(&text).map_err(|e| e.to_string())?
                    } else {
                        cached.clone()
                    };
                    if frame.recording
                        && let Some(text) = display(&value)
                    {
                        let label = access.full_name();
                        frame.log.push(format!("Read  {label} = {text}"));
                    }
                    Ok(Some(value))
                })
                .map_err(io::Error::other)?;
        }
    }
    Ok(slots)
}

pub fn bind_method(
    instance: &Instance,
    method: &super::ports::Endpoint,
    frame: &Rc<RefCell<Frame>>,
) -> io::Result<()> {
    let state = frame.clone();
    let alias = method.port.name.clone();
    let owner = method.owner();
    let target = method.native.clone();
    instance
        .on_mut(&method.port.name, move |args| {
            let mut frame = state.borrow_mut();
            let input = args
                .iter()
                .map(super::ports::to_host)
                .collect::<Result<Vec<_>, _>>()?;
            let slot = *frame
                .routes
                .get(&owner)
                .ok_or_else(|| format!("Missing component {owner}"))?;
            let receiver = &mut frame.receivers[slot];
            let result = target
                .invoke(receiver, &input)
                .map_err(|e| format!("{}.{} · {e}", target.owner(), target.name()))?
                .map(super::ports::from_host);
            if frame.recording {
                let values = args
                    .iter()
                    .filter_map(display)
                    .collect::<Vec<_>>()
                    .join(", ");
                let output = result
                    .as_ref()
                    .and_then(display)
                    .map_or_else(String::new, |v| format!(" = {v}"));
                frame.log.push(format!("{alias}({values}){output}"));
            }
            Ok(result)
        })
        .map_err(io::Error::other)
}

pub fn linked(
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    live: Option<&play::Session>,
    only: Option<&[Access]>,
) -> io::Result<Vec<Field>> {
    let mut rows = Vec::new();
    for (owner, data) in map.scene.components(id).into_iter().flatten() {
        if !representable(owner) {
            continue;
        }
        let inspection = if let Some(s) = live {
            s.inspect(id, owner)
                .ok_or_else(|| invalid("Runtime component not found"))?
        } else {
            reg.inspect_fields(owner, Some(data), None)
                .map_err(io::Error::other)?
        };
        for (path, property, value) in inspection.iter() {
            if property.kind != FieldKind::Entity || !representable(path) {
                continue;
            }
            if only.is_some_and(|reqs| {
                !reqs.iter().any(|req| {
                    req.via
                        .as_ref()
                        .is_some_and(|(c, p)| c == owner && p == path)
                })
            }) {
                continue;
            }
            let Some(target) = value.parse::<u32>().ok().filter(|key| *key > 0) else {
                continue;
            };
            for mut field in catalog(reg, map, target, live)? {
                field.access.via = Some((owner.clone(), path.into()));
                field.label = format!("Target #{target} · {}", field.label);
                field.writable = false;
                rows.push(field);
            }
        }
    }
    Ok(rows)
}

pub fn catalog_for(
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    live: Option<&play::Session>,
    requests: &[Access],
) -> io::Result<Vec<Field>> {
    let mut rows = catalog(reg, map, id, live)?;
    if requests.iter().any(|r| r.via.is_some()) {
        rows.extend(linked(reg, map, id, live, Some(requests))?);
    }
    Ok(rows)
}

#[test]
fn field_snapshot_reuses_only_the_exact_row_and_follows_link_changes() -> io::Result<()> {
    use xrack_game::{
        combat::{Attributes, Skill},
        map::ObjectLayer,
    };
    let mut registry = Registry::default();
    registry
        .register::<Attributes>("Attributes")
        .map_err(io::Error::other)?;
    registry
        .register::<Skill>("Skill")
        .map_err(io::Error::other)?;
    let mut map = WorldMap::new([20, 20], [100, 100])?;
    let a = map.place("caster", [100, 100])?;
    let b = map.place("first", [200, 100])?;
    let c = map.place("second", [300, 100])?;
    let mut layer = ObjectLayer::default();
    let mut world = World::new();
    layer.sync(&mut world, &map)?;
    let caster = layer.entity(a).unwrap();
    let other = layer.entity(b).unwrap();
    let third = layer.entity(c).unwrap();
    for (id, health) in [(caster, 100), (other, 40), (third, 50)] {
        world
            .insert(
                id,
                Attributes {
                    health,
                    ..Default::default()
                },
            )
            .unwrap();
    }
    world
        .insert(
            caster,
            Skill {
                target: xrack_ecs::EntityRef::new(b),
                ..Default::default()
            },
        )
        .unwrap();
    let direct = Access {
        via: None,
        owner: "Attributes".into(),
        path: "health".into(),
        kind: Kind::Int,
        write: false,
    };
    let requests = [
        direct.clone(),
        Access {
            via: Some(("Skill".into(), "target".into())),
            ..direct
        },
    ];
    let mut cache = ReadCache::default();
    let mut sample = |world: &World| -> io::Result<_> {
        let f = Frame::live(&requests, &registry, world, caster, &layer, &mut cache)?;
        Ok((f.values[0].1.clone(), f.values[1].1.clone(), cache.decodes))
    };
    assert_eq!(sample(&world)?, (Value::Int(100), Value::Int(40), 2));
    world.get_mut::<Attributes>(third).unwrap().health = 55;
    assert_eq!(sample(&world)?, (Value::Int(100), Value::Int(40), 2));
    world.get_mut::<Attributes>(other).unwrap().health = 41;
    assert_eq!(sample(&world)?, (Value::Int(100), Value::Int(41), 3));
    world.get_mut::<Skill>(caster).unwrap().target = xrack_ecs::EntityRef::new(c);
    assert_eq!(sample(&world)?, (Value::Int(100), Value::Int(55), 4));
    world.despawn(third);
    assert!(sample(&world).is_err());
    Ok(())
}
