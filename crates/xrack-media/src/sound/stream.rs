//! Bounded, preallocated streams on the same output as SoundEffect.
use super::*;
use std::collections::VecDeque;

pub(super) struct Queue {
    frames: VecDeque<[f32; 2]>,
    generation: u32,
    capacity: usize,
    threshold: usize,
    primed: bool,
    dropped: u64,
    underruns: u64,
}
impl Queue {
    fn new(capacity: usize, threshold: usize) -> Result<Self, String> {
        if !(1..=RATE as usize).contains(&capacity) || threshold > capacity {
            return Err("Expected at most one second of queued stereo PCM".into());
        }
        Ok(Self {
            frames: VecDeque::with_capacity(capacity),
            capacity,
            threshold,
            primed: false,
            generation: interruption_generation(),
            dropped: 0,
            underruns: 0,
        })
    }
    fn clear(&mut self, generation: u32) {
        self.frames.clear();
        self.generation = generation;
        self.primed = false;
    }
    fn push(&mut self, data: &[[f32; 2]], generation: u32) {
        if self.generation != generation {
            self.clear(generation);
        }
        // On a stalled host or a device change, preserve only recent audio.
        let drop = data.len().saturating_sub(self.capacity - self.frames.len());
        self.dropped = self.dropped.saturating_add(drop as u64);
        self.frames.drain(..drop.min(self.frames.len()));
        self.frames.extend(
            data[data.len().saturating_sub(self.capacity)..]
                .iter()
                .copied(),
        );
        self.primed |= self.frames.len() >= self.threshold;
    }
    pub(super) fn mix(&mut self, output: &mut [f32], generation: u32) {
        if !self.primed || self.generation != generation {
            return;
        }
        for pair in output.as_chunks_mut::<2>().0 {
            let Some([left, right]) = self.frames.pop_front() else {
                self.underruns = self.underruns.saturating_add(1);
                self.primed = false;
                break;
            };
            pair[0] += left;
            pair[1] += right;
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    pub queued_frames: usize,
    pub dropped_frames: u64,
    pub underruns: u64,
}

/// Interleaved stereo output at 48 kHz. The owning UI thread pushes short
/// blocks. The native callback only consumes a preallocated ring.
pub struct StereoStream {
    mixer: Rc<Mixer>,
    id: u64,
    #[cfg(target_os = "ios")]
    resume: Option<mpsc::Receiver<Result<(), String>>>,
}
impl StereoStream {
    pub fn open(capacity: usize, threshold: usize) -> Result<Self, String> {
        let queue = Queue::new(capacity, threshold)?;
        let mixer = Mixer::current()?;
        let id = mixer.reserve_id()?;
        let stream = Self {
            mixer,
            id,
            #[cfg(target_os = "ios")]
            resume: None,
        };
        stream
            .mixer
            .voices
            .streams
            .lock()
            .map_err(|_| "Audio output unavailable")?
            .insert(id, queue);
        stream.mixer.start()?;
        Ok(stream)
    }
    #[cfg(target_os = "ios")]
    fn resume(&mut self, generation: u32) -> Result<(), String> {
        if let Some(rx) = &self.resume {
            match rx.try_recv() {
                Ok(result) => {
                    self.resume = None;
                    result?;
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(mpsc::TryRecvError::Disconnected) => return Err("Audio output closed".into()),
            }
        }
        if self.mixer.output_generation.load(Ordering::Acquire) != generation
            && self.mixer.ready.get().is_some()
        {
            let (reply, rx) = mpsc::sync_channel(1);
            self.mixer
                .lifetime
                .get()
                .ok_or("Audio output closed")?
                .send(OutputCommand::Resume { generation, reply })
                .map_err(|_| "Audio output closed")?;
            self.resume = Some(rx);
        }
        Ok(())
    }
    pub fn write(&mut self, data: &[[f32; 2]]) -> Result<(), String> {
        if let Some(Err(message)) = self.mixer.ready.get() {
            return Err(message.clone());
        }
        if data.len() > RATE as usize || !data.as_flattened().iter().all(|x| x.is_finite()) {
            return Err("Expected finite stereo frames".into());
        }
        let generation = interruption_generation();
        #[cfg(target_os = "ios")]
        self.resume(generation)?;
        self.mixer
            .voices
            .streams
            .lock()
            .map_err(|_| "Audio output unavailable")?
            .get_mut(&self.id)
            .ok_or("Audio stream closed")?
            .push(data, generation);
        Ok(())
    }
    pub fn clear(&mut self) {
        if let Some(q) = self
            .mixer
            .voices
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(&self.id)
        {
            q.clear(interruption_generation());
        }
    }
    pub fn stats(&self) -> StreamStats {
        self.mixer
            .voices
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.id)
            .map_or_else(StreamStats::default, |q| StreamStats {
                queued_frames: q.frames.len(),
                dropped_frames: q.dropped,
                underruns: q.underruns,
            })
    }
}
impl Drop for StereoStream {
    fn drop(&mut self) {
        let removed = self
            .mixer
            .voices
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
        drop(removed);
    }
}
#[test]
fn bounded_stream_preserves_newest_pcm_across_stalls_and_drops_old_generations() {
    let mut q = Queue::new(4, 2).unwrap();
    let storage = q.frames.capacity();
    let mut out = [0.; 4];
    q.push(&[[1., 0.]], 0);
    q.mix(&mut out, 0);
    assert_eq!(out, [0.; 4]);
    q.push(&[[0., 0.25], [0.4, 0.6]], 0);
    q.mix(&mut out, 0);
    assert_eq!(out, [1., 0., 0., 0.25]);
    q.push(&[[0.1, 0.1]; 5], 0);
    assert_eq!(q.dropped, 2);
    assert_eq!(q.frames.capacity(), storage);
    let mut next = [0.; 10];
    q.mix(&mut next, 1);
    assert_eq!(next, [0.; 10]);
    q.push(&[[0., 0.8], [0.1, 0.]], 1);
    q.mix(&mut next, 1);
    assert_eq!(&next[..4], &[0., 0.8, 0.1, 0.]);
    assert_eq!(&next[4..], &[0.; 6]);
    assert_eq!(q.underruns, 1);
    assert!(Queue::new(2, 3).is_err());
}
#[test]
#[ignore = "Requires a local playback device"]
fn silent_stream_drains_and_clears_without_opening_a_second_output() {
    let preview = StereoPreview::start(vec![[0.; 2]; 480], 0., true).unwrap();
    let mut stream = StereoStream::open(4800, 960).unwrap();
    assert!(Rc::ptr_eq(&preview.mixer, &stream.mixer));
    stream.write(&[[0.; 2]; 1440]).unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(4);
    while stream.stats().queued_frames > 0 && Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(8));
        stream.write(&[]).unwrap();
    }
    assert_eq!(stream.stats().queued_frames, 0);
    stream.write(&[[0.; 2]; 128]).unwrap();
    stream.clear();
    assert_eq!(stream.stats().queued_frames, 0);
    assert!(preview.frame().unwrap().is_some());
}
