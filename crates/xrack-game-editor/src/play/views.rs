//! Extract only camera parameters for each local view. Geometry, particles,
//! animation, spatial audio and simulation still have one owner.
use super::{Session, invalid};
use std::io;
use xrack_game::{
    campaign::{LocalPlayers, Split, Viewport},
    physics::CameraSample,
    view::{CameraTarget2D, OrbitRig},
};

#[derive(Clone, Copy)]
pub struct PlayerView {
    pub viewport: Viewport,
    pub focus: [f64; 3],
    pub rig: OrbitRig,
}

impl Session {
    pub fn player_views(&self, size: [u32; 2]) -> Vec<PlayerView> {
        let Some(c) = self.campaign() else {
            return Vec::new();
        };
        if c.config.views == Split::Shared {
            return Vec::new();
        }
        let views = LocalPlayers::viewports(&c.config, &c.progress.route.current, size);
        if views.len() < 2 {
            return Vec::new();
        }
        views
            .into_iter()
            .filter_map(|viewport| {
                let [_, _, w, h] = viewport.bounds;
                let size = [f64::from(w), f64::from(h)];
                let actor = viewport.actor;
                let e = self.entity(actor)?;
                let [x, y, z] = self.display_position(actor)?;
                let camera = self
                    .runtime
                    .app
                    .world
                    .get::<CameraTarget2D>(e)
                    .filter(|cam| cam.enabled);
                let focus = camera.map_or([x, z, 2.], |cam| {
                    [
                        x + f64::from(cam.offset_x) * 0.01,
                        z + f64::from(cam.offset_z) * 0.01,
                        f64::from(cam.zoom.clamp(100, 800)) * 0.01,
                    ]
                });
                let mut fallback = OrbitRig::new(size, 18.)?;
                fallback.focus([x, y, z]);
                let rig = self
                    .seat_cameras
                    .get(&actor)
                    .and_then(|&(from, to)| self.boom_view(size, from, to))
                    .unwrap_or(fallback);
                Some(PlayerView {
                    viewport,
                    focus,
                    rig,
                })
            })
            .collect()
    }
    pub fn direct_view(
        &mut self,
        actor: u32,
        size: [u32; 2],
        point: [f64; 2],
        projected: bool,
    ) -> io::Result<()> {
        if self.runtime.app.paused() || self.is_replaying() {
            return Err(invalid("Take live control first"));
        }
        let v = self
            .player_views(size)
            .into_iter()
            .find(|s| s.viewport.actor == actor)
            .ok_or_else(|| invalid("No active viewport for this player"))?;
        let world = if projected {
            let [_, _, w, h] = v.viewport.bounds;
            if !point.iter().all(|x| (0.0..1.0).contains(x)) {
                return Err(invalid("Outside the player view"));
            }
            crate::scenery::pick_view_ground(
                &self.scene,
                v.rig,
                [point[0] * f64::from(w), point[1] * f64::from(h)],
            )?
        } else {
            point
        };
        let entity = self.ground_actor(&self.scene, world, Some(actor))?;
        self.order_ground(entity, world)
    }

    pub(super) fn sample_boom(&mut self) {
        let app = &self.runtime.app;
        let sample = |target, previous: Option<CameraSample>| {
            app.host.follow_camera(
                &app.world,
                target,
                previous.map(|p| p.distance),
                app.time().delta,
            )
        };
        self.previous_boom = self.boom;
        self.boom = self
            .local_actor()
            .or_else(|| self.hero())
            .and_then(|e| sample(e, self.boom));
        if let Some(c) = &self.campaign
            && c.config.views != Split::Shared
        {
            for seat in &c.config.players {
                let Some(actor) = c.actor(&seat.id) else {
                    continue;
                };
                let previous = self.seat_cameras.get(&actor).map(|(_, v)| *v);
                if let Some(next) = self.entity(actor).and_then(|e| sample(e, previous)) {
                    self.seat_cameras.insert(actor, (previous, next));
                } else {
                    self.seat_cameras.remove(&actor);
                }
            }
        }
    }
    pub fn follow_view(&self, size: [f64; 2]) -> Option<OrbitRig> {
        self.boom_view(size, self.previous_boom, self.boom?)
    }
    fn boom_view(
        &self,
        size: [f64; 2],
        old: Option<CameraSample>,
        mut next: CameraSample,
    ) -> Option<OrbitRig> {
        if let Some(old) = old
            && !next.blocked
            && self.display_alpha < 1.
        {
            let mix = |a: f64, b: f64| a + (b - a) * self.display_alpha;
            let point = |a: xrack_runtime::Point3D, b: xrack_runtime::Point3D| {
                xrack_runtime::Point3D::new(mix(a.x, b.x), mix(a.y, b.y), mix(a.z, b.z))
            };
            next.eye = point(old.eye, next.eye);
            next.focus = point(old.focus, next.focus);
            next.distance = mix(old.distance, next.distance);
        }
        OrbitRig::from_boom(size, next)
    }
}
