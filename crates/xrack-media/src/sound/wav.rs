//! Small effects stay resident. Long WAVs have an immediately playable
//! prefix and one bounded PCM queue per playing voice. Only workers read
//! files, decode and wait for space. No decoder pointer crosses a thread.
use super::{CHANNELS, RATE, Voice};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

const WINDOW: usize = RATE as usize * CHANNELS;

#[cfg(all(feature = "ffmpeg", not(any(target_os = "android", target_os = "ios"))))]
mod backend {
    use super::*;
    use crate::{VideoDecoder, player::AudioDecoder};

    pub(super) struct Decoder(AudioDecoder);
    impl Decoder {
        pub(super) fn open(path: &Path, stop: Arc<AtomicBool>) -> Result<Self, String> {
            let raw = VideoDecoder::open_wav(path, stop)
                .map_err(|e| e.to_string())?
                .ok_or("WAV has no audio stream")?;
            Ok(Self(AudioDecoder::new(raw)))
        }
        pub(super) fn read(&mut self) -> Result<Option<Vec<f32>>, String> {
            self.0
                .next()
                .map(|b| b.map(|b| b.samples))
                .map_err(|e| e.to_string())
        }
    }
}

#[cfg(any(not(feature = "ffmpeg"), target_os = "android", target_os = "ios"))]
mod backend {
    use super::*;
    use std::ptr::NonNull;
    pub(super) struct Decoder(NonNull<xrack_audio_sys::XrackWavReader>);
    impl Decoder {
        pub(super) fn open(path: &Path, _stop: Arc<AtomicBool>) -> Result<Self, String> {
            #[cfg(windows)]
            let path = {
                use std::os::windows::ffi::OsStrExt;
                path.as_os_str()
                    .encode_wide()
                    .chain([0])
                    .collect::<Vec<u16>>()
            };
            #[cfg(not(windows))]
            let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
                .map_err(|e| e.to_string())?;
            let mut error = 0;
            // SAFETY: The path passed to the synchronous open call is
            // NUL-terminated, validated by File::open, and lives until return.
            let raw =
                unsafe { xrack_audio_sys::xr_audio_wav_open(path.as_ptr().cast(), &mut error) };
            NonNull::new(raw)
                .map(Self)
                .ok_or_else(|| format!("Could not open WAV ({error})"))
        }
        pub(super) fn read(&mut self) -> Result<Option<Vec<f32>>, String> {
            const FRAMES: usize = 4096;
            let mut output = vec![0.; FRAMES * CHANNELS];
            let mut count = 0;
            // SAFETY: The decoder is uniquely owned and the allocation holds
            // FRAMES complete interleaved stereo frames.
            let rc = unsafe {
                xrack_audio_sys::xr_audio_wav_read(
                    self.0.as_ptr(),
                    output.as_mut_ptr(),
                    FRAMES as u64,
                    &mut count,
                )
            };
            if rc != 0 || count > FRAMES as u64 {
                return Err(format!("Could not read WAV ({rc})"));
            }
            output.truncate(count as usize * CHANNELS);
            Ok((count != 0).then_some(output))
        }
    }
    impl Drop for Decoder {
        fn drop(&mut self) {
            // SAFETY: A successful open transfers exactly one reader.
            unsafe { xrack_audio_sys::xr_audio_wav_close(self.0.as_ptr()) }
        }
    }
}

fn open(path: &Path, stop: &Arc<AtomicBool>) -> Result<backend::Decoder, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut header = [0; 12];
    if !file.metadata().map_err(|e| e.to_string())?.is_file()
        || file.read_exact(&mut header).is_err()
        || !matches!(&header[..4], b"RIFF" | b"RF64" | b"BW64")
        || &header[8..] != b"WAVE"
    {
        return Err("SoundEffect requires a local WAV file".into());
    }
    backend::Decoder::open(path, stop.clone())
}

fn valid(block: &[f32]) -> Result<(), String> {
    if block.is_empty()
        || !block.len().is_multiple_of(CHANNELS)
        || !block.iter().all(|s| s.is_finite())
    {
        return Err("Invalid WAV samples".into());
    }
    Ok(())
}

pub(super) struct Clip {
    pub prefix: Arc<[f32]>,
    tail: Option<PathBuf>,
}

/// Visit consecutive interleaved 48 kHz stereo blocks without loading a
/// whole WAV. The consumer can stream to a cache or cancel with an error.
pub fn decode_effect_blocks(
    path: &Path,
    mut consume: impl FnMut(&[f32]) -> Result<(), String>,
) -> Result<(), String> {
    let mut decoder = open(path, &Arc::default())?;
    let mut any = false;
    while let Some(block) = decoder.read()? {
        valid(&block)?;
        consume(&block)?;
        any = true;
    }
    if !any {
        return Err("WAV has no audio samples".into());
    }
    Ok(())
}

/// Explicit PCM consumers need the whole clip. Runtime effects use the
/// same decoder but retain at most one second before play.
pub(super) fn load(path: &Path, stop: Arc<AtomicBool>, whole: bool) -> Result<Clip, String> {
    let mut decoder = open(path, &stop)?;
    let mut data = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let Some(block) = decoder.read()? else {
            if data.is_empty() {
                return Err("WAV has no audio samples".into());
            }
            return Ok(Clip {
                prefix: data.into(),
                tail: None,
            });
        };
        valid(&block)?;
        let count = if whole {
            block.len()
        } else {
            block.len().min(WINDOW - data.len())
        };
        data.try_reserve(count)
            .map_err(|_| "Cannot allocate decoded WAV samples")?;
        data.extend_from_slice(&block[..count]);
        if count < block.len() {
            return Ok(Clip {
                prefix: data.into(),
                tail: Some(path.to_owned()),
            });
        }
    }
    Err("Sound preload cancelled".into())
}

// Single producer (the WAV worker) and single consumer (the device).
// The producer writes the samples before publishing the write cursor.
// The device releases a region only after mixing it. This avoids skipping
// an entire callback when a decoder is filling another part of the queue.
// Positions modulo two windows distinguish a full buffer from an empty one
// without tying playback duration to pointer width.
struct Pcm {
    data: Box<[AtomicU32]>,
    read: AtomicUsize,
    written: AtomicUsize,
}

impl Pcm {
    fn new(prefix: &[f32]) -> Self {
        debug_assert!(prefix.len() <= WINDOW);
        let values = prefix.iter().copied().chain(std::iter::repeat(0.));
        Self {
            data: values
                .take(WINDOW)
                .map(|v| AtomicU32::new(v.to_bits()))
                .collect(),
            read: AtomicUsize::new(0),
            written: AtomicUsize::new(prefix.len()),
        }
    }

    fn count(read: usize, written: usize) -> usize {
        let n = (written + 2 * WINDOW - read) % (2 * WINDOW);
        debug_assert!(n <= WINDOW);
        n
    }

    // The producer alone writes to the region beyond the published cursor.
    fn append(&self, data: &[f32]) -> usize {
        let pos = self.written.load(Ordering::Relaxed);
        let queued = Self::count(self.read.load(Ordering::Acquire), pos);
        let at = pos % WINDOW;
        let n = data.len().min(WINDOW - queued).min(WINDOW - at);
        if n != 0 {
            for (slot, sample) in self.data[at..at + n].iter().zip(data) {
                slot.store(sample.to_bits(), Ordering::Relaxed);
            }
            self.written
                .store((pos + n) % (2 * WINDOW), Ordering::Release);
        }
        n
    }

    fn available(&self) -> usize {
        Self::count(
            self.read.load(Ordering::Relaxed),
            self.written.load(Ordering::Acquire),
        )
    }

    // Only the consumer calls this, and only with a span within a previous
    // available() snapshot. No allocations, waits or decoder locks here.
    fn consume(&self, mut out: &mut [f32], voice: &mut Voice) {
        let mut pos = self.read.load(Ordering::Relaxed);
        let mut samples = [0.; 512];
        while !out.is_empty() {
            let start = pos % WINDOW;
            let n = out.len().min(samples.len()).min(WINDOW - start);
            for (value, slot) in samples.iter_mut().zip(&self.data[start..start + n]) {
                *value = f32::from_bits(slot.load(Ordering::Relaxed));
            }
            let (dest, rest) = out.split_at_mut(n);
            voice.mix_block(dest, &samples[..n]);
            pos = (pos + n) % (2 * WINDOW);
            out = rest;
        }
        self.read.store(pos, Ordering::Release);
    }
}

struct Shared {
    error: OnceLock<String>,
    pcm: Pcm,
    // Zero until the producer decodes the first EOF. Set before queuing
    // any frames of the next iteration.
    length: AtomicU64,
    stop: Arc<AtomicBool>,
}

pub(super) struct Reader(Arc<Shared>, std::thread::Thread);

impl Clip {
    pub fn start(&self) -> Result<Option<Reader>, String> {
        let Some(path) = self.tail.clone() else {
            return Ok(None);
        };
        let prefix = self.prefix.clone();
        Reader::spawn(&self.prefix, None, move |worker| {
            worker.produce(&path, &prefix)
        })
        .map(Some)
    }
}

impl Reader {
    fn spawn(
        prefix: &[f32],
        length: Option<u64>,
        producer: impl FnOnce(&Shared) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            error: OnceLock::new(),
            pcm: Pcm::new(prefix),
            length: AtomicU64::new(length.unwrap_or(0)),
            stop: Arc::default(),
        });
        let worker = shared.clone();
        let handle = std::thread::Builder::new()
            .name("xrack-wav-stream".into())
            .spawn(move || {
                if let Err(error) = producer(&worker)
                    && !worker.stop.load(Ordering::Acquire)
                {
                    let _ = worker.error.set(error);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self(shared, handle.thread().clone()))
    }

    pub fn preview(
        prefix: &[f32],
        frames: u64,
        start: u64,
        repeat: bool,
        mut read: impl FnMut(u64, &mut [f32]) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        let length = frames
            .checked_mul(CHANNELS as u64)
            .ok_or("Preview exceeds the addressable sample count")?;
        valid(prefix)?;
        if start >= frames
            || prefix.len() > WINDOW
            || prefix.len() as u64 > length - start * CHANNELS as u64
        {
            return Err("Expected a preview window of at most one second inside the clip".into());
        }
        let mut cursor = start * CHANNELS as u64 + prefix.len() as u64;
        Self::spawn(prefix, Some(length), move |worker| {
            let mut buffer = vec![0.; 4096 * CHANNELS];
            while !worker.stop.load(Ordering::Acquire) {
                if cursor == length {
                    if !repeat {
                        break;
                    }
                    cursor = 0;
                }
                let count = (length - cursor).min(buffer.len() as u64) as usize;
                let block = &mut buffer[..count];
                read(cursor / CHANNELS as u64, block)?;
                valid(block)?;
                worker.push(block)?;
                cursor += count as u64;
            }
            Ok(())
        })
    }
}

impl Shared {
    fn push(&self, mut rest: &[f32]) -> Result<(), String> {
        while !rest.is_empty() {
            if self.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let written = self.pcm.append(rest);
            if written == 0 {
                std::thread::park_timeout(Duration::from_millis(100));
            }
            rest = &rest[written..];
        }
        Ok(())
    }

    fn produce(&self, path: &Path, prefix: &[f32]) -> Result<(), String> {
        let mut skip = prefix.len();
        while !self.stop.load(Ordering::Acquire) {
            let mut decoder = open(path, &self.stop)?;
            let mut length = 0u64;
            while !self.stop.load(Ordering::Acquire) {
                let Some(block) = decoder.read()? else {
                    break;
                };
                valid(&block)?;
                let n = skip.min(block.len());
                if n != 0 && block[..n] != prefix[length as usize..length as usize + n] {
                    return Err("WAV changed since preload".into());
                }
                length = length
                    .checked_add(block.len() as u64)
                    .ok_or("WAV sample offset overflow")?;
                skip -= n;
                self.push(&block[n..])?;
            }
            if self.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let previous = self.length.load(Ordering::Relaxed);
            if length <= prefix.len() as u64 || (previous != 0 && previous != length) {
                return Err("WAV length changed during playback".into());
            }
            // Keep a contiguous next loop ready. The mixer, not this worker,
            // decides whether to loop, so changing the loop count stays live.
            self.length.store(length, Ordering::Release);
        }
        Ok(())
    }
}

impl Reader {
    pub fn error(&self) -> Option<String> {
        self.0.error.get().cloned()
    }
    pub fn mix(&mut self, voice: &mut Voice, mut output: &mut [f32]) {
        // Acquire the published span before its end marker, so the first
        // samples of a new loop always see a known length.
        let mut ready = self.0.pcm.available();
        let length = match self.0.length.load(Ordering::Acquire) {
            0 => u64::MAX,
            n => n,
        };
        while voice.playing() {
            if voice.cursor == length {
                voice.finish_loop();
            }
            if !voice.playing() || output.is_empty() || ready == 0 {
                break;
            }
            let n = (length - voice.cursor).min(ready.min(output.len()) as u64) as usize;
            let (dest, rest) = output.split_at_mut(n);
            self.0.pcm.consume(dest, voice);
            voice.cursor += n as u64;
            output = rest;
            ready -= n;
        }
        if !voice.playing() {
            self.0.stop.store(true, Ordering::Release);
        }
        self.1.unpark();
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        self.1.unpark();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Seek, SeekFrom, Write},
        time::Instant,
    };

    // A sparse PCM file keeps large-source tests independent of a fixture download.
    fn fixture(path: &Path, frames: u32) -> std::io::Result<()> {
        let bytes = frames * 4;
        let mut f = File::create(path)?;
        f.write_all(b"RIFF")?;
        f.write_all(&(bytes + 36).to_le_bytes())?;
        f.write_all(b"WAVEfmt ")?;
        for word in [16, 0x00020001, RATE, RATE * 4, 0x00100004] {
            f.write_all(&word.to_le_bytes())?;
        }
        f.write_all(b"data")?;
        f.write_all(&bytes.to_le_bytes())?;
        f.write_all(&[0, 64, 0, 192])?;
        f.seek(SeekFrom::Start(44 + u64::from(bytes) - 4))?;
        f.write_all(&[0, 32, 0, 224])?;
        Ok(())
    }

    #[test]
    fn a_full_stream_does_not_lose_samples_when_the_writer_wraps() {
        let first: Vec<_> = (0..WINDOW).map(|i| (i % 128) as f32 / 128.).collect();
        let next = [0.5, -0.25, 0.125, -0.625];
        let pcm = Pcm::new(&first);
        let mut voice = Voice {
            reader: None,
            samples: [].into(),
            cursor: 0,
            audio_generation: 0,
            volume: super::super::VolumeRamp::new(1.),
            loops_remaining: 1,
            routing: None,
            low_pass: super::super::LowPass::new(0.),
        };
        for _ in 0..3 {
            assert_eq!(pcm.available(), WINDOW);
            assert_eq!(pcm.append(&next), 0);
            let mut start = [0.; 4];
            pcm.consume(&mut start, &mut voice);
            assert_eq!(start, first[..4]);
            assert_eq!(pcm.append(&next), 4);
            assert_eq!(pcm.available(), WINDOW);
            let mut out = vec![0.; WINDOW];
            pcm.consume(&mut out, &mut voice);
            assert_eq!(out[..WINDOW - 4], first[4..]);
            assert_eq!(out[WINDOW - 4..], next);
            assert_eq!(pcm.available(), 0);
            let n = pcm.append(&first);
            assert_eq!(n + pcm.append(&first[n..]), WINDOW);
        }
    }

    #[test]
    fn preview_starts_at_a_large_offset_and_wraps_without_buffering_the_clip() -> Result<(), String>
    {
        let frames = u64::from(u32::MAX) + 1000;
        let prefix = [0.5, -0.5];
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = Reader::preview(&prefix, frames, frames - 1, true, move |offset, out| {
            out.fill(0.25);
            if offset == 0 {
                let _ = tx.send(offset);
            }
            Ok(())
        })?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), 0);
        assert_eq!(reader.0.length.load(Ordering::Acquire), frames * 2);
        assert_eq!(
            f32::from_bits(reader.0.pcm.data[0].load(Ordering::Relaxed)),
            0.5
        );
        assert!(reader.0.pcm.available() <= WINDOW);
        drop(reader);
        assert!(Reader::preview(&prefix, frames, frames, false, |_, _| Ok(())).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "Set XRACK_RF64_FIXTURE to a local RF64 WAV longer than 25 hours"]
    fn long_rf64_uses_a_bounded_prefix_and_can_cancel_import() -> Result<(), String> {
        let path =
            PathBuf::from(std::env::var_os("XRACK_RF64_FIXTURE").ok_or("missing RF64 fixture")?);
        assert!(path.metadata().map_err(|e| e.to_string())?.len() > u64::from(u32::MAX));
        let clip = load(&path, Arc::default(), false)?;
        assert_eq!(clip.prefix.len(), WINDOW);
        let reader = clip.start()?.ok_or("RF64 was not streamed")?;
        let mut blocks = 0;
        let result = decode_effect_blocks(&path, |samples| {
            assert!(samples.len() <= WINDOW);
            blocks += 1;
            if blocks == 5 {
                return Err("cancelled".into());
            }
            Ok(())
        });
        assert_eq!(blocks, 5);
        assert_eq!(result, Err("cancelled".into()));
        assert_eq!(reader.error(), None);
        drop(reader);
        Ok(())
    }

    #[test]
    fn large_unicode_wav_uses_a_bounded_queue_and_stops_its_worker() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("长廊 声音 120s.wav");
        fixture(&path, 120 * RATE).map_err(|e| e.to_string())?;
        assert!(path.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024);
        let loaded = load(&path, Arc::default(), false)?;
        assert_eq!(loaded.prefix.len(), WINDOW);
        let reader = loaded.start()?.ok_or("large file should stream")?;
        let signal = reader.0.stop.clone();
        assert_eq!(reader.0.pcm.available(), WINDOW);
        drop(reader);
        assert!(signal.load(Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn complete_pcm_import_and_streaming_loops_match_beyond_ten_seconds() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("nonaligned.wav");
        fixture(&path, 11 * RATE + 7).map_err(|e| e.to_string())?;
        let data = super::super::decode_effect(&path)?;
        assert_eq!(data.len(), (11 * RATE as usize + 7) * 2);
        let clip = load(&path, Arc::default(), false)?;
        let mut voice = Voice {
            reader: clip.start()?,
            samples: clip.prefix.clone(),
            cursor: 0,
            audio_generation: 0,
            volume: super::super::VolumeRamp::new(1.),
            loops_remaining: 2,
            routing: None,
            low_pass: super::super::LowPass::new(0.),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut total = 0;
        while voice.playing() {
            assert!(Instant::now() < deadline, "stream did not finish");
            let mut out = [0.; 2048];
            let before = voice.cursor;
            let loops = voice.loops_remaining;
            voice.mix(&mut out);
            let played = (loops - voice.loops_remaining) as usize * data.len()
                + voice.cursor as usize
                - before as usize;
            for &sample in &out[..played] {
                assert_eq!(sample, data[total % data.len()]);
                total += 1;
            }
            if let Some(reader) = &voice.reader {
                assert!(reader.0.pcm.available() <= WINDOW);
                assert_eq!(reader.error(), None);
            }
            if played == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(total, 2 * data.len());
        voice.reader = clip.start()?;
        voice.cursor = 0;
        voice.loops_remaining = 1;
        let mut out = [0.; 32];
        voice.mix(&mut out);
        assert_eq!(&out, &data[..32]);
        Ok(())
    }
}
