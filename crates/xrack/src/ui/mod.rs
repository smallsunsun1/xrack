//! Native Rust views. The widget names, input types and event signatures are
//! generated from the same item declarations as the XR language.
//!
//! ```no_run
//! use xrack::ui::{app, Button, State, Window, px};
//! let count = State::new(0);
//! app(move || Window::new().width(px(240)).height(px(80)).child(
//!     Button::new().text(count.map(|n| format!("Clicks: {n}")))
//!         .on_clicked(count.action(|n| *n += 1))
//! )).run()?;
//! # Ok::<(), String>(())
//! ```
mod application;
mod binding;
mod component_view;
mod events;
mod state;
mod view;

pub use application::{App, WindowRoot, app};
use binding::Bindings;
pub use binding::{Binding, Exact, IntoBinding, binding};
pub use component_view::ComponentView;
pub use state::{Selection, State};
pub use view::{View, view};
pub use xrack_runtime::ItemProperty as Property;

/// Place a registered native control directly in a Rust view. The mount
/// retains a separate instance for each keyed child, without an .xr file.
pub fn item<T: xrack_runtime::XRackItem + xrack_runtime::CustomItem>() -> CustomItem {
    let widget = CustomItem::new().implementation(T::DESCRIPTOR.implementation);
    match T::DESCRIPTOR.accessible_name {
        Some(name) => widget.accessible_name(name),
        None => widget,
    }
}
pub use xrack_runtime::scene3d::SceneAssets;
pub use xrack_runtime::{
    Brush, Color, EventResult, FocusHandle, GeometryHandle, Length, Point2D, Point3D,
    PointerEventKind, Quaternion3D, Transform2D, Transform3D, Vector2D, Vector3D,
};

use events::Listeners;
use std::{marker::PhantomData, sync::Arc};
use xrack_runtime::{ItemKind, Node, Value};

pub fn px(value: impl Into<f64>) -> Length {
    Length(value.into())
}

pub trait IntoBrush {
    fn into_brush(self) -> Brush;
}
impl IntoBrush for Color {
    fn into_brush(self) -> Brush {
        Brush::Solid(self)
    }
}
impl IntoBrush for Brush {
    fn into_brush(self) -> Brush {
        self
    }
}

#[doc(hidden)]
pub trait Kind {
    const KIND: ItemKind;
    const APPLICATION: bool;
    const FOCUS: bool;
    const VIEWPORT: bool;
    const DELEGATE: bool;
}

enum Content {
    Component(component_view::Content),
    View(View),
}

/// Erased only at the point where heterogeneous children enter the same list.
pub struct Element {
    node: Node,
    focusable: bool,
    viewport: bool,
    children: Vec<Self>,
    listeners: Listeners,
    bindings: Bindings,
    content: Option<Box<Content>>,
}

/// A typed builder. Property methods are specific to the kind of this widget.
#[must_use]
pub struct Widget<K> {
    element: Element,
    marker: PhantomData<K>,
}

impl<K: Kind> Default for Widget<K> {
    fn default() -> Self {
        Self::new()
    }
}
impl<K: Kind> Widget<K> {
    pub fn new() -> Self {
        let mut node = Node::new(K::KIND, None);
        node.set_application_window(K::APPLICATION);
        if K::DELEGATE {
            node.write_input("__item-delegate", true);
        }
        Self {
            element: Element {
                node,
                focusable: K::FOCUS,
                viewport: K::VIEWPORT,
                children: Vec::new(),
                listeners: Listeners::default(),
                bindings: Bindings::default(),
                content: None,
            },
            marker: PhantomData,
        }
    }
    pub fn id(mut self, id: impl Into<Arc<str>>) -> Self {
        self.element.node.set_owned_id(Some(id.into()));
        self
    }
    pub fn child(mut self, child: impl Into<Element>) -> Self {
        self.element.children.push(child.into());
        self
    }
    pub fn children(mut self, children: impl IntoIterator<Item = impl Into<Element>>) -> Self {
        self.element
            .children
            .extend(children.into_iter().map(Into::into));
        self
    }
    /// Attach a persistent layout observer. Use GeometryHandle::for_scene_view
    /// for hit testing and projection in a prepared 3D view.
    pub fn observe(mut self, handle: &GeometryHandle) -> Self {
        self.element.node.set_geometry_handle(handle);
        self
    }
    /// Share a focus target with shortcuts or other widgets.
    pub fn focus_target(mut self, handle: &FocusHandle) -> Self {
        self.element.node.set_focus_handle(handle);
        self
    }
    /// Escape hatch for prepared resources and low-level runtime extensions.
    /// This sees static values before reactive reads run. Setting a property
    /// here replaces a previous binding or two-way link on that property.
    pub fn configure(mut self, configure: impl FnOnce(&mut Node)) -> Self {
        configure(&mut self.element.node);
        self.element
            .bindings
            .configured(&self.element.node, &mut self.element.listeners);
        self
    }
    fn bind_field<
        T: xrack_runtime::FieldValue + 'static,
        U: xrack_runtime::IntoField<T> + 'static,
    >(
        mut self,
        field: xrack_runtime::SceneField<T>,
        value: impl IntoBinding<U>,
    ) -> Self {
        self.element.bindings.connect(
            &mut self.element.node,
            field.key(),
            value,
            move |node, v| {
                node.bind_field(field, v);
            },
        );
        self.without_link(field.key())
    }

    fn without_link(mut self, key: xrack_runtime::PropertyKey<'static>) -> Self {
        if !self.element.listeners.writers.is_empty() {
            self.element.listeners.writers.remove(key.name());
        }
        self
    }

    fn set<T: 'static>(
        mut self,
        key: xrack_runtime::PropertyKey<'static>,
        value: impl IntoBinding<T>,
        encode: fn(T) -> xrack_runtime::PropertyValue,
    ) -> Self {
        self.element
            .bindings
            .set(&mut self.element.node, key, value, encode);
        self.without_link(key)
    }
    fn listen(mut self, name: &'static str, handler: impl Fn(&[Value]) -> bool + 'static) -> Self {
        self.element
            .listeners
            .handlers
            .insert(name, std::rc::Rc::new(handler));
        self
    }
    fn link<T: 'static>(
        mut self,
        name: &'static str,
        state: &State<T>,
        read: impl Fn(Value) -> Option<T> + 'static,
    ) -> Self {
        let setter = state.clone();
        self.element.listeners.writers.insert(
            name,
            std::rc::Rc::new(move |v| {
                let Some(value) = read(v) else {
                    return false;
                };
                setter.set(value);
                true
            }),
        );
        self
    }
}
impl<K> From<Widget<K>> for Element {
    fn from(widget: Widget<K>) -> Self {
        widget.element
    }
}

include!(concat!(env!("OUT_DIR"), "/widgets.rs"));
