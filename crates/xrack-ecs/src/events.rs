//! Typed streams with independent, non-consuming readers. A host advances all
//! streams together once per logical step, even if it runs several schedules.
use super::{Commands, World};
use std::{
    any::{Any, TypeId},
    marker::PhantomData,
};

pub(crate) trait Stream: Any + Send + Sync {
    fn usage(&self) -> crate::EventUsage;
    fn advance(&mut self);
}

struct Queue<T> {
    previous: Vec<T>,
    current: Vec<T>,
    first: u64,
}
impl<T: Send + Sync + 'static> Stream for Queue<T> {
    fn usage(&self) -> crate::EventUsage {
        crate::EventUsage {
            name: std::any::type_name::<T>(),
            previous: self.previous.len(),
            current: self.current.len(),
            sent: self.next(),
            reserved_bytes: self
                .current
                .capacity()
                .saturating_add(self.previous.capacity())
                .saturating_mul(std::mem::size_of::<T>()),
        }
    }
    fn advance(&mut self) {
        self.first += self.previous.len() as u64;
        self.previous.clear();
        std::mem::swap(&mut self.previous, &mut self.current);
    }
}
impl<T> Queue<T> {
    fn next(&self) -> u64 {
        self.first + self.previous.len() as u64 + self.current.len() as u64
    }
}

impl World {
    fn queue<T: 'static>(&self) -> Option<&Queue<T>> {
        (self.streams.get(&TypeId::of::<T>())?.as_ref() as &dyn Any).downcast_ref()
    }
    /// Publish immediately. Events do not change component revisions.
    pub fn send<T: Send + Sync + 'static>(&mut self, event: T) {
        let erased = self.streams.entry(TypeId::of::<T>()).or_insert_with(|| {
            Box::new(Queue::<T> {
                previous: vec![],
                current: vec![],
                first: 0,
            })
        });
        let Some(queue) = (erased.as_mut() as &mut dyn Any).downcast_mut::<Queue<T>>() else {
            unreachable!("event stream keyed by payload type")
        };
        assert!(queue.next() < u64::MAX, "event counter exhausted");
        queue.current.push(event);
    }
    /// Events published since the last advance, in publication order.
    pub fn current_events<T: 'static>(&self) -> &[T] {
        self.queue::<T>().map_or(&[], |q| q.current.as_slice())
    }
    /// Keep this step's events for one more step, discarding older payloads.
    /// Call once at the start of a simulation step, independently of schedules.
    pub fn advance_events(&mut self) {
        for stream in self.streams.values_mut() {
            stream.advance();
        }
    }
}

impl Commands {
    /// Publish at the end of the current dependency wave. Parallel producers
    /// commit in registration order, just like structural commands.
    pub fn send<T: Send + Sync + 'static>(&mut self, event: T) {
        self.defer(move |world| world.send(event));
    }
}

/// A cursor into one type of event stream. New readers start at the oldest
/// retained event. Moving to a different world automatically resets the cursor.
#[derive(Debug)]
pub struct EventReader<T> {
    world: u64,
    next: u64,
    marker: PhantomData<fn() -> T>,
}
impl<T> Default for EventReader<T> {
    fn default() -> Self {
        Self {
            world: 0,
            next: 0,
            marker: PhantomData,
        }
    }
}
impl<T: 'static> EventReader<T> {
    /// Ignore events already published in this world.
    pub fn from_now(world: &World) -> Self {
        Self {
            world: world.id,
            next: world.queue::<T>().map_or(0, Queue::next),
            marker: PhantomData,
        }
    }
    /// Unread events that have expired since the previous read. Starting a
    /// read acknowledges this gap. A new reader has not missed any events.
    pub fn missed(&self, world: &World) -> u64 {
        if self.world == world.id {
            world
                .queue::<T>()
                .map_or(0, |q| q.first.saturating_sub(self.next))
        } else {
            0
        }
    }
    /// Only yielded events are marked read. Dropping a partially consumed
    /// iterator leaves its tail available to this reader.
    pub fn read<'r, 'w: 'r>(&'r mut self, world: &'w World) -> impl Iterator<Item = &'w T> + 'r {
        let q = world.queue::<T>();
        let first = q.map_or(0, |q| q.first);
        if self.world != world.id {
            self.world = world.id;
            self.next = first;
        }
        self.next = self.next.max(first);
        let skip = (self.next - first) as usize;
        q.into_iter()
            .flat_map(|q| q.previous.iter().chain(&q.current))
            .skip(skip)
            .inspect(|_| self.next += 1)
    }
}
