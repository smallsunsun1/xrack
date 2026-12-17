//! A set of registered rigid batches shares one device allocation. Each
//! member owns a permanent root interval. Page ownership is frozen for a
//! complete renderer frame so subsequent queue writes cannot invalidate
//! commands already encoded by a different member.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Weak,
};

type Key = (usize, usize);
#[derive(Clone, Copy, Debug)]
pub(in crate::scene3d::world) struct Location {
    pub slot: usize,
    pub generation: u64,
    seen: u64,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scene3d::world) struct Bid {
    pub first: usize,
    pub score: u32,
    pub paired: bool,
}
#[derive(Default)]
struct Schedule {
    tick: Option<u64>,
    bids: BTreeMap<usize, (u64, Vec<Bid>)>,
    assigned: BTreeMap<Key, Location>,
    uploads: u32,
}
impl Schedule {
    fn offer(&mut self, tick: u64, id: usize, bids: &[Bid]) {
        let entry = self.bids.entry(id).or_default();
        if entry.0 == tick && !entry.1.is_empty() {
            // Multiple observers can submit the same catalog in one renderer
            // frame. Take the strongest request for each immutable group.
            if entry.1 != bids {
                entry.1.extend_from_slice(bids);
                entry
                    .1
                    .sort_unstable_by_key(|b| (b.first, std::cmp::Reverse(b.score)));
                entry.1.dedup_by_key(|b| b.first);
            }
        } else {
            entry.0 = tick;
            entry.1.clear();
            entry.1.extend_from_slice(bids);
        }
    }
    fn begin(&mut self, tick: u64, capacity: usize) {
        if self.tick == Some(tick) {
            return;
        }
        let previous = self.tick.replace(tick);
        self.uploads = 0;
        let mut ranked = vec![];
        for (&id, (when, offers)) in &self.bids {
            if Some(*when) != previous {
                continue;
            }
            // Scores have been propagated from children to parents. Sorting
            // equal scores by node index preserves the ancestor closure.
            ranked.extend(
                offers
                    .iter()
                    .map(|b| (std::cmp::Reverse(b.score), b.first, id, b.paired)),
            );
        }
        ranked.sort_unstable();
        let mut wanted = BTreeSet::new();
        let mut blocked = BTreeSet::new();
        for (_, i, id, paired) in ranked {
            if wanted.len() >= capacity {
                break;
            }
            if blocked.contains(&id) {
                continue;
            }
            if paired && capacity - wanted.len() < 2 {
                // Do not spend the last slot on half a transition or on
                // one of its descendants. A different batch can still use it.
                blocked.insert(id);
                continue;
            }
            wanted.insert((id, i));
            if paired {
                wanted.insert((id, i + 1));
            }
        }
        let mut cold: Vec<_> = self
            .assigned
            .iter()
            .filter_map(|(&key, slot)| {
                (!wanted.contains(&key)).then_some((std::cmp::Reverse(slot.seen), key))
            })
            .collect();
        cold.sort_unstable();
        let retain = capacity - wanted.len();
        let mut used = vec![false; capacity];
        for (k, slot) in &mut self.assigned {
            if wanted.contains(k) {
                slot.seen = tick;
            }
        }
        wanted.extend(cold.into_iter().take(retain).map(|(_, key)| key));
        self.assigned.retain(|key, value| {
            if !wanted.remove(key) {
                return false;
            }
            used[value.slot] = true;
            true
        });
        let free = used
            .into_iter()
            .enumerate()
            .filter_map(|(slot, u)| (!u).then_some(slot));
        for (key, slot) in wanted.into_iter().zip(free) {
            self.assigned.insert(
                key,
                Location {
                    slot,
                    generation: tick,
                    seen: tick,
                },
            );
        }
    }
}
struct Group {
    pinned: usize,
    pages: usize,
    limit: u32,
    devices: RefCell<Vec<Weak<Storage>>>,
}
struct Storage {
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    charge: budget::PageCharge,
    schedule: RefCell<Schedule>,
}
#[derive(Clone)]
pub(in crate::scene3d::world) struct Member {
    group: Rc<Group>,
    id: usize,
    pub root: usize,
}
pub(in crate::scene3d::world) struct Binding {
    member: Member,
    storage: Rc<Storage>,
}
impl Member {
    pub fn acquire(&self, d: &wgpu::Device, lease: &budget::Lease) -> Result<Binding, String> {
        let mut devices = self.group.devices.borrow_mut();
        devices.retain(|w| w.strong_count() > 0);
        if let Some(storage) = devices
            .iter()
            .filter_map(Weak::upgrade)
            .find(|s| &s.device == d)
        {
            return Ok(Binding {
                storage,
                member: self.clone(),
            });
        }
        let size = (self.group.pinned + self.group.pages * PAGE_VERTICES) as u64 * 112;
        let limits = d.limits();
        if size
            > limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
        {
            return Err("cluster pool exceeds the device storage limit".into());
        }
        let charge = lease.reserve_pages(size)?;
        let buffer = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shared cluster roots and refinement pages"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let storage = Rc::new(Storage {
            buffer,
            device: d.clone(),
            charge,
            schedule: Default::default(),
        });
        devices.push(Rc::downgrade(&storage));
        Ok(Binding {
            storage,
            member: self.clone(),
        })
    }
}
impl Binding {
    pub fn buffer(&self) -> wgpu::Buffer {
        self.storage.buffer.clone()
    }
    pub fn root(&self) -> usize {
        self.member.root
    }
    pub fn base(&self) -> usize {
        self.member.group.pinned
    }
    pub fn assign(&self, bids: &[Bid]) -> BTreeMap<usize, Location> {
        let tick = self.storage.charge.tick();
        let mut s = self.storage.schedule.borrow_mut();
        s.begin(tick, self.member.group.pages);
        let id = self.member.id;
        s.offer(tick, id, bids);
        s.assigned
            .range((id, 0)..=(id, usize::MAX))
            .map(|(&(_, i), &loc)| (i, loc))
            .collect()
    }
    pub fn admit_upload(&self) -> bool {
        let mut s = self.storage.schedule.borrow_mut();
        if s.uploads >= self.member.group.limit {
            return false;
        }
        s.uploads += 1;
        true
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        let mut s = self.storage.schedule.borrow_mut();
        s.bids.remove(&self.member.id);
        s.assigned.retain(|&(owner, _), _| owner != self.member.id);
    }
}
impl GpuWorld {
    /// Group already registered, not-yet-drawn batches. The physical page
    /// count is the sum of their budgets. The upload cap applies to all
    /// members together in addition to each member's local cap.
    pub fn share_cluster_pool(worlds: &[&Self], uploads_per_frame: u32) -> Result<(), String> {
        if worlds.len() < 2 || uploads_per_frame == 0 {
            return Err("expected multiple batches and a nonzero upload limit".into());
        }
        let mut states = Vec::with_capacity(worlds.len());
        let mut pinned = 0usize;
        let mut pages = 0usize;
        for gpu in worlds {
            let s = gpu
                .state
                .try_borrow_mut()
                .map_err(|_| "duplicate or busy cluster batch")?;
            let stream = s
                .catalog
                .stream
                .as_ref()
                .filter(|p| p.tree.is_some())
                .ok_or("only clustered geometry can share pages")?;
            if s.gpu.is_some() || s.catalog.arena.is_some() {
                return Err("group batches before allocation, once only".into());
            }
            pinned = pinned
                .checked_add(s.catalog.vertices)
                .ok_or("root overflow")?;
            pages = pages
                .checked_add(stream.budget.pages as usize)
                .ok_or("pool overflow")?;
            if pages > 7812 || pinned + pages * PAGE_VERTICES > 1_500_000 {
                return Err("split oversized cluster pool".into());
            }
            states.push(s);
        }
        let group = Rc::new(Group {
            pinned,
            pages,
            limit: uploads_per_frame,
            devices: Default::default(),
        });
        let mut root = 0;
        for (id, s) in states.iter_mut().enumerate() {
            s.catalog.arena = Some(Member {
                id,
                group: group.clone(),
                root,
            });
            root += s.catalog.vertices;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bid(first: usize, score: u32) -> Bid {
        Bid {
            first,
            score,
            paired: false,
        }
    }
    #[test]
    fn observers_merge_within_a_frame_and_real_demand_beats_forecasts() {
        let mut s = Schedule::default();
        s.begin(1, 2);
        s.offer(1, 0, &[bid(0, 4f32.to_bits()), bid(3, 0.9f32.to_bits())]);
        s.offer(1, 0, &[bid(0, 0.1f32.to_bits()), bid(2, 3f32.to_bits())]);
        s.offer(1, 1, &[bid(0, 0.99f32.to_bits())]);
        s.begin(2, 2);
        assert!(s.assigned.contains_key(&(0, 0)) && s.assigned.contains_key(&(0, 2)));
        s.offer(2, 1, &[bid(0, 2f32.to_bits()), bid(1, 1.1f32.to_bits())]);
        s.begin(3, 2);
        assert!(s.assigned.keys().all(|&(id, _)| id == 1));
    }

    #[test]
    fn last_free_slot_never_accepts_half_a_group() {
        let mut s = Schedule::default();
        s.begin(1, 2);
        s.bids.insert(
            0,
            (
                1,
                vec![
                    bid(0, 12),
                    Bid {
                        first: 1,
                        score: 11,
                        paired: true,
                    },
                    bid(4, 10),
                ],
            ),
        );
        s.bids.insert(1, (1, vec![bid(0, 9)]));
        s.begin(2, 2);
        assert_eq!(
            s.assigned.keys().copied().collect::<Vec<_>>(),
            vec![(0, 0), (1, 0)]
        );
    }
    #[test]
    fn allocation_is_frame_stable_and_reassigned_slots_change_generation() {
        let mut s = Schedule::default();
        s.begin(1, 2);
        s.bids.insert(0, (1, vec![bid(0, 10), bid(1, 9)]));
        s.begin(2, 2);
        let first = s.assigned[&(0, 0)];
        s.bids.insert(1, (2, vec![bid(0, 12), bid(1, 11)]));
        s.begin(2, 2);
        assert_eq!(s.assigned[&(0, 0)].slot, first.slot);
        s.begin(3, 2);
        assert!(!s.assigned.contains_key(&(0, 0)));
        s.bids.insert(0, (3, vec![bid(0, 20), bid(1, 18)]));
        s.begin(4, 2);
        assert_eq!(s.assigned[&(0, 0)].slot, first.slot);
        assert_ne!(s.assigned[&(0, 0)].generation, first.generation);
    }
}
