//! Sparse frame overrides. Positions, speed and markers use integer ticks,
//! so large catch-up steps and checkpoint resumes follow the same clock.
use super::{Flipbook, Grid, Playback, SpriteClip, Strip, invalid};
use std::io;
use xrack_ecs::{Entity, Reflect};

/// A logical frame can hold longer, sample a different cell or emit a cue.
/// Zero ticks inherit the strip duration. Cell numbers start at zero.
#[derive(Clone, Debug, Default, PartialEq, Eq, Reflect)]
pub struct FrameKey {
    pub index: u16,
    pub ticks: u16,
    pub cell: Option<u16>,
    pub marker: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteMarker {
    pub actor: Entity,
    pub clip: String,
    pub frame: u16,
    pub name: String,
    pub count: u64,
}

impl SpriteClip {
    pub(super) fn validate_keys(&self, grid: Grid) -> io::Result<()> {
        let count = grid.count()?;
        if self.keys.len() > xrack_ecs::MAX_LIST_ITEMS
            || self.keys.windows(2).any(|w| w[0].index >= w[1].index)
        {
            return Err(invalid("Use up to 64 unique frame keys in ascending order"));
        }
        for key in &self.keys {
            if key.index >= self.strip.frames || key.cell.is_some_and(|c| u32::from(c) >= count) {
                return Err(invalid("Frame key outside the clip or atlas"));
            }
            if key.marker.trim() != key.marker
                || key.marker.len() > 64
                || key.marker.chars().any(char::is_control)
            {
                return Err(invalid(
                    "Use a marker of at most 64 bytes without surrounding spaces or control characters",
                ));
            }
        }
        Ok(())
    }
    pub fn key(&self, index: u16) -> Option<&FrameKey> {
        self.keys
            .binary_search_by_key(&index, |k| k.index)
            .ok()
            .map(|i| &self.keys[i])
    }
    pub fn set_key(&mut self, grid: Grid, key: FrameKey) -> io::Result<()> {
        let mut next = self.clone();
        let pos = next.keys.binary_search_by_key(&key.index, |k| k.index);
        if key.ticks == 0 && key.marker.is_empty() && key.cell.is_none() {
            if key.index >= self.strip.frames {
                return Err(invalid("Frame key outside the clip"));
            }
            if let Ok(i) = pos {
                next.keys.remove(i);
            }
        } else {
            match pos {
                Ok(i) => next.keys[i] = key,
                Err(i) => next.keys.insert(i, key),
            }
        }
        next.strip.validate(grid)?;
        next.validate_keys(grid)?;
        *self = next;
        Ok(())
    }
    pub fn frame_cell(&self, index: u16) -> Option<u16> {
        if index >= self.strip.frames {
            return None;
        }
        self.key(index)
            .and_then(|k| k.cell)
            .or_else(|| self.strip.first.checked_add(index))
    }
    pub fn frame_ticks(&self, index: u16) -> Option<u16> {
        (index < self.strip.frames).then(|| {
            self.key(index)
                .map(|k| k.ticks)
                .filter(|&n| n != 0)
                .unwrap_or(self.strip.ticks)
        })
    }
}

struct Timeline<'a> {
    strip: Strip,
    mode: Playback,
    keys: &'a [FrameKey],
    forward: u64,
    period: u64,
    last_ticks: u64,
}
impl<'a> Timeline<'a> {
    fn new(sprite: &'a Flipbook) -> Self {
        let (strip, mode, keys) = sprite
            .named(&sprite.active)
            .filter(|_| !sprite.active.is_empty())
            .map_or((sprite.clip, sprite.mode, &[][..]), |clip| {
                (clip.strip, clip.mode, clip.keys.as_slice())
            });
        let frames = u64::from(strip.frames.max(1));
        let default = u64::from(strip.ticks.max(1));
        let mut forward = frames * default;
        let mut first = default;
        let mut last = default;
        for key in keys {
            if key.index >= strip.frames || key.ticks == 0 {
                continue;
            }
            let duration = u64::from(key.ticks);
            forward = forward.saturating_sub(default).saturating_add(duration);
            if key.index == 0 {
                first = duration;
            }
            if u64::from(key.index) + 1 == frames {
                last = duration;
            }
        }
        let period = if mode == Playback::PingPong && frames > 1 {
            (forward * 2).saturating_sub(first + last).max(1)
        } else {
            forward.max(1)
        };
        Self {
            strip,
            mode,
            keys,
            forward: forward.max(1),
            period,
            last_ticks: last,
        }
    }
    fn default_ticks(&self) -> u64 {
        u64::from(self.strip.ticks.max(1))
    }
    fn ticks(&self, key: &FrameKey) -> u64 {
        if key.ticks == 0 {
            self.default_ticks()
        } else {
            u64::from(key.ticks)
        }
    }
    fn position(&self, elapsed: u64) -> u64 {
        if self.mode == Playback::Once {
            elapsed.min(self.period - 1)
        } else {
            elapsed % self.period
        }
    }
    /// Return logical index and physical atlas cell at an absolute clock.
    fn sample(&self, elapsed: u64) -> (u16, u16) {
        let mut t = self.position(elapsed);
        if t >= self.forward {
            t = (2 * self.forward).saturating_sub(self.last_ticks + t + 1);
        }
        let mut index = 0;
        for key in self.keys {
            if key.index < index || key.index >= self.strip.frames {
                continue;
            }
            let plain = u64::from(key.index - index) * self.default_ticks();
            if t < plain {
                break;
            }
            t -= plain;
            let duration = self.ticks(key);
            if t < duration {
                return (
                    key.index,
                    key.cell
                        .unwrap_or_else(|| self.strip.first.saturating_add(key.index)),
                );
            }
            t -= duration;
            index = key.index + 1;
        }
        let logical = index
            .saturating_add((t / self.default_ticks()) as u16)
            .min(self.strip.frames.saturating_sub(1));
        (logical, self.strip.first.saturating_add(logical))
    }

    fn frame_span(&self, index: u16, returning: bool) -> (u64, u64, bool) {
        let start = self.start(index);
        let end = self.start(index.saturating_add(1));
        let back = returning
            && self.mode == Playback::PingPong
            && index > 0
            && index + 1 < self.strip.frames;
        let first = if back {
            (2 * self.forward).saturating_sub(self.last_ticks + end)
        } else {
            start
        };
        (first, end.saturating_sub(start).max(1), back)
    }

    fn start(&self, index: u16) -> u64 {
        let mut t = u64::from(index) * self.default_ticks();
        for key in self.keys.iter().take_while(|k| k.index < index) {
            t = t
                .saturating_sub(self.default_ticks())
                .saturating_add(self.ticks(key));
        }
        t
    }
    /// Events are ordered by the first visit. A single skipped step may
    /// span years of animation. Work stays bounded by the authored keys.
    fn markers(
        &self,
        from: u64,
        span: u128,
        reverse: bool,
        initial: bool,
        mut send: impl FnMut(&FrameKey, u64),
    ) {
        if self.keys.is_empty() || (span == 0 && !initial) {
            return;
        }
        let mut hits = Vec::new();
        let mut tick = 0;
        let mut index = 0;
        for key in self.keys {
            if key.index < index || key.index >= self.strip.frames {
                continue;
            }
            tick += u64::from(key.index - index) * self.default_ticks();
            let start = tick;
            let duration = self.ticks(key);
            tick += duration;
            index = key.index + 1;
            if key.marker.is_empty() {
                continue;
            }
            let mut first = u64::MAX;
            let mut count = 0u128;
            let mut visit = |at: u64| {
                let entry = if reverse { at + duration - 1 } else { at };
                let mut distance = if reverse {
                    (from + self.period - entry) % self.period
                } else {
                    (entry + self.period - from) % self.period
                };
                if distance == 0 && !initial {
                    distance = self.period;
                }
                if u128::from(distance) <= span {
                    first = first.min(distance);
                    count += 1 + (span - u128::from(distance)) / u128::from(self.period);
                }
            };
            visit(start);
            if self.mode == Playback::PingPong && key.index > 0 && key.index + 1 < self.strip.frames
            {
                visit(2 * self.forward - self.last_ticks - tick);
            }
            if count != 0 {
                hits.push((first, key, count.min(u128::from(u64::MAX)) as u64));
            }
        }
        hits.sort_unstable_by_key(|(t, key, _)| (*t, key.index));
        for (_, key, n) in hits {
            send(key, n);
        }
    }
}

impl Flipbook {
    pub fn period(&self) -> u64 {
        Timeline::new(self).period
    }
    pub fn logical_frame(&self) -> u16 {
        Timeline::new(self).sample(self.elapsed).0
    }
    pub fn frame(&self) -> u16 {
        Timeline::new(self).sample(self.elapsed).1
    }
    pub fn rewind(&mut self) {
        self.elapsed = if self.speed < 0 {
            Timeline::new(self).forward - 1
        } else {
            0
        };
        self.subtick = 0;
        self.pending_start = true;
        self.completed = false;
    }
    /// Switch a graph-driven sprite without rewinding its local clock.
    /// Seeking into the new strip must not replay markers on skipped frames.
    pub(crate) fn switch_preserving_time(&mut self, name: &str) -> io::Result<()> {
        let (elapsed, subtick) = (self.elapsed, self.subtick);
        if self.play_clip(name, false)? {
            let clock = Timeline::new(self);
            let finished =
                clock.mode == Playback::Once && elapsed >= clock.period && self.speed >= 0;
            self.elapsed = clock.position(elapsed);
            self.subtick = subtick;
            self.pending_start = false;
            self.completed = finished;
            self.playing = !finished;
        }
        Ok(())
    }

    /// Fraction of the current logical frame, measured in authored order.
    /// Reverse playback and the return leg of a ping-pong clip count down.
    pub fn frame_progress(&self) -> f64 {
        let clock = Timeline::new(self);
        if self.completed {
            return if self.speed < 0 { 0. } else { 1. };
        }
        let index = clock.sample(self.elapsed).0;
        let (first, length, back) =
            clock.frame_span(index, clock.position(self.elapsed) >= clock.forward);
        let at = clock
            .position(self.elapsed)
            .saturating_sub(first)
            .min(length - 1);
        let reverse = self.speed < 0;
        let ticks = if reverse { length - at - 1 } else { at };
        let fraction =
            (ticks * 100 + u64::from(self.subtick.min(99))) as f64 / (length * 100) as f64;
        if back ^ reverse {
            1. - fraction
        } else {
            fraction
        }
    }

    /// Set phase silently, preserving the current ping-pong leg where possible.
    /// The cursor has hundredth-tick precision. Clamp the boundary immediately
    /// before leaving a frame so that the requested cell remains selected.
    pub fn set_frame_and_progress(&mut self, index: u16, progress: f64) -> io::Result<()> {
        let clock = Timeline::new(self);
        let back = clock.position(self.elapsed) >= clock.forward;
        self.set_phase(index, progress, back)
    }

    fn set_phase(&mut self, index: u16, progress: f64, returning: bool) -> io::Result<()> {
        let clock = Timeline::new(self);
        if index >= clock.strip.frames || !(0.0..=1.0).contains(&progress) {
            return Err(invalid("Invalid sprite frame or progress"));
        }
        let (start, length, back) = clock.frame_span(index, returning);
        let reverse = self.speed < 0;
        let phase = if back ^ reverse {
            1. - progress
        } else {
            progress
        };
        let units = ((phase * (length * 100) as f64).round() as u64).min(length * 100 - 1);
        self.elapsed = start
            + if reverse {
                length - 1 - units / 100
            } else {
                units / 100
            };
        self.subtick = (units % 100) as u8;
        self.pending_start = false;
        self.completed = false;
        Ok(())
    }

    /// Switch an animation variant without restarting the visible stride.
    /// Missing clips or frames leave the entire player and queue unchanged.
    pub fn switch_preserving_frame(&mut self, name: &str) -> io::Result<bool> {
        if self.active == name {
            return Ok(false);
        }
        let clock = Timeline::new(self);
        let mut next = self.clone();
        next.play_clip(name, true)?;
        next.set_phase(
            self.logical_frame(),
            self.frame_progress(),
            clock.position(self.elapsed) >= clock.forward,
        )?;
        next.playing = self.playing;
        *self = next;
        Ok(true)
    }

    /// Scrubbing is silent. A subsequent step only reports new crossings.
    pub fn seek_frame(&mut self, index: u16) -> io::Result<()> {
        let clock = Timeline::new(self);
        if index >= clock.strip.frames {
            return Err(invalid("Cannot seek beyond the current clip"));
        }
        let start = clock.start(index);
        self.elapsed = if self.speed < 0 {
            clock.start(index + 1).saturating_sub(1)
        } else {
            start
        };
        self.subtick = 0;
        self.pending_start = false;
        self.completed = false;
        Ok(())
    }
    pub fn set_speed(&mut self, percent: i16) -> io::Result<()> {
        if !(-1600..=1600).contains(&percent) {
            return Err(invalid("Playback rate outside -1600 to 1600 percent"));
        }
        if percent != 0 && self.speed.signum() != percent.signum() && self.pending_start {
            self.speed = percent;
            self.rewind();
        } else {
            self.speed = percent;
        }
        Ok(())
    }
    pub fn advance(&mut self, dt: u64) -> bool {
        self.advance_with_markers(dt, |_, _, _| {}).0
    }

    /// Returns (completed once, full cycles). A marker count combines
    /// multiple visits to the same key in this fixed step.
    pub fn advance_with_markers(
        &mut self,
        dt: u64,
        send: impl FnMut(&str, &FrameKey, u64),
    ) -> (bool, u64) {
        self.advance_sequence(dt, send, |_, _| {})
    }
    /// Carry hundredths of a source tick across one-shots. Even a very
    /// large catch-up visits at most MAX_QUEUED + 1 clips.
    pub(super) fn advance_sequence(
        &mut self,
        dt: u64,
        mut send: impl FnMut(&str, &FrameKey, u64),
        mut ended: impl FnMut(&str, u16),
    ) -> (bool, u64) {
        if !self.playing || self.speed == 0 || dt == 0 {
            return (false, 0);
        }
        if self.completed {
            self.playing = false;
            return (false, 0);
        }
        if self.queued.len() > Self::MAX_QUEUED {
            return (false, 0);
        }
        let mut rate =
            u128::from(dt) * u128::from(self.speed.unsigned_abs()) + u128::from(self.subtick);
        let mut completed = false;
        loop {
            let (finished, cycles, remaining) = self.advance_clip(rate, &mut send);
            if !finished {
                return (completed, cycles);
            }
            completed = true;
            ended(&self.active, self.frame());
            if self.queued.is_empty() {
                return (true, 0);
            }
            let next = self.queued.remove(0);
            if self.named(&next).is_none() {
                self.clear_queue();
                return (true, 0);
            }
            self.active = next;
            self.rewind();
            self.playing = true;
            rate = remaining;
            if rate == 0 {
                return (true, 0);
            }
        }
    }
    fn advance_clip(
        &mut self,
        rate: u128,
        send: &mut impl FnMut(&str, &FrameKey, u64),
    ) -> (bool, u64, u128) {
        let clock = Timeline::new(self);
        if clock.strip.validate(self.grid).is_err()
            || (!self.active.is_empty()
                && self
                    .named(&self.active)
                    .is_none_or(|c| c.validate_keys(self.grid).is_err()))
        {
            return (false, 0, 0);
        }
        let reverse = self.speed < 0;
        let mut remaining = 0;
        let steps = rate / 100;
        let period = u128::from(clock.period);
        let before = clock.position(self.elapsed);
        let from = u128::from(before);
        let (next, cycles, finished, span) = if clock.mode == Playback::Once {
            let left = if reverse { from + 1 } else { period - from };
            let done = steps >= left;
            if done {
                remaining = rate - left * 100;
            }
            let end = if reverse {
                from.saturating_sub(steps)
            } else {
                (from + steps).min(period)
            };
            (end, 0, done, steps.min(left - 1))
        } else if reverse {
            (
                (from + period - steps % period) % period,
                (steps + period - 1 - from) / period,
                false,
                steps,
            )
        } else {
            (
                (from + steps) % period,
                (from + steps) / period,
                false,
                steps,
            )
        };
        clock.markers(before, span, reverse, self.pending_start, |key, n| {
            send(&self.active, key, n)
        });
        self.elapsed = next as u64;
        self.subtick = if finished { 0 } else { (rate % 100) as u8 };
        self.pending_start = false;
        self.completed = finished;
        if finished {
            self.playing = false;
        }
        (
            finished,
            if self.active.is_empty() {
                0
            } else {
                cycles.min(u128::from(u64::MAX)) as u64
            },
            remaining,
        )
    }
}
