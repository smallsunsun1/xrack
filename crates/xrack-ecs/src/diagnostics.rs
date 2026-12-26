//! Read-only, on-demand accounting of ECS-owned buffers. These numbers
//! include reserved capacity. A String, Vec, Arc or component-owned handle
//! contributes its inline size, never a guess about its pointee's lifetime.
use crate::{Slot, World};
use std::mem::{size_of, size_of_val};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentUsage {
    pub name: &'static str,
    pub rows: usize,
    pub live_bytes: usize,
    pub reserved_bytes: usize,
    pub index_bytes: usize,
    pub last_write: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventUsage {
    pub name: &'static str,
    pub previous: usize,
    pub current: usize,
    pub sent: u64,
    pub reserved_bytes: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldUsage {
    pub entities: usize,
    pub slots: usize,
    pub slot_bytes: usize,
    pub archetype_index_bytes: usize,
    pub resource_count: usize,
    pub resource_bytes: usize,
    pub components: Vec<ComponentUsage>,
    pub events: Vec<EventUsage>,
}
impl WorldUsage {
    pub fn buffer_bytes(&self) -> usize {
        self.slot_bytes
            + self.archetype_index_bytes
            + self.resource_bytes
            + self
                .components
                .iter()
                .map(|c| c.reserved_bytes + c.index_bytes)
                .sum::<usize>()
            + self.events.iter().map(|e| e.reserved_bytes).sum::<usize>()
    }
    pub fn current_events(&self) -> usize {
        self.events.iter().map(|e| e.current).sum()
    }
}
impl World {
    /// Diagnostic sampling does not advance readers or increment revisions.
    pub fn storage_usage(&self) -> WorldUsage {
        let mut components = self
            .columns
            .values()
            .map(|column| column.usage())
            .collect::<Vec<_>>();
        components.sort_unstable_by_key(|v| {
            (std::cmp::Reverse(v.reserved_bytes + v.index_bytes), v.name)
        });
        let mut events = self.streams.values().map(|q| q.usage()).collect::<Vec<_>>();
        events.sort_unstable_by_key(|v| (std::cmp::Reverse(v.current), v.name));
        WorldUsage {
            entities: self.len(),
            slots: self.slots.len(),
            slot_bytes: self.slots.capacity() * size_of::<Slot>()
                + self.free.capacity() * size_of::<usize>(),
            archetype_index_bytes: self.layout.as_ref().map_or(0, |l| l.index_bytes()),
            resource_count: self.resources.len(),
            resource_bytes: self.resources.values().map(|r| size_of_val(&**r)).sum(),
            components,
            events,
        }
    }
}

#[cfg(test)]
#[test]
fn snapshots_are_read_only_and_track_buffers_after_retirement() {
    use crate::{Component, EventReader};
    #[derive(Clone, Copy)]
    struct Block([u8; 64]);
    impl Component for Block {}
    let mut w = World::new();
    let e = w.spawn((Block([6; 64]),));
    let mut reader = EventReader::<u32>::default();
    w.send(3u32);
    w.advance_events();
    w.send(4u32);
    let rev = w.revision();
    let usage = w.storage_usage();
    assert_eq!(w.revision(), rev);
    assert_eq!(w.get::<Block>(e).unwrap().0[0], 6);
    assert_eq!(usage.components[0].live_bytes, 64);
    assert_eq!(usage.current_events(), 1);
    assert_eq!(usage.events[0].previous, 1);
    assert_eq!(usage.events[0].sent, 2);
    assert_eq!(reader.read(&w).copied().collect::<Vec<_>>(), [3, 4]);
    w.despawn(e);
    w.advance_events();
    let empty = w.storage_usage();
    assert_eq!(empty.components[0].live_bytes, 0);
    assert!(empty.components[0].reserved_bytes >= 64);
    assert_eq!(empty.current_events(), 0);
    assert_eq!(empty.events[0].sent, 2);
    assert!(usage.buffer_bytes() >= 64);
}
