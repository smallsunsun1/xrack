//! Per-instance race recordings. Captures and seeks never cross the XR bridge
//! with the full tape. A snapshot is detached from both the active and best run.
use crate::{Length, Point2D, Point3D, Quaternion3D, Vector3D, world::*};

mod archive;
pub use archive::{decode_ghost, encode_ghost};

const MAX_SAMPLES: usize = 65_536;

pub fn spatial(pose: RaceGhostPose2D) -> RaceGhostPose3D {
    RaceGhostPose3D {
        position: Point3D::new(pose.position.x.0, 0., pose.position.y.0),
        orientation: Quaternion3D::from_euler(Vector3D::new(0., -pose.angle, 0.)),
    }
}

pub fn project(pose: RaceGhostPose3D) -> RaceGhostPose2D {
    let [x, y, z, w] = pose.orientation.components();
    RaceGhostPose2D {
        position: Point2D::new(Length(pose.position.x), Length(pose.position.z)),
        angle: -(2. * (w * y + x * z))
            .atan2(1. - 2. * (y * y + z * z))
            .to_degrees(),
    }
}

fn finite(pose: &RaceGhostPose3D) -> bool {
    let p = pose.position;
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

pub fn valid_pose(pose: RaceGhostPose3D) -> bool {
    finite(&pose)
}

pub fn blend(left: RaceGhostFrame, right: RaceGhostFrame, time: f64) -> RaceGhostPose3D {
    interpolate(&left, &right, time)
}

fn interpolate(left: &RaceGhostFrame, right: &RaceGhostFrame, time: f64) -> RaceGhostPose3D {
    if time == right.time {
        return right.pose.clone();
    }
    if right.cut || time == left.time || right.time <= left.time {
        return left.pose.clone();
    }
    let t = (time - left.time) / (right.time - left.time);
    let lerp = |a: f64, b: f64| a * (1. - t) + b * t;
    let (a, b) = (left.pose.position, right.pose.position);
    RaceGhostPose3D {
        position: Point3D::new(lerp(a.x, b.x), lerp(a.y, b.y), lerp(a.z, b.z)),
        orientation: left.pose.orientation.slerp(right.pose.orientation, t),
    }
}

pub fn valid_split(split: RaceSplit, prior: RaceSplit, finish: f64) -> bool {
    ordered(&split, &prior, finish)
}

fn ordered(split: &RaceSplit, prior: &RaceSplit, finish: f64) -> bool {
    let lap = if prior.lap == 0 {
        Some(1)
    } else {
        prior.lap.checked_add(i64::from(prior.lap_ended))
    };
    !split.gate.is_empty()
        && Some(split.lap) == lap
        && !prior.finished
        && (split.lap != prior.lap || split.gate != prior.gate)
        && split.elapsed.is_finite()
        && split.elapsed > 0.
        && split.elapsed >= prior.elapsed
        && split.elapsed <= finish
        && (0.0..=split.elapsed).contains(&split.lap_time)
        && (!split.finished || split.lap_ended)
}

impl RaceGhostRecording {
    fn finish_time(&self, limit: i64, planar: bool) -> Option<f64> {
        if !(2..=MAX_SAMPLES).contains(&self.frames.len())
            || self.frames.len() as i64 > limit
            || !(1..=MAX_SAMPLES).contains(&self.splits.len())
        {
            return None;
        }
        let first = self.frames.first()?;
        if first.time != 0. || first.cut {
            return None;
        }
        let mut time = -1.;
        for f in &self.frames {
            let q = f.pose.orientation;
            if !finite(&f.pose)
                || !f.time.is_finite()
                || f.time <= time
                || (planar && (f.pose.position.y != 0. || q.x() != 0. || q.z() != 0.))
            {
                return None;
            }
            time = f.time;
        }
        let mut previous = &RaceSplit::default();
        for split in &self.splits {
            if !ordered(split, previous, time) {
                return None;
            }
            previous = split;
        }
        (previous.finished && previous.elapsed == time).then_some(time)
    }
}

#[derive(Default)]
pub struct RaceGhost {
    best: RaceGhostRecording,
    pending: RaceGhostRecording,
    limit: usize,
    same_course: bool,
    status: GhostStatus,
}

impl RaceGhost {
    pub fn status(&self) -> &GhostStatus {
        &self.status
    }
    pub fn best(&self) -> &RaceGhostRecording {
        &self.best
    }

    pub fn restore(&mut self, tape: RaceGhostRecording, limit: i64, planar: bool) -> bool {
        let Some(time) = tape.finish_time(limit, planar) else {
            return false;
        };
        self.cancel();
        self.best = tape;
        self.status.best_time = time;
        self.seek(0.)
    }

    pub fn begin(&mut self, pose: RaceGhostPose3D, limit: i64) -> bool {
        if !finite(&pose) || !(2..=MAX_SAMPLES as i64).contains(&limit) {
            return false;
        }
        self.cancel();
        self.limit = limit as usize;
        self.same_course = true;
        self.pending.frames.push(RaceGhostFrame {
            time: 0.,
            pose,
            cut: false,
        });
        self.status.recording = true;
        true
    }
    pub fn cancel(&mut self) {
        self.status.recording = false;
        self.status.gap = Default::default();
        self.pending.frames.clear();
        self.pending.splits.clear();
    }
    pub fn clear(&mut self) {
        self.cancel();
        self.best = Default::default();
        self.status.best_time = 0.;
        self.status.has_pose = false;
    }
    pub fn capture(&mut self, frame: RaceGhostFrame) -> bool {
        if !self.status.recording
            || !finite(&frame.pose)
            || !frame.time.is_finite()
            || self
                .pending
                .frames
                .last()
                .is_none_or(|prev| frame.time <= prev.time)
        {
            return false;
        }
        if self.pending.frames.len() >= self.limit {
            self.cancel();
            return false;
        }
        self.pending.frames.push(frame);
        true
    }
    pub fn mark(&mut self, split: RaceSplit) -> bool {
        let index = self.pending.splits.len();
        let Some(last) = self.pending.frames.last() else {
            return false;
        };
        let first = RaceSplit::default();
        if !self.status.recording
            || index >= MAX_SAMPLES
            || !ordered(
                &split,
                self.pending.splits.last().unwrap_or(&first),
                last.time,
            )
        {
            return false;
        }
        // A finish may fall within the last captured interval. It cannot
        // rewind beyond it or precede an earlier gate.
        let finish = split.elapsed;
        let terminal = split.finished;
        if terminal {
            let [.., previous, last] = self.pending.frames.as_slice() else {
                return false;
            };
            if finish < previous.time {
                return false;
            }
            if finish == previous.time {
                self.pending.frames.pop();
            } else if finish < last.time {
                let pose = interpolate(previous, last, finish);
                if let Some(tail) = self.pending.frames.last_mut() {
                    tail.time = finish;
                    tail.pose = pose;
                }
            }
        }
        self.status.gap = Default::default();
        if self.status.best_time > 0. && self.same_course {
            if let Some(reference) = self.best.splits.get(index).filter(|r| {
                r.gate == split.gate
                    && r.lap == split.lap
                    && r.lap_ended == split.lap_ended
                    && r.finished == terminal
            }) {
                self.status.gap = RaceGhostGap {
                    available: true,
                    seconds: finish - reference.elapsed,
                };
            } else {
                self.same_course = false;
            }
        }
        self.pending.splits.push(split);
        if terminal {
            if self.same_course && (self.status.best_time == 0. || finish < self.status.best_time) {
                self.best = std::mem::take(&mut self.pending);
                self.status.best_time = finish;
            }
            self.status.recording = false;
            self.pending.frames.clear();
            self.pending.splits.clear();
        }
        true
    }
    pub fn seek(&mut self, time: f64) -> bool {
        self.status.has_pose = false;
        if !time.is_finite() || time < 0. || self.status.best_time <= 0. {
            return false;
        }
        let t = time.min(self.status.best_time);
        let frames = &self.best.frames;
        let right = frames.partition_point(|f| f.time < t);
        let Some(end) = frames.get(right) else {
            return false;
        };
        self.status.pose = if right == 0 {
            end.pose.clone()
        } else {
            interpolate(&frames[right - 1], end, t)
        };
        self.status.has_pose = true;
        true
    }
}

pub fn control_ghost(ghost: &mut RaceGhost, input: GhostInput) -> GhostOutput {
    use GhostOp::*;
    let mut tape = RaceGhostRecording::default();
    let ok = match input.op {
        Begin => ghost.begin(input.frame.pose, input.limit),
        Cancel => {
            ghost.cancel();
            true
        }
        Clear => {
            ghost.clear();
            true
        }
        Capture => ghost.capture(input.frame),
        Mark => ghost.mark(input.split),
        Seek => ghost.seek(input.frame.time),
        Restore | RestorePlanar => {
            ghost.restore(input.tape, input.limit, input.op == RestorePlanar)
        }
        Snapshot => {
            tape = ghost.best().clone();
            true
        }
    };
    GhostOutput {
        ok,
        status: ghost.status().clone(),
        tape,
    }
}
