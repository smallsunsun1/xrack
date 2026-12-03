//! Closed meshes from tessellated planar regions.

use std::collections::BTreeMap;

use lyon_tessellation::{
    FillOptions, FillRule, FillTessellator, VertexBuffers, geometry_builder::simple_builder,
    math::Point, path::PathEvent,
};

use super::primitives::{PrimitiveParts, vertex};

const MAX_VERTICES: usize = 180_000;

pub(in crate::scene3d) type FilledOutline = VertexBuffers<Point, u16>;

pub(in crate::scene3d) fn fill_outline(
    events: impl IntoIterator<Item = PathEvent>,
    rule: FillRule,
) -> Option<FilledOutline> {
    let mut filled = FilledOutline::new();
    FillTessellator::new()
        .tessellate(
            events,
            &FillOptions::default().with_fill_rule(rule),
            &mut simple_builder(&mut filled),
        )
        .ok()?;
    (!filled.indices.is_empty() && filled.indices.len() <= MAX_VERTICES).then_some(filled)
}

pub(super) fn extrude_fill(fill: &FilledOutline, scale: f32, depth: f32) -> Option<PrimitiveParts> {
    if fill.indices.is_empty() || fill.indices.len() > MAX_VERTICES {
        return None;
    }
    let bounds = fill.vertices.iter().fold(
        ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
        |(min, max), point| {
            (
                [min[0].min(point.x), min[1].min(point.y)],
                [max[0].max(point.x), max[1].max(point.y)],
            )
        },
    );
    let uv = |point: Point| {
        [
            (point.x - bounds.0[0]) / (bounds.1[0] - bounds.0[0]).max(1e-6),
            1.0 - (point.y - bounds.0[1]) / (bounds.1[1] - bounds.0[1]).max(1e-6),
        ]
    };
    let face = |index: u16, z, normal| {
        let p = fill.vertices[usize::from(index)];
        vertex([p.x * scale, p.y * scale, z], normal, uv(p))
    };
    let mut front = Vec::with_capacity(fill.indices.len());
    let mut back = Vec::new();
    let mut edges = BTreeMap::new();
    for &[a, b, c] in fill.indices.as_chunks::<3>().0 {
        let [a_pt, b_pt, c_pt] = [a, b, c].map(|index| fill.vertices[usize::from(index)]);
        let winding = (b_pt - a_pt).cross(c_pt - a_pt);
        if winding.abs() <= 1e-12 {
            continue;
        }
        let [a, b, c] = if winding > 0.0 { [a, b, c] } else { [a, c, b] };
        front.extend([a, b, c].map(|index| face(index, depth, [0.0, 0.0, 1.0])));
        if depth > 0.0 {
            back.extend([a, c, b].map(|index| face(index, 0.0, [0.0, 0.0, -1.0])));
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let key = (from.min(to), from.max(to));
                if edges.remove(&key).is_none() {
                    edges.insert(key, (from, to));
                }
            }
        }
    }
    if front.is_empty() || front.len() + back.len() + edges.len() * 6 > MAX_VERTICES {
        return None;
    }
    let mut parts = vec![("front", front)];
    if !back.is_empty() {
        parts.push(("back", back));
    }
    let mut sides = Vec::with_capacity(edges.len() * 6);
    for (a, b) in edges.into_values() {
        let p = fill.vertices[usize::from(a)];
        let q = fill.vertices[usize::from(b)];
        let d = q - p;
        let len = d.length();
        if len <= 1e-7 {
            continue;
        }
        let normal = [d.y / len, -d.x / len, 0.0];
        let axis = usize::from(d.y.abs() > d.x.abs());
        let side = |point: Point, z, v| {
            vertex(
                [point.x * scale, point.y * scale, z],
                normal,
                [uv(point)[axis], v],
            )
        };
        let [a0, b0, a1, b1] = [
            side(p, 0.0, 1.0),
            side(q, 0.0, 1.0),
            side(p, depth, 0.0),
            side(q, depth, 0.0),
        ];
        sides.extend([a0, b0, b1, a0, b1, a1]);
    }
    if !sides.is_empty() {
        parts.push(("side", sides));
    }
    Some(parts)
}
