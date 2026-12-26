//! Adapters retain the normal fixed-step and shutdown paths for each host.
use crate::{
    GameApp, GameError, GameHost, GameSession, GameplayCommand, RunningGame,
    physics::PhysicsBridge, play::SceneWorld,
};
use std::io;
pub trait WorldSession: GameSession {
    type Host: GameHost;
    fn app(&self) -> &GameApp<Self::Host>;
    fn app_mut(&mut self) -> &mut GameApp<Self::Host>;
    fn shutdown_world(&mut self) -> Result<(), GameError> {
        self.app_mut().host.shutdown();
        Ok(())
    }
    fn issue_world_command(&mut self, _command: &GameplayCommand) -> io::Result<()> {
        Err(io::Error::other("This world accepts typed ECS events only"))
    }
}
impl<H: GameHost> WorldSession for GameApp<H> {
    type Host = H;
    fn app(&self) -> &Self {
        self
    }
    fn app_mut(&mut self) -> &mut Self {
        self
    }
}
impl WorldSession for RunningGame {
    type Host = ();
    fn app(&self) -> &GameApp {
        &self.app
    }
    fn app_mut(&mut self) -> &mut GameApp {
        &mut self.app
    }
}
impl WorldSession for SceneWorld {
    type Host = PhysicsBridge;
    fn app(&self) -> &GameApp<PhysicsBridge> {
        &self.app
    }
    fn app_mut(&mut self) -> &mut GameApp<PhysicsBridge> {
        &mut self.app
    }
    fn issue_world_command(&mut self, command: &GameplayCommand) -> io::Result<()> {
        self.issue(command)
    }
}
