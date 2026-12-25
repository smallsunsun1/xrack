//! Translate host intent to resolved commands. The gameplay layer owns
//! validation and execution. Only accepted live input is added to the tape.
use super::{GameplayCommand, Placement, Session, invalid};
use std::io;
use xrack_game::groups::{Delivery, Groups};
impl Session {
    pub fn issue(&mut self, command: GameplayCommand) -> io::Result<()> {
        if self.is_replaying() {
            return Err(invalid("Take control before issuing live commands"));
        }
        self.apply_command(&command)?;
        self.trial.order(command);
        Ok(())
    }
    pub(super) fn apply_command(&mut self, event: &GameplayCommand) -> io::Result<()> {
        self.systems.issue(
            &mut self.runtime.app.world,
            &self.scene,
            &self.layer,
            self.campaign.as_ref(),
            event,
        )
    }

    /// Placement IDs in the scene's preorder. Detached generations never
    /// appear, even between a tree recycle and the next fixed step.
    pub fn group_members(&self, name: &str) -> Vec<u32> {
        let world = &self.runtime.app.world;
        self.scene
            .hierarchy()
            .into_iter()
            .filter_map(|(key, _)| {
                let e = self.entity(key)?;
                world.get::<Groups>(e).filter(|g| g.contains(name))?;
                world.get::<Placement>(e).map(|p| p.id)
            })
            .collect()
    }
    /// Defer a notification on an explicit live sender. The sender's
    /// reflected queue participates in scene checkpoints.
    pub fn notify_group(
        &mut self,
        sender: u32,
        group: &str,
        value: i64,
        delivery: Delivery,
    ) -> io::Result<()> {
        self.issue(super::GameplayCommand::Notify {
            sender,
            group: group.into(),
            value,
            delivery,
        })
    }
    /// Direct a live actor without modifying its authored graph or transform.
    /// The next simulation step consumes the request, even during single step.
    pub fn travel_motion(
        &mut self,
        actor: u32,
        state: u32,
        reset_on_teleport: bool,
    ) -> io::Result<()> {
        self.queue_motion(actor, Some(state), false, reset_on_teleport)
    }
    pub fn start_motion(&mut self, actor: u32, state: u32, reset: bool) -> io::Result<()> {
        self.queue_motion(actor, Some(state), true, reset)
    }
    pub fn release_motion(&mut self, actor: u32) -> io::Result<()> {
        self.queue_motion(actor, None, false, true)
    }
    fn queue_motion(
        &mut self,
        actor: u32,
        state: Option<u32>,
        direct: bool,
        reset: bool,
    ) -> io::Result<()> {
        self.issue(GameplayCommand::Motion {
            actor,
            state,
            direct,
            reset,
        })
    }
}
