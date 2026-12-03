//! Deliver body transitions after an authored scene has been accepted.

use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::{Rc, Weak},
};

use crate::{MountedItemId, Node, SceneDelegateCommit};

use super::PhysicsWorld3D;

#[derive(Clone, Copy)]
pub(super) enum Transition {
    TriggerEntered = 1,
    TriggerExited = 2,
    ContactEntered = 4,
    ContactExited = 8,
}

impl Transition {
    fn name(self) -> &'static str {
        match self {
            Self::TriggerEntered => "trigger-entered",
            Self::TriggerExited => "trigger-exited",
            Self::ContactEntered => "contact-entered",
            Self::ContactExited => "contact-exited",
        }
    }

    const ALL: [Self; 4] = [
        Self::TriggerEntered,
        Self::TriggerExited,
        Self::ContactEntered,
        Self::ContactExited,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene3d) struct TransitionListener {
    item: MountedItemId,
    mask: u8,
}

impl TransitionListener {
    pub(super) fn observes_contacts(self) -> bool {
        self.mask & (Transition::ContactEntered as u8 | Transition::ContactExited as u8) != 0
    }
}

thread_local! {
    static ROUTES: RefCell<BTreeMap<MountedItemId, Weak<PhysicsTransitionRoute>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) struct PhysicsTransitionRoute {
    listener: TransitionListener,
    handler: Box<dyn Fn(&'static str, i64)>,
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

#[derive(Default)]
pub(super) struct TransitionEvents {
    listeners: BTreeMap<i64, TransitionListener>,
    pending: VecDeque<(i64, i64, Transition)>,
}

impl TransitionEvents {
    pub(super) fn listen(&mut self, body: i64, listener: TransitionListener) {
        self.listeners.insert(body, listener);
    }

    pub(super) fn report(&mut self, receiver: i64, other: i64, kind: Transition) {
        if self
            .listeners
            .get(&receiver)
            .is_some_and(|listener| listener.mask & kind as u8 != 0)
        {
            self.pending.push_back((receiver, other, kind));
        }
    }

    pub(super) fn remove(&mut self, body: i64) {
        if self.listeners.remove(&body).is_some() {
            self.pending.retain(|(receiver, _, _)| *receiver != body);
        }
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
            let (item, other, kind) = {
                let Ok(mut simulation) = state.state.try_borrow_mut() else {
                    return false;
                };
                let events = &mut simulation.transitions;
                let Some((receiver, other, kind)) = events.pending.pop_front() else {
                    return false;
                };
                let Some(listener) = events.listeners.get(&receiver) else {
                    continue;
                };
                (listener.item, other, kind)
            };
            let Some(route) =
                ROUTES.with(|routes| routes.borrow().get(&item).and_then(Weak::upgrade))
            else {
                continue;
            };
            (route.handler)(kind.name(), other);
            return true;
        }
    }
}
