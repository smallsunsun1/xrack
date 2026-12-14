//! Local reactive boundaries for native Rust views.
use super::{Content, Element};
use std::{rc::Rc, sync::Arc};
use xrack_runtime::{ItemKind, Node};

/// A lazily evaluated, independently mounted subtree. Clones share the
/// builder. Each placement gets its own dependencies and mounted controls.
#[must_use]
#[derive(Clone)]
pub struct View {
    pub(super) render: Rc<dyn Fn() -> Element>,
    pub(super) key: Option<Arc<str>>,
}

/// Track state reads inside this function separately from the parent view.
/// Use this when child structure changes. A single changing property can
/// take a state reference or a mapped value directly.
/// Create it outside the parent and place a clone to retain it even across
/// parent edits. A new closure refreshes captured values and listeners.
///
/// ```no_run
/// use xrack::ui::{app, view, State, Text, Window};
/// let message = State::new(String::from("Ready"));
/// let status = view(move || Text::new().id("status").text(message.get()));
/// app(move || Window::new().child(status.clone())).run()?;
/// # Ok::<(), String>(())
/// ```
pub fn view<W: Into<Element>>(build: impl Fn() -> W + 'static) -> View {
    View {
        render: Rc::new(move || build().into()),
        key: None,
    }
}

impl View {
    /// Use a stable sibling key when moving this view in a list. The key
    /// identifies a placement and does not change the returned widget's ID.
    pub fn key(mut self, key: impl Into<Arc<str>>) -> Self {
        self.key = Some(key.into());
        self
    }
}

impl From<View> for Element {
    fn from(view: View) -> Self {
        let mut node = Node::new(ItemKind::Empty, None);
        node.set_owned_id(view.key.clone());
        Self {
            node,
            focusable: false,
            viewport: false,
            listeners: Default::default(),
            bindings: Default::default(),
            children: Vec::new(),
            content: Some(Box::new(Content::View(view))),
        }
    }
}
