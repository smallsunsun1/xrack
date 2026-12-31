//! Deliver component hooks after publishing a frame. A scene only holds weak
//! owners. The window retains mounted owners until their last removal event.
use crate::{Node, WeakComponent};
use std::{any::Any, collections::BTreeMap, fmt, rc::Rc};

type Key = (usize, String);
type Delivery = dyn Fn(&dyn Any, &dyn Any);
type Pending = (Observation, Rc<dyn Any>, Rc<dyn Any>);

#[derive(Clone)]
pub(crate) struct Observation {
    key: Key,
    sample: Rc<dyn Any>,
    owner: Rc<dyn Fn() -> Option<Rc<dyn Any>>>,
    deliver: Rc<Delivery>,
}

impl fmt::Debug for Observation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Observation").field(&self.key).finish()
    }
}

impl PartialEq for Observation {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && Rc::ptr_eq(&self.sample, &other.sample)
    }
}

impl Node {
    #[doc(hidden)]
    pub fn observe_component<C: 'static, T: Clone + PartialEq + 'static>(
        &mut self,
        owner: WeakComponent<C>,
        event: &str,
        sample: T,
        callback: impl Fn(&C, T, T) + 'static,
    ) {
        let value = Rc::new(sample);
        let changed = event.starts_with("@changed.");
        let observation = Observation {
            key: (owner.instance_key(), event.to_owned()),
            sample: value.clone(),
            owner: Rc::new(move || Some(Rc::new(owner.upgrade()?) as Rc<dyn Any>)),
            deliver: Rc::new(move |owner, old| {
                if let (Some(owner), Some(old)) =
                    (owner.downcast_ref::<C>(), old.downcast_ref::<T>())
                    && (!changed || old != value.as_ref())
                {
                    callback(owner, old.clone(), value.as_ref().clone());
                }
            }),
        };
        Rc::make_mut(
            self.services_mut()
                .observations
                .get_or_insert_with(Rc::default),
        )
        .push(observation);
    }
}

struct Mounted {
    observation: Observation,
    owner: Rc<dyn Any>,
    visible: bool,
}

impl Mounted {
    fn unmount(&self) {
        if self.observation.key.1 == "unmounted" {
            (self.observation.deliver)(self.owner.as_ref(), self.observation.sample.as_ref());
        }
    }
}

#[derive(Default)]
pub struct ComponentObservers {
    active: BTreeMap<Key, Mounted>,
}

impl Drop for ComponentObservers {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            for instance in self.active.values() {
                instance.unmount();
            }
        }
    }
}

impl ComponentObservers {
    pub fn commit(&mut self, scene: &Node) {
        let mut pending = Vec::new();
        let mut next = BTreeMap::new();
        fn collect(
            node: &Node,
            visible: bool,
            previous: &mut BTreeMap<Key, Mounted>,
            next: &mut BTreeMap<Key, Mounted>,
            pending: &mut Vec<Pending>,
        ) {
            if !node.contains_scene_feature(crate::SceneFeature::ComponentObserver) {
                return;
            }
            let visible = visible && node.is_visible();
            if let Some(bindings) = &node.metadata.services.observations {
                for observation in bindings.iter() {
                    let Some(owner) = (observation.owner)() else {
                        continue;
                    };
                    let old = previous.remove(&observation.key);
                    let notify = match observation.key.1.as_str() {
                        "mounted" => old.is_none(),
                        "activated" => visible && !old.as_ref().is_some_and(|old| old.visible),
                        "unmounted" => false,
                        _ => old.is_some(),
                    };
                    if notify {
                        let sample = old.map_or_else(
                            || observation.sample.clone(),
                            |old| old.observation.sample,
                        );
                        pending.push((observation.clone(), owner.clone(), sample));
                    }
                    next.insert(
                        observation.key.clone(),
                        Mounted {
                            observation: observation.clone(),
                            owner,
                            visible,
                        },
                    );
                }
            }
            for (_, child) in node.materialized_children() {
                collect(child, visible, previous, next, pending);
            }
        }
        collect(scene, true, &mut self.active, &mut next, &mut pending);
        let removed = std::mem::replace(&mut self.active, next);
        for entry in removed.values() {
            entry.unmount();
        }
        for (observation, owner, old) in pending {
            (observation.deliver)(owner.as_ref(), old.as_ref());
        }
    }
}
