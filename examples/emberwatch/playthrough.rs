use ember_ui::Emberwatch;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
fn game() -> Result<(Emberwatch, Instance)> {
    let preview = xrack_compiler::prepare_preview_with_ui_modules(
        include_str!("game.xr"),
        "examples/emberwatch/game.xr",
        Default::default(),
        Some(std::path::Path::new("crates/xrack/ui")),
    )?;
    let live = Program::from_module_with_file_resources(
        &preview.module,
        "examples/emberwatch/game.xr",
        None,
    )?
    .0
    .create("Emberwatch")?;
    let mut a = Emberwatch::new();
    a.set_realtime(false);
    live.set("realtime", Value::Bool(false))?;
    Ok((a, live))
}
fn check(a: &Emberwatch, b: &Instance) -> Result {
    for (name, n) in [
        ("phase", a.get_phase()),
        ("life", a.get_life()),
        ("wave", a.get_wave()),
        ("coins", a.get_coins()),
        ("shards", a.get_shards()),
        ("tonics", a.get_tonics()),
        ("foe", a.get_foe()),
        ("ticks", a.get_ticks()),
        ("hero-x", a.get_hero_x()),
        ("pz", a.get_pz()),
        ("ex", a.get_ex()),
        ("ez", a.get_ez()),
        ("chain", a.get_chain()),
        ("ward", a.get_ward()),
        ("roll", a.get_roll()),
        ("windup", a.get_windup()),
        ("hit-frames", a.get_hit_frames()),
        ("dealt", a.get_dealt()),
        ("incoming", a.get_incoming()),
        ("evaded", a.get_evaded()),
    ] {
        assert_eq!(
            b.get(name)?,
            Value::Int(n),
            "{name} at {} in wave {}",
            a.get_ticks(),
            a.get_wave()
        );
    }
    assert_eq!(b.get("hero-clip")?, Value::String(a.get_hero_clip()));
    assert_eq!(b.get("enemy-clip")?, Value::String(a.get_enemy_clip()));
    assert_eq!(b.get("hero-time")?, Value::Float(a.get_hero_time()));
    assert_eq!(b.get("equipped")?, Value::Bool(a.get_equipped()));
    assert_eq!(b.take_error(), None);
    Ok(())
}
fn step(a: &mut Emberwatch, b: &Instance, x: i64, z: i64, action: i64) -> Result {
    a.invoke_advance(x, z, action);
    b.invoke(
        "advance",
        &[Value::Int(x), Value::Int(z), Value::Int(action)],
    )?;
    check(a, b)
}
#[test]
fn two_patrols_upgrade_cold_restore_and_boss() -> Result {
    let (mut a, mut b) = game()?;
    for wave in 1..=3 {
        a.invoke_enter();
        b.invoke("enter", &[])?;
        check(&a, &b)?;
        assert_eq!(a.get_wave(), wave);
        for _ in 0..360 {
            if a.get_phase() != 1 {
                break;
            }
            let dx = a.get_ex() - a.get_hero_x();
            let dz = a.get_ez() - a.get_pz();
            let range = dx.abs() + dz.abs();
            let action = if range > 16 {
                0
            } else if a.get_focus() == 0 {
                3
            } else {
                1
            };
            step(
                &mut a,
                &b,
                if range > 9 { dx.signum() } else { 0 },
                if range > 9 { dz.signum() } else { 0 },
                action,
            )?;
        }
        assert_eq!(a.get_foe(), 0);
        if wave == 1 {
            a.invoke_forge();
            b.invoke("forge", &[])?;
            assert!(a.get_equipped());
            assert_eq!(a.get_coins(), 0);
        }
        if wave == 2 {
            assert!(a.invoke_save());
            assert_eq!(b.invoke("save", &[])?, Some(Value::Bool(true)));
            let saved = a.get_checkpoint();
            assert_eq!(b.get("checkpoint")?, Value::IntList(saved.clone()));
            (a, b) = game()?;
            a.set_checkpoint(saved.clone());
            b.set("checkpoint", Value::IntList(saved))?;
            assert!(a.invoke_resume());
            assert_eq!(b.invoke("resume", &[])?, Some(Value::Bool(true)));
            check(&a, &b)?;
            assert!(a.get_equipped());
        }
    }
    assert_eq!((a.get_shards(), a.get_phase(), a.get_coins()), (2, 3, 16));
    assert_eq!((a.get_arc(), a.get_chain(), a.get_ward()), (0, 0, 0));
    Ok(())
}
#[test]
fn dodge_pause_and_corrupt_save_do_not_mutate_the_wrong_session() -> Result {
    let (mut a, b) = game()?;
    a.invoke_enter();
    b.invoke("enter", &[])?;
    step(&mut a, &b, 1, 0, 2)?;
    assert_eq!(a.get_hero_x(), 3);
    a.invoke_toggle_pause();
    b.invoke("toggle-pause", &[])?;
    step(&mut a, &b, 1, 1, 1)?;
    assert_eq!(a.get_ticks(), 1);
    for bad in [
        vec![],
        vec![1, 2, 20, 99, 1, 1, 0],
        vec![1, 1, 8, 90, 0, 1, 0],
        vec![1, 1, 8, 90, 0, 0, 2],
    ] {
        a.set_checkpoint(bad.clone());
        b.set("checkpoint", Value::IntList(bad))?;
        assert!(!a.invoke_resume());
        assert_eq!(b.invoke("resume", &[])?, Some(Value::Bool(false)));
        check(&a, &b)?;
    }
    a.invoke_toggle_pause();
    b.invoke("toggle-pause", &[])?;
    for _ in 0..590 {
        step(&mut a, &b, 0, 0, 0)?;
        if a.get_phase() == 4 {
            break;
        }
    }
    assert_eq!(a.get_phase(), 4);
    Ok(())
}

mod simulation;
#[test]
fn automatic_matches_replay_and_find_first_divergence() -> Result {
    let mut run = simulation::simulate(1, true, true)?;
    simulation::replay(&run)?;
    assert_eq!(run.last().unwrap().1[0], 3);
    run[3].1[4] += 1;
    assert!(
        simulation::replay(&run)
            .unwrap_err()
            .to_string()
            .contains("command 4")
    );
    assert!(simulation::run(&["--unknown".into()]).is_err());
    Ok(())
}

#[test]
fn pack_preserves_potions_and_equipment_across_cold_start() -> Result {
    let (mut a, b) = game()?;
    let data = vec![1, 1, 0, 65, 1, 1, 1];
    a.set_checkpoint(data.clone());
    b.set("checkpoint", Value::IntList(data))?;
    a.invoke_resume();
    a.invoke_enter();
    a.invoke_toggle_pause();
    a.invoke_drink();
    a.invoke_drink();
    a.invoke_forge();
    for call in ["resume", "enter", "toggle-pause", "drink", "drink", "forge"] {
        b.invoke(call, &[])?;
    }
    check(&a, &b)?;
    assert_eq!(
        (a.get_life(), a.get_tonics(), a.get_equipped()),
        (90, 0, false)
    );
    Ok(())
}

#[test]
fn animation_tracks_combat_and_freezes_with_the_bag() -> Result {
    let (mut a, b) = game()?;
    a.invoke_enter();
    b.invoke("enter", &[])?;
    assert_eq!(a.get_hero_clip(), "Watch");
    step(&mut a, &b, 0, -1, 0)?;
    assert_eq!(a.get_hero_clip(), "Stride");
    step(&mut a, &b, 0, 0, 1)?;
    assert_eq!(a.get_hit_frames(), 0, "misses cannot trigger hit feedback");
    assert_eq!(a.get_hero_clip(), "Cut");
    for _ in 0..64 {
        if a.get_windup() > 0 {
            break;
        }
        step(&mut a, &b, 0, 0, 0)?;
    }
    assert_eq!(a.get_enemy_clip(), "Threat");
    step(&mut a, &b, 0, 0, 3)?;
    assert_eq!(a.get_hero_clip(), "Channel");
    step(&mut a, &b, 0, 0, 1)?;
    assert_eq!(a.get_enemy_clip(), "Flinch");
    assert_eq!(a.get_dealt(), 9);
    let frozen = (a.get_ticks(), a.get_hit_frames(), a.get_hero_time());
    a.invoke_toggle_pause();
    b.invoke("toggle-pause", &[])?;
    step(&mut a, &b, 1, 0, 2)?;
    assert_eq!(
        (a.get_ticks(), a.get_hit_frames(), a.get_hero_time()),
        frozen
    );
    a.invoke_toggle_pause();
    b.invoke("toggle-pause", &[])?;
    while a.get_windup() > 1 {
        step(&mut a, &b, 0, 0, 0)?;
    }
    step(&mut a, &b, 0, -1, 2)?;
    assert_eq!(a.get_hero_clip(), "Tumble");
    assert!(a.get_evaded() > 0);
    assert_eq!(a.get_life(), 100);
    Ok(())
}

#[test]
fn touch_targets_fit_and_rotate_in_a_single_live_session() -> Result {
    use xrack_runtime::Component;
    use xrack_testing::{Size, UiDriver};
    fn fit<C: Component>(driver: &UiDriver<C>, width: f32, height: f32, ids: &[&str]) {
        for (i, &id) in ids.iter().enumerate() {
            let b = driver.bounds(id);
            assert!(
                b.width >= 44.
                    && b.height >= 44.
                    && b.x >= 0.
                    && b.y >= 0.
                    && b.x + b.width <= width + 0.1
                    && b.y + b.height <= height + 0.1,
                "{id} at {width}×{height}: {b:?}"
            );
            for other in &ids[..i] {
                let c = driver.bounds(other);
                assert!(
                    b.x + b.width <= c.x + 0.1
                        || c.x + c.width <= b.x + 0.1
                        || b.y + b.height <= c.y + 0.1
                        || c.y + c.height <= b.y + 0.1,
                    "{id} overlaps {other} at {width}×{height}"
                );
            }
        }
    }
    fn drive<C: Component>(component: C) {
        let mut ui = UiDriver::headless(component, Size::new(320., 480.));
        fit(&ui, 320., 480., &["primary", "load-button", "pause-button"]);
        ui.click("primary");
        for (w, h) in [
            (320., 480.),
            (390., 844.),
            (844., 390.),
            (568., 320.),
            (920., 590.),
        ] {
            ui.resize(Size::new(w, h));
            fit(
                &ui,
                w,
                h,
                &[
                    "load-button",
                    "pause-button",
                    "stick",
                    "attack",
                    "dodge",
                    "flare",
                ],
            );
            ui.click("pause-button");
            fit(
                &ui,
                w,
                h,
                &["load-button", "pause-button", "switch-weapon", "drink"],
            );
            ui.click("pause-button");
        }
    }
    let (a, b) = game()?;
    drive(a);
    drive(b);
    let (mut a, b) = game()?;
    let saved = vec![1, 1, 0, 60, 1, 1, 1];
    a.set_checkpoint(saved.clone());
    b.set("checkpoint", Value::IntList(saved))?;
    assert!(a.invoke_resume());
    b.invoke("resume", &[])?;
    fn camp<C: Component>(page: C) {
        let mut ui = UiDriver::headless(page, Size::new(320., 480.));
        for (w, h) in [(320., 480.), (390., 844.), (844., 390.)] {
            ui.resize(Size::new(w, h));
            fit(
                &ui,
                w,
                h,
                &["primary", "forge-button", "heal-button", "save-button"],
            );
        }
    }
    camp(a);
    camp(b);
    Ok(())
}

mod saves;

#[test]
fn native_checkpoint_survives_relaunch_and_ignores_malformed_files() -> Result {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("profile").join("checkpoint.json");
    let mut ui = Emberwatch::new();
    saves::connect(&mut ui, path.clone());
    ui.set_checkpoint(vec![1, 1, 0, 72, 1, 1, 1]);
    assert!(ui.invoke_resume());
    ui.invoke_forge();
    assert!(ui.invoke_save());
    drop(ui);
    let mut resumed = Emberwatch::new();
    saves::connect(&mut resumed, path.clone());
    assert!(resumed.invoke_resume());
    assert!(!resumed.get_equipped());
    assert_eq!(resumed.get_life(), 72);
    assert_eq!(resumed.get_tonics(), 1);
    for corrupt in [b"[]".to_vec(), b"{".to_vec(), vec![b'0'; 1025]] {
        std::fs::write(&path, &corrupt)?;
        let mut app = Emberwatch::new();
        saves::connect(&mut app, path.clone());
        assert!(!app.invoke_resume());
        assert_eq!(std::fs::read(&path)?, corrupt);
    }
    Ok(())
}

#[test]
fn kit_edit_changes_the_actual_boss_and_checks_links_before_play() -> Result {
    const ENTRY: &str = "examples/emberwatch/game.xr";
    const KIT: &str = "examples/emberwatch/kit.json";
    let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(KIT)?)?;
    let build = |json: &serde_json::Value| {
        xrack_compiler::prepare_preview_with_ui_modules(
            include_str!("game.xr"),
            ENTRY,
            [(std::path::PathBuf::from(KIT), json.to_string())].into(),
            Some(std::path::Path::new("crates/xrack/ui")),
        )
    };
    let initial = build(&config)?;
    config["resources"]["warden"]["health"] = 120.into();
    config["resources"]["cleave"]["damage"] = 27.into();
    let changed = build(&config)?;
    assert_ne!(initial.module.to_mlir(), changed.module.to_mlir());
    let live = Program::from_module_with_file_resources(&changed.module, ENTRY, None)?
        .0
        .create("Emberwatch")?;
    live.set("realtime", Value::Bool(false))?;
    live.set("checkpoint", Value::IntList(vec![1, 2, 8, 75, 1, 1, 2]))?;
    assert_eq!(live.invoke("resume", &[])?, Some(Value::Bool(true)));
    live.invoke("enter", &[])?;
    assert_eq!(live.get("foe")?, Value::Int(120));
    for _ in 0..70 {
        live.invoke("advance", &[Value::Int(0), Value::Int(0), Value::Int(0)])?;
        if live.get("life")? != Value::Int(75) {
            break;
        }
    }
    assert_eq!(live.get("life")?, Value::Int(48));
    config["resources"]["warden"]["ability"] = "sigil".into();
    assert!(build(&config).is_err());
    Ok(())
}

#[test]
fn health_commit_precedes_damage_and_defeat_on_both_paths() -> Result {
    use std::{cell::RefCell, rc::Rc};
    let (mut native, live) = game()?;
    let left = Rc::new(RefCell::new(Vec::<String>::new()));
    let right = Rc::new(RefCell::new(Vec::<String>::new()));
    let log = left.clone();
    let _one = native
        .damaged()
        .connect(move |report| log.borrow_mut().push(format!("hit:{}", report.health_lost)));
    let log = left.clone();
    let _two = native
        .defeated()
        .connect(move |source| log.borrow_mut().push(format!("end:{source}")));
    let log = right.clone();
    let _three = live.connect("damaged", move |args| {
        let [Value::Record(report)] = args else {
            panic!("missing report")
        };
        if let Some(Value::Int(loss)) = report.field("health-lost") {
            log.borrow_mut().push(format!("hit:{loss}"))
        }
    })?;
    let log = right.clone();
    let _four = live.connect("defeated", move |args| {
        if let [Value::String(source)] = args {
            log.borrow_mut().push(format!("end:{source}"))
        }
    })?;
    native.invoke_enter();
    live.invoke("enter", &[])?;
    for _ in 0..180 {
        step(&mut native, &live, 0, 0, 1)?;
        if native.get_phase() != 1 {
            break;
        }
    }
    assert_eq!(native.get_phase(), 2);
    let recorded = left.borrow().clone();
    assert_eq!(*right.borrow(), recorded);
    assert_eq!(recorded.last().map(String::as_str), Some("end:hero"));
    assert!(recorded[recorded.len() - 2].starts_with("hit:"));
    step(&mut native, &live, 0, 0, 1)?;
    assert_eq!(*left.borrow(), recorded);
    assert_eq!(*right.borrow(), recorded);
    Ok(())
}
