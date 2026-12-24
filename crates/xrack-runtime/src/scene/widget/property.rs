//! Reactive fields for native controls. A field owns its value, never its
//! component. Only publication of a live layout can install a write route.
use super::{Dispatch, WidgetRequest, WidgetValue};
use crate::{
    CustomItemContext, CustomItemUpdate, CustomPaintLifetime, GeometryTarget, MountedItem, Node,
    Property, Value,
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

struct Mount {
    target: GeometryTarget,
    lifetime: CustomPaintLifetime,
    owner: Option<MountedItem>,
    route: Option<Weak<RefCell<Rc<Dispatch>>>>,
}

impl Mount {
    fn write<T>(&self, link: &Link<T>, value: &T) -> bool {
        if !self.lifetime.alive() || self.owner.as_ref().is_some_and(|o| !o.is_live()) {
            return false;
        }
        let Some(handle) = self.target.resolve() else {
            return false;
        };
        let placement = handle.custom_item_placement();
        if !placement.visible || !placement.enabled {
            return false;
        }
        if let (Some(route), Some(encode)) = (&self.route, link.encode) {
            route.upgrade().is_some_and(|route| {
                super::WidgetRoute(route).dispatch(WidgetRequest::Write(link.name, encode(value)))
            })
        } else {
            self.target.custom_item_updater().request(link.update)
        }
    }
}

// A write stages one immutable value per changed field, even when the event
// sets it repeatedly. No field is copied on entry to an event.
type Finish = Box<dyn FnOnce(Option<CustomItemContext<'_>>) -> bool>;

#[derive(Default)]
struct Session {
    mount: RefCell<Option<Rc<Mount>>>,
    pending: RefCell<Option<Vec<Finish>>>,
}

/// Implementation detail shared by the derive and the mount.
#[derive(Default)]
#[doc(hidden)]
pub struct ItemBindings(Rc<Session>);

impl ItemBindings {
    pub(crate) fn publish(&self, node: &Node) {
        let mount = (|| {
            let route = match node.widget_inputs() {
                Some(_) => Some(Rc::downgrade(&node.widget_route()?.0)),
                None => None,
            };
            Some(Rc::new(Mount {
                target: node.geometry_target()?.clone(),
                lifetime: node.custom_paint_lifetime()?,
                owner: node.mounted_item().cloned(),
                route,
            }))
        })();
        self.0.mount.replace(mount);
    }

    pub(crate) fn begin(&self) -> Transaction<'_> {
        self.0.pending.replace(Some(Vec::new()));
        Transaction(&self.0)
    }
}

pub(crate) struct Transaction<'a>(&'a Session);

impl Transaction<'_> {
    pub(crate) fn finish(self, accept: bool, cx: CustomItemContext<'_>) -> bool {
        let mut success = accept;
        let changes = self.0.pending.take().unwrap_or_default();
        for finish in changes {
            success = finish(success.then_some(cx)) && success;
        }
        success
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        // A panicking event cannot leave a pending value visible.
        let changes = self.0.pending.take().unwrap_or_default();
        for finish in changes {
            finish(None);
        }
    }
}

struct Link<T> {
    encode: Option<fn(&T) -> Value>,
    update: CustomItemUpdate,
    session: Weak<Session>,
    name: &'static str,
    writable: bool,
}

struct Field<T> {
    value: Property<Rc<T>>,
    staged: RefCell<Option<Rc<T>>>,
    link: RefCell<Option<Link<T>>>,
}

/// A UI-thread property of one native control. Clones observe the same field.
/// Use read() or shared() to inspect strings without cloning their contents.
pub struct ItemProperty<T>(Rc<Field<T>>);

impl<T> Clone for ItemProperty<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Default> Default for ItemProperty<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> ItemProperty<T> {
    pub fn new(initial: T) -> Self {
        let value = Property::default();
        value.set(Rc::new(initial));
        Self(Rc::new(Field {
            value,
            staged: RefCell::default(),
            link: RefCell::default(),
        }))
    }

    /// An immutable value that stays valid even across subsequent changes.
    pub fn shared(&self) -> Rc<T> {
        let current = self
            .0
            .value
            .get(|| unreachable!("item fields are initialized at construction"));
        self.0.staged.borrow().clone().unwrap_or(current)
    }

    pub fn read<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.shared())
    }

    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read(T::clone)
    }

    #[doc(hidden)]
    pub fn bind_local(&self, bindings: &ItemBindings, update: CustomItemUpdate) {
        self.0.link.replace(Some(Link {
            encode: None,
            update,
            session: Rc::downgrade(&bindings.0),
            name: "",
            writable: true,
        }));
    }

    #[doc(hidden)]
    pub fn bind_item(&self, bindings: &ItemBindings, name: &'static str, writable: bool)
    where
        T: WidgetValue,
    {
        self.0.link.replace(Some(Link {
            encode: Some(T::encode),
            update: CustomItemUpdate::Layout,
            session: Rc::downgrade(&bindings.0),
            name,
            writable,
        }));
    }
}

impl<T: PartialEq + 'static> ItemProperty<T> {
    /// Set a standalone value, or write through to the live owner. An event's
    /// writes are visible to the handler and committed only on acceptance.
    pub fn set(&self, value: T) -> bool {
        let link = self.0.link.borrow();
        let Some(link) = link.as_ref() else {
            self.0.value.set_if_changed(Rc::new(value));
            return true;
        };
        let Some(session) = link.session.upgrade() else {
            return false;
        };
        let (name, encode, writable, update) = (link.name, link.encode, link.writable, link.update);
        if let Some(pending) = session.pending.borrow_mut().as_mut() {
            if !writable {
                return false;
            }
            if self.0.staged.replace(Some(Rc::new(value))).is_none() {
                let field = self.clone();
                pending.push(Box::new(move |context| {
                    let Some(value) = field.0.staged.take() else {
                        return false;
                    };
                    let Some(cx) = context else {
                        return false;
                    };
                    if field.0.value.matches_current(|old| old == &value) {
                        return true;
                    }
                    if let (Some(_), Some(encode)) = (cx.state.inputs, encode) {
                        if !cx.send(WidgetRequest::Write(name, encode(&value))) {
                            return false;
                        }
                    } else {
                        cx.request_update(update);
                    }
                    field.0.value.set_if_changed(value);
                    true
                }));
            }
            true
        } else {
            let Some(mount) = session.mount.borrow().clone() else {
                return false;
            };
            // In Rust-only views the external handle is the host. A DSL
            // component owns its input fields and only permits in-out writes.
            if !writable && mount.route.is_some() {
                return false;
            }
            if !mount.lifetime.alive() {
                return false;
            }
            if self.0.value.matches_current(|old| old.as_ref() == &value) {
                return true;
            }
            if !mount.write(link, &value) {
                return false;
            }
            self.0.value.set_if_changed(Rc::new(value));
            true
        }
    }
}

impl<T: WidgetValue + PartialEq> ItemProperty<T> {
    /// Validate all fields before updating any of them. Unchanged values keep
    /// their allocation and do not invalidate dependents.
    #[doc(hidden)]
    pub fn decode_item(&self, value: &Value) -> Option<Option<T>> {
        if self
            .0
            .value
            .matches_current(|old| old.matches_widget_value(value))
        {
            Some(None)
        } else {
            T::decode(value).map(Some)
        }
    }

    #[doc(hidden)]
    pub fn sync_item(&self, next: Option<T>) {
        if let Some(next) = next {
            self.0.value.set_if_changed(Rc::new(next));
        }
    }
}
