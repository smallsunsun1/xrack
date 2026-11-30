//! Linear-light area filtering for prepared cubemaps.

use nalgebra::Vector4;
use xrack_runtime::scene3d::CubeTexture3D;

use super::{cube_direction, face_uv, ktx};

pub(super) fn generate(cube: &CubeTexture3D) -> Result<CubeTexture3D, String> {
    let side = cube.side() as usize;
    let mut result = cube.texels().to_vec();
    let mut last = 0;
    let mut width = side;
    while width > 1 {
        let size = width / 2;
        let mut level = downsample(&result[last..], width, size);
        stitch_edges(&mut level, size);
        last = result.len();
        for pixel in level {
            let alpha = pixel.w;
            let color = if alpha > 0.0 {
                pixel.xyz() / alpha
            } else {
                Default::default()
            };
            for channel in [color.x, color.y, color.z, alpha] {
                result.extend_from_slice(&ktx::encode_half(channel).to_le_bytes());
            }
        }
        width = size;
    }
    CubeTexture3D::new(cube.side(), cube.side().ilog2() + 1, result)
        .ok_or_else(|| "invalid generated cubemap mip chain".into())
}

// Compute exact overlaps in integer units so odd dimensions retain all texels.
fn footprint(target: usize, side: usize, size: usize) -> impl Iterator<Item = (usize, f32)> {
    let start = target * side;
    let end = start + side;
    (start / size..end.div_ceil(size)).map(move |index| {
        let coverage = end.min((index + 1) * size) - start.max(index * size);
        (index, coverage as f32 / side as f32)
    })
}

fn downsample(source: &[u8], side: usize, size: usize) -> Vec<Vector4<f32>> {
    let texels = source.as_chunks::<8>().0;
    let mut level = Vec::with_capacity(6 * size * size);
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let mut color = Vector4::zeros();
                for (row, v) in footprint(y, side, size) {
                    for (column, u) in footprint(x, side, size) {
                        let pixel = texels[(face * side + row) * side + column];
                        let [r, g, b, a] = std::array::from_fn(|index| {
                            ktx::decode_half(u16::from_le_bytes([
                                pixel[2 * index],
                                pixel[2 * index + 1],
                            ]))
                        });
                        color += Vector4::new(r * a, g * a, b * a, a) * (u * v);
                    }
                }
                level.push(color);
            }
        }
    }
    level
}

fn stitch_edges(level: &mut [Vector4<f32>], size: usize) {
    if size == 1 {
        let average: Vector4<f32> = level.iter().copied().sum::<Vector4<f32>>() / 6.0;
        level.fill(average);
        return;
    }
    let edge = |index| index == 0 || index + 1 == size;
    let coord = |index: usize| {
        if index == 0 {
            -1.0
        } else if index + 1 == size {
            1.0
        } else {
            (index as f32 + 0.5) * 2.0 / size as f32 - 1.0
        }
    };
    let index = |face, x, y| (face * size + y) * size + x;
    let neighbor = |face: usize, u, v| {
        let (face, [u, v]) = face_uv(cube_direction(face as u32, u, v));
        let texel = |value: f32| (((value + 1.0) * 0.5 * size as f32) as usize).min(size - 1);
        index(face as usize, texel(u), texel(v))
    };
    for face in 0..6 {
        for y in 0..size {
            // The row interior has no neighbors unless the row is itself an edge.
            let columns = if edge(y) { size } else { 2 };
            let columns = (0..columns).map(|x| if edge(y) { x } else { x * (size - 1) });
            for x in columns {
                let pixel = index(face, x, y);
                let u = coord(x);
                let v = coord(y);
                let mut group = [pixel; 3];
                let mut count = 1;
                // Move slightly outside each shared edge to select its adjacent face.
                if edge(x) {
                    group[count] = neighbor(face, u * 1.0001, v);
                    count += 1;
                }
                if edge(y) {
                    group[count] = neighbor(face, u, v * 1.0001);
                    count += 1;
                }
                let group = &group[..count];
                // Each edge pair or corner triple is processed once.
                if group.iter().any(|neighbor| *neighbor < pixel) {
                    continue;
                }
                let average = group
                    .iter()
                    .map(|&index| level[index])
                    .sum::<Vector4<f32>>()
                    / count as f32;
                for &index in group {
                    level[index] = average;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(side: u32, pixel: impl Fn(usize) -> [f32; 4]) -> CubeTexture3D {
        let texels = (0..6 * side as usize * side as usize)
            .flat_map(|index| {
                pixel(index)
                    .into_iter()
                    .flat_map(|value| ktx::encode_half(value).to_le_bytes())
            })
            .collect();
        CubeTexture3D::new(side, 1, texels).unwrap()
    }

    fn texel(bytes: &[u8], index: usize) -> [f32; 4] {
        std::array::from_fn(|channel| {
            let offset = index * 8 + channel * 2;
            ktx::decode_half(u16::from_le_bytes([bytes[offset], bytes[offset + 1]]))
        })
    }

    #[test]
    fn cubemap_mips_share_the_same_texels_at_face_corners_and_edges() {
        let base = cube(8, |index| {
            let radiance = (index / 64) as f32;
            [radiance, 0.0, 0.0, 1.0]
        });
        let filtered = generate(&base).unwrap();
        assert_eq!(filtered.levels(), 4);
        assert_eq!(filtered.mip_data().next().unwrap().1, base.texels());
        let (size, mip) = filtered.mip_data().nth(1).unwrap();
        assert_eq!(size, 4);
        let at = |face: usize, x: usize, y: usize| texel(mip, (face * 4 + y) * 4 + x);
        let corner = at(0, 0, 0); // +X, +Y, +Z corner
        assert_eq!(corner, [2.0, 0.0, 0.0, 1.0]);
        assert_eq!(corner, at(2, 3, 3));
        assert_eq!(corner, at(4, 3, 0));
        let edge = at(0, 0, 1);
        assert_eq!(edge, [2.0, 0.0, 0.0, 1.0]);
        assert_eq!(edge, at(4, 3, 1));
        assert_eq!(at(0, 1, 1), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn cubemap_mips_filter_transparency_without_discarding_odd_edges() {
        let base = cube(3, |index| match index {
            8 => [0.0, 0.0, 4.0, 1.0],
            _ => [1.0, 0.0, 0.0, 0.0],
        });
        let filtered = generate(&base).unwrap();
        let (size, mip) = filtered.mip_data().last().unwrap();
        assert_eq!(size, 1);
        for face in 0..6 {
            let [r, g, b, a] = texel(mip, face);
            assert_eq!([r, g, b], [0.0, 0.0, 4.0]);
            assert!((a - 1.0 / 54.0).abs() < 0.00003);
        }
    }
}
