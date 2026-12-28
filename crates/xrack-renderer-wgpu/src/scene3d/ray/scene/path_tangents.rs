//! Smooth the tangent frame of a static brushed surface without changing
//! the position stream or acceleration structure used by ray traversal.
use super::{SceneObject, V, cross, dot};
use std::collections::HashMap;
use std::ops::Range;
use xrack_runtime::scene3d::{Mesh3D, MeshIndexElements, MeshTexture, MeshVertex};

pub(super) fn rigid(o: &SceneObject) -> bool {
    o.skin_palette().is_none() && o.morph_weights().is_none() && o.mesh.model_blend().is_none()
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

fn normalized(a: V) -> Option<V> {
    let length = dot(a, a).sqrt();
    (length > 1e-12 && length.is_finite()).then(|| a.map(|x| x / length))
}

// Signed orientation in bit 31. Zero is reserved for the face fallback.
fn pack(axis: V, negative: bool) -> u32 {
    let Some(unit) = normalized(axis) else {
        return 0;
    };
    let [x, y, z] = unit.map(|v| ((v.clamp(-1., 1.) + 1.) * 511.5).round() as u32);
    x | (y << 10) | (z << 20) | (u32::from(negative) << 31)
}

fn coordinates(vertex: &MeshVertex, texture: Option<&MeshTexture>) -> [f32; 2] {
    let Some(tex) = texture else {
        return vertex.uv;
    };
    let [u, v] = if tex.uv_slot == 0 {
        vertex.uv
    } else {
        vertex.uv1
    };
    tex.transform.rows.map(|[a, b, _]| a * u + b * v)
}

fn gradients(tri: &[MeshVertex], texture: Option<&MeshTexture>) -> Option<(V, bool)> {
    let [a, b, c] = tri else {
        return None;
    };
    let [u, v] = coordinates(a, texture);
    let [s, t] = coordinates(b, texture);
    let [h, k] = coordinates(c, texture);
    let det = (s - u) * (k - v) - (t - v) * (h - u);
    if !det.is_finite() || det.abs() <= 1e-10 {
        return None;
    }
    let x = sub(b.position, a.position);
    let y = sub(c.position, a.position);
    let tangent = normalized(std::array::from_fn(|i| {
        (x[i] * (k - v) - y[i] * (t - v)) * det.signum()
    }))?;
    let reversed = dot(cross(x, y), a.normal) * det < 0.;
    Some((tangent, reversed))
}

fn authored_basis(texture: Option<&MeshTexture>) -> bool {
    texture.is_none_or(|tex| {
        let [[a, b, _], [c, d, _]] = tex.transform.rows;
        tex.uv_slot == 0 && a > 0. && d > 0. && b == 0. && c == 0.
    })
}

/// Keep split normals, UV seams and mirrored islands separate. Tangents
/// are stored once per triangle corner, in the original section order.
pub(super) fn prepare(
    mesh: &Mesh3D,
    range: Range<usize>,
    texture: Option<&MeshTexture>,
) -> Vec<u32> {
    let mut result = Vec::new();
    if authored_basis(texture)
        && let Some(source) = mesh.tangents().get(range.clone())
        && source.iter().all(|t| t[3] != 0)
    {
        return source
            .iter()
            .map(|&[x, y, z, w]| pack([x as f32, y as f32, z as f32], w < 0))
            .collect();
    }
    let Some(draw) = mesh.draw_indices() else {
        return result;
    };
    let Some(vertices) = mesh.vertices().get(range.clone()) else {
        return result;
    };
    // Original triangle order is already indexed by complete vertex attributes.
    // Split mirrored islands even when their boundary vertices share all UVs.
    let mut sums = HashMap::<u32, V>::new();
    result.resize(vertices.len(), u32::MAX);
    for (i, tri) in vertices.chunks_exact(3).enumerate() {
        let Some((axis, negative)) = gradients(tri, texture) else {
            continue;
        };
        for j in 0..3 {
            let index = range.start + 3 * i + j;
            let row = match &draw.elements {
                MeshIndexElements::U16(rows) => u32::from(rows[index]),
                MeshIndexElements::U32(rows) => rows[index],
            };
            let key = row | (u32::from(negative) << 31);
            let vertex = tri[j];
            let Some(normal) = normalized(vertex.normal) else {
                continue;
            };
            let projection = dot(normal, axis);
            let Some(tangent) = normalized(sub(axis, normal.map(|v| v * projection))) else {
                continue;
            };
            let u = sub(tri[(j + 1) % 3].position, vertex.position);
            let v = sub(tri[(j + 2) % 3].position, vertex.position);
            let area = cross(u, v);
            let weight = dot(area, area).sqrt().atan2(dot(u, v));
            let total = sums.entry(key).or_default();
            for n in 0..3 {
                total[n] += weight * tangent[n];
            }
            result[3 * i + j] = key;
        }
    }
    for value in &mut result {
        *value = sums
            .get(value)
            .map_or(0, |&axis| pack(axis, *value >> 31 != 0));
    }
    result
}

#[test]
fn shared_brush_corners_follow_the_sphere_and_preserve_orientation() {
    let sphere = Mesh3D::Sphere;
    let vertices = sphere.vertices();
    let frames = prepare(&sphere, 0..vertices.len(), None);
    assert_eq!(frames.len(), vertices.len());
    let mut seen = HashMap::new();
    let mut shared = 0;
    for (vertex, word) in vertices.iter().zip(frames) {
        let key = (
            vertex.position.map(f32::to_bits),
            vertex.uv.map(f32::to_bits),
        );
        if let Some(previous) = seen.insert(key, word) {
            assert_eq!(word, previous);
            shared += 1;
        }
        assert_ne!(word, 0);
        assert_eq!(word >> 31, 0);
        let t = [0, 10, 20].map(|bits| ((word >> bits) & 1023u32) as f32 / 511.5 - 1.);
        assert!(dot(vertex.normal, t).abs() < 0.003);
    }
    assert!(shared > 1000);
    let mut face = [vertices[4], vertices[5], vertices[6]];
    face[0].uv = [0., 0.];
    face[1].uv = [1., 0.];
    face[2].uv = [0., 1.];
    face[0].normal = [0., 0., 1.];
    face[0].position = [0., 0., 0.];
    face[1].position = [1., 0., 0.];
    face[2].position = [0., 1., 0.];
    assert_eq!(gradients(&face, None), Some(([1., 0., 0.], false)));
    face[1].uv = [-1., 0.];
    assert_eq!(gradients(&face, None), Some(([-1., 0., 0.], true)));
    face[1].uv = [0., 0.];
    assert_eq!(gradients(&face, None), None);
}
