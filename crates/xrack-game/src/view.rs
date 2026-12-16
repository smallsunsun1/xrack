//! Orthographic editor orbit rig. Rendering, HUD anchors, picking and
//! world-space drags share the same basis in logical viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitRig {
    center: [f64; 3],
    yaw: f64,
    pitch: f64,
    height: f64,
    view: [f64; 2],
}
impl Default for OrbitRig {
    fn default() -> Self {
        Self {
            center: [0.; 3],
            yaw: 0.,
            pitch: 0.8_f64.asin(),
            height: 26.,
            view: [720., 480.],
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
    pub fn center(&self) -> [f64; 3] {
        self.center
    }
    pub fn height(&self) -> f64 {
        self.height
    }
    pub fn pixels_per_unit(&self) -> f64 {
        self.view[1] / self.height
    }
    pub fn focus(&mut self, center: [f64; 3]) {
        if center.iter().all(|v| v.is_finite()) {
            self.center = center;
        }
    }
    pub fn orbit(&mut self, delta: [f64; 2]) {
        if delta.iter().all(|v| v.is_finite()) {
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
        let (s, c) = self.pitch.sin_cos();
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
        let (s, c) = self.pitch.sin_cos();
        let k = self.pixels_per_unit();
        [
            self.view[0] * 0.5 + (v * x - u * z) * k,
            self.view[1] * 0.5 + ((u * x + v * z) * s - y * c) * k,
        ]
    }
    pub fn plane(&self, [px, py]: [f64; 2], y: f64) -> [f64; 2] {
        let (u, v) = self.yaw.sin_cos();
        let (s, c) = self.pitch.sin_cos();
        let dx = (px - self.view[0] * 0.5) / self.pixels_per_unit();
        let dz =
            ((py - self.view[1] * 0.5) / self.pixels_per_unit() + (y - self.center[1]) * c) / s;
        [
            self.center[0] + v * dx + u * dz,
            self.center[2] - u * dx + v * dz,
        ]
    }
    pub fn delta(&self, delta: [f64; 2]) -> [f64; 2] {
        let a = self.plane([0.; 2], 0.);
        let b = self.plane(delta, 0.);
        [b[0] - a[0], b[1] - a[1]]
    }
    pub fn pan(&mut self, delta: [f64; 2]) {
        let [x, z] = self.delta(delta);
        self.focus([self.center[0] - x, self.center[1], self.center[2] - z]);
    }
    pub fn axis(&self, index: usize) -> [f64; 2] {
        let a = self.project([0.; 3]);
        let b = self.project(std::array::from_fn(|i| if i == index { 1. } else { 0. }));
        [b[0] - a[0], b[1] - a[1]]
    }
    pub fn along_axis(&self, index: usize, delta: [f64; 2]) -> f64 {
        let [x, y] = self.axis(index);
        (x * delta[0] + y * delta[1]) / (x * x + y * y).max(1e-12)
    }
    pub fn handle(&self, index: usize) -> [f64; 2] {
        let [x, y] = self.axis(index);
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
