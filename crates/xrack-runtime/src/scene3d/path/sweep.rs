//! Build a local-space mesh from the same centerline used by path followers.

use nalgebra::{Unit, UnitQuaternion, Vector3};

use super::{Point, SPLINE_STEPS, Segment};
use crate::{
    Vector3D,
    scene3d::{MAX_IMPORTED_VERTICES, Mesh3D, MeshTopology, MeshVertex},
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Profile {
    Ribbon,
    Tube { sides: usize, capped: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene3d) struct Sweep {
    profile: Profile,
    radius: f64,
    up: Point,
}

impl Sweep {
    pub(in crate::scene3d) fn new(
        profile: &str,
        width: f64,
        up: Vector3D,
        sides: i64,
        capped: bool,
    ) -> Option<Self> {
        let profile = match profile {
            "ribbon" => Profile::Ribbon,
            "tube" => Profile::Tube {
                sides: sides.clamp(3, 64) as usize,
                capped,
            },
            _ => return None,
        };
        if !width.is_finite() || !(1e-6..=1_000_000.0).contains(&width) {
            return None;
        }
        let up = Vector3::new(up.x, up.y, up.z);
        let up = up
            .try_normalize(1e-12)
            .filter(|direction| direction.iter().all(|value| value.is_finite()))
            .unwrap_or_else(Point::y);
        Some(Self {
            profile,
            radius: width * 0.5,
            up,
        })
    }

    pub(super) fn mesh(self, segments: &[Segment], closed: bool, smooth: bool) -> Option<Mesh3D> {
        if segments.is_empty() || closed && segments.len() < 3 {
            return None;
        }
        let ProfileLayout { edges, caps } = self.layout(closed);
        let vertices_per_span = edges * 6;
        let segment_limit = (MAX_IMPORTED_VERTICES - caps * edges * 3) / vertices_per_span;
        let steps = if smooth {
            (segment_limit / segments.len()).clamp(1, SPLINE_STEPS)
        } else {
            1
        };
        let mut points = Vec::with_capacity(segments.len() * steps + 1);
        for segment in segments {
            points.extend((0..steps).map(|step| segment.point(step as f64 / steps as f64)));
        }
        points.push(segments.last()?.point(1.0));
        // Exact endpoints avoid opening the UV seam due to cubic roundoff.
        if closed {
            let first = *points.first()?;
            *points.last_mut()? = first;
        }
        points.dedup_by(|a, b| (*a - *b).norm_squared() < 1e-20);
        if points.len() < 2 || closed && points.len() < 4 {
            return None;
        }

        let frames = transport_frames(&points, self.up, closed)?;
        let mut vertices =
            Vec::with_capacity((frames.len() - 1) * vertices_per_span + caps * edges * 3);
        let mut ring = self.ring(&frames[0], edges);
        for frame in frames.iter().skip(1) {
            let next = self.ring(frame, edges);
            for edge in 0..edges {
                vertices.extend([
                    ring[edge],
                    ring[edge + 1],
                    next[edge],
                    ring[edge + 1],
                    next[edge + 1],
                    next[edge],
                ]);
            }
            ring = next;
        }
        if caps > 0 {
            self.cap(&mut vertices, &frames[0], edges, true);
            self.cap(&mut vertices, frames.last()?, edges, false);
        }
        Mesh3D::prepare_authored_mesh(MeshTopology::Triangles, vertices, Vec::new())
    }

    fn layout(self, closed: bool) -> ProfileLayout {
        match self.profile {
            Profile::Ribbon => ProfileLayout { edges: 1, caps: 0 },
            Profile::Tube { sides, capped } => ProfileLayout {
                edges: sides,
                caps: if capped && !closed { 2 } else { 0 },
            },
        }
    }

    fn ring(self, frame: &Frame, edges: usize) -> Vec<MeshVertex> {
        (0..=edges)
            .map(|side| {
                let v = side as f64 / edges as f64;
                let (radial, normal) = match self.profile {
                    Profile::Ribbon => (frame.right * (2.0 * v - 1.0) * frame.miter, frame.up),
                    Profile::Tube { .. } => {
                        let direction = radial(frame, side % edges, edges);
                        (direction, direction)
                    }
                };
                vertex(
                    frame.center + self.radius * radial,
                    normal,
                    [frame.progress, v],
                )
            })
            .collect()
    }

    fn cap(self, vertices: &mut Vec<MeshVertex>, frame: &Frame, edges: usize, start: bool) {
        let normal = if start { -frame.tangent } else { frame.tangent };
        let center = vertex(frame.center, normal, [0.5, 0.5]);
        let perimeter = |side| {
            let direction = radial(frame, side % edges, edges);
            vertex(
                frame.center + self.radius * direction,
                normal,
                [
                    0.5 + 0.5 * direction.dot(&frame.up),
                    0.5 + 0.5 * direction.dot(&frame.right),
                ],
            )
        };
        for side in 0..edges {
            let a = perimeter(side);
            let b = perimeter(side + 1);
            vertices.extend(if start {
                [center, b, a]
            } else {
                [center, a, b]
            });
        }
    }
}

struct ProfileLayout {
    edges: usize,
    caps: usize,
}

#[derive(Clone, Copy)]
struct Frame {
    center: Point,
    tangent: Point,
    up: Point,
    right: Point,
    miter: f64,
    progress: f64,
}

fn perpendicular(up: Point, tangent: Point) -> Option<Point> {
    (up - tangent * up.dot(&tangent))
        .try_normalize(1e-10)
        .or_else(|| {
            let axis = [Point::x(), Point::y(), Point::z()]
                .into_iter()
                .min_by(|a, b| a.dot(&tangent).abs().total_cmp(&b.dot(&tangent).abs()))?;
            (axis - tangent * axis.dot(&tangent)).try_normalize(1e-10)
        })
}

fn transport_frames(points: &[Point], initial_up: Point, closed: bool) -> Option<Vec<Frame>> {
    let last = points.len() - 1;
    let edges: Vec<_> = points.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let total = edges.iter().map(Point::norm).sum::<f64>();
    if !total.is_finite() || total <= 1e-9 {
        return None;
    }
    let direction = |index: usize| edges[index].try_normalize(1e-10);
    let mut frames = Vec::<Frame>::with_capacity(points.len());
    let mut distance = 0.0;
    for (index, center) in points.iter().enumerate() {
        let before = if index == 0 && closed {
            last - 1
        } else {
            index.saturating_sub(1)
        };
        let after = if index == last && closed {
            0
        } else {
            index.min(last - 1)
        };
        let incoming = direction(before)?;
        let outgoing = direction(after)?;
        let tangent = (incoming + outgoing)
            .try_normalize(1e-10)
            .unwrap_or(outgoing);
        let up = if let Some(previous) = frames.last() {
            let transported = UnitQuaternion::rotation_between(&previous.tangent, &tangent)
                .map_or(previous.up, |rotation| rotation * previous.up);
            perpendicular(transported, tangent)?
        } else {
            perpendicular(initial_up, tangent)?
        };
        let miter = 1.0 / tangent.dot(&incoming).abs().max(0.25);
        frames.push(Frame {
            center: *center,
            tangent,
            up,
            right: tangent.cross(&up),
            miter,
            progress: distance / total,
        });
        if let Some(edge) = edges.get(index) {
            distance += edge.norm();
        }
    }
    if closed {
        let first = frames[0];
        let end = frames[last];
        // Parallel transport around a loop can accumulate a roll. Spread
        // the inverse roll around the loop, then close the final UV ring.
        let angle = end
            .up
            .cross(&first.up)
            .dot(&first.tangent)
            .atan2(end.up.dot(&first.up));
        for frame in &mut frames[1..last] {
            let rotation = UnitQuaternion::from_axis_angle(
                &Unit::new_unchecked(frame.tangent),
                angle * frame.progress,
            );
            frame.up = rotation * frame.up;
            frame.right = frame.tangent.cross(&frame.up);
        }
        frames[last] = Frame {
            progress: 1.0,
            ..first
        };
    }
    Some(frames)
}

fn radial(frame: &Frame, side: usize, edges: usize) -> Point {
    let (sin, cos) = (std::f64::consts::TAU * side as f64 / edges as f64).sin_cos();
    frame.up * cos + frame.right * sin
}

fn vertex(position: Point, normal: Point, uv: [f64; 2]) -> MeshVertex {
    let uv = uv.map(|coordinate| coordinate as f32);
    MeshVertex {
        position: position.cast().into(),
        normal: normal.cast().into(),
        uv,
        uv1: uv,
        color: [1.0; 4],
    }
}
