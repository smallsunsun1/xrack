//! A sender is tied to one receiver, never to a reusable name or scene index.
use super::WorldId;
use crate::GameplayCommand;
use std::{fmt, sync::mpsc};
pub(crate) type Event = Box<dyn FnOnce(&mut xrack_ecs::World) + Send + Sync>;
pub(super) enum Message {
    Event(Event),
    Command(GameplayCommand),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostError {
    Full,
    Closed,
}
impl fmt::Display for PostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full => "World inbox full",
            Self::Closed => "World has been unloaded",
        })
    }
}
impl std::error::Error for PostError {}

#[derive(Clone, Debug)]
pub struct WorldSender {
    id: WorldId,
    capacity: usize,
    tx: mpsc::SyncSender<Message>,
}
pub(super) fn channel(id: WorldId, capacity: usize) -> (WorldSender, mpsc::Receiver<Message>) {
    let (tx, rx) = mpsc::sync_channel(capacity);
    (WorldSender { id, capacity, tx }, rx)
}
impl WorldSender {
    pub fn id(&self) -> WorldId {
        self.id
    }
    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }
    fn post(&self, message: Message) -> Result<(), PostError> {
        self.tx.try_send(message).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => PostError::Full,
            mpsc::TrySendError::Disconnected(_) => PostError::Closed,
        })
    }
    /// Publish a typed ECS event after event rotation, before Stage::Input.
    pub fn send<T: Send + Sync + 'static>(&self, event: T) -> Result<(), PostError> {
        self.post(Message::Event(Box::new(move |w| w.send(event))))
    }
    /// Submission only. The destination validates IDs and replay policy on
    /// its owner thread. Inspect WorldReport::rejected for rejected commands.
    pub fn command(&self, command: GameplayCommand) -> Result<(), PostError> {
        self.post(Message::Command(command))
    }
}
