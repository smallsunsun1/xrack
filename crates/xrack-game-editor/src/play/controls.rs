//! The player, Studio and native hosts deliver the same local inputs.
//! A script only observes its actor's named actions during a simulation step.
use super::{EditError, Registry, Session};
use xrack_game::activity::{ActionChanged, InputActions};
use xrack_runtime::GamepadEvent;

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    for (name, query) in [
        (
            "has-action",
            InputActions::has_action as fn(&InputActions, &str) -> bool,
        ),
        ("action-held", InputActions::held),
        ("action-pressed", InputActions::just_pressed),
        ("action-released", InputActions::just_released),
    ] {
        r.register_query::<InputActions, (String,), bool>(
            "InputActions",
            name,
            &["name"],
            move |input, (name,)| Ok(query(input, &name)),
        )?;
    }
    for (name, movement) in [("input-movement", true), ("input-look", false)] {
        r.register_query::<InputActions, (), [f64; 3]>(
            "InputActions",
            name,
            &[],
            move |input, ()| {
                let frame = input.frame();
                let axis = if movement { frame.movement } else { frame.look };
                Ok([axis.x, axis.y, axis.z])
            },
        )?;
    }
    r.register_event::<InputActions, ActionChanged, (String, bool)>(
        "InputActions",
        "action-changed",
        &["name", "down"],
        |event| Some((event.actor, (event.name.clone(), event.down))),
    )
}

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
        if self.runtime.app.paused() || self.is_replaying() {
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
        if self.runtime.app.paused() || self.is_replaying() {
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
        for (_, input) in self.runtime.app.world.query_mut::<InputActions>() {
            input.release_all();
        }
    }
}

pub(super) fn clearance(world: &super::World, actor: xrack_ecs::Entity) -> f64 {
    let collider = world
        .get::<super::Collider>(actor)
        .copied()
        .map_or(0., super::Collider::extent);
    collider.max(
        world
            .get::<super::TopDownController>(actor)
            .map_or(0., super::TopDownController::clearance),
    )
}

/// Direct movement replaces the actor's current destination even when a
/// wall prevents motion. Releasing a control must not revive an old order.
pub(super) fn walk(
    map: &super::WorldMap,
    world: &mut super::World,
) -> Vec<xrack_game::navigation::SlideCollision> {
    use super::{
        Destination, LocalTransform, Placement, STEP, SquadGoal, TopDownController, Vitals,
    };
    use xrack_game::{
        navigation::{GroundAgent, SlideCollision, StepMotion},
        physics::Space2D,
    };
    let mut actors = Vec::new();
    let take_over = world
        .query::<xrack_game::activity::CharacterController3D>()
        .filter_map(|(e, _)| {
            (world.get::<InputActions>(e)?.pending_movement() != [0.; 2]).then_some(e)
        })
        .collect::<Vec<_>>();
    for actor in take_over {
        world.remove::<Destination>(actor);
        world.remove::<SquadGoal>(actor);
    }
    for (actor, drive) in world.query_mut::<TopDownController>() {
        drive.motion = StepMotion::default();
        actors.push(actor);
    }
    actors.extend(
        world
            .without::<Destination, TopDownController>()
            .filter_map(|(e, d)| d.guarded.then_some(e)),
    );
    actors.sort_unstable_by_key(|&e| (world.get::<Placement>(e).map(|p| p.id), e));
    let mut slides = Vec::new();
    if actors.is_empty() {
        return slides;
    }
    Space2D::with_current(world, |world, space| {
        for actor in actors {
            if world.has::<xrack_game::physics::Rider>(actor)
                || world
                    .get::<Vitals>(actor)
                    .is_some_and(|v| !v.alive() || v.casting > 0 || v.hurt > 0)
            {
                continue;
            }
            let controller = world.get::<TopDownController>(actor).copied();
            let direct = controller
                .zip(world.get::<InputActions>(actor))
                .and_then(|(c, input)| c.movement(input, STEP));
            if direct.is_some() {
                world.remove::<Destination>(actor);
                world.remove::<SquadGoal>(actor);
            } else if !world.get::<Destination>(actor).is_some_and(|d| d.guarded) {
                continue;
            }
            let Some(origin) = world.get::<LocalTransform>(actor).map(|t| t.0.origin()) else {
                continue;
            };
            let start = [origin.x, origin.z];
            let Some(agent) = GroundAgent::for_actor(world, actor, clearance(world, actor)) else {
                continue;
            };
            let delta = if let Some(delta) = direct {
                delta
            } else {
                let Some(dest) = world.get_mut::<Destination>(actor) else {
                    continue;
                };
                if dest.retry != 0 {
                    dest.retry -= 1;
                    continue;
                }
                if dest.next() == start {
                    continue;
                }
                if agent.obstacle(space, dest.next()).is_some() {
                    let Some(path) = agent.route(map, space, dest.goal) else {
                        // Retain the order behind a temporarily closed gate.
                        dest.retry = 9;
                        continue;
                    };
                    *dest = Destination::from_path(dest.goal, path, true);
                }
                let next = controller.map_or_else(
                    || super::walk_step(start, dest.next()),
                    |c| c.approach(start, dest.next(), STEP),
                );
                [next[0] - start[0], next[1] - start[1]]
            };
            let Some(result) = agent.move_and_slide(map, space, delta) else {
                continue;
            };
            let [x, z] = result.position;
            if let Some(pose) = world.get_mut::<LocalTransform>(actor) {
                pose.set_position(x, origin.y, z);
            }
            space.moved(world, actor);
            if let Some(drive) = world.get_mut::<TopDownController>(actor) {
                drive.motion = StepMotion {
                    velocity: [
                        (x - origin.x) / STEP.as_secs_f64(),
                        (z - origin.z) / STEP.as_secs_f64(),
                    ],
                    first_hit: result.hits.first().copied(),
                    collisions: result.hits.len(),
                };
            }
            slides.extend(
                result
                    .hits
                    .into_iter()
                    .map(|hit| SlideCollision { actor, hit }),
            );
        }
    });
    slides
}
