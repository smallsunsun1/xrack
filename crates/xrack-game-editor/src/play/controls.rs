use super::Session;
use xrack_game::activity::InputActions;
use xrack_runtime::GamepadEvent;
impl Session {
    /// Choose one set of action labels for Play and the portable touch HUD.
    /// A shared binding still dispatches to all participating local actors.
    pub fn local_controls(&self) -> Option<(&InputActions, Option<&str>)> {
        let w = &self.runtime.app.world;
        let (entity, actions) = self
            .local_actor()
            .or_else(|| self.hero())
            .and_then(|id| Some((id, w.get::<InputActions>(id)?)))
            .filter(|(_, input)| !input.bindings().is_empty())
            .or_else(|| {
                w.ordered::<InputActions>()
                    .find(|(_, a)| !a.bindings().is_empty())
            })?;
        let jump = w
            .get::<xrack_game::activity::CharacterController3D>(entity)
            .map(|c| c.jump_action.as_str())
            .or_else(|| {
                w.get::<xrack_game::platform::PlatformController2D>(entity)
                    .filter(|c| c.enabled && c.local)
                    .map(|c| c.jump_action.as_str())
            })
            .filter(|name| !name.is_empty() && actions.has_action(name));
        Some((actions, jump))
    }
    /// All pause paths, including breakpoints and backgrounding, end the
    /// current input gesture. A subsequent step cannot inherit a held key.
    pub fn pause(&mut self, paused: bool) {
        // Freeze the currently presented pose. Manual stepping advances to
        // the next committed pose without snapping on the pause boundary.
        if paused {
            self.release_inputs();
            self.clear_audio();
        }
        self.runtime.app.pause(paused);
    }

    fn local_input(&mut self, mut send: impl FnMut(&mut InputActions) -> bool) -> bool {
        if self.runtime.app.paused() || self.systems.pacing.frozen() || self.is_replaying() {
            return false;
        }
        let mut accepted = false;
        for (_, input) in self.runtime.app.world.query_mut::<InputActions>() {
            accepted |= send(input);
        }
        accepted
    }

    /// Address a persistent placement when local players have separate controls.
    /// Unbound actors, paused sessions and active replays reject live input.
    fn actor_input(&mut self, actor: u32, send: impl FnOnce(&mut InputActions) -> bool) -> bool {
        if self.runtime.app.paused() || self.systems.pacing.frozen() || self.is_replaying() {
            return false;
        }
        let Some(entity) = self.entity(actor) else {
            return false;
        };
        self.runtime
            .app
            .world
            .get_mut::<InputActions>(entity)
            .is_some_and(|a| !a.bindings().is_empty() && send(a))
    }
    pub fn input_key_for(&mut self, actor: u32, key: &str, down: bool) -> bool {
        self.actor_input(actor, |input| input.key(key, down))
    }
    pub fn input_action_for(&mut self, actor: u32, name: &str, down: bool) -> bool {
        self.actor_input(actor, |input| input.action(name, down))
    }
    pub fn input_stick_for(&mut self, actor: u32, axis: [f64; 2]) -> bool {
        self.actor_input(actor, |input| input.stick(axis))
    }
    pub fn input_gamepad_for(&mut self, actor: u32, pad: GamepadEvent) -> bool {
        self.actor_input(actor, |input| input.gamepad(pad))
    }
    pub fn input_key(&mut self, key: &str, down: bool) -> bool {
        if let Some(c) = &self.campaign
            && !c.config.players.is_empty()
        {
            let actor = c
                .config
                .players
                .iter()
                .find(|s| s.keyboard)
                .and_then(|s| c.actor(&s.id));
            return actor.is_some_and(|id| self.input_key_for(id, key, down));
        }
        self.local_input(|input| input.key(key, down))
    }
    pub fn input_gamepad(&mut self, pad: GamepadEvent) -> bool {
        if let Some(c) = &mut self.campaign
            && !c.config.players.is_empty()
        {
            if pad.connected && self.runtime.app.paused() {
                return false;
            }
            let actor = c.controls.route(&c.config, &c.progress.route.current, &pad);
            return actor.is_some_and(|id| self.input_gamepad_for(id, pad));
        }
        self.local_input(|input| input.gamepad(pad))
    }
    pub fn input_action(&mut self, name: &str, down: bool) -> bool {
        if let Some(c) = &self.campaign
            && !c.config.players.is_empty()
        {
            let actor = c
                .config
                .players
                .iter()
                .find(|s| s.touch)
                .and_then(|s| c.actor(&s.id));
            return actor.is_some_and(|id| self.input_action_for(id, name, down));
        }
        self.local_input(|input| input.action(name, down))
    }
    pub fn input_stick(&mut self, axis: [f64; 2]) -> bool {
        if let Some(c) = &self.campaign
            && !c.config.players.is_empty()
        {
            let actor = c
                .config
                .players
                .iter()
                .find(|s| s.touch)
                .and_then(|s| c.actor(&s.id));
            return actor.is_some_and(|id| self.input_stick_for(id, axis));
        }
        self.local_input(|input| input.stick(axis))
    }
    pub fn release_inputs(&mut self) {
        xrack_game::play::replay::release_inputs(&mut self.runtime.app.world);
    }
}
