//! Only adapter-specific components extend the core gameplay schema.
use super::*;
use xrack_game::components::{authored, state};
pub(super) fn builtin_modules() -> io::Result<xrack_game::GameModules<PhysicsBridge>> {
    let mut modules = scene_play::modules()?;
    modules.declare(vec![
        authored::<logic::host::ActorInputs>("ActorInputs")
            .requires(&[logic::NAME])
            .build(),
        authored::<logic::ActorSource>(logic::NAME).build(),
        authored::<crate::motion::Edits>(crate::motion::NAME).build(),
        authored::<crate::transfer::Mapping>(crate::transfer::NAME).build(),
        state::<logic::host::Memory>("studio.actor-state", &[logic::NAME, "ActorInputs"]).build(),
    ])?;
    Ok(modules)
}
