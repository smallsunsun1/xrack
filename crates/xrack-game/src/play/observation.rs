//! Registered simulation values, in local component coordinates.
use super::*;
use crate::platform::PlatformController2D;
pub(super) fn appearance(style: &Appearance, add: &mut dyn FnMut(u64)) {
    for v in [style.yaw, style.scale, style.pitch, style.roll] {
        add(v as u64);
    }
}
pub(super) fn vitals(v: &Vitals, add: &mut dyn FnMut(u64)) {
    for n in [
        v.health,
        v.mana,
        v.cooldown,
        v.casting,
        v.hurt,
        v.power.amount,
        v.power.remaining,
        v.shield.amount,
        v.shield.remaining,
    ] {
        add(n.into());
    }
}
pub(super) fn swing(s: &Swing, add: &mut dyn FnMut(u64)) {
    for state in [
        s.started,
        s.slot.into(),
        s.target.into(),
        s.frame.to_bits(),
        u64::from(s.hit),
        s.queued.map_or(u64::MAX, u64::from),
    ] {
        add(state);
    }
}
pub(super) fn stagger(s: &Stagger, add: &mut dyn FnMut(u64)) {
    add(s.until);
}
pub(super) fn slot_timers(timers: &SlotTimers, add: &mut dyn FnMut(u64)) {
    for remaining in &timers.remaining {
        add((*remaining).into());
    }
}
pub(super) fn engagement(focus: &Engagement, add: &mut dyn FnMut(u64)) {
    add(focus.target.into());
    add(focus.returning.into());
}
pub(super) fn character_motor(m: &CharacterMotor, add: &mut dyn FnMut(u64)) {
    if let Some(status) = m.status {
        let state = status.state;
        add(status.support_id.into());
        add(state.jumps as u64);
        add(state.air_count as u64);
        add(state.wall_count as u64);
        add(u64::from(state.grounded)
            | u64::from(state.hit_wall) << 1
            | u64::from(state.hit_ceiling) << 2
            | u64::from(state.wall_sliding) << 3
            | u64::from(state.climbing) << 4);
        for v in status.velocity {
            add(v.to_bits());
        }
    }
}
pub(super) fn player(player: &Player, add: &mut dyn FnMut(u64)) {
    add(player.node.into());
    add(player.prior_node.into());
    add(player.ticks.into());
}
pub(super) fn flipbook(sprite: &Flipbook, add: &mut dyn FnMut(u64)) {
    add(sprite.frame().into());
    add(sprite.elapsed);
    add(sprite.speed as u64);
    add(sprite.subtick.into());
    add(u64::from(sprite.pending_start)
        | u64::from(sprite.completed) << 1
        | u64::from(sprite.playing) << 2);
    for byte in sprite.active.as_bytes() {
        add((*byte).into());
    }
    // Preserve the digest of recordings made before queueing was introduced.
    for clip in &sprite.queued {
        add(0x100 + clip.len() as u64);
        for byte in clip.bytes() {
            add(byte.into());
        }
    }
}
pub(super) fn platform_controller2d(c: &PlatformController2D, add: &mut dyn FnMut(u64)) {
    if let Some(status) = &c.state {
        let m = &status.motion;
        add(m.jump_count as u64);
        add(m.air_jump_count as u64);
        add(status.floor as u64);
        add(u64::from(status.grounded));
        add(m.velocity.x.0.to_bits());
        add(m.velocity.y.0.to_bits());
        for s in [&m.supporting_platform, &m.climbing_ladder] {
            add(s.len() as u64);
            for v in s.bytes() {
                add(v.into());
            }
        }
    }
}
pub(super) fn decision(d: &Decision, add: &mut dyn FnMut(u64)) {
    add(d.active.map_or(u64::MAX, |v| v as u64));
    add(d.last as u64);
    add(d.ticks.into());
}
pub(super) fn pending_cast(c: &crate::brain::PendingCast, add: &mut dyn FnMut(u64)) {
    for n in c.progress() {
        add(n.into());
    }
}
pub(super) fn flights(f: &Flights, add: &mut dyn FnMut(u64)) {
    add(f.shots.len() as u64);
    for s in &f.shots {
        add(s.target.into());
        add(s.slot.into());
        add(s.remaining.to_bits());
        for x in s.position {
            add(x.to_bits());
        }
    }
}
pub(super) fn afflictions(a: &Afflictions, add: &mut dyn FnMut(u64)) {
    add(a.active.len() as u64);
    for d in &a.active {
        for v in [d.source, d.slot, d.damage, d.interval, d.next, d.remaining] {
            add(v.into());
        }
    }
}
pub(super) fn inventory(bag: &Inventory, add: &mut dyn FnMut(u64)) {
    add(bag.capacity.into());
    add(bag.stacks.len() as u64);
    for item in &bag.stacks {
        for n in [
            item.item.id,
            item.item.slot,
            item.item.power,
            item.item.armor,
            item.item.limit,
            item.count,
        ] {
            add(n.into());
        }
        add(u64::from(item.equipped));
    }
}
pub(super) fn quest_log(q: &crate::objectives::QuestLog, add: &mut dyn FnMut(u64)) {
    add(q.stage.into());
    add(q.progress.into());
}
