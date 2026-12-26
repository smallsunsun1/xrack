//! The interpreter executes actor expressions and branches. Compiled programs
//! are reusable. Stored values live with the owning entity across debug sessions.
#[cfg(not(target_arch = "wasm32"))]
mod cache;
mod storage;
#[cfg(not(target_arch = "wasm32"))]
use super::{
    script::Script,
    source::{FILE, Projection},
};
pub(crate) use storage::Memory;
#[cfg(target_arch = "wasm32")]
pub mod portable;
#[cfg(target_arch = "wasm32")]
use portable::{Instance, Script};
#[cfg(target_arch = "wasm32")]
const FILE: &str = "actor.xr";
pub use storage::{ActorDefault, ActorInputs};
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
use super::{
    ActorSource, NAME,
    fields::{self, Access, Change, Frame},
    invalid,
    ports::Endpoint,
};
#[cfg(not(target_arch = "wasm32"))]
pub use cache::{
    ScriptCacheStats, ScriptPreparation, clear_script_cache, prepare_scripts, script_cache_stats,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io,
    rc::Rc,
};
use xrack_ecs::{Entity, Registry, World};
use xrack_game::{
    combat::Vitals,
    map::{Placement, WorldMap},
};
#[cfg(not(target_arch = "wasm32"))]
use xrack_interpreter::{
    Instance, Program,
    debugger::{Action, Debugger},
};
use xrack_runtime::{Connection, Value};

#[derive(Clone, Copy, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub drive: Option<[i32; 2]>,
    pub pose: Option<(i32, i32)>,
    pub tilt: Option<(i32, i32)>,
}
impl Output {
    pub fn apply(self, mut value: crate::play::Appearance) -> crate::play::Appearance {
        if let Some((yaw, scale)) = self.pose {
            value.yaw = yaw;
            value.spin = 0;
            value.scale = scale;
        }
        if let Some((pitch, roll)) = self.tilt {
            value.pitch = pitch;
            value.roll = roll;
        }
        value
    }
}
#[derive(serde::Serialize)]
#[cfg(not(target_arch = "wasm32"))]
pub struct Stop {
    pub line: usize,
    pub column: usize,
    pub frames: Vec<String>,
    pub callers: Vec<(usize, usize)>,
    pub locals: Vec<(String, String)>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Stop {
    pub fn matches(&self, node: &super::source::Node) -> bool {
        self.line == node.span.line && self.column == node.span.column
    }
    pub fn highlights(&self, node: &super::source::Node) -> bool {
        self.matches(node) || self.callers.contains(&(node.span.line, node.span.column))
    }
}
#[derive(Default)]
#[cfg(not(target_arch = "wasm32"))]
pub struct Trace {
    /// In emission order, only collected for an explicitly traced actor.
    pub emissions: Vec<(String, Vec<String>)>,
    pub omitted: usize,
    pub entry: Option<String>,
    pub steps: Vec<Stop>,
    pub output: Output,
    pub fields: Vec<String>,
}

struct Binding {
    storage: Vec<storage::Slot>,
    instance: Instance,
    _slots: Vec<Connection>,
    requests: Vec<Access>,
    methods: Vec<Endpoint>,
    events: Vec<Endpoint>,
    fields: Rc<RefCell<Frame>>,
    signals: Rc<Cell<Output>>,
}
impl Binding {
    #[cfg(not(target_arch = "wasm32"))]
    fn new(
        doc: &Projection,
        reg: &Registry,
        trace: Option<Rc<RefCell<Trace>>>,
    ) -> io::Result<Self> {
        if trace.is_none() {
            return Self::cached(&doc.text, reg);
        }
        let script = Script::parse(&doc.text)?;
        let program = Self::compile(&script, trace.clone())?;
        let mut binding = Self::bind(&script, reg, &program)?;
        if let Some(log) = trace {
            for (name, _) in binding.instance.signals() {
                let key = name.to_owned();
                let sink = log.clone();
                let slot = binding
                    .instance
                    .connect(name, move |args| {
                        let mut trace = sink.borrow_mut();
                        if trace.emissions.len() >= 128 {
                            trace.omitted += 1;
                            return;
                        }
                        let values = args
                            .iter()
                            .take(16)
                            .map(|value| {
                                fields::display(value)
                                    .unwrap_or_else(|| "…".into())
                                    .chars()
                                    .take(128)
                                    .collect()
                            })
                            .collect();
                        trace.emissions.push((key.clone(), values));
                    })
                    .map_err(io::Error::other)?;
                binding._slots.push(slot);
            }
        }
        Ok(binding)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn cached(source: &str, reg: &Registry) -> io::Result<Self> {
        let prepared = cache::program(source)?;
        Self::bind(&prepared.doc, reg, &prepared.program)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn compile(doc: &Script, trace: Option<Rc<RefCell<Trace>>>) -> io::Result<Program> {
        let ast =
            xrack_compiler::parse_document(&doc.text, FILE, Some(&[])).map_err(io::Error::other)?;
        let fields = doc
            .properties
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        let (module, _) =
            xrack_compiler::prepare_host_storage(&ast, FILE, Some(&[]), "ActorLogic", &fields)
                .map_err(io::Error::other)?;
        // Actor graphs can select and compare short messages. Check the
        // typed expression rather than rejecting numeric + in mixed scripts.
        // Concatenating repeated local strings could expand exponentially
        // before reaching the bounded host interface.
        {
            use xrack_compiler::mlir::OperationKind;
            let mut work: Vec<_> = module.operations().collect();
            while let Some(op) = work.pop() {
                if matches!(op.kind(), OperationKind::Concat | OperationKind::Binary)
                    && op
                        .result(0)
                        .is_some_and(|r| matches!(r.xr_type(), Ok(xrack_parser::ast::Type::String)))
                {
                    return Err(io::Error::other(format!(
                        "L{} · Use literals or select existing strings in actor graphs",
                        op.span().line
                    )));
                }
                work.extend(op.children());
            }
        }
        let program = if let Some(log) = trace {
            let debug = Rc::new(Debugger::new(move |_, stop| {
                if let Some(loc) = stop.frames.first().and_then(|f| f.location.as_ref()) {
                    log.borrow_mut().steps.push(Stop {
                        line: loc.line,
                        column: loc.column,
                        callers: stop
                            .frames
                            .iter()
                            .skip(1)
                            .take(31)
                            .filter_map(|f| f.location.as_ref().map(|l| (l.line, l.column)))
                            .collect(),
                        frames: stop
                            .frames
                            .iter()
                            .take(32)
                            .map(|frame| match &frame.location {
                                Some(l) => format!("{}  L{}:{}", frame.name, l.line, l.column),
                                None => frame.name.clone(),
                            })
                            .collect(),
                        locals: stop.locals,
                    });
                }
                Action::Continue
            }));
            let (program, _) =
                Program::from_module_for_debugging(&module, FILE, None, debug.clone())
                    .map_err(io::Error::other)?;
            debug.set_breakpoints(debug.locations());
            program
        } else {
            Program::from_module(&module).map_err(io::Error::other)?
        };
        Ok(program)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn bind(doc: &Script, reg: &Registry, program: &Program) -> io::Result<Self> {
        let names: Vec<_> = doc.properties.iter().map(|p| p.name.as_str()).collect();
        let (instance, slots) = program
            .create_with_storage("ActorLogic", &names)
            .map_err(io::Error::other)?;
        Self::attach(doc, reg, instance, slots)
    }
    #[cfg(target_arch = "wasm32")]
    fn cached(source: &str, reg: &Registry) -> io::Result<Self> {
        let (doc, instance, slots) = portable::instantiate(source)?;
        Self::attach(&doc, reg, instance, slots)
    }
    fn attach(
        doc: &Script,
        reg: &Registry,
        instance: Instance,
        slots: Vec<storage::StoredScalar>,
    ) -> io::Result<Self> {
        let storage = storage::Slot::bind(doc, slots)?;
        let signals = Rc::new(Cell::new(Output::default()));
        let out = signals.clone();
        let mut slots = Vec::new();
        if doc.outputs.contains("pose") {
            slots.push(
                instance
                    .connect("pose", move |args| {
                        if let [Value::Int(yaw), Value::Int(scale)] = args {
                            let mut value = out.get();
                            value.pose = Some(((yaw % 360) as i32, (*scale).clamp(25, 300) as i32));
                            out.set(value);
                        }
                    })
                    .map_err(io::Error::other)?,
            );
        }
        let out = signals.clone();
        if doc.outputs.contains("tilt") {
            slots.push(
                instance
                    .connect("tilt", move |args| {
                        if let [Value::Int(pitch), Value::Int(roll)] = args {
                            let mut value = out.get();
                            value.tilt = Some((
                                (*pitch).clamp(-180, 180) as i32,
                                (*roll).clamp(-180, 180) as i32,
                            ));
                            out.set(value);
                        }
                    })
                    .map_err(io::Error::other)?,
            );
        }
        let out = signals.clone();
        if doc.outputs.contains("drive") {
            slots.push(
                instance
                    .connect("drive", move |args| {
                        if let [Value::Int(vx), Value::Int(vz)] = args {
                            let mut value = out.get();
                            value.drive = Some([*vx, *vz].map(|v| v.clamp(-8, 8) as i32));
                            out.set(value);
                        }
                    })
                    .map_err(io::Error::other)?,
            );
        }
        let fields = Rc::new(RefCell::new(Frame::default()));
        slots.extend(fields::bind(&instance, &doc.requests, &fields)?);
        let mut methods = Vec::new();
        let mut events = Vec::new();
        for port in doc.ports.values().filter(|p| !p.pure) {
            let target = Endpoint::resolve(reg, port)?;
            if port.event {
                events.push(target);
            } else {
                fields::bind_method(&instance, &target, &fields)?;
                methods.push(target);
            }
        }
        Ok(Self {
            instance,
            storage,
            signals,
            fields,
            requests: doc.requests.clone(),
            _slots: slots,
            methods,
            events,
        })
    }
    fn invoke(
        &self,
        tick: Option<(i64, i64, u8)>,
        events: &[Delivery],
        inputs: Frame,
    ) -> io::Result<(Output, Frame)> {
        self.run(tick, events, inputs, |_, _| {})
    }
    fn run(
        &self,
        tick: Option<(i64, i64, u8)>,
        events: &[Delivery],
        inputs: Frame,
        mut observe: impl FnMut(&str, &[Value]),
    ) -> io::Result<(Output, Frame)> {
        self.fields.replace(inputs);
        self.signals.set(Output::default());
        if let Some((last, hp, count)) = tick {
            for frame in last.saturating_sub(i64::from(count) - 1)..=last {
                let args = [Value::Int(frame), Value::Int(hp)];
                self.instance
                    .invoke("tick", &args)
                    .map_err(io::Error::other)?;
                if let Some(e) = self.instance.take_error() {
                    return Err(io::Error::other(e));
                }
                observe("tick", &args);
            }
        }
        for (name, args) in events {
            if self.events.iter().any(|e| e.port.name == *name) {
                self.instance
                    .emit_signal(name, args)
                    .map_err(io::Error::other)?;
                if let Some(e) = self.instance.take_error() {
                    return Err(io::Error::other(e));
                }
                observe(name, args);
            }
        }
        let mut fields = self.fields.take();
        fields.finish()?;
        Ok((self.signals.take(), fields))
    }
}

type Delivery = (String, Vec<Value>);
#[cfg(not(target_arch = "wasm32"))]
pub fn preview(
    doc: &Projection,
    selected: usize,
    input: [String; 2],
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    live: Option<&crate::play::Session>,
) -> io::Result<Trace> {
    let trace = Rc::new(RefCell::new(Trace::default()));
    super::ports::validate(doc, reg, map, id)?;
    let binding = Binding::new(doc, reg, Some(trace.clone()))?;
    let live_entity = live.and_then(|s| s.entity(id).map(|e| (&s.runtime.app.world, e)));
    let inputs = crate::play::read::<ActorInputs>(map, id, "ActorInputs");
    binding.restore_storage(
        live_entity.and_then(|(w, e)| w.get::<Memory>(e)),
        inputs.as_ref(),
        true,
    )?;
    let rows = if doc.requests.is_empty() {
        Vec::new()
    } else {
        fields::catalog_for(reg, map, id, live, &doc.requests)?
    };
    let mut values = Frame::preview(&doc.requests, &rows)?;
    let mut slots = BTreeMap::new();
    for method in &binding.methods {
        let target = method.target(reg, map, id)?;
        let owner = method.native.owner();
        let key = (target, owner);
        let slot = if let Some(index) = slots.get(&key) {
            *index
        } else {
            let receiver = if let Some(s) = live {
                method.native.receiver(
                    &s.runtime.app.world,
                    s.entity(target)
                        .ok_or_else(|| invalid("Missing live object"))?,
                )
            } else {
                let data = map
                    .scene
                    .components(target)
                    .and_then(|c| c.get(owner))
                    .ok_or_else(|| invalid("Missing method component"))?;
                method.native.preview(reg, data)
            }
            .map_err(io::Error::other)?;
            let index = values.receivers.len();
            values.receivers.push(receiver);
            slots.insert(key, index);
            index
        };
        values.routes.insert(method.owner(), slot);
    }
    for request in binding.requests.iter().filter(|r| r.via.is_none()) {
        if let Some(slot) = slots.get(&(id, request.owner.as_str())) {
            values.routes.insert(request.owner.clone(), *slot);
        }
    }
    let (output, fields) = if let Some(event) = doc.event(selected) {
        binding.invoke(
            None,
            &[(event.name.clone(), event.arguments(input)?)],
            values,
        )?
    } else {
        let number = |s: &str| {
            s.trim()
                .parse::<u32>()
                .map(i64::from)
                .map_err(|_| invalid("Frame and health must be nonnegative integers"))
        };
        binding.invoke(
            Some((number(&input[0])?, number(&input[1])?, 1)),
            &[],
            values,
        )?
    };
    let mut result = trace.take();
    result.entry = doc.event(selected).map(|p| p.name.clone());
    // Host callback dispatch can stop at a declaration. The graph exposes
    // only the statements in tick, so only retain stops with a visible card.
    result
        .steps
        .retain(|stop| doc.nodes.iter().skip(1).any(|n| stop.matches(n)));
    result.fields = fields.inspect(reg, map, id)?;
    result.output = output;
    Ok(result)
}

struct Evaluation {
    storage: xrack_ecs::Commands,
    #[cfg(not(target_arch = "wasm32"))]
    samples: Vec<(u32, Entity, live::Sample)>,
    outputs: BTreeMap<u32, Output>,
    edits: Vec<(Entity, Change)>,
    pending: xrack_ecs::Commands,
}
#[derive(Default)]
pub struct Actors {
    reads: fields::ReadCache,
    #[cfg(not(target_arch = "wasm32"))]
    pub preparation: ScriptPreparation,
    #[cfg(not(target_arch = "wasm32"))]
    pub monitor: live::Monitor,
    bindings: BTreeMap<String, Binding>,
    events: BTreeMap<String, xrack_ecs::Callable>,
    pub(crate) outputs: BTreeMap<u32, Output>,
}
impl Actors {
    pub fn load(map: &WorldMap, reg: &Registry) -> io::Result<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        let before = script_cache_stats();
        let mut actors = Self::default();
        let mut shared = BTreeMap::new();
        for obj in &map.objects {
            if map
                .scene
                .components(obj.id)
                .is_some_and(|c| c.contains_key(NAME))
            {
                let asset = crate::play::read::<ActorSource>(map, obj.id, NAME)
                    .ok_or_else(|| invalid("Cannot read XRack Source"))?;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    actors.preparation.actors += 1;
                }
                if !asset.shared.is_empty() {
                    let first = shared
                        .entry(asset.shared.clone())
                        .or_insert_with(|| asset.source.clone());
                    if first != &asset.source {
                        return Err(io::Error::other(format!(
                            "Shared blueprint {} instance sources differ. Reapply or make independent",
                            asset.shared
                        )));
                    }
                }
                if !actors.bindings.contains_key(&asset.source) {
                    if actors.bindings.len() >= 256 {
                        return Err(invalid(
                            "A scene supports up to 256 distinct XRack actor sources",
                        ));
                    }
                    let binding = Binding::cached(&asset.source, reg)
                        .map_err(|e| io::Error::other(format!("#{} · {FILE} · {e}", obj.id)))?;
                    for event in &binding.events {
                        actors
                            .events
                            .insert(event.native.name().into(), event.native.clone());
                    }
                    actors.bindings.insert(asset.source.clone(), binding);
                }
                let binding = &actors.bindings[&asset.source];
                if map
                    .scene
                    .components(obj.id)
                    .is_some_and(|d| d.contains_key("ActorInputs"))
                {
                    let inputs = crate::play::read::<ActorInputs>(map, obj.id, "ActorInputs")
                        .ok_or_else(|| invalid("Invalid ActorInputs"))?;
                    binding.restore_storage(None, Some(&inputs), false)?;
                }
                for endpoint in binding.methods.iter().chain(&binding.events) {
                    endpoint.target(reg, map, obj.id)?;
                }
                let requests = &binding.requests;
                if !requests.is_empty() {
                    fields::validate(
                        requests,
                        &fields::catalog_for(reg, map, obj.id, None, requests)?,
                    )
                    .map_err(|e| io::Error::other(format!("#{} · {e}", obj.id)))?;
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let after = script_cache_stats();
            actors.preparation.sources = actors.bindings.len();
            actors.preparation.compiled = after.compilations - before.compilations;
            actors.preparation.reused = after.hits - before.hits;
            actors.preparation.compile_ns = after.compile_ns - before.compile_ns;
        }
        Ok(actors)
    }
    pub fn listens(&self, name: &str) -> bool {
        self.events.contains_key(name)
    }
    pub fn update(
        &mut self,
        world: &mut World,
        frame: u64,
        reg: &Registry,
        commit: bool,
        layer: &xrack_game::map::ObjectLayer,
    ) -> io::Result<()> {
        if self.bindings.is_empty() {
            return Ok(());
        }
        let Evaluation {
            outputs,
            edits,
            mut pending,
            mut storage,
            #[cfg(not(target_arch = "wasm32"))]
            samples,
        } = self.evaluate(world, frame, reg, None, commit, layer)?;
        if commit && !edits.is_empty() {
            reg.patch_batch(
                world,
                edits
                    .iter()
                    .map(|(id, change)| (*id, change.owner.as_str(), change.edit())),
            )
            .map_err(|e| {
                io::Error::other(format!("Frame {frame} · ECS Field write rolled back · {e}"))
            })?;
        }
        if commit {
            pending.apply(world);
            storage.apply(world);
            #[cfg(not(target_arch = "wasm32"))]
            self.monitor.publish(samples, world, reg);
        }
        self.outputs = outputs;
        self.apply_motion(world);
        Ok(())
    }
    // During a reload, evaluate the proposed document before committing the
    // reflected field batch. Leave the last valid world intact on any error.
    pub fn reload(
        &mut self,
        world: &World,
        frame: u64,
        reg: &Registry,
        staged: &WorldMap,
        layer: &xrack_game::map::ObjectLayer,
    ) -> io::Result<xrack_ecs::Commands> {
        let next = self.evaluate(world, frame, reg, Some(staged), false, layer)?;
        self.outputs = next.outputs;
        Ok(next.storage)
    }
    fn evaluate(
        &mut self,
        world: &World,
        frame: u64,
        reg: &Registry,
        staged: Option<&WorldMap>,
        deliver: bool,
        layer: &xrack_game::map::ObjectLayer,
    ) -> io::Result<Evaluation> {
        // Resolve all handles before invoking any component. One isolated
        // receiver per (generation, component) preserves read-after-write and
        // prevents a second caller from staging a stale clone over the first.
        self.reads.reconcile(world);
        let mut actors = Vec::new();
        let mut slots = BTreeMap::new();
        let mut receivers = Vec::new();
        let mut subscriptions = BTreeMap::<(Entity, &str), Vec<(Entity, &str)>>::new();
        let resolve = |entity, via: &Option<(String, String)>| -> io::Result<Entity> {
            let Some((component, path)) = via else {
                return Ok(entity);
            };
            let record = reg
                .inspect_live(world, entity, component)
                .map_err(io::Error::other)?;
            let key = super::ports::reference(&record, component, path)?;
            layer
                .entity(key)
                .filter(|e| world.contains(*e))
                .ok_or_else(|| io::Error::other(format!("Target #{key} Detached")))
        };
        for (entity, source) in world.query::<ActorSource>() {
            let Some(p) = world.get::<Placement>(entity) else {
                continue;
            };
            let proposed = staged.and_then(|map| crate::play::read::<ActorSource>(map, p.id, NAME));
            let binding = self
                .bindings
                .get(&proposed.as_ref().unwrap_or(source).source)
                .ok_or_else(|| invalid("Compiled artifact not found XRack Component"))?;
            let mut input = Frame::live(
                &binding.requests,
                reg,
                world,
                entity,
                layer,
                &mut self.reads,
            )?;
            for method in &binding.methods {
                let to = resolve(entity, &method.via)?;
                let slot = match slots.entry((to, method.native.owner())) {
                    std::collections::btree_map::Entry::Occupied(e) => *e.get(),
                    std::collections::btree_map::Entry::Vacant(e) => {
                        let slot = receivers.len();
                        receivers.push(
                            method
                                .native
                                .receiver(world, to)
                                .map_err(io::Error::other)?,
                        );
                        e.insert(slot);
                        slot
                    }
                };
                input.routes.insert(method.owner(), slot);
            }
            if deliver {
                for event in &binding.events {
                    let to = resolve(entity, &event.via)?;
                    if event.via.is_some() {
                        reg.inspect_live(world, to, event.native.owner())
                            .map_err(io::Error::other)?;
                    }
                    subscriptions
                        .entry((to, event.native.name()))
                        .or_default()
                        .push((entity, &event.port.name));
                }
            }
            actors.push((p.id, entity, binding, input));
        }
        actors.sort_unstable_by_key(|a| a.0);
        let mut messages = BTreeMap::<Entity, Vec<Delivery>>::new();
        let mut ordered = Vec::new();
        if deliver {
            let indices: BTreeMap<_, _> = if self.events.values().any(|e| e.is_ordered_event()) {
                actors
                    .iter()
                    .enumerate()
                    .map(|(i, row)| (row.1, i))
                    .collect()
            } else {
                BTreeMap::new()
            };
            for (name, event) in &self.events {
                let mut invalid_event = false;
                let mut too_many = false;
                event.events(world, |sender, args| {
                    if let Some(subscribers) = subscriptions.get(&(sender, name.as_str())) {
                        if args.iter().any(|v| !v.valid()) {
                            invalid_event = true;
                            return;
                        }
                        for &(to, alias) in subscribers {
                            let delivery = || {
                                (
                                    alias.to_string(),
                                    args.iter().cloned().map(super::ports::from_host).collect(),
                                )
                            };
                            if event.is_ordered_event() {
                                if ordered.len() >= 16384 {
                                    too_many = true;
                                    return;
                                }
                                ordered.push((indices[&to], Some(delivery())));
                            } else {
                                messages.entry(to).or_default().push(delivery());
                            }
                        }
                    }
                });
                if too_many {
                    return Err(invalid("Ordered actor event budget exceeded"));
                }
                if invalid_event {
                    return Err(io::Error::other(format!(
                        "Invalid arguments for actor signal {name}"
                    )));
                }
            }
        }
        let mut pending = xrack_ecs::Commands::default();
        let mut storage = xrack_ecs::Commands::default();
        #[cfg(not(target_arch = "wasm32"))]
        let mut samples = Vec::new();
        let mut outputs = BTreeMap::new();
        let mut changes = Vec::new();
        // Run each tick once, then deliver ordered streams one invocation
        // at a time. A binding can be shared by many entities. Both the
        // per-actor frame and the scalar snapshot must survive interleaving.
        let mut snapshots = BTreeMap::new();
        let ticks = (0..actors.len()).map(|i| (i, None));
        for (index, delivery) in ticks.chain(ordered) {
            let (id, entity, binding, slot) = &mut actors[index];
            let (id, entity, binding) = (*id, *entity, *binding);
            let mut input = std::mem::take(slot);
            for request in binding.requests.iter().filter(|r| r.via.is_none()) {
                if let Some(slot) = slots.get(&(entity, request.owner.as_str())) {
                    input.routes.insert(request.owner.clone(), *slot);
                }
            }
            input.receivers = receivers;
            let hp = world
                .resource::<crate::play::HostHealth>()
                .and_then(|r| r.0.get(&id).copied())
                .unwrap_or_else(|| {
                    world
                        .get::<Vitals>(entity)
                        .map_or(100, |v| i64::from(v.health))
                });
            let events = if let Some(event) = delivery.as_ref() {
                std::slice::from_ref(event)
            } else {
                messages.get(&entity).map(Vec::as_slice).unwrap_or_default()
            };
            let local = xrack_game::play::LocalStep::frame(world, entity, frame);
            let tick = (delivery.is_none() && xrack_game::play::LocalStep::active(world, entity))
                .then_some((
                    local as i64,
                    hp,
                    xrack_game::play::LocalStep::count(world, entity),
                ));
            #[cfg(not(target_arch = "wasm32"))]
            let track = self.monitor.track(id).filter(|_| deliver);
            #[cfg(not(target_arch = "wasm32"))]
            let active = track.map_or(binding, |track| &track.program.binding);
            #[cfg(target_arch = "wasm32")]
            let active = binding;
            let prior = snapshots
                .get(&entity)
                .or_else(|| world.get::<Memory>(entity));
            let overrides = world.get::<ActorInputs>(entity);
            active.restore_storage(prior, overrides, staged.is_some())?;
            // A checkpoint already includes the final commands for this tick.
            // Re-evaluation could advance the actor twice during restore.
            if !deliver
                && staged.is_none()
                && let Some(memory) = prior
            {
                outputs.insert(id, memory.output());
                receivers = input.receivers;
                continue;
            }
            // Capture the migrated values before previewing the current tick.
            // Publish them only with a successful reload and its new outputs.
            let migrated = if staged.is_some() && !active.storage.is_empty() {
                Some(active.checkpoint_storage(Output::default())?)
            } else {
                None
            };
            #[cfg(not(target_arch = "wasm32"))]
            let (output, fields) = if let Some(track) = track {
                track.begin(&mut input);
                track
                    .program
                    .binding
                    .run(tick, events, input, |name, args| {
                        samples.push((id, entity, track.capture(frame, name, args)));
                    })?
            } else {
                active.invoke(tick, events, input)?
            };
            #[cfg(target_arch = "wasm32")]
            let (output, fields) = active.invoke(tick, events, input)?;
            let mut fields = fields;
            let mut output = output;
            // A skipped local pulse keeps the last pose and drive. Explicit
            // signals can still replace individual channels while paused.
            if tick.is_none()
                && let Some(previous) = outputs
                    .get(&id)
                    .copied()
                    .or_else(|| prior.map(Memory::output))
                    .or_else(|| self.outputs.get(&id).copied())
            {
                output.pose = output.pose.or(previous.pose);
                output.tilt = output.tilt.or(previous.tilt);
                output.drive = output.drive.or(previous.drive);
            }
            if let Some(mut memory) = migrated {
                memory.update_output(output);
                storage.insert(entity, memory);
            } else if staged.is_some() && prior.is_some() {
                storage.remove::<Memory>(entity);
            } else if deliver
                && (!active.storage.is_empty() || world.has::<xrack_game::play::LocalStep>(entity))
            {
                snapshots.insert(entity, active.checkpoint_storage(output)?);
            }
            receivers = std::mem::take(&mut fields.receivers);
            changes.extend(fields.changes.drain(..).map(|change| (entity, change)));
            *slot = fields;
            if output.drive.is_some() && !world.has::<crate::play::Drive>(entity) {
                return Err(io::Error::other(format!(
                    "#{} · drive Select a root without other motors or colliders",
                    id
                )));
            }
            outputs.insert(id, output);
        }
        for (entity, memory) in snapshots {
            if Some(&memory) != world.get::<Memory>(entity) {
                storage.insert(entity, memory);
            }
        }
        for receiver in receivers {
            receiver.stage(&mut pending);
        }
        Ok(Evaluation {
            storage,
            #[cfg(not(target_arch = "wasm32"))]
            samples,
            outputs,
            edits: changes,
            pending,
        })
    }
    pub fn apply_motion(&self, world: &mut World) {
        if self.bindings.is_empty() {
            return;
        }
        for (_, drive, placement) in world.join_mut::<crate::play::Drive, Placement>() {
            drive.0 = self
                .outputs
                .get(&placement.id)
                .and_then(|output| output.drive)
                .unwrap_or_default();
        }
    }
    pub fn get(&self, id: u32) -> Option<Output> {
        self.outputs.get(&id).copied()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn check_source(source: &str) -> io::Result<()> {
    cache::program(source).map(drop)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn validate_inputs(doc: &Projection, reg: &Registry, inputs: &ActorInputs) -> io::Result<()> {
    Binding::new(doc, reg, None)?.restore_storage(None, Some(inputs), false)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn check(doc: &Projection, reg: &Registry) -> io::Result<()> {
    Binding::new(doc, reg, None).map(drop)
}
