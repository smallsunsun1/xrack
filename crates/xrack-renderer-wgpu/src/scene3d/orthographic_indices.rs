//! Retain smaller index streams for large, rigid orthographic instance draws.
use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc, sync::OnceLock};

use xrack_runtime::scene3d::{
    Mesh3D, MeshCullMode, MeshIndexElements, MeshTopology, SceneCamera, SceneObject,
};

use super::GpuPart;

pub(super) const MIN_INSTANCES: usize = 16;
const MIN_ELEMENTS: usize = 1536;
const DIRECTION_SCALE: f64 = 512.0;
const DIRECTION_MARGINS: [f64; 2] = [1.0 / 1024.0, 1.0 / 16.0];
// Round each coefficient up. This keeps the stream reusable across camera
// jitter without applying the largest rounding error to every edge axis.
const MARGIN_SCALE: f64 = 4096.0;
const MAX_MARGIN: f64 = 1. / 64.;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Margins {
    edges: [u8; 3],
    area: u8,
}

impl Margins {
    fn new(x: [f64; 3], y: [f64; 3], [ex, ey]: [f64; 2], magnitude: f64) -> Option<Self> {
        let quantize = |value: f64| {
            (value.is_finite() && value <= MAX_MARGIN).then(|| (value * MARGIN_SCALE).ceil() as u8)
        };
        let mut edges = [0; 3];
        for i in 0..3 {
            edges[i] = quantize(2. * (ex * y[i].abs() + ey * x[i].abs()) / magnitude)?;
        }
        let area = quantize((4. * ex * ey / magnitude).sqrt())?;
        Some(Self { edges, area })
    }

    fn union(self, other: Self) -> Self {
        Self {
            edges: std::array::from_fn(|i| self.edges[i].max(other.edges[i])),
            area: self.area.max(other.area),
        }
    }

    fn error(self, a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
        // Half the L1 perimeter along each coordinate equals its span.
        let spans = std::array::from_fn(|i| a[i].max(b[i]).max(c[i]) - a[i].min(b[i]).min(c[i]));
        dot3(spans, self.edges.map(f64::from)) / MARGIN_SCALE
            + (f64::from(self.area) / MARGIN_SCALE).powi(2)
    }
}

#[derive(Clone, Copy)]
pub(super) struct View {
    clip: [[f64; 4]; 3],
    pixel_margin: [f64; 2],
}

impl View {
    pub fn new(camera: &SceneCamera, size: [u32; 2]) -> Option<Self> {
        if !camera.is_orthographic() || camera.has_custom_projection() {
            return None;
        }
        let [x, y, z, w] = camera.clip_rows();
        (w == [0.0, 0.0, 0.0, 1.0] && !size.contains(&0)).then(|| Self {
            clip: [x, y, z].map(|row| row.map(f64::from)),
            // Additional margin for viewport conversion at rasterization.
            pixel_margin: size.map(|pixels| 2.0 / (256.0 * f64::from(pixels))),
        })
    }

    fn direction(
        self,
        group: &TransformGroup,
        bounds: Bounds,
        reverse_winding: bool,
    ) -> Option<Direction> {
        let model = group.basis.map(|row| row.map(f64::from));
        let translations = group.translations();
        let world_extent = std::array::from_fn(|i| {
            dot3(model[i].map(f64::abs), bounds.extent) + translations.extent[i]
        });
        let projection = self.clip.map(|row| {
            let direction = [row[0], row[1], row[2]];
            let column = |i: usize| dot3(direction, model.map(|axis| axis[i]));
            [
                column(0),
                column(1),
                column(2),
                dot3(direction, translations.center) + row[3],
            ]
        });
        // A translation box covers every instance with this linear transform.
        // Bound rounding through both shader transforms, then require the
        // entire batch inside the clip volume before changing the index list.
        let rounding = self
            .clip
            .map(|row| (abs_dot(row, world_extent) + 1.0) * 16.0 * f64::from(f32::EPSILON));
        for (axis, row) in projection.into_iter().enumerate() {
            let center = dot3([row[0], row[1], row[2]], bounds.center) + row[3];
            let [x, y, z, _] = self.clip[axis];
            let radius = dot3([row[0].abs(), row[1].abs(), row[2].abs()], bounds.radius)
                + dot3([x.abs(), y.abs(), z.abs()], translations.radius);
            let (origin, span) = if axis == 2 { (0.5, 0.5) } else { (0.0, 1.0) };
            if !((center - origin).abs() + radius + rounding[axis] < span) {
                return None;
            }
        }
        let x = [projection[0][0], projection[0][1], projection[0][2]];
        let y = [projection[1][0], projection[1][1], projection[1][2]];
        let normal = cross(x, y);
        let axes = normal.map(f64::abs);
        let axis = (0..3).max_by(|&a, &b| axes[a].total_cmp(&axes[b]))?;
        let magnitude = axes[axis];
        if !magnitude.is_finite() || magnitude == 0.0 {
            return None;
        }
        // Oblique views can also share an index stream. Normalize by the
        // dominant axis so rounding the two remaining components introduces
        // at most half a bin of error, covered by the narrowest cone.
        let (cone, direction) = match DIRECTION_MARGINS
            .iter()
            .position(|&margin| (0..3).all(|i| i == axis || axes[i] <= magnitude * margin))
        {
            Some(cone) => (cone, [0; 3]),
            None => (
                0,
                normal.map(|v| (v / normal[axis] * DIRECTION_SCALE).round() as i16),
            ),
        };
        let [ex, ey] = std::array::from_fn(|i| rounding[i] + self.pixel_margin[i]);
        // In the oriented double area, each vertex error multiplies the
        // opposite edge. Bound its linear contribution per local axis, then
        // sum over all three edges. The quadratic term is the double area
        // of three error points in a 2ex by 2ey box, at most 4ex*ey.
        let precision = Margins::new(x, y, [ex, ey], magnitude)?;
        Some(Direction {
            axis,
            direction,
            negative: (normal[axis] < 0.0) ^ reverse_winding,
            cone,
            precision,
        })
    }

    fn batch(
        self,
        objects: &[SceneObject],
        bounds: Bounds,
        reverse_winding: bool,
    ) -> Option<(Direction, bool)> {
        let (first, remaining) = objects.split_first()?;
        let mut group = TransformGroup::from_rows(first.transform_rows());
        let mut direction: Option<Direction> = None;
        let mut model_basis = true;
        let mut merge = |group: &TransformGroup| {
            let mut next = self.direction(group, bounds, reverse_winding)?;
            if let Some(current) = direction {
                if (current.axis, current.negative, current.direction)
                    != (next.axis, next.negative, next.direction)
                {
                    return None;
                }
                next.cone = next.cone.max(current.cone);
                next.precision = next.precision.union(current.precision);
            }
            direction = Some(next);
            model_basis &= group.uses_model_basis();
            Some(())
        };
        for object in remaining {
            let rows = object.transform_rows();
            let basis = rows.map(|[a, b, c, _]| [a, b, c]);
            if group.basis == basis {
                group.include(rows.map(|row| row[3]));
            } else {
                merge(&group)?;
                group = TransformGroup::from_rows(rows);
            }
        }
        merge(&group)?;
        Some((direction?, model_basis))
    }
}

struct TransformGroup {
    basis: [[f32; 3]; 3],
    min: [f32; 3],
    max: [f32; 3],
}

impl TransformGroup {
    fn from_rows(rows: [[f32; 4]; 3]) -> Self {
        let position = rows.map(|row| row[3]);
        Self {
            basis: rows.map(|[a, b, c, _]| [a, b, c]),
            min: position,
            max: position,
        }
    }

    fn include(&mut self, position: [f32; 3]) {
        for (i, value) in position.into_iter().enumerate() {
            self.min[i] = self.min[i].min(value);
            self.max[i] = self.max[i].max(value);
        }
    }

    fn translations(&self) -> Bounds {
        Bounds::from_extrema(self.min.map(f64::from), self.max.map(f64::from))
    }

    fn uses_model_basis(&self) -> bool {
        // Check both f32 fused products and the separate operations before
        // moving the exact cofactor basis out of the vertex shader.
        let [x, y, z] = std::array::from_fn(|i| self.basis.map(|row| row[i]));
        cross_is(y, z, x) && cross_is(z, x, y) && cross_is(x, y, z)
    }
}

fn cross_is(x: [f32; 3], y: [f32; 3], expected: [f32; 3]) -> bool {
    (0..3).all(|axis| {
        let a = (axis + 1) % 3;
        let b = (axis + 2) % 3;
        let first = x[a] * y[b];
        let second = x[b] * y[a];
        let wanted = expected[axis];
        first - second == wanted
            && x[a].mul_add(y[b], -second) == wanted
            && (-x[b]).mul_add(y[a], first) == wanted
    })
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn abs_dot([x, y, z, w]: [f64; 4], extent: [f64; 3]) -> f64 {
    dot3([x.abs(), y.abs(), z.abs()], extent) + w.abs()
}

fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    center: [f64; 3],
    radius: [f64; 3],
    extent: [f64; 3],
}

impl Bounds {
    pub(super) fn new(mesh: &Mesh3D) -> Self {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for vertex in mesh.vertices() {
            for (i, point) in vertex.position.map(f64::from).into_iter().enumerate() {
                min[i] = min[i].min(point);
                max[i] = max[i].max(point);
            }
        }
        Self::from_extrema(min, max)
    }

    pub(super) fn project_basis(
        self,
        basis: [[f32; 3]; 3],
        projection: [[f64; 4]; 2],
    ) -> BoundsProjection {
        let basis = basis.map(|row| row.map(f64::from));
        let world_center = basis.map(|row| dot3(row, self.center));
        let world_extent = basis.map(|row| dot3(row.map(f64::abs), self.extent));
        let center = projection.map(|[a, b, c, offset]| dot3([a, b, c], world_center) + offset);
        let radius = projection.map(|[a, b, c, _]| {
            let camera = [a, b, c];
            let combined: [f64; 3] = std::array::from_fn(|i| dot3(camera, basis.map(|row| row[i])));
            dot3(combined.map(f64::abs), self.radius)
        });
        BoundsProjection {
            projection,
            center,
            radius,
            world_extent,
        }
    }

    fn from_extrema(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            center: std::array::from_fn(|i| (min[i] + max[i]) * 0.5),
            radius: std::array::from_fn(|i| (max[i] - min[i]) * 0.5),
            extent: std::array::from_fn(|i| min[i].abs().max(max[i].abs())),
        }
    }
}

/// The part of a projected rectangle that stays fixed while instances
/// with the same linear transform change their translations.
pub(super) struct BoundsProjection {
    projection: [[f64; 4]; 2],
    center: [f64; 2],
    radius: [f64; 2],
    world_extent: [f64; 3],
}

impl BoundsProjection {
    pub(super) fn translated(&self, translation: [f32; 3]) -> [[f64; 2]; 2] {
        let translation = translation.map(f64::from);
        let world_extent = std::array::from_fn(|i| self.world_extent[i] + translation[i].abs());
        std::array::from_fn(|i| {
            let row = self.projection[i];
            let [a, b, c, _] = row;
            let center = self.center[i] + dot3([a, b, c], translation);
            let padding = abs_dot(row, world_extent) * (16.0 * f64::from(f32::EPSILON));
            let radius = self.radius[i] + padding;
            [center - radius, center + radius]
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Direction {
    axis: usize,
    negative: bool,
    direction: [i16; 3],
    cone: usize,
    precision: Margins,
}

impl Direction {
    fn back_face(self, [a, b, c]: [[f64; 3]; 3]) -> bool {
        let ab = std::array::from_fn(|i| b[i] - a[i]);
        let ac = std::array::from_fn(|i| c[i] - a[i]);
        let normal = cross(ab, ac);
        let mut facing = self.direction.map(|v| f64::from(v) / DIRECTION_SCALE);
        facing[self.axis] = 1.0;
        let area = dot3(facing, normal);
        let directed = if self.negative { -area } else { area };
        let side = (0..3)
            .filter(|&i| i != self.axis)
            .map(|i| normal[i].abs())
            .sum::<f64>();
        directed < -(DIRECTION_MARGINS[self.cone] * side + self.precision.error(a, b, c))
    }
}

#[derive(PartialEq)]
pub(super) struct Indices {
    pub buffer: wgpu::Buffer,
    pub parts: Box<[Range<u32>]>,
}

type CachedIndices = (Direction, Option<Rc<Indices>>);

#[derive(Default)]
pub(super) struct Cache {
    bounds: OnceLock<Bounds>,
    entries: RefCell<VecDeque<CachedIndices>>,
}

impl Cache {
    // Avoid compacting a fully visible rigid batch into an indirect draw:
    // the direct path can reuse the smaller camera-facing index stream.
    pub(super) fn covers_batch(&self, view: View, objects: &[SceneObject]) -> bool {
        let Some(first) = objects.first() else {
            return false;
        };
        let mesh = &first.mesh;
        if !matches!(mesh, Mesh3D::Imported(_))
            || mesh.vertices().len() < MIN_ELEMENTS
            || !mesh
                .draw_indices()
                .is_some_and(|i| matches!(i.elements, MeshIndexElements::U16(_)))
            || mesh.influences().is_some()
            || mesh.morph_geometry().is_some()
            || !super::bundle_mesh_compatible(mesh)
        {
            return false;
        }
        let mut group = TransformGroup::from_rows(first.transform_rows());
        for object in &objects[1..] {
            let rows = object.transform_rows();
            if group.basis != rows.map(|[x, y, z, _]| [x, y, z]) {
                return false;
            }
            group.include(rows.map(|r| r[3]));
        }
        let bounds = *self.bounds.get_or_init(|| Bounds::new(mesh));
        view.direction(&group, bounds, false).is_some()
    }

    pub fn select(
        &self,
        device: &wgpu::Device,
        view: View,
        (mesh, parts, objects): (&Mesh3D, &[GpuPart], &[SceneObject]),
        reverse_winding: bool,
    ) -> Option<(Rc<Indices>, u64, bool)> {
        if mesh.influences().is_some()
            || mesh.morph_geometry().is_some()
            || parts
                .iter()
                .any(|part| part.surface.topology != MeshTopology::Triangles)
        {
            return None;
        }
        if !parts.iter().any(|part| {
            part.visible
                && !part.surface.blend
                && !part.surface.transmission
                && part.surface.cull == MeshCullMode::Back
        }) {
            return None;
        }
        let index = mesh.draw_indices()?;
        let MeshIndexElements::U16(elements) = &index.elements else {
            return None;
        };
        if elements.len() < MIN_ELEMENTS {
            return None;
        }
        let bounds = *self.bounds.get_or_init(|| Bounds::new(mesh));
        let (facing, model_basis) = view.batch(objects, bounds, reverse_winding)?;
        let mut entries = self.entries.borrow_mut();
        if let Some((_, cached)) = entries.iter().find(|(key, _)| *key == facing) {
            return cached.clone().map(|indices| (indices, 0, model_basis));
        }
        let prepared = prepare(
            device,
            (mesh, parts),
            index.rows.as_ref(),
            elements.as_ref(),
            facing,
        )
        .map(Rc::new);
        entries.truncate(2);
        entries.push_front((facing, prepared.clone()));
        prepared.map(|indices| {
            let size = indices.buffer.size();
            (indices, size, model_basis)
        })
    }
}

fn prepare(
    device: &wgpu::Device,
    (mesh, mesh_parts): (&Mesh3D, &[GpuPart]),
    source_rows: &[u32],
    elements: &[u16],
    facing: Direction,
) -> Option<Indices> {
    let mut filtered = Vec::with_capacity(elements.len());
    let mut parts = Vec::with_capacity(mesh_parts.len());
    let mut removed = 0;
    for part in mesh_parts {
        let source = elements.get(part.vertices.start as usize..part.vertices.end as usize)?;
        let start = filtered.len() as u32;
        if part.visible && !part.surface.blend && !part.surface.transmission {
            if part.surface.cull == MeshCullMode::Back {
                for triangle in source.chunks_exact(3) {
                    let position = |index: u16| {
                        mesh.vertices()[source_rows[usize::from(index)] as usize]
                            .position
                            .map(f64::from)
                    };
                    if facing.back_face([
                        position(triangle[0]),
                        position(triangle[1]),
                        position(triangle[2]),
                    ]) {
                        removed += 3;
                    } else {
                        filtered.extend_from_slice(triangle);
                    }
                }
            } else {
                filtered.extend_from_slice(source);
            }
        }
        parts.push(start..filtered.len() as u32);
    }
    if removed < elements.len() / 10 || filtered.is_empty() {
        return None;
    }
    let bytes: Vec<_> = filtered.into_iter().flat_map(u16::to_ne_bytes).collect();
    Some(Indices {
        buffer: super::buffer(
            device,
            "XRack orthographic mesh indices",
            &bytes,
            wgpu::BufferUsages::INDEX,
        ),
        parts: parts.into_boxed_slice(),
    })
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Direction, Margins, TransformGroup, View};

    #[test]
    fn merged_projection_bounds_are_conservative_on_each_axis() {
        let a = Margins::new([1., 0., 0.], [0., 1., 0.], [0.00041, 0.001], 1.).unwrap();
        let b = Margins::new([0., 0., 1.], [1., 0., 0.], [0.00016, 0.002], 1.).unwrap();
        let merged = a.union(b);
        assert_eq!(merged.edges, [9, 4, 17]);
        assert_eq!(merged.area, a.area.max(b.area));
        assert!(Margins::new([1., 0., 0.], [0., 1., 0.], [0.1, 0.1], 1.).is_none());
        assert!(a.error([0.; 3], [0., 0., 10.], [0., 1., 0.]) < 0.001);
    }

    #[test]
    fn oblique_batches_require_a_common_direction_and_full_clip_coverage() {
        let view = View {
            clip: [[0.5, 0., 0., 0.], [0., 0.4, -0.2, 0.], [0., 0.1, 0.2, 0.5]],
            pixel_margin: [1e-5; 2],
        };
        let bounds = Bounds::from_extrema([-0.5; 3], [0.5; 3]);
        let mut group =
            TransformGroup::from_rows([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]]);
        let facing = view.direction(&group, bounds, false).unwrap();
        // An XZ face is edge-on along Z but not from this oblique view.
        let back = [[0., 0., 0.], [0.5, 0., 0.], [0., 0., 0.5]];
        assert!(facing.back_face(back));
        assert!(
            !view
                .direction(&group, bounds, true)
                .unwrap()
                .back_face(back)
        );
        let silhouette = [[0., 0., 0.], [0.5, 0., 0.], [0., 0.25, 0.5]];
        assert!(!facing.back_face(silhouette));
        group.include([1.5, 0., 0.]);
        assert!(view.direction(&group, bounds, false).is_none());
    }

    #[test]
    fn direction_keeps_silhouettes_and_small_triangles() {
        let facing = Direction {
            axis: 2,
            negative: false,
            direction: [0; 3],
            cone: 1,
            precision: Margins {
                edges: [12; 3],
                area: 12,
            },
        };
        let back = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
        assert!(facing.back_face(back));
        assert!(
            !Direction {
                negative: true,
                ..facing
            }
            .back_face(back)
        );
        let nearly_edge_on = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.01, 0.0, 1.0]];
        assert!(!facing.back_face(nearly_edge_on));
        assert!(!facing.back_face(back.map(|p| p.map(|value| value * 0.001))));
    }
}
