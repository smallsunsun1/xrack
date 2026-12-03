//! The shared world-space half-spaces used by drawing and scene queries.

use nalgebra::Vector3;

use crate::{Color, Point3D, RecordList, Value, VecModel, Vector3D};

use super::{Ray3D, bounds::Bounds3D, visibility::Plane};

#[doc(hidden)]
pub const MAX_SECTION_PLANES: usize = 6;

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SectionPlanes {
    rows: [[f32; 4]; MAX_SECTION_PLANES],
    cap_colors: [Option<Color>; MAX_SECTION_PLANES],
    count: u8,
}

impl SectionPlanes {
    pub fn from_model<T: Clone + 'static>(
        model: &VecModel<T>,
        read: impl Fn(T) -> Option<(Point3D, Vector3D, Option<Color>)>,
    ) -> Self {
        let mut sections = Self::default();
        for row in 0..model.len().min(MAX_SECTION_PLANES) {
            if let Some((point, normal, color)) = model.row_at(row as i64).and_then(&read) {
                sections.push_with_color(equation(point, normal), color);
            }
        }
        sections
    }

    pub fn from_records(model: &RecordList) -> Self {
        Self::from_model(model.model(), |row| {
            let Value::Point3D(point) = row.field("point")? else {
                return None;
            };
            let Value::Vector3D(normal) = row.field("normal")? else {
                return None;
            };
            let color = match row.field("cap-color") {
                Some(Value::Color(color)) => Some(*color),
                _ => None,
            };
            Some((*point, *normal, color))
        })
    }

    pub(super) fn push(&mut self, row: [f32; 4]) {
        self.push_with_color(row, None);
    }

    pub(super) fn push_with_color(&mut self, row: [f32; 4], color: Option<Color>) {
        if row != [0.0; 4]
            && usize::from(self.count) < MAX_SECTION_PLANES
            && !self.active().contains(&row)
        {
            self.rows[usize::from(self.count)] = row;
            self.cap_colors[usize::from(self.count)] = color;
            self.count += 1;
        }
    }

    pub(super) fn cap_color(&self, plane: usize) -> Option<Color> {
        self.cap_colors.get(plane).copied().flatten()
    }

    pub fn active(&self) -> &[[f32; 4]] {
        &self.rows[..usize::from(self.count)]
    }

    pub fn padded(&self) -> &[[f32; 4]; MAX_SECTION_PLANES] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub(super) fn contains(&self, position: Vector3<f64>) -> bool {
        self.active()
            .iter()
            .all(|&row| signed(row, position) >= 0.0)
    }

    pub(super) fn excludes(&self, bounds: Bounds3D) -> bool {
        self.active()
            .iter()
            .copied()
            .any(|row| Plane::section(row).is_some_and(|plane| plane.excludes(bounds)))
    }

    pub(super) fn ray_interval(&self, ray: Ray3D, mut limits: [f32; 2]) -> Option<[f32; 2]> {
        for &row in self.active() {
            let [a, b, c, _] = row.map(f64::from);
            let rate = Vector3::new(a, b, c).dot(&ray.direction.cast());
            let start = signed(row, ray.origin().cast());
            if rate > 0.0 {
                limits[0] = limits[0].max((-start / rate) as f32);
            } else if rate < 0.0 {
                limits[1] = limits[1].min((-start / rate) as f32);
            } else if start < 0.0 {
                return None;
            }
        }
        (limits[0] <= limits[1]).then_some(limits)
    }
}

pub(super) fn equation(point: Point3D, normal: Vector3D) -> [f32; 4] {
    let normal = Vector3::new(normal.x, normal.y, normal.z);
    let scale = normal.abs().max();
    if !scale.is_finite() || scale <= 0.0 {
        return [0.0; 4];
    }
    let normal = (normal / scale).normalize();
    let point = Vector3::new(point.x, point.y, point.z);
    let [x, y, z] = <[f64; 3]>::from(normal);
    let row = [x, y, z, -normal.dot(&point)].map(|value| value as f32);
    if row.into_iter().all(f32::is_finite) {
        row
    } else {
        [0.0; 4]
    }
}

pub(super) fn signed(row: [f32; 4], point: Vector3<f64>) -> f64 {
    let [a, b, c, d] = row.map(f64::from);
    a * point.x + b * point.y + c * point.z + d
}

#[derive(Clone, Copy, Default)]
pub(super) struct SectionVertex {
    pub position: Vector3<f64>,
    pub weights: Vector3<f64>,
}

pub(super) struct SectionPolygon {
    vertices: [SectionVertex; 3 + MAX_SECTION_PLANES],
    count: usize,
}

impl SectionPolygon {
    pub fn triangle(triangle: [Vector3<f64>; 3]) -> Self {
        let mut vertices = [SectionVertex::default(); 3 + MAX_SECTION_PLANES];
        for (i, position) in triangle.into_iter().enumerate() {
            vertices[i].position = position;
            vertices[i].weights[i] = 1.0;
        }
        Self { vertices, count: 3 }
    }

    pub fn vertices(&self) -> &[SectionVertex] {
        &self.vertices[..self.count]
    }

    pub fn clip(&mut self, row: [f32; 4]) {
        if self.count == 0 {
            return;
        }
        let mut next = [SectionVertex::default(); 3 + MAX_SECTION_PLANES];
        let mut count = 0;
        let mut previous = self.vertices[self.count - 1];
        let mut before = signed(row, previous.position);
        for &current in self.vertices() {
            let after = signed(row, current.position);
            if (before < 0.0 && after > 0.0) || (before > 0.0 && after < 0.0) {
                let t = before / (before - after);
                let Some(slot) = next.get_mut(count) else {
                    self.count = 0;
                    return;
                };
                *slot = SectionVertex {
                    position: previous.position + (current.position - previous.position) * t,
                    weights: previous.weights + (current.weights - previous.weights) * t,
                };
                count += 1;
            }
            if after >= 0.0 {
                let Some(slot) = next.get_mut(count) else {
                    self.count = 0;
                    return;
                };
                *slot = current;
                count += 1;
            }
            previous = current;
            before = after;
        }
        self.vertices = next;
        self.count = count;
    }
}
