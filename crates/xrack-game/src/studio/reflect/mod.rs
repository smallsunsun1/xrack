//! Game-side adapter for the opt-in XRack registry. The transport and editor
//! do not depend on the game, its component types or their memory layouts.
mod group;
use crate::studio::{invalid, objects::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{BuildHasher, RandomState},
    io,
};
use xrack_ecs::{
    Commands, ComponentData, Entity, FieldEdit, FieldKind, Inspection, ListEdit, Property,
    Receiver, Registry, Revision, Scalar, ScalarType, World,
};

enum Source {
    Document(u32, ComponentData, bool),
    Live(Entity),
}

pub enum Update {
    /// The caller validates and commits a new document and opens a new world.
    Draft {
        id: u32,
        data: ComponentData,
    },
    Drafts(Vec<(u32, ComponentData)>),
    Live {
        inspector: Inspector,
        result: Option<Value>,
    },
}

pub struct Server {
    registry: Registry,
    writable: bool,
    world: u64,
    serial: u64,
    catalog: u64,
    synced: Revision,

    parents: BTreeMap<u64, u64>,
    rows: BTreeMap<u64, (Object, Source)>,
    live: BTreeMap<Entity, u64>,
    active: Option<Inspector>,
    group: Vec<Inspector>,
    journal: Option<group::Journal>,
    signals: Vec<Signal>,
    dropped: u32,
}

fn bounded(value: &impl serde::Serialize) -> io::Result<()> {
    if serde_json::to_vec(value)?.len() > 24 * 1024 {
        return Err(invalid("Remote metadata exceeds the packet budget"));
    }
    Ok(())
}

fn field(path: &str, p: &Property, text: &str, locked: bool) -> io::Result<(Field, Value)> {
    let mut choices = Vec::new();
    let kind = match p.kind {
        FieldKind::Number => match p.ty {
            "f32" | "f64" => Kind::Float,
            "u8" | "u16" | "u32" | "u64" | "usize" => Kind::Uint,
            "i8" | "i16" | "i32" | "i64" | "isize" => Kind::Int,
            _ => return Err(invalid(format!("Unsupported numeric type {}", p.ty))),
        },
        FieldKind::Text => Kind::Text,
        FieldKind::Length => Kind::Length,
        FieldKind::Asset => Kind::Asset,
        FieldKind::Entity => Kind::Entity,
        FieldKind::Toggle => Kind::Bool,
        FieldKind::Optional => Kind::Optional,
        FieldKind::Choice(items) => {
            choices = items
                .iter()
                .map(|v| Choice {
                    key: v.key.into(),
                    label: v.label.into(),
                })
                .collect();
            Kind::Choice
        }
        _ => return Err(invalid("Expected a reflected leaf")),
    };
    if path.len() > MAX_PATH {
        return Err(invalid("Field path too long"));
    }
    let value = Value::parse(kind, text)
        .ok_or_else(|| invalid(format!("Invalid reflected value at {path}")))?;
    Ok((
        Field {
            path: path.into(),
            label: p.label.into(),
            ty: p.ty.into(),
            kind,
            choices,
            min: p.min.map(str::to_owned),
            max: p.max.map(str::to_owned),
            step: p.step,
            read_only: locked || p.read_only,
        },
        value,
    ))
}
fn kind(ty: ScalarType) -> Kind {
    match ty {
        ScalarType::EntityRef => Kind::Entity,
        ScalarType::Int => Kind::Int,
        ScalarType::Float => Kind::Float,
        ScalarType::Bool => Kind::Bool,
        ScalarType::Text => Kind::Text,
        ScalarType::Vector3D => Kind::Vector3D,
    }
}
fn value(s: Scalar) -> Value {
    match s {
        Scalar::EntityRef(v) => Value::Entity(v.id().unwrap_or_default()),
        Scalar::Int(v) => Value::Int(v),
        Scalar::Float(v) => Value::Float(v),
        Scalar::Bool(v) => Value::Bool(v),
        Scalar::Text(s) => Value::Text(s),
        Scalar::Vector3D(v) => Value::Vector3D(v),
    }
}

impl Server {
    /// A new session or replacement world invalidates every previous handle.
    pub fn new(registry: Registry, writable: bool) -> Self {
        Self {
            registry,
            writable,
            world: RandomState::new().hash_one(0u64),
            serial: 0,
            catalog: 0,
            synced: Revision::default(),

            parents: BTreeMap::new(),
            rows: BTreeMap::new(),
            live: BTreeMap::new(),
            active: None,
            group: Vec::new(),
            journal: None,
            signals: Vec::new(),
            dropped: 0,
        }
    }
    fn components<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, u32> {
        names
            .into_iter()
            .filter_map(|name| Some((name.into(), self.registry.version(name)?.try_into().ok()?)))
            .collect()
    }
    pub fn add_document(&mut self, id: u32, label: String, data: &ComponentData, editable: bool) {
        let components = self.components(data.keys().map(String::as_str));
        if components.is_empty() {
            return;
        }
        self.serial += 1;
        self.catalog += 1;

        let object = Object {
            id: self.serial,
            scope: Scope::Document,
            label,
            components,
        };
        self.rows.insert(
            self.serial,
            (object, Source::Document(id, data.clone(), editable)),
        );
    }
    /// For label and visibility policies stable over an entity lifetime,
    /// avoid re-enumerating the world on every rendered frame.
    pub fn sync_structure(&mut self, w: &World, label: impl Fn(Entity) -> Option<String>) {
        if w.structure_changed(self.synced) {
            self.sync(w, label);
        }
    }
    /// A host may filter out non-inspectable entities (for example scenery).
    pub fn sync(&mut self, w: &World, label: impl Fn(Entity) -> Option<String>) {
        self.synced = w.revision();
        let mut seen = BTreeSet::new();
        for entity in w.entities() {
            let Some(label) = label(entity) else { continue };
            let components = self.components(self.registry.attached_names(w, entity));
            if components.is_empty() {
                continue;
            }
            seen.insert(entity);
            let id = *self.live.entry(entity).or_insert_with(|| {
                self.serial += 1;
                self.serial
            });
            let row = Object {
                id,
                scope: Scope::Live,
                label,
                components,
            };
            if self.rows.get(&id).is_none_or(|(old, _)| old != &row) {
                self.catalog += 1;
                self.rows.insert(id, (row, Source::Live(entity)));
            }
        }
        self.live.retain(|entity, id| {
            if seen.contains(entity) {
                true
            } else {
                self.rows.remove(id);
                self.catalog += 1;
                false
            }
        });
        let parents = self
            .live
            .iter()
            .filter_map(|(id, key)| Some((*key, *self.live.get(&w.parent(*id)?)?)))
            .collect();
        if self.parents != parents {
            self.parents = parents;
            self.catalog += 1;
        }
    }
    fn source(&self, t: &Target) -> io::Result<&Source> {
        let (obj, src) = self
            .rows
            .get(&t.object)
            .ok_or_else(|| invalid("Unknown object"))?;
        if t.world != self.world || obj.components.get(&t.component) != Some(&t.version) {
            return Err(invalid("Expired object or incompatible schema"));
        }
        Ok(src)
    }
    fn snapshot(
        &self,
        w: &World,
        target: Target,
        offset: u32,
        revision: u64,
    ) -> io::Result<Inspector> {
        let name = &target.component;
        let src = self.source(&target)?;
        let inspection = match src {
            Source::Document(_, data, _) => {
                self.registry.inspect_fields(name, data.get(name), None)
            }
            Source::Live(id) => self.registry.inspect_live(w, *id, name),
        }
        .map_err(io::Error::other)?;
        self.describe(&inspection, target, offset, revision)
    }
    fn describe(
        &self,
        inspection: &Inspection,
        target: Target,
        offset: u32,
        revision: u64,
    ) -> io::Result<Inspector> {
        let name = &target.component;
        let src = self.source(&target)?;
        let locked = !self.writable || matches!(src, Source::Document(_, _, false));
        let mut fields = Vec::new();
        let mut values = BTreeMap::new();
        let total = inspection.iter().len() as u32;
        if offset != 0 && offset >= total {
            return Err(invalid("Invalid field offset"));
        }
        for (path, p, text) in inspection.iter().skip(offset as usize).take(PAGE) {
            let (f, v) = field(path, p, text, locked)?;
            fields.push(f);
            values.insert(path.to_owned(), v);
        }
        let calls = self
            .registry
            .callables()
            .filter(|c| {
                matches!(src, Source::Live(_)) && c.owner() == name && (c.is_event() || !locked)
            })
            .map(|c| Signature {
                name: c.name().into(),
                signal: c.is_event(),
                args: c
                    .parameters()
                    .iter()
                    .map(|p| (p.name.clone(), kind(p.ty)))
                    .collect(),
                result: c.result().map(kind),
            })
            .collect();
        let inspector = Inspector {
            target,
            revision,
            offset,
            total,
            fields,
            values,
            calls,
            mixed: Vec::new(),
        };
        bounded(&inspector)?;
        Ok(inspector)
    }
    pub fn unsubscribe(&mut self) {
        self.group.clear();
        self.active = None;
        self.signals.clear();
        self.dropped = 0;
    }
    pub fn inspect(&mut self, w: &World, target: Target, offset: u32) -> io::Result<Inspector> {
        self.serial += 1;
        let next = self.snapshot(w, target, offset, self.serial)?;
        self.unsubscribe();
        self.active = Some(next.clone());
        Ok(next)
    }
    /// Observe the current event buffer once after each fixed step, even if
    /// multiple simulation steps are packed into a single rendered frame.
    pub fn observe(&mut self, w: &World, tick: u64) {
        if !self.group.is_empty() {
            return;
        }
        let Some(active) = &self.active else { return };
        let Some((_, Source::Live(id))) = self.rows.get(&active.target.object) else {
            return;
        };
        for c in self
            .registry
            .callables()
            .filter(|c| c.owner() == active.target.component && c.is_event())
        {
            c.events(w, |entity, args| {
                if entity != *id {
                    return;
                }
                if self.signals.len() >= MAX_SIGNALS
                    || c.name().len() > 128
                    || args.len() > 4
                    || args.iter().any(|a| !a.valid())
                {
                    self.dropped = self.dropped.saturating_add(1);
                } else {
                    self.signals.push(Signal {
                        tick,
                        name: c.name().into(),
                        args: args.into_iter().map(value).collect(),
                    });
                }
            });
        }
    }
    pub fn view(
        &mut self,
        w: &World,
        tick: u64,
        visible: u32,
        selected: String,
        can_export: bool,
    ) -> View {
        let mut view = View {
            simulation: None,
            world: self.world,
            catalog: self.catalog,
            tick,
            visible,
            selected,
            focus: None,
            projection: None,
            can_export: self.writable && can_export,
            change: self.watched_delta(w),
            history: self.timeline(w),
            signals: std::mem::take(&mut self.signals),
            dropped: std::mem::take(&mut self.dropped),
        };
        while !view.signals.is_empty() && bounded(&view).is_err() {
            view.signals.pop();
            view.dropped += 1;
        }
        view
    }
    fn check(&self, w: &World, target: &Target, revision: u64) -> io::Result<&Inspector> {
        let Some(active) = &self.active else {
            return Err(invalid("Inspect the component first"));
        };
        if !self.writable
            || &active.target != target
            || active.revision != revision
            || self.snapshot(w, target.clone(), active.offset, revision)? != *active
        {
            return Err(invalid("Read-only session or stale inspector revision"));
        }
        Ok(active)
    }
    pub fn patch(
        &mut self,
        w: &mut World,
        target: Target,
        revision: u64,
        edits: &[Edit],
    ) -> io::Result<Update> {
        if !self.group.is_empty() {
            return Err(invalid("A group requires an explicit group patch"));
        }
        self.patch_targets(w, &[target], revision, edits)
    }
    pub fn patch_targets(
        &mut self,
        w: &mut World,
        targets: &[Target],
        revision: u64,
        edits: &[Edit],
    ) -> io::Result<Update> {
        let target = targets.first().ok_or_else(|| invalid("Empty selection"))?;
        let active = self.check(w, target, revision)?;
        if !self
            .group
            .iter()
            .map(|p| &p.target)
            .eq(targets.iter().skip(1))
        {
            return Err(invalid("Selection changed"));
        }
        for s in &self.group {
            if self.snapshot(w, s.target.clone(), s.offset, revision)? != *s {
                return Err(invalid("Stale group member"));
            }
        }
        let active = Self::combine(active, &self.group)?;
        if edits.is_empty() || edits.len() > MAX_EDITS {
            return Err(invalid("Invalid edit count"));
        }
        let text: Vec<_> = edits
            .iter()
            .map(|e| match e {
                Edit::Set { value, .. } => value.text(),
                _ => String::new(),
            })
            .collect();
        let mut batch = Vec::new();
        for (e, s) in edits.iter().zip(&text) {
            let path = e.path();
            let f = active
                .fields
                .iter()
                .find(|f| f.path == path && !f.read_only)
                .ok_or_else(|| invalid("Unknown or read-only field"))?;
            if let Edit::Set { value, .. } = e {
                if value.kind() != f.kind || Value::parse(f.kind, s).as_ref() != Some(value) {
                    return Err(invalid("Field type mismatch"));
                }
                batch.push(FieldEdit::Set(path, s));
                continue;
            }
            let list = path
                .strip_suffix(".len")
                .filter(|_| f.kind == Kind::Length)
                .ok_or_else(|| invalid("Expected a list length"))?;
            let op = match *e {
                Edit::Insert { index, .. } => ListEdit::Insert(index as usize),
                Edit::Remove { index, .. } => ListEdit::Remove(index as usize),
                Edit::Move { from, to, .. } => ListEdit::Move {
                    from: from as usize,
                    to: to as usize,
                },
                _ => return Err(invalid("Invalid list operation")),
            };
            batch.push(FieldEdit::List(list, op));
        }
        let offset = active.offset;
        let mut drafts = Vec::new();
        let mut changes = Vec::new();
        let mut pages = Vec::new();
        for t in targets {
            let name = &t.component;
            match self.source(t)? {
                Source::Document(id, data, true) => {
                    let mut next = data.clone();
                    let staged = self
                        .registry
                        .edit_fields(name, data.get(name), &batch)
                        .map_err(io::Error::other)?;
                    self.describe(&staged, t.clone(), 0, self.serial + 1)?;
                    next.insert(name.clone(), staged.stored);
                    drafts.push((*id, next));
                }
                Source::Document(..) => return Err(invalid("Read-only document")),
                Source::Live(id) => {
                    let mut receiver = self
                        .registry
                        .receiver(w, *id, name)
                        .map_err(io::Error::other)?;
                    receiver.edit(&batch).map_err(io::Error::other)?;
                    let preview = receiver.inspect();
                    let page = if offset as usize >= preview.iter().len() {
                        0
                    } else {
                        offset
                    };
                    pages.push(self.describe(&preview, t.clone(), page, self.serial + 1)?);
                    changes.push((t.clone(), receiver));
                }
            }
        }
        if !drafts.is_empty() {
            if drafts.len() == 1 {
                let (id, data) = drafts.remove(0);
                return Ok(Update::Draft { id, data });
            }
            return Ok(Update::Drafts(drafts));
        }
        let first = pages.remove(0);
        if pages.iter().any(|p| p.offset != first.offset) {
            return Err(invalid("Inconsistent group page after edit"));
        }
        let inspector = Self::combine(&first, &pages)?;
        self.publish_live(w, changes)?;
        self.serial += 1;
        self.active = Some(first);
        self.group = pages;
        Ok(Update::Live {
            inspector,
            result: None,
        })
    }
    fn commit(
        &mut self,
        w: &mut World,
        target: Target,
        offset: u32,
        receiver: Receiver,
        result: Option<Value>,
    ) -> io::Result<Update> {
        // A rejected reply (for example an oversized string) must not mutate the game.
        let preview = receiver.inspect();
        let offset = if offset as usize >= preview.iter().len() {
            0
        } else {
            offset
        };
        let inspector = self.describe(&preview, target, offset, self.serial + 1)?;
        bounded(&(&inspector, &result))?;
        self.publish_live(w, vec![(inspector.target.clone(), receiver)])?;
        self.serial += 1;
        self.active = Some(inspector.clone());
        Ok(Update::Live { inspector, result })
    }
    pub fn invoke(
        &mut self,
        w: &mut World,
        target: Target,
        revision: u64,
        method: &str,
        args: &[Value],
    ) -> io::Result<Update> {
        if !self.group.is_empty() {
            return Err(invalid("Invoke requires a single selection"));
        }
        let current = self.check(w, &target, revision)?;
        let offset = current.offset;
        let Source::Live(id) = self.source(&target)? else {
            return Err(invalid("Methods require a live object"));
        };
        let c = self
            .registry
            .callable(method)
            .filter(|c| {
                !c.is_event() && c.owner() == target.component && c.parameters().len() == args.len()
            })
            .ok_or_else(|| invalid("Unknown method or wrong arity"))?;
        let args = args
            .iter()
            .map(|v| match v {
                Value::Entity(i) => Ok(Scalar::EntityRef(xrack_ecs::EntityRef::new(*i))),
                Value::Int(i) => Ok(Scalar::Int(*i)),
                Value::Float(f) if f.is_finite() => Ok(Scalar::Float(*f)),
                Value::Bool(b) => Ok(Scalar::Bool(*b)),
                Value::Text(s) if Scalar::valid_text(s) => Ok(Scalar::Text(s.clone())),
                Value::Vector3D(v) if Scalar::Vector3D(*v).valid() => Ok(Scalar::Vector3D(*v)),
                _ => Err(invalid("Invalid method argument")),
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut receiver = c.receiver(w, *id).map_err(io::Error::other)?;
        let result = c
            .invoke(&mut receiver, &args)
            .map_err(io::Error::other)?
            .map(value);
        if c.is_query() {
            bounded(&(current, &result))?;
            return Ok(Update::Live {
                inspector: current.clone(),
                result,
            });
        }
        self.commit(w, target, offset, receiver, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_ecs::{AssetRef, Component, EntityRef, Fields, Reflect};
    #[derive(Clone, Default, Reflect)]
    enum Mode {
        #[default]
        Rest,
        Fly,
    }
    #[derive(Clone, Default, Component, Reflect)]
    struct Sensor {
        #[inspect(name = "count", min = 0, max = 10)]
        raw: i32,
        enabled: bool,
        name: String,
        target: EntityRef,
        icon: AssetRef,
        state: Mode,
        speed: Option<f64>,
        #[inspect(read_only)]
        serial: u64,
        samples: Vec<i32>,
        #[inspect(skip)]
        hidden: u32,
    }
    struct Pulse(Entity, i64);
    fn registry() -> Registry {
        let mut r = Registry::default();
        r.register_versioned::<Sensor>("Sensor", 2).unwrap();
        r.register_method::<Sensor, (i64,), i64>("Sensor", "add", &["amount"], |s, (n,)| {
            s.raw += n as i32;
            Ok(i64::from(s.raw))
        })
        .unwrap();
        r.register_event::<Sensor, Pulse, (i64,)>("Sensor", "pulse", &["strength"], |e| {
            Some((e.0, (e.1,)))
        })
        .unwrap();
        r
    }
    fn first(s: &Server) -> Target {
        let row = &s.rows.first_key_value().unwrap().1.0;
        Target {
            world: s.world,
            object: row.id,
            component: "Sensor".into(),
            version: row.components["Sensor"],
        }
    }
    fn fixture() -> (World, Entity, Server, Inspector) {
        let mut w = World::new();
        let id = w.spawn((Sensor {
            hidden: 42,
            serial: u64::MAX,
            samples: vec![4, 8],
            ..Default::default()
        },));
        let mut s = Server::new(registry(), true);
        s.sync(&w, |_| Some("A".into()));
        let inspector = s.inspect(&w, first(&s), 0).unwrap();
        (w, id, s, inspector)
    }
    fn set(key: &str, value: Value) -> Edit {
        Edit::Set {
            path: key.into(),
            value,
        }
    }
    #[test]
    fn typed_atomic_patches_use_canonical_paths_and_preserve_private_state() {
        let (mut w, id, mut s, a) = fixture();
        assert_eq!(a.target.version, 2);
        assert_eq!(a.values["serial"], Value::Uint(u64::MAX));
        assert_eq!(a.values["samples.len"], Value::Length(2));
        assert!(!a.values.contains_key("hidden"));
        assert!(
            a.fields
                .iter()
                .any(|f| f.kind == Kind::Choice && f.choices.len() == 2)
        );
        let good = set("count", Value::Int(4));
        for bad in [
            set("count", Value::Uint(7)),
            set("count", Value::Int(11)),
            set("hidden", Value::Uint(1)),
            set("serial", Value::Uint(2)),
            set("icon", Value::Asset("../escape".into())),
            set("samples[01]", Value::Int(0)),
            Edit::Remove {
                path: "samples.len".into(),
                index: 9,
            },
        ] {
            assert!(
                s.patch(&mut w, a.target.clone(), a.revision, &[good.clone(), bad])
                    .is_err()
            );
            assert_eq!(w.get::<Sensor>(id).unwrap().raw, 0);
        }
        let batch = [
            good,
            set("enabled", Value::Bool(true)),
            set("name", Value::Text("A".into())),
            set("target", Value::Entity(7)),
            set("speed", Value::Optional(true)),
            set("state", Value::Choice("Fly".into())),
            Edit::Move {
                path: "samples.len".into(),
                from: 1,
                to: 0,
            },
            Edit::Remove {
                path: "samples.len".into(),
                index: 1,
            },
            Edit::Insert {
                path: "samples.len".into(),
                index: 0,
            },
        ];
        let Update::Live { inspector: b, .. } = s
            .patch(&mut w, a.target.clone(), a.revision, &batch)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(b.values["speed.value"], Value::Float(0.0));
        let sensor = w.get::<Sensor>(id).unwrap();
        assert_eq!(
            (sensor.raw, sensor.hidden, sensor.target.id()),
            (4, 42, Some(7))
        );
        assert_eq!(sensor.samples, [0, 8]);
        assert!(s.patch(&mut w, a.target, a.revision, &batch).is_err());
    }
    #[test]
    fn remote_queries_do_not_consume_revisions_or_enter_undo_history() {
        let mut r = registry();
        r.register_query::<Sensor, (), String>("Sensor", "label", &[], |s, ()| Ok(s.name.clone()))
            .unwrap();
        let mut w = World::new();
        w.spawn((Sensor {
            name: "Ready".into(),
            ..Default::default()
        },));
        let mut server = Server::new(r, true);
        server.sync(&w, |_| Some("Unit".into()));
        let old = server.inspect(&w, first(&server), 0).unwrap();
        let revision = w.revision();
        let Update::Live { inspector, result } = server
            .invoke(&mut w, old.target.clone(), old.revision, "label", &[])
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(result, Some(Value::Text("Ready".into())));
        assert_eq!(inspector, old);
        assert_eq!(w.revision(), revision);
        assert!(server.journal.is_none());
        assert!(
            server
                .invoke(&mut w, old.target, old.revision, "add", &[Value::Int(1)])
                .is_ok()
        );
    }
    #[test]
    fn text_ports_cross_the_wire_and_reject_unbounded_replies_before_commit() {
        let mut r = registry();
        r.register_method::<Sensor, (String,), String>(
            "Sensor",
            "rename",
            &["name"],
            |s, (name,)| {
                s.name = name.clone();
                Ok(if name == "overflow" {
                    "X".repeat(MAX_TEXT + 1)
                } else {
                    name
                })
            },
        )
        .unwrap();
        struct Label(Entity, String);
        r.register_event::<Sensor, Label, (String,)>("Sensor", "renamed", &["name"], |e| {
            Some((e.0, (e.1.clone(),)))
        })
        .unwrap();
        let mut w = World::new();
        let id = w.spawn((Sensor::default(),));
        let mut bridge = Server::new(r, true);
        bridge.sync(&w, |_| Some("Unit".into()));
        let a = bridge.inspect(&w, first(&bridge), 0).unwrap();
        assert!(
            bridge
                .invoke(
                    &mut w,
                    a.target.clone(),
                    a.revision,
                    "rename",
                    &[Value::Text("overflow".into())]
                )
                .is_err()
        );
        assert!(w.get::<Sensor>(id).unwrap().name.is_empty());
        let title = Value::Text("Ready, go".into());
        let Update::Live { result, .. } = bridge
            .invoke(
                &mut w,
                a.target.clone(),
                a.revision,
                "rename",
                std::slice::from_ref(&title),
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(result, Some(title.clone()));
        w.send(Label(id, "Ready, go".into()));
        w.send(Label(id, "A".repeat(MAX_TEXT + 1)));
        bridge.observe(&w, 3);
        let view = bridge.view(&w, 3, 1, String::new(), false);
        assert_eq!(view.dropped, 1);
        assert_eq!(view.signals[0].args, [title]);
    }
    #[test]
    fn filtered_events_calls_and_deltas_are_scoped_to_one_generation() {
        let (mut w, id, mut s, a) = fixture();
        let other = w.spawn((Sensor::default(),));
        assert_eq!(a.calls.len(), 2);
        for (method, args) in [
            ("pulse", vec![Value::Int(3)]),
            ("add", vec![Value::Int(12)]),
            ("add", vec![Value::Bool(true)]),
            ("add", vec![]),
        ] {
            assert!(
                s.invoke(&mut w, a.target.clone(), a.revision, method, &args)
                    .is_err()
            );
        }
        let Update::Live {
            inspector: b,
            result,
        } = s
            .invoke(
                &mut w,
                a.target.clone(),
                a.revision,
                "add",
                &[Value::Int(2)],
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(result, Some(Value::Int(2)));
        w.get_mut::<Sensor>(id).unwrap().raw = 5;
        assert!(
            s.invoke(
                &mut w,
                b.target.clone(),
                b.revision,
                "add",
                &[Value::Int(1)]
            )
            .is_err()
        );
        w.send(Pulse(other, 99));
        w.send(Pulse(id, 8));
        s.observe(&w, 7);
        w.advance_events();
        for _ in 0..MAX_SIGNALS {
            w.send(Pulse(id, 9));
        }
        s.observe(&w, 8);
        let v = s.view(&w, 8, 1, String::new(), false);
        assert_eq!(v.signals.len(), MAX_SIGNALS);
        assert_eq!(
            v.signals[0],
            Signal {
                tick: 7,
                name: "pulse".into(),
                args: vec![Value::Int(8)]
            }
        );
        assert_eq!(v.dropped, 1);
        let Some(Change::Values { base, changed, .. }) = v.change else {
            panic!()
        };
        assert_eq!(base, b.revision);
        assert_eq!(changed, BTreeMap::from([("count".into(), Value::Int(5))]));
        let v = s.view(&w, 8, 1, String::new(), false);
        assert!(v.signals.is_empty() && v.change.is_none());
        w.get_mut::<Sensor>(id).unwrap().speed = Some(2.);
        assert!(matches!(
            s.view(&w, 9, 1, String::new(), false).change,
            Some(Change::Refresh { .. })
        ));
        s.inspect(&w, a.target.clone(), 0).unwrap();
        w.despawn(id);
        w.spawn((Sensor::default(),));
        s.sync(&w, |_| Some("A".into()));
        assert!(matches!(
            s.view(&w, 10, 1, String::new(), false).change,
            Some(Change::Removed { .. })
        ));
        assert!(s.inspect(&w, a.target, 0).is_err());
        assert!(Server::new(registry(), true).source(&first(&s)).is_err());
    }
    #[test]
    fn document_edit_is_staged_versioned_and_preserves_unknown_components() {
        let mut w = World::new();
        let data = ComponentData::from([
            (
                "Sensor".into(),
                Fields::from([
                    ("$version".into(), "2".into()),
                    ("count".into(), "4".into()),
                ]),
            ),
            ("Opaque".into(), Fields::new()),
        ]);
        for (write, editable) in [(false, true), (true, false), (true, true)] {
            let mut s = Server::new(registry(), write);
            s.add_document(91, "D".into(), &data, editable);
            let mut t = first(&s);
            t.version = 1;
            assert!(s.inspect(&w, t, 0).is_err());
            let a = s.inspect(&w, first(&s), 0).unwrap();
            assert!(a.calls.is_empty());
            assert_eq!(a.values["count"], Value::Int(4));
            let result = s.patch(
                &mut w,
                a.target.clone(),
                a.revision,
                &[set("count", Value::Int(6))],
            );
            if !(write && editable) {
                assert!(result.is_err());
                continue;
            }
            let Update::Draft { id, data: next } = result.unwrap() else {
                panic!()
            };
            assert_eq!(id, 91);
            assert_eq!(next["Sensor"]["count"], "6");
            assert_eq!(next["Sensor"]["$version"], "2");
            assert!(next.contains_key("Opaque"));
            assert_eq!(
                s.inspect(&w, a.target, 0).unwrap().values["count"],
                Value::Int(4)
            );
        }
    }
    #[test]
    fn oversized_method_reply_leaves_the_world_and_subscription_intact() {
        let (mut w, id, mut s, a) = fixture();
        s.registry
            .register_method::<Sensor, (), ()>("Sensor", "expand", &[], |v, ()| {
                v.name = "x".repeat(MAX_TEXT + 1);
                Ok(())
            })
            .unwrap();
        let a = s.inspect(&w, a.target, 0).unwrap();
        let cursor = w.revision();
        assert!(
            s.invoke(&mut w, a.target, a.revision, "expand", &[])
                .is_err()
        );
        assert_eq!(cursor, w.revision());
        assert_eq!(w.get::<Sensor>(id).unwrap().name, "");
        assert_eq!(s.active.as_ref().unwrap().revision, a.revision);
    }
    #[test]
    fn mixed_secondary_edits_are_atomic_and_history_never_crosses_simulation_ticks() {
        let (mut w, id, mut s, a) = fixture();
        let other = w.spawn((Sensor {
            raw: 5,
            hidden: 4,
            samples: vec![8],
            ..Default::default()
        },));
        s.sync(&w, |_| Some("S".into()));
        s.enable_history();
        let t = Target {
            object: s.handle(other).unwrap(),
            ..a.target.clone()
        };
        let targets = [a.target, t];
        let page = s.inspect_many(&w, &targets, 0).unwrap();
        assert!(page.mixed.contains(&"count".into()));
        assert!(!page.values.contains_key("samples[1]"));
        assert!(page.calls.is_empty());
        assert!(
            s.patch(
                &mut w,
                targets[0].clone(),
                page.revision,
                &[set("count", Value::Int(2))]
            )
            .is_err()
        );
        let before = w.revision();
        assert!(
            s.patch_targets(
                &mut w,
                &targets,
                page.revision,
                &[
                    set("count", Value::Int(2)),
                    Edit::Remove {
                        path: "samples.len".into(),
                        index: 1
                    }
                ]
            )
            .is_err()
        );
        assert_eq!(w.revision(), before);
        w.get_mut::<Sensor>(other).unwrap().raw = 7;
        assert!(
            s.patch_targets(
                &mut w,
                &targets,
                page.revision,
                &[set("count", Value::Int(1))]
            )
            .is_err()
        );
        let Some(Change::Values {
            revision, mixed, ..
        }) = s.view(&w, 1, 2, String::new(), false).change
        else {
            panic!()
        };
        assert!(mixed.contains(&"count".into()));
        let Update::Live { inspector, .. } = s
            .patch_targets(&mut w, &targets, revision, &[set("count", Value::Int(4))])
            .unwrap()
        else {
            panic!()
        };
        assert!(!inspector.mixed.contains(&"count".into()));
        assert_eq!(w.get::<Sensor>(id).unwrap().raw, 4);
        assert_eq!(w.get::<Sensor>(other).unwrap().raw, 4);
        let point = s.timeline(&w).unwrap();
        assert!(point.undo && !point.redo);
        s.travel(&mut w, s.world, point.revision, false).unwrap();
        assert_eq!(w.get::<Sensor>(id).unwrap().raw, 0);
        assert_eq!(w.get::<Sensor>(other).unwrap().raw, 7);
        assert_eq!(w.get::<Sensor>(other).unwrap().hidden, 4);
        assert!(s.travel(&mut w, s.world, point.revision, true).is_err());
        let redo = s.timeline(&w).unwrap();
        s.travel(&mut w, s.world, redo.revision, true).unwrap();
        assert_eq!(w.get::<Sensor>(other).unwrap().raw, 4);
        let point = s.timeline(&w).unwrap();
        w.get_mut::<Sensor>(other).unwrap().raw = 9;
        assert!(s.travel(&mut w, s.world, point.revision, false).is_err());
        assert!(!s.timeline(&w).unwrap().undo);
        assert_eq!(w.get::<Sensor>(other).unwrap().raw, 9);
    }
    #[test]
    fn batch_documents_are_unpublished_until_all_targets_validate() {
        let mut s = Server::new(registry(), true);
        let mut w = World::new();
        let data = ComponentData::from([(
            "Sensor".into(),
            Fields::from([("$version".into(), "2".into())]),
        )]);
        s.add_document(17, "A".into(), &data, true);
        s.add_document(29, "B".into(), &data, true);
        let t = first(&s);
        let targets = [t.clone(), Target { object: 2, ..t }];
        let page = s.inspect_many(&w, &targets, 0).unwrap();
        let Update::Drafts(drafts) = s
            .patch_targets(
                &mut w,
                &targets,
                page.revision,
                &[set("count", Value::Int(9))],
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(drafts.iter().map(|v| v.0).collect::<Vec<_>>(), [17, 29]);
        assert!(
            drafts
                .iter()
                .all(|(_, fields)| fields["Sensor"]["count"] == "9")
        );
        assert_eq!(
            s.inspect_many(&w, &targets, 0).unwrap().values["count"],
            Value::Int(0)
        );
    }
    #[test]
    fn hierarchy_rejects_stale_catalogs_cycles_and_private_links() {
        let (mut w, id, mut s, _) = fixture();
        let b = w.spawn((Sensor::default(),));
        let private = w.spawn((Sensor::default(),));
        s.sync(&w, |e| (e != private).then(|| "N".into()));
        s.enable_history();
        let x = s.handle(id).unwrap();
        let y = s.handle(b).unwrap();
        let catalog = s.catalog;
        assert!(s.relink(&mut w, s.world, catalog, &[x], Some(y)).unwrap());
        s.sync_structure(&w, |e| (e != private).then(|| "N".into()));
        assert_ne!(catalog, s.catalog);
        assert!(s.relink(&mut w, s.world, catalog, &[x], None).is_err());
        assert!(s.relink(&mut w, s.world, s.catalog, &[y], Some(x)).is_err());
        assert_eq!(w.parent(id), Some(b));
        w.set_parent(b, Some(private)).unwrap();
        s.sync_structure(&w, |e| (e != private).then(|| "N".into()));
        assert!(s.relink(&mut w, s.world, s.catalog, &[y], None).is_err());
        assert_eq!(w.parent(b), Some(private));
    }
    #[test]
    fn page_boundary_and_unsubscribe_limit_observation() {
        let (mut w, id, mut s, a) = fixture();
        for _ in 0..PAGE {
            w.spawn((Sensor::default(),));
        }
        s.sync(&w, |_| Some("S".into()));
        assert_eq!(s.live_nodes(&w).len(), PAGE + 1);
        w.get_mut::<Sensor>(id).unwrap().samples = vec![0; 30];
        let page = s.inspect(&w, a.target.clone(), PAGE as u32).unwrap();
        assert_eq!(page.fields.len(), PAGE);
        assert!(
            s.patch(
                &mut w,
                a.target,
                page.revision,
                &[set("count", Value::Int(2))]
            )
            .is_err()
        );
        s.unsubscribe();
        w.get_mut::<Sensor>(id).unwrap().raw = 1;
        assert!(s.view(&w, 1, 1, String::new(), false).change.is_none());
    }
}
