//! File publication, debugger pause and the adapter to the host session.
//! Tape validation, branching, input order and state checks live in xrack-game.
use super::{Session, invalid};
use std::{io, path::Path, sync::Arc};
use xrack_game::play::replay::{ActionTape, MAX_BYTES, fingerprint};
pub use xrack_game::play::replay::{ReplayMode, Trial};

pub struct ActionReplay(Arc<ActionTape>);
impl std::ops::Deref for ActionReplay {
    type Target = ActionTape;
    fn deref(&self) -> &ActionTape {
        &self.0
    }
}
impl serde::Serialize for ActionReplay {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(s)
    }
}
impl<'de> serde::Deserialize<'de> for ActionReplay {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        ActionTape::deserialize(d).map(|t| Self(Arc::new(t)))
    }
}
impl ActionReplay {
    pub const FORMAT: u8 = ActionTape::FORMAT;
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        Ok(Self(Arc::new(ActionTape::decode(data)?)))
    }
    pub fn read(path: &Path) -> io::Result<Self> {
        use std::io::Read;
        let f = std::fs::File::open(path)?;
        if !f.metadata()?.is_file() {
            return Err(invalid("Expected a replay file"));
        }
        let mut data = Vec::new();
        f.take(MAX_BYTES as u64 + 1).read_to_end(&mut data)?;
        Self::decode(&data)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write(&self, path: &Path) -> io::Result<()> {
        use std::io::Write;
        let data = self.0.encode()?;
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        f.write_all(&data)?;
        f.as_file().sync_all()?;
        f.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

impl Session {
    pub fn is_recording(&self) -> bool {
        self.trial.is_recording()
    }
    pub fn is_replaying(&self) -> bool {
        self.trial.is_replaying()
    }
    pub fn recorded_actions(&self) -> Option<Arc<ActionReplay>> {
        self.trial
            .recorded_actions()
            .map(|t| Arc::new(ActionReplay(t)))
    }
    pub fn control_actors(&self) -> Vec<u32> {
        Trial::control_actors(&self.runtime.app.world)
    }
    pub fn record_actions(&mut self, scene: &str) -> io::Result<()> {
        self.record_actions_with_mode(scene, ReplayMode::Gameplay)
    }
    pub fn record_actions_with_mode(&mut self, scene: &str, mode: ReplayMode) -> io::Result<()> {
        let tick = self.runtime.app.time().tick;
        self.trial.record_actions_with_mode(
            &mut self.runtime.app.world,
            &self.layer,
            tick,
            scene,
            mode,
        )
    }
    pub fn finish_recording(&mut self) -> io::Result<Arc<ActionReplay>> {
        self.trial
            .finish_recording()
            .map(|t| Arc::new(ActionReplay(t)))
    }
    pub fn replay_actions(&mut self, scene: &str, tape: Arc<ActionReplay>) -> io::Result<()> {
        let tick = self.runtime.app.time().tick;
        self.trial.replay_actions(
            &mut self.runtime.app.world,
            &self.layer,
            tick,
            scene,
            tape.0.clone(),
        )
    }
    pub fn take_control(&mut self) {
        self.trial.take_control(&mut self.runtime.app.world);
    }
    pub fn branch_recording(&mut self) -> io::Result<()> {
        let tick = self.runtime.app.time().tick;
        self.trial
            .branch_recording(&mut self.runtime.app.world, &self.layer, tick)
    }
    pub fn cancel_recording(&mut self) {
        self.trial.cancel_recording();
    }
    pub(super) fn before_actions(&mut self) -> io::Result<()> {
        let app = &mut self.runtime.app;
        let tick = app.time().tick;
        for command in self
            .trial
            .before_actions(&mut app.world, &self.layer, tick)?
        {
            self.systems.issue(
                &mut app.world,
                &self.scene,
                &self.layer,
                self.campaign.as_ref(),
                command,
            )?;
        }
        Ok(())
    }
    pub(super) fn after_actions(&mut self) -> io::Result<()> {
        let Some(mode) = self.trial.mode() else {
            return Ok(());
        };
        let tick = self.runtime.app.time().tick;
        let check = fingerprint(
            &self.runtime.app.world,
            tick,
            self.profile.components(),
            mode,
            || self.checkpoint(&self.scene),
        )?;
        if self
            .trial
            .after_actions(&mut self.runtime.app.world, &self.layer, tick, check)?
        {
            self.pause_after_step();
        }
        Ok(())
    }
}
