//! Stream fixed-length stereo PCM to an arbitrary writer without storing
//! a second copy of the track or seeking back to repair the WAV header.
use std::io::{self, Write};

pub struct StereoWaveWriter<W> {
    stream: W,
    remaining: u64,
    failed: bool,
}
fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}
impl<W: Write> StereoWaveWriter<W> {
    pub fn new(stream: W, sample_rate: u32, frames: usize) -> io::Result<Self> {
        Self::with_frame_count(stream, sample_rate, frames as u64)
    }

    /// Stream an output larger than the address space. Only each block
    /// passed to append has to fit in memory.
    pub fn with_frame_count(mut stream: W, sample_rate: u32, frames: u64) -> io::Result<Self> {
        if !(8000..=192000).contains(&sample_rate) {
            return Err(invalid("Invalid stereo sample rate"));
        }
        let bytes = frames
            .checked_mul(4)
            .filter(|n| *n <= u64::MAX - 72)
            .ok_or_else(|| invalid("Invalid stereo sample count"))?;
        // EBU Tech 3306. RF64 stores the two large sizes and frame count
        // in ds64 before fmt. Small WAV headers stay byte-for-byte RIFF.
        let mut header = [0; 80];
        let fmt = if bytes <= u64::from(u32::MAX - 36) {
            header[..4].copy_from_slice(b"RIFF");
            header[4..8].copy_from_slice(&(bytes as u32 + 36).to_le_bytes());
            header[40..44].copy_from_slice(&(bytes as u32).to_le_bytes());
            12
        } else {
            header[..4].copy_from_slice(b"RF64");
            header[4..8].fill(0xff);
            header[12..16].copy_from_slice(b"ds64");
            header[16..20].copy_from_slice(&28u32.to_le_bytes());
            header[20..28].copy_from_slice(&(bytes + 72).to_le_bytes());
            header[28..36].copy_from_slice(&bytes.to_le_bytes());
            header[36..44].copy_from_slice(&frames.to_le_bytes());
            header[76..80].fill(0xff);
            48
        };
        header[8..12].copy_from_slice(b"WAVE");
        let chunk = &mut header[fmt..fmt + 32];
        chunk[..4].copy_from_slice(b"fmt ");
        chunk[4..8].copy_from_slice(&16u32.to_le_bytes());
        chunk[8..10].copy_from_slice(&1u16.to_le_bytes());
        chunk[10..12].copy_from_slice(&2u16.to_le_bytes());
        chunk[12..16].copy_from_slice(&sample_rate.to_le_bytes());
        chunk[16..20].copy_from_slice(&(sample_rate * 4).to_le_bytes());
        chunk[20..22].copy_from_slice(&4u16.to_le_bytes());
        chunk[22..24].copy_from_slice(&16u16.to_le_bytes());
        chunk[24..28].copy_from_slice(b"data");
        stream.write_all(&header[..fmt + 32])?;
        Ok(Self {
            stream,
            remaining: frames,
            failed: false,
        })
    }

    /// Each stereo frame contributes one sample per channel. Reject invalid
    /// input before committing any part of a block to the stream.
    pub fn append(&mut self, samples: &[[f32; 2]]) -> io::Result<()> {
        if self.failed {
            return Err(io::Error::other("Stereo output failed"));
        }
        if samples.len() as u64 > self.remaining
            || samples.as_flattened().iter().any(|v| !v.is_finite())
        {
            return Err(invalid("Invalid stereo block or length"));
        }
        let mut data = [0; 4096];
        for chunk in samples.chunks(1024) {
            for (&v, out) in chunk.as_flattened().iter().zip(data.as_chunks_mut::<2>().0) {
                *out = ((v.clamp(-1., 1.) * 32767.).round() as i16).to_le_bytes();
            }
            if let Err(e) = self.stream.write_all(&data[..chunk.len() * 4]) {
                self.failed = true;
                return Err(e);
            }
            self.remaining -= chunk.len() as u64;
        }
        Ok(())
    }
    pub fn finish(mut self) -> io::Result<W> {
        if self.failed || self.remaining != 0 {
            return Err(io::Error::other("Incomplete stereo WAV"));
        }
        self.stream.flush()?;
        Ok(self.stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switches_to_rf64_when_the_container_size_outgrows_riff() -> io::Result<()> {
        let last_small = (u32::MAX as usize - 36) / 4;
        for frames in [last_small, last_small + 1, (1 << 30) + 123] {
            let mut header = Vec::new();
            let writer = StereoWaveWriter::new(&mut header, 48000, frames)?;
            assert!(writer.finish().is_err());
            if frames == last_small {
                assert_eq!(header.len(), 44);
                assert_eq!(&header[..4], b"RIFF");
                continue;
            }
            assert_eq!(header.len(), 80);
            assert_eq!(&header[..4], b"RF64");
            assert_eq!(&header[4..8], &[0xff; 4]);
            assert_eq!(&header[8..16], b"WAVEds64");
            assert_eq!(&header[20..28], &(frames as u64 * 4 + 72).to_le_bytes());
            assert_eq!(&header[28..36], &(frames as u64 * 4).to_le_bytes());
            assert_eq!(&header[36..44], &(frames as u64).to_le_bytes());
            assert_eq!(&header[48..52], b"fmt ");
            assert_eq!(&header[72..76], b"data");
            assert_eq!(&header[76..80], &[0xff; 4]);
        }
        Ok(())
    }
    #[test]
    fn multi_day_track_writes_both_64_bit_lengths() -> io::Result<()> {
        let frames = 48_000 * 86_400 * 2u64;
        let mut header = Vec::new();
        let mut stream = StereoWaveWriter::with_frame_count(&mut header, 48_000, frames)?;
        stream.append(&[[0.; 2]; 2])?;
        assert_eq!(stream.remaining, frames - 2);
        assert!(stream.finish().is_err());
        assert_eq!(&header[..4], b"RF64");
        assert_eq!(&header[28..36], &(frames * 4).to_le_bytes());
        assert_eq!(&header[36..44], &frames.to_le_bytes());
        assert!(StereoWaveWriter::with_frame_count(Vec::new(), 48_000, u64::MAX).is_err());
        Ok(())
    }
    #[test]
    fn stereo_samples_keep_their_order_and_header_length_across_chunks() -> io::Result<()> {
        #[cfg(target_pointer_width = "64")]
        assert!(StereoWaveWriter::new(Vec::new(), 48000, usize::MAX).is_err());
        assert!(StereoWaveWriter::new(Vec::new(), 0, 1).is_err());
        let mut writer = StereoWaveWriter::new(Vec::new(), 48000, 1033)?;
        writer.append(&[[1., -1.]; 1031])?;
        assert!(writer.append(&[[0., 0.]; 3]).is_err());
        assert!(writer.append(&[[0., 0.], [f32::INFINITY, 0.]]).is_err());
        writer.append(&[[0., 0.5], [-2., 4.]])?;
        let wave = writer.finish()?;
        assert_eq!(wave.len(), 44 + 1033 * 4);
        assert_eq!(&wave[24..28], &48000u32.to_le_bytes());
        assert_eq!(&wave[40..44], &(1033u32 * 4).to_le_bytes());
        assert_eq!(&wave[44..48], &[255, 127, 1, 128]);
        assert_eq!(&wave[wave.len() - 8..], &[0, 0, 0, 64, 1, 128, 255, 127]);
        let mut short = StereoWaveWriter::new(Vec::new(), 48000, 2)?;
        short.append(&[[0.; 2]])?;
        assert!(short.finish().is_err());
        let mut buffer = [0u8; 46];
        let mut broken = StereoWaveWriter::new(buffer.as_mut_slice(), 48000, 1)?;
        assert!(broken.append(&[[1.; 2]]).is_err());
        assert!(broken.finish().is_err());
        Ok(())
    }
}
