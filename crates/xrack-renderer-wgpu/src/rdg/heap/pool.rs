//! Recycle only the allocation. Image wrappers and alias events belong to
//! a single execution, including on a retained graph. Every lease is owned
//! by the command timeline until the queue retires all of its submissions.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub capacity: u64,
    pub idle: u64,
    pub in_flight: u64,
    pub hits: u64,
    pub misses: u64,
    pub evicted: u64,
}

impl Stats {
    fn new(capacity: u64) -> Self {
        Self {
            capacity,
            idle: 0,
            in_flight: 0,
            hits: 0,
            misses: 0,
            evicted: 0,
        }
    }
}

#[derive(Clone)]
pub(super) enum Block {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    Vulkan(Arc<super::vulkan::Memory>),
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    Dx12(windows::Win32::Graphics::Direct3D12::ID3D12Heap),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub bytes: u64,
    // One pool belongs to a single backend. Vulkan uses the memory type
    // index. D3D12 uses the heap alignment for RT/DS-only heaps.
    pub class: u64,
}
struct Entry<T> {
    key: Key,
    handle: T,
}

struct Ledger<T> {
    entries: VecDeque<Entry<T>>,
    stats: Stats,
}
impl<T> Ledger<T> {
    fn new(capacity: u64) -> Self {
        Self {
            entries: VecDeque::new(),
            stats: Stats::new(capacity),
        }
    }
    fn take(&mut self, key: Key) -> Option<T> {
        self.stats.in_flight = self.stats.in_flight.saturating_add(key.bytes);
        if let Some(i) = self.entries.iter().position(|e| e.key == key)
            && let Some(entry) = self.entries.remove(i)
        {
            self.stats.idle -= key.bytes;
            self.stats.hits += 1;
            return Some(entry.handle);
        }
        self.stats.misses += 1;
        None
    }
    fn release(&mut self, key: Key, handle: Option<T>) -> Vec<T> {
        self.stats.in_flight -= key.bytes;
        let mut expired = Vec::new();
        if let Some(handle) = handle {
            if key.bytes > self.stats.capacity {
                expired.push(handle);
                return expired;
            }
            self.entries.push_front(Entry { key, handle });
            self.stats.idle += key.bytes;
        }
        while self.stats.idle > self.stats.capacity || self.entries.len() > 32 {
            let Some(old) = self.entries.pop_back() else {
                break;
            };
            self.stats.idle -= old.key.bytes;
            self.stats.evicted += 1;
            expired.push(old.handle);
        }
        expired
    }
}

struct Inner {
    blocks: Mutex<Ledger<Block>>,
    // Cached Vulkan allocations are destroyed before this guard is released.
    _device: wgpu::Device,
}

#[derive(Clone)]
pub(in crate::rdg) struct Pool(Arc<Inner>);
impl Pool {
    pub fn new(device: &wgpu::Device) -> Self {
        Self(Arc::new(Inner {
            blocks: Mutex::new(Ledger::new(64 << 20)),
            _device: device.clone(),
        }))
    }
    pub fn stats(&self) -> Stats {
        self.0.blocks.lock().map_or(Stats::new(0), |b| b.stats)
    }
    pub fn limit(&self, bytes: u64) {
        let expired = if let Ok(mut b) = self.0.blocks.lock() {
            b.stats.capacity = bytes;
            b.release(Key { bytes: 0, class: 0 }, None)
        } else {
            Vec::new()
        };
        drop(expired);
    }
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub(super) fn acquire(
        &self,
        key: Key,
        allocate: impl FnOnce() -> Result<Block, String>,
    ) -> Result<(Block, Lease, bool), String> {
        let cached = self
            .0
            .blocks
            .lock()
            .map_err(|_| "transient pool unavailable")?
            .take(key);
        let hit = cached.is_some();
        let mut lease = Lease {
            pool: Arc::downgrade(&self.0),
            key,
            handle: None,
        };
        let handle = if let Some(block) = cached {
            block
        } else {
            allocate()?
        };
        lease.handle = Some(handle.clone());
        Ok((handle, lease, hit))
    }
}

pub(super) struct Lease {
    pool: Weak<Inner>,
    key: Key,
    handle: Option<Block>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(pool) = self.pool.upgrade() {
            let expired = if let Ok(mut b) = pool.blocks.lock() {
                b.release(self.key, self.handle.take())
            } else {
                Vec::new()
            };
            // Backend destruction may acquire its own locks.
            drop(expired);
        }
    }
}

#[test]
fn rdg_heap_pool_waits_for_retirement_and_matches_device_requirements() {
    let mut book = Ledger::new(1024);
    let a = Key {
        class: 1,
        bytes: 512,
    };
    let b = Key { class: 2, ..a };
    assert_eq!(book.take(a), None);
    assert_eq!(book.take(a), None);
    assert_eq!(book.stats.in_flight, 1024);
    assert!(book.release(a, Some(3)).is_empty());
    assert_eq!(book.take(b), None);
    assert_eq!(book.take(a), Some(3));
    assert_eq!(book.stats.hits, 1);
    assert!(book.release(a, Some(3)).is_empty());
    assert!(book.release(b, Some(4)).is_empty());
    assert_eq!(book.release(a, Some(5)), [3]);
    assert_eq!(book.stats.in_flight, 0);
    assert_eq!(book.stats.idle, 1024);
    assert_eq!(book.stats.evicted, 1);
    assert_eq!(book.take(a), Some(5));
    assert!(book.release(a, None).is_empty());
    assert_eq!(book.stats.in_flight, 0);
}
