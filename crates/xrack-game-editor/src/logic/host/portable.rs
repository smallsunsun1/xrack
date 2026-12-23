//! Binding surface for generated, statically linked AOT actors. The generated
//! Rust owns all expressions, branches, callback bodies and signal delivery.
use super::super::{fields::Access, ports::Port};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    io,
    rc::Rc,
};
use xrack_runtime::{Connection, Signal, Value};

pub struct Property {
    pub name: String,
    pub visibility: String,
}
#[derive(Default)]
pub struct Script {
    pub requests: Vec<Access>,
    pub outputs: BTreeSet<String>,
    pub ports: BTreeMap<String, Port>,
    pub properties: Vec<Property>,
}
pub struct StoredScalar {
    get: Box<dyn Fn() -> Value>,
    set: Box<dyn Fn(Value) -> io::Result<()>>,
}
impl StoredScalar {
    pub fn new(
        get: impl Fn() -> Value + 'static,
        set: impl Fn(Value) -> io::Result<()> + 'static,
    ) -> Self {
        Self {
            get: Box::new(get),
            set: Box::new(set),
        }
    }
    pub(super) fn capture(&self) -> io::Result<Value> {
        Ok((self.get)())
    }
    pub(super) fn restore(&self, value: Value) -> io::Result<()> {
        (self.set)(value)
    }
}
type Callback = Box<dyn FnMut(&[Value]) -> Result<Option<Value>, String>>;
type Entry = Box<dyn Fn(&[Value]) -> io::Result<()>>;
#[derive(Clone, Default)]
pub struct Host {
    callbacks: Rc<RefCell<BTreeMap<String, Callback>>>,
    outputs: Rc<RefCell<BTreeMap<String, Signal<Vec<Value>>>>>,
    error: Rc<RefCell<Option<String>>>,
}
impl Host {
    pub fn call(&self, name: &str, arguments: &[Value]) -> Option<Value> {
        let mut calls = self.callbacks.borrow_mut();
        match calls
            .get_mut(name)
            .ok_or_else(|| format!("Missing actor callback {name}"))
            .and_then(|c| c(arguments))
        {
            Ok(value) => value,
            Err(e) => {
                self.error.replace(Some(e));
                None
            }
        }
    }
    pub fn emit(&self, name: &str, arguments: Vec<Value>) {
        if let Some(output) = self.outputs.borrow().get(name)
            && let Err(e) = output.emit(&arguments)
        {
            self.error.replace(Some(e.to_string()));
        }
    }
}
#[derive(Default)]
pub struct Instance {
    pub host: Host,
    pub slots: Vec<Connection>,
    entries: BTreeMap<String, Entry>,
}
impl Instance {
    pub fn entry(&mut self, name: &str, f: impl Fn(&[Value]) -> io::Result<()> + 'static) {
        self.entries.insert(name.into(), Box::new(f));
    }
    pub(crate) fn connect(
        &self,
        name: &str,
        slot: impl Fn(&[Value]) + 'static,
    ) -> io::Result<Connection> {
        let mut outputs = self.host.outputs.borrow_mut();
        Ok(outputs
            .entry(name.into())
            .or_default()
            .receiver()
            .connect(move |v| slot(v)))
    }
    pub(crate) fn on_mut(
        &self,
        name: &str,
        callback: impl FnMut(&[Value]) -> Result<Option<Value>, String> + 'static,
    ) -> io::Result<()> {
        if self
            .host
            .callbacks
            .borrow_mut()
            .insert(name.into(), Box::new(callback))
            .is_some()
        {
            return Err(io::Error::other("Duplicate actor callback"));
        }
        Ok(())
    }
    pub(super) fn invoke(&self, name: &str, args: &[Value]) -> io::Result<()> {
        self.entries
            .get(name)
            .ok_or_else(|| io::Error::other(format!("Missing actor entry {name}")))?(args)
    }
    pub(super) fn emit_signal(&self, name: &str, args: &[Value]) -> io::Result<()> {
        self.invoke(name, args)
    }
    pub(super) fn take_error(&self) -> Option<String> {
        self.host.error.take()
    }
}

pub type Factory = fn() -> (Script, Instance, Vec<StoredScalar>);
thread_local! {static FACTORIES:RefCell<BTreeMap<&'static str, Factory>>=RefCell::new(BTreeMap::new());}
/// Register exact compiled source identity. Data downloaded with a project
/// can only select a linked factory. It never supplies a function address.
pub fn register(source: &'static str, factory: Factory) {
    FACTORIES.with_borrow_mut(|f| {
        f.insert(source, factory);
    });
}
pub(super) fn instantiate(source: &str) -> io::Result<(Script, Instance, Vec<StoredScalar>)> {
    let factory = FACTORIES
        .with_borrow(|f| f.get(source).copied())
        .ok_or_else(|| io::Error::other("This actor was not compiled into the player"))?;
    Ok(factory())
}
