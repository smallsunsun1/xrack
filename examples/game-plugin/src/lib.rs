//! A game module built independently of the host and editor.
use xrack_ecs::{Component, Schedule, World, Write};
use xrack_game::{GameModule, Plugin};

#[derive(Component)]
pub struct Battery(pub u32);
#[derive(Component)]
pub struct Reserve(pub u32);

#[derive(Default)]
pub struct Recharge;
impl GameModule for Recharge {
    const ID: &'static str = "example.recharge";
    const HOST_API: (u32, u32) = (1, 1);
    const VERSION: u32 = 1;
}
impl Plugin for Recharge {
    fn build(self, _: &mut World, plan: &mut Schedule) {
        plan.par_each::<(Write<Battery>, Write<Reserve>)>(
            "recharge.transfer",
            &[],
            |_, (mut cell, mut reserve), _| {
                let amount = reserve.0.min(100u32.saturating_sub(cell.0)).min(2);
                if amount > 0 {
                    cell.0 += amount;
                    reserve.0 -= amount;
                }
            },
        );
    }
}
