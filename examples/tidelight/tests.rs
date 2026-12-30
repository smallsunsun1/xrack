use super::*;
use game::{Keys, Kind};
use std::{cell::RefCell, rc::Rc};
use xrack_runtime::{Component, EventResult, KeyEvent, Value};
use xrack_testing::{ContactPhase, PointerDevice, PointerStep, Size, UiDriver};
type Check = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn clear_all_chapters_through_inputs_and_replay_the_same_results() -> Result<()> {
    let mut game = Harbor::load()?;
    complete(&mut game)?;
    let stats = |h: &Harbor| {
        (
            h.run.total,
            h.run.defeats,
            h.run.broken,
            h.run.sigils,
            h.run.score,
            h.run.hits,
        )
    };
    let first = stats(&game);
    assert!(game.inputs > 100 && game.splash_count >= 5);
    assert!(game.run.mode == Mode::Won && game.run.defeats >= 6 && game.run.hits >= 9);
    assert_eq!(game.run.sigils, 7);
    assert!(game.run.jade);
    game.command("menu")?;
    game.gi = true;
    complete(&mut game)?;
    assert_eq!(first, stats(&game));
    assert!(game.stage.borrow().art.indirect.is_some());
    Ok(())
}
#[test]
fn gear_swaps_keep_hands_and_cloth_attached_to_the_animated_pose() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("accept")?;
    control(&mut h, 11)?;
    h.draw()?;
    let collect = |h: &Harbor| {
        let s = h.stage.borrow();
        assert_eq!(s.art.skins.len(), 2);
        s.art
            .draws
            .iter()
            .filter(|d| d.key.group == 100000)
            .map(|d| (d.id, d.material.sheet, d.transform.offset))
            .collect::<Vec<_>>()
    };
    let before = collect(&h);
    h.command("outfit")?;
    h.draw()?;
    let other = collect(&h);
    assert_eq!(before.len(), 8);
    assert!(
        before
            .iter()
            .zip(&other)
            .all(|(a, b)| a.0 == b.0 && a.2 == b.2)
    );
    assert!(
        before
            .iter()
            .zip(&other)
            .filter(|(a, b)| a.1 != b.1)
            .count()
            >= 4
    );
    control(&mut h, 19)?;
    h.draw()?;
    assert_ne!(other, collect(&h));
    Ok(())
}
#[test]
fn takeoff_double_jump_cooldowns_and_pause_obey_the_fixed_clock() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("accept")?;
    h.command("jump")?;
    h.update(1., true, false, false)?;
    let height = h.run.player.at[1];
    assert!(height < 552. && !h.run.player.grounded);
    for _ in 0..8 {
        h.update(1., true, false, false)?;
    }
    h.step(Keys {
        jump: true,
        held: true,
        ..Default::default()
    })?;
    assert_eq!(h.run.player.jump_left, 0);
    h.command("rush")?;
    h.update(1., false, false, false)?;
    assert_eq!(h.run.player.dash, 11);
    h.command("pause")?;
    let tick = h.run.ticks;
    h.update(-1., true, true, true)?;
    assert_eq!(h.run.ticks, tick);
    h.command("pause")?;
    h.command("rush")?;
    h.update(1., false, false, false)?;
    assert_eq!(h.run.player.dash, 10);
    h.command("reset")?;
    assert_eq!(h.run.player.hp, 5);
    assert_eq!(h.player.target(), 0);
    assert_eq!(h.run.player.at, h.run.checkpoint);
    assert!(
        h.step(Keys {
            x: f32::INFINITY,
            ..Default::default()
        })
        .is_err()
    );
    Ok(())
}
#[test]
fn bridge_cracks_in_world_cells_and_rebuilds_on_chapter_restart() -> Result<()> {
    let mut h = Harbor::load()?;
    h.enter(1, false)?;
    let tile = [21, 0];
    assert!(h.run.map.get(1, tile).is_some());
    let liters = h.ocean.volume();
    control(&mut h, 336)?;
    h.draw()?;
    assert!(h.run.map.get(1, tile).is_none());
    assert!(h.run.broken >= 5 && !h.scraps.is_empty());
    assert!(h.ocean.volume() > liters);
    h.command("chapter")?;
    assert!(h.run.map.get(1, tile).is_some());
    assert!(h.scraps.is_empty());
    Ok(())
}
#[test]
fn a_missed_landing_and_boss_lock_never_skip_a_level() -> Result<()> {
    let mut h = Harbor::load()?;
    h.enter(2, false)?;
    let gate = h
        .run
        .things
        .iter()
        .find(|m| m.tag == Kind::Gate)
        .unwrap()
        .at;
    h.run.gold = h.level().quota;
    h.run.player.at = gate;
    h.step(Keys::default())?;
    assert_eq!(h.run.mode, Mode::Active);
    assert!(h.run.near_gate && !h.run.charged(h.level()));
    h.run.player.at = [930., 650.];
    h.run.player.hp = 1;
    h.step(Keys::default())?;
    assert_eq!(h.run.mode, Mode::Lost);
    h.command("accept")?;
    assert_eq!(h.run.player.hp, 5);
    assert_eq!(h.run.player.at, h.run.checkpoint);
    Ok(())
}
fn tap<C: Component>(driver: &mut UiDriver<C>, point: [f32; 2]) -> Check {
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: 3,
            phase,
            at: point,
            button: Default::default(),
        })?;
    }
    Ok(())
}
fn keyboard<C: Component>(ui: C) -> Check {
    let mut driver = UiDriver::headless(ui, Size::new(1280., 720.));
    for (key, down) in [("d", true), ("w", true), ("j", true), ("k", true)] {
        assert_eq!(
            driver.dispatch_focus_key(
                &KeyEvent {
                    key: key.into(),
                    ..Default::default()
                },
                down
            ),
            EventResult::Accept
        );
    }
    assert!(driver.advance_tick());
    tap(&mut driver, [233., 665.])?;
    driver.resize(Size::new(390., 844.));
    tap(&mut driver, [151., 621.])?;
    tap(&mut driver, [335., 554.])?;
    driver.resize(Size::new(640., 360.));
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: 2,
            phase,
            at: [608., 332.],
            button: Default::default(),
        })?;
    }
    Ok(())
}
#[test]
fn keyboard_and_touch_dispatch_match_in_interpreter_and_aot() -> Check {
    let path = "examples/tidelight/tidelight.xr";
    let mut prep =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(path)?, path, Default::default())?;
    let catalog = prep.take_translation_catalog();
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&prep.module, path, catalog)?;
    let live = program.create("Tidelight")?;
    let mut aot = Tidelight::new();
    live.set("mode", Value::Int(1))?;
    aot.set_mode(1);
    live.set("sound-off", Value::Bool(true))?;
    aot.set_sound_off(true);
    let one = Rc::new(RefCell::new(Vec::new()));
    let two = Rc::new(RefCell::new(Vec::new()));
    let v = one.clone();
    let _i = aot
        .intent()
        .connect(move |op| v.borrow_mut().push(op.clone()));
    let v = one.clone();
    let _t = aot
        .tick()
        .connect(move |(x, a, b, c)| v.borrow_mut().push(format!("{x} {a} {b} {c}")));
    let v = two.clone();
    let _j = live.connect("intent", move |args| {
        if let [Value::String(op)] = args {
            v.borrow_mut().push(op.clone());
        }
    })?;
    let v = two.clone();
    let _k = live.connect("tick", move |args| {
        if let [
            Value::Float(x),
            Value::Bool(a),
            Value::Bool(b),
            Value::Bool(c),
        ] = args
        {
            v.borrow_mut().push(format!("{x} {a} {b} {c}"));
        }
    })?;
    keyboard(aot)?;
    keyboard(live.clone())?;
    assert_eq!(live.take_error(), None);
    assert_eq!(*one.borrow(), *two.borrow());
    assert_eq!(
        *one.borrow(),
        [
            "jump",
            "attack",
            "rush",
            "1 true true false",
            "outfit",
            "outfit",
            "jump",
            "jump"
        ]
    );
    Ok(())
}
#[test]
fn menu_controls_reach_game_pause_and_resume() -> Check {
    let mut h = Harbor::load()?;
    h.quiet = true;
    let host = mount(h, "zh-CN", true)?;
    let mut driver = UiDriver::headless(host.ui, Size::new(1280., 720.));
    driver.click("depart");
    assert_eq!(driver.component().get_mode(), 1);
    tap(&mut driver, [1210., 54.])?;
    assert_eq!(driver.component().get_mode(), 2);
    tap(&mut driver, [1184., 44.])?;
    assert!(driver.component().get_gi());
    driver.click("resume");
    assert_eq!(driver.component().get_mode(), 1);
    tap(&mut driver, [233., 665.])?;
    assert!(driver.component().get_jade());
    tap(&mut driver, [1013., 662.])?;
    assert!(driver.advance_tick());
    assert!(driver.component().get_dash() < 0.1);
    assert!(driver.component().get_error_text().is_empty());
    Ok(())
}

#[test]
fn replay_one_crossing_restores_only_its_entry_totals() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("accept")?;
    assert!(h.enter(1, true).is_err());
    control(&mut h, 2400)?;
    assert_eq!(h.run.mode, Mode::Clear);
    let totals = |v: &game::Run| {
        (
            v.previous + v.gold,
            v.score,
            v.total,
            v.hits,
            v.broken,
            v.defeats,
            v.sigils,
        )
    };
    let banked = totals(&h.run);
    h.command("accept")?;
    control(&mut h, 276)?;
    assert!(h.run.gold > 0);
    h.command("outfit")?;
    h.command("chapter")?;
    assert_eq!(h.run.level, 1);
    assert_eq!(h.run.gold, 0);
    assert!(h.run.jade);
    assert_eq!(totals(&h.run), banked);
    Ok(())
}

#[test]
fn demonstration_crosses_both_intervals_and_hands_controls_back() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("guide")?;
    for chapter in 0..3 {
        assert_eq!(h.run.mode, Mode::Active);
        assert_eq!(h.run.level, chapter);
        for _ in 0..950 {
            h.update(0., false, false, false)?;
            if h.run.mode != Mode::Active {
                break;
            }
        }
        if chapter < 2 {
            for _ in 0..89 {
                h.command("idle")?;
            }
            assert_eq!(h.run.mode, Mode::Clear);
            h.command("idle")?;
        }
    }
    assert_eq!(h.run.mode, Mode::Won);
    assert_eq!(h.run.total, 1763);
    for op in ["jump", "attack", "wave", "rush"] {
        h.command("menu")?;
        h.command("guide")?;
        h.command("pause")?;
        for _ in 0..100 {
            h.command("idle")?;
        }
        assert_eq!(h.run.mode, Mode::Paused);
        h.command("pause")?;
        assert!(h.guided);
        h.command(op)?;
        assert!(!h.guided);
    }
    Ok(())
}

#[test]
fn tall_view_keeps_two_independent_contacts_during_play_and_rotation() -> Check {
    let mut h = Harbor::load()?;
    h.quiet = true;
    let host = mount(h, "zh-CN", true)?;
    let mut driver = UiDriver::headless(host.ui, Size::new(390., 844.));
    // Primary actions are Buttons. Direct pointer contacts below exercise the
    // independently captured TouchAreas on the two halves of the deck.
    driver.try_click("palm-start")?;
    assert_eq!(driver.component().get_mode(), 1);
    let send = |ui: &mut UiDriver<Tidelight>, id, phase, at| {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: id,
            phase,
            at,
            button: Default::default(),
        })
    };
    let east = [149., 554.];
    let jump = [335., 554.];
    let start = driver.component().get_progress();
    send(&mut driver, 1, ContactPhase::Down, east)?;
    send(&mut driver, 2, ContactPhase::Down, jump)?;
    for _ in 0..5 {
        assert!(driver.advance_tick());
    }
    let mid = driver.component().get_progress();
    assert!(mid > start);
    send(&mut driver, 2, ContactPhase::Up, jump)?;
    for _ in 0..10 {
        assert!(driver.advance_tick());
    }
    assert!(driver.component().get_progress() > mid + 0.01);
    send(&mut driver, 1, ContactPhase::Up, east)?;
    tap(&mut driver, [151., 621.])?;
    assert!(driver.component().get_jade());
    tap(&mut driver, [280., 685.])?;
    assert_eq!(driver.component().get_mode(), 2);
    let at = driver.component().get_elapsed();
    driver.resize(Size::new(844., 390.));
    assert!(driver.advance_tick());
    assert_eq!(driver.component().get_elapsed(), at);
    driver.try_click("resume")?;
    assert_eq!(driver.component().get_mode(), 1);
    assert!(driver.component().get_error_text().is_empty());
    Ok(())
}

#[test]
fn holding_the_effects_table_does_not_stop_the_game_or_change_its_inputs() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("accept")?;
    h.command("stats")?;
    control(&mut h, 85)?;
    h.command("meter-back")?;
    let pinned = h.capture().ok_or("No pinned sample")?.serial;
    assert_eq!(pinned, 84);
    control(&mut h, 150)?;
    assert_eq!(h.capture().unwrap().serial, pinned);
    assert_eq!(h.run.total, 235);
    h.command("meter-forward")?;
    assert_eq!(h.capture().unwrap().serial, pinned + 1);
    h.command("meter-live")?;
    assert_eq!(h.capture().unwrap().serial, 235);
    h.command("meter-hold")?;
    h.command("reset")?;
    assert!(h.capture().is_none());
    Ok(())
}
