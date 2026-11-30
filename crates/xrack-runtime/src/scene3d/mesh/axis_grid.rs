//! Local grid planes and colored coordinate axes.

use super::primitives::{PrimitiveParts, vertex};
use crate::{
    Color,
    scene3d::{MeshVertex, lighting::linear_color},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AxisGrid {
    pub radius: f32,
    pub planes: [bool; 3],
    pub axes: bool,
}

impl AxisGrid {
    pub(super) fn vertices(self, segments: usize) -> PrimitiveParts {
        let mut grid = Vec::new();
        let mut center_lines = [false; 3];
        let segments = segments as i32;
        for ([u, v], enabled) in [[0, 1], [0, 2], [1, 2]].into_iter().zip(self.planes) {
            if !enabled {
                continue;
            }
            center_lines[u] = true;
            center_lines[v] = true;
            for step in (-segments..=segments).filter(|&step| step != 0) {
                let mut offset = [0.0; 3];
                offset[u] = self.radius * (step as f32 / segments as f32);
                grid.extend(line(v, self.radius, offset, [1.0; 4]));
                offset[v] = offset[u];
                offset[u] = 0.0;
                grid.extend(line(u, self.radius, offset, [1.0; 4]));
            }
        }

        let mut axes = Vec::new();
        for (axis, color) in [Color(0xf05d60ff), Color(0x5bc879ff), Color(0x5d9cf0ff)]
            .into_iter()
            .enumerate()
        {
            if self.axes {
                let [r, g, b] = linear_color(color);
                axes.extend(line(axis, self.radius, [0.0; 3], [r, g, b, 1.0]));
            } else if center_lines[axis] {
                grid.extend(line(axis, self.radius, [0.0; 3], [1.0; 4]));
            }
        }

        [("grid", grid), ("axes", axes)]
            .into_iter()
            .filter(|(_, vertices)| !vertices.is_empty())
            .collect()
    }
}

fn line(axis: usize, radius: f32, mut point: [f32; 3], color: [f32; 4]) -> [MeshVertex; 2] {
    [-radius, radius].map(|position| {
        point[axis] = position;
        MeshVertex {
            color,
            ..vertex(point, [0.0, 1.0, 0.0], [f32::from(position > 0.0), 0.0])
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_axes_are_emitted_once_for_intersecting_planes() {
        let grid = AxisGrid {
            radius: 2.0,
            planes: [true; 3],
            axes: false,
        };
        let parts = grid.vertices(1);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].0, "grid");
        assert_eq!(parts[0].1.len(), 2 * (3 * 4 + 3));
        let parts = AxisGrid { axes: true, ..grid }.vertices(1);
        assert_eq!(parts[0].1.len(), 2 * 3 * 4);
        assert_eq!(parts[1].0, "axes");
        assert_eq!(parts[1].1.len(), 6);
        for (axis, pair) in parts[1].1.chunks_exact(2).enumerate() {
            let [start, end] = [pair[0].position, pair[1].position];
            assert_eq!(start[axis], -2.0);
            assert_eq!(end[axis], 2.0);
            assert!(pair[0].color[axis] > 0.5);
        }
    }
}
