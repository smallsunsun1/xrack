//! Shared with a native player. This module has no Studio UI dependency.
#[derive(Clone, xrack_ecs::Component, xrack_ecs::Reflect)]
pub struct Rotor {
    #[inspect(label = "Rotor angle", min = 0, max = 359)]
    pub angle: i32,
    #[inspect(label="Step", min=-30, max=30)]
    pub step: i32,
}
impl Default for Rotor {
    fn default() -> Self {
        Self { angle: 0, step: 7 }
    }
}
#[derive(Default)]
pub struct RotorModule;
impl xrack_game::GameModule for RotorModule {
    const ID: &'static str = "example.rotor";
    fn generate(
        scene: &str,
        profile: &xrack_ecs::Registry,
    ) -> std::io::Result<Option<Vec<xrack_game::map::GeneratedObject>>> {
        if scene != "scene" {
            return Ok(None);
        }
        let mut actor = xrack_game::map::GeneratedObject::new("rotor.main", "spawn", [512, 320]);
        actor.label = "Rotor".into();
        profile
            .attach_data(&mut actor.components, "Rotor")
            .map_err(std::io::Error::other)?;
        profile
            .attach_data(&mut actor.components, "XRack")
            .map_err(std::io::Error::other)?;
        let script = actor
            .components
            .get_mut("XRack")
            .ok_or_else(|| std::io::Error::other("Missing script"))?;
        script.insert("source".into(), SCRIPT.into());
        script.insert("shared".into(), NAME.into());
        Ok(Some(vec![actor]))
    }
    fn register(r: &mut xrack_ecs::Registry) -> Result<(), xrack_ecs::EditError> {
        r.register::<Rotor>("Rotor")?;
        Ok(())
    }
}
impl xrack_game::Plugin for RotorModule {
    fn build(self, _: &mut xrack_ecs::World, plan: &mut xrack_ecs::Schedule) {
        plan.system(
            "rotor.advance",
            &[],
            xrack_ecs::System::each::<(xrack_ecs::Write<Rotor>,)>(|_, (mut r,), _| {
                r.angle = (r.angle + r.step).rem_euclid(360);
            }),
        );
    }
}

pub const SCRIPT: &str = include_str!("rotor.xr");
pub const NAME: &str = "scripts/Rotor.xr";
