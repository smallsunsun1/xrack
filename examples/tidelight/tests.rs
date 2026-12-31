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
    for p in [
        [527., 184.],
        [817., 184.],
        [542., 224.],
        [697., 224.],
        [837., 224.],
        [582., 295.],
        [856., 145.],
    ] {
        tap(&mut driver, p)?;
    }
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
    use xrack_runtime::{RecordList, RecordValue};
    live.set("diagnostic", Value::Bool(true))?;
    live.set("fx-total", Value::Int(1))?;
    aot.set_diagnostic(true);
    aot.set_fx_total(1);
    let v = FxLine {
        id: "16".into(),
        title: "Smoke".into(),
        channel: "step".into(),
        used: 4,
        wanted: 10,
        active: false,
        action: "observe/16/0".into(),
    };
    let record = RecordValue::new(
        "FxLine",
        [
            ("id".into(), Value::String(v.id.clone())),
            ("title".into(), Value::String(v.title.clone())),
            ("channel".into(), Value::String(v.channel.clone())),
            ("used".into(), Value::Int(v.used)),
            ("wanted".into(), Value::Int(v.wanted)),
            ("active".into(), Value::Bool(v.active)),
            ("action".into(), Value::String(v.action.clone())),
        ]
        .into(),
    );
    aot.set_fx_instances(vec![v]);
    live.set(
        "fx-instances",
        Value::RecordList(RecordList::new("FxLine", vec![record])),
    )?;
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
            "filter-asset",
            "filter-source",
            "filter-camera",
            "filter-event",
            "filter-emitter",
            "observe/16/0",
            "filter-clear",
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

#[test]
fn inspecting_an_impact_finds_the_last_delivery_without_mutating_the_game() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("guide")?;
    h.command("stats")?;
    h.command("emitter-next")?;
    let mut found = false;
    for _ in 0..480 {
        h.step(Keys::default())?;
        if h.capture()
            .is_some_and(|f| f.trace.iter().any(|v| v.channel == "impact"))
        {
            found = true;
            break;
        }
    }
    assert!(found);
    let tick = h.scene_tick;
    h.command("emitter-event")?;
    assert_eq!(h.scene_tick, tick);
    let frame = h.capture().unwrap();
    assert_eq!(frame.rows[0].emitters[h.emitter].name, "Cinders");
    assert!(frame.trace.iter().any(|v| v.channel == "impact"));
    assert_eq!(frame.rows[0].resource, "currents.xrvfx");
    h.command("stats")?;
    assert!(!h.stats && h.tape.is_empty());
    Ok(())
}

#[test]
fn authored_bridge_replays_a_shared_skill_with_two_sockets_water_and_debris() -> Result<()> {
    use effects::stage2d::Production;
    use xrack::game::stage2d::{Scene, Take};
    let source = assets::Source::locate()?;
    let scene = Scene::decode(&source.read("bridge.xrstage")?)?;
    let mut live = Production::open(scene.clone(), fx::DeviceTier::Desktop, |name| {
        source.read(name)
    })?;
    assert_eq!(live.plan.users["flare.xrskill"].len(), 2);
    assert_eq!(live.plan.users["ember.xrvfxlib"].len(), 3);
    for branch in ["surface", "direction"] {
        assert_eq!(
            live.plan.users[&format!("impact/{branch}/sparks.xrvfxlib")].len(),
            3
        );
    }
    assert_ne!(live.frame.anchors[0], live.frame.anchors[1]);
    let route_open = |p: &Production| {
        p.navigation
            .as_ref()
            .is_some_and(|grid| grid.is_open([2160., 576.], |_| true))
    };
    assert!(!route_open(&live));
    let take = live.plan.record()?;
    assert_eq!(take.frames[60].fragments.len(), 14);
    assert!(take.frames[60].hidden.contains("Box"));
    assert_eq!(take.frames[100].destroyed.len(), 3);
    assert!(take.frames[160].splashes > 1);
    assert!(
        take.frames[55]
            .bindings
            .iter()
            .any(|r| !r.fallback && r.field.contains("glow"))
    );
    let mut origins = Vec::new();
    for i in [0, 1] {
        let hit = take
            .frames
            .iter()
            .flat_map(|f| &f.triggers)
            .find(|v| v.cast == i && v.channel == "impact")
            .unwrap();
        let fields = hit.event.payload(&live.plan.skills[i].program, "impact")?;
        let fx::Datum::Point(at) = fields["weapon"] else {
            panic!("expected a weapon point")
        };
        origins.push(at);
        assert!(matches!(fields["faceNormal"], fx::Datum::Direction(_)));
        assert!(matches!(fields["surfaceId"], fx::Datum::Integer(_)));
    }
    assert_ne!(origins[0], origins[1]);
    let bytes = take.encode()?;
    live.advance(100)?;
    assert!(route_open(&live));
    let profile = live.frame.surface.clone();
    assert!(live.sounds.iter().any(|s| s == "splash.wav"));
    assert_eq!(live.frame.contacts, take.frames[100].contacts);
    assert!(live.stage.borrow().art.view().validate().is_ok());
    live.seek(35)?;
    assert!(!route_open(&live));
    assert!(!live.frame.hidden.contains("Box") && live.sounds.is_empty());
    assert!(live.particle_count() > 0);
    assert!(!live.stage.borrow().art.frame_lighting()?.lights.is_empty());
    live.seek(100)?;
    assert_eq!(profile, live.frame.surface);
    for tier in [fx::DeviceTier::MobileCompute, fx::DeviceTier::MobileCpu] {
        let mut low = Production::open(scene.clone(), tier, |name| source.read(name))?;
        low.use_take(Some(std::sync::Arc::new(Take::decode(&low.plan, &bytes)?)))?;
        low.seek(100)?;
        assert_eq!(profile, low.frame.surface);
        assert_eq!(low.frame.contacts, live.frame.contacts);
        assert_eq!(low.frame.destroyed, live.frame.destroyed);
        assert!(route_open(&low));
        assert!(low.sounds.is_empty());
        low.use_take(None)?;
        assert_eq!(profile, low.frame.surface);
    }
    let mut broken = scene;
    broken.casts[0].socket = Some("not-a-bone".into());
    assert!(Production::open(broken, fx::DeviceTier::Desktop, |name| source.read(name)).is_err());
    Ok(())
}

#[test]
fn decorative_sources_are_shared_and_retired_without_losing_combat_effects() -> Result<()> {
    let mut h = Harbor::load()?;
    h.command("guide")?;
    h.command("stats")?;
    for _ in 0..70 {
        h.step(Keys::default())?;
    }
    assert!(h.regions.players().count() > 0);
    let n = h.capture().unwrap().rows[0].emitters.len();
    for _ in 0..n {
        h.command("emitter-next")?;
    }
    assert!(h.inspected.0 >= 16);
    assert!(
        h.capture()
            .unwrap()
            .rows
            .iter()
            .any(|row| row.source == h.inspected)
    );
    h.command("stats")?;
    h.enter(1, false)?;
    assert_eq!(h.regions.players().count(), 0);
    assert_eq!(h.stage.borrow().art.effects.len(), 1);
    Ok(())
}

#[test]
fn visible_emitter_rows_filter_and_page_over_the_pinned_capture() -> Result<()> {
    let mut game = Harbor::load()?;
    game.command("guide")?;
    game.command("stats")?;
    for _ in 0..70 {
        game.step(Keys::default())?;
    }
    game.command("meter-hold")?;
    let mut ui = Tidelight::new();
    let refresh = |g: &Harbor, ui: &mut Tidelight| g.inspector.publish(ui, g);
    refresh(&game, &mut ui);
    let total = ui.get_fx_total();
    assert!(total > 6);
    let pinned = game.capture().unwrap().serial;
    game.command("filter-next")?;
    refresh(&game, &mut ui);
    assert_eq!(ui.get_fx_page(), 2);
    let secondary = ui.get_fx_instances()[0].clone();
    game.command(&secondary.action)?;
    assert!(game.inspected.0 >= 16);
    game.command("filter-asset")?;
    game.command("filter-camera")?;
    game.command("filter-source")?;
    for _ in 0..12 {
        game.command("filter-event")?;
        refresh(&game, &mut ui);
        if ui.get_where_event() == "impact" {
            break;
        }
    }
    assert_eq!(ui.get_where_event(), "impact");
    assert_eq!(ui.get_where_asset(), "currents.xrvfx");
    assert_eq!(ui.get_where_source(), "#1");
    assert_eq!(ui.get_where_camera(), "Harbor");
    assert_eq!(ui.get_fx_total(), 1);
    let first = ui.get_fx_instances()[0].clone();
    assert_eq!(first.title, "Cinders");
    game.command(&first.action)?;
    game.command("filter-emitter")?;
    refresh(&game, &mut ui);
    assert_eq!(ui.get_where_emitter(), "Blade");
    assert_eq!(ui.get_fx_total(), 0);
    game.command("filter-clear")?;
    game.step(Keys::default())?;
    refresh(&game, &mut ui);
    assert_eq!(ui.get_fx_total(), total);
    assert_eq!(pinned, game.capture().unwrap().serial);
    assert!(
        ui.get_fx_instances()
            .iter()
            .any(|row| row.active && row.title == "Cinders")
    );
    game.command("meter-live")?;
    assert!(game.capture().unwrap().serial > pinned);
    game.command("stats")?;
    assert!(game.tape.is_empty());
    Ok(())
}

#[test]
fn contacts_keep_the_same_order_in_recordings_and_each_live_device_profile() -> Result<()> {
    use effects::stage2d::Production;
    use xrack::game::stage2d::{Action, Scene, Skill, SurfaceContact, Take};
    let source = assets::Source::locate()?;
    let scene = Scene::decode(&source.read("bridge.xrstage")?)?;
    for collapse in [true, false] {
        let mut skill = Skill::decode(&source.read("fall.xrskill")?)?;
        if !collapse {
            skill
                .cues
                .retain(|cue| !matches!(cue.action, Action::BreakTile { .. }));
        }
        let script = skill.encode()?;
        let read = |name: &str| {
            if name == "fall.xrskill" {
                Ok(script.clone())
            } else {
                source.read(name)
            }
        };
        let desktop = Production::open(scene.clone(), fx::DeviceTier::Desktop, read)?;
        let mut take = desktop.plan.record()?;
        let mut kinds = [0usize; 2];
        for frame in &take.frames {
            for hit in &frame.contact_events {
                kinds[usize::from(hit.kind == SurfaceContact::WaterEntry)] += 1;
            }
        }
        if collapse {
            assert_eq!(kinds[1], 14);
        } else {
            assert!(
                kinds[0] > 0,
                "intact bridge should catch some fragments: {kinds:?}"
            );
        }
        let bytes = take.encode()?;
        for tier in [fx::DeviceTier::MobileCpu, fx::DeviceTier::MobileCompute] {
            let mut low = Production::open(scene.clone(), tier, read)?;
            let replay = Take::decode(&low.plan, &bytes)?;
            for expected in replay.frames.iter().skip(1) {
                low.advance(1)?;
                assert_eq!(low.frame.tick, expected.tick);
                assert_eq!(
                    low.frame.contact_events, expected.contact_events,
                    "{tier:?} tick {}",
                    expected.tick
                );
                assert_eq!(low.frame.destroyed, expected.destroyed);
                assert_eq!(low.frame.surface, expected.surface);
                assert_eq!(low.frame.sounds, expected.sounds);
            }
        }
        let sample = take
            .frames
            .iter_mut()
            .find(|f| !f.contact_events.is_empty())
            .ok_or("No contact samples")?;
        sample.contact_events[0].piece = 0;
        assert!(take.validate(&desktop.plan).is_err());
    }
    Ok(())
}

#[test]
fn native_rehearsal_window_live_pause_step_bake_and_restart() -> Check {
    let source = assets::Source::locate()?;
    let root = std::path::Path::new(".");
    let scene = xrack::game::stage2d::Scene::decode(&source.read("bridge.xrstage")?)?;
    let mut player =
        effects::stage2d::Production::open(scene, fx::DeviceTier::Desktop, move |key| {
            source.read(key)
        })?;
    player.seek(62)?;
    let host = rehearsal::mount_stage(player, "zh-CN", root, true, true)?;
    let mut d = UiDriver::headless(host.ui, Size::new(1280., 720.));
    assert_eq!(d.component().get_stage_tick(), 62);
    assert!(d.advance_tick());
    let start = d.component().get_stage_tick();
    assert!(start > 62);
    tap(&mut d, [394., 54.])?;
    assert!(d.component().get_stage_paused());
    assert!(d.advance_tick());
    assert_eq!(d.component().get_stage_tick(), start);
    tap(&mut d, [487., 54.])?;
    assert_eq!(d.component().get_stage_tick(), start + 1);
    tap(&mut d, [301., 52.])?;
    assert_eq!(d.component().get_stage_tick(), start);
    tap(&mut d, [600., 54.])?;
    assert!(d.component().get_baked_stage());
    assert_eq!(d.component().get_stage_tick(), start);
    tap(&mut d, [396., 51.])?;
    for _ in 0..35 {
        assert!(d.advance_tick());
    }
    let after = d.component().get_stage_tick();
    assert!(after >= start + 35);
    tap(&mut d, [607., 58.])?;
    assert!(!d.component().get_baked_stage());
    assert_eq!(d.component().get_stage_tick(), after);
    tap(&mut d, [761., 57.])?;
    assert_eq!(d.component().get_stage_tick(), 0);
    assert_eq!(d.component().get_error_text(), "");
    Ok(())
}

#[test]
fn skill_overlay_returns_to_motion_and_delivers_lifecycle_only_on_advance() -> Result<()> {
    use xrack::game::stage2d::{
        Action, Animation, AnimationPhase as Phase, EndMode, Marker, Scene, Skill,
    };
    let assets = assets::Source::locate()?;
    let mut level = Scene::decode(&assets.read("bridge.xrstage")?)?;
    level.casts.truncate(1);
    level.casts[0].start = 0;
    let clip = |tick, clip: &str, end: EndMode, priority| Marker {
        tick,
        action: Action::Animate(Animation {
            clip: clip.into(),
            end,
            priority,
            fade_in_ms: 60,
            fade_out_ms: 80,
            ..Default::default()
        }),
    };
    let mut script = Skill::decode(&assets.read("flare.xrskill")?)?;
    script.cues = vec![
        clip(0, "Strike", EndMode::Auto, 5),
        clip(1, "Watch", EndMode::Auto, 1),
        clip(25, "Run", EndMode::Loop, 1),
        clip(26, "Surge", EndMode::Hold, 7),
        Marker {
            tick: 50,
            action: Action::Resume { fade_ms: 100 },
        },
    ];
    let mut play = effects::stage2d::Production::open(level, fx::DeviceTier::Desktop, |name| {
        if name == "flare.xrskill" {
            script.encode()
        } else {
            assets.read(name)
        }
    })?;
    play.advance(20)?;
    assert!(play.frame.clips.is_empty());
    assert_eq!(
        play.motion_events
            .iter()
            .map(|e| e.phase)
            .collect::<Vec<_>>(),
        [Phase::Start, Phase::BlendOut, Phase::Complete]
    );
    play.advance(29)?;
    assert_eq!(play.frame.clips["Dawn"].animation.clip, "Surge");
    assert_eq!(
        play.motion_events
            .iter()
            .filter(|e| e.phase == Phase::Interrupted)
            .count(),
        1
    );
    play.advance(7)?;
    assert!(play.frame.clips.is_empty());
    assert_eq!(play.motion_events.last().unwrap().phase, Phase::Complete);
    let take = play.plan.record()?;
    take.validate(&play.plan)?;
    play.use_take(Some(std::sync::Arc::new(take)))?;
    play.seek(12)?;
    assert!(play.motion_events.is_empty());
    assert_eq!(play.frame.clips["Dawn"].animation.clip, "Strike");
    play.advance(8)?;
    assert!(play.frame.clips.is_empty());
    assert_eq!(
        play.motion_events
            .iter()
            .filter(|e| e.phase == Phase::Complete)
            .count(),
        1
    );
    Ok(())
}

#[test]
fn a_visible_decoration_cannot_steal_the_ground_contact() -> Result<()> {
    use xrack::game::stage2d::{Plan, Scene};
    let source = assets::Source::locate()?;
    let scene = Scene::decode(&source.read("bridge.xrstage")?)?;
    let mut plan = Plan::prepare(scene, fx::DeviceTier::Desktop, |key| source.read(key))?;
    let world = plan.index.as_mut().unwrap();
    let mut extra = world.layers[0].clone();
    extra.key = 99;
    extra.order = -900;
    extra.name = "Clouds".into();
    world.layers.insert(0, extra);
    let take = plan.record()?;
    let inputs = &take.frames[59].bindings;
    let value = |field: &str| {
        inputs
            .iter()
            .find(|v| v.field == field && !v.fallback)
            .map(|v| v.value)
    };
    assert_eq!(
        value("impact.faceNormal"),
        Some(fx::Datum::Direction([0., -1., 0.]))
    );
    assert_eq!(value("impact.surfaceId"), Some(fx::Datum::Integer(4)));
    Ok(())
}

#[test]
fn every_campaign_profile_keeps_the_same_combat_and_debris_timeline() -> Result<()> {
    let source = assets::Source::locate()?;
    let mut reference = None;
    let mut slots = vec![];
    for tier in fx::DeviceTier::ALL {
        let mut game = Harbor::open(&source, tier)?;
        assert_eq!(game.tier, tier);
        assert_eq!(
            game.stage.borrow().art.effect_light_limit,
            usize::from(game.policy.lights)
        );
        slots.push(game.graph.program(fx::Source(1)).unwrap().count);
        complete(&mut game)?;
        let g = &game.run;
        let outcome = (
            g.total,
            g.defeats,
            g.broken,
            g.score,
            g.hits,
            g.sigils,
            game.inputs,
            game.splash_count,
        );
        assert_eq!(g.total, 1763);
        assert_eq!(outcome, *reference.get_or_insert(outcome));
    }
    assert!(slots[0] > slots[1] && slots[1] > slots[2], "{slots:?}");
    assert!(fx::DeviceTier::parse("invalid").is_err());
    Ok(())
}

#[test]
fn impact_modules_read_each_surface_input_and_change_the_result() -> Result<()> {
    let source = assets::Source::locate()?;
    let (mut graph, _) =
        fx::EffectGraph::link(&source.read("currents.xrvfx")?, |name| source.read(name))?;
    let p = graph.compile(fx::Limits::desktop())?;
    assert!(p.unread_fields("impact").is_empty());
    let emit = |tag, normal, weapon| -> Result<fx::Particle> {
        let attrs = [
            ("surfaceId".into(), fx::Datum::Integer(tag)),
            ("faceNormal".into(), fx::Datum::Direction(normal)),
            ("weapon".into(), fx::Datum::Point(weapon)),
        ]
        .into();
        let mut live = p.instance();
        assert!(live.feed(fx::Event::message(&p, "impact", [192., 92., 0.], &attrs)?));
        for _ in 0..3 {
            live.step();
        }
        live.particles()
            .iter()
            .find(|p| p.alive())
            .copied()
            .ok_or_else(|| "No impact particles".into())
    };
    let up = [0., -1., 0.];
    let from = [100., 92., 0.];
    let wood = emit(4, up, from)?;
    let stone = emit(8, up, from)?;
    let brass = emit(13, up, from)?;
    assert_ne!(wood.color(), stone.color());
    assert_ne!(wood.diameter(), stone.diameter());
    assert_ne!(brass.color(), stone.color());
    assert_ne!(wood.velocity(), emit(4, [1., 0., 0.], from)?.velocity());
    assert_ne!(wood.position(), emit(4, up, [192., -80., 0.])?.position());
    let index = graph
        .emitters
        .iter()
        .position(|e| e.name == "Cinders")
        .unwrap();
    graph.emitters[index].spawn = Default::default();
    assert_eq!(
        graph
            .compile(fx::Limits::desktop())?
            .unread_fields("impact"),
        vec!["faceNormal", "weapon"]
    );
    Ok(())
}

#[test]
fn camera_cuts_cannot_remove_the_floor_beneath_live_debris() -> Result<()> {
    use xrack::game::stage2d::{Action, Plan, Scene, Skill, StageView, Waypoint};
    let source = assets::Source::locate()?;
    let mut scene = Scene::decode(&source.read("bridge.xrstage")?)?;
    scene.casts.retain(|c| c.skill == "fall.xrskill");
    scene.streaming.follow_actors = false;
    scene.streaming.lookahead = 0;
    let mut skill = Skill::decode(&source.read("fall.xrskill")?)?;
    skill
        .cues
        .retain(|m| matches!(m.action, Action::Fracture { .. }));
    let saved = skill.encode()?;
    let read = |name: &str| {
        if name == "fall.xrskill" {
            Ok(saved.clone())
        } else {
            source.read(name)
        }
    };
    let original = Plan::prepare(scene.clone(), fx::DeviceTier::Desktop, read)?.record()?;
    let last = original.frames.last().unwrap();
    assert!(last.contacts > 0 && last.water_entries == 0);
    let across = [7710., 360.];
    scene.camera_path = vec![
        Waypoint {
            tick: 59,
            at: scene.camera,
        },
        Waypoint {
            tick: 60,
            at: across,
        },
        Waypoint {
            tick: 158,
            at: across,
        },
        Waypoint {
            tick: 159,
            at: scene.camera,
        },
    ];
    for scout in [false, true] {
        if scout {
            scene.streaming.views.push(StageView {
                name: "Pier".into(),
                center: scene.camera,
                size: scene.view,
                ..Default::default()
            });
        }
        let plan = Plan::prepare(scene.clone(), fx::DeviceTier::Desktop, read)?;
        let take = plan.record()?;
        assert_eq!(take.frames[109].camera, across);
        for (a, b) in original.frames.iter().zip(&take.frames) {
            assert_eq!(
                a.contact_events, b.contact_events,
                "tick {} scout {scout}",
                a.tick
            );
            assert_eq!(a.water_entries, b.water_entries);
            assert_eq!(a.surface, b.surface);
            assert_eq!(a.fragments.len(), b.fragments.len());
            for (one, two) in a.fragments.iter().zip(&b.fragments) {
                assert_eq!(one.draw.transform, two.draw.transform);
            }
        }
    }
    scene.camera = across;
    scene.camera_path.clear();
    scene.streaming.views.clear();
    let unseen = Plan::prepare(scene, fx::DeviceTier::MobileCpu, read)?;
    assert_eq!(unseen.map.as_ref().unwrap().regions().count(), 0);
    let pages = unseen.playback_pages()?;
    assert!(pages.iter().any(|p| p.ends_with(".xrchunk")));
    let offscreen = unseen.record()?;
    let end = offscreen.frames.last().unwrap();
    assert_eq!((end.contacts, end.water_entries), (last.contacts, 0));
    Ok(())
}

#[test]
fn rig_markers_follow_joint_ownership_and_only_fire_on_forward_steps() -> Result<()> {
    use xrack::game::stage2d::{Action, Animation, EndMode, Marker, Scene, Skill};
    let source = assets::Source::locate()?;
    let mut scene = Scene::decode(&source.read("bridge.xrstage")?)?;
    scene.actors.retain(|v| v.id == "Dawn");
    scene.casts.truncate(1);
    scene.casts[0].start = 0;
    scene.duration = 70;
    let mut skill = Skill::decode(&source.read("flare.xrskill")?)?;
    for controlled in [false, true] {
        if controlled {
            let mut control = art::MotionInputs::default();
            control.changes.insert(0, [("speed".into(), 1.)].into());
            scene.actors[0].controller = Some(control);
        }
        for (key, end, root, steps, names) in [
            (
                "Strike",
                EndMode::Auto,
                Some("swordArm"),
                20,
                vec!["blade", "land", "crescent", "arc", "land"],
            ),
            (
                "Strike",
                EndMode::Auto,
                None,
                20,
                vec!["blade", "crescent", "arc"],
            ),
            (
                "Surge",
                EndMode::Loop,
                None,
                24,
                vec!["flash", "flash", "flash"],
            ),
            ("Run", EndMode::Hold, None, 66, vec!["land", "land"]),
        ] {
            skill.cues = vec![Marker {
                tick: 0,
                action: Action::Animate(Animation {
                    clip: key.into(),
                    root: root.map(String::from),
                    end,
                    ..Default::default()
                }),
            }];
            let mut play = effects::stage2d::Production::open(
                scene.clone(),
                fx::DeviceTier::Desktop,
                |name| {
                    if name == "flare.xrskill" {
                        skill.encode()
                    } else {
                        source.read(name)
                    }
                },
            )?;
            assert!(play.motion_cues.is_empty());
            play.advance(steps)?;
            let events = play.motion_cues.clone();
            assert_eq!(
                events
                    .iter()
                    .map(|e| e.marker.cue.name.as_str())
                    .collect::<Vec<_>>(),
                names,
                "{key} / {root:?} / controlled {controlled}"
            );
            if root.is_some() {
                assert_eq!(
                    events.iter().map(|e| e.cast).collect::<Vec<_>>(),
                    [Some(0), None, Some(0), Some(0), None]
                );
            }
            let mut take = play.plan.record()?;
            take.validate(&play.plan)?;
            let index = events[0].tick as usize;
            take.frames[index].motion_cues[0].marker.cue.name.push('!');
            assert!(take.validate(&play.plan).is_err());
            take.frames[index].motion_cues[0].marker.cue.name.pop();
            play.use_take(Some(std::sync::Arc::new(take)))?;
            play.seek(0)?;
            play.seek(steps)?;
            assert!(play.motion_cues.is_empty());
            play.seek(0)?;
            let mut stepped = vec![];
            for _ in 0..steps {
                play.advance(1)?;
                stepped.extend(play.motion_cues.clone());
                play.advance(0)?;
                assert!(play.motion_cues.is_empty());
            }
            assert_eq!(stepped, events);
        }
    }
    Ok(())
}

#[test]
fn layered_combo_sections_branch_at_fixed_ticks_and_preserve_final_markers() -> Result<()> {
    use xrack::game::stage2d::{
        Action, AnimationPhase as Phase, Branch, Marker, Montage, Scene, Section, Skill,
    };
    let source = assets::Source::locate()?;
    let mut scene = Scene::decode(&source.read("bridge.xrstage")?)?;
    scene.actors.retain(|a| a.id == "Dawn");
    scene.casts.truncate(1);
    scene.casts[0].start = 0;
    scene.duration = 54;
    let mut skill = Skill::decode(&source.read("flare.xrskill")?)?;
    let combo = Montage {
        slot: "weapon".into(),
        entry: "wind".into(),
        priority: 2,
        sections: [
            (
                "wind".into(),
                Section {
                    clip: "Strike".into(),
                    ticks: 18,
                    lock_ticks: 10,
                    root: Some("swordArm".into()),
                    branches: vec![Branch {
                        gate: art::Gate::Above("chain".into(), 0.5),
                        to: "surge".into(),
                    }],
                    fade_out: 4,
                    ..Default::default()
                },
            ),
            (
                "surge".into(),
                Section {
                    clip: "Surge".into(),
                    ticks: 20,
                    speed: 1.5,
                    looping: true,
                    fade_in: 4,
                    fade_out: 3,
                    ..Default::default()
                },
            ),
        ]
        .into(),
    };
    let mut second = combo.clone();
    second.slot = "breath".into();
    second.sections.get_mut("wind").unwrap().mode = art::MixMode::Additive;
    second.sections.get_mut("wind").unwrap().clip = "Watch".into();
    second.sections.get_mut("wind").unwrap().branches.clear();
    skill.cues = vec![
        Marker {
            tick: 0,
            action: Action::Montage(combo.clone()),
        },
        Marker {
            tick: 0,
            action: Action::Montage(second),
        },
        Marker {
            tick: 3,
            action: Action::Montage(combo),
        },
        Marker {
            tick: 9,
            action: Action::StopSlot {
                slot: "breath".into(),
                fade_ticks: 3,
            },
        },
    ];
    for chain in [true, false] {
        let mut controls = art::MotionInputs::default();
        controls.changes.insert(0, [("speed".into(), 1.)].into());
        if chain {
            controls.changes.insert(18, [("chain".into(), 1.)].into());
        }
        scene.actors[0].controller = Some(controls);
        let mut play =
            effects::stage2d::Production::open(scene.clone(), fx::DeviceTier::Desktop, |name| {
                if name == "flare.xrskill" {
                    skill.encode()
                } else {
                    source.read(name)
                }
            })?;
        play.advance(6)?;
        assert_eq!(play.frame.montages["Dawn"].len(), 2);
        assert!(
            !play
                .motion_events
                .iter()
                .any(|v| v.phase == Phase::Interrupted)
        );
        let mut cues = play.motion_cues.clone();
        play.advance(12)?;
        cues.extend(play.motion_cues.clone());
        assert!(!play.frame.montages["Dawn"].contains_key("breath"));
        let slot = &play.frame.montages["Dawn"]["weapon"];
        assert_eq!(
            slot.active.as_ref().map(|v| v.name.as_str()),
            chain.then_some("surge")
        );
        assert_eq!(slot.layers(), if chain { 2 } else { 1 });
        play.advance(30)?;
        cues.extend(play.motion_cues.clone());
        assert!(play.frame.montages.is_empty());
        assert!(
            cues.iter()
                .any(|c| c.slot.as_deref() == Some("weapon") && c.marker.cue.name == "blade")
        );
        assert_eq!(
            cues.iter().any(|c| c.section.as_deref() == Some("surge")),
            chain
        );
        let mut take = play.plan.record()?;
        take.validate(&play.plan)?;
        let slot = &mut take.frames[4]
            .montages
            .get_mut("Dawn")
            .unwrap()
            .get_mut("weapon")
            .unwrap()
            .active
            .as_mut()
            .unwrap()
            .section;
        slot.ticks += 1;
        assert!(take.validate(&play.plan).is_err());
        let clean = play.plan.record()?;
        play.use_take(Some(std::sync::Arc::new(clean)))?;
        play.seek(0)?;
        let mut repeated = vec![];
        for _ in 0..48 {
            play.advance(1)?;
            repeated.extend(play.motion_cues.clone());
        }
        assert_eq!(repeated, cues);
        play.seek(18)?;
        assert!(play.motion_events.is_empty() && play.motion_cues.is_empty());
    }
    Ok(())
}

#[test]
fn authored_prism_streams_tint_and_size_and_can_instantiate_a_linked_recipe() -> Check {
    use runfiles::{Runfiles, rlocation};
    let files = Runfiles::create()?;
    let graph =
        std::fs::read(rlocation!(files, env!("XRACK_PRISM")).ok_or("Missing Prism example")?)?;
    let module =
        std::fs::read(rlocation!(files, env!("XRACK_WAVEBANK")).ok_or("Missing Wavebank module")?)?;
    let (g, lib) = fx::EffectGraph::link(&graph, |key| {
        if key == "Wavebank.xrvfxlib" {
            Ok(module.clone())
        } else {
            Err(format!("Unknown library {key}"))
        }
    })?;
    assert_eq!(lib.recipes.len(), 3);
    assert_eq!(lib.recipes["Workshop/Iris"].build()?.emitters.len(), 8);
    let compiled = g.compile(fx::Limits::desktop())?;
    let mut live = compiled.instance();
    live.step();
    live.pull("Dye", &mut |request: fx::DataRequest<'_>| {
        assert_eq!(request.tick, 1);
        assert_eq!(request.size, [2, 2, 2]);
        Ok((0, vec![fx::Datum::Color([0.5, 0., 0., 1.]); 8]))
    })?;
    live.step();
    let p = &live.particles()[0];
    assert!(p.data[fx::COLOR][0] > 0.1);
    assert_eq!(p.data[fx::COLOR][1], 0.);
    assert_eq!(p.data[fx::STYLE][0], p.data[fx::COLOR][3] * 10.);
    Ok(())
}
