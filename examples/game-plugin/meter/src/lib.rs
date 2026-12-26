//! Optional monitoring for a separate, versioned gameplay extension.
use recharge::{Battery, Recharge, Reserve};
use xrack_ecs::{Component, Read, Schedule, World, Write};
use xrack_game::{GameModule, Plugin};
#[derive(Component, Default)]
pub struct Level(pub u32);
#[derive(Component, Default)]
pub struct Peak(pub u32);
#[derive(Component, Default)]
pub struct Samples(pub u64);
#[derive(Default)]
pub struct Meter;
impl GameModule for Meter {
    const ID: &'static str = "example.meter";
    const REQUIRES: &'static [(&'static str, u32)] = &[(Recharge::ID, Recharge::VERSION)];
}
impl Plugin for Meter {
    fn build(self, _: &mut World, schedule: &mut Schedule) {
        schedule.par_each::<(
            Write<Level>,
            Write<Peak>,
            Write<Samples>,
            Read<Battery>,
            Read<Reserve>,
        )>(
            "meter.sample",
            &["recharge.transfer"],
            |_, (mut level, mut peak, mut count, battery, reserve), _| {
                level.0 = battery.0;
                peak.0 = peak.0.max(battery.0.saturating_add(reserve.0));
                count.0 += 1;
            },
        );
    }
}
