use super::Length;
use pyo3::prelude::*;
use std::sync::Arc;
use xrack_runtime as rt;

struct_value!(Point2D {
    x: Length,
    y: Length
});
struct_value!(Point3D {
    x: f64,
    y: f64,
    z: f64
});
struct_value!(Vector3D {
    x: f64,
    y: f64,
    z: f64
});
owned_value!(Quaternion3D, rt::Quaternion3D);

#[pymethods]
impl Quaternion3D {
    #[new]
    #[pyo3(signature = (x=0.0, y=0.0, z=0.0, w=1.0))]
    fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self(rt::Quaternion3D::new(x, y, z, w))
    }

    #[staticmethod]
    fn from_axis_angle(axis: &Vector3D, degrees: f64) -> Self {
        Self(rt::Quaternion3D::from_axis_angle(axis.0, degrees))
    }
    #[staticmethod]
    fn from_euler(angles: &Vector3D) -> Self {
        Self(rt::Quaternion3D::from_euler(angles.0))
    }
    #[staticmethod]
    #[pyo3(signature = (forward, up=None))]
    fn look_rotation(forward: &Vector3D, up: Option<&Vector3D>) -> Self {
        let up = up.map_or(rt::Vector3D::new(0.0, 1.0, 0.0), |value| value.0);
        Self(rt::Quaternion3D::look_rotation(forward.0, up))
    }
    #[staticmethod]
    #[pyo3(signature = (origin, target, up=None))]
    fn look_at(origin: &Point3D, target: &Point3D, up: Option<&Vector3D>) -> Self {
        let up = up.map_or(rt::Vector3D::new(0.0, 1.0, 0.0), |value| value.0);
        Self(rt::Quaternion3D::look_at(origin.0, target.0, up))
    }
    fn then(&self, next: &Self) -> Self {
        Self(self.0.then(next.0))
    }
    fn inverse(&self) -> Self {
        Self(self.0.inverse())
    }
    fn slerp(&self, next: &Self, progress: f64) -> Self {
        Self(self.0.slerp(next.0, progress))
    }
    fn rotate(&self, vector: &Vector3D) -> Vector3D {
        Vector3D(self.0.rotate(vector.0))
    }
    #[getter]
    fn x(&self) -> f64 {
        self.0.x()
    }
    #[getter]
    fn y(&self) -> f64 {
        self.0.y()
    }
    #[getter]
    fn z(&self) -> f64 {
        self.0.z()
    }
    #[getter]
    fn w(&self) -> f64 {
        self.0.w()
    }
}

owned_value!(RotationTrack3D, rt::RotationTrack3D);

#[pymethods]
impl RotationTrack3D {
    #[new]
    fn new() -> Self {
        Self(rt::RotationTrack3D::default())
    }

    #[staticmethod]
    fn from_keys(keys: Vec<(f64, PyRef<'_, Quaternion3D>)>) -> Self {
        Self(rt::RotationTrack3D::new(
            keys.into_iter().map(|(time, q)| (time, q.0)).collect(),
        ))
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid()
    }

    #[getter]
    fn count(&self) -> i64 {
        self.0.count()
    }

    #[getter]
    fn duration(&self) -> f64 {
        self.0.duration()
    }

    fn sample(&self, time: f64) -> Quaternion3D {
        Quaternion3D(self.0.sample(time))
    }
}

owned_value!(Bounds2D, rt::Bounds2D);

#[pymethods]
impl Bounds2D {
    #[new]
    fn new() -> Self {
        Self(rt::Bounds2D::default())
    }

    #[staticmethod]
    fn from_corners(min: Point2D, max: Point2D) -> Self {
        Self(rt::Bounds2D::new(min.into(), max.into()))
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid()
    }

    #[getter]
    fn min(&self) -> Point2D {
        self.0.min().into()
    }

    #[getter]
    fn max(&self) -> Point2D {
        self.0.max().into()
    }

    #[getter]
    fn width(&self) -> Length {
        self.0.width().into()
    }

    #[getter]
    fn height(&self) -> Length {
        self.0.height().into()
    }
}

owned_value!(Bounds3D, rt::Bounds3D);

#[pymethods]
impl Bounds3D {
    #[new]
    fn new() -> Self {
        Self(rt::Bounds3D::default())
    }

    #[getter]
    fn valid(&self) -> bool {
        self.0.valid()
    }

    #[getter]
    fn min(&self) -> Point3D {
        self.0.min().into()
    }

    #[getter]
    fn max(&self) -> Point3D {
        self.0.max().into()
    }

    #[getter]
    fn center(&self) -> Point3D {
        self.0.center().into()
    }

    #[getter]
    fn size(&self) -> Vector3D {
        self.0.size().into()
    }
}

struct_value!(Vector2D {
    x: Length,
    y: Length
});
owned_value!(Transform2D, rt::Transform2D);

#[pymethods]
impl Transform2D {
    #[new]
    fn new() -> Self {
        Self(rt::Transform2D::IDENTITY)
    }

    #[staticmethod]
    fn translation(x: Length, y: Length) -> Self {
        Self(rt::Transform2D::translation(x.0, y.0))
    }

    #[staticmethod]
    fn rotation(degrees: f64) -> Self {
        Self(rt::Transform2D::rotation(degrees))
    }

    #[staticmethod]
    fn scale(x: f64, y: f64) -> Self {
        Self(rt::Transform2D::scale(x, y))
    }

    fn then(&self, next: Self) -> Self {
        Self(self.0.then(next.0))
    }

    fn around(&self, point: Point2D) -> Self {
        Self(self.0.around(point.0))
    }

    fn map_point(&self, point: Point2D) -> Point2D {
        Point2D(self.0.map_point(point.0))
    }

    fn map_vector(&self, vector: Vector2D) -> Vector2D {
        Vector2D(self.0.map_vector(vector.0))
    }
}

owned_value!(Transform3D, std::sync::Arc<rt::Transform3D>);

#[pymethods]
impl Transform3D {
    #[new]
    fn new() -> Self {
        Self(Arc::new(rt::Transform3D::IDENTITY))
    }

    #[staticmethod]
    fn from_basis(
        origin: Point3D,
        basis_x: Vector3D,
        basis_y: Vector3D,
        basis_z: Vector3D,
    ) -> Self {
        Self(Arc::new(rt::Transform3D::from_basis(
            origin.0, basis_x.0, basis_y.0, basis_z.0,
        )))
    }

    #[staticmethod]
    fn from_trs(position: Point3D, orientation: Quaternion3D, scale: Vector3D) -> Self {
        Self(Arc::new(rt::Transform3D::from_trs(
            position.0,
            orientation.0,
            scale.0,
        )))
    }

    #[getter]
    fn origin(&self) -> Point3D {
        self.0.origin().into()
    }

    #[getter]
    fn basis_x(&self) -> Vector3D {
        self.0.basis_x().into()
    }

    #[getter]
    fn basis_y(&self) -> Vector3D {
        self.0.basis_y().into()
    }

    #[getter]
    fn basis_z(&self) -> Vector3D {
        self.0.basis_z().into()
    }

    fn then(&self, next: Self) -> Self {
        Self(Arc::new(self.0.then(*next.0)))
    }

    fn inverse(&self) -> Option<Self> {
        self.0.inverse().map(|value| Self(Arc::new(value)))
    }

    fn is_invertible(&self) -> bool {
        self.0.is_invertible()
    }

    fn determinant(&self) -> f64 {
        self.0.determinant()
    }

    fn map_point(&self, point: Point3D) -> Point3D {
        self.0.map_point(point.0).into()
    }

    fn map_vector(&self, vector: Vector3D) -> Vector3D {
        self.0.map_vector(vector.0).into()
    }

    fn map_normal(&self, normal: Vector3D) -> Option<Vector3D> {
        self.0.map_normal(normal.0).map(Into::into)
    }
}
