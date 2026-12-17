//! A fixed-rate software submix for the game host or offline delivery.
//! Voice clocks advance even when a bus is muted or a voice is virtualized.
use super::*;
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
pub struct Bus {
    pub gain: f32,
    pub muted: bool,
    pub send: f32,
}
impl Default for Bus {
    fn default() -> Self {
        Self {
            gain: 1.,
            muted: false,
            send: 0.,
        }
    }
}
#[derive(Clone)]
pub struct Voice {
    pub mono: Arc<[f32]>,
    pub position: [f32; 3],
    pub gain: f32,
    pub radius: f32,
    pub obstruction: f32,
    pub bus: usize,
    pub repeat: bool,
}
struct Playing {
    voice: Voice,
    sample: usize,
    start: u64,
    filter: f32,
}
pub struct Mixer {
    rate: u32,
    cursor: u64,
    capacity: usize,
    voices: BTreeMap<u64, Playing>,
    buses: Vec<Bus>,
    delay: Vec<[f32; 2]>,
    tap: usize,
}
impl Mixer {
    pub fn new(sample_rate: u32, buses: usize, capacity: usize) -> io::Result<Self> {
        if !(8000..=192000).contains(&sample_rate)
            || !(1..=64).contains(&buses)
            || !(1..=256).contains(&capacity)
        {
            return Err(bad("invalid mixer configuration"));
        }
        Ok(Self {
            rate: sample_rate,
            cursor: 0,
            capacity,
            voices: Default::default(),
            buses: vec![Bus::default(); buses],
            delay: vec![[0.; 2]; (sample_rate * 67 / 1000) as usize],
            tap: 0,
        })
    }
    pub fn bus(&mut self, bus: usize, params: Bus) -> io::Result<()> {
        if !(0.0..=8.).contains(&params.gain) || !(0.0..=1.).contains(&params.send) {
            return Err(bad("invalid gain or send"));
        }
        *self.buses.get_mut(bus).ok_or_else(|| bad("missing bus"))? = params;
        Ok(())
    }
    pub fn enqueue(&mut self, id: u64, start: u64, v: Voice) -> io::Result<()> {
        if v.mono.is_empty()
            || v.mono.iter().any(|x| !(-1.0..=1.).contains(x))
            || v.bus >= self.buses.len()
            || !(0.0..=8.).contains(&v.gain)
            || !(0.0..=1.).contains(&v.obstruction)
            || !(0.0001..=1e7).contains(&v.radius)
            || v.position.iter().any(|x| !x.is_finite())
            || start < self.cursor
            || self.voices.contains_key(&id)
            || self.voices.len() >= 4096
        {
            return Err(bad("invalid or duplicate voice"));
        }
        self.voices.insert(
            id,
            Playing {
                voice: v,
                sample: 0,
                start,
                filter: 0.,
            },
        );
        Ok(())
    }
    pub fn stop(&mut self, id: u64) -> bool {
        self.voices.remove(&id).is_some()
    }
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    pub fn cursor(&self) -> u64 {
        self.cursor
    }
    /// Per-block voice selection. Listener right must be a unit vector.
    pub fn render(
        &mut self,
        listener: [f32; 3],
        right: [f32; 3],
        out: &mut [[f32; 2]],
    ) -> io::Result<()> {
        if !listener.iter().chain(&right).all(|v| v.is_finite())
            || (right.into_iter().map(|x| x * x).sum::<f32>() - 1.).abs() > 0.001
        {
            return Err(bad("invalid listener"));
        }
        let end = self
            .cursor
            .checked_add(out.len() as u64)
            .ok_or_else(|| bad("audio cursor overflow"))?;
        let mut voices = Vec::new();
        for (&id, p) in &self.voices {
            if p.start >= end {
                continue;
            }
            let v = &p.voice;
            let b = self.buses[v.bus];
            let relative: [f32; 3] = std::array::from_fn(|i| v.position[i] - listener[i]);
            let distance = relative[0].hypot(relative[1]).hypot(relative[2]);
            let gain = v.gain
                * b.gain
                * (1. - distance / v.radius).max(0.).powi(2)
                * (1. - 0.8 * v.obstruction);
            if gain <= 0. || b.muted {
                continue;
            }
            let pan = (relative
                .into_iter()
                .zip(right)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                / distance.max(1e-6))
            .clamp(-1., 1.);
            voices.push((
                gain,
                id,
                [(0.5 - 0.5 * pan).sqrt(), (0.5 + 0.5 * pan).sqrt()],
            ));
        }
        voices.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        // Split production audio into small blocks to bound the DSP work.
        let mut wet = vec![[0f32; 2]; out.len()];
        out.fill([0.; 2]);
        for (gain, id, stereo) in voices.into_iter().take(self.capacity) {
            let Some(p) = self.voices.get_mut(&id) else {
                continue;
            };
            let v = &p.voice;
            let offset = p.start.saturating_sub(self.cursor) as usize;
            for (i, (frame, send)) in out[offset..].iter_mut().zip(&mut wet[offset..]).enumerate() {
                let pos = p.sample + i;
                if !v.repeat && pos >= v.mono.len() {
                    break;
                }
                let sample = v.mono[pos % v.mono.len()];
                p.filter += (sample - p.filter) * (1. - 0.94 * v.obstruction);
                for j in 0..2 {
                    let value = p.filter * gain * stereo[j];
                    frame[j] += value;
                    send[j] += value * self.buses[v.bus].send;
                }
            }
        }
        for (frame, send) in out.iter_mut().zip(wet) {
            let tap = &mut self.delay[self.tap];
            let prior = *tap;
            for j in 0..2 {
                frame[j] = (frame[j] + prior[j]).clamp(-1., 1.);
                tap[j] = send[j] + prior[1 - j] * 0.35;
            }
            self.tap = (self.tap + 1) % self.delay.len();
        }
        self.voices.retain(|_, p| {
            let remaining = end.saturating_sub(p.start.max(self.cursor));
            let n = p.voice.mono.len();
            let pos = p.sample.saturating_add(remaining as usize);
            p.sample = pos % n;
            p.voice.repeat || pos < n
        });
        self.cursor = end;
        Ok(())
    }
    /// Export interleaved stereo PCM for the existing SoundEffect player.
    pub fn wave(&self, samples: &[[f32; 2]]) -> io::Result<Vec<u8>> {
        let len = u32::try_from(samples.len())
            .ok()
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n <= u32::MAX - 36)
            .ok_or_else(|| bad("too many samples"))?;
        let mut out = b"RIFF".to_vec();
        out.extend((len + 36).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(self.rate.to_le_bytes());
        out.extend((self.rate * 4).to_le_bytes());
        out.extend(4u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(len.to_le_bytes());
        for &v in samples.iter().flatten() {
            if !v.is_finite() {
                return Err(bad("invalid sample"));
            }
            out.extend(((v.clamp(-1., 1.) * 32767.).round() as i16).to_le_bytes());
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_voices_keep_time_and_cues_are_sample_accurate() -> io::Result<()> {
        let mut mix = Mixer::new(48000, 2, 1)?;
        let v = Voice {
            mono: Arc::from([1., 0., 0.5, -1.]),
            position: [1., 0., 0.],
            gain: 1.,
            radius: 10.,
            obstruction: 0.,
            bus: 0,
            repeat: false,
        };
        mix.enqueue(1, 1, v.clone())?;
        mix.enqueue(
            2,
            1,
            Voice {
                gain: 0.5,
                bus: 1,
                ..v
            },
        )?;
        let mut out = [[0.; 2]; 3];
        let dir = [1., 0., 0.];
        mix.render([0.; 3], dir, &mut out)?;
        assert_eq!(out[0], [0.; 2]);
        assert_eq!(out[1][0], 0.);
        assert!(out[1][1] > 0.7);
        mix.bus(
            0,
            Bus {
                muted: true,
                ..Default::default()
            },
        )?;
        mix.render([0.; 3], dir, &mut out)?;
        assert!(out[0][1] > 0.1 && out[1][1] < 0. && out[2] == [0.; 2]);
        assert_eq!(mix.wave(&out)?.len(), 56);
        Ok(())
    }
}
