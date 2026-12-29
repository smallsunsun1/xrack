//! Equal-distance births along an emitter's world-space translation.
//! Keep a piecewise-linear inverse of the travelled distance. A seek visits
//! only live runs, even after many loops or a very long standstill.

use super::bursts::{BirthOrigin, BirthSpan};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
struct Segment {
    start: f64,
    end: f64,
    from: f64,
    to: f64,
}

impl Segment {
    fn at(&self, time: f64) -> f64 {
        let progress =
            (time - self.start).max(0.) * (self.to - self.from) / (self.end - self.start);
        (self.from + progress).min(self.to)
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct DistanceCurve {
    segments: Vec<Segment>,
    period: f64,
    length: f64,
}

impl DistanceCurve {
    pub(super) fn new(keys: &[[f32; 8]], cut: f32) -> Option<Self> {
        let period = f64::from(keys.last()?[3]);
        let mut segments: Vec<Segment> = Vec::new();
        let mut length = 0.;
        for pair in keys.windows(2) {
            let [x, y, z] = [0, 1, 2].map(|i| pair[1][i] - pair[0][i]);
            let squared = x * x + y * y + z * z;
            if squared == 0. || cut > 0. && squared > cut * cut {
                continue;
            }
            let [dx, dy, dz] = [x, y, z].map(f64::from);
            let distance = (dx * dx + dy * dy + dz * dz).sqrt();
            let start = f64::from(pair[0][3]);
            let end = f64::from(pair[1][3]);
            let from = length;
            length += distance;
            if length == from {
                continue;
            }
            // Equal speeds share a clock, even across turns. The original
            // GPU track still supplies every position and rotation key.
            if let Some(last) = segments.last_mut()
                && last.end == start
                && (last.to - last.from) * (end - start) == distance * (last.end - last.start)
            {
                last.end = end;
                last.to = length;
            } else {
                segments.push(Segment {
                    start,
                    end,
                    from,
                    to: length,
                });
            }
        }
        (!segments.is_empty()).then_some(Self {
            segments,
            period,
            length,
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct DistancePath {
    curve: Arc<DistanceCurve>,
    spacing: f64,
}

impl PartialEq for DistancePath {
    fn eq(&self, other: &Self) -> bool {
        self.spacing == other.spacing
            && (Arc::ptr_eq(&self.curve, &other.curve) || self.curve == other.curve)
    }
}

impl DistancePath {
    pub(super) fn along(
        track: &super::ParticleEmissionTrack,
        spacing: f64,
        cut: f32,
    ) -> Option<Self> {
        if spacing <= 0. {
            return None;
        }
        Some(Self {
            curve: track.distance_curve(cut)?,
            spacing,
        })
    }

    #[cfg(test)]
    fn new(keys: &[[f32; 8]], spacing: f64, cut: f32) -> Option<Self> {
        if spacing <= 0. {
            return None;
        }
        Some(Self {
            curve: Arc::new(DistanceCurve::new(keys, cut)?),
            spacing,
        })
    }

    fn completed(&self, cycle: f64, length: f64) -> u64 {
        (cycle.mul_add(self.curve.length, length) / self.spacing) as u64
    }

    // Assign a birth exactly at the end of an open track to that endpoint.
    // The jump back to the first pose never contributes distance.
    fn locate(&self, tick: u64) -> Option<(f64, &Segment)> {
        let mut cycle = ((tick as f64 * self.spacing / self.curve.length).ceil() - 1.).max(0.);
        // At an integral boundary the division above can round either way.
        if cycle >= 1. && self.completed(cycle - 1., self.curve.length) >= tick {
            cycle -= 1.;
        } else if self.completed(cycle, self.curve.length) < tick {
            cycle += 1.;
        }
        let index = self
            .curve
            .segments
            .partition_point(|s| self.completed(cycle, s.to) < tick);
        Some((cycle, self.curve.segments.get(index)?))
    }

    fn births_at(&self, elapsed: f64, looping: bool) -> u64 {
        if elapsed <= 0. {
            return 0;
        }
        let cycle = if looping {
            (elapsed / self.curve.period).floor()
        } else {
            0.
        };
        if cycle >= (1_u64 << 52) as f64 {
            return u64::MAX;
        }
        let local = (-cycle).mul_add(self.curve.period, elapsed);
        let past = self.curve.segments.partition_point(|s| s.end <= local);
        let length = self
            .curve
            .segments
            .get(past)
            .map_or(self.curve.length, |s| s.at(local));
        self.completed(cycle, length)
    }

    pub(super) fn append(
        &self,
        spans: &mut Vec<BirthSpan>,
        elapsed: f64,
        looping: bool,
        lifetime: f64,
        mut budget: u32,
    ) {
        let mut tick = self.births_at(elapsed, looping);
        if tick == 0 || tick >= 1_u64 << 52 {
            return;
        }
        // Count the two ends of the live interval in distance units. Rounding
        // an interval in seconds can otherwise retain a birth at exact expiry.
        let expired = self.births_at(elapsed - lifetime, looping);
        let start = spans.len();
        while tick > expired && budget > 0 {
            let Some((cycle, segment)) = self.locate(tick) else {
                break;
            };
            // Anchor at a fixed block boundary, never at the oldest *visible*
            // birth. This keeps seeds stable under seeking and budget changes
            // and keeps integer multipliers in the f32 GPU clock small.
            let first = (self.completed(cycle, segment.from) + 1).max(tick & !4095);
            if first > tick {
                break;
            }
            let extent = segment.to - segment.from;
            let duration = segment.end - segment.start;
            let pose = |id: u64| {
                let offset =
                    (-cycle).mul_add(self.curve.length, id as f64 * self.spacing) - segment.from;
                (offset / extent)
                    .clamp(0., 1.)
                    .mul_add(duration, segment.start)
            };
            let age = ((-cycle).mul_add(self.curve.period, elapsed) - pose(tick)).max(0.);
            let interval = self.spacing / extent * duration;
            let latest = tick - first;
            let count = ((tick - expired).min(latest + 1) as u32).min(budget);
            spans.push(BirthSpan {
                count,
                latest,
                youngest_age: age,
                interval,
                origin: BirthOrigin::Distance(pose(first)),
                seed_salt: (first as u32 ^ (first >> 32) as u32).wrapping_mul(0x9e37_79b9)
                    ^ 0x8243_9aa9,
                frame: None,
            });
            if count <= latest as u32 {
                break;
            }
            budget -= count;
            tick = first - 1;
        }
        spans[start..].reverse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(time: f32, x: f32, y: f32) -> [f32; 8] {
        [x, y, 0., time, 0., 0., 0., 1.]
    }
    fn births(
        path: &DistancePath,
        at: f64,
        repeat: bool,
        life: f64,
        budget: u32,
    ) -> Vec<(f64, f64, u32)> {
        let mut spans = Vec::new();
        path.append(&mut spans, at, repeat, life, budget);
        let mut out = Vec::new();
        for span in spans {
            let BirthOrigin::Distance(start) = span.origin else {
                unreachable!()
            };
            for back in (0..span.count).rev() {
                let tick = span.latest as u32 - back;
                let time = at - f64::from(back).mul_add(span.interval, span.youngest_age);
                let pose = f64::from(tick).mul_add(span.interval, start);
                let seed = span.seed_salt ^ tick.wrapping_mul(0xa24baed5);
                out.push((time, pose, seed));
            }
        }
        out
    }

    #[test]
    fn turns_stops_and_cuts_keep_the_remainder_without_bridging_the_gap() {
        let keys = [
            key(0., 0., 0.),
            key(1., 1., 0.),
            key(3., 1., 4.),
            key(4., 1., 4.),
            key(5., 20., 4.),
            key(7., 24., 4.),
        ];
        let path = DistancePath::new(&keys, 2., 4.).unwrap();
        let collect = |t, life| {
            births(&path, t, false, life, 10)
                .into_iter()
                .map(|(t, p, _)| {
                    assert_eq!(t, p);
                    t
                })
                .collect::<Vec<_>>()
        };
        assert!(collect(1.5_f64.next_down(), 10.).is_empty());
        assert_eq!(collect(1.5, 10.), [1.5]);
        assert_eq!(collect(5., 10.), [1.5, 2.5]);
        assert_eq!(collect(7., 10.), [1.5, 2.5, 5.5, 6.5]);
        assert_eq!(collect(7., 1.5), [6.5]);
        assert!(collect(9., 2.5).is_empty());
        assert!(DistancePath::new(&keys, 0., 0.).is_none());
        assert!(DistancePath::new(&keys, 1., 0.5).is_none());
    }

    #[test]
    fn an_expired_birth_on_a_fractional_clock_does_not_occupy_a_slot() {
        let keys = [key(0., 0., 0.), key(2., 1.5, 0.)];
        let path = DistancePath::new(&keys, 0.25, 0.).unwrap();
        let events = births(&path, 53.9375, true, 0.9375, 17);
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.0 > 53.));
    }

    #[test]
    fn open_loops_end_at_the_last_key_and_skip_empty_cycles() {
        let keys = [key(0., 0., 0.), key(1., 3., 0.)];
        let path = DistancePath::new(&keys, 2., 0.).unwrap();
        let events = births(&path, 4., true, 10., 20);
        assert_eq!(events.len(), 6);
        for (i, (time, pose, _)) in events.iter().enumerate() {
            let expected = (i + 1) as f64 * 2. / 3.;
            assert!((time - expected).abs() < 1e-12);
            assert!((pose - (expected - expected.ceil() + 1.)).abs() < 1e-12);
        }
        let sparse = DistancePath::new(&keys, 30_000_000., 0.).unwrap();
        let events = births(&sparse, 40_000_000., true, 1e8, 3);
        assert_eq!(events.len(), 3);
        assert_eq!((events[0].0, events[2].0), (20_000_000., 40_000_000.));
        assert_eq!(events[2].1, 1.);
    }

    #[test]
    fn seeking_and_clipping_keep_seed_and_pose_after_billions_of_births() {
        let keys = [key(0., 0., 0.), key(1., 3., 0.), key(2., 3., 3.)];
        let path = DistancePath::new(&keys, 0.125, 0.).unwrap();
        assert_eq!(path.curve.segments.len(), 1);
        let at = 268_435_456.;
        let full = births(&path, at, true, 1e8, 4096);
        let few = births(&path, at + 0.25, true, 1., 16);
        assert_eq!(full.len(), 4096);
        assert_eq!(few.len(), 16);
        assert_eq!(full[4096 - 10..], few[..10]);
        assert_eq!(births(&path, at, true, 1e8, 20), full[4096 - 20..]);
        let dense = DistancePath::new(&keys, 1. / 8192., 0.).unwrap();
        let slice = births(&dense, 1., false, 1., 12);
        let more = births(&dense, 1. + 1. / 4096., false, 1., 18);
        assert_eq!(slice, more[..12]);
    }
}

#[cfg(test)]
mod integration {
    use super::super::{
        ParticleBurstSchedule, ParticleEmissionTrack, ParticleEmitterDefinition,
        bursts::ParticleBurstDefinition,
    };
    use crate::{Point3D, Quaternion3D, VecModel};

    fn flight() -> ParticleEmitterDefinition {
        ParticleEmitterDefinition {
            emission_track: ParticleEmissionTrack::from_frames(
                [(0., 0.), (2., 4.)]
                    .into_iter()
                    .map(|(t, x)| Some((t, Point3D::new(x, 0., 0.), Quaternion3D::IDENTITY))),
            )
            .unwrap(),
            distance_step: 0.5,
            lifetime: 2.,
            ..Default::default()
        }
    }

    #[test]
    fn immutable_tracks_share_distance_tables_across_step_changes_and_reject_stale_cutoffs() {
        let track = flight().emission_track;
        let clone = track.clone();
        let first = super::DistancePath::along(&track, 1., 0.).unwrap();
        let changed = super::DistancePath::along(&clone, 0.5, 0.).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first.curve, &changed.curve));
        assert_eq!(first.births_at(1., false), 2);
        assert_eq!(changed.births_at(1., false), 4);
        assert!(super::DistancePath::along(&track, 0.5, 3.).is_none());
        assert_eq!(clone, flight().emission_track);
    }

    #[test]
    fn distance_rate_and_events_share_the_newest_particle_budget() {
        let source = ParticleEmitterDefinition {
            rate: 2.,
            bursts: ParticleBurstSchedule::from_model(&VecModel::from(vec![1.375]), |time| {
                Some(ParticleBurstDefinition {
                    time: *time,
                    count: 1,
                    ..Default::default()
                })
            })
            .unwrap(),
            ..flight()
        }
        .prepare(|_, _| None, |_, _, _| None, |_| None)
        .unwrap();
        let mut ages = source
            .samples(1.625, 4)
            .flat_map(|span| {
                (0..span.count).map(move |i| span.youngest_age + i as f32 * span.interval)
            })
            .collect::<Vec<_>>();
        ages.sort_by(f32::total_cmp);
        assert_eq!(ages, [0.125, 0.125, 0.25, 0.375]);
        assert_eq!(source.samples(1.625, 0).count(), 0);
        assert_eq!(
            source
                .samples(1.625, 32)
                .map(|span| span.count)
                .sum::<u32>(),
            10
        );
    }

    #[test]
    fn distance_sources_feed_followers_and_use_the_source_start_time() {
        let source = ParticleEmitterDefinition {
            start_time: 4.,
            ..flight()
        }
        .prepare(|_, _| None, |_, _, _| None, |_| None)
        .unwrap();
        let follower = ParticleEmitterDefinition {
            rate: 4.,
            ..Default::default()
        }
        .prepare(|_, _| None, |_, _, _| None, |_| None)
        .unwrap();
        assert!(source.samples(4.24, 8).next().is_none());
        assert_eq!(follower.plan_follow(&source, 4.49, 8).count, 0);
        assert_eq!(follower.plan_follow(&source, 4.5, 8).count, 1);
        assert_eq!(follower.plan_follow(&source, 4.75, 8).count, 3);
        for spacing in [-1., 0., 1e-7, f64::NAN, f64::INFINITY] {
            assert!(
                ParticleEmitterDefinition {
                    distance_step: spacing,
                    ..flight()
                }
                .prepare(|_, _| None, |_, _, _| None, |_| None)
                .is_none()
            );
        }
    }
}
