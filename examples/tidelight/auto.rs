//! A deterministic controller used by integration tests, screenshots and
//! the optional guided demo. It emits the same commands as a human player.
use super::game::{Chapter, Keys, Kind, Run};
pub fn controls(run: &Run, level: &Chapter) -> Keys {
    let p = &run.player;
    let [x, y] = p.at;
    let t = run.ticks;
    let mut dir = 1.;
    let mut jump = false;
    let mut rush = false;
    let mut wave = false;
    let mut drop = false;
    if p.grounded {
        let above = run.things.iter().any(|m| {
            m.active
                && matches!(m.tag, Kind::Ember | Kind::Compass)
                && m.at[0] - x > 60.
                && m.at[0] - x < 155.
                && m.at[1] < y - 118.
        });
        let at_edge = run
            .map
            .layout
            .pick([x + 33., y + 4.])
            .is_some_and(|cell| run.map.get(1, cell).is_none());
        jump = above || at_edge && y > 535.;
        if p.at[1] < 500. && at_edge && !above {
            drop = true;
        }
    }
    if run.level == 1 && x > 1860. && x < 2500. {
        if p.grounded && x < 2200. {
            jump = true;
        }
        if !p.grounded && p.speed[1] > 2. && p.jump_left > 0 {
            jump = true;
        }
        rush = !p.grounded && x > 2030. && p.recharge == 0 && x < 2300.;
    }
    if !p.grounded && y > 498. && p.speed[1] > 0. && p.jump_left > 0 {
        let gap = run
            .map
            .layout
            .pick([x + 28., 560.])
            .is_some_and(|c| run.map.get(1, c).is_none());
        jump = gap;
    }
    if let Some(warden) = run.boss()
        && x > 2190.
    {
        let offset = warden.at[0] - x;
        dir = if offset.abs() > 68. {
            offset.signum()
        } else {
            0.
        };
        if dir == 0. && p.face != offset.signum() {
            dir = offset.signum();
        }
        if p.grounded && (warden.at[1] < y - 110. || t.is_multiple_of(63)) {
            jump = true;
        }
        wave = offset.abs() < 450. && p.mana >= 45 && !p.lock() && p.face == offset.signum();
    }
    if x > level.width - 220. && !run.charged(level) && run.boss().is_none() {
        dir = -1.;
    }
    Keys {
        x: dir,
        jump,
        held: true,
        strike: !wave,
        rush,
        wave,
        drop,
    }
}
