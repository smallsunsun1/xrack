use super::*;
use xrack_runtime::{Component, EventResult, KeyEvent, Value};
use xrack_testing::{ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

#[test]
fn full_playthrough_and_rerun_use_the_same_external_assets() -> Result<()> {
    let mut g = Garden::load()?;
    assert_eq!(g.game.total, 6);
    g.paint()?;
    let frame = || {
        let window = g.viewport.borrow();
        let rig = window.art.skins.values().next().unwrap();
        assert_eq!(rig.rig.motion.active.as_deref(), Some("Swim"));
        rig.pose.clone()
    };
    let first = frame();
    g.step([0.; 2])?;
    g.paint()?;
    assert_ne!(
        g.viewport.borrow().art.skins.values().next().unwrap().pose,
        first
    );
    g.command("reset")?;
    assert!(!g.game.aim([f32::NAN, 50.]));
    assert!(g.step([f32::INFINITY, 0.]).is_err());
    complete(&mut g)?;
    assert_eq!(g.current.target(), g.game.steps);
    let n = g.game.steps;
    assert!(g.game.outfit);
    assert!(g.game.won);
    assert_eq!(g.game.remaining.len(), 0);
    g.command("reset")?;
    assert!(g.game.outfit);
    assert_eq!(g.current.target(), 0);
    assert_eq!(g.game.remaining.len(), 6);
    assert_eq!(g.game.crates, 0);
    g.command("light")?;
    complete(&mut g)?;
    assert!(g.game.won && g.game.indirect);
    assert_eq!(n, g.game.steps);
    assert!(g.viewport.borrow().art.indirect.is_some());
    Ok(())
}

#[test]
fn crate_uses_swept_collision_before_it_spawns_rigid_shards() -> Result<()> {
    let mut g = Garden::load()?;
    for _ in 0..30 {
        g.step([1., 0.])?;
    }
    assert_eq!(g.game.crates, 0);
    assert!(g.game.at[0] > 53. && g.game.at[0] < 90.);
    g.command("surge")?;
    g.step([1., 0.])?;
    assert_eq!(g.game.crates, 1);
    g.paint()?;
    let has_shards = || {
        g.viewport
            .borrow()
            .art
            .draws
            .iter()
            .any(|p| p.id >= 100_000)
    };
    assert!(has_shards());
    for _ in 0..60 {
        g.step([0., 0.])?;
    }
    g.paint()?;
    assert!(
        !g.viewport
            .borrow()
            .art
            .draws
            .iter()
            .any(|p| p.id >= 100_000)
    );
    g.command("reset")?;
    go(&mut g, [112., 154.])?;
    for _ in 0..20 {
        g.step([0., 0.])?;
    }
    assert!(course::distance(g.game.at, [112., 154.]) < 4.);
    Ok(())
}

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn route<C: Component>(mut d: UiDriver<C>) -> TestResult {
    assert!(d.focused().is_some());
    for (name, down) in [("d", true), ("Space", true), ("Space", false)] {
        let event = KeyEvent {
            key: name.into(),
            ..Default::default()
        };
        assert_eq!(d.dispatch_focus_key(&event, down), EventResult::Accept);
    }
    assert!(d.advance_tick());
    for button in ["outfit", "restart", "light"] {
        d.click(button);
        assert!(d.focused().is_some());
    }
    for (name, down) in [("d", false), ("ArrowUp", true)] {
        let event = KeyEvent {
            key: name.into(),
            ..Default::default()
        };
        assert_eq!(d.dispatch_focus_key(&event, down), EventResult::Accept);
    }
    assert!(d.advance_tick());
    d.resize(Size::new(560., 335.));
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        d.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: 12,
            phase,
            at: [280., 156.],
            button: Default::default(),
        })?;
    }
    Ok(())
}

#[test]
fn gestures_and_keyboard_are_identical_in_aot_and_interpreter() -> TestResult {
    let path = "examples/beacon-relay/reef/reef.xr";
    let mut prepared =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(path)?, path, Default::default())?;
    let catalog = prepared.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        path,
        catalog,
    )?;
    let live = program.create("Breakwater")?;
    let compiled = Breakwater::new();
    let size = Size::new(1120., 670.);
    let one = Rc::new(RefCell::new(vec![]));
    let two = Rc::new(RefCell::new(vec![]));
    let log = one.clone();
    let _ga = compiled
        .action()
        .connect(move |op| log.borrow_mut().push(op.clone()));
    let log = one.clone();
    let _gs = compiled
        .step()
        .connect(move |(x, y)| log.borrow_mut().push(format!("step {x:.1} {y:.1}")));
    let log = one.clone();
    let _gt = compiled
        .target()
        .connect(move |(x, y)| log.borrow_mut().push(format!("aim {x:.1} {y:.1}")));
    let log = two.clone();
    let _la = live.connect("action", move |args| {
        if let [Value::String(s)] = args {
            log.borrow_mut().push(s.clone());
        }
    })?;
    let on_pair = |name: &'static str| {
        let log = two.clone();
        move |args: &[Value]| {
            if let [Value::Float(x), Value::Float(y)] = args {
                log.borrow_mut().push(format!("{name} {x:.1} {y:.1}"));
            }
        }
    };
    let _ls = live.connect("step", on_pair("step"))?;
    let _lt = live.connect("target", on_pair("aim"))?;
    route(UiDriver::headless(compiled, size))?;
    route(UiDriver::headless(live.clone(), size))?;
    assert_eq!(live.take_error(), None);
    assert_eq!(*one.borrow(), *two.borrow());
    assert_eq!(
        *one.borrow(),
        [
            "surge",
            "step 1.0 0.0",
            "outfit",
            "reset",
            "light",
            "step 0.0 -1.0",
            "aim 400.0 154.0"
        ]
    );
    Ok(())
}

#[test]
fn live_window_accepts_touch_motion_and_resets_the_playhead() -> TestResult {
    let host = mount(Garden::load()?, Some("zh-CN"), true)?;
    let mut driver = UiDriver::headless(host.ui, Size::new(1120., 670.));
    driver.click("light");
    assert!(driver.component().get_indirect());
    driver.click("surge");
    assert!(driver.advance_tick());
    assert!(driver.component().get_charge() < 0.1);
    driver.click("restart");
    assert_eq!(driver.component().get_charge(), 1.);
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        driver.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: 7,
            phase,
            at: [248., 211.],
            button: Default::default(),
        })?;
    }
    for _ in 0..75 {
        assert!(driver.advance_tick());
    }
    assert_eq!(driver.component().get_error_text(), "");
    assert!(driver.component().get_score() > 0);
    driver.click("restart");
    assert_eq!(driver.component().get_score(), 0);
    assert_eq!(driver.component().get_seconds(), 0.);
    assert!(driver.component().get_indirect());
    Ok(())
}

#[test]
fn authored_lamps_and_bake_survive_loading_and_broken_terrain_drops_the_bake() -> Result<()> {
    let mut g = Garden::load()?;
    g.paint()?;
    assert_eq!(g.game.index.lights.lamps.len(), 14);
    {
        let stage = g.viewport.borrow();
        let field = stage.art.baked.as_ref().unwrap();
        assert_eq!(field.size, [100, 39]);
        assert!(field.indirect.iter().any(|p| p[1] > 0.01));
        assert_eq!(stage.art.lighting.lights.len(), 14 + 2 + g.game.total);
    }
    g.command("light")?;
    g.paint()?;
    assert!(g.viewport.borrow().art.indirect.is_some());
    assert!(g.viewport.borrow().art.baked.is_none());
    g.command("light")?;
    assert!(g.viewport.borrow().art.baked.is_some());
    go(&mut g, [112., 154.])?;
    assert!(g.viewport.borrow().art.baked.is_none());
    g.command("reset")?;
    assert!(g.viewport.borrow().art.baked.is_some());
    Ok(())
}

#[test]
fn completed_window_shows_the_result_and_replay_starts_a_clean_round() -> TestResult {
    fn has_label(node: &xrack_runtime::Node, term: &str) -> bool {
        node.text("text").is_some_and(|label| label.contains(term))
            || node.children.iter().any(|child| has_label(child, term))
    }
    let mut game = Garden::load()?;
    complete(&mut game)?;
    let host = mount(game, Some("zh-CN"), false)?;
    let mut ui = UiDriver::headless(host.ui, Size::new(1120., 670.));
    assert!(ui.component().get_won());
    assert!(has_label(ui.scene(), "已通关"));
    assert!(!has_label(ui.scene(), "游向右侧"));
    ui.click("replay");
    assert!(!ui.component().get_won());
    assert_eq!(ui.component().get_score(), 0);
    assert_eq!(ui.component().get_seconds(), 0.);
    assert!(has_label(ui.scene(), "前往东面"));
    Ok(())
}

#[test]
fn cooked_regions_reject_valid_json_with_the_wrong_identity_without_partial_commits() -> Result<()>
{
    let game = Garden::load()?;
    let index = &game.game.index;
    let mut map = index.world()?;
    let (first, path) = index.chunks.first().unwrap();
    // Re-encoding under the old name with trailing whitespace is valid
    // JSON but has a different content address.
    let mut data = game.game.world.encode_chunk(*first)?;
    data.push(b' ');
    let mut ordinary = std::collections::BTreeMap::from([(*first, data.clone())]);
    map.stream([*first], &mut ordinary)?;
    assert_eq!(map.regions().count(), 1);
    let mut checked = index.world()?;
    let mut store = index.mount(|name| {
        if name == path {
            return Ok(data.clone());
        }
        Err("Unexpected region".into())
    })?;
    let error = checked.stream([*first], &mut store).unwrap_err();
    assert!(error.contains("checksum"));
    assert_eq!(checked.regions().count(), 0);
    assert!(
        index
            .atlas_bytes(|_| Ok(b"{}".to_vec()))
            .unwrap_err()
            .contains("checksum")
    );
    let mut invalid = vec![];
    let key = &game.game.index.light_map;
    assert!(key.is_some());
    let mut loaded = assets::Assets::load()?;
    let map = loaded.art.baked.take().unwrap();
    invalid.extend(map.encode(index.light_key()?)?);
    invalid[36] ^= 1;
    assert!(art::LightMap::decode(&invalid, index.light_key()?).is_ok());
    let error = index.load_light_map(|_| Ok(invalid.clone())).unwrap_err();
    assert!(error.contains("checksum"));
    Ok(())
}
