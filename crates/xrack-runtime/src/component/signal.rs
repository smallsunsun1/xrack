//! Synchronous, typed UI signals. The sender owns slots. Receivers and
//! connections are weak so keeping them cannot keep a component alive.
use crate::WeakComponent;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignalError {
    #[error("cannot re-enter a signal while it is being delivered")]
    Reentrant,
}

/// Dropping this guard disconnects the slot. Store it for as long as needed.
#[must_use = "dropping the connection immediately disconnects the slot"]
pub struct Connection {
    connected: Box<dyn Fn() -> bool>,
    remove: Cell<Option<Box<dyn FnOnce()>>>,
}

impl Connection {
    fn inactive() -> Self {
        Self {
            connected: Box::new(|| false),
            remove: Cell::new(None),
        }
    }

    pub fn is_connected(&self) -> bool {
        (self.connected)()
    }

    pub fn disconnect(&self) {
        if let Some(remove) = self.remove.take() {
            remove();
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Weak identity for one scene or one use of a pooled entity. It is safe to
/// send this to a worker. Check it on the UI thread before committing a result.
#[derive(Clone)]
pub struct SceneToken(std::sync::Weak<()>);

impl SceneToken {
    /// Tokens from separate mounts must cancel independently, even when
    /// both request the same logical asset.
    pub fn same_scope(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }

    pub fn is_alive(&self) -> bool {
        self.0.strong_count() > 0
    }
}

/// Owns the subscriptions and resource leases for one scene or actor. Fields
/// drop in declaration order so stale work is invalidated before unmount.
#[derive(Default)]
pub struct SceneScope {
    lifetime: std::sync::Arc<()>,
    connections: Vec<Connection>,
    leases: Vec<Box<dyn std::any::Any>>,
}

impl SceneScope {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn token(&self) -> SceneToken {
        SceneToken(std::sync::Arc::downgrade(&self.lifetime))
    }

    /// Retain an RAII resource (for example an asset lease or a timer guard).
    pub fn retain<T: 'static>(&mut self, lease: T) {
        self.leases.push(Box::new(lease));
    }

    pub fn keep(&mut self, connection: Connection) {
        self.connections.push(connection);
    }

    pub fn active_count(&self) -> usize {
        self.connections.iter().filter(|c| c.is_connected()).count()
    }

    pub fn clear(&mut self) {
        self.lifetime = std::sync::Arc::new(());
        self.connections.clear();
        self.leases.clear();
    }
}

type Alive = Rc<dyn Fn() -> bool>;
type Slot<T> = Box<dyn Fn(&T)>;

struct Listener<T> {
    slot: Slot<T>,
    alive: Option<Alive>,
    enabled: Cell<bool>,
}

impl<T> Listener<T> {
    fn active(&self) -> bool {
        self.enabled.get() && self.alive.as_ref().is_none_or(|valid| valid())
    }
}

struct Listeners<T> {
    // Snapshot in O(1) per emission. Only mutations during delivery copy the list.
    list: RefCell<Rc<Vec<Rc<Listener<T>>>>>,
}

impl<T: 'static> Listeners<T> {
    fn remove(&self, listener: &Rc<Listener<T>>) {
        if listener.enabled.replace(false) {
            let mut list = self.list.borrow_mut();
            Rc::make_mut(&mut list).retain(|entry| !Rc::ptr_eq(entry, listener));
        }
    }

    fn insert(self: &Rc<Self>, slot: Slot<T>, alive: Option<Alive>) -> Connection {
        let listener = Rc::new(Listener {
            slot,
            alive,
            enabled: Cell::new(true),
        });
        let entry = Rc::downgrade(&listener);
        let active = entry.clone();
        let sender = Rc::downgrade(self);
        Rc::make_mut(&mut self.list.borrow_mut()).push(listener);
        Connection {
            connected: Box::new(move || active.upgrade().is_some_and(|entry| entry.active())),
            remove: Cell::new(Some(Box::new(move || {
                if let (Some(sender), Some(entry)) = (sender.upgrade(), entry.upgrade()) {
                    sender.remove(&entry);
                }
            }))),
        }
    }
}

/// An emitting endpoint. Creating an unobserved signal allocates no listener list.
/// Signals and their connection guards stay on their owning UI thread.
pub struct Signal<T> {
    listeners: OnceCell<Rc<Listeners<T>>>,
    emitting: Cell<bool>,
}

impl<T> Default for Signal<T> {
    fn default() -> Self {
        Self {
            listeners: OnceCell::new(),
            emitting: Cell::new(false),
        }
    }
}

struct Emitting<'a>(&'a Cell<bool>);
impl Drop for Emitting<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl<T: 'static> Signal<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn receiver(&self) -> SignalReceiver<T> {
        let listeners = self.listeners.get_or_init(|| {
            Rc::new(Listeners {
                list: RefCell::default(),
            })
        });
        let target = Rc::downgrade(listeners);
        SignalReceiver {
            register: Rc::new(move |slot, alive| match target.upgrade() {
                Some(state) => state.insert(slot, alive),
                None => Connection::inactive(),
            }),
        }
    }

    pub fn listener_count(&self) -> usize {
        self.listeners.get().map_or(0, |state| {
            let snapshot = state.list.borrow().clone();
            snapshot.iter().filter(|entry| entry.active()).count()
        })
    }

    pub fn emit(&self, event: &T) -> Result<(), SignalError> {
        self.try_emit_with(event, || Ok(()))
    }

    /// Generated handlers run first, within the same reentrancy guard.
    #[doc(hidden)]
    pub fn try_emit_with<E: From<SignalError>>(
        &self,
        event: &T,
        before: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        if self.emitting.replace(true) {
            return Err(SignalError::Reentrant.into());
        }
        let _reset = Emitting(&self.emitting);
        let snapshot = self
            .listeners
            .get()
            .map(|state| (state, state.list.borrow().clone()));
        before()?;
        if let Some((state, entries)) = snapshot {
            for entry in entries.iter() {
                if entry.active() {
                    (entry.slot)(event);
                }
                if entry.alive.is_some() && !entry.active() {
                    state.remove(entry);
                }
            }
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn emit_dsl(&self, name: &str, event: &T, before: impl FnOnce()) {
        if let Err(error) = self.try_emit_with::<SignalError>(event, || {
            before();
            Ok(())
        }) {
            tracing::error!(target: "xrack.signal", signal = name, %error, "signal delivery rejected");
        }
    }
}

type Register<T> = dyn Fn(Slot<T>, Option<Alive>) -> Connection;

/// A subscribe-only endpoint. Cloning it never grants permission to emit.
pub struct SignalReceiver<T> {
    register: Rc<Register<T>>,
}

impl<T> Clone for SignalReceiver<T> {
    fn clone(&self) -> Self {
        Self {
            register: self.register.clone(),
        }
    }
}

impl<T: 'static> SignalReceiver<T> {
    pub fn connect(&self, slot: impl Fn(&T) + 'static) -> Connection {
        (self.register)(Box::new(slot), None)
    }

    /// Deliver once, marking the connection inactive before invoking user code.
    pub fn connect_once(&self, slot: impl FnOnce(&T) + 'static) -> Connection {
        let slot = Cell::new(Some(slot));
        let active = Rc::new(Cell::new(true));
        let check = active.clone();
        (self.register)(
            Box::new(move |event| {
                active.set(false);
                if let Some(slot) = slot.take() {
                    slot(event);
                }
            }),
            Some(Rc::new(move || check.get())),
        )
    }

    pub fn connect_weak<R: 'static>(
        &self,
        receiver: Weak<R>,
        slot: impl Fn(&R, &T) + 'static,
    ) -> Connection {
        let owner = receiver.clone();
        (self.register)(
            Box::new(move |event| {
                if let Some(target) = receiver.upgrade() {
                    slot(&target, event);
                }
            }),
            Some(Rc::new(move || owner.strong_count() != 0)),
        )
    }

    pub fn connect_component<C: 'static>(
        &self,
        receiver: WeakComponent<C>,
        slot: impl Fn(&mut C, &T) + 'static,
    ) -> Connection {
        let owner = receiver.clone();
        (self.register)(
            Box::new(move |event| {
                if let Some(mut target) = receiver.upgrade() {
                    slot(&mut target, event);
                }
            }),
            Some(Rc::new(move || owner.upgrade().is_some())),
        )
    }

    /// Adapt an interpreter payload to the corresponding generated Rust type.
    #[doc(hidden)]
    pub fn project<U: 'static>(
        &self,
        decode: impl Fn(&T) -> Option<U> + 'static,
    ) -> SignalReceiver<U> {
        let register = self.register.clone();
        let decode = Rc::new(decode);
        SignalReceiver {
            register: Rc::new(move |slot, alive| {
                let decode = decode.clone();
                register(
                    Box::new(move |event| match decode(event) {
                        Some(value) => slot(&value),
                        None => {
                            tracing::error!(target: "xrack.signal", "signal payload does not match live schema")
                        }
                    }),
                    alive,
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_reset_invalidates_work_before_releasing_resources() {
        struct Guard(SceneToken, Rc<Cell<bool>>);
        impl Drop for Guard {
            fn drop(&mut self) {
                self.1.set(!self.0.is_alive());
            }
        }
        let mut scene = SceneScope::new();
        let dropped = Rc::new(Cell::new(false));
        let old = scene.token();
        scene.retain(Guard(old.clone(), dropped.clone()));
        scene.clear();
        assert!(dropped.get() && !old.is_alive());
        let fresh = scene.token();
        assert!(fresh.is_alive());
        drop(scene);
        assert!(!fresh.is_alive());
    }

    #[test]
    fn clearing_a_scene_skips_its_later_slots_and_does_not_capture_reused_entities() {
        let source = Signal::<i32>::new();
        let group = Rc::new(RefCell::new(SceneScope::new()));
        let calls = Rc::new(Cell::new(0));
        let before = group.clone();
        let _despawn = source.receiver().connect(move |id| {
            if *id == 1 {
                before.borrow_mut().clear();
            }
        });
        for _ in 0..2 {
            let hits = calls.clone();
            group
                .borrow_mut()
                .keep(source.receiver().connect(move |_| hits.set(hits.get() + 1)));
        }
        assert_eq!(group.borrow().active_count(), 2);
        source.emit(&1).unwrap();
        assert_eq!(calls.get(), 0);
        let hits = calls.clone();
        group
            .borrow_mut()
            .keep(source.receiver().connect(move |_| hits.set(hits.get() + 1)));
        source.emit(&2).unwrap();
        assert_eq!(calls.get(), 1);
        group.borrow_mut().clear();
        assert_eq!(source.listener_count(), 1);
    }

    #[test]
    fn changes_during_delivery_use_registration_order_and_live_membership() {
        let signal = Signal::new();
        let receiver = signal.receiver();
        let log = Rc::new(RefCell::new(Vec::new()));
        let next = Rc::new(RefCell::new(None::<Connection>));
        let first = receiver.connect({
            let log = log.clone();
            let next = next.clone();
            let rx = receiver.clone();
            move |value: &i32| {
                log.borrow_mut().push(*value);
                if *value == 1 {
                    next.borrow_mut().take();
                    let log = log.clone();
                    next.replace(Some(rx.connect(move |v| log.borrow_mut().push(v + 10))));
                }
            }
        });
        next.replace(Some(
            receiver.connect(|_| panic!("removed before delivery")),
        ));
        let once = receiver.connect_once({
            let log = log.clone();
            move |_| log.borrow_mut().push(9)
        });
        signal.emit(&1).unwrap();
        assert!(!once.is_connected());
        signal.emit(&2).unwrap();
        assert_eq!(*log.borrow(), [1, 9, 2, 12]);
        first.disconnect();
        first.disconnect();
        assert_eq!(signal.listener_count(), 1);
        drop(next);
        assert_eq!(signal.listener_count(), 0);
    }

    #[test]
    fn sender_and_receiver_lifetimes_are_independent() {
        struct Stats(Cell<i64>);
        impl Stats {
            fn damage(&self, amount: &i64) {
                self.0.set(self.0.get() + amount);
            }
        }
        let owner = Rc::new(Stats(Cell::new(0)));
        let source = Signal::new();
        let receiver = source.receiver();
        let weak = receiver.connect_weak(Rc::downgrade(&owner), Stats::damage);
        source.emit(&5).unwrap();
        assert_eq!(owner.0.get(), 5);
        drop(owner);
        assert!(!weak.is_connected());
        source.emit(&4).unwrap();
        assert_eq!(source.listener_count(), 0);
        let active = receiver.connect(|_| {});
        drop(source);
        assert!(!active.is_connected());
        assert!(!receiver.connect(|_| {}).is_connected());
    }

    #[test]
    fn reentry_is_rejected_and_unwinding_releases_the_guard() {
        let signal = Rc::new(Signal::new());
        let weak = Rc::downgrade(&signal);
        let _guard = signal.receiver().connect(move |value| {
            assert_eq!(
                weak.upgrade().unwrap().emit(value),
                Err(SignalError::Reentrant)
            );
        });
        signal.emit(&1).unwrap();
        let broken = signal.receiver().connect_once(|_| panic!("slot failed"));
        let fault = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| signal.emit(&2)));
        assert!(fault.is_err());
        assert!(!broken.is_connected());
        signal.emit(&3).unwrap();
    }
}
