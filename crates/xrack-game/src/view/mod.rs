//! Editor orbit rig. Rendering, HUD anchors, picking and
//! world-space drags share the same basis in logical viewport pixels.
pub mod cinematic;
pub mod shots;
pub mod ui_timeline;

/// Fixed-step scene target for a 2D viewport. A value of 100 fills the
/// viewport. Camera2D clamps the resulting centre to the level bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, xrack_ecs::Reflect, xrack_ecs::Component)]
pub struct CameraTarget2D {
    pub enabled: bool,
    pub priority: i16,
    #[inspect(label = "Zoom %", min = 100, max = 800, step = 10)]
    pub zoom: u16,
    #[inspect(label="Horizontal offset cm",min=-10000,max=10000)]
    pub offset_x: i32,
    #[inspect(label="Vertical offset cm",min=-10000,max=10000)]
    pub offset_z: i32,
}
impl Default for CameraTarget2D {
    fn default() -> Self {
        Self {
            enabled: true,
            priority: 0,
            zoom: 100,
            offset_x: 0,
            offset_z: 0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitRig {
    center: [f64; 3],
    yaw: f64,
    pitch: f64,
    height: f64,
    view: [f64; 2],
    perspective: bool,
    free: bool,
}
/// Camera data persisted separately from the level. Restoring a pose keeps
/// the destination viewport's dimensions.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CameraPose {
    center: [f64; 3],
    yaw: f64,
    pitch: f64,
    height: f64,
    perspective: bool,
    free: bool,
}

/// Outgoing segment on a camera track. A projection change is always a cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum CameraCurve {
    #[default]
    Smooth,
    Linear,
    Cut,
}

impl CameraPose {
    /// Blend the shortest turn. A free camera travels between eye positions,
    /// while an orbit camera keeps a common subject framed during a turn.
    pub fn sample(self, end: Self, t: f64, curve: CameraCurve) -> Option<Self> {
        use std::f64::consts::{PI, TAU};
        let (mut a, mut b) = (OrbitRig::default(), OrbitRig::default());
        if !t.is_finite() || !a.restore(self) || !b.restore(end) {
            return None;
        }
        if t >= 1. {
            return Some(end);
        }
        if t <= 0. || self.perspective != end.perspective || curve == CameraCurve::Cut {
            return Some(self);
        }
        let t = if curve == CameraCurve::Smooth {
            t * t * (3. - 2. * t)
        } else {
            t
        };
        let mix = |x: f64, y: f64| x + (y - x) * t;
        let turn = (b.yaw - a.yaw + PI).rem_euclid(TAU) - PI;
        let mut rig = a;
        rig.yaw = (a.yaw + turn * t).rem_euclid(TAU);
        rig.height = mix(a.height, b.height);
        rig.free = a.free || b.free;
        if rig.free {
            let pitch = |c: OrbitRig| {
                let (s, c) = c.tilt();
                s.atan2(c)
            };
            rig.pitch = mix(pitch(a), pitch(b));
            let (p, q) = (a.eye(), b.eye());
            let forward = rig.basis()[2];
            rig.center =
                std::array::from_fn(|i| mix(p[i], q[i]) + forward[i] * rig.height.max(40.));
        } else {
            rig.pitch = mix(a.pitch, b.pitch);
            rig.center = std::array::from_fn(|i| mix(a.center[i], b.center[i]));
        }
        Some(rig.pose())
    }
}

impl Default for OrbitRig {
    fn default() -> Self {
        Self {
            center: [0.; 3],
            yaw: 0.,
            pitch: 0.8_f64.asin(),
            height: 26.,
            view: [720., 480.],
            perspective: false,
            free: false,
        }
    }
}
impl OrbitRig {
    pub fn new(view: [f64; 2], height: f64) -> Option<Self> {
        if !view
            .into_iter()
            .chain([height])
            .all(|v| v.is_finite() && v > 0.)
        {
            return None;
        }
        Some(Self {
            view,
            height,
            ..Default::default()
        })
    }
    /// Use the camera boom in the same projection as the editor's
    /// perspective viewport. The orbit pivot is at the projection distance.
    pub fn from_boom(view: [f64; 2], sample: crate::physics::CameraSample) -> Option<Self> {
        let eye = sample.eye;
        let focus = sample.focus;
        let (x, y, z) = (eye.x - focus.x, eye.y - focus.y, eye.z - focus.z);
        let horizontal = x.hypot(z);
        let length = horizontal.hypot(y);
        if horizontal < 1e-6 || !length.is_finite() {
            return None;
        }
        let mut rig = Self::new(view, 40.)?;
        let pose = CameraPose {
            center: [
                eye.x - 40. * x / length,
                eye.y - 40. * y / length,
                eye.z - 40. * z / length,
            ],
            yaw: x.atan2(z),
            pitch: y.atan2(horizontal),
            height: 40.,
            perspective: true,
            free: true,
        };
        rig.restore(pose).then_some(rig)
    }
    pub fn center(&self) -> [f64; 3] {
        self.center
    }
    pub fn height(&self) -> f64 {
        self.height
    }
    pub fn perspective(&self) -> bool {
        self.perspective
    }
    pub fn set_perspective(&mut self, on: bool) {
        self.perspective = on;
        if !on {
            self.free = false;
        }
    }
    pub fn pose(&self) -> CameraPose {
        CameraPose {
            center: self.center,
            yaw: self.yaw,
            pitch: self.pitch,
            height: self.height,
            perspective: self.perspective,
            free: self.free,
        }
    }
    pub fn restore(&mut self, pose: CameraPose) -> bool {
        if !pose
            .center
            .iter()
            .all(|n| n.is_finite() && n.abs() <= 1.0e7)
            || !pose.yaw.is_finite()
            || pose.pitch.abs() >= std::f64::consts::FRAC_PI_2
            || !pose.pitch.is_finite()
            || !(0.001..=100000.).contains(&pose.height)
            || (pose.free && !pose.perspective)
        {
            return false;
        }
        self.center = pose.center;
        self.yaw = pose.yaw.rem_euclid(std::f64::consts::TAU);
        self.pitch = pose.pitch;
        self.height = pose.height;
        self.perspective = pose.perspective;
        self.free = pose.free;
        true
    }
    /// Camera right, up and forward in map display space, shared by
    /// screen-space panning, flight and ray construction.
    fn basis(&self) -> [[f64; 3]; 3] {
        let (u, v) = self.yaw.sin_cos();
        let (s, c) = self.tilt();
        [[v, 0., -u], [-u * s, c, -v * s], [-u * c, -s, -v * c]]
    }
    pub fn depth(&self, point: [f64; 3]) -> f64 {
        let eye = self.eye();
        self.basis()[2]
            .iter()
            .enumerate()
            .map(|(i, n)| n * (point[i] - eye[i]))
            .sum()
    }
    /// World ray parameterized by camera-space depth, so clipping uses
    /// the exact near and far values from the corresponding scene view.
    pub fn ray(&self, screen: [f64; 2]) -> ([f64; 3], [f64; 3]) {
        let [right, up, forward] = self.basis();
        let [x, y] =
            std::array::from_fn(|i| (screen[i] - self.view[i] * 0.5) / self.pixels_per_unit());
        let offset: [f64; 3] = std::array::from_fn(|i| x * right[i] - y * up[i]);
        let eye = self.eye();
        if self.perspective {
            (
                eye,
                std::array::from_fn(|i| forward[i] + offset[i] / self.height.max(40.)),
            )
        } else {
            (std::array::from_fn(|i| eye[i] + offset[i]), forward)
        }
    }
    pub fn intersect_plane(&self, screen: [f64; 2], y: f64) -> Option<[f64; 2]> {
        if !screen.iter().all(|n| n.is_finite()) || !y.is_finite() {
            return None;
        }
        let (origin, dir) = self.ray(screen);
        if dir[1].abs() < 1e-9 {
            return None;
        }
        let t = (y - origin[1]) / dir[1];
        if !(0.01..=1000.).contains(&t) {
            return None;
        }
        Some([origin[0] + dir[0] * t, origin[2] + dir[2] * t])
    }
    /// Turn around the eye, preserving position and perspective scale.
    pub fn look(&mut self, delta: [f64; 2]) {
        if !delta.iter().all(|d| d.is_finite()) {
            return;
        }
        let eye = self.eye();
        let (s, c) = self.tilt();
        self.pitch = (s.atan2(c) + delta[1] * 0.004).clamp(-1.54, 1.54);
        self.yaw = (self.yaw - delta[0] * 0.004).rem_euclid(std::f64::consts::TAU);
        self.free = true;
        self.perspective = true;
        let forward = self.basis()[2];
        self.focus(std::array::from_fn(|i| {
            eye[i] + forward[i] * self.height.max(40.)
        }));
    }
    /// Move by a distance in scene units. Vertical motion follows world Y.
    pub fn fly(&mut self, axes: [f64; 3], distance: f64) {
        let [right, _, forward] = self.basis();
        let direction: [f64; 3] = std::array::from_fn(|i| {
            right[i] * axes[0] + forward[i] * axes[2] + if i == 1 { axes[1] } else { 0. }
        });
        let length = direction[0].hypot(direction[1]).hypot(direction[2]);
        if length < 1e-10 || !length.is_finite() || !distance.is_finite() {
            return;
        }
        self.focus(std::array::from_fn(|i| {
            self.center[i] + distance * direction[i] / length
        }));
    }
    pub fn screen_delta(&self, delta: [f64; 2]) -> [f64; 3] {
        let [right, up, _] = self.basis();
        std::array::from_fn(|i| (delta[0] * right[i] - delta[1] * up[i]) / self.pixels_per_unit())
    }
    pub fn truck(&mut self, delta: [f64; 2]) {
        let shift = self.screen_delta(delta);
        self.focus(std::array::from_fn(|i| self.center[i] - shift[i]));
    }
    /// Orthographic companion views have no dependency on a ground-plane
    /// intersection. Avoid an exactly vertical look vector at the top pole.
    pub fn orthographic(&self, axis: usize) -> Self {
        let mut rig = *self;
        rig.set_perspective(false);
        rig.align(axis);
        rig.pitch = if axis == 1 {
            std::f64::consts::FRAC_PI_2 - 1e-4
        } else {
            0.
        };
        rig
    }
    /// Match the orthographic scale on the plane through the orbit target.
    pub fn field_of_view(&self) -> f64 {
        2. * (0.5 * self.height / self.height.max(40.))
            .atan()
            .to_degrees()
    }
    fn tilt(&self) -> (f64, f64) {
        let pitch = if self.perspective && !self.free {
            self.pitch
                .max(self.field_of_view().to_radians() * 0.5 + 0.04)
        } else {
            self.pitch
        };
        pitch.sin_cos()
    }
    pub fn scale_at(&self, p: [f64; 3]) -> f64 {
        if !self.perspective {
            return self.pixels_per_unit();
        }
        let [x, y, z] = std::array::from_fn(|i| p[i] - self.center[i]);
        let (u, v) = self.yaw.sin_cos();
        let (s, c) = self.tilt();
        let d = self.height.max(40.);
        self.pixels_per_unit() * d / (d - (u * x + v * z) * c - y * s).max(0.01)
    }
    /// Conservative bound for staging editor markers. Use a depth-scaled
    /// margin for perspective views, including spheres crossing the near plane.
    pub fn sphere_visible(&self, at: [f64; 3], radius: f64) -> bool {
        let depth = self.depth(at);
        if depth + radius < 0.01 || depth - radius > 1000. {
            return false;
        }
        if self.perspective && depth <= radius {
            return true;
        }
        let p = self.project(at);
        let margin = self.scale_at(at) * radius;
        (0..2).all(|i| {
            let half = self.view[i] / 2.;
            let slant = if self.perspective {
                (half / (self.height.max(40.) * self.pixels_per_unit())).hypot(1.)
            } else {
                1.
            };
            (p[i] - half).abs() <= half + margin * slant
        })
    }
    pub fn pixels_per_unit(&self) -> f64 {
        self.view[1] / self.height
    }
    pub fn focus(&mut self, center: [f64; 3]) {
        if center.iter().all(|v| v.is_finite()) {
            self.center = center;
        }
    }
    /// Preserve focus and zoom while changing the editing direction.
    /// A small inclination keeps projection onto the ground invertible.
    pub fn align(&mut self, axis: usize) {
        self.free = false;
        self.yaw = if axis == 0 {
            std::f64::consts::FRAC_PI_2
        } else {
            0.
        };
        self.pitch = if axis == 1 { 1.56 } else { 0.08 };
    }
    pub fn orbit(&mut self, delta: [f64; 2]) {
        if delta.iter().all(|v| v.is_finite()) {
            self.free = false;
            self.yaw = (self.yaw - delta[0] * 0.008).rem_euclid(std::f64::consts::TAU);
            self.pitch = (self.pitch + delta[1] * 0.006).clamp(0.22, 1.46);
        }
    }
    pub fn zoom(&mut self, factor: f64) {
        if factor.is_finite() && factor > 0. {
            self.height = (self.height * factor).clamp(4., 128.);
        }
    }
    pub fn eye(&self) -> [f64; 3] {
        let (u, v) = self.yaw.sin_cos();
        let (s, c) = self.tilt();
        let d = self.height.max(40.);
        [
            self.center[0] + u * c * d,
            self.center[1] + s * d,
            self.center[2] + v * c * d,
        ]
    }
    pub fn project(&self, p: [f64; 3]) -> [f64; 2] {
        let [x, y, z] = std::array::from_fn(|i| p[i] - self.center[i]);
        let (u, v) = self.yaw.sin_cos();
        let (s, c) = self.tilt();
        let k = self.scale_at(p);
        [
            self.view[0] * 0.5 + (v * x - u * z) * k,
            self.view[1] * 0.5 + ((u * x + v * z) * s - y * c) * k,
        ]
    }
    /// Unproject onto an infinite plane, without clipping. Use
    /// `intersect_plane` for editing a visible surface.
    pub fn plane(&self, screen: [f64; 2], y: f64) -> [f64; 2] {
        let (origin, dir) = self.ray(screen);
        let t = (y - origin[1]) / dir[1].abs().max(1e-9).copysign(dir[1]);
        [origin[0] + dir[0] * t, origin[2] + dir[2] * t]
    }
    pub fn delta(&self, delta: [f64; 2]) -> [f64; 2] {
        let mid = self.view.map(|d| d * 0.5);
        self.plane_delta(mid, [mid[0] + delta[0], mid[1] + delta[1]], self.center[1])
    }
    pub fn plane_delta(&self, start: [f64; 2], end: [f64; 2], height: f64) -> [f64; 2] {
        let a = self.plane(start, height);
        let b = self.plane(end, height);
        [b[0] - a[0], b[1] - a[1]]
    }
    pub fn pan(&mut self, delta: [f64; 2]) {
        if self.free {
            self.truck(delta);
            return;
        }
        let [x, z] = self.delta(delta);
        self.focus([self.center[0] - x, self.center[1], self.center[2] - z]);
    }
    pub fn axis(&self, index: usize) -> [f64; 2] {
        self.axis_at([0.; 3], index)
    }
    pub fn axis_at(&self, at: [f64; 3], index: usize) -> [f64; 2] {
        if index > 2 {
            return [0.; 2];
        }
        let [right, up, forward] = self.basis();
        let k = self.scale_at(at);
        let p = self.project(at);
        let offset = if self.perspective {
            forward[index] / self.depth(at).max(0.01)
        } else {
            0.
        };
        [
            k * right[index] - (p[0] - self.view[0] * 0.5) * offset,
            -k * up[index] - (p[1] - self.view[1] * 0.5) * offset,
        ]
    }
    pub fn along_axis(&self, index: usize, delta: [f64; 2]) -> f64 {
        self.along_axis_at([0.; 3], index, delta)
    }
    pub fn along_axis_at(&self, at: [f64; 3], index: usize, delta: [f64; 2]) -> f64 {
        if index >= 3 {
            return 0.;
        }
        let mut dir = [0.; 3];
        dir[index] = 1.;
        self.along_direction(at, dir, delta)
    }
    /// Differential screen projection of a world direction at a specific pivot.
    fn projected_direction(&self, at: [f64; 3], dir: [f64; 3]) -> [f64; 2] {
        let axes: [[_; 2]; 3] = std::array::from_fn(|i| self.axis_at(at, i));
        std::array::from_fn(|j| (0..3).map(|i| dir[i] * axes[i][j]).sum())
    }
    pub fn along_direction(&self, at: [f64; 3], dir: [f64; 3], delta: [f64; 2]) -> f64 {
        let [x, y] = self.projected_direction(at, dir);
        let len = x * x + y * y;
        if len < 1e-8 {
            return 0.;
        }
        let shift = (x * delta[0] + y * delta[1]) / len;
        if !self.perspective {
            return shift;
        }
        let denom = 1.
            - shift
                * self.basis()[2]
                    .into_iter()
                    .zip(dir)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
                / self.depth(at).max(0.01);
        if denom < 1e-6 { 0. } else { shift / denom }
    }
    pub fn handle(&self, index: usize) -> [f64; 2] {
        self.handle_at([0.; 3], index)
    }
    pub fn handle_at(&self, at: [f64; 3], index: usize) -> [f64; 2] {
        if index >= 3 {
            return [0.; 2];
        }
        let mut dir = [0.; 3];
        dir[index] = 1.;
        self.direction_handle(at, dir)
    }
    pub fn direction_handle(&self, at: [f64; 3], dir: [f64; 3]) -> [f64; 2] {
        let [x, y] = self.projected_direction(at, dir);
        if x.hypot(y) < 1e-4 {
            return [0.; 2];
        }
        let k = 36. / x.hypot(y).max(1e-12);
        [x * k, y * k]
    }
}
#[test]
fn orbit_project_unproject_and_axis_drags_agree() {
    let mut rig = OrbitRig::default();
    assert!((rig.eye()[2] - 24.).abs() < 1e-10);
    for i in 0..30 {
        rig.orbit([37., if i < 15 { 21. } else { -42. }]);
        rig.zoom(0.94);
        rig.pan([5., -6.]);
        let pos = [3.2, 8.1, -7.6];
        let [x, z] = rig.plane(rig.project(pos), pos[1]);
        assert!((pos[0] - x).abs() < 1e-8 && (pos[2] - z).abs() < 1e-8);
        for axis in 0..3 {
            let delta = rig.axis(axis).map(|v| v * 1.4);
            assert!((rig.along_axis(axis, delta) - 1.4).abs() < 1e-8);
        }
    }
}

#[test]
fn perspective_round_trips_off_center_drag_planes() {
    let mut rig = OrbitRig::default();
    rig.set_perspective(true);
    rig.focus([4., 1., -7.]);
    rig.orbit([45., -95.]);
    for p in [[6., 2., 3.], [-5., -1., -13.], [4., 1., -7.]] {
        let hit = rig.plane(rig.project(p), p[1]);
        assert!((p[0] - hit[0]).abs() < 1e-7 && (p[2] - hit[1]).abs() < 1e-7);
    }
}

#[test]
fn eye_navigation_sight_lines_and_handles_have_one_basis() {
    let mut c = OrbitRig::default();
    c.set_perspective(true);
    let eye = c.eye();
    c.look([364., -300.]);
    assert!(c.eye().iter().zip(eye).all(|(a, b)| (a - b).abs() < 1e-8));
    assert_eq!(c.intersect_plane([360., 240.], 0.), None);
    let old = c.eye();
    c.fly([1., 1., 1.], 3.);
    assert!(
        (c.eye()
            .iter()
            .zip(old)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            - 9.)
            .abs()
            < 1e-8
    );
    c.look([-340., 285.]);
    let point = [1., 1., 2.];
    let projected = c.project(point);
    let hit = c.intersect_plane(projected, point[1]).unwrap();
    assert!((hit[0] - point[0]).hypot(hit[1] - point[2]) < 1e-7);
    for axis in 0..3 {
        let mut target = point;
        target[axis] += 1.85;
        let other = c.project(target);
        let n = c.along_axis_at(
            point,
            axis,
            [other[0] - projected[0], other[1] - projected[1]],
        );
        assert!((n - 1.85).abs() < 1e-8);
        let ortho = c.orthographic(axis);
        let v = ortho.screen_delta([20., -38.]);
        let screen = ortho.project(std::array::from_fn(|i| ortho.center()[i] + v[i]));
        assert!((screen[0] - 380.).hypot(screen[1] - 202.) < 1e-8);
    }
    let mut pose = c.pose();
    pose.height = f64::NAN;
    let before = c;
    assert!(!c.restore(pose));
    assert_eq!(c, before);
}

#[test]
fn camera_curves_preserve_eye_or_target_and_cut_between_projections() {
    let mut a = OrbitRig {
        yaw: std::f64::consts::TAU - 0.2,
        ..OrbitRig::default()
    };
    let mut b = a;
    b.yaw = 0.2;
    b.focus([12., 0., 0.]);
    let mut sample = OrbitRig::default();
    assert!(
        sample.restore(
            a.pose()
                .sample(b.pose(), 0.25, CameraCurve::Linear)
                .unwrap()
        )
    );
    assert!((sample.yaw.sin() - (-0.1_f64).sin()).abs() < 1e-7);
    assert_eq!(sample.center(), [3., 0., 0.]);
    assert!(
        a.pose()
            .sample(b.pose(), 0.25, CameraCurve::Smooth)
            .unwrap()
            .center[0]
            < 3.
    );
    assert_eq!(
        a.pose().sample(b.pose(), 0.999, CameraCurve::Cut),
        Some(a.pose())
    );
    b.look([90., 90.]);
    assert_eq!(
        a.pose().sample(b.pose(), 0.5, CameraCurve::Linear),
        Some(a.pose())
    );
    assert_eq!(
        a.pose().sample(b.pose(), 1., CameraCurve::Cut),
        Some(b.pose())
    );
    a.look([-120., -30.]);
    assert!(sample.restore(a.pose().sample(b.pose(), 0.5, CameraCurve::Smooth).unwrap()));
    for i in 0..3 {
        assert!((sample.eye()[i] - (a.eye()[i] + b.eye()[i]) * 0.5).abs() < 1e-7);
    }
    assert!(
        a.pose()
            .sample(b.pose(), f64::NAN, CameraCurve::Linear)
            .is_none()
    );
}

#[test]
fn directed_handles_invert_perspective_motion() {
    let mut camera = OrbitRig::default();
    camera.orbit([58., 30.]);
    let pos = [1., 0.5, 2.];
    for perspective in [false, true] {
        camera.perspective = perspective;
        let dir = [0.6, 0., -0.8];
        let p = camera.project(pos);
        let q = camera.project(std::array::from_fn(|i| pos[i] + dir[i] * 1.75));
        let distance = camera.along_direction(pos, dir, [q[0] - p[0], q[1] - p[1]]);
        assert!((distance - 1.75).abs() < 1e-6, "{distance}");
        let [x, y] = camera.direction_handle(pos, dir);
        assert!((x.hypot(y) - 36.).abs() < 1e-6);
    }
}

#[test]
fn boom_projection_and_ground_rays_agree_in_portrait_and_landscape() {
    use xrack_runtime::Point3D;
    let sample = crate::physics::CameraSample {
        eye: Point3D::new(3., 4., 6.),
        focus: Point3D::new(1., 0., 1.),
        distance: 6.,
        blocked: false,
    };
    for view in [[720., 480.], [390., 844.], [0.75, 1.]] {
        let camera = OrbitRig::from_boom(view, sample).unwrap();
        for (x, y) in camera.eye().into_iter().zip([3., 4., 6.]) {
            assert!((x - y).abs() < 1.0e-8);
        }
        let target = [0.8, 0., 1.2];
        let at = camera.intersect_plane(camera.project(target), 0.).unwrap();
        assert!((at[0] - 0.8).abs() < 1.0e-8 && (at[1] - 1.2).abs() < 1.0e-8);
    }
}
