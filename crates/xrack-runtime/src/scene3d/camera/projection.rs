//! Build clip transforms and map between world points, viewport coordinates, and rays.

use super::*;

impl CameraViewportMapping {
    pub(crate) fn new(camera: SceneCamera, viewport: [f64; 2]) -> Option<Self> {
        let rows = camera
            .custom_view_clip_rows()
            .unwrap_or_else(|| camera.standard_view_clip_rows());
        let clip = Matrix4::from_row_slice(rows.as_flattened()).cast::<f64>();
        let inverse_clip = clip.try_inverse()?;
        let view_from_world = Matrix3::from_columns(&[camera.right, camera.up, camera.forward])
            .transpose()
            .cast::<f64>();
        Some(Self {
            eye: camera.eye.cast(),
            world_from_view: view_from_world.try_inverse()?,
            view_from_world,
            clip,
            inverse_clip,
            content: camera.content_rect(),
            viewport,
            near_depth: if camera.reverse_depth() { 1.0 } else { 0.0 },
        })
    }

    pub(crate) fn map_to_viewport(&self, world: Point3D) -> Option<Point3D> {
        let local = self.view_from_world * (Vector3::new(world.x, world.y, world.z) - self.eye);
        let clip = self.clip * local.push(1.0);
        let ndc = homogeneous_point(clip)?;
        let (near, direction) = self.view_line(ndc.x, ndc.y)?;
        let [left, top, width, height] = self.content;
        let x = (left + (0.5 + 0.5 * ndc.x) * width) / self.viewport[0];
        let y = (top + (0.5 - 0.5 * ndc.y) * height) / self.viewport[1];
        let distance = (self.world_from_view * (local - near)).dot(&direction);
        [x, y, distance]
            .into_iter()
            .all(f64::is_finite)
            .then_some(Point3D::new(x, y, distance))
    }

    pub(crate) fn map_from_viewport(&self, point: Point3D) -> Option<Point3D> {
        let [left, top, width, height] = self.content;
        let x = 2.0 * (point.x * self.viewport[0] - left) / width - 1.0;
        let y = 1.0 - 2.0 * (point.y * self.viewport[1] - top) / height;
        let (near, direction) = self.view_line(x, y)?;
        let world = self.eye + self.world_from_view * near + direction * point.z;
        world
            .iter()
            .all(|value| value.is_finite())
            .then_some(Point3D::new(world.x, world.y, world.z))
    }

    /// Use the middle depth as the second point, since the far
    /// plane can be at infinity.
    fn view_line(&self, x: f64, y: f64) -> Option<(Vector3<f64>, Vector3<f64>)> {
        let near = homogeneous_point(self.inverse_clip * Vector4::new(x, y, self.near_depth, 1.0))?;
        let middle = homogeneous_point(self.inverse_clip * Vector4::new(x, y, 0.5, 1.0))?;
        let direction = (self.world_from_view * (middle - near)).try_normalize(0.0)?;
        direction
            .iter()
            .all(|value| value.is_finite())
            .then_some((near, direction))
    }
}

fn homogeneous_point(point: Vector4<f64>) -> Option<Vector3<f64>> {
    if point.w == 0.0 || !point.iter().all(|value| value.is_finite()) {
        return None;
    }
    let result = point.xyz() / point.w;
    result
        .iter()
        .all(|value| value.is_finite())
        .then_some(result)
}

impl LodProjection {
    /// Conservative size of the authored reference geometry in logical pixels.
    pub(crate) fn size(&self, bounds: Bounds3D) -> f64 {
        if !bounds.is_finite() {
            return f64::INFINITY;
        }
        let radius = || {
            Vector3::from(std::array::from_fn(|axis| {
                (f64::from(bounds.max[axis]) - f64::from(bounds.min[axis])) * 0.5
            }))
            .norm()
        };
        match self {
            Self::Orthographic(scale) => scale * radius(),
            Self::Perspective {
                eye,
                forward,
                near,
                vertical_scale,
                lateral,
            } => {
                let center = Vector3::from(std::array::from_fn(|axis| {
                    f32::midpoint(bounds.min[axis], bounds.max[axis])
                }));
                let delta = center - eye;
                let depth = f64::from(forward.dot(&delta));
                let radius = radius();
                let nearest = depth - radius;
                if nearest <= f64::from(*near) {
                    return f64::INFINITY;
                }
                if let Some([right, up]) = lateral {
                    // Depth variation widens a sphere's lateral screen extent.
                    let extent = |(axis, scale): &(Vector3<f32>, f64)| {
                        let slope = f64::from(axis.dot(&delta)) / depth;
                        scale * slope.hypot(1.0)
                    };
                    return extent(right).max(extent(up)) * (radius / nearest);
                }
                vertical_scale * radius / nearest
            }
            Self::Matrix { rows, viewport } => {
                let mut minimum = [f64::INFINITY; 2];
                let mut maximum = [f64::NEG_INFINITY; 2];
                for index in 0..8 {
                    let [x, y, z] = std::array::from_fn(|axis| {
                        if index & (1 << axis) == 0 {
                            bounds.min[axis]
                        } else {
                            bounds.max[axis]
                        }
                    });
                    let [x, y, w] = rows.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                    if w <= 0.0 || ![x, y, w].into_iter().all(f32::is_finite) {
                        return f64::INFINITY;
                    }
                    let ndc = [x, y].map(|value| f64::from(value) / f64::from(w));
                    for axis in 0..2 {
                        minimum[axis] = minimum[axis].min(ndc[axis]);
                        maximum[axis] = maximum[axis].max(ndc[axis]);
                    }
                }
                let extent = |axis: usize| (maximum[axis] - minimum[axis]) * viewport[axis] * 0.5;
                extent(0).max(extent(1))
            }
        }
    }
}

impl SceneCamera {
    /// Compare the world-space frustum independently of the viewport's logical size.
    #[doc(hidden)]
    pub fn same_frustum(&self, other: &Self) -> bool {
        self.eye == other.eye
            && self.right == other.right
            && self.up == other.up
            && self.forward == other.forward
            && self.lens == other.lens
            && self.settings.with_frustum_culling(None) == other.settings.with_frustum_culling(None)
            && self.clip_offset == other.clip_offset
            && self.clip_viewport == other.clip_viewport
            && self.reflected_view == other.reflected_view
            && self.sections.same_clip(&other.sections)
    }

    /// Whether to reject off-frustum draw submissions for this camera and viewport.
    #[doc(hidden)]
    pub fn frustum_culling(&self, viewport: &Node) -> bool {
        self.settings
            .frustum_culling
            .unwrap_or_else(|| viewport.boolean("frustum-culling", true))
    }

    /// Offset a raster sample in NDC, leaving the camera pose and depth range intact.
    #[doc(hidden)]
    pub fn with_clip_offset(mut self, offset: [f32; 2]) -> Self {
        self.clip_offset = offset;
        self
    }

    /// Map the projection into a normalized framebuffer rectangle without changing depth.
    #[doc(hidden)]
    pub fn with_clip_viewport(mut self, bounds: [f32; 4]) -> Self {
        self.clip_viewport = Some(bounds);
        self
    }

    /// Rows of the homogeneous world-to-clip transform (wgpu depth 0..1).
    pub fn clip_rows(&self) -> [[f32; 4]; 4] {
        if let Some(rows) = self.custom_view_clip_rows() {
            return rows.map(|[x, y, depth, offset]| {
                self.row(self.right * x + self.up * y + self.forward * depth, offset)
            });
        }
        self.standard_view_clip_rows().map(|[x, y, depth, offset]| {
            self.row(self.forward * depth + self.right * x + self.up * y, offset)
        })
    }

    /// Matrices for fullscreen effects. View space uses -Z as the forward axis.
    #[doc(hidden)]
    pub fn effect_matrix_rows(&self) -> Option<[[[f32; 4]; 4]; 3]> {
        let view = [
            self.row(self.right, 0.0),
            self.row(self.up, 0.0),
            self.row(-self.forward, 0.0),
            [0.0, 0.0, 0.0, 1.0],
        ];
        let projection = self
            .custom_view_clip_rows()
            .unwrap_or_else(|| self.standard_view_clip_rows())
            .map(|[x, y, depth, offset]| [x, y, -depth, offset]);
        Some([view, projection, inverse_rows(projection)?])
    }

    fn standard_view_clip_rows(&self) -> [[f32; 4]; 4] {
        let [near, far] = [self.settings.near, self.settings.far];
        let orthographic = self.is_orthographic();
        let (depth_scale, w) = if orthographic {
            ((far - near).recip(), [0.0, 0.0, 0.0, 1.0])
        } else if far.is_infinite() {
            (1.0, [0.0, 0.0, 1.0, 0.0])
        } else {
            (far / (far - near), [0.0, 0.0, 1.0, 0.0])
        };
        let [sx, sy, dx, dy] = self.clip_lens();
        // Form the reversed coefficients directly. Subtracting the *evaluated*
        // forward depth from W would discard the distant depth distinctions.
        let reversed = self.reverse_depth();
        let (forward_scale, depth_offset) = if reversed {
            let (near, far) = (f64::from(near), f64::from(far));
            if orthographic {
                (-depth_scale, (far / (far - near)) as f32)
            } else if far.is_infinite() {
                (0.0, near as f32)
            } else {
                (
                    (-near / (far - near)) as f32,
                    (near * far / (far - near)) as f32,
                )
            }
        } else {
            (depth_scale, -near * depth_scale)
        };
        let lateral_scale = if reversed { -depth_scale } else { depth_scale };
        let [x, y] = self.settings.depth_tilt;
        let depth = [
            x * lateral_scale,
            y * lateral_scale,
            forward_scale,
            depth_offset,
        ];
        if orthographic {
            [[sx, 0.0, 0.0, dx], [0.0, sy, 0.0, dy], depth, w]
        } else {
            [[sx, 0.0, dx, 0.0], [0.0, sy, dy, 0.0], depth, w]
        }
    }

    /// Clip-to-world transform for a reversed Z input, even when rasterizing
    /// with forward depth. Convert the clip equations before inversion. The
    /// shader can then use 1 - z without cancelling two large terms of the
    /// inverse matrix at distant surfaces. X/Y lens jitter is preserved.
    #[doc(hidden)]
    pub fn inverse_reversed_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        let mut rows = self.clip_rows();
        if !self.reverse_depth() {
            rows[2] = std::array::from_fn(|i| rows[3][i] - rows[2][i]);
        }
        inverse_rows(rows)
    }

    /// Rows of the clip-to-world transform for reconstruction from depth.
    #[doc(hidden)]
    pub fn inverse_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        if self.has_custom_projection() {
            return inverse_rows(self.clip_rows());
        }
        let inverse = Matrix4::from_row_slice(self.clip_rows().as_flattened()).try_inverse()?;
        inverse
            .iter()
            .all(|value| value.is_finite())
            .then(|| std::array::from_fn(|row| std::array::from_fn(|col| inverse[(row, col)])))
    }

    #[doc(hidden)]
    pub const fn has_custom_projection(&self) -> bool {
        matches!(self.settings.projection, Projection::Custom { .. })
    }

    #[doc(hidden)]
    pub const fn reverse_depth(&self) -> bool {
        self.settings.reverse_depth
    }

    #[doc(hidden)]
    pub const fn depth_clear(&self) -> f32 {
        if self.reverse_depth() { 0.0 } else { 1.0 }
    }

    #[doc(hidden)]
    pub const fn reverses_winding(&self) -> bool {
        self.reflected_view
            ^ matches!(
                self.settings.projection,
                Projection::Custom {
                    reverses_winding: true,
                    ..
                }
            )
    }

    /// Camera-space rows, in right/up/positive-depth coordinates.
    #[doc(hidden)]
    pub fn custom_view_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        let Projection::Custom {
            mut rows,
            reverse_row,
            ..
        } = self.settings.projection
        else {
            return None;
        };
        if self.reverse_depth() {
            rows[2] = reverse_row;
        }
        let [width, height, x, y] =
            self.clip_viewport
                .map_or([1.0, 1.0, 0.0, 0.0], |[left, top, right, bottom]| {
                    [
                        right - left,
                        bottom - top,
                        left + right - 1.0,
                        1.0 - top - bottom,
                    ]
                });
        let [dx, dy] = self.clip_offset;
        rows[0] = std::array::from_fn(|i| width * rows[0][i] + (x + dx * width) * rows[3][i]);
        rows[1] = std::array::from_fn(|i| height * rows[1][i] + (y + dy * height) * rows[3][i]);
        Some(rows)
    }

    #[doc(hidden)]
    pub fn custom_inverse_view_clip_rows(&self) -> Option<[[f32; 4]; 4]> {
        inverse_rows(self.custom_view_clip_rows()?)
    }

    /// Projection center in camera space, or a forward direction when w is zero.
    #[doc(hidden)]
    pub const fn custom_viewer(&self) -> Option<[f32; 4]> {
        match self.settings.projection {
            Projection::Custom { viewer, .. } => Some(viewer),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn custom_world_viewer(&self) -> Option<[f32; 4]> {
        let [x, y, z, kind] = self.custom_viewer()?;
        let mut viewer = self.world_vector(Vector3::new(x, y, z));
        if kind != 0.0 {
            viewer += self.eye;
        }
        Some([viewer.x, viewer.y, viewer.z, kind])
    }

    #[doc(hidden)]
    pub fn lateral_axes(&self) -> [[f32; 3]; 2] {
        [self.right.into(), self.up.into()]
    }

    pub(super) fn world_vector(&self, point: Vector3<f32>) -> Vector3<f32> {
        self.right * point.x + self.up * point.y + self.forward * point.z
    }

    fn custom_view_point(&self, ndc: [f32; 2], depth: f32) -> Option<Vector3<f32>> {
        let rows = self.custom_view_clip_rows()?.map(|row| row.map(f64::from));
        // At a fixed positive depth, x/w and y/w give two linear equations
        // for the lateral position. No inverse is needed on the picking path.
        let [px, py] = ndc.map(f64::from);
        let z = f64::from(depth);
        let [a, b, c, d] = std::array::from_fn(|i| rows[0][i] - px * rows[3][i]);
        let [e, f, g, h] = std::array::from_fn(|i| rows[1][i] - py * rows[3][i]);
        let det = a * f - b * e;
        let (r, s) = (-(c * z + d), -(g * z + h));
        let x = ((r * f - b * s) / det) as f32;
        let y = ((a * s - r * e) / det) as f32;
        (x.is_finite() && y.is_finite()).then(|| Vector3::new(x, y, depth))
    }

    /// The lateral clip scales and NDC offsets before the depth divide.
    #[doc(hidden)]
    pub fn clip_lens(&self) -> [f32; 4] {
        let [sx, sy, dx, dy] = self.lens;
        let (dx, dy) = (dx + self.clip_offset[0], dy + self.clip_offset[1]);
        if let Some([left, top, right, bottom]) = self.clip_viewport {
            let width = right - left;
            let height = bottom - top;
            [
                sx * width,
                sy * height,
                dx * width + left + right - 1.0,
                dy * height + 1.0 - top - bottom,
            ]
        } else {
            [sx, sy, dx, dy]
        }
    }

    pub(super) fn row(&self, axis: Vector3<f32>, offset: f32) -> [f32; 4] {
        [axis.x, axis.y, axis.z, offset - axis.dot(&self.eye)]
    }

    pub fn clip_position(&self, [x, y, z]: [f32; 3]) -> [f32; 4] {
        self.clip_rows()
            .map(|[a, b, c, offset]| a * x + b * y + c * z + offset)
    }

    pub fn view_depth(&self, point: [f32; 3]) -> f32 {
        self.forward.dot(&(Vector3::from(point) - self.eye))
    }

    pub fn depth_row(&self) -> [f32; 4] {
        self.row(self.forward, 0.0)
    }

    /// The centred active picture in viewport coordinates, without letterbox bars.
    pub fn content_rect(&self) -> [f64; 4] {
        self.content
    }

    pub(in crate::scene3d) fn panel_viewport_rect(&self) -> [f64; 4] {
        let [x, y, width, height] = self.content;
        self.clip_viewport.map_or(self.content, |clip| {
            let [left, top, right, bottom] = clip.map(f64::from);
            [
                x + width * left,
                y + height * top,
                width * (right - left),
                height * (bottom - top),
            ]
        })
    }

    pub const fn depth_limits(&self) -> [f32; 2] {
        self.depth_range
    }

    #[doc(hidden)]
    pub fn has_oblique_depth(&self) -> bool {
        self.settings.depth_tilt != [0.0; 2]
    }

    /// Reference depths on the optical axis and camera-local depth slopes.
    #[doc(hidden)]
    pub const fn depth_projection(&self) -> [f32; 4] {
        let [x, y] = self.settings.depth_tilt;
        [self.settings.near, self.settings.far, x, y]
    }

    pub const fn is_orthographic(&self) -> bool {
        self.settings.projection.is_orthographic()
    }

    #[doc(hidden)]
    pub fn frustum_slice(&self, near: f32, far: f32) -> ([[f32; 3]; 8], [f32; 3], f32) {
        let [sx, sy, dx, dy] = self.lens;
        if matches!(
            self.settings.projection,
            Projection::FixedLens { .. }
                | Projection::OrthographicWindow { .. }
                | Projection::Custom { .. }
        ) {
            let corners: [Vector3<f32>; 8] = std::array::from_fn(|index| {
                let depth = if index & 4 == 0 { near } else { far };
                let x = if index & 1 == 0 { -1.0 } else { 1.0 };
                let y = if index & 2 == 0 { -1.0 } else { 1.0 };
                if self.has_custom_projection() {
                    return self
                        .custom_view_point([x, y], depth)
                        .unwrap_or_else(|| Vector3::new(0.0, 0.0, depth));
                }
                let scale = if self.is_orthographic() { 1.0 } else { depth };
                Vector3::new((x - dx) / sx * scale, (y - dy) / sy * scale, depth)
            });
            let (min, max) = corners
                .iter()
                .fold((corners[0], corners[0]), |(min, max), p| {
                    (min.inf(p), max.sup(p))
                });
            let center = min.zip_map(&max, f32::midpoint);
            let radius = corners
                .iter()
                .map(|p| (p - center).norm())
                .fold(0.0, f32::max);
            let world = |p: Vector3<f32>| {
                (self.eye + self.right * p.x + self.up * p.y + self.forward * p.z).into()
            };
            return (corners.map(world), world(center), radius);
        }
        let middle = (near + far) * 0.5;
        let center = self.eye + self.forward * middle;
        let extent = |depth| {
            let size = if self.is_orthographic() { 1.0 } else { depth };
            [size / sx, size / sy]
        };
        let corners = std::array::from_fn(|index| {
            let depth = if index & 4 == 0 { near } else { far };
            let [width, height] = extent(depth);
            let x = if index & 1 == 0 { -width } else { width };
            let y = if index & 2 == 0 { -height } else { height };
            (self.eye + self.forward * depth + self.right * x + self.up * y).into()
        });
        // The far corners are farthest from the slice center. Compute
        // the radius without using camera orientation or position.
        let [width, height] = extent(far);
        let radius = Vector3::new(width, height, far - middle).norm();
        (corners, center.into(), radius)
    }

    pub(crate) fn toward_viewer(&self, position: Vector3<f32>) -> Vector3<f32> {
        if let Some([x, y, z, kind]) = self.custom_world_viewer() {
            let viewer = Vector3::new(x, y, z);
            return if kind == 0.0 {
                -viewer
            } else {
                (viewer - position) * kind
            };
        }
        if self.is_orthographic() {
            -self.forward
        } else {
            self.eye - position
        }
    }

    pub fn eye_position(&self) -> [f32; 3] {
        self.eye.into()
    }

    /// World axes used for screen-aligned particle quads on this draw's camera.
    #[doc(hidden)]
    pub fn particle_billboard_axes(&self) -> [[f32; 3]; 2] {
        [self.right.into(), self.up.into()]
    }

    pub(in crate::scene3d) fn panel_billboard_axes(
        &self,
        anchor: Vector3<f32>,
        upright: bool,
    ) -> [Vector3<f32>; 2] {
        // A cube has a reflected camera basis. A panel faces the probe as a
        // whole so neighbouring faces use the same world-space orientation.
        let cube = self.right.cross(&self.up).dot(&self.forward) > 0.0;
        if !upright && !cube {
            return [self.right, self.up];
        }
        let toward = if self.is_orthographic() {
            -self.forward
        } else {
            self.eye - anchor
        };
        let world_up = Vector3::y();
        let right = world_up
            .cross(&toward)
            .try_normalize(1.0e-6)
            .or_else(|| {
                (!cube)
                    .then(|| Vector3::new(self.right.x, 0.0, self.right.z).try_normalize(1.0e-6))
                    .flatten()
            })
            .unwrap_or_else(Vector3::x);
        let up = if upright {
            world_up
        } else {
            toward
                .cross(&right)
                .try_normalize(1.0e-6)
                .unwrap_or(world_up)
        };
        [right, up]
    }

    /// World deltas for one logical pixel right and down at a panel anchor.
    pub(in crate::scene3d) fn panel_pixel_axes(
        &self,
        anchor: Vector3<f32>,
    ) -> Option<[Vector3<f32>; 2]> {
        if !self.reflected_view && self.right.cross(&self.up).dot(&self.forward) > 0.0 {
            // The six faces of an environment probe use a common world plane.
            return None;
        }
        let [_, _, width, height] = self.content;
        let [right, down] = if self.has_custom_projection() {
            let [x, y, _, w] = self.clip_rows();
            let clip_w = f64::from(self.clip_position(anchor.into())[3]);
            if !clip_w.is_finite() || clip_w <= 0.0 {
                return None;
            }
            let gradient = |[x, y, z, _]: [f32; 4]| Vector3::new(x, y, z).cast::<f64>();
            let (x, y, w) = (gradient(x), gradient(y), gradient(w));
            let normal = w
                .try_normalize(0.0)
                .or_else(|| x.cross(&y).try_normalize(0.0))?;
            // Keep clip W constant so even a skewed projective lens maps
            // the whole panel to a pixel-aligned rectangle, not just its center.
            let inverse = Matrix3::from_rows(&[x.transpose(), y.transpose(), normal.transpose()])
                .try_inverse()?;
            [
                (inverse.column(0) * (2.0 * clip_w / width)).cast::<f32>(),
                (inverse.column(1) * (-2.0 * clip_w / height)).cast::<f32>(),
            ]
        } else {
            let depth = self.forward.dot(&(anchor - self.eye));
            if !depth.is_finite() || depth <= 0.0 {
                return None;
            }
            let [sx, sy, ..] = self.clip_lens();
            let w = if self.is_orthographic() {
                1.0
            } else {
                f64::from(depth)
            };
            [
                self.right * (2.0 * w / (width * f64::from(sx))) as f32,
                self.up * (-2.0 * w / (height * f64::from(sy))) as f32,
            ]
        };
        [right, down]
            .iter()
            .all(|axis| axis.iter().all(|value| value.is_finite()) && axis.norm_squared() > 0.0)
            .then_some([right, down])
    }

    /// Logical pixel scale and near plane for the rigid, standard lens GPU classifier.
    #[doc(hidden)]
    pub fn instance_lod_projection(&self) -> Option<[f32; 3]> {
        if self.lod_bias <= 0.0 {
            return None;
        }
        let params = match self.lod_projection() {
            LodProjection::Orthographic(scale) => [(scale / self.lod_bias) as f32, 0., 0.],
            LodProjection::Perspective {
                vertical_scale,
                near,
                lateral: None,
                ..
            } => [(vertical_scale / self.lod_bias) as f32, near, 1.],
            _ => return None,
        };
        params.iter().all(|v| v.is_finite()).then_some(params)
    }

    pub(crate) fn lod_projection(&self) -> LodProjection {
        let [_, _, width, height] = self.content;
        if self.has_custom_projection() {
            let [x, y, _, w] = self.clip_rows();
            return LodProjection::Matrix {
                rows: [x, y, w],
                viewport: [width, height],
            };
        }
        let [sx, sy, ..] = self.lens;
        let horizontal_scale = width * f64::from(sx);
        let vertical_scale = height * f64::from(sy);
        if self.is_orthographic() {
            return LodProjection::Orthographic(vertical_scale.max(horizontal_scale));
        }
        LodProjection::Perspective {
            eye: self.eye,
            forward: self.forward,
            near: self.depth_range[0],
            vertical_scale,
            lateral: matches!(self.settings.projection, Projection::FixedLens { .. })
                .then_some([(self.right, horizontal_scale), (self.up, vertical_scale)]),
        }
    }

    /// Project into the camera viewport in logical pixels.
    /// The depth is measured along the forward axis from the camera origin.
    pub fn project(&self, point: Point3D) -> ProjectedPoint3D {
        let Some(point) = point.narrow() else {
            return ProjectedPoint3D::default();
        };
        let retained = self
            .sections
            .contains(Vector3::from(point.map(f64::from)), 0);
        let [x, y, z, w] = self.clip_position(point);
        let depth = self.view_depth(point);
        if depth <= 0.0 || w <= 0.0 || ![x, y, w, depth].into_iter().all(f32::is_finite) {
            return ProjectedPoint3D::default();
        }
        let x = f64::from(x) / f64::from(w);
        let y = f64::from(y) / f64::from(w);
        let point = Point2D::new(
            Length(self.content[0] + (0.5 + x * 0.5) * self.content[2]),
            Length(self.content[1] + (0.5 - y * 0.5) * self.content[3]),
        );
        if ![point.x.0, point.y.0].into_iter().all(f64::is_finite) {
            return ProjectedPoint3D::default();
        }
        let [near, far] = self.depth_limits();
        ProjectedPoint3D {
            point,
            depth: f64::from(depth),
            valid: true,
            inside: retained
                && (-1.0..=1.0).contains(&x)
                && (-1.0..=1.0).contains(&y)
                && if self.has_oblique_depth() || self.has_custom_projection() {
                    (0.0..=w).contains(&z)
                } else {
                    (near..=far).contains(&depth)
                },
        }
    }

    /// Measure one horizontal logical pixel at the specified world depth.
    pub fn world_units_per_pixel(&self, point: Point3D) -> f64 {
        let Some(anchor) = point.narrow() else {
            return 0.0;
        };
        let [_, _, z, w] = self.clip_position(anchor);
        if !w.is_finite() || w <= 0.0 || !(0.0..=w).contains(&z) {
            return 0.0;
        }
        self.panel_pixel_axes(Vector3::from(anchor))
            .map_or(0.0, |[right, _]| right.cast::<f64>().norm())
    }

    /// Unproject a logical-pixel point at a positive forward-axis depth.
    /// Screen points outside the viewport still map into world space.
    pub fn unproject(&self, point: Point2D, depth: f64) -> Option<Point3D> {
        let depth = depth as f32;
        if !(depth > 0.0 && depth.is_finite()) {
            return None;
        }
        if self.has_custom_projection() {
            let local = self.custom_view_point(self.screen_ndc(point), depth)?;
            let world = self.eye + self.world_vector(local);
            return world
                .iter()
                .all(|value| value.is_finite())
                .then(|| Point3D::new(f64::from(world.x), f64::from(world.y), f64::from(world.z)));
        }
        let offset = self.screen_offset(point);
        let lateral = if self.is_orthographic() {
            offset
        } else {
            offset * depth
        };
        let world = self.eye + self.forward * depth + lateral;
        world
            .iter()
            .all(|value| value.is_finite())
            .then(|| Point3D::new(f64::from(world.x), f64::from(world.y), f64::from(world.z)))
    }

    fn screen_ndc(&self, point: Point2D) -> [f32; 2] {
        [
            ((point.x.0 - self.content[0]) / self.content[2] * 2.0 - 1.0) as f32,
            (1.0 - (point.y.0 - self.content[1]) / self.content[3] * 2.0) as f32,
        ]
    }

    fn screen_offset(&self, point: Point2D) -> Vector3<f32> {
        let [x, y] = self.screen_ndc(point);
        let [sx, sy, dx, dy] = self.clip_lens();
        ((x - dx) / sx) * self.right + ((y - dy) / sy) * self.up
    }

    pub(super) fn pointer_ray(&self, point: Point2D) -> Option<(Ray3D, f32, f32)> {
        let [x, y, width, height] = self.content;
        if !(x..x + width).contains(&point.x.0) || !(y..y + height).contains(&point.y.0) {
            return None;
        }
        let (origin, direction) = if self.has_custom_projection() {
            let ndc = self.screen_ndc(point);
            let first = self.custom_view_point(ndc, 0.0)?;
            let last = self.custom_view_point(ndc, 1.0)?;
            (
                self.eye + self.world_vector(first),
                self.world_vector(last - first),
            )
        } else {
            let offset = self.screen_offset(point);
            if self.is_orthographic() {
                (self.eye + offset, self.forward)
            } else {
                (self.eye, self.forward + offset)
            }
        };
        let ray = Ray3D::new(origin.into(), direction.into())?;
        if self.has_oblique_depth() || self.has_custom_projection() {
            let [_, _, z, w] = self.clip_rows();
            let far = std::array::from_fn(|index| w[index] - z[index]);
            let mut start: f32 = 0.0;
            let mut end = f32::INFINITY;
            for [x, y, z, offset] in [z, far] {
                let normal = Vector3::new(x, y, z);
                let rate = normal.dot(&ray.direction);
                let value = normal.dot(&origin) + offset;
                if rate > 0.0 {
                    start = start.max(-value / rate);
                } else if rate < 0.0 {
                    end = end.min(-value / rate);
                } else if value < 0.0 {
                    return None;
                }
            }
            return (start < end).then_some((ray, start, end));
        }
        let depth_at_origin = self.forward.dot(&(origin - self.eye));
        let depth_per_unit = self.forward.dot(&ray.direction);
        let [near, far] = self.depth_limits();
        Some((
            ray,
            (near - depth_at_origin) / depth_per_unit,
            (far - depth_at_origin) / depth_per_unit,
        ))
    }

    pub(super) fn view_ray(&self, point: Point2D) -> Option<ViewRay3D> {
        let (ray, near, far) = self.pointer_ray(point)?;
        if !near.is_finite() {
            return None;
        }
        let origin = ray.origin().cast::<f64>();
        let direction = ray.direction.cast::<f64>();
        let near = near.max(0.0) as f64;
        let far = f64::from(far);
        (far > near).then_some(ViewRay3D {
            origin: Point3D::new(origin.x, origin.y, origin.z),
            direction: Vector3D::new(direction.x, direction.y, direction.z),
            near_distance: near,
            far_distance: far,
            valid: true,
        })
    }
}

pub(super) fn depth_range(settings: SceneCameraSettings, lens: [f32; 4]) -> Option<[f32; 2]> {
    let [tx, ty] = settings.depth_tilt;
    if [tx, ty] == [0.0; 2] {
        return Some([settings.near, settings.far]);
    }
    let [sx, sy, dx, dy] = lens.map(f64::from);
    let bound = |tilt: f32, scale: f64, shift: f64| {
        let a = f64::from(tilt) * (-1.0 - shift) / scale;
        let b = f64::from(tilt) * (1.0 - shift) / scale;
        [a.min(b), a.max(b)]
    };
    let [xmin, xmax] = bound(tx, sx, dx);
    let [ymin, ymax] = bound(ty, sy, dy);
    let min = xmin + ymin;
    let max = xmax + ymax;
    let near = f64::from(settings.near);
    let far = f64::from(settings.far);
    let [start, end] = if settings.projection.is_orthographic() {
        [near - max, far - min]
    } else {
        if min <= -1.0 {
            return None;
        }
        let far_denominator = min + near / far;
        [
            near / (1.0 + max),
            if far_denominator > 0.0 {
                near / far_denominator
            } else {
                f64::INFINITY
            },
        ]
    };
    let (start, end) = (start as f32, end as f32);
    (start > 0.0 && start.is_finite() && end > start).then_some([start, end])
}

fn inverse_rows(rows: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let matrix = Matrix4::from_row_slice(rows.as_flattened()).cast::<f64>();
    let inverse = matrix.try_inverse()?.cast::<f32>();
    inverse
        .iter()
        .all(|value| value.is_finite())
        .then(|| std::array::from_fn(|row| std::array::from_fn(|col| inverse[(row, col)])))
}

#[doc(hidden)]
pub fn project(
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point3D,
) -> ProjectedPoint3D {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map_or_else(ProjectedPoint3D::default, |camera| camera.project(point))
}

#[doc(hidden)]
pub fn project_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point3D,
) -> ProjectedPoint3D {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map_or_else(ProjectedPoint3D::default, |camera| camera.project(point))
}

#[doc(hidden)]
pub fn unproject(
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    depth: f64,
    fallback: Point3D,
) -> Point3D {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .and_then(|camera| camera.unproject(point, depth))
        .unwrap_or(fallback)
}

#[doc(hidden)]
pub fn unproject_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    depth: f64,
    fallback: Point3D,
) -> Point3D {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .and_then(|camera| camera.unproject(point, depth))
        .unwrap_or(fallback)
}
