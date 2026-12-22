//! Stream fixed-length stereo PCM to an arbitrary writer without storing
//! a second copy of the track or seeking back to repair the WAV header.
use std::io::{self, Write};

pub struct StereoWaveWriter<W> {
    stream: W,
    remaining: usize,
    failed: bool,
}
fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}
impl<W: Write> StereoWaveWriter<W> {
    pub fn new(mut stream: W, sample_rate: u32, frames: usize) -> io::Result<Self> {
        if !(8000..=192000).contains(&sample_rate) {
            return Err(invalid("Invalid stereo sample rate"));
        }
        let size = u32::try_from(frames)
            .ok()
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n <= u32::MAX - 36)
            .ok_or_else(|| invalid("Too many stereo samples"))?;
        let mut header = [0; 44];
        header[..4].copy_from_slice(b"RIFF");
        header[4..8].copy_from_slice(&(size + 36).to_le_bytes());
        header[8..16].copy_from_slice(b"WAVEfmt ");
        header[16..20].copy_from_slice(&16u32.to_le_bytes());
        header[20..22].copy_from_slice(&1u16.to_le_bytes());
        header[22..24].copy_from_slice(&2u16.to_le_bytes());
        header[24..28].copy_from_slice(&sample_rate.to_le_bytes());
        header[28..32].copy_from_slice(&(sample_rate * 4).to_le_bytes());
        header[32..34].copy_from_slice(&4u16.to_le_bytes());
        header[34..36].copy_from_slice(&16u16.to_le_bytes());
        header[36..40].copy_from_slice(b"data");
        header[40..].copy_from_slice(&size.to_le_bytes());
        stream.write_all(&header)?;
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
        if samples.len() > self.remaining || samples.as_flattened().iter().any(|v| !v.is_finite()) {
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
            self.remaining -= chunk.len();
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
    fn stereo_samples_keep_their_order_and_header_length_across_chunks() -> io::Result<()> {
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
