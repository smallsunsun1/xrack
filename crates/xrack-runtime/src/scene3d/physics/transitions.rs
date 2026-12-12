//! Deliver body transitions after an authored scene has been accepted.

mod routes;
use crate::MountedItemId;
pub(crate) use routes::PhysicsTransitionRoute;
use std::collections::{BTreeMap, VecDeque};

use super::{PhysicsContact3D, PhysicsWorld3D};

#[derive(Clone, Copy)]
pub(super) enum Transition {
    TriggerEntered = 1,
    TriggerExited = 2,
    ContactEntered = 4,
    ContactExited = 8,
    BodyContact = 16,
    EnteredTriggerBody = 32,
    ExitedTriggerBody = 64,
    ShapeHit = 128,
}

impl Transition {
    fn name(self) -> &'static str {
        match self {
            Self::TriggerEntered => "trigger-entered",
            Self::TriggerExited => "trigger-exited",
            Self::ContactEntered => "contact-entered",
            Self::ContactExited => "contact-exited",
            Self::BodyContact => "body-contact",
            Self::EnteredTriggerBody => "entered-trigger-body",
            Self::ExitedTriggerBody => "exited-trigger-body",
            Self::ShapeHit => "shape-hit",
        }
    }

    const ALL: [Self; 8] = [
        Self::TriggerEntered,
        Self::TriggerExited,
        Self::ContactEntered,
        Self::ContactExited,
        Self::BodyContact,
        Self::EnteredTriggerBody,
        Self::ExitedTriggerBody,
        Self::ShapeHit,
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

#[doc(hidden)]
pub enum PhysicsEventData {
    None,
    BodyContacts(Vec<PhysicsContact3D>),
    ShapeHit(PhysicsContact3D),
}

#[derive(Default)]
pub(super) struct TransitionEvents {
    listeners: BTreeMap<i64, TransitionListener>,
    pending: VecDeque<PendingTransition>,
}

struct PendingTransition {
    receiver: i64,
    other: i64,
    kind: Transition,
    data: PhysicsEventData,
}

impl TransitionEvents {
    pub(super) fn listen(&mut self, body: i64, listener: TransitionListener) {
        self.listeners.insert(body, listener);
    }

    pub(super) fn listens_for(&self, receiver: i64, kind: Transition) -> bool {
        self.listeners
            .get(&receiver)
            .is_some_and(|listener| listener.mask & kind as u8 != 0)
    }

    pub(super) fn has_body_contact_listener(&self) -> bool {
        self.listeners
            .values()
            .any(|listener| listener.mask & Transition::BodyContact as u8 != 0)
    }

    pub(super) fn report(&mut self, receiver: i64, other: i64, kind: Transition) {
        if self.listens_for(receiver, kind) {
            self.pending.push_back(PendingTransition {
                receiver,
                other,
                kind,
                data: PhysicsEventData::None,
            });
        }
    }

    pub(super) fn report_contacts(
        &mut self,
        receiver: i64,
        other: i64,
        contacts: Vec<PhysicsContact3D>,
    ) {
        if self.listens_for(receiver, Transition::BodyContact) {
            self.pending.push_back(PendingTransition {
                receiver,
                other,
                kind: Transition::BodyContact,
                data: PhysicsEventData::BodyContacts(contacts),
            });
        }
    }

    pub(super) fn report_shape_hit(&mut self, receiver: i64, hit: PhysicsContact3D) {
        self.pending.push_back(PendingTransition {
            receiver,
            other: hit.body,
            kind: Transition::ShapeHit,
            data: PhysicsEventData::ShapeHit(hit),
        });
    }

    pub(super) fn remove(&mut self, body: i64) {
        if self.listeners.remove(&body).is_some() {
            self.pending.retain(|event| event.receiver != body);
        }
    }
}
