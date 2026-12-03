//! The shared world-space half-spaces used by drawing and scene queries.

use nalgebra::Vector3;

use crate::{Color, Point3D, RecordList, Value, VecModel, Vector3D};

use super::{
    Ray3D, SceneGeometry, SceneModel, bounds::Bounds3D, hierarchy::SceneNodeAttachment,
    visibility::Plane,
};
use std::sync::Arc;

#[doc(hidden)]
pub const MAX_SECTION_PLANES: usize = 6;

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SectionPlanes {
    rows: [[f32; 4]; MAX_SECTION_PLANES],
    cap_colors: [Option<Color>; MAX_SECTION_PLANES],
    sources: [SectionSource; MAX_SECTION_PLANES],
    ranges: [[u16; 2]; MAX_SECTION_PLANES],
    count: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SectionSource {
    #[default]
    View,
    Record(u8),
    Node(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SpatialSectionPlane {
    pub(super) anchor: Arc<SceneNodeAttachment>,
    pub(super) row: u32,
    pub(super) layers: u64,
    pub(super) normal: Vector3D,
    pub(super) color: Option<Color>,
    pub(super) parent_scope: bool,
    pub(super) root_prefix: u16,
}

impl SpatialSectionPlane {
    fn world_equation(
        &self,
        part: &SceneModel,
        selection: Option<&SceneGeometry>,
        scope: u16,
    ) -> Option<[f32; 4]> {
        let frame = self
            .anchor
            .transform_for_view(Some(part), selection, scope)?;
        let normal = frame.inverse.transpose().cast::<f64>()
            * Vector3::new(self.normal.x, self.normal.y, self.normal.z);
        let [x, y, z] = <[f32; 3]>::from(frame.origin).map(f64::from);
        Some(equation(
            Point3D::new(x, y, z),
            Vector3D::new(normal.x, normal.y, normal.z),
        ))
    }
}

impl SectionPlanes {
    pub fn from_model<T: Clone + 'static>(
        model: &VecModel<T>,
        read: impl Fn(T) -> Option<(Point3D, Vector3D, Option<Color>)>,
    ) -> Self {
        let mut sections = Self::default();
        for row in 0..model.len().min(MAX_SECTION_PLANES) {
            if let Some((point, normal, color)) = model.row_at(row as i64).and_then(&read) {
                sections.push_with_source(
                    equation(point, normal),
                    color,
                    SectionSource::Record(row as u8),
                );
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
        self.push_with_source(row, None, SectionSource::View);
    }

    pub(super) fn push_with_source(
        &mut self,
        row: [f32; 4],
        color: Option<Color>,
        source: SectionSource,
    ) {
        self.push_scoped(row, color, source, [0, 0]);
    }

    fn push_scoped(
        &mut self,
        row: [f32; 4],
        color: Option<Color>,
        source: SectionSource,
        range: [u16; 2],
    ) {
        if row != [0.0; 4]
            && usize::from(self.count) < MAX_SECTION_PLANES
            && !self
                .active()
                .iter()
                .enumerate()
                .any(|(index, active)| *active == row && self.ranges[index] == range)
        {
            self.rows[usize::from(self.count)] = row;
            self.cap_colors[usize::from(self.count)] = color;
            self.sources[usize::from(self.count)] = source;
            self.ranges[usize::from(self.count)] = range;
            self.count += 1;
        }
    }

    pub(super) fn with_projection_clip(self, equation: [f32; 4]) -> Self {
        let mut sections = Self::default();
        // A projection clip always reserves the first slot and has no cap.
        sections.push_with_source(equation, Some(Color(0)), SectionSource::View);
        for (plane, row) in self.active().iter().enumerate() {
            sections.push_scoped(
                *row,
                self.cap_colors[plane],
                self.sources[plane],
                self.ranges[plane],
            );
        }
        sections
    }

    pub(super) fn cap_color(&self, plane: usize) -> Option<Color> {
        self.cap_colors.get(plane).copied().flatten()
    }

    pub(super) fn source(&self, plane: usize) -> SectionSource {
        self.sources[plane]
    }

    pub(super) fn extend_spatial(
        &mut self,
        model: &SceneModel,
        layers: u64,
        selection: Option<&SceneGeometry>,
    ) {
        model.visit_spatial_sections(0, 0, &mut |part, row, scope, planes| {
            for plane in planes {
                if usize::from(self.count) == MAX_SECTION_PLANES {
                    break;
                }
                if plane.layers & layers != 0
                    && let Some(equation) = plane.world_equation(part, selection, scope)
                {
                    let range = if plane.parent_scope {
                        let [first, last] = part.section_branch(plane.row).map(|rank| rank + scope);
                        let Some(first) = first
                            .checked_sub(plane.root_prefix)
                            .filter(|&rank| rank != 0)
                        else {
                            continue;
                        };
                        model.section_rank_range([first, last])
                    } else {
                        [0, 0]
                    };
                    self.push_scoped(
                        equation,
                        plane.color,
                        SectionSource::Node(row + plane.row),
                        range,
                    );
                }
            }
        });
    }

    pub(super) fn matches_rank(&self, index: usize, rank: u16) -> bool {
        let [first, last] = self.ranges[index];
        first == 0 || (first..=last).contains(&rank)
    }

    pub(super) fn indexed_for_rank(
        &self,
        rank: u16,
    ) -> impl Iterator<Item = (usize, [f32; 4])> + Clone + '_ {
        self.active()
            .iter()
            .copied()
            .enumerate()
            .filter(move |(index, _)| self.matches_rank(*index, rank))
    }

    #[doc(hidden)]
    pub fn for_rank(&self, rank: u16) -> Self {
        if !self.has_scoped_planes() {
            return *self;
        }
        let mut filtered = Self::default();
        for (index, row) in self.indexed_for_rank(rank) {
            filtered.push_with_source(row, self.cap_colors[index], self.sources[index]);
        }
        filtered
    }

    /// Retain the plane equations that can affect at least one caster.
    #[doc(hidden)]
    pub fn for_caster_ranks(&self, ranks: impl Iterator<Item = u16>) -> Self {
        if self.is_empty() {
            return Self::default();
        }
        let all = (1u8 << self.count) - 1;
        let mut mask = 0;
        for rank in ranks {
            for index in 0..self.active().len() {
                if self.matches_rank(index, rank) {
                    mask |= 1u8 << index;
                }
            }
            if mask == all {
                return *self;
            }
        }
        let mut filtered = Self::default();
        for (index, &row) in self.active().iter().enumerate() {
            if mask & (1u8 << index) != 0 {
                filtered.push_scoped(
                    row,
                    self.cap_colors[index],
                    self.sources[index],
                    self.ranges[index],
                );
            }
        }
        filtered
    }

    #[doc(hidden)]
    pub fn same_clip(&self, other: &Self) -> bool {
        self.active() == other.active() && self.ranges == other.ranges
    }

    #[doc(hidden)]
    pub fn excludes_object(&self, object: &super::SceneObject) -> bool {
        !self.is_empty() && self.excludes(object.world_bounds(), object.section_rank())
    }

    #[doc(hidden)]
    pub fn has_scoped_planes(&self) -> bool {
        self.ranges.iter().any(|range| range[0] != 0)
    }

    #[doc(hidden)]
    pub fn packed_ranges(&self) -> [u32; MAX_SECTION_PLANES] {
        self.ranges
            .map(|[first, last]| (u32::from(last) << 16) | u32::from(first))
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

    pub(super) fn contains(&self, position: Vector3<f64>, rank: u16) -> bool {
        self.indexed_for_rank(rank)
            .all(|(_, row)| signed(row, position) >= 0.0)
    }

    pub(super) fn excludes(&self, bounds: Bounds3D, rank: u16) -> bool {
        self.indexed_for_rank(rank)
            .any(|(_, row)| Plane::section(row).is_some_and(|plane| plane.excludes(bounds)))
    }

    pub(super) fn ray_interval(
        &self,
        ray: Ray3D,
        mut limits: [f32; 2],
        rank: u16,
    ) -> Option<[f32; 2]> {
        for (_, row) in self.indexed_for_rank(rank) {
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
