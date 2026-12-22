use super::{SceneCatalog, invalid};
use serde::{Deserialize, Serialize};
use std::{io, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Replace(String),
    Push(String),
    Back,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneStack {
    pub current: String,
    history: Vec<String>,
}
impl SceneStack {
    pub fn new(scene: &str) -> Self {
        Self {
            current: scene.into(),
            history: Vec::new(),
        }
    }
    pub fn previous(&self) -> Option<&str> {
        self.history.last().map(String::as_str)
    }
    pub fn depth(&self) -> usize {
        self.history.len()
    }
    pub fn valid(&self, catalog: &SceneCatalog) -> bool {
        self.history.len() <= 256
            && self.previous() != Some(self.current.as_str())
            && self.history.windows(2).all(|pair| pair[0] != pair[1])
            && self
                .history
                .iter()
                .chain([&self.current])
                .all(|key| catalog.names().contains(key))
    }
    /// Staging returns a candidate. Replace the active stack only after
    /// loading, restoring and validating the target have all succeeded.
    pub fn plan(&self, catalog: &SceneCatalog, request: Destination) -> io::Result<(usize, Self)> {
        let mut staged = self.clone();
        staged.current = match request {
            Destination::Back => staged
                .history
                .pop()
                .ok_or_else(|| invalid("Scene stack is empty"))?,
            Destination::Replace(s) => {
                // Replacing a shop or pause menu with its caller is also
                // a return. A duplicate would leave Back pointing to itself.
                if staged.previous() == Some(s.as_str()) {
                    staged.history.pop();
                }
                s
            }
            Destination::Push(s) => {
                if s == self.current {
                    return Err(invalid("Cannot push the current scene"));
                }
                staged.history.push(self.current.clone());
                s
            }
        };
        if !staged.valid(catalog) {
            return Err(invalid("Missing level or full scene stack"));
        }
        let slot = catalog
            .names()
            .iter()
            .position(|s| s == &staged.current)
            .ok_or_else(|| invalid("Unknown level"))?;
        Ok((slot, staged))
    }
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum Phase {
    #[default]
    Running,
    Leaving,
    Loading,
    Entering,
}
#[derive(Debug, Default, Clone)]
pub struct Transition {
    phase: Phase,
    elapsed: Duration,
    duration: Duration,
    target: Option<(usize, SceneStack)>,
}
impl Transition {
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn target(&self) -> Option<&(usize, SceneStack)> {
        self.target.as_ref()
    }
    pub fn request(
        &mut self,
        route: &SceneStack,
        catalog: &SceneCatalog,
        destination: Destination,
        fade: Duration,
    ) -> io::Result<usize> {
        if self.phase != Phase::Running {
            return Err(invalid("Finish or cancel the pending scene change"));
        }
        let staged = route.plan(catalog, destination)?;
        let index = staged.0;
        self.duration = fade;
        self.phase = if fade.is_zero() {
            Phase::Loading
        } else {
            Phase::Leaving
        };
        self.elapsed = Duration::ZERO;
        self.target = Some(staged);
        Ok(index)
    }
    pub fn opacity(&self) -> f64 {
        let t =
            (self.elapsed.as_secs_f64() / self.duration.as_secs_f64().max(f64::EPSILON)).min(1.);
        match self.phase {
            Phase::Running => 0.,
            Phase::Loading => 1.,
            Phase::Leaving => t,
            Phase::Entering => 1. - t,
        }
    }
    /// Return a target only once the old world is covered and the new one
    /// is ready. The caller must explicitly commit or cancel it.
    pub fn advance(&mut self, delta: Duration, ready: bool) -> Option<(usize, SceneStack)> {
        self.elapsed = self.elapsed.saturating_add(delta);
        if self.elapsed >= self.duration {
            match self.phase {
                Phase::Entering => self.phase = Phase::Running,
                Phase::Leaving => self.phase = Phase::Loading,
                _ => {}
            }
        }
        if ready && self.phase == Phase::Loading {
            self.target.clone()
        } else {
            None
        }
    }
    pub fn cancel(&mut self) {
        *self = Self::default();
    }
    pub fn commit(&mut self) -> io::Result<()> {
        if self.phase != Phase::Loading || self.target.is_none() {
            return Err(invalid("No pending transition to commit"));
        }
        self.phase = if self.duration.is_zero() {
            Phase::Running
        } else {
            Phase::Entering
        };
        self.elapsed = Duration::ZERO;
        self.target = None;
        Ok(())
    }
}
