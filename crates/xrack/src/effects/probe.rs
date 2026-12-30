//! Single-slot inspection does not subscribe to gameplay events. Keep one
//! small transfer in flight even when the user scrubs through a large pool.
use super::{Backend, GpuSystem, HEADER, STRIDE, Usage, fx, mpsc, w};

/// A committed simulation cursor, distinct from the zero-based event index.
#[derive(Clone, Copy, Debug)]
pub struct SlotSample {
    pub backend: Backend,
    pub tick: u64,
    pub slot: Option<u32>,
    pub stats: fx::Statistics,
    pub particle: Option<fx::Particle>,
}

struct Transfer {
    buffer: w::Buffer,
    status: mpsc::Receiver<Result<(), w::BufferAsyncError>>,
    tick: u64,
    slot: Option<u32>,
}
impl Transfer {
    fn issue(gpu: &GpuSystem, queue: &w::Queue, slot: Option<u32>) -> Self {
        let d = &gpu.device;
        let bytes = HEADER + if slot.is_some() { STRIDE } else { 0 };
        let buffer = d.create_buffer(&w::BufferDescriptor {
            label: Some("Effect inspector slot"),
            size: bytes,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = d.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&gpu.events, 0, &buffer, 0, HEADER);
        if let Some(i) = slot {
            encoder.copy_buffer_to_buffer(
                &gpu.particles,
                u64::from(i) * STRIDE,
                &buffer,
                HEADER,
                STRIDE,
            );
        }
        let (tx, status) = mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&buffer, w::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        queue.submit([encoder.finish()]);
        Self {
            buffer,
            status,
            slot,
            tick: gpu.tick(),
        }
    }
    fn finish(self) -> Result<SlotSample, String> {
        let bytes = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        let mut words = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes);
        let mut header = [0; fx::HEADER_WORDS];
        for item in &mut header {
            *item = words.next().ok_or("Short statistics header")?;
        }
        let particle = if self.slot.is_some() {
            let mut state = [0; fx::EVENT_WORDS];
            for item in &mut state {
                *item = words.next().ok_or("Short particle sample")?;
            }
            Some(fx::Particle::from_words(&state).ok_or("Invalid particle sample")?)
        } else {
            None
        };
        drop(bytes);
        self.buffer.unmap();
        Ok(SlotSample {
            backend: Backend::Compute,
            tick: self.tick,
            slot: self.slot,
            stats: fx::Statistics::from_words(header),
            particle,
        })
    }
}
#[derive(Default)]
pub(super) struct Observer {
    pending: Option<Transfer>,
    last: Option<SlotSample>,
}
impl Observer {
    pub fn read(
        &mut self,
        gpu: &GpuSystem,
        queue: &w::Queue,
        slot: Option<u32>,
    ) -> Result<Option<SlotSample>, String> {
        if slot.is_some_and(|index| index >= gpu.program().count) {
            return Err("The selected particle slot is outside the GPU pool".into());
        }
        if let Some(staging) = self.pending.take() {
            gpu.device
                .poll(w::PollType::Poll)
                .map_err(|e| e.to_string())?;
            match staging.status.try_recv() {
                Ok(Ok(())) => self.last = Some(staging.finish()?),
                Ok(Err(e)) => return Err(e.to_string()),
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(staging),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("Slot readback was cancelled".into());
                }
            }
        }
        let sample = self.last.filter(|value| value.slot == slot);
        if self.pending.is_none() && sample.is_none_or(|value| value.tick != gpu.tick()) {
            self.pending = Some(Transfer::issue(gpu, queue, slot));
        }
        Ok(sample)
    }
}
