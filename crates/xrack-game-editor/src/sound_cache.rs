//! Project audio is decoded once per immutable import. Keep a short
//! immediately playable prefix and spill longer stereo PCM to a private,
//! automatically removed file. Only a simulation tick or a worker reads it.
//! Publishing or replacing the original WAV cannot mutate a playing level.
use std::{
    fs::File,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Mutex},
};
use xrack_game::audio::{SAMPLE_RATE, SceneSound, SoundClip};

const PREFIX: usize = SAMPLE_RATE as usize;
const PAGE: usize = 8192;

#[derive(Clone, Debug)]
pub struct Sound {
    first: SoundClip,
    tail: Option<Arc<Storage>>,
}

#[derive(Debug)]
struct Storage {
    frames: u64,
    pages: Mutex<PageFile>,
    cache: Mutex<Option<(u64, SoundClip)>>,
    peaks: Arc<[f32]>,
}

impl From<SoundClip> for Sound {
    fn from(first: SoundClip) -> Self {
        Self { first, tail: None }
    }
}

// The index lives on disk too. A day of 48 kHz audio must not require
// half a million in-memory offsets per clip. Each page is independent, so
// a seek needs one index read and at most one bounded data read per page.
const ENTRY_BYTES: u64 = 9;
const REPEATED_STEREO: u8 = 0;
const PCM16: u8 = 2;
const FLOAT32: u8 = 4;

#[derive(Debug)]
struct PageFile {
    file: File,
    index: u64,
}

struct PageWriter {
    data: BufWriter<File>,
    offsets: BufWriter<File>,
    end: u64,
    samples: Vec<f32>,
    bytes: Vec<u8>,
}

impl PageWriter {
    fn new() -> io::Result<Self> {
        Ok(Self {
            data: BufWriter::new(tempfile::tempfile()?),
            offsets: BufWriter::new(tempfile::tempfile()?),
            end: 0,
            samples: Vec::with_capacity(PAGE * 2),
            bytes: Vec::with_capacity(PAGE * 8),
        })
    }
    fn append(&mut self, mut input: &[f32]) -> io::Result<()> {
        while !input.is_empty() {
            let n = input.len().min(PAGE * 2 - self.samples.len());
            self.samples
                .extend(input[..n].iter().map(|v| v.clamp(-1., 1.)));
            input = &input[n..];
            if self.samples.len() == PAGE * 2 {
                self.flush_page()?;
            }
        }
        Ok(())
    }
    fn flush_page(&mut self) -> io::Result<()> {
        let frames = self.samples.as_chunks::<2>().0;
        let Some(first) = frames.first() else {
            return Ok(());
        };
        self.bytes.clear();
        let first_bits = first.map(f32::to_bits);
        let format = if frames.iter().all(|v| v.map(f32::to_bits) == first_bits) {
            // Silence and held values need only one exact stereo frame.
            self.bytes.extend_from_slice(&first[0].to_le_bytes());
            self.bytes.extend_from_slice(&first[1].to_le_bytes());
            REPEATED_STEREO
        } else if self.samples.iter().all(|&v| {
            // Do not quantize floats, resampler output, +1.0 or signed zero.
            let code = (v * 32768.) as i16;
            (f32::from(code) / 32768.).to_bits() == v.to_bits()
        }) {
            for &v in &self.samples {
                self.bytes
                    .extend_from_slice(&((v * 32768.) as i16).to_le_bytes());
            }
            PCM16
        } else {
            for &v in &self.samples {
                self.bytes.extend_from_slice(&v.to_le_bytes());
            }
            FLOAT32
        };
        self.offsets.write_all(&self.end.to_le_bytes())?;
        self.offsets.write_all(&[format])?;
        self.data.write_all(&self.bytes)?;
        self.end += self.bytes.len() as u64;
        self.samples.clear();
        Ok(())
    }
    fn finish(mut self) -> io::Result<PageFile> {
        self.flush_page()?;
        let mut file = self.data.into_inner().map_err(|e| e.into_error())?;
        let mut offsets = self.offsets.into_inner().map_err(|e| e.into_error())?;
        offsets.rewind()?;
        io::copy(&mut offsets, &mut file)?;
        Ok(PageFile {
            file,
            index: self.end,
        })
    }
}

impl PageFile {
    fn read(&mut self, mut frame: u64, mut dest: &mut [f32]) -> io::Result<()> {
        let mut bytes = [0u8; PAGE * 8];
        while !dest.is_empty() {
            let index = frame / PAGE as u64;
            let start = (frame % PAGE as u64) as usize;
            let count = (dest.len() / 2).min(PAGE - start);
            let (out, rest) = dest.split_at_mut(count * 2);
            self.file
                .seek(SeekFrom::Start(self.index + index * ENTRY_BYTES))?;
            let mut entry = [0; ENTRY_BYTES as usize];
            self.file.read_exact(&mut entry)?;
            let mut offset = [0; 8];
            offset.copy_from_slice(&entry[..8]);
            let base = u64::from_le_bytes(offset);
            let encoding = entry[8];
            if base >= self.index {
                return Err(io::Error::other("Invalid sound cache offset"));
            }
            let (at, size) = match encoding {
                REPEATED_STEREO => (base, 8),
                width @ (PCM16 | FLOAT32) => (
                    base + (2 * start * usize::from(width)) as u64,
                    out.len() * usize::from(width),
                ),
                _ => return Err(io::Error::other("Invalid sound cache encoding")),
            };
            if at + size as u64 > self.index {
                return Err(io::Error::other("Invalid sound cache range"));
            }
            self.file.seek(SeekFrom::Start(at))?;
            let raw = &mut bytes[..size];
            self.file.read_exact(raw)?;
            match encoding {
                REPEATED_STEREO => {
                    let samples = raw.as_chunks::<4>().0;
                    out.as_chunks_mut::<2>().0.fill([
                        f32::from_le_bytes(samples[0]),
                        f32::from_le_bytes(samples[1]),
                    ]);
                }
                PCM16 => {
                    for (v, &word) in out.iter_mut().zip(raw.as_chunks::<2>().0) {
                        *v = f32::from(i16::from_le_bytes(word)) / 32768.;
                    }
                }
                _ => {
                    for (v, &word) in out.iter_mut().zip(raw.as_chunks::<4>().0) {
                        *v = f32::from_le_bytes(word);
                    }
                }
            }
            frame += count as u64;
            dest = rest;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Import {
    initial: Vec<f32>,
    data: Option<PageWriter>,
    frames: u64,
    peaks: Vec<[f32; 2]>,
}

impl Import {
    fn append(&mut self, block: &[f32]) -> io::Result<()> {
        if block.is_empty()
            || !block.len().is_multiple_of(2)
            || block.iter().any(|x| !x.is_finite())
        {
            return Err(io::Error::other("Invalid stereo block"));
        }
        let count = block.len().min(PREFIX * 2 - self.initial.len());
        self.initial
            .extend(block[..count].iter().map(|v| v.clamp(-1., 1.)));
        let mut width = (self.frames.max(1).next_power_of_two() / 1024).max(1);
        for pair in block.as_chunks::<2>().0 {
            if self.frames.is_multiple_of(width) {
                if self.peaks.len() == 1024 {
                    for i in 0..512 {
                        let peak = self.peaks[2 * i][0].max(self.peaks[2 * i + 1][0]);
                        self.peaks[i] = [peak; 2];
                    }
                    self.peaks.truncate(512);
                    width *= 2;
                }
                self.peaks.push([0.; 2]);
            }
            if let Some(last) = self.peaks.last_mut() {
                *last = [last[0].max(pair[0].abs()).max(pair[1].abs()).min(1.); 2];
            }
            self.frames += 1;
        }
        if count == block.len() {
            return Ok(());
        }
        let sink = match self.data.as_mut() {
            Some(sink) => sink,
            None => self.data.insert(PageWriter::new()?),
        };
        sink.append(&block[count..])
    }

    fn finish(self) -> io::Result<Sound> {
        let first = SoundClip::from_stereo(self.initial.into())?;
        let Some(data) = self.data else {
            return Ok(first.into());
        };
        let file = data.finish()?;
        Ok(Sound {
            first,
            tail: Some(Arc::new(Storage {
                frames: self.frames,
                pages: Mutex::new(file),
                cache: Mutex::default(),
                peaks: self.peaks.into_flattened().into(),
            })),
        })
    }
}

impl Sound {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_checked(path, || Ok(()))
    }

    /// Import an immutable clip. Returning an error from check stops the
    /// import at the next decoded block and releases any scratch file.
    pub fn open_checked(
        path: &Path,
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<Self> {
        let mut importer = Import::default();
        xrack_media::decode_effect_blocks(path, |block| {
            check()
                .and_then(|_| importer.append(block))
                .map_err(|err| err.to_string())
        })
        .map_err(io::Error::other)?;
        importer.finish()
    }

    pub fn frames(&self) -> u64 {
        self.tail
            .as_ref()
            .map_or_else(|| self.first.frames(), |tail| tail.frames)
    }

    /// Resident PCM, excluding the private cache file and OS file cache.
    pub fn bytes(&self) -> usize {
        let Some(tail) = &self.tail else {
            return self.first.bytes();
        };
        let page = tail
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.first.bytes()
            + tail.peaks.len() * size_of::<f32>()
            + page.as_ref().map_or(0, |(_, clip)| clip.bytes())
    }

    pub fn envelope(&self) -> Arc<[f32]> {
        match &self.tail {
            None => self.first.stereo(),
            Some(tail) => tail.peaks.clone(),
        }
    }

    pub fn preview(&self, gain: f32) -> Result<xrack_media::StereoPreview, String> {
        let clip = self.clone();
        let first = self.first.stereo();
        // A resident SoundClip supplied by a caller can be longer than the
        // streaming prefix. The worker can read its remaining samples too.
        let prefix = if first.len() > 2 * PREFIX {
            Arc::from(&first[..2 * PREFIX])
        } else {
            first
        };
        xrack_media::StereoPreview::start_stream(prefix, self.frames(), gain, move |offset, out| {
            clip.read(offset, out).map_err(|e| e.to_string())
        })
    }

    pub fn write_stereo(&self, mut out: impl Write) -> io::Result<()> {
        // No file lock is held during potentially slow export writes.
        let mut pcm = vec![0.; PAGE * 2];
        let mut bytes = Vec::with_capacity(PAGE * 8);
        let mut pos = 0;
        while pos < self.frames() {
            let n = (self.frames() - pos).min(PAGE as u64) as usize;
            let block = &mut pcm[..n * 2];
            self.read(pos, block)?;
            bytes.clear();
            for sample in block {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            out.write_all(&bytes)?;
            pos += n as u64;
        }
        Ok(())
    }

    fn read(&self, mut offset: u64, mut dest: &mut [f32]) -> io::Result<()> {
        if !dest.len().is_multiple_of(2)
            || offset > self.frames()
            || (dest.len() / 2) as u64 > self.frames() - offset
        {
            return Err(io::Error::other("Sound read outside the clip"));
        }
        if offset < self.first.frames() {
            let first = self.first.stereo();
            let rest = &first[2 * offset as usize..];
            let n = rest.len().min(dest.len());
            dest[..n].copy_from_slice(&rest[..n]);
            dest = &mut dest[n..];
            offset += (n / 2) as u64;
        }
        if dest.is_empty() {
            return Ok(());
        }
        let storage = self
            .tail
            .as_ref()
            .ok_or_else(|| io::Error::other("Missing sound cache"))?;
        let mut file = storage
            .pages
            .lock()
            .map_err(|_| io::Error::other("Sound cache unavailable"))?;
        file.read(offset - self.first.frames(), dest)
    }
}

impl SceneSound for Sound {
    fn first(&self) -> &SoundClip {
        &self.first
    }
    fn frames(&self) -> u64 {
        self.frames()
    }

    fn window(&self, start: u64, count: usize, looping: bool) -> io::Result<(SoundClip, usize)> {
        let Some(storage) = &self.tail else {
            return self.first.window(start, count, looping);
        };
        if start >= storage.frames {
            return Err(io::Error::other("Sound cursor outside the clip"));
        }
        let remaining = storage.frames - start;
        let need = if looping {
            count as u64
        } else {
            (count as u64).min(remaining)
        };
        if start < self.first.frames() && need <= self.first.frames() - start {
            return Ok((self.first.clone(), start as usize));
        }
        let mut cache = storage
            .cache
            .lock()
            .map_err(|_| io::Error::other("Sound page unavailable"))?;
        if let Some((first, clip)) = cache.as_ref()
            && start >= *first
            && start - first < clip.frames()
            && need <= clip.frames() - (start - first)
            && (looping || clip.frames() <= storage.frames - first)
        {
            return Ok((clip.clone(), (start - first) as usize));
        }
        let length = need.max(remaining.min(PAGE as u64));
        let samples = usize::try_from(length)
            .ok()
            .and_then(|n| n.checked_mul(2))
            .ok_or_else(|| io::Error::other("Audio window size overflow"))?;
        let mut pcm = Vec::new();
        pcm.try_reserve_exact(samples).map_err(io::Error::other)?;
        pcm.resize(samples, 0.);
        let mut offset = start;
        let mut out = &mut pcm[..];
        while !out.is_empty() {
            let n = ((out.len() / 2) as u64).min(storage.frames - offset) as usize * 2;
            self.read(offset, &mut out[..n])?;
            out = &mut out[n..];
            offset = 0;
        }
        let page = SoundClip::from_stereo(pcm.into())?;
        // Do not retain an unusually large offline render window forever.
        if length <= PAGE as u64 {
            *cache = Some((start, page.clone()));
        }
        Ok((page, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_game::audio::{
        AudioMix, SoundSource, StereoWaveWriter,
        mix::{SceneMixer, SceneVoice},
    };

    #[test]
    fn cached_windows_match_resident_spatial_stereo_and_loop_boundaries() -> io::Result<()> {
        let samples: Vec<_> = (0..(PREFIX + PAGE * 2 + 337) * 2)
            .map(|i| (i as f32 * 0.0031).sin() * 0.6)
            .collect();
        let reference = SoundClip::from_stereo(samples.clone().into())?;
        let mut importer = Import::default();
        for block in samples.chunks(1562) {
            importer.append(block)?;
        }
        let paged = importer.finish()?;
        assert!(paged.tail.is_some());
        assert_eq!(reference.frames(), paged.frames());
        let mut exported = Vec::new();
        paged.write_stereo(&mut exported)?;
        assert!(
            exported
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| f32::from_le_bytes(*v))
                .eq(samples)
        );
        let mix = AudioMix::default();
        for spatial in [true, false] {
            let mut a = SceneMixer::new(&mix, 1)?;
            let mut b = SceneMixer::new(&mix, 1)?;
            let mut source = SoundSource {
                spatial,
                obstruction: 96,
                looping: true,
                cursor: PREFIX as u64 - 1920,
                ..Default::default()
            };
            for i in 0..36 {
                if i == 27 {
                    source.cursor = paged.frames() - 401;
                    source.looping = false;
                }
                let render = |mixer: &mut SceneMixer, clip: &dyn SceneSound| -> io::Result<_> {
                    let mut out = vec![[0.; 2]; 960];
                    mixer.render(
                        &mix,
                        [SceneVoice {
                            id: 1,
                            settings: &source,
                            clip,
                            position: [1., 0., 0.],
                        }],
                        [0.; 3],
                        [1., 0., 0.],
                        &mut out,
                    )?;
                    Ok(out)
                };
                assert_eq!(
                    render(&mut a, &reference)?,
                    render(&mut b, &paged)?,
                    "block {i}"
                );
                source.advance(&paged, 960);
            }
        }
        assert!(paged.bytes() < 800_000);
        Ok(())
    }

    #[test]
    fn compact_pages_preserve_every_sample_at_unaligned_seeks_and_export() -> io::Result<()> {
        let mut samples = vec![0.; PREFIX * 2];
        let wave = |i: usize| ((i as i16).wrapping_mul(123) as f32) / 32768.;
        samples.extend((0..PAGE * 2).map(wave));
        samples.extend((0..PAGE * 2).map(|i| {
            if i == 0 {
                -0.0
            } else if i == 2 {
                1.
            } else {
                0.1
            }
        }));
        for _ in 0..PAGE {
            samples.extend([0.125, -0.0]);
        }
        samples.extend((0..18).map(wave));
        let mut import = Import::default();
        for block in samples.chunks(1094) {
            import.append(block)?;
        }
        let clip = import.finish()?;
        let file = &clip.tail.as_ref().unwrap().pages;
        {
            let cache = file.lock().unwrap();
            assert_eq!(cache.index, (PAGE * 4 + PAGE * 8 + 8 + 36) as u64);
            assert_eq!(cache.file.metadata()?.len(), cache.index + ENTRY_BYTES * 4);
        }
        for pos in [
            PREFIX + PAGE * 3 - 3,
            PREFIX - 1,
            PREFIX + PAGE * 2 - 4,
            PREFIX + PAGE - 2,
        ] {
            let mut got = [0.; 24];
            clip.read(pos as u64, &mut got)?;
            for (left, right) in got.iter().zip(&samples[pos * 2..]) {
                assert_eq!(left.to_bits(), right.to_bits());
            }
        }
        let mut exported = Vec::new();
        clip.write_stereo(&mut exported)?;
        assert_eq!(exported.len(), samples.len() * 4);
        for (word, sample) in exported.as_chunks::<4>().0.iter().zip(&samples) {
            assert_eq!(*word, sample.to_le_bytes());
        }
        let (large, _) = clip.window(PREFIX as u64, PAGE * 2, false)?;
        assert_eq!(large.frames(), (PAGE * 2) as u64);
        assert!(clip.bytes() < 800_000);
        let cache = file.lock().unwrap();
        cache.file.set_len(cache.index + 3)?;
        drop(cache);
        assert!(clip.read(PREFIX as u64, &mut [0.; 2]).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "Set XRACK_RF64_FIXTURE to a local stereo 48 kHz RF64 WAV longer than 25 hours"]
    fn long_rf64_import_and_scene_playback_reach_the_last_page() -> io::Result<()> {
        let path = std::env::var_os("XRACK_RF64_FIXTURE")
            .ok_or_else(|| io::Error::other("Missing RF64 fixture"))?;
        let sound = Sound::open(Path::new(&path))?;
        let boundary = u64::from(u32::MAX) + 1;
        assert!(sound.frames() > boundary + PAGE as u64);
        let mut block = [0.; 16];
        for start in [
            sound.frames() - 8,
            boundary - 2,
            boundary + 1,
            0,
            sound.frames() - 8,
        ] {
            sound.read(start, &mut block)?;
            let (clip, offset) = sound.window(start, 8, false)?;
            assert_eq!(block, clip.stereo()[offset * 2..offset * 2 + 16]);
        }
        let (end, pos) = sound.window(sound.frames() - 2, 4, true)?;
        let mut wrap = [0.; 8];
        sound.read(sound.frames() - 2, &mut wrap[..4])?;
        sound.read(0, &mut wrap[4..])?;
        assert_eq!(wrap, end.stereo()[2 * pos..2 * pos + 8]);
        let total = sound
            .tail
            .as_ref()
            .unwrap()
            .pages
            .lock()
            .unwrap()
            .file
            .metadata()?
            .len();
        eprintln!(
            "RF64 Studio frames={} disk_bytes={total} resident_pcm_bytes={}",
            sound.frames(),
            sound.bytes()
        );
        assert!(sound.bytes() < 800_000);
        Ok(())
    }

    #[test]
    fn wav_above_old_input_and_bank_limits_is_cached_and_remains_immutable() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("音轨 4分钟.wav");
        let mut wave = StereoWaveWriter::new(
            BufWriter::new(File::create(&file)?),
            SAMPLE_RATE,
            240 * PREFIX,
        )?;
        let mut block = vec![[0.25, -0.5]; PREFIX];
        for t in 0..240 {
            if t == 239 {
                block[PREFIX - 1] = [1., -1.];
            }
            wave.append(&block)?;
        }
        wave.finish()?.flush()?;
        assert!(file.metadata()?.len() > 16 << 20);
        let clip = Sound::open(&file)?;
        std::fs::write(&file, b"replaced")?;
        assert_eq!(clip.frames(), 240 * u64::from(SAMPLE_RATE));
        assert!(clip.frames() * 12 > 128 << 20);
        let mut tail = [0.; 4];
        clip.read(clip.frames() - 2, &mut tail)?;
        assert!((tail[0] - 0.25).abs() < 0.001 && (tail[1] + 0.5).abs() < 0.001);
        assert!(tail[2] > 0.99 && tail[3] < -0.99);
        assert!(clip.envelope().iter().any(|&v| v > 0.99));
        assert!(clip.bytes() < 800_000);
        assert!(clip.read(clip.frames(), &mut tail).is_err());
        Ok(())
    }
}
