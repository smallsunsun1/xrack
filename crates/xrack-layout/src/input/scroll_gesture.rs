use crate::{ControlInput, Point};
use std::time::Duration;
use web_time::Instant;

pub(crate) const DRAG_THRESHOLD: f32 = 8.0;
const MIN_SPEED: f32 = 25.0;
const MAX_SPEED: f32 = 3200.0;
const VELOCITY_SMOOTHING_SECONDS: f32 = 0.025;
const DAMPING: f32 = 7.5;
pub(crate) const SCROLL_FRAME_INTERVAL: Duration = Duration::from_millis(16);

pub(crate) fn scroll_sample_due(now: Instant, wake: Instant, interval: Duration) -> bool {
    now >= wake && (!interval.is_zero() || now > wake)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollGestureKind {
    Touch,
    MousePan,
    MouseTumbler,
    MouseControl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanDevice {
    Touch,
    LeftMouse,
    MiddleMouse,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScrollGestureEnd {
    pub tap: bool,
    pub scrolled: bool,
    pub control: Option<ControlInput>,
}

#[derive(Clone, Debug)]
pub(crate) struct DragMotion {
    point: Point,
    updated: Instant,
    velocity: Point,
    latest_velocity: Point,
    before_correction: Option<Point>,
    samples: u8,
    pub(crate) dragging: bool,
}

impl DragMotion {
    pub(crate) fn new(point: Point, now: Instant) -> Self {
        Self {
            point,
            updated: now,
            velocity: Point::default(),
            latest_velocity: Point::default(),
            before_correction: None,
            samples: 0,
            dragging: false,
        }
    }

    pub(crate) fn update(
        &mut self,
        point: Point,
        now: Instant,
        window_distance: Option<f32>,
    ) -> Option<Point> {
        let mut delta = self.delta_to(point);
        let distance = delta.x.hypot(delta.y);
        if !distance.is_finite() || distance == 0.0 {
            return None;
        }
        if !self.dragging {
            let distance = window_distance.unwrap_or(distance);
            if distance < DRAG_THRESHOLD {
                return None;
            }
            let factor = (distance - DRAG_THRESHOLD) / distance;
            delta.x *= factor;
            delta.y *= factor;
        }
        let elapsed = now.saturating_duration_since(self.updated).as_secs_f32();
        if elapsed > 0.0 {
            let blend = if !self.dragging || elapsed > 0.08 {
                1.0
            } else {
                elapsed / (elapsed + VELOCITY_SMOOTHING_SECONDS)
            };
            // A resampled move can predict past the actual lift position.
            // Keep the full delta and continue filtering, but don't let one
            // sub-threshold correction cancel an established flick. A second
            // move in the new direction is a real reversal.
            let dot = |p: Point| self.velocity.x * p.x + self.velocity.y * p.y;
            self.before_correction = (self.samples >= 2
                && elapsed <= VELOCITY_SMOOTHING_SECONDS
                && distance < DRAG_THRESHOLD
                && dot(self.latest_velocity) > 0.0
                && dot(delta) < 0.0
                && self.velocity.x.hypot(self.velocity.y) * VELOCITY_SMOOTHING_SECONDS
                    >= DRAG_THRESHOLD)
                .then_some(self.velocity);
            self.latest_velocity = Point {
                x: (delta.x / elapsed).clamp(-MAX_SPEED, MAX_SPEED),
                y: (delta.y / elapsed).clamp(-MAX_SPEED, MAX_SPEED),
            };
            self.velocity.x += (self.latest_velocity.x - self.velocity.x) * blend;
            self.velocity.y += (self.latest_velocity.y - self.velocity.y) * blend;
            self.samples = self.samples.saturating_add(1);
        }
        self.point = point;
        self.updated = now;
        self.dragging = true;
        Some(delta)
    }

    pub(crate) fn position(&self) -> Point {
        self.point
    }

    pub(crate) fn delta_to(&self, point: Point) -> Point {
        Point {
            x: self.point.x - point.x,
            y: self.point.y - point.y,
        }
    }

    fn recent_velocity(&self, now: Instant) -> Option<Point> {
        (self.dragging && now.saturating_duration_since(self.updated) <= Duration::from_millis(85))
            .then_some(self.velocity)
    }

    fn fling_velocity(&self, now: Instant) -> Option<Point> {
        let velocity = self.recent_velocity(now)?;
        Some(self.before_correction.unwrap_or(velocity))
    }

    pub(crate) fn measured_release_velocity(&self, now: Instant) -> Option<Point> {
        // Use at least two motion samples to distinguish a flick from one coalesced move.
        (self.samples >= 2).then_some(())?;
        self.recent_velocity(now)
    }

    pub(crate) fn measured_release_velocities(&self, now: Instant) -> Option<(Point, Point)> {
        Some((self.measured_release_velocity(now)?, self.latest_velocity))
    }

    pub(crate) fn finish(
        self,
        sampled_at: Instant,
        now: Instant,
        axes: [bool; 2],
    ) -> Option<FlingMotion> {
        let measured = self.fling_velocity(sampled_at)?;
        let velocity = Point {
            x: if axes[0] { measured.x } else { 0.0 },
            y: if axes[1] { measured.y } else { 0.0 },
        };
        let mut motion = FlingMotion {
            velocity,
            updated: now,
        };
        motion.finish_step([true, true]).then_some(motion)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FlingMotion {
    velocity: Point,
    updated: Instant,
}

impl FlingMotion {
    pub(crate) fn velocity(&self) -> [f32; 2] {
        [self.velocity.x, self.velocity.y]
    }

    pub(crate) fn deadline(&self, interval: Duration) -> Instant {
        self.updated + interval
    }

    pub(crate) fn step(&mut self, now: Instant, interval: Duration) -> Option<Point> {
        if !scroll_sample_due(now, self.deadline(interval), interval) {
            return Some(Point::default());
        }
        let elapsed = now.saturating_duration_since(self.updated).as_secs_f32();
        // A window may resume after being occluded or suspended.
        if elapsed > 0.25 {
            return None;
        }
        self.updated = now;
        let decay = (-DAMPING * elapsed).exp();
        let factor = (1.0 - decay) / DAMPING;
        let delta = Point {
            x: self.velocity.x * factor,
            y: self.velocity.y * factor,
        };
        self.velocity.x *= decay;
        self.velocity.y *= decay;
        Some(delta)
    }

    pub(crate) fn finish_step(&mut self, moved: [bool; 2]) -> bool {
        if !moved[0] || self.velocity.x.abs() < MIN_SPEED {
            self.velocity.x = 0.0;
        }
        if !moved[1] || self.velocity.y.abs() < MIN_SPEED {
            self.velocity.y = 0.0;
        }
        self.velocity != Point::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_delivery_does_not_age_a_new_fling_or_revive_a_held_drag() {
        let down = Instant::now();
        let release = down + Duration::from_millis(40);
        let dispatch = release + Duration::from_millis(600);
        let mut drag = DragMotion::new(Point { x: 0.0, y: 100.0 }, down);
        drag.update(Point { x: 0.0, y: 60.0 }, release, None);
        let mut motion = drag
            .clone()
            .finish(release, dispatch, [false, true])
            .unwrap();
        assert!(
            motion
                .step(dispatch + SCROLL_FRAME_INTERVAL, SCROLL_FRAME_INTERVAL)
                .unwrap()
                .y
                > 0.0
        );
        assert!(
            motion
                .step(dispatch + Duration::from_secs(1), Duration::ZERO)
                .is_none()
        );
        assert!(
            drag.finish(
                release + Duration::from_millis(150),
                dispatch,
                [false, true]
            )
            .is_none()
        );
    }

    #[test]
    fn a_fling_advances_on_120_hz_frames_with_the_same_elapsed_time() {
        let start = Instant::now();
        let mut fixed = FlingMotion {
            velocity: Point {
                x: 1200.0,
                y: -800.0,
            },
            updated: start,
        };
        let mut synchronized = fixed.clone();
        let period = Duration::from_nanos(8_333_333);
        let first = start + period;
        let second = first + period;

        assert_eq!(
            fixed.step(first, SCROLL_FRAME_INTERVAL),
            Some(Point::default())
        );
        let early = synchronized.step(first, Duration::ZERO).unwrap();
        assert!(early.x > 0.0 && early.y < 0.0);
        assert_eq!(
            synchronized.step(first, Duration::ZERO),
            Some(Point::default())
        );

        let late = synchronized.step(second, Duration::ZERO).unwrap();
        let full = fixed.step(second, SCROLL_FRAME_INTERVAL).unwrap();
        assert!((early.x + late.x - full.x).abs() < 0.001);
        assert!((early.y + late.y - full.y).abs() < 0.001);
    }

    #[test]
    fn resampled_lift_preserves_fling_but_not_a_real_reversal() {
        let down = Instant::now();
        let at = |ms| down + Duration::from_millis(ms);
        let point = |y| Point { x: 0.0, y };
        let mut drag = DragMotion::new(point(364.57), down);
        // Logical pixels and event times captured from an Android 108 dp swipe.
        for (time, y) in [
            (21, 351.95),
            (38, 341.28),
            (53, 332.71),
            (137, 282.23),
            (154, 272.01),
            (171, 261.79),
            (187, 252.17),
        ] {
            drag.update(point(y), at(time), None);
        }
        let mut reversal = drag.clone();
        let correction = drag.update(point(256.38), at(198), None).unwrap();
        assert!(correction.y < -4.0);
        assert_eq!(drag.position(), point(256.38));
        let mut motion = drag
            .clone()
            .finish(at(198), at(198), [false, true])
            .unwrap();
        let distance: f32 = (1..=6)
            .map(|i| {
                motion
                    .step(at(198 + i * 16), SCROLL_FRAME_INTERVAL)
                    .unwrap()
                    .y
            })
            .sum();
        assert!(
            distance > 40.0,
            "flick stopped short of the parent: {distance}"
        );
        assert!(drag.fling_velocity(at(300)).is_none());
        drag.update(point(263.0), at(209), None);
        assert!(drag.fling_velocity(at(209)).unwrap().y < 100.0);
        reversal.update(point(277.0), at(204), None);
        assert!(reversal.fling_velocity(at(204)).unwrap().y < 0.0);
    }
}
