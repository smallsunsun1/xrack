use rapier3d::{
    parry::{query::ShapeCastOptions, shape::Shape},
    prelude::{Pose, QueryPipeline, Rotation, Vector},
};

#[derive(Clone, Copy, Default)]
pub(super) struct WallOptions {
    pub slide_speed: f32,
    jump_speed: f32,
    lock_seconds: f64,
}

impl WallOptions {
    pub(super) fn new(slide: f64, jump: f64, lock_seconds: f64) -> Option<Self> {
        let [slide_speed, jump_speed] = [slide as f32, jump as f32];
        (slide_speed.is_finite()
            && slide_speed >= 0.0
            && jump_speed.is_finite()
            && jump_speed >= 0.0
            && lock_seconds.is_finite()
            && lock_seconds >= 0.0)
            .then_some(Self {
                slide_speed,
                jump_speed,
                lock_seconds,
            })
    }
}

#[derive(Clone, Default)]
pub(super) struct WallMotion {
    options: WallOptions,
    pub normal: Option<Vector>,
    pub sliding: bool,
    pub jump_count: i64,
    pub(super) push: Vector,
    pub(super) lock_seconds: f64,
    pub(super) launch: bool,
}

impl WallMotion {
    pub(super) fn configure(&mut self, options: WallOptions) {
        self.options = options;
        if !self.enabled() {
            self.normal = None;
        }
        if options.slide_speed == 0.0 {
            self.sliding = false;
        }
        if options.jump_speed == 0.0 {
            self.stop_push();
        }
    }

    fn enabled(&self) -> bool {
        self.options.slide_speed > 0.0 || self.options.jump_speed > 0.0
    }

    pub(super) fn can_jump(&self) -> bool {
        self.options.jump_speed > 0.0 && !self.launch && self.lock_seconds == 0.0
    }

    pub(super) fn start_jump(&mut self, normal: Vector) -> Vector {
        self.push = normal * self.options.jump_speed;
        self.lock_seconds = self.options.lock_seconds;
        self.launch = true;
        self.normal = None;
        self.sliding = false;
        self.jump_count = self.jump_count.saturating_add(1);
        self.push
    }

    pub(super) fn take_push(&mut self, seconds: f64) -> Option<Vector> {
        let active = std::mem::take(&mut self.launch) || self.lock_seconds > 0.0;
        self.lock_seconds = (self.lock_seconds - seconds).max(0.0);
        active.then_some(self.push)
    }

    pub(super) fn stop_push(&mut self) {
        self.launch = false;
        self.lock_seconds = 0.0;
    }

    pub(super) fn clear(&mut self) {
        self.stop_push();
        self.normal = None;
        self.sliding = false;
    }

    pub(super) fn reframe(&mut self, rotation: Rotation) {
        self.push = rotation * self.push;
        self.normal = self.normal.map(|normal| rotation * normal);
    }

    pub(super) fn slide_limit(&self, normal: Option<Vector>, input: Vector) -> Option<f32> {
        (self.options.slide_speed > 0.0 && normal.is_some_and(|normal| input.dot(normal) < -1e-4))
            .then_some(self.options.slide_speed)
    }

    /// Keep a wall only while the capsule still touches eligible geometry.
    pub(super) fn contact(
        &self,
        query: &QueryPipeline<'_>,
        shape: &dyn Shape,
        pose: Pose,
        skin: f32,
        floor_cosine: f32,
        movement: Vector,
    ) -> Option<Vector> {
        if !self.enabled() {
            return None;
        }
        let probe = |direction: Vector| {
            let direction = Vector::new(direction.x, 0.0, direction.z).try_normalize()?;
            let (_, hit) = query.cast_shape(
                &pose,
                direction,
                shape,
                ShapeCastOptions {
                    // The movement solver leaves a skin gap at the wall.
                    max_time_of_impact: skin + 0.001,
                    target_distance: skin,
                    stop_at_penetration: false,
                    compute_impact_geometry_on_penetration: true,
                },
            )?;
            let normal = hit.normal1;
            // Keep near-vertical faces distinct from slopes and ceilings.
            if normal.y.abs() > 0.35 || normal.y >= floor_cosine {
                return None;
            }
            let horizontal = Vector::new(normal.x, 0.0, normal.z).try_normalize()?;
            (direction.dot(horizontal) < -1e-4).then_some(horizontal)
        };
        self.normal
            .and_then(|normal| probe(-normal))
            .or_else(|| probe(movement))
    }
}
