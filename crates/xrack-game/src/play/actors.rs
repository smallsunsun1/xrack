//! Portable scene data and world-space queries.
use super::*;
#[derive(Component, Reflect, Default, Clone, Copy)]
pub struct Motion {
    #[inspect(label="Speed",min=-8,max=8)]
    pub speed: i32,
    #[inspect(label = "Height", min = 0, max = 10)]
    pub height: i32,
    #[inspect(label = "Gravity")]
    pub gravity: bool,
}
#[derive(Component, Reflect, Clone, Copy)]
pub struct SceneLight {
    pub enabled: bool,
    pub rgb: [u8; 3],
    #[inspect(label = "Light power %", min = 0, max = 5000)]
    pub energy: u32,
    #[inspect(label = "Light radius cm", min = 10, max = 5000)]
    pub radius_cm: u32,
    #[inspect(label="Light height cm",min=-1000,max=2000)]
    pub height_cm: i32,
}
impl Default for SceneLight {
    fn default() -> Self {
        Self {
            enabled: true,
            rgb: [255, 185, 98],
            energy: 300,
            radius_cm: 600,
            height_cm: 210,
        }
    }
}
#[derive(Component, Reflect, Clone, Copy)]
pub struct Appearance {
    #[inspect(label="Angle °",min=-360,max=360,step=15)]
    pub yaw: i32,
    #[inspect(label = "Scale %", min = 25, max = 300, step = 25)]
    pub scale: i32,
    #[inspect(label="Spin °/s",min=-180,max=180,step=15)]
    pub spin: i32,
    #[inspect(label="Pitch °",min=-180,max=180,step=15)]
    pub pitch: i32,
    #[inspect(label="Roll °",min=-180,max=180,step=15)]
    pub roll: i32,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            yaw: 0,
            scale: 100,
            spin: 0,
            pitch: 0,
            roll: 0,
        }
    }
}
#[derive(Reflect, Clone, Copy, PartialEq)]
pub enum Geometry {
    #[inspect(name = "sphere", label = "Sphere")]
    Sphere,
    #[inspect(name = "box", label = "Box")]
    Box,
}
#[derive(Component, Reflect, Clone, Copy, PartialEq)]
pub struct Collider {
    #[inspect(label = "Shape")]
    pub shape: Geometry,
    #[inspect(label = "Radius cm", min = 10, max = 400, step = 10)]
    pub radius: i32,
    #[inspect(label = "Bounce %", min = 0, max = 100, step = 10)]
    pub bounce: i32,
}
#[derive(Component, Reflect, Clone, Default, PartialEq)]
pub struct JointLink {
    #[inspect(label = "Rigid body target")]
    pub target: EntityRef,
    #[inspect(label = "Ball joint")]
    pub spherical: bool,
    #[inspect(label = "Anchor X cm", min=-10000, max=10000)]
    pub anchor_x: i32,
    #[inspect(label = "Anchor Y cm", min=-10000, max=10000)]
    pub anchor_y: i32,
    #[inspect(label = "Anchor Z cm", min=-10000, max=10000)]
    pub anchor_z: i32,
}
impl JointLink {
    pub fn anchor(&self, target: [f64; 3]) -> [f64; 3] {
        let delta = [self.anchor_x, self.anchor_y, self.anchor_z];
        std::array::from_fn(|i| target[i] + f64::from(delta[i]) * 0.01)
    }
}
impl Default for Collider {
    fn default() -> Self {
        Self {
            shape: Geometry::Sphere,
            radius: 40,
            bounce: 0,
        }
    }
}
impl Collider {
    pub fn extent(self) -> f64 {
        f64::from(self.radius) * 0.01
    }
    pub fn shape(self) -> Shape {
        let r = self.extent();
        match self.shape {
            Geometry::Sphere => Shape::Sphere(r),
            Geometry::Box => Shape::Box(Vector3D::new(2. * r, 2. * r, 2. * r)),
        }
    }
}
#[derive(Component, Reflect, Clone)]
pub struct Visual {
    #[inspect(label = "Model")]
    pub model: AssetRef,
    #[inspect(label = "RGB", step = 5)]
    pub tint: [u8; 3],
}
impl Default for Visual {
    fn default() -> Self {
        Self {
            model: AssetRef::default(),
            tint: [255; 3],
        }
    }
}
#[derive(Reflect, Clone, Copy, Default, PartialEq)]
pub enum RouteMode {
    #[default]
    #[inspect(name = "loop", label = "Loop")]
    Loop,
    #[inspect(name = "ping-pong", label = "Round trip")]
    PingPong,
    #[inspect(name = "once", label = "One way")]
    Once,
}
#[derive(Clone, Copy, Reflect, Default)]
pub struct Waypoint {
    #[inspect(label="X",min=-36,max=36)]
    pub x: i32,
    #[inspect(label="Z",min=-24,max=24)]
    pub z: i32,
    #[inspect(label = "Hold frames", max = 500, step = 5)]
    pub wait: u32,
}
#[derive(Clone, Component, Reflect)]
pub struct Patrol {
    #[inspect(label = "Mode")]
    pub mode: RouteMode,
    #[inspect(label = "Speed", min = 1, max = 12)]
    pub speed: u32,
    #[inspect(label = "Waypoint")]
    pub points: Vec<Waypoint>,
}
impl Patrol {
    pub fn closed(&self) -> bool {
        self.mode == RouteMode::Loop && !self.points.is_empty()
    }
}
impl Default for Patrol {
    fn default() -> Self {
        Self {
            mode: RouteMode::Loop,
            speed: 3,
            points: vec![
                Waypoint {
                    x: 3,
                    z: 0,
                    wait: 0,
                },
                Waypoint {
                    x: 3,
                    z: 3,
                    wait: 0,
                },
            ],
        }
    }
}
pub fn read<T: Reflect + Default>(map: &WorldMap, id: u32, name: &str) -> Option<T> {
    let fields = map.scene.components(id)?.get(name)?;
    let mut item = T::default();
    for (k, v) in fields {
        if k != "$version" {
            item.write_field(k, v).ok()?;
        }
    }
    Some(item)
}
pub fn visual(map: &WorldMap, id: u32) -> Option<Visual> {
    read(map, id, "Visual")
}
pub fn patrol(map: &WorldMap, id: u32) -> Option<Patrol> {
    read(map, id, "Patrol")
}
pub fn height(map: &WorldMap, id: u32) -> i32 {
    read::<Motion>(map, id, NAME).unwrap_or_default().height
}
pub fn appearance(map: &WorldMap, id: u32) -> Appearance {
    read(map, id, "Appearance").unwrap_or_default()
}
pub fn collider(map: &WorldMap, id: u32) -> Option<Collider> {
    read(map, id, "Collider").or_else(|| {
        read::<Motion>(map, id, NAME)
            .filter(|m| m.gravity)
            .map(|_| Collider::default())
    })
}
pub fn pivot(map: &WorldMap, id: u32) -> f64 {
    // Landings are authored in world space at the root. A traversal actor
    // has no body centre to subtract when reconstructing its visible pose.
    if map
        .scene
        .components(id)
        .is_some_and(|c| c.contains_key("TraversalAgent"))
    {
        return 0.;
    }
    if let Some(motor) = read::<CharacterMotor>(map, id, "CharacterMotor") {
        motor.radius + 0.5 * motor.segment
    } else {
        collider(map, id).map_or(0.4, Collider::extent)
    }
}
pub fn position(map: &WorldMap, p: &Placement) -> [f64; 3] {
    if map
        .scene
        .components(p.id)
        .is_some_and(|d| d.contains_key(crate::scene::TRANSFORM))
        && let Ok(world) = map.world_pose(p.id)
    {
        let v = world.origin();
        return [v.x, v.y, v.z];
    }
    map.map_position(p, f64::from(height(map, p.id)))
}
