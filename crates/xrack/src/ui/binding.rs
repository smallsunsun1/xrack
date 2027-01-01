//! Typed, read-only inputs for native properties.
use super::{Element, IntoBrush, Selection, State, View, view};
use std::{cell::OnceCell, rc::Rc};
use xrack_runtime::{Node, Property, PropertyKey, PropertyValue};

/// A typed property input. Each placement of a reactive expression tracks
/// its own reads. Most callers pass a value, a state reference or a map.
#[derive(Clone)]
#[must_use = "pass the binding to a widget property"]
pub enum Binding<T> {
    Constant(T),
    Reactive(Rc<dyn Fn() -> T>),
}

/// Combine several sources. Only reads made on the active path are observed.
/// The function may execute repeatedly and should have no side effects.
pub fn binding<T>(read: impl Fn() -> T + 'static) -> Binding<T> {
    Binding::Reactive(Rc::new(read))
}

impl<T: 'static> State<T> {
    /// Compute a property without subscribing the enclosing builder.
    pub fn map<U>(&self, project: impl Fn(&T) -> U + 'static) -> Binding<U> {
        let state = self.clone();
        binding(move || state.read(&project))
    }

    /// Rebuild a subtree when this state changes.
    pub fn view<W: Into<Element>>(&self, build: impl Fn(&T) -> W + 'static) -> View {
        let state = self.clone();
        view(move || state.read(&build))
    }
}

impl<T: 'static> Selection<T> {
    /// Compute a property only when the selection changes.
    pub fn map<U>(&self, project: impl Fn(&T) -> U + 'static) -> Binding<U> {
        let selection = self.clone();
        binding(move || selection.read(&project))
    }

    /// Rebuild a subtree when the selected value changes.
    pub fn view<W: Into<Element>>(&self, build: impl Fn(&T) -> W + 'static) -> View {
        let selection = self.clone();
        view(move || selection.read(&build))
    }
}

/// Accepted inputs for a typed setter. Constants are written at build time.
/// References to state and selections retain a handle, never a borrow.
pub trait IntoBinding<T, Mode = ()> {
    fn into_binding(self) -> Binding<T>;
}

// Emit one conversion per distinct setter type. Keeping the destination
// concrete preserves both Rust's numeric inference and impl Into<String>.
trait Input<T> {
    fn convert(self) -> T;
}

// Generated SDKs also have user-defined records, lists and enums. Their
// identity conversion must not overlap the blanket string/brush conversions.
#[doc(hidden)]
pub enum Exact {}

impl<T: Clone + 'static> IntoBinding<T, Exact> for &State<T> {
    fn into_binding(self) -> Binding<T> {
        self.map(T::clone)
    }
}
impl<T: Clone + 'static> IntoBinding<T, Exact> for &Selection<T> {
    fn into_binding(self) -> Binding<T> {
        self.map(T::clone)
    }
}
impl<T> IntoBinding<T, Exact> for Binding<T> {
    fn into_binding(self) -> Binding<T> {
        self
    }
}
impl<T> IntoBinding<T, Exact> for T {
    fn into_binding(self) -> Binding<T> {
        Binding::Constant(self)
    }
}

macro_rules! property_input {
    ($ty:ty) => {
        impl Input<$ty> for $ty {
            fn convert(self) -> $ty {
                self
            }
        }
        impl IntoBinding<$ty> for $ty {
            fn into_binding(self) -> Binding<$ty> {
                Binding::Constant(self)
            }
        }
    };
    ($ty:ty, $bound:path, $convert:path) => {
        impl<S: $bound> Input<$ty> for S {
            fn convert(self) -> $ty {
                $convert(self)
            }
        }
        impl<S: $bound> IntoBinding<$ty> for S {
            fn into_binding(self) -> Binding<$ty> {
                Binding::Constant($convert(self))
            }
        }
    };
}

// The generator uses the same conversions for constants and lazy reads.
include!(concat!(env!("OUT_DIR"), "/inputs.rs"));

impl<S: Input<T> + Clone + 'static, T: 'static> IntoBinding<T> for &State<S> {
    fn into_binding(self) -> Binding<T> {
        self.map(|value| value.clone().convert())
    }
}
impl<S: Input<T> + Clone + 'static, T: 'static> IntoBinding<T> for &Selection<S> {
    fn into_binding(self) -> Binding<T> {
        self.map(|value| value.clone().convert())
    }
}
impl<S: Input<T> + 'static, T: 'static> IntoBinding<T> for Binding<S> {
    fn into_binding(self) -> Binding<T> {
        match self {
            Self::Constant(value) => Binding::Constant(value.convert()),
            Self::Reactive(read) => binding(move || read().convert()),
        }
    }
}

#[derive(Default)]
pub(super) struct Bindings(Vec<Slot>);

struct Slot {
    key: PropertyKey<'static>,
    write: Box<dyn Fn(&mut Node)>,
    cache: OnceCell<Property<()>>,
}

impl Bindings {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set<T: 'static>(
        &mut self,
        node: &mut Node,
        key: PropertyKey<'static>,
        input: impl IntoBinding<T>,
        encode: fn(T) -> PropertyValue,
    ) {
        self.connect(node, key, input, move |node, value| {
            node.write_input(key, encode(value));
        });
    }

    // Capture the typed write once. A clean binding never has to construct
    // an intermediate value or re-resolve the field on a reactive update.
    pub fn connect<T: 'static>(
        &mut self,
        node: &mut Node,
        key: PropertyKey<'static>,
        input: impl IntoBinding<T>,
        write: impl Fn(&mut Node, T) + 'static,
    ) {
        self.0.retain(|slot| slot.key != key);
        match input.into_binding() {
            Binding::Constant(value) => write(node, value),
            Binding::Reactive(read) => {
                node.remove_input(key);
                self.0.push(Slot {
                    key,
                    write: Box::new(move |node| write(node, read())),
                    cache: OnceCell::new(),
                });
            }
        }
    }

    pub fn configured(&mut self, node: &Node, listeners: &mut super::Listeners) {
        self.0.retain(|slot| {
            if node.properties.contains_key(slot.key) {
                listeners.writers.remove(slot.key.name());
                return false;
            }
            true
        });
    }

    // The authored node owns the value. The tracker only remembers reads,
    // so a sibling input or child update never clones a clean property's value.
    pub fn apply(&self, node: &mut Node, sole_source: bool) {
        // A single input on a plain leaf can use the output tracker directly.
        if sole_source && let [slot] = self.0.as_slice() {
            (slot.write)(node);
            return;
        }
        for slot in &self.0 {
            slot.cache.get_or_init(Property::default).get(|| {
                (slot.write)(node);
            });
        }
    }
}
