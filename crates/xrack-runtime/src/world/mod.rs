//! Typed world transactions for native applications and XR components.
//! Save files contain placement identities. Live slot tickets are local to one world.
use crate::{
    Brush, Color, Font, Image, ImageRendering, Length, PhysicsContact3D, PhysicsWorld3D, Point2D,
    Point3D, Quaternion3D, TextureData2D, Transform2D, Transform3D, Vector2D, Vector3D,
};
use std::collections::{HashMap, HashSet};
mod archive;
#[doc(hidden)]
pub mod bridge;
#[doc(hidden)]
pub mod calls;
pub mod grid;
mod layout;
mod lifecycle;
mod simulation;
mod spawn;
pub(crate) use spawn::SpawnContext;
pub use spawn::{GameSpawnBodies, GameSpawnPool, GameSpawnSensors};
#[cfg(test)]
mod tests;
use layout::*;

macro_rules! rust_type {
    ([$t:ident])=>{Vec<$t>};
    ($t:ident)=>{$t};
}
macro_rules! record {
    // This DSL record is already owned by the physics runtime.
    (RigidBodyMotion3D { $($field:tt)* }) => {
        pub use crate::PhysicsBodyMotion3D as RigidBodyMotion3D;
    };
    ($name:ident { $($field:ident : $kind:tt => $key:literal,)* })=>{
        #[derive(Clone,Debug,Default,PartialEq)]
        pub struct $name { $(pub $field:rust_type!($kind),)* }
    };
}
macro_rules! variants {
    ($name:ident { $first:ident $(,$variant:ident)* })=>{
        #[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
        pub enum $name { #[default] $first, $($variant),* }
    };
}
macro_rules! payload {
    ($name:ident {$first:ident $(($($key:ident:$ty:ident),+))? $(, $variant:ident $(($($slot:ident:$field:ident),+))?)*})=>{
        #[derive(Clone,Debug,PartialEq)]
        pub enum $name { $first $(($($ty),+))? $(, $variant $(($($field),+))?)* }
        impl Default for $name {
            fn default()->Self {Self::$first $(($(<$ty>::default()),+))?}
        }
    };
}
xrack_syntax::world_schema!(record, variants);
xrack_syntax::native_schema!(record, variants, payload);
impl Copy for GameSpawnHandle {}
impl Copy for GameSpawnPose {}
impl GameSpawnHandle {
    pub const INVALID: Self = Self {
        slot: -1,
        ticket: 0,
    };
    fn key(self) -> String {
        format!("{}:{}", self.slot, self.ticket)
    }
}

pub struct GameWorld {
    pub config: WorldConfig,
    frame: WorldFrame,
    sim: PhysicsWorld3D,
}

impl WorldConfig {
    /// Defaults used by the declarative GameWorld component.
    pub fn new(
        world_id: impl Into<String>,
        rooms: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            world_id: world_id.into(),
            rooms: rooms.into_iter().map(Into::into).collect(),
            gravity: Vector3D::new(0., -9.81, 0.),
            capacity: 256,
            contact_prediction: 0.1,
            report_contacts: true,
            ..Default::default()
        }
    }
}

impl GameWorld {
    pub fn new(config: WorldConfig) -> Self {
        Self {
            sim: PhysicsWorld3D::new(config.gravity, 1. / 60.),
            config,
            frame: WorldFrame::default(),
        }
    }
    pub fn frame(&self) -> &WorldFrame {
        &self.frame
    }
    pub fn snapshot(&self) -> WorldSnapshot {
        self.frame.snapshot.clone()
    }
    pub fn save(&self) -> Vec<String> {
        self.frame.snapshot.encode()
    }
    pub fn load(&mut self, tokens: &[String]) -> bool {
        self.restore(WorldSnapshot::decode(tokens).unwrap_or_default())
    }
    pub fn find(&self, id: &str, part: &str) -> Option<GameSpawnHandle> {
        self.frame
            .entities
            .iter()
            .find(|e| e.id == id && e.part == part)
            .map(|e| e.handle)
    }
    pub fn get(&self, h: GameSpawnHandle) -> Option<&WorldItem> {
        self.frame.snapshot.items.get(self.frame.index(h)?)
    }
    pub fn spatial(&self, h: GameSpawnHandle) -> Option<&GameSpawnSlot> {
        self.frame.index(h)?;
        self.frame.slots.get(h.slot as usize)
    }
    pub fn transform(&self, h: GameSpawnHandle) -> Option<Transform3D> {
        self.frame.matrix(self.frame.index(h)?)
    }
    fn execute(&mut self, request: WorldRequest) -> bool {
        self.frame.apply(&self.config, &self.sim, request);
        self.frame.ok
    }
    pub fn start(&mut self, room: impl Into<String>) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Start,
            name: room.into(),
            ..Default::default()
        })
    }
    pub fn enter(&mut self, room: impl Into<String>) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Enter,
            name: room.into(),
            ..Default::default()
        })
    }
    pub fn restore(&mut self, saved: WorldSnapshot) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Restore,
            saved,
            ..Default::default()
        })
    }
    pub fn instantiate(&mut self, placement: WorldPlacement) -> Option<GameSpawnHandle> {
        self.execute(WorldRequest {
            op: WorldOp::Instantiate,
            placement,
            ..Default::default()
        })
        .then_some(self.frame.result)
    }
    pub fn respawn(&mut self, id: impl Into<String>) -> Option<GameSpawnHandle> {
        self.execute(WorldRequest {
            op: WorldOp::Respawn,
            name: id.into(),
            ..Default::default()
        })
        .then_some(self.frame.result)
    }
    pub fn remove(&mut self, handle: GameSpawnHandle) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Remove,
            handle,
            ..Default::default()
        })
    }
    pub fn carry(&mut self, handle: GameSpawnHandle) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Carry,
            handle,
            ..Default::default()
        })
    }
    pub fn park(&mut self, handle: GameSpawnHandle) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Park,
            handle,
            ..Default::default()
        })
    }
    pub fn set_value(&mut self, handle: GameSpawnHandle, value: i64) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::SetValue,
            handle,
            value,
            ..Default::default()
        })
    }
    pub fn set_data(&mut self, handle: GameSpawnHandle, data: Vec<String>) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::SetData,
            handle,
            data,
            ..Default::default()
        })
    }
    pub fn move_local(&mut self, handle: GameSpawnHandle, pose: GameSpawnPose) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Move,
            handle,
            pose,
            ..Default::default()
        })
    }
    pub fn set_transform(
        &mut self,
        handle: GameSpawnHandle,
        rotation: Vector3D,
        scale: Vector3D,
    ) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Transform,
            handle,
            vector: rotation,
            scale,
            ..Default::default()
        })
    }
    pub fn apply_edits(&mut self, edits: Vec<WorldEdit>) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Edit,
            edits,
            ..Default::default()
        })
    }
    pub fn reparent(
        &mut self,
        handle: GameSpawnHandle,
        owner: GameSpawnHandle,
        keep: bool,
    ) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Reparent,
            handle,
            owner,
            keep,
            ..Default::default()
        })
    }
    pub fn apply_impulse(&mut self, handle: GameSpawnHandle, vector: Vector3D) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Impulse,
            handle,
            vector,
            ..Default::default()
        })
    }
    pub fn drive_joint(&mut self, name: impl Into<String>, target: f64) -> bool {
        self.execute(WorldRequest {
            op: WorldOp::Drive,
            name: name.into(),
            target,
            ..Default::default()
        })
    }
    pub fn step_physics(&mut self, map_motion: impl Fn(Vector3D) -> Vector2D) -> bool {
        if !self.execute(WorldRequest {
            op: WorldOp::Advance,
            ..Default::default()
        }) {
            return false;
        }
        let mut edits = self.frame.pending.clone();
        for edit in &mut edits {
            let old = self.frame.snapshot.items[edit.index as usize].pose;
            let d = map_motion(delta(old.position, edit.position));
            edit.center = shift(old.center, d);
        }
        self.execute(WorldRequest {
            op: WorldOp::Finish,
            edits,
            ..Default::default()
        })
    }
}

fn shift(p: Point2D, d: Vector2D) -> Point2D {
    Point2D::new(Length(p.x.0 + d.x.0), Length(p.y.0 + d.y.0))
}
fn delta(a: Point3D, b: Point3D) -> Vector3D {
    Vector3D::new(b.x - a.x, b.y - a.y, b.z - a.z)
}
fn add(p: Point3D, d: Vector3D) -> Point3D {
    Point3D::new(p.x + d.x, p.y + d.y, p.z + d.z)
}
fn vector(p: Point3D) -> Vector3D {
    Vector3D::new(p.x, p.y, p.z)
}
fn point(v: Vector3D) -> Point3D {
    Point3D::new(v.x, v.y, v.z)
}
const ONE: Vector3D = Vector3D::new(1., 1., 1.);
type Checked<T> = Result<T, WorldStatus>;
