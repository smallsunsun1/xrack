//! Account for physical atlas bytes across cameras on one UI thread and device. A page
//! cache remains charged while any world still owns its device resources.
use super::{Rc, RefCell, VirtualTexture};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub struct DeviceUsage {
    pub limit: u64,
    pub reserved_bytes: u64,
    pub peak_bytes: u64,
    /// Persistent probe history, light bins, visibility masks and occupancy.
    /// This is a subset of reserved_bytes. Scratch is shared separately.
    pub lighting_bytes: u64,
    pub lighting_limit: u64,
    pub scratch_bytes: u64,
    pub scratch_saved_bytes: u64,
    /// Bytes in shared immutable vertex streams and duplicate uploads avoided.
    pub geometry_bytes: u64,
    pub geometry_saved_bytes: u64,
    pub cluster_pool_bytes: u64,
    pub cluster_depth_bytes: u64,
    pub rejected: u64,
}
impl Default for DeviceUsage {
    fn default() -> Self {
        Self {
            limit: u64::MAX,
            reserved_bytes: 0,
            peak_bytes: 0,
            lighting_bytes: 0,
            lighting_limit: u64::MAX,
            scratch_bytes: 0,
            scratch_saved_bytes: 0,
            geometry_bytes: 0,
            geometry_saved_bytes: 0,
            cluster_pool_bytes: 0,
            cluster_depth_bytes: 0,
            rejected: 0,
        }
    }
}
impl DeviceUsage {
    fn resize(&mut self, old: u64, new: u64) -> Result<(), String> {
        let remaining = self.reserved_bytes - old;
        if new > self.limit.saturating_sub(remaining) {
            self.rejected += 1;
            return Err(format!(
                "GPU world needs {new} bytes with {remaining} already reserved, device budget {}",
                self.limit
            ));
        }
        self.reserved_bytes = remaining + new;
        self.peak_bytes = self.peak_bytes.max(self.reserved_bytes);
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub(super) enum Storage {
    Batch,
    Depth,
    View,
}
#[cfg(not(xrg_experiment))]
struct Scratch {
    buffers: [wgpu::Buffer; 3],
    bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureLimits {
    pub atlas_bytes: u64,
    pub upload_bytes_per_frame: u64,
}
impl Default for TextureLimits {
    fn default() -> Self {
        Self {
            atlas_bytes: 512 << 20,
            upload_bytes_per_frame: 16 << 20,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct TextureUsage {
    pub limits: TextureLimits,
    pub resident_bytes: u64,
    pub peak_bytes: u64,
    pub active_atlases: u64,
    pub uploaded_this_frame: u64,
    /// Current soft upload allowance. The hard limit is unchanged.
    pub frame_upload_allowance: u64,
    pub uploads_deferred: u64,
    pub denied_atlases: u64,
}
impl Default for TextureUsage {
    fn default() -> Self {
        let limits = TextureLimits::default();
        Self {
            limits,
            resident_bytes: 0,
            peak_bytes: 0,
            active_atlases: 0,
            uploaded_this_frame: 0,
            frame_upload_allowance: limits.upload_bytes_per_frame,
            uploads_deferred: 0,
            denied_atlases: 0,
        }
    }
}
struct SharedGeometry {
    key: u64,
    // A hash alone must never decide that two submitted meshes are equal.
    data: Box<[u8]>,
    buffer: wgpu::Buffer,
}
#[derive(Default)]
struct Book {
    depth: std::collections::BTreeMap<u64, std::rc::Weak<DepthScratch>>,
    geometry: std::collections::BTreeMap<u64, std::rc::Weak<SharedGeometry>>,
    device: Option<wgpu::Device>,
    usage: TextureUsage,
    memory: DeviceUsage,
    #[cfg(not(xrg_experiment))]
    scratch: std::collections::BTreeMap<u64, std::rc::Weak<Scratch>>,
    tick: u64,
    last_depth_probe: Option<u64>,
    waiting: VecDeque<(u64, u64)>,
}
#[derive(Clone, Default)]
pub(crate) struct Pool(Rc<RefCell<Book>>);

pub(super) struct Lease {
    pool: Pool,
    owner: u64,
    bytes: u64,
    pub slots: u32,
    lighting: u64,
    reserved: [u64; 3],
    geometry: Option<Rc<SharedGeometry>>,
    #[cfg(not(xrg_experiment))]
    scratch: Option<Rc<Scratch>>,
}
impl Pool {
    /// GPU worlds and their extension registrations are owner-thread local.
    /// A preview and generated host sharing a device must also share leases.
    pub(crate) fn for_device(device: &wgpu::Device) -> Self {
        thread_local! {
            static DEVICES:RefCell<Vec<std::rc::Weak<RefCell<Book>>>>=const {RefCell::new(Vec::new())};
        }
        DEVICES.with(|devices| {
            let mut entries = devices.borrow_mut();
            entries.retain(|weak| weak.strong_count() > 0);
            for book in entries.iter().filter_map(std::rc::Weak::upgrade) {
                let same = book.borrow().device.as_ref().is_some_and(|d| {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        use crate::compilation::device_identity;
                        d == device
                            && device_identity(d)
                                .is_some_and(|key| Some(key) == device_identity(device))
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        d == device
                    }
                });
                if same {
                    return Self(book);
                }
            }
            let pool = Self::default();
            pool.0.borrow_mut().device = Some(device.clone());
            entries.push(Rc::downgrade(&pool.0));
            pool
        })
    }

    pub fn set_memory_limit(&self, bytes: u64) -> Result<(), String> {
        let mut b = self.0.borrow_mut();
        if bytes < b.memory.reserved_bytes {
            return Err("device limit is below active world reservations".into());
        }
        b.memory.limit = bytes;
        Ok(())
    }
    pub fn set_lighting_limit(&self, bytes: u64) -> Result<(), String> {
        let mut book = self.0.borrow_mut();
        if bytes < book.memory.lighting_bytes {
            return Err("Lighting budget is below active world allocations".into());
        }
        book.memory.lighting_limit = bytes;
        Ok(())
    }
    pub fn memory(&self) -> DeviceUsage {
        self.0.borrow().memory
    }
    pub fn usage(&self) -> TextureUsage {
        self.0.borrow().usage
    }
    pub fn configure(&self, limits: TextureLimits) -> Result<(), String> {
        let mut book = self.0.borrow_mut();
        if limits.atlas_bytes < 8 || limits.upload_bytes_per_frame < 4 {
            return Err("GPU page budget is below minimum tile size".into());
        }
        if book.usage.active_atlases != 0
            && (limits.atlas_bytes < book.usage.resident_bytes
                || limits.upload_bytes_per_frame < book.usage.limits.upload_bytes_per_frame)
        {
            return Err("release live atlas leases before reducing their budgets".into());
        }
        book.usage.limits = limits;
        book.usage.frame_upload_allowance = limits.upload_bytes_per_frame;
        Ok(())
    }
    pub fn begin_frame(&self) {
        let mut book = self.0.borrow_mut();
        let previous = book.tick;
        book.tick = previous.wrapping_add(1);
        book.usage.uploaded_this_frame = 0;
        book.usage.frame_upload_allowance = book.usage.limits.upload_bytes_per_frame;
        book.waiting.retain(|(_, seen)| *seen == previous);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn limit_frame_uploads(&self, divisor: u64) {
        let mut b = self.0.borrow_mut();
        b.usage.frame_upload_allowance = b.usage.limits.upload_bytes_per_frame / divisor.max(1);
    }
    pub(super) fn reserve(&self, owner: u64, vt: &VirtualTexture) -> Result<Option<Lease>, String> {
        let bytes = vt.root.len() as u64;
        let usage = self.usage();
        let slots = ((usage.limits.atlas_bytes - usage.resident_bytes) / bytes)
            .min(u64::from(vt.slots)) as u32;
        if slots < 2 || bytes > usage.limits.upload_bytes_per_frame {
            self.0.borrow_mut().usage.denied_atlases += 1;
            return Err("GPU world texture budget cannot fit two slots and one upload".into());
        }
        if !self.admit(owner, bytes) {
            return Ok(None);
        }
        let mut b = self.0.borrow_mut();
        b.memory.resize(0, bytes * u64::from(slots))?;
        b.usage.active_atlases += 1;
        b.usage.resident_bytes += bytes * u64::from(slots);
        b.usage.peak_bytes = b.usage.peak_bytes.max(b.usage.resident_bytes);
        Ok(Some(Lease {
            pool: self.clone(),
            owner,
            bytes,
            slots,
            lighting: 0,
            reserved: [0; 3],
            geometry: None,
            #[cfg(not(xrg_experiment))]
            scratch: None,
        }))
    }
    // Give an atlas deferred on the previous frame the first chance to
    // upload. Expire absent viewports so they cannot block an active one.
    fn admit(&self, owner: u64, bytes: u64) -> bool {
        let mut b = self.0.borrow_mut();
        let tick = b.tick;
        let blocked = b
            .waiting
            .front()
            .is_some_and(|&(id, seen)| id != owner && seen != tick);
        // An oversized first page may consume the soft allowance. Existing
        // hard limits and the previous frame's fair ordering always apply.
        let used = b.usage.uploaded_this_frame;
        let ok = !blocked
            && bytes <= b.usage.limits.upload_bytes_per_frame.saturating_sub(used)
            && (used == 0 || bytes <= b.usage.frame_upload_allowance.saturating_sub(used));
        if let Some(index) = b.waiting.iter().position(|&(id, _)| id == owner) {
            if ok {
                b.waiting.remove(index);
            } else {
                b.waiting[index].1 = tick;
            }
        } else if !ok {
            b.waiting.push_back((owner, tick));
        }
        if !ok {
            b.usage.uploads_deferred += 1;
        }
        ok
    }
}
// Reduction and cut rejection finish in command order before the next
// batch starts its prepass. Share only the scratch interval array, never
// parameters, selection, indirect arguments or asynchronous readbacks.
pub(super) struct DepthScratch {
    pool: Pool,
    pub buffer: wgpu::Buffer,
}
impl Drop for DepthScratch {
    fn drop(&mut self) {
        let bytes = self.buffer.size();
        let mut book = self.pool.0.borrow_mut();
        book.memory.cluster_depth_bytes -= bytes;
        book.memory.reserved_bytes -= bytes;
        book.depth.remove(&bytes);
    }
}
pub(super) struct PageCharge {
    pool: Pool,
    bytes: u64,
}
impl PageCharge {
    pub fn tick(&self) -> u64 {
        self.pool.0.borrow().tick
    }
}
impl Drop for PageCharge {
    fn drop(&mut self) {
        let mut b = self.pool.0.borrow_mut();
        b.memory.cluster_pool_bytes -= self.bytes;
        b.memory.reserved_bytes -= self.bytes;
    }
}
impl Lease {
    /// Spread cold probes across this device. Established high-yield
    /// batches continue independently and never compete for this slot.
    pub(super) fn admit_depth_probe(&self) -> bool {
        let mut book = self.pool.0.borrow_mut();
        if book.last_depth_probe == Some(book.tick) {
            return false;
        }
        book.last_depth_probe = Some(book.tick);
        true
    }
    pub(super) fn cluster_depth(
        &self,
        d: &wgpu::Device,
        bytes: u64,
    ) -> Result<Rc<DepthScratch>, String> {
        let mut book = self.pool.0.borrow_mut();
        if let Some(scratch) = book.depth.get(&bytes).and_then(std::rc::Weak::upgrade) {
            return Ok(scratch);
        }
        book.memory.resize(0, bytes)?;
        book.memory.cluster_depth_bytes += bytes;
        let scratch = Rc::new(DepthScratch {
            pool: self.pool.clone(),
            buffer: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Shared cluster depth intervals"),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
        });
        book.depth.insert(bytes, Rc::downgrade(&scratch));
        Ok(scratch)
    }
    pub(super) fn reserve_pages(&self, bytes: u64) -> Result<PageCharge, String> {
        let mut b = self.pool.0.borrow_mut();
        b.memory.resize(0, bytes)?;
        b.memory.cluster_pool_bytes += bytes;
        Ok(PageCharge {
            pool: self.pool.clone(),
            bytes,
        })
    }
    pub(super) fn geometry(
        &mut self,
        d: &wgpu::Device,
        data: Vec<u8>,
    ) -> Result<wgpu::Buffer, String> {
        use std::hash::{DefaultHasher, Hasher};
        const CPU_BUDGET: u64 = 16 << 20;
        let len = data.len() as u64;
        let upload = |bytes: &[u8]| {
            crate::scene3d::buffer(d, "Skinned triangles", bytes, wgpu::BufferUsages::STORAGE)
        };
        let mut hash = DefaultHasher::new();
        hash.write(&data);
        let key = hash.finish();
        let mut b = self.pool.0.borrow_mut();
        if let Some(shared) = b.geometry.get(&key).and_then(std::rc::Weak::upgrade)
            && shared.data.as_ref() == data.as_slice()
        {
            b.memory.geometry_saved_bytes += len;
            let buffer = shared.buffer.clone();
            self.geometry = Some(shared);
            return Ok(buffer);
        }
        b.memory.resize(0, len)?;
        if b.memory.geometry_bytes + len > CPU_BUDGET || b.geometry.contains_key(&key) {
            self.reserved[Storage::Batch as usize] += len;
            return Ok(upload(&data));
        }
        let buffer = upload(&data);
        let shared = Rc::new(SharedGeometry {
            key,
            data: data.into_boxed_slice(),
            buffer: buffer.clone(),
        });
        b.memory.geometry_bytes += len;
        b.geometry.insert(key, Rc::downgrade(&shared));
        self.geometry = Some(shared);
        Ok(buffer)
    }
    pub(super) fn admit_lighting(&mut self, bytes: u64) -> Result<(), String> {
        let mut b = self.pool.0.borrow_mut();
        let remaining = b.memory.lighting_bytes - self.lighting;
        if bytes > b.memory.lighting_limit.saturating_sub(remaining) {
            b.memory.rejected += 1;
            return Err(format!(
                "World lighting requires {bytes} bytes with {remaining} in use, limit {}",
                b.memory.lighting_limit
            ));
        }
        b.memory.lighting_bytes = remaining + bytes;
        self.lighting = bytes;
        Ok(())
    }
    pub(super) fn grow_batch(&mut self, bytes: u64) -> Result<(), String> {
        let bytes = bytes
            .checked_sub(self.geometry.as_ref().map_or(0, |g| g.data.len() as u64))
            .ok_or("invalid geometry reservation")?;
        self.charge(
            Storage::Batch,
            bytes.max(self.reserved[Storage::Batch as usize]),
        )
    }
    pub(super) fn charge(&mut self, kind: Storage, bytes: u64) -> Result<(), String> {
        let previous = &mut self.reserved[kind as usize];
        if *previous == bytes {
            return Ok(());
        }
        self.pool.0.borrow_mut().memory.resize(*previous, bytes)?;
        *previous = bytes;
        Ok(())
    }
    // Injection and both propagation arrays are transient. A complete GI
    // chain runs in command order before the next world may overwrite them.
    // The per-world history and occupancy never enter this pool.
    #[cfg(not(xrg_experiment))]
    pub(super) fn scratch(
        &mut self,
        device: &wgpu::Device,
        bytes: u64,
    ) -> Result<[wgpu::Buffer; 3], String> {
        let mut b = self.pool.0.borrow_mut();
        let shared = if let Some(live) = b.scratch.get(&bytes).and_then(std::rc::Weak::upgrade) {
            b.memory.scratch_saved_bytes += 3 * bytes;
            live
        } else {
            b.memory.resize(0, 3 * bytes)?;
            b.memory.scratch_bytes += 3 * bytes;
            let buffers = ["GI injection", "GI ping", "GI pong"].map(|label| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            });
            let block = Rc::new(Scratch { bytes, buffers });
            b.scratch.insert(bytes, Rc::downgrade(&block));
            block
        };
        let handles = shared.buffers.clone();
        self.scratch = Some(shared);
        Ok(handles)
    }

    pub fn matches(&self, pool: &Pool) -> bool {
        Rc::ptr_eq(&self.pool.0, &pool.0)
    }
    pub fn admit(&self) -> bool {
        self.pool.admit(self.owner, self.bytes)
    }
    pub fn uploaded(&self) {
        self.pool.0.borrow_mut().usage.uploaded_this_frame += self.bytes;
    }
    pub fn size(&self) -> u64 {
        self.bytes * u64::from(self.slots)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut b = self.pool.0.borrow_mut();
        b.memory.lighting_bytes -= self.lighting;
        b.memory.reserved_bytes -= self.size() + self.reserved.iter().sum::<u64>();
        #[cfg(not(xrg_experiment))]
        if let Some(block) = &self.scratch {
            if Rc::strong_count(block) == 1 {
                b.scratch.remove(&block.bytes);
                b.memory.scratch_bytes -= block.bytes * 3;
                b.memory.reserved_bytes -= block.bytes * 3;
            } else {
                b.memory.scratch_saved_bytes -= block.bytes * 3;
            }
        }
        if let Some(block) = &self.geometry {
            let size = block.data.len() as u64;
            if Rc::strong_count(block) == 1 {
                b.geometry.remove(&block.key);
                b.memory.geometry_bytes -= size;
                b.memory.reserved_bytes -= size;
            } else {
                b.memory.geometry_saved_bytes -= size;
            }
        }
        b.usage.resident_bytes -= self.size();
        b.usage.active_atlases -= 1;
        b.waiting.retain(|&(id, _)| id != self.owner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn throttled_uploads_keep_progress_and_restore_the_hard_limit() {
        let p = Pool::default();
        p.configure(TextureLimits {
            atlas_bytes: 512,
            upload_bytes_per_frame: 32,
        })
        .unwrap();
        p.begin_frame();
        p.limit_frame_uploads(4);
        assert!(p.admit(1, 16));
        p.0.borrow_mut().usage.uploaded_this_frame = 16;
        assert!(!p.admit(2, 16));
        p.begin_frame();
        assert!(!p.admit(1, 16));
        assert!(p.admit(2, 16));
        p.0.borrow_mut().usage.uploaded_this_frame = 16;
        assert!(p.admit(1, 16));
        assert_eq!(p.usage().limits.upload_bytes_per_frame, 32);
    }
    #[test]
    fn atlas_leases_shrink_charge_rotate_and_release() {
        let pool = Pool::default();
        let vt = VirtualTexture {
            edge: 2,
            side: 2,
            slots: 4,
            uploads_per_frame: 2,
            root: vec![1; 16],
        };
        pool.configure(TextureLimits {
            atlas_bytes: 96,
            upload_bytes_per_frame: 16,
        })
        .unwrap();
        let first = pool.reserve(1, &vt).unwrap().unwrap();
        first.uploaded();
        assert!(pool.reserve(2, &vt).unwrap().is_none());
        pool.begin_frame();
        assert!(!first.admit());
        let second = pool.reserve(2, &vt).unwrap().unwrap();
        second.uploaded();
        assert_eq!(second.slots, 2);
        assert!(pool.reserve(3, &vt).is_err());
        assert_eq!(pool.usage().resident_bytes, 96);
        pool.begin_frame();
        assert!(!second.admit());
        assert!(first.admit());
        first.uploaded();
        drop((first, second));
        assert_eq!(pool.usage().active_atlases, 0);
        assert_eq!(pool.usage().resident_bytes, 0);
        assert_eq!(pool.usage().peak_bytes, 96);
    }
}
