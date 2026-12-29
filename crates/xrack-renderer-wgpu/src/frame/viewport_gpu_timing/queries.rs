//! Timestamp storage shared by frame capture and the adaptive graph executor.
//! A frame can grow as commands arrive. Immutable graphs know their size up front.
use std::sync::mpsc;

pub(crate) struct QueryPages {
    sets: Vec<wgpu::QuerySet>,
    stride: usize,
    resolve: wgpu::Buffer,
    pub(super) read: wgpu::Buffer,
}

impl QueryPages {
    pub(crate) const PAGE: usize = wgpu::wgt::QUERY_SET_MAX_QUERIES as usize;
    const FRAME_PAGE: usize = 1024;
    const WIDTH: u64 = wgpu::QUERY_SIZE as u64;

    fn set(device: &wgpu::Device, count: usize) -> wgpu::QuerySet {
        device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("XRack GPU timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: count as u32,
        })
    }

    fn buffers(device: &wgpu::Device, size: u64) -> (wgpu::Buffer, wgpu::Buffer) {
        use wgpu::BufferUsages as U;
        let buffer = |usage, label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        (
            buffer(U::QUERY_RESOLVE | U::COPY_SRC, "XRack timestamp resolve"),
            buffer(U::COPY_DST | U::MAP_READ, "XRack timestamp readback"),
        )
    }

    fn allocate(device: &wgpu::Device, count: usize, stride: usize) -> Self {
        debug_assert!(count > 0 && stride.is_multiple_of(2) && stride <= Self::PAGE);
        debug_assert!(
            (stride as u64 * Self::WIDTH).is_multiple_of(wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT)
        );
        let sets = (0..count)
            .step_by(stride)
            .map(|start| Self::set(device, (count - start).min(stride)))
            .collect();
        let (resolve, read) = Self::buffers(device, count as u64 * Self::WIDTH);
        Self {
            sets,
            stride,
            resolve,
            read,
        }
    }

    pub(crate) fn new(device: &wgpu::Device, pairs: usize) -> Self {
        Self::allocate(device, pairs * 2, Self::PAGE)
    }

    pub(super) fn frame(device: &wgpu::Device) -> Self {
        Self::allocate(device, Self::FRAME_PAGE, Self::FRAME_PAGE)
    }

    #[cfg(test)]
    pub(crate) fn page_count(&self) -> usize {
        self.sets.len()
    }

    /// Only the frame recorder calls this, assigning pairs in order. A page
    /// is never replaced while it can be referenced by a command buffer.
    pub(super) fn reserve(
        &mut self,
        device: &wgpu::Device,
        pair: usize,
    ) -> Option<(wgpu::QuerySet, u32)> {
        let index = pair.checked_mul(2)?;
        let page = index / self.stride;
        if page == self.sets.len() {
            let capacity = page.checked_add(1)?.checked_mul(self.stride)?;
            let bytes = (capacity as u64).checked_mul(Self::WIDTH)?;
            let limit = device.limits().max_buffer_size;
            if bytes > limit {
                return None;
            }
            if bytes > self.read.size() {
                // The old buffers have not been submitted in this frame.
                let size = bytes
                    .checked_next_power_of_two()
                    .unwrap_or(bytes)
                    .min(limit);
                (self.resolve, self.read) = Self::buffers(device, size);
            }
            self.sets.push(Self::set(device, self.stride));
        }
        Some((self.sets.get(page)?.clone(), (index % self.stride) as u32))
    }

    pub(crate) fn stamp(&self, encoder: &mut wgpu::CommandEncoder, index: usize) {
        encoder.write_timestamp(
            &self.sets[index / self.stride],
            (index % self.stride) as u32,
        );
    }

    pub(super) fn resolve(&self, encoder: &mut wgpu::CommandEncoder, pairs: usize) -> u64 {
        let count = pairs * 2;
        for start in (0..count).step_by(self.stride) {
            let n = (count - start).min(self.stride);
            encoder.resolve_query_set(
                &self.sets[start / self.stride],
                0..n as u32,
                &self.resolve,
                start as u64 * Self::WIDTH,
            );
        }
        let bytes = count as u64 * Self::WIDTH;
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, bytes);
        bytes
    }

    pub(crate) fn finish(
        &self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> mpsc::Receiver<Option<Vec<u64>>> {
        let size = self.resolve(encoder, (self.read.size() / (2 * Self::WIDTH)) as usize);
        let b = self.read.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&self.read, wgpu::MapMode::Read, 0..size, move |result| {
            let row = if result.is_ok() {
                let v = b.slice(..).get_mapped_range().ok().map(|v| {
                    v.as_chunks::<8>()
                        .0
                        .iter()
                        .copied()
                        .map(u64::from_ne_bytes)
                        .collect()
                });
                b.unmap();
                v
            } else {
                None
            };
            let _ = tx.try_send(row);
        });
        rx
    }
}
