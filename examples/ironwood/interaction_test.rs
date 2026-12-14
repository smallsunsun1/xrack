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
    let preview =
        xrack_compiler::prepare_preview(include_str!("ironwood.xr"), PATH, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let live = program.create("Ironwood")?;
    let size = Size::new(1280., 720.);
    let mut generated = Ironwood::new();
    let slots: Vec<_> = (0..6)
        .map(|index| ironwood_ui::PackSlot {
            index,
            icon: index,
            tier: 0,
            hint: "试装".into(),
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
    generated.set_hero_selected(true);
    live.set("hero-selected", Value::Bool(true))?;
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
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
    for code in [
        "buy-red", "buy-blue", "buy-fang", "buy-lens", "combine", "sell",
    ] {
        a.click(code);
        b.click(code);
        assert_eq!(a.component().get_last_order(), code);
        assert_eq!(live.get("last-order")?, Value::String(code.into()));
    }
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
    assert_eq!(live.take_error(), None);
    Ok(())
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
    assert!(ui.component().get_hint().starts_with("移动"));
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
    fs::remove_file(file)?;
    Ok(())
}
