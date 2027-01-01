//! Per-load state. A status belongs to one mount, never to a reusable name.
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePhase {
    Requested,
    Loading,
    Instantiated,
    Ready,
    Active,
    Suspended,
    Failed,
    Unloading,
    Disposed,
}
#[derive(Debug)]
struct State {
    phase: ScenePhase,
    rendered: bool,
}
#[derive(Clone, Debug)]
pub struct SceneStatus(Arc<Mutex<State>>);
impl SceneStatus {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn phase(&self) -> ScenePhase {
        self.state().phase
    }
    pub fn rendered(&self) -> bool {
        self.state().rendered
    }
    pub fn interactive(&self) -> bool {
        let s = self.state();
        s.phase == ScenePhase::Active && s.rendered
    }
    /// Called by the host after a successful draw. Late receipts cannot
    /// unblock the next scene or an already disposed one.
    pub fn acknowledge_frame(&self) -> bool {
        let mut s = self.state();
        if s.phase != ScenePhase::Active || s.rendered {
            return false;
        }
        s.rendered = true;
        true
    }
}
pub(crate) struct Lifecycle(SceneStatus);
impl Lifecycle {
    pub fn requested() -> Self {
        Self(SceneStatus(Arc::new(Mutex::new(State {
            phase: ScenePhase::Requested,
            rendered: false,
        }))))
    }
    pub fn load() -> Self {
        let life = Self::requested();
        life.transition(ScenePhase::Loading);
        life
    }
    pub fn status(&self) -> SceneStatus {
        self.0.clone()
    }
    pub fn transition(&self, next: ScenePhase) {
        use ScenePhase::*;
        let mut state = self.0.state();
        if state.phase == next {
            return;
        }
        let valid = matches!(
            (state.phase, next),
            (Requested, Loading)
                | (Loading, Instantiated)
                | (Instantiated, Ready)
                | (Ready, Active | Suspended)
                | (Active, Suspended)
                | (Suspended, Active)
                | (Instantiated | Ready | Active | Suspended, Failed)
                | (_, Unloading)
                | (Unloading, Disposed)
        );
        debug_assert!(
            valid,
            "invalid scene transition {:?} -> {next:?}",
            state.phase
        );
        if valid {
            state.phase = next;
        }
    }
    pub fn publish(&self, paused: bool) {
        self.transition(ScenePhase::Ready);
        self.transition(if paused {
            ScenePhase::Suspended
        } else {
            ScenePhase::Active
        });
    }
    pub fn pause(&self, paused: bool) {
        if matches!(self.0.phase(), ScenePhase::Active | ScenePhase::Suspended) {
            self.transition(if paused {
                ScenePhase::Suspended
            } else {
                ScenePhase::Active
            });
        }
    }
}
impl Drop for Lifecycle {
    fn drop(&mut self) {
        self.transition(ScenePhase::Unloading);
        self.transition(ScenePhase::Disposed);
    }
}
/// A cancellable load. Dropping this object or a failed request retires
/// its status without modifying the scene currently in play.
pub struct SceneRequest<'a> {
    pub(crate) game: &'a crate::Game,
    pub(crate) lifecycle: Lifecycle,
}
impl SceneRequest<'_> {
    pub fn status(&self) -> SceneStatus {
        self.lifecycle.status()
    }
    pub fn prepare(
        self,
        read: impl FnOnce() -> std::io::Result<crate::map::WorldMap>,
    ) -> std::io::Result<PreparedGame> {
        self.lifecycle.transition(ScenePhase::Loading);
        self.game.prepare_requested(read()?, self.lifecycle)
    }
}

/// A prepared world may be held while another map finishes a transition.
pub struct PreparedGame(pub(crate) crate::RunningGame);
impl PreparedGame {
    pub fn status(&self) -> SceneStatus {
        self.0.app.scene_status()
    }
    pub fn activate(self) -> crate::RunningGame {
        let app = &self.0.app;
        app.lifecycle.transition(if app.paused() {
            ScenePhase::Suspended
        } else {
            ScenePhase::Active
        });
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headless_ready_is_independent_of_draw_and_mount_lifetime() -> std::io::Result<()> {
        let game = crate::Game::new("test")?;
        let map = crate::map::WorldMap::new([8, 8], [16, 16])?;
        let failed = game.request_scene();
        let retired = failed.status();
        assert!(
            failed
                .prepare(|| Err(std::io::Error::other("missing map")))
                .is_err()
        );
        assert_eq!(retired.phase(), ScenePhase::Disposed);
        let request = game.request_scene();
        let signal = request.status();
        assert_eq!(signal.phase(), ScenePhase::Requested);
        let staged = request.prepare(|| {
            assert_eq!(signal.phase(), ScenePhase::Loading);
            Ok(map.clone())
        })?;
        assert_eq!(staged.status().phase(), ScenePhase::Ready);
        assert!(!signal.acknowledge_frame());
        let mut live = staged.activate();
        let status = live.app.scene_status();
        assert_eq!(status.phase(), ScenePhase::Active);
        assert!(!status.interactive());
        assert!(status.acknowledge_frame());
        assert!(!status.acknowledge_frame());
        live.app.pause(true);
        assert_eq!(status.phase(), ScenePhase::Suspended);
        assert!(!status.interactive());
        live.app.pause(false);
        assert!(status.interactive());
        drop(live);
        let next = game.start(map)?;
        assert_eq!(status.phase(), ScenePhase::Disposed);
        assert!(!status.acknowledge_frame());
        assert!(!next.app.scene_status().rendered());
        Ok(())
    }
}
