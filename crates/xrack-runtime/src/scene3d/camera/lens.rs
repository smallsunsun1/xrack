//! Resolve spatial lens settings and validate custom projection matrices.

use super::*;

impl SpatialCameraLens {
    pub(in crate::scene3d) fn from_node(node: &Node) -> Option<Self> {
        let kind = node.text("camera-kind").unwrap_or_default();
        let axis = node.text("camera-fov-axis").unwrap_or_default();
        let lookup = |choices: &[(&'static str, &str)], value| {
            choices
                .iter()
                .find(|(name, _)| *name == value)
                .map(|(name, _)| *name)
        };
        let kind = match kind {
            "" => "",
            "custom" => return None,
            name => lookup(SCENE_CAMERA_KINDS, name)?,
        };
        let axis = match axis {
            "" => "",
            name => lookup(SCENE_CAMERA_FOV_AXES, name).unwrap_or("invalid"),
        };
        Some(Self {
            kind,
            axis,
            fov: node.number("field-of-view").unwrap_or(45.0),
            near: node.number("near-clip").unwrap_or(0.01),
            far: node.number("far-clip").unwrap_or(1000.0),
            height: node.number("orthographic-height"),
            width: node.number("orthographic-width"),
            bounds: SCENE_CAMERA_LENS_BOUNDS.map(|name| node.number(name)),
            clip_normal: match node.properties.get("camera-clip-normal") {
                Some(crate::PropertyRef::Vector3D(normal)) => Some(*normal),
                _ => None,
            },
            reverse_depth: node.boolean("camera-reverse-depth", false),
            frustum_culling: Self::frustum_culling(node),
        })
    }

    pub(in crate::scene3d) fn frustum_culling(node: &Node) -> Option<bool> {
        match node.properties.get("frustum-culling") {
            Some(crate::PropertyRef::Bool(enabled)) => Some(enabled),
            _ => None,
        }
    }

    pub(in crate::scene3d) fn settings(
        &self,
        mut sampled: impl FnMut(&str) -> Option<Value>,
    ) -> Option<SceneCameraSettings> {
        let mut number = |name| match sampled(name) {
            Some(Value::Float(value)) => Some(value),
            _ => None,
        };
        let height = number("orthographic-height").or(self.height);
        let kind = match self.kind {
            "" if height.is_some_and(|height| height > 0.0) => "orthographic",
            "" => "perspective",
            kind => kind,
        };
        let lens = SceneCameraSettings::from_record(
            kind,
            number("field-of-view").unwrap_or(self.fov),
            height.unwrap_or(10.0),
            number("near-clip").unwrap_or(self.near),
            number("far-clip").unwrap_or(self.far),
            std::array::from_fn(|index| {
                number(SCENE_CAMERA_LENS_BOUNDS[index]).or(self.bounds[index])
            }),
            number("orthographic-width").or(self.width),
        );
        let normal = match sampled("camera-clip-normal") {
            Some(Value::Vector3D(normal)) => Some(normal),
            _ => self.clip_normal,
        };
        Some(
            lens?
                .with_fov_axis(self.axis)?
                .with_clip_normal(normal)?
                .with_reverse_depth(self.reverse_depth)
                .with_frustum_culling(self.frustum_culling),
        )
    }
}

impl Projection {
    pub(super) const fn is_orthographic(self) -> bool {
        matches!(
            self,
            Self::Orthographic(_)
                | Self::OrthographicWindow { .. }
                | Self::FixedLens {
                    orthographic: true,
                    ..
                }
        ) || matches!(self, Self::Custom { viewer, .. } if viewer[3] == 0.0)
    }
}

impl ClipSpace {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "" | "webgpu" => Some(Self::WebGpu),
            "opengl" => Some(Self::OpenGl),
            _ => None,
        }
    }
}

impl CameraMatrixCache {
    pub(crate) const fn new() -> Self {
        Self(RefCell::new(VecDeque::new()))
    }

    pub(crate) fn get(&self, rows: [[f64; 4]; 4], clip_space: &str) -> Option<SceneCameraSettings> {
        let clip_space = ClipSpace::parse(clip_space)?;
        let coefficients = rows.map(|row| row.map(f64::to_bits));
        let mut matrices = self.0.borrow_mut();
        if let Some(index) = matrices.iter().position(|matrix| {
            matrix.coefficients == coefficients && matrix.clip_space == clip_space
        }) && let Some(entry) = matrices.remove(index)
        {
            let settings = entry.settings;
            matrices.push_front(entry);
            return settings;
        }
        let settings = SceneCameraSettings::prepare_custom(rows, clip_space);
        matrices.truncate(MATRIX_CACHE_CAPACITY - 1);
        matrices.push_front(CachedCameraMatrix {
            coefficients,
            clip_space,
            settings,
        });
        settings
    }
}

pub(super) fn lens_axis(
    lower: f64,
    upper: f64,
    reference: f64,
    extent_depth: f32,
) -> Option<[f32; 2]> {
    let span = upper - lower;
    let scale = (2.0 * reference / span) as f32;
    let shift = (-(upper + lower) / span) as f32;
    (lower < upper
        && scale.is_finite()
        && scale > 0.0
        && shift.is_finite()
        && (((1.0 + shift.abs()) / scale) * extent_depth).is_finite())
    .then_some([scale, shift])
}

impl SceneCameraSettings {
    pub(crate) fn custom_from_record(
        matrix: &RecordValue,
        clip_space: &str,
        cache: &CameraMatrixCache,
    ) -> Option<Self> {
        let mut rows = [[0.0; 4]; 4];
        for (row, fields) in rows.iter_mut().zip(CAMERA_MATRIX_FIELDS) {
            for (dst, field) in row.iter_mut().zip(fields) {
                let Value::Float(value) = matrix.field(field)? else {
                    return None;
                };
                *dst = *value;
            }
        }
        cache.get(rows, clip_space)
    }

    /// An authored camera-space projection, specified in row-major order.
    #[doc(hidden)]
    pub fn custom(rows: [[f64; 4]; 4], clip_space: &str) -> Option<Self> {
        Self::prepare_custom(rows, ClipSpace::parse(clip_space)?)
    }

    fn prepare_custom(mut rows: [[f64; 4]; 4], clip_space: ClipSpace) -> Option<Self> {
        if !rows.as_flattened().iter().all(|value| value.is_finite()) {
            return None;
        }
        // Homogeneous coordinates are invariant under positive global scale.
        // Bound the coefficients before inversion and narrowing to GPU f32.
        let magnitude = rows
            .as_flattened()
            .iter()
            .map(|value| value.abs())
            .fold(0.0, f64::max);
        if magnitude == 0.0 {
            return None;
        }
        // XR camera records look down -Z. The internal view coordinates use
        // positive forward depth.
        for row in &mut rows {
            for value in row.iter_mut() {
                *value /= magnitude;
            }
            row[2] = -row[2];
        }
        if clip_space == ClipSpace::OpenGl {
            rows[2] = std::array::from_fn(|i| rows[2][i].midpoint(rows[3][i]));
        }
        let inverse = Matrix4::from_row_slice(rows.as_flattened()).try_inverse()?;
        let reverse_row = if custom_depth_order(&inverse)? == DepthOrder::Reverse {
            let authored = rows[2];
            rows[2] = std::array::from_fn(|i| rows[3][i] - rows[2][i]);
            authored
        } else {
            std::array::from_fn(|i| rows[3][i] - rows[2][i])
        }
        .map(|value| value as f32);
        let rows = rows.map(|row| row.map(|value| value as f32));
        if !rows.as_flattened().iter().all(|value| value.is_finite()) {
            return None;
        }
        // Validate the coefficients which will actually reach the GPU.
        let uploaded = Matrix4::from_row_slice(rows.as_flattened()).cast::<f64>();
        let inverse = uploaded.try_inverse()?;
        if !inverse.iter().all(|value| (*value as f32).is_finite()) {
            return None;
        }
        if custom_depth_order(&inverse)? != DepthOrder::Forward {
            return None;
        }
        let [near, far] = custom_depth_range(&inverse)?;
        // At the viewport center the lateral Jacobian has this sign.
        // A validated forward projection has no lateral singularity within
        // the viewport, so the sign applies to the entire image.
        let reverses_winding =
            uploaded[(0, 0)] * uploaded[(1, 1)] < uploaded[(0, 1)] * uploaded[(1, 0)];
        let center = inverse.column(2);
        let viewer = if center.w == 0.0 {
            let direction = (center.xyz() * center.z.signum()).try_normalize(0.0)?;
            [
                direction.x as f32,
                direction.y as f32,
                direction.z as f32,
                0.0,
            ]
        } else {
            let eye = center.xyz() / center.w;
            [
                eye.x as f32,
                eye.y as f32,
                eye.z as f32,
                -center.w.signum() as f32,
            ]
        };
        viewer
            .iter()
            .all(|value| value.is_finite())
            .then_some(Self {
                projection: Projection::Custom {
                    rows,
                    reverse_row,
                    viewer,
                    reverses_winding,
                },
                aspect: None,
                near,
                far,
                depth_tilt: [0.0; 2],
                reverse_depth: false,
                frustum_culling: None,
            })
    }

    pub fn from_record(
        kind: &str,
        fov: f64,
        height: f64,
        near: f64,
        far: f64,
        bounds: [Option<f64>; 4],
        width: Option<f64>,
    ) -> Option<Self> {
        if !(0.001..=100_000.0).contains(&near) || !(near + 0.001..=100_000.0).contains(&far) {
            return None;
        }
        let projection = match kind {
            "perspective" if (1.0..=175.0).contains(&fov) => {
                Projection::Perspective((fov.to_radians() * 0.5).tan().recip() as f32)
            }
            "orthographic" => {
                let [left, right, bottom, top] = bounds;
                if (bottom.is_none() || top.is_none()) && !(0.001..=100_000.0).contains(&height) {
                    return None;
                }
                if (left.is_none() || right.is_none())
                    && width.is_some_and(|width| !(0.001..=100_000.0).contains(&width))
                {
                    return None;
                }
                if bounds.iter().all(Option::is_none) && width.is_none() {
                    Projection::Orthographic((2.0 / height) as f32)
                } else {
                    let half_height = height * 0.5;
                    let vertical = lens_axis(
                        bottom.unwrap_or(-half_height),
                        top.unwrap_or(half_height),
                        1.0,
                        1.0,
                    )?;
                    let horizontal = [
                        left.or_else(|| width.map(|width| -width * 0.5)),
                        right.or_else(|| width.map(|width| width * 0.5)),
                    ];
                    if let [Some(left), Some(right)] = horizontal {
                        let [sx, dx] = lens_axis(left, right, 1.0, 1.0)?;
                        let [sy, dy] = vertical;
                        Projection::FixedLens {
                            lens: [sx, sy, dx, dy],
                            orthographic: true,
                        }
                    } else {
                        Projection::OrthographicWindow {
                            horizontal,
                            vertical,
                        }
                    }
                }
            }
            "frustum" => {
                let half = near / f64::from(ORBIT_FOCAL);
                let [left, right, bottom, top] = std::array::from_fn(|i| {
                    bounds[i].unwrap_or(if i % 2 == 0 { -half } else { half })
                });
                let [sx, dx] = lens_axis(left, right, near, far as f32)?;
                let [sy, dy] = lens_axis(bottom, top, near, far as f32)?;
                Projection::FixedLens {
                    lens: [sx, sy, dx, dy],
                    orthographic: false,
                }
            }
            _ => return None,
        };
        let (near, far) = (near as f32, far as f32);
        (near < far).then_some(Self {
            projection,
            aspect: None,
            near,
            far,
            depth_tilt: [0.0; 2],
            reverse_depth: false,
            frustum_culling: None,
        })
    }
}

fn custom_depth_order(inverse: &Matrix4<f64>) -> Option<DepthOrder> {
    let mut order = None;
    for [x, y] in [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]] {
        let point = inverse * Vector4::new(x, y, 0.5, 1.0);
        let derivative = inverse[(2, 2)] * point.w - inverse[(3, 2)] * point.z;
        if !point.iter().all(|value| value.is_finite()) || point.w <= 0.0 || !derivative.is_finite()
        {
            return None;
        }
        let direction = if derivative > 0.0 {
            DepthOrder::Forward
        } else if derivative < 0.0 {
            DepthOrder::Reverse
        } else {
            return None;
        };
        if order.is_some_and(|previous| previous != direction) {
            return None;
        }
        order = Some(direction);
    }
    order
}

fn custom_depth_range(inverse: &Matrix4<f64>) -> Option<[f32; 2]> {
    let mut near = f64::INFINITY;
    let mut far: f64 = 0.0;
    for [x, y] in [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]] {
        let first = inverse * Vector4::new(x, y, 0.0, 1.0);
        let last = inverse * Vector4::new(x, y, 1.0, 1.0);
        if first.w <= 0.0 || last.w < 0.0 || first.z <= 0.0 || last.z <= 0.0 {
            return None;
        }
        let start = first.xyz() / first.w;
        if !start.iter().all(|value| (*value as f32).is_finite()) {
            return None;
        }
        near = near.min(start.z);
        if last.w == 0.0 {
            far = f64::INFINITY;
        } else {
            let end = last.xyz() / last.w;
            if !end.iter().all(|value| (*value as f32).is_finite()) {
                return None;
            }
            far = far.max(end.z);
        }
    }
    let [near, far] = [near as f32, far as f32];
    (near > 0.0 && near < far).then_some([near, far])
}

impl CameraNode {
    pub(crate) fn aim_at(&mut self, target: Point3D, up: Option<Vector3D>) {
        if target.narrow() == Some(self.eye.into()) {
            return;
        }
        let authored_right = self.rotation * Vector3::x();
        let up = up.unwrap_or_else(|| {
            let authored_up = self.rotation * Vector3::y();
            let [x, y, z] = <[f32; 3]>::from(authored_up).map(f64::from);
            Vector3D::new(x, y, z)
        });
        let [x, y, z] = <[f32; 3]>::from(self.eye).map(f64::from);
        let eye = Point3D::new(x, y, z);
        if let Some(basis) = look_at_basis(eye, target, up, Some(authored_right.cast())) {
            self.rotation = UnitQuaternion::from_rotation_matrix(&basis.cast());
        }
    }
}
