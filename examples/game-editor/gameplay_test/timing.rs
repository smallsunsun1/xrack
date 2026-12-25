use super::*;
const MARKERS: &str = include_str!("../samples/markers.xr");

#[test]
fn clip_markers_gate_contacts_even_when_saved_between_a_marker_and_the_next_physics_step()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::atlas::{Flipbook, FrameKey, Grid, Playback, SpriteClip, Strip};
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    let fighter = map.place("spawn", [16 * 16, 12 * 16])?;
    let target = map.place("actor", [17 * 16, 12 * 16])?;
    let mut sprite = Flipbook {
        grid: Grid {
            columns: 4,
            ..Default::default()
        },
        ..Default::default()
    };
    sprite.define(
        None,
        SpriteClip {
            name: "Swing".into(),
            strip: Strip {
                first: 0,
                frames: 3,
                ticks: 2,
            },
            mode: Playback::Once,
            keys: vec![
                FrameKey {
                    index: 1,
                    cell: Some(3),
                    ticks: 4,
                    marker: "Strike".into(),
                },
                FrameKey {
                    index: 2,
                    marker: "Recover".into(),
                    ..Default::default()
                },
            ],
        },
    )?;
    let actor = studio::logic::ActorSource {
        source: MARKERS.into(),
        ..Default::default()
    };
    map.set_components(
        fighter,
        [
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("Flipbook".into(), Inspection::collect(&sprite).stored),
            (
                "Area2D".into(),
                Inspection::collect(&Area2D::default()).stored,
            ),
            ("XRack".into(), Inspection::collect(&actor).stored),
        ]
        .into(),
    )?;
    map.set_components(
        target,
        [(
            "Collider2D".into(),
            Inspection::collect(&Collider2D::default()).stored,
        )]
        .into(),
    )?;
    let mut session = profile.start(&map, Default::default())?;
    let state = |s: &Session| {
        let e = s.entity(fighter).unwrap();
        let w = &s.runtime.app.world;
        let area = w.get::<Area2D>(e).unwrap();
        (
            w.get::<Flipbook>(e).unwrap().frame(),
            w.get::<Appearance>(e).unwrap().yaw,
            area.monitoring,
            area.members().len(),
        )
    };
    assert_eq!(state(&session), (0, 0, false, 0));
    for expected in [
        (0, 0, false, 0),
        (3, 15, true, 0),
        (3, 75, true, 1),
        (3, 75, true, 1),
        (2, 75, false, 1),
        (2, 75, false, 0),
        (2, 75, false, 0),
        (2, 75, false, 0),
    ] {
        let saved = session.checkpoint(&map)?.encode()?;
        let mut restored = profile.restore(
            &map,
            &xrack_game::save::SceneSave::decode(&saved)?,
            Default::default(),
        )?;
        assert_eq!(state(&session), state(&restored));
        session.step()?;
        restored.step()?;
        assert_eq!(state(&session), expected);
        assert_eq!(state(&restored), expected);
        assert_eq!(
            session.checkpoint(&map)?.state_digest()?,
            restored.checkpoint(&map)?.state_digest()?
        );
    }
    Ok(())
}

#[test]
fn named_animation_markers_use_typed_signals_in_aot_and_interpreted_scripts()
-> Result<(), Box<dyn std::error::Error>> {
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(
        &studio::logic::source::Projection::parse(MARKERS)?,
        &profile,
    )?;
    let ast = xrack_compiler::parse_document(MARKERS, "markers.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "markers.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = markers_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    native.on_set_monitoring(move |state| out.borrow_mut().push(Value::Bool(state)));
    let out = a.clone();
    native.on_set_clip_speed(move |speed| out.borrow_mut().push(Value::Int(speed)));
    let out = a.clone();
    native.on_play_clip(move |name, reset| {
        assert!(reset);
        out.borrow_mut().push(Value::String(name));
    });
    let out = a.clone();
    native.on_turn_by(move |delta| {
        out.borrow_mut().push(Value::Int(delta));
        delta
    });
    for callback in ["set-monitoring", "set-clip-speed", "play-clip", "turn-by"] {
        let out = b.clone();
        live.on_mut(callback, move |args| {
            out.borrow_mut().push(args[0].clone());
            Ok((callback == "turn-by").then(|| args[0].clone()))
        })?;
    }
    native.invoke_tick(0, 100);
    live.invoke("tick", &[Value::Int(0), Value::Int(100)])?;
    for key in ["Windup", "Strike", "Recover"] {
        native.emit_animation_marker(key.into(), 2);
        live.emit_signal(
            "animation-marker",
            &[Value::String(key.into()), Value::Int(2)],
        )?;
    }
    native.emit_body_entered(4);
    live.emit_signal("body-entered", &[Value::Int(4)])?;
    native.emit_clip_finished("Swing".into(), 2);
    live.emit_signal(
        "clip-finished",
        &[Value::String("Swing".into()), Value::Int(2)],
    )?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(
        *a.borrow(),
        [
            Value::Bool(false),
            Value::Int(125),
            Value::String("Swing".into()),
            Value::Bool(true),
            Value::Int(30),
            Value::Bool(false),
            Value::Int(60),
            Value::Bool(false)
        ]
    );
    Ok(())
}

#[test]
fn timeline_edits_preview_in_isolation_and_survive_undo_rename_and_reopen()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::Studio;
    use xrack_game::atlas::Flipbook;
    use xrack_testing::{Size, UiDriver};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("timed");
    super::projects::create(&root, "empty")?;
    let mut map = WorldMap::new([16, 8], [16; 2])?;
    let actor = map.place("spawn", [96, 72])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let atlas = tmp.path().join("actions.png");
    xrack_assets::write_rgba_png(std::fs::File::create(&atlas)?, [20, 2], &[255; 160])?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let edit = |ui: &mut UiDriver<Studio>, verb: &str, n: i32| {
        ui.update(|w| w.invoke_send(format!("atlas-{verb}"), n.into(), 0., 0., 0.));
        assert!(
            !ui.component().get_failed(),
            "{verb} · {}",
            ui.component().get_notice()
        );
    };
    ui.click("tile-mode");
    ui.click("atlas-launch");
    ui.click("atlas-sprite");
    ui.update(|s| s.invoke_load_textures(vec![atlas.display().to_string()]));
    super::wait_for_import(&mut ui)?;
    edit(&mut ui, "cols", 10);
    edit(&mut ui, "frames", 10);
    edit(&mut ui, "ticks", 2);
    ui.click("atlas-apply");
    ui.click("clip-open");
    ui.click("atlas-apply");
    ui.click("clip-timing");
    assert!(
        ui.component().get_frame_timing().opened,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_frame_timing().rows.snapshot().len(), 8);
    ui.click("timing-page-next");
    assert_eq!(ui.component().get_frame_timing().index, 8);
    ui.click("timing-next");
    assert_eq!(ui.component().get_frame_timing().index, 9);
    edit(&mut ui, "frame-ticks", 7);
    edit(&mut ui, "frame-cell", 1);
    edit(&mut ui, "frame-speed", -150);
    ui.update(|s| s.set_sprite_marker("End".into()));
    ui.click("timing-play");
    assert!(
        ui.component().get_frame_timing().running,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_frame_sample().cell, 1);
    ui.update(|s| s.emit_advance_preview());
    assert_eq!(ui.component().get_frame_sample().marker, "End");
    assert_eq!(ui.component().get_frame_sample().index, 9);
    assert!(!ui.component().get_playing());
    ui.click("timing-play");
    assert!(!ui.component().get_frame_timing().running);
    ui.click("timing-prev");
    ui.click("timing-next");
    assert_eq!(
        ui.component().get_frame_timing().cell,
        9,
        "A draft must not leak from preview into a saved key"
    );
    assert!(ui.component().get_sprite_marker().is_empty());
    edit(&mut ui, "frame-ticks", 7);
    edit(&mut ui, "frame-cell", 1);
    edit(&mut ui, "frame-speed", -150);
    ui.update(|s| s.set_sprite_marker("End".into()));
    ui.click("timing-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_frame_timing().custom);
    assert_eq!(ui.component().get_frame_timing().duration, 25);
    ui.click("timing-undo");
    assert_eq!(ui.component().get_frame_timing().cell, 9);
    assert_eq!(ui.component().get_frame_timing().duration, 20);
    ui.click("timing-redo");
    assert_eq!(ui.component().get_sprite_marker(), "End");
    ui.click("timing-clear");
    assert!(!ui.component().get_frame_timing().custom);
    ui.click("timing-undo");
    assert_eq!(ui.component().get_sprite_marker(), "End");
    ui.update(|s| s.set_sprite_marker("x".repeat(65)));
    ui.click("timing-apply");
    assert!(ui.component().get_failed());
    ui.click("timing-back");
    ui.update(|s| s.set_sprite_clip_name("Retreat".into()));
    ui.click("atlas-apply");
    ui.click("atlas-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let saved = WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    let sprite = studio::play::read::<Flipbook>(&saved, actor, "Flipbook").unwrap();
    assert_eq!(sprite.speed, -150);
    assert_eq!(
        sprite.named("Retreat").unwrap().key(9).unwrap().marker,
        "End"
    );
    assert_eq!(sprite.frame(), 1);
    let (mut player, _scope) = studio::open_project(&root, true)?;
    player.invoke_action("step".into());
    assert_eq!(player.get_stamps()[0].frame, 1);
    for _ in 0..4 {
        player.invoke_action("step".into());
    }
    assert_eq!(player.get_stamps()[0].frame, 8);
    Ok(())
}

#[test]
fn frame_tools_deliver_the_same_commands_and_preview_clock_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::{Studio, TimingForm};
    use xrack_runtime::{Component, LocaleContext, RecordValue};
    use xrack_testing::{Size, UiDriver};
    let path = "crates/xrack-game-editor/ui/studio.xr";
    let mut preview = xrack_compiler::prepare_preview(
        include_str!("../../../crates/xrack-game-editor/ui/studio.xr"),
        path,
        Default::default(),
    )?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let live = program.create("Studio")?;
    let mut native = Studio::new();
    let locale = LocaleContext::default();
    native.set_locale_context(locale.clone());
    live.set_locale_context(locale.clone());
    native.set_tile_edit(true);
    native.set_atlas_open(true);
    live.set("tile-edit", Value::Bool(true))?;
    live.set("atlas-open", Value::Bool(true))?;
    let Value::Record(record) = live.get("frame-timing")? else {
        panic!("Missing timeline")
    };
    let mut fields = record
        .fields()
        .map(|(k, v)| (k.to_owned(), v.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.insert("opened".into(), Value::Bool(true));
    fields.insert("running".into(), Value::Bool(true));
    live.set(
        "frame-timing",
        Value::Record(RecordValue::new("TimingForm", fields)),
    )?;
    native.set_frame_timing(TimingForm {
        opened: true,
        running: true,
        ..Default::default()
    });
    let first = Rc::new(RefCell::new(Vec::new()));
    let second = Rc::new(RefCell::new(Vec::new()));
    let a = first.clone();
    let _native = native
        .issue()
        .connect(move |(action, n, _, _, _)| a.borrow_mut().push((action.clone(), *n)));
    let b = second.clone();
    let _live = live.connect("issue", move |args| {
        if let [Value::String(name), Value::Float(n), ..] = args {
            b.borrow_mut().push((name.clone(), *n));
        }
    })?;
    let at = Rc::new(Cell::new(0));
    let bt = Rc::new(Cell::new(0));
    let a = at.clone();
    let _x = native
        .advance_preview()
        .connect(move |_| a.set(a.get() + 1));
    let b = bt.clone();
    let _y = live.connect("advance-preview", move |_| b.set(b.get() + 1))?;
    let size = Size::new(1200., 740.);
    let mut left = UiDriver::headless(native, size);
    let mut right = UiDriver::headless(live, size);
    for lang in ["en-US", "zh-CN"] {
        locale.set_locale(lang)?;
        left.update(|_| {});
        right.update(|_| {});
        let label = left.node("timing-title").text("text").unwrap().to_owned();
        assert!(!label.is_empty());
        assert_eq!(
            right.node("timing-title").text("text"),
            Some(label.as_str())
        );
        for id in ["timing-next", "timing-prev", "timing-play", "timing-apply"] {
            left.click(id);
            right.click(id);
        }
        for _ in 0..3 {
            left.advance_frame(std::time::Duration::from_millis(20));
            right.advance_frame(std::time::Duration::from_millis(20));
        }
    }
    assert_eq!(*first.borrow(), *second.borrow());
    assert_eq!(
        first
            .borrow()
            .iter()
            .filter(|(name, _)| name.starts_with("atlas-frame-"))
            .count(),
        8
    );
    assert_eq!(at.get(), bt.get());
    assert!(at.get() >= 5);
    Ok(())
}

#[test]
fn wave_commands_and_scoped_recycle_match_aot_and_live() -> Result<(), Box<dyn std::error::Error>> {
    let inputs = [
        ("wave.xr", include_str!("../samples/wave.xr")),
        ("EntityRef.xr", include_str!("../samples/EntityRef.xr")),
        ("WaveGrid.xr", include_str!("../samples/WaveGrid.xr")),
        ("kit.json", include_str!("../samples/kit.json")),
    ];
    let dir = tempfile::tempdir()?;
    for (path, body) in inputs {
        std::fs::write(dir.path().join(path), body)?;
    }
    let kit = studio::logic::kit::Kit::load(dir.path())?;
    let dest = dir.path().join("published");
    kit.publish(&dest)?;
    assert!(kit.publish(&dest).is_err());
    let installed = studio::logic::kit::Kit::load(&dest)?;
    let mut settings = xrack_game::campaign::GameSettings::default();
    let levels = xrack_game::scenes::SceneCatalog::default();
    installed.install_resources(&mut settings, &levels)?;
    assert_eq!(settings.offer("blade")?.item, 42);
    let previous = settings.clone();
    assert!(installed.install_resources(&mut settings, &levels).is_err());
    assert_eq!(settings, previous);
    let text = installed.actors()["wave"].as_str();
    let ast = xrack_compiler::parse_document(text, "wave.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "wave.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = wave_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::<Vec<Value>>::new()));
    let b = Rc::new(RefCell::new(Vec::<Vec<Value>>::new()));
    let out = a.clone();
    native.on_spawn_tree(move |x, y| out.borrow_mut().push(vec![Value::Int(x), Value::Int(y)]));
    native.on_tree_count(|| 20);
    native.on_tree_at(|i| wave_ui::EntityRef { id: 100 + i });
    let out = a.clone();
    native.on_recycle_instance(move |id| out.borrow_mut().push(vec![Value::Int(id.id)]));
    for name in ["spawn-tree", "recycle-instance"] {
        let out = b.clone();
        live.on_mut(name, move |args| {
            let values = if let [Value::Record(r)] = args {
                vec![r.field("id").unwrap().clone()]
            } else {
                args.to_vec()
            };
            out.borrow_mut().push(values);
            Ok(None)
        })?;
    }
    live.on_mut("tree-count", |_| Ok(Some(Value::Int(20))))?;
    live.on_mut("tree-at", |args| {
        assert_eq!(args, [Value::Int(1)]);
        Ok(Some(studio::logic::ports::from_host(
            xrack_ecs::Scalar::EntityRef(xrack_ecs::EntityRef::new(101)),
        )))
    })?;
    for frame in 1..=3 {
        native.invoke_tick(frame, 100);
        live.invoke("tick", &[Value::Int(frame), Value::Int(100)])?;
    }
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(a.borrow().len(), 21);
    assert_eq!(a.borrow()[20], [Value::Int(101)]);
    let profile = studio::GameProfile::new()?;
    let mut map = WorldMap::new([32, 32], [100; 2])?;
    let enemy = map.place("enemy", [100, 100])?;
    let spawn = map.place("spawn", [30, 30])?;
    let location = xrack_ecs::EntityRef::new(spawn);
    assert!(
        installed
            .attach("wave", location, &mut map, &profile)
            .is_err()
    );
    assert!(
        map.scene
            .components(spawn)
            .is_none_or(|m| !m.contains_key("XRack"))
    );
    map.set_components(
        spawn,
        [(
            "TreeSpawner".to_owned(),
            xrack_ecs::Inspection::collect(&studio::play::TreeSpawner::new(enemy)).stored,
        )]
        .into(),
    )?;
    installed.attach("wave", location, &mut map, &profile)?;
    assert!(
        installed
            .attach("wave", location, &mut map, &profile)
            .is_err()
    );
    let mut game = profile.start(&map, Default::default())?;
    game.step()?;
    let handles = game.spawned_trees(spawn);
    assert_eq!(handles.len(), 20);
    let mut restored = game.fork(&map)?;
    for s in [&mut game, &mut restored] {
        s.step()?;
        s.step()?;
        assert_eq!(s.spawned_trees(spawn).len(), 19);
        assert!(s.resolve_tree(handles[1]).is_none());
        assert!(s.recycle_tree(handles[1]).is_err());
        assert!(s.resolve_tree(handles[0]).is_some());
    }
    assert_eq!(
        game.checkpoint(&map)?.state_digest()?,
        restored.checkpoint(&map)?.state_digest()?
    );
    Ok(())
}
