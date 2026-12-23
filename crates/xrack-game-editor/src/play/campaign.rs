use super::{
    Facts, GameProfile, GlobalTransform, Inventory, LocalTransform, Placement, Session, invalid,
    recording::Order,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::interface::ProjectInterface;
use crate::play::HudAction;
use std::io;
use xrack_ecs::Entity;
use xrack_game::{
    campaign::{Campaign, Progress, SceneStack},
    scenes::SceneCatalog,
};
use xrack_runtime::Transform3D;
impl GameProfile {
    #[cfg(feature = "desktop")]
    pub(crate) fn without_project(&self) -> Self {
        let mut profile = self.clone();
        profile.settings = None;
        profile
    }
    /// A registered component may opt into carrying state across worlds.
    /// Placement references are always resolved per scene and cannot travel.
    pub fn allow_carry(mut self, component: &str) -> io::Result<Self> {
        if self.registry.version(component).is_none() {
            return Err(invalid("Unknown portable component"));
        }
        self.portable.insert(component.into());
        Ok(self)
    }
    pub fn can_carry(&self, component: &str) -> bool {
        self.portable.contains(component)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn configure_play(&mut self, catalog: &SceneCatalog, ui: &ProjectInterface) {
        self.settings = ui.settings().map(|s| (s.clone(), catalog.clone()));
    }
    pub fn configure_settings(
        &mut self,
        catalog: &SceneCatalog,
        settings: xrack_game::campaign::GameSettings,
    ) -> io::Result<()> {
        settings.validate(catalog)?;
        self.settings = Some((std::sync::Arc::new(settings), catalog.clone()));
        Ok(())
    }
    pub fn start_level(
        &self,
        level: &str,
        map: &super::WorldMap,
        plan: super::Plan,
    ) -> io::Result<Session> {
        let mut next = self.start(map, plan)?;
        next.enter_level(level, None)?;
        Ok(next)
    }
}
impl Session {
    pub fn campaign(&self) -> Option<&Campaign> {
        self.campaign.as_ref()
    }
    pub fn local_actor(&self) -> Option<Entity> {
        let c = self.campaign.as_ref()?;
        c.config
            .players
            .iter()
            .find_map(|player| self.entity(c.actor(&player.id)?))
    }
    pub fn capture_progress(&self) -> io::Result<Option<Progress>> {
        self.campaign
            .as_ref()
            .map(|c| c.capture(&self.runtime.app.world, &self.layer, &self.profile))
            .transpose()
    }
    pub(super) fn resume_campaign(&mut self, saved: Option<&Progress>) -> io::Result<()> {
        if let Some(p) = saved {
            let (cfg, catalog) = self
                .profile
                .settings
                .as_ref()
                .ok_or_else(|| invalid("Save requires project gameplay settings"))?;
            self.campaign = Some(Campaign::resume(cfg.clone(), catalog, p.clone())?);
        }
        Ok(())
    }
    pub(crate) fn enter_level(&mut self, scene: &str, source: Option<Progress>) -> io::Result<()> {
        let Some((cfg, catalog)) = &self.profile.settings else {
            return Ok(());
        };
        if !catalog.names().iter().any(|s| s == scene) {
            return Err(invalid("Unknown campaign scene"));
        }
        let run = if let Some(progress) = source {
            if progress.route.current != scene {
                return Err(invalid("Save points to another scene"));
            }
            Campaign::resume(cfg.clone(), catalog, progress)?
        } else {
            Campaign::new(cfg.clone(), scene)
        };
        run.apply(&mut self.runtime.app.world, &self.layer, &self.profile)?;
        self.campaign = Some(run);
        self.sample_boom();
        self.previous_boom = None;
        Ok(())
    }
    pub fn bring_players(&mut self, previous: &Session, route: SceneStack) -> io::Result<()> {
        if let Some(mut state) = previous.capture_progress()? {
            let scene = route.current.clone();
            state.route = route;
            self.enter_level(&scene, Some(state))?;
            if let (Some(active), Some(old)) = (&mut self.campaign, &previous.campaign) {
                active.controls = old.controls.clone();
            }
        }
        Ok(())
    }
    pub fn rebind_player_key(&mut self, player: &str, name: &str, key: &str) -> io::Result<()> {
        if self.is_replaying() || self.is_recording() {
            return Err(invalid(
                "Finish playback or recording before changing bindings",
            ));
        }
        self.campaign
            .as_mut()
            .ok_or_else(|| invalid("No local players"))?
            .bind_key(&mut self.runtime.app.world, &self.layer, player, name, key)
    }
    pub fn join_player(&mut self, device: i64, seat: &str) -> io::Result<()> {
        let c = self
            .campaign
            .as_mut()
            .ok_or_else(|| invalid("Configure local players first"))?;
        c.controls.join(&c.config, device, seat)
    }
    pub fn leave_player(&mut self, device: i64) -> bool {
        let Some(c) = &mut self.campaign else {
            return false;
        };
        let Some(owner) = c.controls.disconnect(device) else {
            return false;
        };
        if let Some(id) = c.actor(&owner).and_then(|id| self.layer.entity(id))
            && let Some(table) = self
                .runtime
                .app
                .world
                .get_mut::<xrack_game::activity::InputActions>(id)
        {
            table.gamepad(xrack_runtime::GamepadEvent::disconnected(device));
        }
        true
    }
    pub fn edit_item(&mut self, actor: u32, item: u32, equip: Option<bool>) -> io::Result<()> {
        let w = &mut self.runtime.app.world;
        let id = self
            .layer
            .entity(actor)
            .ok_or_else(|| invalid("Missing inventory owner"))?;
        let mut bag = w
            .get::<Inventory>(id)
            .cloned()
            .ok_or_else(|| invalid("A player inventory is required"))?;
        let event = if let Some(enabled) = equip {
            bag.equip(item, enabled)
                .map_err(|_| invalid("Cannot equip this item"))?;
            Order::Equip {
                actor,
                item,
                enabled,
            }
        } else {
            let offer = self
                .campaign
                .as_ref()
                .and_then(|c| c.config.shop.iter().find(|p| p.item == item))
                .ok_or_else(|| invalid("Unknown shop item"))?;
            let purse = w
                .resource_mut::<Facts>()
                .ok_or_else(|| invalid("Missing wallet"))?;
            offer.purchase(purse, &mut bag)?;
            Order::Buy { actor, item }
        };
        *w.get_mut::<Inventory>(id)
            .ok_or_else(|| invalid("Missing bag"))? = bag;
        self.trial.order(event);
        Ok(())
    }
    pub fn hud_input(&mut self, request: HudAction) -> io::Result<()> {
        if self.is_replaying() {
            return Err(invalid("Take control before issuing live commands"));
        }
        let hero = self
            .local_actor()
            .or_else(|| self.hero())
            .and_then(|e| self.runtime.app.world.get::<Placement>(e))
            .map(|p| p.id);
        match request {
            HudAction::Buy(item) | HudAction::Equip(item, _) => {
                let enabled = match request {
                    HudAction::Equip(_, on) => Some(on),
                    _ => None,
                };
                let id = hero.ok_or_else(|| invalid("Missing player"))?;
                self.edit_item(
                    id,
                    item.try_into().map_err(|_| invalid("Invalid item ID"))?,
                    enabled,
                )
            }
            HudAction::Setting(k, v) => self
                .campaign
                .as_mut()
                .ok_or_else(|| invalid("No game settings"))?
                .progress
                .set_setting(&k, v),
            HudAction::Bind(player, name, key) => self.rebind_player_key(&player, &name, &key),
            HudAction::Input(k, down) => {
                if self.input_action(&k, down) {
                    Ok(())
                } else {
                    Err(invalid("Unbound input action"))
                }
            }
            HudAction::Choose(yes) => {
                let (actor, beat, ..) = self
                    .pending_choice()
                    .ok_or_else(|| invalid("No active choice"))?;
                self.choose_dialogue(actor, beat, yes)
            }
            HudAction::Cast => self.cast_actor(hero),
            _ => Err(invalid("Expected a gameplay command")),
        }
    }
    /// Use presentation state only for drawing and camera following.
    pub fn display_pose(&self, id: u32) -> Option<Transform3D> {
        let pose = self
            .runtime
            .app
            .world
            .get::<GlobalTransform>(self.layer.entity(id)?)?
            .sample(self.runtime.app.time().tick, self.display_alpha);
        Some(pose.then(LocalTransform::at(0., -*self.pivots.get(&id)?, 0.).0))
    }
    pub fn present(&mut self, alpha: f64) -> bool {
        if self.runtime.app.paused() || !alpha.is_finite() {
            return false;
        }
        let n = alpha.clamp(0., 1.);
        if self.display_alpha == n {
            return false;
        }
        self.display_alpha = n;
        let tick = self.runtime.app.time().tick;
        self.runtime
            .app
            .world
            .query::<GlobalTransform>()
            .any(|(_, p)| p.interpolates(tick))
    }
    pub fn display_alpha(&self) -> f64 {
        self.display_alpha
    }
    pub fn display_position(&self, id: u32) -> Option<[f64; 3]> {
        let p = self.display_pose(id)?.origin();
        Some([p.x, p.y, p.z])
    }
    pub fn display_time(&self) -> f64 {
        let time = self.runtime.app.time();
        (time.tick as f64 + self.display_alpha - 1.).max(0.) * time.delta.as_secs_f64()
    }
}
