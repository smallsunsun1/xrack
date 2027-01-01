//! A cold suspension keeps committed state and scheduler phase. Runtime
//! handles and inbound work belong exclusively to the original mount.
use super::{Context, Slot, WorldId, WorldSession, WorldSet, ai_enabled, missing};
use crate::GameError;
use std::{io, time::Duration};

/// A host chooses its own payload (for example a SceneSave). No running
/// schedule, device handle, subscription or worker sender is kept alive.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuspendedWorld<T> {
    tick: u64,
    delta: Duration,
    rate: u16,
    fraction: u8,
    remainder: Duration,
    paused: bool,
    ai: bool,
    payload: T,
}

impl<S: WorldSession> WorldSet<S> {
    /// Capture before retiring the live world. Only committed data is saved.
    /// Unconsumed external messages expire just like on ordinary unload.
    pub fn hibernate<T>(
        &mut self,
        id: WorldId,
        capture: impl FnOnce(&S) -> io::Result<T>,
    ) -> Result<SuspendedWorld<T>, GameError> {
        let slot = self.slots.get(&id).ok_or_else(missing)?;
        slot.session.app().ensure_committed()?;
        let clock = slot.session.clock();
        let state = SuspendedWorld {
            tick: clock.tick,
            delta: clock.delta,
            rate: slot.rate,
            fraction: slot.fraction,
            remainder: slot.remainder,
            paused: slot.session.is_paused(),
            ai: ai_enabled(&slot.session.app().world),
            payload: capture(&slot.session).map_err(|e| GameError::Host(e.to_string()))?,
        };
        self.unload(id)?;
        Ok(state)
    }

    /// Wake under a fresh ID. Reject a mismatched session instead of replaying
    /// the saved scheduler remainder against another fixed-step clock.
    pub fn wake<T>(
        &mut self,
        state: &SuspendedWorld<T>,
        restore: impl FnOnce(&T) -> io::Result<S>,
    ) -> Result<WorldId, GameError> {
        if state.delta.is_zero()
            || state.remainder >= state.delta
            || !(1..=400).contains(&state.rate)
            || state.fraction >= 100
        {
            return Err(GameError::InvalidStep);
        }
        let session = restore(&state.payload).map_err(|e| GameError::Host(e.to_string()))?;
        let mut slot = Slot::new(session, self.capacity)?;
        let clock = slot.session.clock();
        if clock.tick != state.tick || clock.delta != state.delta {
            return Err(GameError::Host(
                "Restored clock differs from suspended world".into(),
            ));
        }
        slot.rate = state.rate;
        slot.fraction = state.fraction;
        slot.remainder = state.remainder;
        slot.session
            .app_mut()
            .world
            .resource_mut::<Context>()
            .ok_or_else(missing)?
            .ai = state.ai;
        if slot.session.is_paused() != state.paused {
            slot.session.set_paused(state.paused);
        }
        let id = slot.sender.id();
        self.slots.insert(id, slot);
        Ok(id)
    }
}
