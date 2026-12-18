use ironwood_ui::Ironwood;
use xrack_interpreter::Program;
use xrack_runtime::{Component, KeyEvent, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

fn gesture<C: Component>(
    driver: &mut UiDriver<C>,
    button: ContactButton,
    start: [f32; 2],
    end: [f32; 2],
) -> Result<(), String> {
    for (phase, at) in [
        (ContactPhase::Down, start),
        (ContactPhase::Move, end),
        (ContactPhase::Up, end),
    ] {
        driver.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button,
            phase,
            at,
        })?;
    }
    Ok(())
}

// Guard the shape of the generated crate instead of timing a shared CI worker.
// This fixture has thousands of channels. They must not turn into individual
// fallible calls or be duplicated as escaped literals in Rust source.
#[test]
fn animated_scene_uses_one_decoder_and_a_compile_time_pack() -> std::io::Result<()> {
    let rust = std::fs::read_to_string("examples/ironwood/ironwood_ui.rs")?;
    let mesh = std::fs::read_to_string("examples/ironwood/ironwood_ui_meshes.rs")?;
    let pack = std::fs::metadata("examples/ironwood/ironwood_ui_meshes.rs.bin")?;
    let plan = std::fs::read_to_string("examples/ironwood/ironwood_ui.rs.meshes.json")?;
    assert!(plan.contains("Knight.glb"));
    assert!(!plan.contains("orders.svg"));
    assert!(rust.contains("xrack_mesh_library"));
    assert!(!rust.contains("MeshAnimationTrack"));
    assert!(mesh.len() as u64 * 4 < pack.len());
    assert_eq!(mesh.matches("include_bytes !").count(), 1);
    assert!(pack.len() > 10_000_000);
    assert!(rust.len() as u64 * 4 < pack.len());
    assert_eq!(rust.matches("include_bytes !").count(), 1);
    assert_eq!(mesh.matches("MeshAnimationTrack :: from_packed").count(), 1);
    assert!(mesh.matches("__xr_decode_clip (").count() > 5);
    Ok(())
}

#[test]
fn interpreter_and_generated_orders_match() -> Result<(), Box<dyn std::error::Error>> {
    const PATH: &str = "examples/ironwood/bundle/ironwood.xr";
    let mut preview =
        xrack_compiler::prepare_preview(include_str!("ironwood.xr"), PATH, Default::default())?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, catalog)?;
    let live = program.create("Ironwood")?;
    let size = Size::new(1280., 720.);
    let mut generated = Ironwood::new();
    let slots: Vec<_> = (0..6)
        .map(|index| ironwood_ui::PackSlot {
            index,
            icon: index,
            tier: 0,
            hint: "Equip".into(),
        })
        .collect();
    let records = slots
        .iter()
        .map(|slot| {
            xrack_runtime::RecordValue::new(
                "PackSlot",
                [
                    ("index".into(), Value::Int(slot.index)),
                    ("icon".into(), Value::Int(slot.icon)),
                    ("tier".into(), Value::Int(slot.tier)),
                    ("hint".into(), Value::String(slot.hint.clone())),
                ]
                .into(),
            )
        })
        .collect();
    live.set(
        "pack",
        Value::RecordList(xrack_runtime::RecordList::new("PackSlot", records)),
    )?;
    generated.set_pack(slots);
    live.set("retain-hud", Value::Bool(true))?;
    generated.set_retain_hud(true);
    generated.set_hero_selected(true);
    live.set("hero-selected", Value::Bool(true))?;
    generated.set_modern(true);
    live.set("modern", Value::Bool(true))?;
    let (mounted, _mount) = ironwood_game::launch(false);
    let entries = mounted.get_commands();
    let commands = entries
        .iter()
        .map(|entry| {
            xrack_runtime::RecordValue::new(
                "CardEntry",
                [
                    ("slot".into(), Value::Int(entry.slot)),
                    ("icon".into(), Value::Int(entry.icon)),
                    ("ready".into(), Value::Bool(entry.ready)),
                    ("key".into(), Value::String(entry.key.clone())),
                    ("title".into(), Value::String(entry.title.clone())),
                    ("cap".into(), Value::String(entry.cap.clone())),
                    ("badge".into(), Value::String(entry.badge.clone())),
                    ("note".into(), Value::String(entry.note.clone())),
                ]
                .into(),
            )
        })
        .collect();
    live.set(
        "commands",
        Value::RecordList(xrack_runtime::RecordList::new("CardEntry", commands)),
    )?;
    generated.set_commands(entries.clone());
    generated.set_council(true);
    live.set("council", Value::Bool(true))?;
    let mut a = UiDriver::headless(generated, size);
    let mut b = UiDriver::headless(live.clone(), size);
    let context = xrack_runtime::LocaleContext::default();
    for (tag, title) in [
        ("zh-CN", "铁木 · 暮岭围城    IRONWOOD"),
        ("en-US", "Ironwood · Siege of Duskridge"),
    ] {
        context.set_locale(tag)?;
        a.update(|component| component.set_locale_context(context.clone()));
        b.update(|component| component.set_locale_context(context.clone()));
        assert_eq!(a.scene().text("title"), Some(title));
        assert_eq!(b.scene().text("title"), Some(title));
    }
    for (button, code) in [
        (ContactButton::Primary, "select"),
        (ContactButton::Secondary, "order"),
        (ContactButton::Middle, "pan"),
    ] {
        gesture(&mut a, button, [320., 290.], [580., 440.])?;
        gesture(&mut b, button, [320., 290.], [580., 440.])?;
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
        assert_eq!(a.component().get_target_x(), 580.);
        assert_eq!(live.get("target-x")?, Value::Float(580.));
        assert_eq!(live.get("target-y")?, Value::Float(440.));
        assert!(!a.component().get_selecting());
        assert_eq!(live.get("selecting")?, Value::Bool(false));
    }
    for _ in 0..2 {
        gesture(&mut a, ContactButton::Primary, [540., 320.], [540., 320.])?;
        gesture(&mut b, ContactButton::Primary, [540., 320.], [540., 320.])?;
    }
    assert_eq!(a.component().get_last_order(), "same");
    assert_eq!(live.get("last-order")?, Value::String("same".into()));
    gesture(&mut a, ContactButton::Middle, [320., 290.], [580., 440.])?;
    gesture(&mut b, ContactButton::Middle, [320., 290.], [580., 440.])?;
    let event = xrack_runtime::WheelEvent {
        delta_y: xrack_runtime::Length(-48.),
        ..Default::default()
    };
    let mut generated = a.component().as_weak().upgrade().ok_or("window dropped")?;
    let mut interpreted = live.clone();
    let route = a
        .input()
        .wheel_route(a.scene(), a.layout(), event.clone())
        .ok_or("missing AOT wheel route")?;
    assert_eq!(
        route.dispatch(&mut generated, a.scene()),
        xrack_runtime::EventResult::Accept
    );
    let route = b
        .input()
        .wheel_route(b.scene(), b.layout(), event)
        .ok_or("missing interpreter wheel route")?;
    assert_eq!(
        route.dispatch(&mut interpreted, b.scene()),
        xrack_runtime::EventResult::Accept
    );
    assert_eq!(a.component().get_last_order(), "wheel");
    assert_eq!(live.get("last-order")?, Value::String("wheel".into()));
    assert_eq!(a.component().get_target_x(), 580.);
    assert_eq!(live.get("target-y")?, Value::Float(440.));
    for (button, code) in [
        (ContactButton::Primary, "use"),
        (ContactButton::Secondary, "drop"),
    ] {
        gesture(&mut a, button, [801., 589.], [801., 589.])?;
        gesture(&mut b, button, [801., 589.], [801., 589.])?;
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    for entry in entries {
        let p = [
            951. + 89. * (entry.slot % 4) as f32,
            583. + 49. * (entry.slot / 4) as f32,
        ];
        gesture(&mut a, ContactButton::Primary, p, p)?;
        gesture(&mut b, ContactButton::Primary, p, p)?;
        assert_eq!(a.component().get_last_order(), entry.key);
        assert_eq!(live.get("last-order")?, Value::String(entry.key));
    }
    for code in ["c", "n", "1", "2", "z"] {
        a.click(&format!("key-{code}"));
        b.click(&format!("key-{code}"));
        let expected = match code {
            "1" => "all-army",
            "2" => "all-workers",
            _ => code,
        };
        assert_eq!(a.component().get_last_order(), expected);
        assert_eq!(live.get("last-order")?, Value::String(expected.into()));
    }
    for code in [
        "buy-return",
        "buy-drum",
        "buy-red",
        "buy-blue",
        "buy-fang",
        "buy-lens",
        "combine",
        "sell",
    ] {
        a.click(code);
        b.click(code);
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    for n in ["1", "2", "0"] {
        let group = KeyEvent {
            key: n.into(),
            modifiers: xrack_runtime::KeyModifiers {
                control: true,
                ..Default::default()
            },
            ..Default::default()
        };
        a.dispatch_focus_key(&group, true);
        b.dispatch_focus_key(&group, true);
        assert_eq!(a.component().get_last_order(), format!("save{n}"));
        assert_eq!(live.get("last-order")?, Value::String(format!("save{n}")));
    }
    let use_item = KeyEvent {
        key: "6".into(),
        modifiers: xrack_runtime::KeyModifiers {
            alt: true,
            ..Default::default()
        },
        ..Default::default()
    };
    a.dispatch_focus_key(&use_item, true);
    b.dispatch_focus_key(&use_item, true);
    assert_eq!(live.get("last-order")?, Value::String("use".into()));
    assert_eq!(a.component().get_last_order(), "use");
    a.click("key-audio");
    b.click("key-audio");
    assert!(a.component().get_quiet());
    assert_eq!(live.get("quiet")?, Value::Bool(true));
    let event = KeyEvent {
        key: "t".into(),
        ..Default::default()
    };
    a.dispatch_focus_key(&event, true);
    b.dispatch_focus_key(&event, true);
    assert_eq!(a.component().get_last_order(), "t");
    assert_eq!(live.get("last-order")?, Value::String("t".into()));
    let group = KeyEvent {
        key: "3".into(),
        modifiers: xrack_runtime::KeyModifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    a.dispatch_focus_key(&group, true);
    b.dispatch_focus_key(&group, true);
    assert_eq!(a.component().get_last_order(), "save3");
    assert_eq!(live.get("last-order")?, Value::String("save3".into()));
    for (button, order) in [
        (ContactButton::Primary, "map"),
        (ContactButton::Secondary, "map-order"),
    ] {
        gesture(&mut a, button, [133., 633.], [133., 633.])?;
        gesture(&mut b, button, [133., 633.], [133., 633.])?;
        assert_eq!(a.component().get_last_order(), order);
        assert_eq!(live.get("last-order")?, Value::String(order.into()));
        assert_eq!(a.component().get_target_x(), 0.);
        assert_eq!(live.get("target-y")?, Value::Float(0.));
    }
    for (target, code) in [([850., 632.], "swap-slot"), ([90., 82.], "give-slot")] {
        gesture(&mut a, ContactButton::Primary, [801., 589.], target)?;
        gesture(&mut b, ContactButton::Primary, [801., 589.], target)?;
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
        assert_eq!(
            live.get("target-x")?,
            Value::Float(a.component().get_target_x())
        );
    }
    let slot = ironwood_ui::UnitSlot {
        idx: 0,
        slot: 0,
        kind: 1,
        title: "Iron Guard".into(),
        ratio: 0.37,
        chosen: true,
    };
    let v = Value::RecordList(xrack_runtime::RecordList::new(
        "UnitSlot",
        vec![xrack_runtime::RecordValue::new(
            "UnitSlot",
            [
                ("idx".into(), Value::Int(0)),
                ("slot".into(), Value::Int(0)),
                ("kind".into(), Value::Int(1)),
                ("title".into(), Value::String("Iron Guard".into())),
                ("ratio".into(), Value::Float(0.37)),
                ("chosen".into(), Value::Bool(true)),
            ]
            .into(),
        )],
    ));
    a.update(|app| {
        app.set_hero_selected(false);
        app.set_realms(true);
        app.set_alarm("Worker under attack".into());
        app.set_roster(vec![slot.clone()]);
        app.set_recruits(vec![slot]);
    });
    b.update(|app| {
        app.set("hero-selected", Value::Bool(false)).unwrap();
        app.set("realms", Value::Bool(true)).unwrap();
        app.set("alarm", Value::String("Worker under attack".into()))
            .unwrap();
        app.set("roster", v.clone()).unwrap();
        app.set("recruits", v).unwrap();
    });
    for (at, code) in [
        ([298., 610.], "member"),
        ([783., 610.], "cancel-slot"),
        ([37., 477.], "f5"),
    ] {
        gesture(&mut a, ContactButton::Primary, at, at)?;
        gesture(&mut b, ContactButton::Primary, at, at)?;
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    for (key, shift, code) in [
        ("F8", false, "idle-worker"),
        ("3", true, "add3"),
        ("#", true, "add3"),
    ] {
        let ev = KeyEvent {
            key: key.into(),
            modifiers: xrack_runtime::KeyModifiers {
                shift,
                ..Default::default()
            },
            ..Default::default()
        };
        a.dispatch_focus_key(&ev, true);
        b.dispatch_focus_key(&ev, true);
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    a.update(|app| {
        app.set_setup(true);
        app.set_editing(true);
    });
    b.update(|app| {
        app.set("setup", Value::Bool(true)).unwrap();
        app.set("editing", Value::Bool(true)).unwrap();
    });
    for (id, code) in [
        ("atelier-systems", "ecs-panel"),
        ("atelier-tree", "atlas-wood"),
        ("atelier-mine", "atlas-mine"),
        ("atelier-undo", "atlas-undo"),
        ("atelier-play", "atlas-play"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    for (button, code) in [
        (ContactButton::Primary, "atlas-stroke"),
        (ContactButton::Secondary, "atlas-erase"),
    ] {
        gesture(&mut a, button, [370., 364.], [430., 364.])?;
        gesture(&mut b, button, [370., 364.], [430., 364.])?;
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
        assert_eq!(a.component().get_target_x(), 390.);
        assert_eq!(live.get("target-x")?, Value::Float(390.));
        assert_eq!(live.get("target-y")?, Value::Float(270.));
    }
    for (id, tab, action, code) in [
        ("tab-terrain", 1, "brush-bridge", "atlas-brush"),
        ("tab-tree", 2, "nudge-left", "atlas-nudge"),
        ("tab-assets", 3, "studio-capture", "atlas-capture"),
        ("tab-rules", 4, "mana-inc", "atlas-ability"),
        ("tab-campaign", 5, "task-0", "task-add"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_last_order(), "atlas-tab");
        assert_eq!(live.get("last-order")?, Value::String("atlas-tab".into()));
        a.update(|app| app.set_draft_tab(tab));
        b.update(|app| app.set("draft-tab", Value::Int(tab)).unwrap());
        a.click(action);
        b.click(action);
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn profiler_hotkey_samples_live_steps_and_never_advances_a_paused_match() {
    let (game, _scope) = ironwood_game::launch(false);
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    let press = |driver: &mut UiDriver<Ironwood>, key: &str| {
        driver.dispatch_focus_key(
            &KeyEvent {
                key: key.into(),
                ..Default::default()
            },
            true,
        );
    };
    assert!(ui.component().get_system_lines().is_empty());
    press(&mut ui, "F7");
    assert!(ui.component().get_system_open());
    for _ in 0..4 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    let records = ui.component().get_system_lines();
    assert_eq!(records.len(), 6);
    assert!(
        records
            .iter()
            .any(|r| r.label == "effects" && r.count != "0")
    );
    ui.click("key-p");
    let before = ui.component().get_world_time();
    press(&mut ui, "Escape");
    assert!(!ui.component().get_system_open());
    ui.advance_frame(std::time::Duration::from_millis(150));
    assert_eq!(ui.component().get_world_time(), before);
}

#[test]
fn mounted_host_follows_a_right_click_and_stops() -> Result<(), String> {
    let (app, _session) = ironwood_game::launch(false);
    let mut ui = UiDriver::headless(app, Size::new(1280., 720.));
    gesture(
        &mut ui,
        ContactButton::Secondary,
        [1030., 395.],
        [1030., 395.],
    )?;
    assert!(ui.component().get_hint().starts_with("Move"));
    let start = ui
        .component()
        .get_figures()
        .iter()
        .find(|u| u.kind == 11)
        .unwrap()
        .x;
    for _ in 0..6 {
        ui.advance_frame(std::time::Duration::from_millis(50));
    }
    let moved = ui
        .component()
        .get_figures()
        .iter()
        .find(|u| u.kind == 11)
        .unwrap()
        .x;
    assert!(moved > start);
    gesture(
        &mut ui,
        ContactButton::Primary,
        [1040., 583.],
        [1040., 583.],
    )?;
    ui.advance_frame(std::time::Duration::from_millis(100));
    assert_eq!(
        ui.component()
            .get_figures()
            .iter()
            .find(|u| u.kind == 11)
            .unwrap()
            .x,
        moved
    );
    Ok(())
}

#[test]
fn component_edits_leave_mesh_requests_and_unrelated_entries_unchanged()
-> Result<(), Box<dyn std::error::Error>> {
    let src = r#"
        component Badge inherits Rectangle { width: 10px; height: 10px; }
        export component Lobby inherits Window { Badge {} }
        export component Arena inherits Window {
            title: "Night"; SceneView3D { Model3D { mesh: @mesh-url("assets/Knight.glb"); } }
        }
    "#;
    let entry = "examples/ironwood/bundle/ironwood.xr";
    let compile = |text: &str, name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let mut doc = xrack_compiler::parse(text).map_err(|e| format!("{e:?}"))?;
        xrack_compiler::select_component(&mut doc, name)?;
        let (rust, _, manifest) =
            xrack_compiler::generate_split_document(&doc, entry, None, "ui.rs.bin")?;
        Ok((rust.to_string(), manifest))
    };
    let changed = src.replace("Night", "Day");
    let lobby = compile(src, "Lobby")?;
    assert_eq!(lobby, compile(&changed, "Lobby")?);
    assert!(lobby.0.contains("struct Badge"));
    assert!(!lobby.0.contains("struct Arena"));
    let (arena, plan) = compile(src, "Arena")?;
    let (other, next) = compile(&changed, "Arena")?;
    assert_ne!(arena, other);
    assert_eq!(plan, next);
    assert!(!arena.contains("struct Badge"));
    assert_ne!(
        plan,
        compile(&src.replace("Knight.glb", "Mage.glb"), "Arena")?.1
    );
    assert!(compile(src, "Missing").is_err());
    assert!(compile(src, "Badge").is_err());
    assert!(
        xrack_compiler::generate_mesh_library(std::str::from_utf8(&plan)?, &[], "mesh.rs.bin")
            .is_err()
    );
    Ok(())
}

#[test]
fn live_resource_cache_rechecks_external_inputs_and_evicts_unused_assets()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, path::PathBuf};
    let dir = PathBuf::from(
        std::env::var_os("TEST_TMPDIR").unwrap_or_else(|| std::env::temp_dir().into()),
    )
    .join(format!("ironwood-inputs-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    for asset in ["tree_single_A.glb", "hexagons_medieval.png", "orders.svg"] {
        // The cache test edits private copies. Bazel's staged inputs are read-only.
        let bytes = fs::read(format!("examples/ironwood/bundle/assets/{asset}"))?;
        fs::write(dir.join(asset), bytes)?;
    }
    let entry = dir.join("test.xr");
    let source = r#"export component Map inherits Window {
        Image {source: @image-url("orders.svg");}
        SceneView3D { Model3D {mesh: @mesh-url("tree_single_A.glb");} }
    }"#;
    let view =
        xrack_compiler::prepare_preview(source, entry.to_str().unwrap(), Default::default())?;
    let mut cache = xrack_resources::ImportCache::default();
    let resolve = |cache: &mut xrack_resources::ImportCache| {
        xrack_resources::resolve_cached(&view.module, &entry, cache)
    };
    let original = resolve(&mut cache)?;
    assert_eq!(cache.reused_meshes(), 0);
    let next = resolve(&mut cache)?;
    assert_eq!(original.inputs, next.inputs);
    assert_eq!((cache.reused_meshes(), cache.reused_images()), (1, 1));
    let svg = dir.join("orders.svg");
    let text = fs::read_to_string(&svg)?;
    fs::write(&svg, text.replace("#fff1b0", "#ffffff"))?;
    resolve(&mut cache)?;
    assert_eq!((cache.reused_meshes(), cache.reused_images()), (1, 0));
    let atlas = dir.join("hexagons_medieval.png");
    let original = fs::read(&atlas)?;
    fs::write(&atlas, vec![0; original.len()])?;
    assert!(resolve(&mut cache).is_err());
    fs::write(&atlas, original)?;
    resolve(&mut cache)?;
    assert_eq!(cache.reused_meshes(), 1);
    let blank = xrack_compiler::prepare_preview(
        "export component Map inherits Window {}",
        entry.to_str().unwrap(),
        Default::default(),
    )?;
    xrack_resources::resolve_cached(&blank.module, &entry, &mut cache)?;
    resolve(&mut cache)?;
    assert_eq!((cache.reused_meshes(), cache.reused_images()), (0, 0));
    Ok(())
}

#[test]
fn replay_and_resume_restore_the_same_units_without_overwriting_the_recording()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, time::Duration};
    let file = std::env::temp_dir().join(format!("ironwood-{}.iw", std::process::id()));
    let size = Size::new(1280., 720.);
    let tick = Duration::from_millis(50);
    let (game, connection) = ironwood_game::play(false, None, Some(614), Some(&file))?;
    let mut host = UiDriver::headless(game, size);
    host.click("key-c");
    gesture(
        &mut host,
        ContactButton::Primary,
        [1218., 583.],
        [1218., 583.],
    )?;
    gesture(
        &mut host,
        ContactButton::Secondary,
        [79., 599.],
        [79., 599.],
    )?;
    for _ in 0..320 {
        host.advance_frame(tick);
    }
    gesture(
        &mut host,
        ContactButton::Primary,
        [1040., 632.],
        [1040., 632.],
    )?;
    for _ in 0..48 {
        host.advance_frame(tick);
    }
    let pack = host.component().get_pack();
    let units = host.component().get_figures();
    let frames = host.component().get_world_time();
    assert!(pack[0].icon >= 0);
    drop(host);
    drop(connection);
    let (resumed, _session) = ironwood_game::resume(false, &file)?;
    assert_eq!(resumed.get_pack(), pack);
    assert_eq!(resumed.get_figures(), units);
    assert_eq!(resumed.get_world_time(), frames);
    let (game, _playback) = ironwood_game::replay(false, &file)?;
    let mut replay = UiDriver::headless(game, size);
    assert!(replay.component().get_spectator());
    for _ in 0..385 {
        replay.advance_frame(tick);
    }
    assert!(!replay.component().get_playing());
    assert_eq!(replay.component().get_pack(), pack);
    assert_eq!(replay.component().get_figures(), units);
    assert_eq!(replay.component().get_world_time(), frames);
    drop(replay);
    assert_eq!(&fs::read(&file)?[..8], b"IW13IW07");
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        fs::copy(&file, format!("{dir}/march.iw"))?;
    }
    fs::remove_file(file)?;
    Ok(())
}

#[test]
fn workshop_gestures_save_play_resume_and_guard_external_edits()
-> Result<(), Box<dyn std::error::Error>> {
    use ironwood_game::{Arena, Bot};
    use std::{fs, time::Duration};
    let map = std::env::temp_dir().join(format!("ironwood-edit-{}.tmj", std::process::id()));
    let tape = map.with_extension("iw");
    let (game, session) = ironwood_game::edit_map(false, map.clone(), Arena::Ford, Bot::Hard)?;
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    let original = ui.component().get_draft_counts();
    ui.click("atelier-route");
    gesture(&mut ui, ContactButton::Primary, [400., 406.], [580., 406.])?;
    assert!(
        !ui.component().get_draft_error(),
        "{}",
        ui.component().get_draft_note()
    );
    assert!(ui.component().get_draft_detail().contains("Path length"));
    assert!(!ui.component().get_can_undo());
    assert!(ui.component().get_editing());
    ui.click("atelier-tree");
    gesture(&mut ui, ContactButton::Primary, [370., 364.], [430., 364.])?;
    assert!(
        ui.component().get_can_undo(),
        "{}",
        ui.component().get_draft_note()
    );
    assert_ne!(ui.component().get_draft_counts(), original);
    ui.click("atelier-undo");
    assert_eq!(ui.component().get_draft_counts(), original);
    assert!(ui.component().get_can_redo());
    ui.click("atelier-redo");
    ui.click("atelier-undo");
    ui.click("atelier-mine");
    gesture(&mut ui, ContactButton::Primary, [490., 445.], [490., 445.])?;
    assert!(ui.component().get_draft_error());
    assert_eq!(ui.component().get_draft_counts(), original);
    ui.click("atelier-chest");
    gesture(&mut ui, ContactButton::Primary, [400., 364.], [400., 364.])?;
    assert!(
        ui.component().get_draft_counts().contains("Chest 2"),
        "{}",
        ui.component().get_draft_note()
    );
    ui.click("atelier-save");
    let saved = fs::read(&map)?;
    ui.click("atelier-undo");
    ui.click("atelier-load");
    ui.click("atelier-load");
    assert!(ui.component().get_draft_counts().contains("Chest 2"));
    assert!(!ui.component().get_can_undo());
    fs::write(&map, b"external edit")?;
    ui.click("atelier-save");
    assert!(ui.component().get_draft_error());
    assert_eq!(fs::read(&map)?, b"external edit");
    ui.click("atelier-load");
    assert!(ui.component().get_draft_error());
    assert!(ui.component().get_draft_counts().contains("Chest 2"));
    fs::write(&map, saved)?;
    ui.click("atelier-play");
    assert!(!ui.component().get_setup());
    assert!(ui.component().get_raid().contains("Custom map"));
    assert!(ui.component().get_raid().contains("Hard"));
    assert!(!ui.component().get_treasures().is_empty());
    assert!(ui.advance_tick());
    assert_eq!(ui.component().get_world_time(), 0.05);
    ui.click("key-r");
    ui.click("open-atelier");
    assert!(ui.component().get_draft_counts().contains("Chest 2"));
    drop(ui);
    drop(session);
    let (host, connection) =
        ironwood_game::custom(false, None, Some(79), Some(&tape), &map, Bot::Hard)?;
    assert!(!host.get_edit_allowed());
    let mut player = UiDriver::headless(host, Size::new(1280., 720.));
    for _ in 0..80 {
        player.advance_frame(Duration::from_millis(50));
    }
    let figures = player.component().get_figures();
    let items = player.component().get_treasures();
    drop(player);
    drop(connection);
    fs::remove_file(&map)?;
    let (restored, _scope) = ironwood_game::resume(false, &tape)?;
    assert_eq!(figures, restored.get_figures());
    assert_eq!(items, restored.get_treasures());
    assert_eq!(restored.get_bot_choice(), 3);
    fs::remove_file(tape)?;
    Ok(())
}

#[test]
fn scene_assets_and_painted_ground_survive_save_load_and_play()
-> Result<(), Box<dyn std::error::Error>> {
    use ironwood_game::{Arena, Bot};
    let path = std::env::temp_dir().join(format!("ironwood-studio-{}.tmj", std::process::id()));
    let (app, session) = ironwood_game::edit_map(false, path.clone(), Arena::Ford, Bot::Normal)?;
    let mut ui = UiDriver::headless(app, Size::new(1280., 720.));
    ui.click("tab-assets");
    assert_eq!(ui.component().get_draft_tab(), 3);
    assert_eq!(ui.component().get_studio_list().len(), 3);
    let drag = |ui: &mut UiDriver<Ironwood>, a, p| -> Result<(), String> {
        gesture(ui, ContactButton::Primary, a, p)?;
        assert!(
            !ui.component().get_draft_error(),
            "{}",
            ui.component().get_draft_note()
        );
        Ok(())
    };
    drag(&mut ui, [1080., 149.], [400., 364.])?;
    assert_eq!(ui.component().get_last_order(), "atlas-drop");
    assert!(ui.component().get_can_undo());
    ui.click("tab-tree");
    assert!(ui.component().get_studio_list()[0].group);
    assert!(ui.component().get_group_move());
    ui.click("nudge-right");
    assert!(!ui.component().get_draft_error());
    ui.click("move-group");
    assert!(!ui.component().get_group_move());
    ui.click("nudge-left");
    assert!(
        ui.component().get_studio_info().contains('*'),
        "{}",
        ui.component().get_studio_info()
    );
    ui.click("tab-assets");
    ui.click("studio-revert");
    ui.click("tab-tree");
    assert!(!ui.component().get_studio_info().contains('*'));
    ui.click("tab-objects");
    ui.click("atelier-chest");
    drag(&mut ui, [355., 364.], [355., 364.])?;
    ui.click("tab-assets");
    ui.click("studio-capture");
    drag(&mut ui, [342., 352.], [367., 380.])?;
    assert_eq!(ui.component().get_studio_list().len(), 4);
    drag(&mut ui, [355., 398.], [355., 398.])?;
    assert!(ui.component().get_draft_counts().contains("Chest 4"));
    ui.click("tab-rules");
    ui.click("mana-inc");
    ui.click("cd-dec");
    assert!(ui.component().get_studio_info().contains("35"));
    assert!(ui.component().get_studio_info().contains("8.0"));
    ui.click("tab-campaign");
    ui.click("task-0");
    ui.click("task-0");
    ui.click("task-0");
    assert_eq!(ui.component().get_studio_list().len(), 3);
    ui.click("task-7");
    ui.click("tab-terrain");
    ui.click("brush-raise");
    drag(&mut ui, [330., 380.], [330., 380.])?;
    ui.click("brush-road");
    drag(&mut ui, [310., 367.], [430., 367.])?;
    ui.click("brush-water");
    gesture(&mut ui, ContactButton::Primary, [250., 370.], [250., 370.])?;
    assert!(ui.component().get_draft_error());
    ui.click("atelier-save");
    assert!(
        !ui.component().get_draft_error(),
        "{}",
        ui.component().get_draft_note()
    );
    let bytes = std::fs::read(&path)?;
    let map_text = std::str::from_utf8(&bytes)?;
    assert!(map_text.contains("xrack.scene.v1") && map_text.contains("starfall"));
    ui.click("atelier-load");
    ui.click("atelier-play");
    assert!(ui.component().get_chapter().contains("Deliver gold"));
    assert!(ui.component().get_custom_ground());
    assert!(ui.component().get_ground_mesh().is_loaded());
    let figures = ui.component().get_figures();
    assert!(figures.iter().any(|f| f.kind == 11 && f.altitude > 0.2));
    assert!(ui.advance_tick());
    drop(ui);
    drop(session);
    let tape = path.with_extension("iw");
    let (reopened, recording) =
        ironwood_game::custom(false, None, Some(812), Some(&tape), &path, Bot::Normal)?;
    assert_eq!(reopened.get_figures(), figures);
    assert!(reopened.get_ground_mesh().is_loaded());
    let mut player = UiDriver::headless(reopened, Size::new(1280., 720.));
    gesture(
        &mut player,
        ContactButton::Secondary,
        [446., 347.],
        [446., 347.],
    )?;
    for _ in 0..100 {
        assert!(player.advance_tick());
    }
    let result = player.component().get_figures();
    let duration = player.component().get_world_time();
    drop(player);
    drop(recording);
    assert_eq!(&std::fs::read(&tape)?[..8], b"IW13IW09");
    if let Ok(dir) = std::env::var("IRONWOOD_CAPTURE") {
        std::fs::copy(&path, format!("{dir}/studio.tmj"))?;
        std::fs::copy(&tape, format!("{dir}/studio.iw"))?;
    }
    std::fs::remove_file(path)?;
    let (restored, _scope) = ironwood_game::resume(false, &tape)?;
    assert_eq!(restored.get_figures(), result);
    assert_eq!(restored.get_world_time(), duration);
    assert!(restored.get_ground_mesh().is_loaded());
    let mut resumed = UiDriver::headless(restored, Size::new(1280., 720.));
    for key in ["k", "q", "Escape"] {
        resumed.dispatch_focus_key(
            &KeyEvent {
                key: key.into(),
                ..Default::default()
            },
            true,
        );
    }
    assert!(
        resumed
            .component()
            .get_commands()
            .iter()
            .any(|cmd| cmd.key == "q" && cmd.note.contains("35"))
    );
    std::fs::remove_file(tape)?;
    Ok(())
}

#[test]
fn two_live_drivers_share_the_clock_but_not_selection_or_treasuries()
-> Result<(), Box<dyn std::error::Error>> {
    use ironwood_game::{Arena, House};
    use std::{
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    let addr = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let run = move |join: bool| -> Result<_, String> {
        let begin = Instant::now();
        let (game, _scope) = loop {
            match ironwood_game::duel_play(
                false,
                addr,
                join,
                Some(32),
                Arena::Forest,
                None,
                if join { House::Ember } else { House::Gale },
            ) {
                Ok(pair) => break pair,
                Err(e)
                    if join
                        && e.kind() == std::io::ErrorKind::ConnectionRefused
                        && begin.elapsed() < Duration::from_secs(5) =>
                {
                    thread::sleep(Duration::from_millis(30))
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
        assert!(ui.component().get_duel());
        ui.click("key-base");
        ui.dispatch_focus_key(
            &KeyEvent {
                key: if join { "w" } else { "u" }.into(),
                ..Default::default()
            },
            true,
        );
        while ui.component().get_world_time() < 1. {
            if begin.elapsed() > Duration::from_secs(16) {
                return Err(format!("timed out: {}", ui.component().get_hint()));
            }
            ui.advance_tick();
            thread::sleep(Duration::from_millis(3));
        }
        let v = ui.component();
        Ok((
            v.get_world_time(),
            v.get_gold(),
            v.get_own_house(),
            v.get_pan_x(),
        ))
    };
    let server = thread::spawn(move || run(false));
    let east = run(true)?;
    let west = server.join().unwrap()?;
    assert_eq!((west.0, east.0), (1., 1.));
    assert_eq!((west.1, east.1), (90, 160));
    assert_eq!(west.2, "Wind Court");
    assert_eq!(east.2, "Molten Oath");
    assert!(west.3 < 0. && east.3 > 0.);
    Ok(())
}

#[test]
fn native_and_interpreted_clocks_sample_between_fixed_steps()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc, time::Duration};
    const PATH: &str = "examples/ironwood/bundle/ironwood.xr";
    let mut preview =
        xrack_compiler::prepare_preview(include_str!("ironwood.xr"), PATH, Default::default())?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, catalog)?;
    let live = program.create("Ironwood")?;
    let mut native = Ironwood::new();
    live.set("smooth-motion", Value::Bool(true))?;
    live.set("playing", Value::Bool(true))?;
    native.set_smooth_motion(true);
    native.set_playing(true);
    let a = Rc::new(RefCell::new(Vec::<i64>::new()));
    let b = Rc::new(RefCell::new(Vec::<i64>::new()));
    let capture = a.clone();
    let _as = native
        .sample_motion()
        .connect(move |v| capture.borrow_mut().push((v * 1000.).round() as i64));
    let capture = a.clone();
    let _af = native
        .frame()
        .connect(move |_| capture.borrow_mut().push(-1));
    let capture = b.clone();
    let _bs = live.connect("sample-motion", move |args| {
        let [Value::Float(v)] = args else {
            panic!("expected elapsed seconds")
        };
        capture.borrow_mut().push((v * 1000.).round() as i64);
    })?;
    let capture = b.clone();
    let _bf = live.connect("frame", move |_| capture.borrow_mut().push(-1))?;
    let size = Size::new(1280., 720.);
    let mut app = UiDriver::headless(native, size);
    let mut other = UiDriver::headless(live, size);
    for ms in [10, 10, 30, 10, 40, 10] {
        app.advance_frame(Duration::from_millis(ms));
        other.advance_frame(Duration::from_millis(ms));
    }
    assert_eq!(a.borrow().as_slice(), b.borrow().as_slice());
    let samples = a.borrow();
    assert_eq!(samples.iter().filter(|&&v| v == -1).count(), 2);
    assert!(samples.iter().filter(|&&v| v >= 0).count() >= 5);
    Ok(())
}

#[test]
fn display_motion_tracks_the_army_without_advancing_simulation()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc, time::Duration};
    let (mut app, _scope) = ironwood_game::play(false, None, Some(33471), None)?;
    app.set_smooth_motion(true);
    let ticks = Rc::new(Cell::new(0));
    let count = ticks.clone();
    let _watch = app.frame().connect(move |_| count.set(count.get() + 1));
    let mut ui = UiDriver::headless(app, Size::new(1280., 720.));
    ui.click("key-1");
    gesture(
        &mut ui,
        ContactButton::Secondary,
        [194., 623.],
        [194., 623.],
    )?;
    for _ in 0..8 {
        ui.advance_frame(Duration::from_millis(50));
    }
    let sample = |app: &UiDriver<Ironwood>| app.component().get_figures();
    let a = sample(&ui);
    let start = ticks.get();
    ui.advance_frame(Duration::from_millis(10));
    let b = sample(&ui);
    ui.advance_frame(Duration::from_millis(15));
    let c = sample(&ui);
    assert_eq!(start, ticks.get());
    assert!(
        a.iter().zip(&b).zip(&c).any(|((a, b), c)| {
            let dx = c.x - a.x;
            let dz = c.z - a.z;
            dx.hypot(dz) > 1e-7
                && ((b.x - a.x) - dx * 0.4).abs() < 1e-6
                && ((b.z - a.z) - dz * 0.4).abs() < 1e-6
        }),
        "no interpolated troop"
    );
    ui.click("key-p");
    let before = sample(&ui);
    ui.advance_frame(Duration::from_millis(120));
    assert_eq!(before, sample(&ui));
    assert_eq!(ticks.get(), start);
    Ok(())
}

#[test]
fn combat_labels_follow_sparse_updates_and_reordering_in_both_hosts()
-> Result<(), Box<dyn std::error::Error>> {
    use ironwood_ui::Mark;
    use xrack_runtime::{Node, RecordList, RecordValue, VecModel};
    const PATH: &str = "examples/ironwood/bundle/ironwood.xr";
    let mut preview =
        xrack_compiler::prepare_preview(include_str!("ironwood.xr"), PATH, Default::default())?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, catalog)?;
    let live = program.create("Ironwood")?;
    let mut native = Ironwood::new();
    let mark = |s: &str| Mark {
        x: 1.,
        z: 2.,
        text: s.into(),
        heal: false,
        phase: 0.,
    };
    let dynamic = |row: &Mark| {
        RecordValue::new(
            "Mark",
            [
                ("x".into(), Value::Float(row.x)),
                ("z".into(), Value::Float(row.z)),
                ("text".into(), Value::String(row.text.clone())),
                ("phase".into(), Value::Float(row.phase)),
                ("heal".into(), Value::Bool(row.heal)),
            ]
            .into(),
        )
    };
    let mut changed = mark("test-mark-one");
    let other = mark("test-mark-two");
    let a = VecModel::from(vec![changed.clone(), other.clone()]);
    let b = VecModel::from(vec![dynamic(&changed), dynamic(&other)]);
    native.bind_model_marks(a.clone());
    live.set(
        "marks",
        Value::RecordList(RecordList::from_model("Mark", b.clone())),
    )?;
    fn collect<'a>(scene: &'a Node, out: &mut Vec<&'a Node>) {
        if scene
            .text("text")
            .is_some_and(|t| t.starts_with("test-mark-"))
        {
            out.push(scene);
        }
        for child in &scene.children {
            collect(child, out);
        }
    }
    let mut first = None;
    for step in 0..5 {
        match step {
            1 => changed.x = 2.,
            2 => {
                changed.heal = true;
                changed.text = "test-mark-edit".into();
                changed.phase = 0.5;
            }
            3 => {
                a.move_row(0, 1);
                b.move_row(0, 1);
            }
            4 => {
                a.clear();
                b.clear();
            }
            _ => {}
        }
        if matches!(step, 1 | 2) {
            assert!(a.set_row(0, changed.clone()));
            assert!(b.set_row(0, dynamic(&changed)));
        }
        let (a, b) = (native.render_shared(), live.render_shared());
        let (mut compiled, mut interpreted) = (vec![], vec![]);
        collect(&a, &mut compiled);
        collect(&b, &mut interpreted);
        assert_eq!(compiled.len(), if step == 4 { 0 } else { 2 });
        assert_eq!(compiled.len(), interpreted.len());
        if step == 4 {
            break;
        }
        let i = usize::from(step == 3);
        for (left, right) in compiled.iter().zip(&interpreted) {
            assert_eq!(left.length("x"), right.length("x"));
            assert_eq!(left.color("color"), right.color("color"));
            assert_eq!(left.text("text"), right.text("text"));
            assert_eq!(left.opacity(), right.opacity());
        }
        let n = compiled[i];
        assert_eq!(n.text("text"), Some(changed.text.as_str()));
        assert_eq!(n.row_key, native.model_marks().row_key(i));
        if let Some((x, color, key)) = first {
            assert_ne!(n.length("x"), x);
            assert_eq!(n.row_key, key);
            if step >= 2 {
                assert_ne!(n.color("color"), color);
                assert_eq!(n.opacity(), 0.75);
            }
        } else {
            first = Some((n.length("x"), n.color("color"), n.row_key));
        }
    }
    Ok(())
}
