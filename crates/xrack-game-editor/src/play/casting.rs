//! Resolve a local player or an explicit actor at the input boundary.
use super::*;
use xrack_ecs::Entity;
impl Session {
    fn caster(&self, actor: Option<u32>) -> Option<Entity> {
        match actor {
            Some(key) => self.entity(key),
            None => self.local_actor().or_else(|| self.hero()),
        }
    }

    pub fn player_skills(&self) -> Vec<SkillStatus> {
        self.caster(None).map_or_else(Vec::new, |actor| {
            scene_play::skills(&self.runtime.app.world, actor)
        })
    }
    pub fn skill_labels(&self) -> Vec<String> {
        self.player_skills()
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                if s.cooldown == 0 {
                    format!("{} · {}", i + 1, s.key)
                } else {
                    format!(
                        "{} · {:.1}s",
                        i + 1,
                        s.cooldown as f64 / TICKS_PER_SECOND as f64
                    )
                }
            })
            .collect()
    }

    pub fn player_target(&self, slot: u32) -> Option<u32> {
        self.target_for(self.caster(None)?, slot)
    }
    fn target_for(&self, source: Entity, slot: u32) -> Option<u32> {
        scene_play::target_for(&self.runtime.app.world, source, slot)
    }
    pub fn cast(&mut self) -> io::Result<()> {
        self.cast_player_slot(0, None)
    }
    pub fn cast_actor(&mut self, actor: Option<u32>) -> io::Result<()> {
        self.cast_intent(actor, 0, None)
    }
    pub fn cast_player_slot(&mut self, slot: u32, target: Option<u32>) -> io::Result<()> {
        self.cast_intent(None, slot, target)
    }
    fn cast_intent(
        &mut self,
        actor: Option<u32>,
        slot: u32,
        target: Option<u32>,
    ) -> io::Result<()> {
        let source = self
            .caster(actor)
            .ok_or_else(|| invalid("Missing caster"))?;
        let id = self
            .runtime
            .app
            .world
            .get::<Placement>(source)
            .ok_or_else(|| invalid("Missing caster"))?
            .id;
        let target = target
            .or_else(|| self.target_for(source, slot))
            .ok_or_else(|| invalid("No available skill or target in range"))?;
        self.cast_slot(id, slot, target)
    }

    pub fn cast_slot(&mut self, actor: u32, slot: u32, target: u32) -> io::Result<()> {
        self.issue(GameplayCommand::Slot {
            actor,
            slot,
            target,
        })
    }
}
