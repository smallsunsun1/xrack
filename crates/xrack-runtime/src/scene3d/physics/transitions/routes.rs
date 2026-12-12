//! Routes belong to the mounted item. Never hold a simulation borrow during a callback.
use super::{PhysicsContact3D, PhysicsEventData, PhysicsWorld3D, Transition, TransitionListener};
use crate::{MountedItemId, Node, SceneDelegateCommit};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
};

thread_local! {
    static ROUTES: RefCell<BTreeMap<MountedItemId, Weak<PhysicsTransitionRoute>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) struct PhysicsTransitionRoute {
    listener: TransitionListener,
    handler: Box<dyn Fn(&'static str, i64, PhysicsEventData)>,
}

impl Drop for PhysicsTransitionRoute {
    fn drop(&mut self) {
        let _ = ROUTES.try_with(|routes| routes.borrow_mut().remove(&self.listener.item));
    }
}

impl Node {
    /// Install the component's handler on its mounted element identity.
    #[doc(hidden)]
    pub fn listen_for_physics_transitions(
        &self,
        names: &[&str],
        handler: impl Fn(&'static str, i64) + 'static,
    ) {
        self.listen_for_physics_reports(names, move |name, body, _| handler(name, body));
    }

    /// Install the component's transition and contact-report handler.
    #[doc(hidden)]
    pub fn listen_for_physics_events(
        &self,
        names: &[&str],
        handler: impl Fn(&'static str, i64, Vec<PhysicsContact3D>) + 'static,
    ) {
        self.listen_for_physics_reports(names, move |name, body, data| {
            let contacts = match data {
                PhysicsEventData::None => Vec::new(),
                PhysicsEventData::BodyContacts(contacts) => contacts,
                PhysicsEventData::ShapeHit(hit) => vec![hit],
            };
            handler(name, body, contacts);
        });
    }

    /// Install the handler for transitions, contact manifolds, and character sweep hits.
    #[doc(hidden)]
    pub fn listen_for_physics_reports(
        &self,
        names: &[&str],
        handler: impl Fn(&'static str, i64, PhysicsEventData) + 'static,
    ) {
        let Some(item) = self.mounted_item() else {
            return;
        };
        let Some(owner) = item.owner() else {
            return;
        };
        owner.physics_transitions.get_or_init(|| {
            let mask = Transition::ALL
                .iter()
                .copied()
                .filter(|event| names.contains(&event.name()))
                .fold(0, |mask, event| mask | event as u8);
            let route = Rc::new(PhysicsTransitionRoute {
                listener: TransitionListener {
                    item: item.id(),
                    mask,
                },
                handler: Box::new(handler),
            });
            ROUTES.with(|routes| routes.borrow_mut().insert(item.id(), Rc::downgrade(&route)));
            route
        });
    }

    pub(in crate::scene3d) fn physics_transition_listener(&self) -> Option<TransitionListener> {
        Some(
            self.mounted_item()?
                .owner()?
                .physics_transitions
                .get()?
                .listener,
        )
    }
}

impl PhysicsWorld3D {
    pub(in crate::scene3d) fn transition_commit(&self) -> Option<SceneDelegateCommit> {
        if self
            .0
            .as_ref()?
            .state
            .try_borrow()
            .ok()?
            .transitions
            .listeners
            .is_empty()
        {
            return None;
        }
        let world = self.clone();
        Some(SceneDelegateCommit::delivery(move || {
            world.deliver_transition()
        }))
    }

    fn deliver_transition(&self) -> bool {
        let Some(state) = &self.0 else { return false };
        loop {
            let (item, event) = {
                let Ok(mut simulation) = state.state.try_borrow_mut() else {
                    return false;
                };
                let events = &mut simulation.transitions;
                let Some(event) = events.pending.pop_front() else {
                    return false;
                };
                let Some(listener) = events.listeners.get(&event.receiver) else {
                    continue;
                };
                (listener.item, event)
            };
            let Some(route) =
                ROUTES.with(|routes| routes.borrow().get(&item).and_then(Weak::upgrade))
            else {
                continue;
            };
            (route.handler)(event.kind.name(), event.other, event.data);
            return true;
        }
    }
}
