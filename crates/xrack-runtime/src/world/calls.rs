//! Typed operations shared by generated Rust and the dynamic value decoder.
use super::*;
use crate::ComponentLifetime;

pub fn spawn(lifetime: &ComponentLifetime, request: PoolRequest) -> Option<PoolUpdate> {
    let ctx = lifetime.spawn.get_or_init(Default::default);
    let change = ctx.pool.try_borrow_mut().ok()?.apply(request);
    // Observers can inspect the pool immediately, after releasing its borrow.
    if change.ok {
        ctx.changed.notify();
    }
    Some(change)
}
pub fn inspect(lifetime: &ComponentLifetime, request: PoolRequest) -> Option<PoolRead> {
    let ctx = lifetime.spawn.get_or_init(Default::default);
    ctx.changed.track();
    Some(ctx.pool.try_borrow().ok()?.inspect(request))
}
pub fn bodies(
    lifetime: &ComponentLifetime,
    request: BodyRequest,
    world: &PhysicsWorld3D,
) -> Option<BodyUpdate> {
    let ctx = lifetime.spawn.get_or_init(Default::default);
    Some(ctx.bodies.try_borrow_mut().ok()?.apply(world, request))
}
pub fn sensors(
    lifetime: &ComponentLifetime,
    request: SensorRequest,
    world: &PhysicsWorld3D,
) -> Option<SensorUpdate> {
    let ctx = lifetime.spawn.get_or_init(Default::default);
    Some(ctx.sensors.try_borrow_mut().ok()?.apply(world, request))
}
pub fn apply(
    config: &WorldConfig,
    mut frame: WorldFrame,
    request: WorldRequest,
    sim: &PhysicsWorld3D,
) -> Option<WorldFrame> {
    if !frame.coherent() {
        return None;
    }
    frame.apply(config, sim, request);
    Some(frame)
}
pub fn query(mut frame: WorldFrame, request: WorldRequest) -> Option<WorldFrame> {
    if !frame.coherent() {
        return None;
    }
    frame.ok = frame.can_reparent(request.handle, request.owner);
    frame.relative = frame
        .relative_pose(request.handle, request.owner)
        .unwrap_or_default();
    Some(frame)
}

impl WorldFrame {
    // A raw MLIR client can bypass the library component. Check indexed
    // references before using an externally supplied frame.
    fn coherent(&self) -> bool {
        let n = self.snapshot.items.len();
        self.slots.len() <= 2048
            && self.handles.len() == n
            && self.raw.len() == n
            && self.defaults.len() == n
            && self
                .snapshot
                .items
                .iter()
                .all(|p| (p.anchor as usize) < n && (p.parent == -1 || (p.parent as usize) < n))
            && self.entities.iter().all(|e| {
                self.handles.get(e.index as usize) == Some(&e.handle)
                    && e.handle.ticket > 0
                    && self
                        .slots
                        .get(e.handle.slot as usize)
                        .is_some_and(|s| s.active && s.ticket == e.handle.ticket)
            })
    }
}
