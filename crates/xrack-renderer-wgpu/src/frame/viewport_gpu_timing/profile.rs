//! Sample a contiguous range of up to sixteen real passes. Reuse viewport
//! timestamps when present. Standalone probes never wait or submit work.
use super::{ACTIVE, Passes};
use std::{cell::RefCell, rc::Rc, sync::mpsc};

type Reply = mpsc::SyncSender<Option<u64>>;

pub(super) struct Span {
    start: usize,
    count: usize,
    reply: Reply,
}

// Recording reserves timestamp pairs in Labels. Passes::entries is populated
// only when the readback is polled, after the probe has already finished.
fn recorded_count(passes: &Passes) -> Option<usize> {
    let labels = passes.labels.lock().unwrap_or_else(|p| p.into_inner());
    (!labels.truncated).then_some(labels.entries.len())
}

pub(crate) struct FeatureSpan(Rc<RefCell<Passes>>, usize);
impl FeatureSpan {
    pub fn start() -> Option<Self> {
        ACTIVE.with_borrow(|active| {
            let timing = active.as_ref()?.timing.as_ref()?;
            let start = recorded_count(&timing.passes.borrow())?;
            Some(Self(timing.passes.clone(), start))
        })
    }
    pub fn finish(self) -> Option<(u64, mpsc::Receiver<Option<u64>>)> {
        let mut passes = self.0.borrow_mut();
        let count = recorded_count(&passes)?.checked_sub(self.1)?;
        if count == 0 {
            return None;
        }
        let (reply, rx) = mpsc::sync_channel(1);
        passes.spans.push(Span {
            start: self.1,
            count,
            reply,
        });
        Some((count as u64, rx))
    }
}

/// Use the same query pairs for pass sums and an independent start-to-end
/// measurement. Only the test rig records one effect graph per viewport.
#[cfg(all(test, xrg_live, not(target_arch = "wasm32")))]
pub(crate) fn recording_interval() -> Option<mpsc::Receiver<Option<u64>>> {
    ACTIVE.with(|active| {
        let active = active.borrow();
        let mut passes = active.as_ref()?.timing.as_ref()?.passes.borrow_mut();
        let count = recorded_count(&passes)?;
        if count == 0 || passes.viewports.len() != 1 {
            return None;
        }
        let (reply, rx) = mpsc::sync_channel(1);
        passes.spans.push(Span {
            start: 0,
            count,
            reply,
        });
        Some(rx)
    })
}

fn interval(bytes: &[u8], period: f32) -> Option<u64> {
    if bytes.len() < 16 || !period.is_finite() || period <= 0. {
        return None;
    }
    let first = u64::from_ne_bytes(bytes[..8].try_into().ok()?);
    let last = u64::from_ne_bytes(bytes[bytes.len() - 8..].try_into().ok()?);
    // A GPU can start the next pass's vertex processing before the
    // preceding pass finishes fragment work. Validate each pair separately.
    for pair in bytes.as_chunks::<16>().0 {
        let start = u64::from_ne_bytes(pair[..8].try_into().ok()?);
        let end = u64::from_ne_bytes(pair[8..].try_into().ok()?);
        if start == 0 || end < start {
            return None;
        }
    }
    let ns = ((last.checked_sub(first)? as f64) * f64::from(period)).round() as u64;
    (ns != 0).then_some(ns)
}

impl Span {
    pub(super) fn resolve(self, bytes: &[u8], period: f32) {
        let range = self.start * 16..(self.start + self.count) * 16;
        let _ = self
            .reply
            .try_send(bytes.get(range).and_then(|b| interval(b, period)));
    }
}

#[derive(Clone)]
struct Buffers {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
}
impl Buffers {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRS adaptive timing"),
                size: 256,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            query: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("XRS adaptive timing"),
                ty: wgpu::QueryType::Timestamp,
                count: 32,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
        }
    }
}

struct Pending {
    ticket: u64,
    receiver: mpsc::Receiver<Option<u64>>,
    age: u16,
}
#[derive(Default)]
struct Slot {
    buffers: Option<Buffers>,
    pending: Option<Pending>,
}

#[derive(Default)]
pub(crate) struct Meter {
    slots: [Slot; 3],
}

struct Target {
    query: wgpu::QuerySet,
    used: u32,
    capacity: u32,
}

thread_local! {
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

pub(super) fn next() -> Option<(wgpu::QuerySet, u32)> {
    TARGET.with(|target| {
        let mut binding = target.borrow_mut();
        let t = binding.as_mut()?;
        if t.used == t.capacity {
            return None;
        }
        let index = t.used;
        t.used += 2;
        Some((t.query.clone(), index))
    })
}

enum Source {
    Viewport(Rc<RefCell<Passes>>, usize),
    Private(Buffers, f32),
}

pub(crate) type FrameSample = (u64, u64);
pub(super) struct FrameWatch {
    region: Option<(usize, usize)>,
    tx: mpsc::SyncSender<Option<FrameSample>>,
}
impl FrameWatch {
    pub(super) fn publish(self, ns: Option<u64>, labels: &[(usize, String)]) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        // Fold the candidate range to one placeholder. Equivalent variants
        // may differ in pass count. Keep all surrounding passes in the key.
        let sample = ns.and_then(|duration| {
            let mut hash = DefaultHasher::new();
            let Some((start, count)) = self.region else {
                // A whole-frame choice is keyed by its declared workload.
                // Multiple views would attribute another view to this one.
                return (labels.iter().any(|(v, _)| *v == 0)
                    && labels.iter().all(|(v, _)| *v == 0 || *v == super::UI))
                .then_some((0, duration));
            };
            let end = start.checked_add(count)?;
            let span = labels.get(start..end)?;
            let view = span.first()?.0;
            if span.iter().any(|(v, _)| *v != view) {
                return None;
            }
            start.hash(&mut hash);
            view.hash(&mut hash);
            for (i, (view, label)) in labels.iter().enumerate() {
                if !(start..end).contains(&i) {
                    view.hash(&mut hash);
                    label.hash(&mut hash);
                }
            }
            Some((hash.finish(), duration))
        });
        let _ = self.tx.try_send(sample);
    }
}

pub(crate) fn watch_whole_frame() -> Option<mpsc::Receiver<Option<FrameSample>>> {
    ACTIVE.with_borrow(|active| {
        let timing = active.as_ref()?.timing.as_ref()?;
        let mut passes = timing.passes.borrow_mut();
        if passes.effect_frame.is_some() || timing.view != 0 {
            return None;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        passes.effect_frame = Some(FrameWatch { region: None, tx });
        Some(rx)
    })
}

pub(crate) struct Probe {
    source: Source,
    count: usize,
    reply: Reply,
}

impl Meter {
    pub fn available(&self) -> bool {
        self.slots.iter().any(|s| s.pending.is_none())
    }

    pub fn poll(&mut self, device: &wgpu::Device, mut record: impl FnMut(u64, Option<u64>)) {
        if !self.slots.iter().any(|s| s.pending.is_some()) {
            return;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        for slot in &mut self.slots {
            let Some(p) = slot.pending.as_mut() else {
                continue;
            };
            let value = match p.receiver.try_recv() {
                Ok(ns) => ns,
                Err(mpsc::TryRecvError::Empty) if p.age < 120 => {
                    p.age += 1;
                    continue;
                }
                Err(_) => {
                    // The encoder may have been dropped or never submitted.
                    // A delayed map must not alias any new measurement.
                    slot.buffers = None;
                    None
                }
            };
            record(p.ticket, value);
            slot.pending = None;
        }
    }

    pub fn begin(
        &mut self,
        device: &wgpu::Device,
        period: f32,
        ticket: u64,
        count: usize,
    ) -> Option<Probe> {
        if count == 0 || !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let slot = self.slots.iter_mut().find(|s| s.pending.is_none())?;
        let active = ACTIVE.with(|active| {
            let active = active.borrow();
            let timing = active.as_ref()?.timing.as_ref()?;
            let start = recorded_count(&timing.passes.borrow())?;
            Some(Source::Viewport(timing.passes.clone(), start))
        });
        let source = if let Some(view) = active {
            view
        } else {
            if count > 16 || TARGET.with(|target| target.borrow().is_some()) {
                return None;
            }
            let buffers = slot
                .buffers
                .get_or_insert_with(|| Buffers::new(device))
                .clone();
            TARGET.with(|target| {
                target.replace(Some(Target {
                    query: buffers.query.clone(),
                    used: 0,
                    capacity: 2 * count as u32,
                }))
            });
            Source::Private(buffers, period)
        };
        let (reply, receiver) = mpsc::sync_channel(1);
        slot.pending = Some(Pending {
            ticket,
            receiver,
            age: 0,
        });
        Some(Probe {
            source,
            count,
            reply,
        })
    }
}

impl Probe {
    pub(crate) fn watch_frame(&self) -> Option<mpsc::Receiver<Option<FrameSample>>> {
        let Source::Viewport(passes, start) = &self.source else {
            return None;
        };
        let mut passes = passes.borrow_mut();
        if passes.effect_frame.is_some() {
            return None;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        passes.effect_frame = Some(FrameWatch {
            region: Some((*start, self.count)),
            tx,
        });
        Some(rx)
    }

    /// A plugin can emit a different number of tracked passes per choice.
    /// Attribute the same exact range to the local span and the frame watch.
    pub(crate) fn finish_region(self) {
        let Source::Viewport(passes, start) = &self.source else {
            return;
        };
        let mut passes = passes.borrow_mut();
        let Some(count) = recorded_count(&passes).and_then(|n| n.checked_sub(*start)) else {
            return;
        };
        let Some(watch) = passes.effect_frame.as_mut() else {
            return;
        };
        if count == 0 || watch.region != Some((*start, self.count)) {
            return;
        }
        watch.region = Some((*start, count));
        passes.spans.push(Span {
            start: *start,
            count,
            reply: self.reply.clone(),
        });
    }
    pub fn finish(self, encoder: &mut wgpu::CommandEncoder) {
        super::deferred::cut(encoder);
        let reply = self.reply.clone();
        match &self.source {
            Source::Viewport(passes, start) => {
                let mut passes = passes.borrow_mut();
                if recorded_count(&passes)
                    .is_some_and(|end| end.saturating_sub(*start) >= self.count)
                {
                    passes.spans.push(Span {
                        start: *start,
                        count: self.count,
                        reply,
                    });
                }
            }
            Source::Private(buffers, period) => {
                let used = TARGET.with(|target| target.borrow().as_ref().map_or(0, |t| t.used));
                if used != 2 * self.count as u32 {
                    return;
                }
                let size = u64::from(used) * 8;
                encoder.resolve_query_set(&buffers.query, 0..used, &buffers.resolve, 0);
                encoder.copy_buffer_to_buffer(&buffers.resolve, 0, &buffers.read, 0, size);
                let read = buffers.read.clone();
                let period = *period;
                encoder.map_buffer_on_submit(
                    &buffers.read,
                    wgpu::MapMode::Read,
                    0..size,
                    move |status| {
                        let ns = if status.is_ok() {
                            let elapsed = read
                                .slice(0..size)
                                .get_mapped_range()
                                .ok()
                                .and_then(|v| interval(&v, period));
                            read.unmap();
                            elapsed
                        } else {
                            None
                        };
                        let _ = reply.try_send(ns);
                    },
                );
            }
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if matches!(self.source, Source::Private(..)) {
            TARGET.with(|t| t.replace(None));
        }
    }
}

#[test]
fn span_times_include_gaps_and_reject_invalid_ticks() {
    let bytes = |v: [u64; 4]| v.into_iter().flat_map(u64::to_ne_bytes).collect::<Vec<_>>();
    assert_eq!(interval(&bytes([1, 4, 8, 12]), 2.), Some(22));
    assert_eq!(interval(&bytes([1, 6, 5, 12]), 1.), Some(11));
    assert_eq!(interval(&bytes([1, 6, 13, 12]), 1.), None);
    assert_eq!(interval(&bytes([0, 1, 2, 3]), 1.), None);
    assert_eq!(interval(&bytes([1, 1, 1, 1]), 1.), None);
}

// Compare two equivalent implementations of the same pass sequence. One
// outstanding ticket per workload avoids mixing results from different
// frames. The owner resets the comparison when the workload changes.
#[derive(Default)]
pub(crate) struct Pair {
    meter: Meter,
    trial: Trial,
    waiting: Option<u64>,
    serial: u64,
}

#[derive(Default)]
struct Trial {
    samples: [[u64; 6]; 2],
    cursor: usize,
    incumbent: usize,
    cool: u16,
    failed: u8,
}
impl Trial {
    // Warm each path once. Reverse each consecutive pair to cancel drift.
    fn choice(&self) -> usize {
        if self.cursor < 2 {
            self.cursor
        } else {
            let i = self.cursor - 2;
            (i ^ (i / 2)) & 1
        }
    }
    fn accept(&mut self, ns: Option<u64>) -> Option<[u64; 2]> {
        let Some(ns) = ns.filter(|v| (1..=1_000_000_000).contains(v)) else {
            self.failed += 1;
            if self.failed >= 4 {
                self.cool = 240;
                self.cursor = 0;
                self.failed = 0;
            }
            return None;
        };
        self.failed = 0;
        if self.cursor >= 2 {
            let path = self.choice();
            self.samples[path][(self.cursor - 2) / 2] = ns;
        }
        self.cursor += 1;
        if self.cursor < 14 {
            return None;
        }
        let medians = self.samples.map(|mut row| {
            row.sort_unstable();
            (row[2] + row[3]) / 2
        });
        let other = 1 - self.incumbent;
        let wins = (0..6)
            .filter(|&i| self.samples[other][i] < self.samples[self.incumbent][i])
            .count();
        if wins >= 5 && medians[other] * 100 <= medians[self.incumbent] * 95 {
            self.incumbent = other;
        }
        self.cursor = 0;
        self.cool = 240;
        Some(medians)
    }
}

impl Pair {
    pub(crate) fn choose(
        &mut self,
        d: &wgpu::Device,
        period: f32,
        counts: [usize; 2],
    ) -> (usize, Option<Probe>, Option<[u64; 2]>) {
        let mut medians = None;
        self.meter.poll(d, |ticket, ns| {
            if self.waiting == Some(ticket) {
                self.waiting = None;
                medians = self.trial.accept(ns);
            }
        });
        let preferred = self.trial.incumbent;
        if self.waiting.is_some() || self.trial.cool != 0 || !self.meter.available() {
            self.trial.cool = self.trial.cool.saturating_sub(1);
            return (preferred, None, medians);
        }
        let choice = self.trial.choice();
        // A zero count asks for a warm-up frame without advancing the
        // experiment (e.g. a delta kernel has no matching depth history).
        if counts[choice] == 0 {
            return (choice, None, medians);
        }
        self.serial = self.serial.wrapping_add(1);
        if let Some(probe) = self.meter.begin(d, period, self.serial, counts[choice]) {
            self.waiting = Some(self.serial);
            (choice, Some(probe), medians)
        } else {
            self.trial.accept(None);
            (preferred, None, medians)
        }
    }
}

#[test]
fn pair_requires_consistent_benefit_and_recovers_from_missing_timestamps() {
    let mut trial = Trial::default();
    for _ in 0..4 {
        trial.accept(None);
    }
    assert_eq!((trial.cursor, trial.cool, trial.incumbent), (0, 240, 0));
    trial.cool = 0;
    for (candidate, want) in [(98, 0), (70, 1), (101, 1), (150, 0)] {
        let mut medians = None;
        for _ in 0..14 {
            let ns = if trial.choice() == 0 {
                100
            } else if trial.cursor == 3 {
                500
            } else {
                candidate
            };
            medians = trial.accept(Some(ns));
        }
        assert_eq!(medians, Some([100, candidate]));
        assert_eq!(trial.incumbent, want);
        trial.cool = 0;
    }
}

#[test]
fn specialization_pass_signatures_exclude_only_the_selected_region() {
    let shape = |labels: &[(usize, &str)], region| {
        let (tx, rx) = mpsc::sync_channel(1);
        let labels: Vec<_> = labels.iter().map(|&(v, s)| (v, s.to_owned())).collect();
        FrameWatch { region, tx }.publish(Some(100), &labels);
        rx.recv().unwrap()
    };
    let pair = shape(
        &[(0, "depth"), (0, "mark"), (0, "update"), (0, "color")],
        Some((1, 2)),
    );
    assert!(pair.is_some());
    assert_eq!(
        pair,
        shape(&[(0, "depth"), (0, "full"), (0, "color")], Some((1, 1)))
    );
    assert_ne!(
        pair,
        shape(&[(0, "depth"), (0, "full"), (0, "fog")], Some((1, 1)))
    );
    assert!(shape(&[(0, "mark"), (1, "update")], Some((0, 2))).is_none());
    assert!(shape(&[(0, "left"), (1, "right")], None).is_none());
}
