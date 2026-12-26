//! Local and world placement. Keep inverse and winding in sync with each transform.
use nalgebra::{Matrix3, Matrix4, Rotation3, Vector3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SceneTransform {
    pub linear: Matrix3<f32>,
    pub origin: Vector3<f32>,
    pub inverse: Matrix3<f32>,
    pub reflected: bool,
}

// A scene node can cross many cells in one local world. At 16 km an
// f32 still has sub-2 mm spacing. Keep per-instance and pivot offsets local.
pub(in crate::scene3d) const MAX_AUTHORED_POSITION: f32 = 16_384.0;
pub(in crate::scene3d) const MAX_LOCAL_OFFSET: f32 = 200.0;
pub(in crate::scene3d) const MIN_AUTHORED_SCALE: f32 = 0.0001;
pub(in crate::scene3d) const MAX_AUTHORED_SCALE: f32 = 200.0;

impl SceneTransform {
    pub(in crate::scene3d) fn identity() -> Self {
        Self {
            linear: Matrix3::identity(),
            origin: Vector3::zeros(),
            inverse: Matrix3::identity(),
            reflected: false,
        }
    }

    pub(crate) fn local(
        position: [f32; 3],
        scale: [f32; 3],
        angles: [f32; 3],
        pivot: [f32; 3],
    ) -> Option<(Self, Rotation3<f32>)> {
        if !angles.into_iter().all(f32::is_finite) {
            return None;
        }
        Self::local_with_rotation(position, scale, pivot, euler_rotation(angles))
    }

    pub(crate) fn local_with_rotation(
        position: [f32; 3],
        scale: [f32; 3],
        pivot: [f32; 3],
        rotation: Rotation3<f32>,
    ) -> Option<(Self, Rotation3<f32>)> {
        if !position
            .into_iter()
            .all(|value| value.is_finite() && value.abs() <= MAX_AUTHORED_POSITION)
            || !pivot
                .into_iter()
                .all(|value| value.is_finite() && value.abs() <= MAX_LOCAL_OFFSET)
            || !scale
                .into_iter()
                .all(|value| (MIN_AUTHORED_SCALE..=MAX_AUTHORED_SCALE).contains(&value.abs()))
        {
            return None;
        }
        let mut linear = *rotation.matrix();
        let mut inverse = linear.transpose();
        let mut reflected = false;
        for (axis, scale) in scale.into_iter().enumerate() {
            linear.column_mut(axis).scale_mut(scale);
            inverse.row_mut(axis).unscale_mut(scale);
            reflected ^= scale < 0.0;
        }
        // The model-space pivot maps to the authored position.
        let origin = Vector3::from(position) - linear * Vector3::from(pivot);
        Some((
            Self {
                linear,
                origin,
                inverse,
                reflected,
            },
            rotation,
        ))
    }

    pub(in crate::scene3d) fn translation_only(self) -> bool {
        self.linear == Matrix3::identity() && self.inverse == Matrix3::identity() && !self.reflected
    }

    // The placement has already passed the table decoder. Store its world
    // origin and parity, leaving both bases local until a consumer needs them.
    pub(in crate::scene3d) fn place_rigid(self, mut local: Self, basis_limit: f32) -> Option<Self> {
        // Three products contribute to each component. Near the validation
        // boundary use the original rounded matrix checks, including inverse.
        if local
            .linear
            .iter()
            .chain(local.inverse.iter())
            .any(|v| v.abs() > basis_limit)
        {
            self.child(local)?;
        }
        local.origin = self.linear * local.origin + self.origin;
        local.reflected ^= self.reflected;
        local.checked_origin()
    }

    pub(in crate::scene3d) fn checked_origin(self) -> Option<Self> {
        self.origin
            .iter()
            .all(|v| v.abs() <= 1_000_000.)
            .then_some(self)
    }

    pub(crate) fn child(self, local: Self) -> Option<Self> {
        Self {
            linear: self.linear * local.linear,
            origin: self.linear * local.origin + self.origin,
            inverse: local.inverse * self.inverse,
            reflected: self.reflected ^ local.reflected,
        }
        .checked()
    }

    pub(super) fn displacement_from(self, previous: Self) -> Option<Self> {
        let linear = self.linear * previous.inverse;
        Self {
            linear,
            origin: self.origin - linear * previous.origin,
            inverse: previous.linear * self.inverse,
            reflected: self.reflected ^ previous.reflected,
        }
        .checked()
    }

    pub(crate) fn relative_to(self, root: Self) -> Option<Self> {
        Self {
            linear: root.inverse * self.linear,
            origin: root.inverse * (self.origin - root.origin),
            inverse: self.inverse * root.linear,
            reflected: self.reflected ^ root.reflected,
        }
        .checked()
    }

    pub(crate) fn from_instance_rows(rows: [[f32; 4]; 3]) -> Option<Self> {
        let linear = Matrix3::from_fn(|row, column| rows[row][column]);
        let inverse = linear.try_inverse()?;
        Self {
            linear,
            inverse,
            origin: Vector3::new(rows[0][3], rows[1][3], rows[2][3]),
            reflected: linear.determinant() < 0.0,
        }
        .checked()
    }

    pub(crate) fn matrix(self) -> Matrix4<f32> {
        let mut matrix = Matrix4::identity();
        matrix.fixed_view_mut::<3, 3>(0, 0).copy_from(&self.linear);
        matrix.fixed_view_mut::<3, 1>(0, 3).copy_from(&self.origin);
        matrix
    }

    pub(crate) fn checked(self) -> Option<Self> {
        // A strongly ill-conditioned transform has no reliable f32 inverse
        // for either rasterization or picking.
        self.linear
            .iter()
            .chain(self.origin.iter())
            .chain(self.inverse.iter())
            .all(|value| value.is_finite() && value.abs() <= 1_000_000.0)
            .then_some(self)
    }

    pub(super) fn mesh_node(self, node: &Matrix4<f32>) -> Option<Self> {
        let linear = self.linear * node.fixed_view::<3, 3>(0, 0);
        let inverse = linear.try_inverse()?;
        Self {
            linear,
            origin: self.origin + self.linear * node.fixed_view::<3, 1>(0, 3),
            inverse,
            reflected: linear.determinant() < 0.0,
        }
        .checked()
    }

    pub(crate) fn rows(self) -> [[f32; 4]; 3] {
        std::array::from_fn(|row| {
            [
                self.linear[(row, 0)],
                self.linear[(row, 1)],
                self.linear[(row, 2)],
                self.origin[row],
            ]
        })
    }
}

pub(crate) fn euler_rotation(angles: [f32; 3]) -> Rotation3<f32> {
    let [yaw, pitch, roll] = angles.map(|angle| angle.rem_euclid(360.0).to_radians());
    if yaw == 0.0 && pitch == 0.0 && roll == 0.0 {
        Rotation3::identity()
    } else {
        Rotation3::from_axis_angle(&Vector3::z_axis(), roll)
            * Rotation3::from_axis_angle(&Vector3::y_axis(), yaw)
            * Rotation3::from_axis_angle(&Vector3::x_axis(), pitch)
    }
}
