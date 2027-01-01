//! Embed an AOT component without rebuilding its items, observers or bindings.
use super::{Bindings, Element, IntoBinding, Length, events::Listeners};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};
use xrack_runtime::{Component, InputRoute, Node, PropertyValue};

pub(super) type Route = Rc<dyn Fn(&Node, &[usize], InputRoute<'_>) -> bool>;

pub(super) struct Content {
    pub route: Route,
    pub slots: BTreeMap<&'static str, Vec<Element>>,
}

/// The placement of a generated component in the current view. Create the
/// component once outside the view and return a new placement on each render.
#[must_use]
pub struct ComponentView {
    node: Node,
    bindings: Bindings,
    content: Content,
}

impl ComponentView {
    /// The generated component's Clone shares its reactive state. Each event
    /// receives its own short-lived handle so callback dispatch can re-enter.
    #[doc(hidden)]
    pub fn new(component: impl Component + Clone + 'static) -> Self {
        Self {
            node: component.render(),
            bindings: Bindings::default(),
            content: Content {
                route: Rc::new(move |scene, path, input| {
                    component.clone().route_input(scene, path, input)
                }),
                slots: BTreeMap::new(),
            },
        }
    }

    #[doc(hidden)]
    pub fn attach(mut self, parent: &'static str, child: impl Into<Element>) -> Self {
        self.content
            .slots
            .entry(parent)
            .or_default()
            .push(child.into());
        self
    }

    pub fn id(mut self, id: impl Into<Arc<str>>) -> Self {
        self.node.set_owned_id(Some(id.into()));
        self
    }

    fn place(mut self, name: &'static str, value: impl IntoBinding<Length>) -> Self {
        self.bindings
            .set(&mut self.node, name.into(), value, PropertyValue::Length);
        self
    }

    pub fn x(self, value: impl IntoBinding<Length>) -> Self {
        self.place("x", value)
    }
    pub fn y(self, value: impl IntoBinding<Length>) -> Self {
        self.place("y", value)
    }
    pub fn width(self, value: impl IntoBinding<Length>) -> Self {
        self.place("width", value)
    }
    pub fn height(self, value: impl IntoBinding<Length>) -> Self {
        self.place("height", value)
    }
}

impl From<ComponentView> for Element {
    fn from(view: ComponentView) -> Self {
        Self {
            node: view.node,
            bindings: view.bindings,
            focusable: false,
            viewport: false,
            listeners: Listeners::default(),
            children: Vec::new(),
            content: Some(Box::new(super::Content::Component(view.content))),
        }
    }
}
