//! Decoded PCM flows to the device. The clock flows back to the player.
//! One producer and one consumer per direction, with exclusive ownership
//! of a front and back slot. A publication swaps only the middle slot.
//! If a UI poll is late the newest clock contains the full recent timeline.
use crate::player::{AudioBlock, CHANNELS, seconds};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const FRESH: usize = 4;

struct Latest<T> {
    slots: [Mutex<T>; 3],
    middle: AtomicUsize,
    writer: AtomicUsize,
    reader: AtomicUsize,
}

impl<T: Default> Default for Latest<T> {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| Mutex::default()),
            writer: AtomicUsize::new(2),
            reader: AtomicUsize::new(0),
            middle: AtomicUsize::new(1),
        }
    }
}

impl<T> Latest<T> {
    // The session guard serializes host operations. The device owns its
    // cursor for a whole callback. Thus the other end never locks this slot.
    fn publish(&self, update: impl FnOnce(&mut T)) {
        let back = self.writer.load(Ordering::Relaxed);
        let Ok(mut slot) = self.slots[back].try_lock() else {
            return;
        };
        update(&mut slot);
        drop(slot);
        let free = self.middle.swap(back | FRESH, Ordering::AcqRel);
        self.writer.store(free & !FRESH, Ordering::Relaxed);
    }

    fn read(&self, require_new: bool) -> Option<MutexGuard<'_, T>> {
        let mut front = self.reader.load(Ordering::Relaxed);
        if self.middle.load(Ordering::Acquire) & FRESH != 0 {
            front = self.middle.swap(front, Ordering::AcqRel) & !FRESH;
            self.reader.store(front, Ordering::Relaxed);
        } else if require_new {
            return None;
        }
        self.slots[front].try_lock().ok()
    }
}

const SPANS: usize = 64;
type Submit = (u64, u64, Instant, f64);

pub(super) struct Clock {
    pub cursor: u64,
    pub fraction: f64,
    pub submitted: VecDeque<Submit>,
    pub tail_until: Option<Instant>,
    pub resume_at: Option<Instant>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            cursor: 0,
            fraction: 0.,
            submitted: VecDeque::with_capacity(SPANS),
            tail_until: None,
            resume_at: None,
        }
    }
}

impl Clock {
    pub fn copy(&mut self, src: &Self) {
        self.cursor = src.cursor;
        self.fraction = src.fraction;
        self.tail_until = src.tail_until;
        self.resume_at = src.resume_at;
        self.submitted.clear();
        self.submitted.extend(src.submitted.iter().copied());
    }

    // Consume in source frames. An unavailable time span before a block
    // is intentional silence, distinct from an empty producer queue.
    pub fn fill(
        &mut self,
        key: &Control,
        blocks: &VecDeque<Arc<AudioBlock>>,
        output: &mut [f32],
        delay: u32,
        now: Instant,
    ) -> bool {
        if !key.active || self.resume_at.is_some_and(|at| now < at) {
            return false;
        }
        self.resume_at = None;
        let start = self.cursor;
        let mut output_frames = 0;
        let mut at = 0;
        for stereo in output.chunks_exact_mut(CHANNELS) {
            while blocks.get(at).is_some_and(|b| b.end() <= self.cursor) {
                at += 1;
            }
            let Some(block) = blocks.get(at) else {
                break;
            };
            if self.cursor >= block.start {
                let offset = (self.cursor - block.start) as usize * CHANNELS;
                for (to, from) in stereo
                    .iter_mut()
                    .zip(&block.samples[offset..offset + CHANNELS])
                {
                    *to = *from * key.volume;
                }
            }
            self.fraction += key.rate;
            let steps = self.fraction.floor();
            self.fraction -= steps;
            self.cursor = self.cursor.saturating_add(steps as u64);
            output_frames += 1;
        }
        if output_frames > 0 {
            let predicted = now + Duration::from_secs_f64(seconds(u64::from(delay)));
            let at = self.tail_until.unwrap_or(predicted).max(predicted);
            while self.submitted.len() > 1 && self.submitted[1].2 <= now {
                self.submitted.pop_front();
            }
            if self.submitted.len() == SPANS {
                self.submitted.pop_front();
            }
            self.submitted.push_back((start, self.cursor, at, key.rate));
            self.tail_until = Some(at + Duration::from_secs_f64(seconds(output_frames as u64)));
        }
        !key.eof && output_frames < output.len() / CHANNELS
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Control {
    pub epoch: u64,
    pub generation: u32,
    pub active: bool,
    pub eof: bool,
    pub rate: f64,
    pub volume: f32,
    pub underruns: u64,
    pub refill: u64,
    pub end: u64,
}
#[derive(Default)]
struct Window {
    key: Control,
    start: u64,
    fraction: f64,
    resume_at: Option<Instant>,
    blocks: VecDeque<Arc<AudioBlock>>,
}
#[derive(Default)]
pub(super) struct Progress {
    pub epoch: Option<u64>,
    pub underruns: u64,
    pub clock: Clock,
}

#[derive(Default)]
pub(super) struct Output {
    inputs: Latest<Window>,
    reports: Latest<Progress>,
    // Only the callback accesses this lock. A reentrant device must not
    // consume the same source frames twice.
    driver: Mutex<Progress>,
}

impl Output {
    pub fn submit(&self, key: Control, clock: &Clock, blocks: &VecDeque<Arc<AudioBlock>>) {
        self.inputs.publish(|window| {
            window.key = key;
            window.start = clock.cursor;
            window.fraction = clock.fraction;
            window.resume_at = clock.resume_at;
            // Both reference counting and reclamation stay off the device.
            window.blocks.clear();
            if key.active {
                window
                    .blocks
                    .extend(blocks.iter().filter(|b| b.end() > clock.cursor).cloned());
            }
        });
    }
    pub fn progress(&self) -> Option<MutexGuard<'_, Progress>> {
        self.reports.read(true)
    }

    pub fn render(&self, dest: &mut [f32], delay: u32, now: Instant, generation: u32) -> bool {
        let Ok(mut driver) = self.driver.try_lock() else {
            return false;
        };
        let Some(snapshot) = self.inputs.read(false) else {
            return false;
        };
        let key = &snapshot.key;
        if !key.active || key.generation != generation {
            return false;
        }
        if driver.epoch != Some(key.epoch) {
            driver.clock.cursor = snapshot.start;
            driver.clock.fraction = snapshot.fraction;
            driver.clock.submitted.clear();
            driver.clock.tail_until = None;
            driver.clock.resume_at = snapshot.resume_at;
            driver.epoch = Some(key.epoch);
            driver.underruns = key.underruns;
        }
        // Do not count or play a drained queue again before the decoder
        // acknowledges the underrun and primes a new window.
        if driver.underruns != key.underruns {
            return true;
        }
        let start = driver.clock.cursor;
        let starved = driver.clock.fill(key, &snapshot.blocks, dest, delay, now);
        if starved {
            driver.underruns = driver.underruns.wrapping_add(1);
        }
        if driver.clock.cursor != start || starved {
            self.reports.publish(|report| {
                report.epoch = driver.epoch;
                report.underruns = driver.underruns;
                report.clock.copy(&driver.clock);
            });
        }
        !key.eof && (starved || key.end.saturating_sub(driver.clock.cursor) < key.refill)
    }
}

#[test]
fn slow_reader_keeps_its_window_while_the_producer_supersedes_updates() {
    let exchange = Arc::new(Latest::<(usize, usize)>::default());
    exchange.publish(|v| *v = (1, 2));
    let first = exchange.read(true).unwrap();
    let worker = exchange.clone();
    std::thread::spawn(move || {
        for i in 2..=10_000 {
            worker.publish(|v| *v = (i, i + 1));
        }
    })
    .join()
    .unwrap();
    assert_eq!(*first, (1, 2));
    drop(first);
    assert_eq!(*exchange.read(true).unwrap(), (10_000, 10_001));
    assert!(exchange.read(true).is_none());
    assert_eq!(*exchange.read(false).unwrap(), (10_000, 10_001));
}
