//! AOT signal connections and retained painting shared by both window hosts.
use crate::{Result, Tidelight, effects, game, harbor::Harbor, view};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};
use xrack_runtime::SceneScope;

pub struct Host {
    pub ui: Tidelight,
    pub _session: Session,
}
pub struct Session {
    pub _scope: SceneScope,
    pub _art: effects::Binding,
}
fn publish(ui: &mut Tidelight, game: &Harbor) -> Result<()> {
    game.draw()?;
    let g = &game.run;
    let p = &g.player;
    ui.set_mode(g.mode as i64);
    ui.set_chapter(g.level as i64);
    ui.set_health(p.hp.clamp(0, game::LIFE).into());
    ui.set_level_gold(g.gold as i64);
    ui.set_lifetime_gold((g.gold + g.previous) as i64);
    ui.set_medals(g.sigils.count_ones().into());
    ui.set_quota(game.level().quota as i64);
    ui.set_available(
        game.level()
            .population
            .iter()
            .filter(|v| v.tag == game::Kind::Ember)
            .count() as i64,
    );
    ui.set_points(g.score.into());
    ui.set_enemy_health(
        g.boss()
            .filter(|m| (p.at[0] - m.home[0]).abs() < 690.)
            .map_or(0, |m| i64::from(m.hp.max(0))),
    );
    ui.set_elapsed(g.total as f64 / 60.);
    ui.set_dash(1. - f64::from(p.recharge) / 43.);
    ui.set_mana(f64::from(p.mana) / 100.);
    ui.set_checked_in(g.notice > 0);
    ui.set_progress(f64::from((p.at[0] / game.level().width).clamp(0., 1.)));
    ui.set_unlocked(g.charged(game.level()));
    ui.set_near_gate(g.near_gate);
    ui.set_jade(g.jade);
    ui.set_gi(game.gi);
    ui.set_sound_off(game.quiet);
    ui.set_demo(game.guided);
    ui.set_event_no(game.sound_index);
    ui.set_diagnostic(game.stats);
    ui.set_fx_tier(game.tier.label().into());
    ui.set_fx_slots_limit(i64::from(game.policy.slots));
    ui.set_fx_light_limit(i64::from(game.policy.lights));
    ui.set_fx_fallback(
        game.tier.limits().compute && game.player.backend() == Some(effects::Backend::Host),
    );
    if game.stats {
        let capture = game.capture();
        game.inspector.publish(ui, game);
        let data = capture.and_then(|v| v.rows.iter().find(|r| r.source == game.inspected));
        if let (Some(row), Some(frame)) = (data, capture)
            && let Some(emitter) = row.emitters.get(game.emitter)
        {
            let channel = game.inspector.channel(emitter);
            let result = frame.diagnose(row.source, channel);
            ui.set_fx_source(format!(
                "{}   #{}   /   {}",
                row.resource,
                row.source.0,
                row.cameras.join(", ")
            ));
            ui.set_fx_emitter(emitter.name.clone());
            ui.set_fx_event(channel.to_owned());
            ui.set_fx_reason(format!("{:?}", row.reason));
            ui.set_fx_state(if matches!(result, effects::Diagnosis::MissingAsset(_)) {
                "MissingAsset".into()
            } else {
                format!("{result:?}")
            });
            ui.set_fx_target(row.target as i64);
            ui.set_fx_allowance(i64::from(emitter.slots));
            ui.set_fx_requested(i64::from(emitter.requested));
        } else {
            ui.set_fx_source(String::new());
            ui.set_fx_emitter(String::new());
            ui.set_fx_event(String::new());
            ui.set_fx_reason(String::new());
            ui.set_fx_state(String::new());
            ui.set_fx_target(0);
            ui.set_fx_allowance(0);
            ui.set_fx_requested(0);
        }
        let sample = data.and_then(|v| v.observed);
        let events = capture.map(|v| v.delivery).unwrap_or_default();
        ui.set_pinned(!game.tape.is_empty());
        ui.set_serial(capture.map_or(0, |f| f.serial as i64));
        ui.set_backend(
            data.and_then(|r| r.backend)
                .map_or_else(|| "…".into(), |b| format!("{b:?}")),
        );
        ui.set_committed(data.map_or(0, |v| v.committed as i64));
        ui.set_fx_count(sample.map_or_else(|| "…".into(), |v| v.stats.alive.to_string()));
        ui.set_readback(sample.map_or_else(|| "…".into(), |v| v.tick.to_string()));
        ui.set_received(i64::from(events.delivered));
        ui.set_sent(i64::from(events.messages));
        ui.set_skipped(i64::from(events.skipped));
        ui.set_feedback(capture.map_or(0, |v| v.feedback_events as i64));
        let art = game.stage.borrow().stats;
        ui.set_draws(i64::from(art.draws));
        ui.set_batches(i64::from(art.batches));
        ui.set_joints(i64::from(art.bone_matrices));
        ui.set_water(format!("{:.3}", game.ocean.volume()));
        ui.set_breaks(i64::from(g.broken));
        ui.set_signal_count(game.inputs as i64);
    }
    ui.set_generation(ui.get_generation().wrapping_add(1));
    Ok(())
}
fn apply(ui: &mut Tidelight, handle: &RefCell<Harbor>, op: impl FnOnce(&mut Harbor) -> Result<()>) {
    let run = || {
        let mut h = handle.try_borrow_mut().map_err(|e| e.to_string())?;
        op(&mut h)?;
        publish(ui, &h)
    };
    if let Err(message) = run() {
        ui.set_error_text(message);
        ui.set_realtime(false);
    }
}
pub fn mount(game: Harbor, locale: &str, realtime: bool) -> Result<Host> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!("tidelight-{id}-draw");
    let art = view::Stage::register(&name, game.stage.clone())?;
    let mut ui = Tidelight::new();
    let context = xrack_runtime::LocaleContext::default();
    context.set_locale(locale)?;
    xrack_runtime::ComponentExt::set_locale_context(&ui, context);
    ui.set_canvas(name);
    if realtime {
        ui.set_sounds(game.shelf.sounds.clone());
    }
    ui.set_realtime(realtime);
    publish(&mut ui, &game)?;
    let state = Rc::new(RefCell::new(game));
    let copy = state.clone();
    let mut scope = SceneScope::new();
    scope.keep(
        ui.intent()
            .connect_component(ui.as_weak(), move |ui, name| {
                apply(ui, &copy, |h| h.command(name));
            }),
    );
    scope.keep(
        ui.tick()
            .connect_component(ui.as_weak(), move |ui, (x, hold, hit, drop)| {
                apply(ui, &state, |h| h.update(*x as f32, *hold, *hit, *drop));
            }),
    );
    Ok(Host {
        ui,
        _session: Session {
            _scope: scope,
            _art: art,
        },
    })
}
