use super::*;

#[test]
fn flat_tiles_use_saved_gameplay_terrain_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::terrain::Surface;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("flat");
    projects::create(&root, "empty")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tile-mode");
    ui.click("tile-kind");
    ui.click("tile-box-tool");
    drag(&mut ui, [566., 350.], [639., 395.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_has_terrain());
    ui.click("undo");
    assert!(!ui.component().get_has_terrain());
    ui.click("redo");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    let terrain = saved.scene.terrain.as_ref().unwrap();
    assert_eq!(terrain.surface([0., 0.]), Surface::Water);
    assert_eq!(terrain.surfaces()[0], Surface::Grass);
    drop((ui, scope));
    let (mut fresh, _scope) = studio::open_project(&root, false)?;
    fresh.invoke_action("flat".into());
    assert!(fresh.get_has_terrain());
    assert_eq!(fresh.get_tile_columns(), i64::from(saved.tiles[0]));
    Ok(())
}

#[test]
fn atlas_edits_survive_undo_play_and_relocated_package() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{atlas::Flipbook, map::WorldMap};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    let id = map.place("spawn", [192, 128])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let png = tmp.path().join("sheet.png");
    let colors = [
        [55, 135, 105, 255],
        [101, 82, 60, 255],
        [85, 92, 120, 255],
        [195, 165, 89, 255],
        [45, 107, 155, 255],
        [164, 102, 57, 255],
        [250, 171, 48, 255],
        [206, 90, 47, 255],
    ];
    let mut pixels = vec![];
    for y in 0..32 {
        for x in 0..64 {
            pixels.extend(colors[(y / 16) * 4 + x / 16]);
        }
    }
    xrack_assets::write_rgba_png(std::fs::File::create(&png)?, [64, 32], &pixels)?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tile-mode");
    ui.click("atlas-launch");
    assert!(
        ui.component().get_atlas_open(),
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_load_textures(vec![png.display().to_string()]));
    wait_for_import(&mut ui)?;
    let form = ui.component().get_atlas_form();
    assert_eq!(
        (form.w, form.h),
        (64, 32),
        "{}",
        ui.component().get_notice()
    );
    let cmd = |driver: &mut UiDriver<Studio>, verb: &str, a: f64, b: f64| {
        driver.update(|s| s.invoke_send(verb.into(), a, b, 0., 0.));
    };
    cmd(&mut ui, "atlas-cols", 3., 0.);
    cmd(&mut ui, "atlas-apply", 0., 0.);
    assert!(ui.component().get_failed());
    assert!(!ui.component().get_has_terrain());
    cmd(&mut ui, "atlas-cols", 4., 0.);
    cmd(&mut ui, "atlas-rows", 2., 0.);
    let atlas = ui.bounds("atlas-pick");
    let cell = [
        atlas.x + atlas.width * 0.844,
        atlas.y + atlas.height * 0.218,
    ];
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Touch,
            contact: 44,
            button: ContactButton::Primary,
            phase,
            at: cell,
        })?;
    }
    assert_eq!(ui.component().get_atlas_form().first, 3);
    ui.click("atlas-apply");
    assert!(
        ui.component().get_has_art(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("atlas-e");
    ui.click("atlas-w");
    cmd(&mut ui, "atlas-pick", 23., 27.);
    ui.click("atlas-apply");
    assert!(
        ui.component().get_atlas_form().assigned,
        "{}",
        ui.component().get_notice()
    );
    let rules = tmp.path().join("water.xratlas");
    let preset = |driver: &mut UiDriver<Studio>, save: bool, path: &std::path::Path| {
        driver.update(|s| s.emit_artwork_file(save, path.display().to_string()))
    };
    preset(&mut ui, true, &rules);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let bytes = std::fs::read(&rules)?;
    preset(&mut ui, true, &rules);
    assert!(ui.component().get_failed());
    assert_eq!(std::fs::read(&rules)?, bytes);
    ui.click("atlas-remove");
    assert!(!ui.component().get_atlas_form().assigned);
    preset(&mut ui, false, &rules);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("atlas-e");
    ui.click("atlas-w");
    assert!(ui.component().get_atlas_form().assigned);
    ui.click("atlas-sprite");
    preset(&mut ui, false, &rules);
    assert!(ui.component().get_failed());
    cmd(&mut ui, "atlas-pick", 37., 23.);
    cmd(&mut ui, "atlas-frames", 2., 0.);
    cmd(&mut ui, "atlas-ticks", 2., 0.);
    ui.click("atlas-flip");
    ui.click("atlas-follow");
    cmd(&mut ui, "atlas-zoom", 175., 0.);
    ui.click("atlas-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let clip = tmp.path().join("runner.xratlas");
    preset(&mut ui, true, &clip);
    assert!(clip.is_file(), "{}", ui.component().get_notice());
    ui.click("atlas-close");
    let stamp = |driver: &UiDriver<Studio>| driver.component().get_stamps()[0].clone();
    assert_eq!(stamp(&ui).actor, i64::from(id));
    assert_eq!(stamp(&ui).frame, 6);
    assert!(stamp(&ui).mirror);
    ui.click("undo");
    assert_eq!(stamp(&ui).frame, -1);
    ui.click("redo");
    assert_eq!(stamp(&ui).frame, 6);
    drag(&mut ui, [451., 385.], [750., 385.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let cells = ui.component().get_floor_cells();
    assert_eq!(cells.len(), 24 * 16);
    assert_eq!(cells[8 * 24 + 12], 5);
    assert_eq!(cells[0], 0);
    ui.click("content-drawer");
    ui.update(|s| {
        s.set_content_filter(5);
        s.invoke_action("content-search".into());
    });
    let cards = ui.component().get_content_items();
    assert_eq!(cards.len(), 1);
    assert_eq!((cards[0].pixel_w, cards[0].pixel_h), (64, 32));
    assert_eq!(ui.component().get_use_count(), 1);
    ui.click("view-references");
    let refs = ui.component().get_usage_rows();
    assert_eq!(
        refs.iter().map(|r| r.object).collect::<Vec<_>>(),
        [0, i64::from(id)]
    );
    ui.update(|s| s.invoke_follow_reference(0));
    assert!(!ui.component().get_preview());
    assert!(!ui.component().get_drawer());
    ui.click("content-drawer");
    drag_payload(&mut ui, [230., 518.], [600., 370.]);
    assert!(
        ui.component().get_atlas_open(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_atlas_form().sprite);
    assert_eq!(ui.component().get_atlas_form().actor, i64::from(id));
    let before = ui.component().model_stamps().row_key(0);
    ui.click("atlas-flip");
    ui.click("atlas-apply");
    assert!(!stamp(&ui).mirror);
    preset(&mut ui, false, &clip);
    assert!(stamp(&ui).mirror);
    assert!(ui.component().get_atlas_form().follow);
    assert_eq!(ui.component().model_stamps().row_key(0), before);
    ui.click("atlas-close");
    ui.click("content-drawer");
    ui.click("image-tiles");
    assert!(ui.component().get_atlas_open());
    assert!(!ui.component().get_atlas_form().sprite);
    ui.click("atlas-close");
    let old = std::fs::read(&png)?;
    xrack_assets::write_rgba_png(std::fs::File::create(&png)?, [7, 2], &[0; 56])?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(ui.component().get_failed());
    assert_eq!(stamp(&ui).frame, 6);
    std::fs::write(&png, old)?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let packed = tmp.path().join("packed");
    studio::build_project(&root, &packed, false)?;
    let relocated = tmp.path().join("relocated");
    std::fs::rename(packed, &relocated)?;
    std::fs::remove_file(png)?;
    std::fs::rename(root, tmp.path().join("old"))?;
    let (mut playing, _scope) = studio::open_project(&relocated, true)?;
    assert!(playing.get_playing() && !playing.get_preview());
    assert_eq!(playing.get_board_zoom(), 1.75);
    assert_eq!(playing.get_floor_cells(), cells);
    assert_eq!(playing.get_stamps()[0].frame, 6);
    for _ in 0..2 {
        playing.invoke_action("step".into());
    }
    assert_eq!(playing.get_stamps()[0].frame, 7);
    let release =
        studio::player::PlayerProject::open_streaming(&relocated, studio::GameProfile::new()?)?;
    std::fs::create_dir(tmp.path().join("saves"))?;
    let staged = release.start(0, &tmp.path().join("saves"))?;
    assert!(staged.assets().images.contains_key("sheet.png.xrtex"));
    let session = &staged.simulation.session;
    let visual = session
        .runtime
        .app
        .world
        .get::<Flipbook>(session.entity(id).unwrap())
        .unwrap();
    assert_eq!(visual.frame(), 6);
    assert!(visual.mirror);
    if let Some(path) = std::env::var_os("XRACK_ATLAS_CAPTURE") {
        studio::build_project(
            &relocated,
            &std::path::PathBuf::from(path).join("atlas.xrgame"),
            false,
        )?;
    }
    Ok(())
}

#[test]
fn sprite_actor_nested_reads_and_lazy_calls_match_native_and_interpreted_execution()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use studio::logic::source::Projection;
    let source = include_str!("../samples/flipbook.xr");
    let projection = Projection::parse(source)?;
    assert_eq!(projection.requests.len(), 1);
    assert_eq!(projection.requests[0].full_name(), "Appearance.scale");
    let angle = &projection.nodes[3];
    assert_eq!(
        &source[angle.inputs[0].text.clone()],
        "frame > 5 ? root.turn-by(5) : root.turn-by(root.sprite-frame())"
    );
    assert_eq!(angle.inputs[0].links, vec![(0, 0)]);
    assert!(projection.extract(3, "invalid-pure").is_err());
    let edit = projection.replace(3, &[(0, "root.turn-by(Math.max(1, frame))")])?;
    assert_eq!(Projection::parse(&edit)?.requests.len(), 1);
    for bad in [
        "root.drive.emit(2, 0)",
        "root.play-sprite(0, 1)",
        "root.not-declared(0)",
        "root.read-int(frame, \"scale\")",
        "@image-url(\"hidden.png\")",
    ] {
        assert!(
            Projection::parse(&source.replace("root.sprite-frame()", bad)).is_err(),
            "{bad}"
        );
    }
    let doc = xrack_compiler::parse_document(source, "actor.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "actor.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = flipbook_ui::ActorLogic::new();
    let first = Rc::new(RefCell::new(vec![]));
    let second = Rc::new(RefCell::new(vec![]));
    let a = first.clone();
    native.on_sprite_frame(move || {
        a.borrow_mut().push("frame".to_owned());
        3
    });
    let a = first.clone();
    native.on_read_int(move |owner, path| {
        a.borrow_mut().push(format!("{owner}.{path}"));
        325
    });
    let a = first.clone();
    native.on_turn_by(move |n| {
        a.borrow_mut().push(format!("turn {n}"));
        n + 1
    });
    let a = first.clone();
    native.on_play_sprite(move |n, m| a.borrow_mut().push(format!("play {n} {m}")));
    let a = first.clone();
    let _a = native
        .pose()
        .connect(move |(angle, scale)| a.borrow_mut().push(format!("pose {angle} {scale}")));
    let b = second.clone();
    live.on_mut("sprite-frame", move |_| {
        b.borrow_mut().push("frame".to_owned());
        Ok(Some(Value::Int(3)))
    })?;
    let b = second.clone();
    live.on_mut("read-int", move |args| {
        let [Value::String(owner), Value::String(path)] = args else {
            panic!("Unexpected read")
        };
        b.borrow_mut().push(format!("{owner}.{path}"));
        Ok(Some(Value::Int(325)))
    })?;
    let b = second.clone();
    live.on_mut("turn-by", move |args| {
        let [Value::Int(n)] = args else {
            panic!("Unexpected turn")
        };
        b.borrow_mut().push(format!("turn {n}"));
        Ok(Some(Value::Int(n + 1)))
    })?;
    let b = second.clone();
    live.on_mut("play-sprite", move |args| {
        let [Value::Int(n), Value::Int(m)] = args else {
            panic!("Unexpected sprite")
        };
        b.borrow_mut().push(format!("play {n} {m}"));
        Ok(None)
    })?;
    let b = second.clone();
    let _b = live.connect("pose", move |args| {
        let [Value::Int(angle), Value::Int(scale)] = args else {
            panic!("Unexpected pose")
        };
        b.borrow_mut().push(format!("pose {angle} {scale}"));
    })?;
    for (frame, hp) in [(1, 0), (2, 1), (6, 1)] {
        native.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    native.emit_sprite_finished(3);
    live.emit_signal("sprite-finished", &[Value::Int(3)])?;
    assert_eq!(*first.borrow(), *second.borrow());
    assert_eq!(
        *first.borrow(),
        [
            "frame",
            "Appearance.scale",
            "frame",
            "turn 3",
            "pose 4 300",
            "frame",
            "Appearance.scale",
            "turn 5",
            "pose 6 300",
            "play 0 2"
        ]
    );
    Ok(())
}

#[test]
fn gameplay_table_batches_visible_fields_and_casts_only_in_a_copy()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("game");
    projects::create(&root, "arena")?;
    let path = root.join("arena.xrscene");
    let before = std::fs::read(&path)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("open-data");
    assert!(
        ui.component().get_tuning_open(),
        "{}",
        ui.component().get_notice()
    );
    let table = ui.component().get_tuning();
    assert_eq!(table.component_name, "Attributes");
    assert_eq!(table.actor, 1);
    assert_eq!(table.field, "health");
    assert_eq!(table.batch, 3);
    let cmd = |u: &mut UiDriver<Studio>, name: &str, index: i64, text: &str| {
        u.update(|s| s.invoke_data_action(name.into(), index, text.into()))
    };
    let values = |u: &UiDriver<Studio>| {
        u.component()
            .get_tuning()
            .cells
            .snapshot()
            .into_iter()
            .filter(|c| c.path == "health")
            .map(|c| c.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(values(&ui), ["180", "180", "85"]);
    ui.click("data-skill");
    let sim = ui.component().get_tuning();
    assert!(sim.reading, "{}", ui.component().get_notice());
    assert_eq!(sim.target, 2);
    assert!(sim.damage > 0 && sim.casts > 0 && sim.health < 180);
    assert!(!ui.component().get_dirty());
    assert!(!ui.component().get_playing());
    ui.click("data-dismiss");
    cmd(&mut ui, "filter", 0, "ward");
    assert_eq!(ui.component().get_tuning().batch, 1);
    cmd(&mut ui, "set", 0, "99");
    assert_eq!(values(&ui), ["99"]);
    cmd(&mut ui, "filter", 0, "");
    cmd(&mut ui, "fill", 0, "230");
    assert_eq!(values(&ui), ["230", "230", "230"]);
    cmd(&mut ui, "fill", 0, "100001");
    assert!(ui.component().get_failed());
    assert_eq!(values(&ui), ["230", "230", "230"]);
    ui.click("data-undo");
    assert_eq!(values(&ui), ["180", "180", "99"]);
    ui.click("data-redo");
    assert_eq!(values(&ui), ["230", "230", "230"]);
    cmd(&mut ui, "sort", 2, "");
    assert_eq!(ui.component().get_tuning().actors.snapshot()[0].key, 3);
    let skill = ui
        .component()
        .get_tuning()
        .types
        .snapshot()
        .iter()
        .find(|i| i.label == "Skill")
        .unwrap()
        .key;
    cmd(&mut ui, "type", skill, "");
    assert_eq!(ui.component().get_tuning().field, "strength");
    cmd(&mut ui, "set", 0, "57");
    assert_eq!(std::fs::read(&path)?, before);
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(path)?)?;
    for id in 1..=3 {
        assert_eq!(
            saved.scene.components(id).unwrap()["Attributes"]["health"],
            "230"
        );
    }
    assert_eq!(
        saved.scene.components(1).unwrap()["Skill"]["strength"],
        "57"
    );
    Ok(())
}

#[test]
fn dialogue_branch_editor_preview_and_player_follow_the_same_outcomes()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("story");
    projects::create(&dir, "arena")?;
    let (app, guard) = studio::open_project(&dir, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("open-data");
    ui.click("data-story");
    assert!(
        ui.component().get_story_open(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("story-branch");
    ui.update(|s| {
        s.set_story_line("Which trail should we take?".into());
        s.set_story_accept("River".into());
        s.set_story_decline("Ridge".into());
    });
    ui.click("story-apply");
    assert_eq!(
        ui.component().get_story().beats.len(),
        3,
        "{}",
        ui.component().get_notice()
    );
    let first = ui.component().get_story().beats.snapshot()[0].clone();
    assert_eq!((first.next, first.other), (2, 3));
    ui.update(|s| s.set_story_jump(3));
    ui.click("story-apply");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_story().beats.snapshot()[0].next, 2);
    for (index, line) in [
        (1, "The river crossing is clear."),
        (2, "There is a trail above the fog."),
    ] {
        ui.update(|s| s.invoke_data_action("story-pick".into(), index, String::new()));
        ui.update(|s| {
            s.set_story_line(line.into());
            s.set_story_delay(5);
        });
        ui.click("story-apply");
        assert!(
            !ui.component().get_failed(),
            "{}",
            ui.component().get_notice()
        );
    }
    ui.click("story-undo");
    assert_eq!(
        ui.component().get_story().beats.snapshot()[2].label,
        "Ridge"
    );
    ui.click("story-redo");
    let mut previews = vec![];
    for action in ["story-accept", "story-decline"] {
        ui.click("story-preview");
        assert_eq!(
            ui.component().get_story().playing,
            "Which trail should we take?"
        );
        ui.click(action);
        let actual = ui.component().get_story().playing;
        previews.push(actual.clone());
        ui.update(|s| s.invoke_data_action("story-yes".into(), 0, String::new()));
        assert!(ui.component().get_failed());
        assert_eq!(ui.component().get_story().playing, actual);
        ui.click("story-continue");
        assert!(ui.component().get_story().ended);
        ui.click("story-preview");
    }
    assert_eq!(
        previews,
        [
            "The river crossing is clear.",
            "There is a trail above the fog."
        ]
    );
    ui.click("story-back");
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, guard));
    let packed = tmp.path().join("release");
    studio::build_project(&dir, &packed, false)?;
    for (verb, line) in ["choice-yes", "choice-no"].into_iter().zip(previews) {
        let (mut game, _scope) = studio::open_project(&packed, true)?;
        game.invoke_action("tick".into());
        assert_eq!(game.get_dialogue_text(), "Which trail should we take?");
        assert_eq!(game.get_dialogue_yes(), "River");
        game.invoke_send(verb.into(), 1., 0., 0., 0.);
        game.invoke_action("tick".into());
        assert_eq!(game.get_dialogue_text(), line);
        assert!(game.get_dialogue_no().is_empty());
        for _ in 0..5 {
            game.invoke_action("tick".into());
        }
        assert!(game.get_dialogue_text().is_empty());
    }
    if let Some(out) = std::env::var_os("XRACK_STORY_CAPTURE") {
        studio::build_project(
            &dir,
            &std::path::PathBuf::from(out).join("Story.xrgame"),
            false,
        )?;
    }
    Ok(())
}

#[test]
fn sound_controls_and_completion_match_both_actor_hosts() -> Result<(), Box<dyn std::error::Error>>
{
    use std::{cell::RefCell, rc::Rc};
    let source = include_str!("../samples/sound.xr");
    studio::logic::source::Projection::parse(source)?;
    let doc = xrack_compiler::parse_document(source, "sound.xr", None)?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&doc, "sound.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = sound_actor_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::<i64>::new()));
    let b = Rc::new(RefCell::new(Vec::<i64>::new()));
    let out = a.clone();
    native.on_play_sound(move || out.borrow_mut().push(1));
    let out = a.clone();
    native.on_stop_sound(move || out.borrow_mut().push(4));
    let out = a.clone();
    native.on_sound_frame(move || {
        out.borrow_mut().push(10);
        960
    });
    let out = a.clone();
    native.on_pause_sound(move |paused| out.borrow_mut().push(if paused { 2 } else { 3 }));
    let out = a.clone();
    native.on_turn_by(move |angle| {
        out.borrow_mut().push(angle);
        angle
    });
    let out = b.clone();
    live.on_mut("play-sound", move |_| {
        out.borrow_mut().push(1);
        Ok(None)
    })?;
    let out = b.clone();
    live.on_mut("stop-sound", move |_| {
        out.borrow_mut().push(4);
        Ok(None)
    })?;
    let out = b.clone();
    live.on_mut("sound-frame", move |_| {
        out.borrow_mut().push(10);
        Ok(Some(Value::Int(960)))
    })?;
    let out = b.clone();
    live.on_mut("pause-sound", move |args| {
        let [Value::Bool(paused)] = args else {
            panic!("Expected pause flag")
        };
        out.borrow_mut().push(if *paused { 2 } else { 3 });
        Ok(None)
    })?;
    let out = b.clone();
    live.on_mut("turn-by", move |args| {
        let [Value::Int(angle)] = args else {
            panic!("Expected rotation")
        };
        out.borrow_mut().push(*angle);
        Ok(Some(Value::Int(*angle)))
    })?;
    for (frame, hp) in [(0, 100), (1, 100), (2, 100), (3, 100), (4, 100), (5, 0)] {
        native.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    native.emit_sound_finished();
    live.emit_signal("sound-finished", &[])?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(*a.borrow(), [1, 10, 2, 3, 4, 15]);
    Ok(())
}

#[test]
fn sound_assets_attach_undo_relocate_and_restore_on_the_sample_clock()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::play::AudioMode;
    use xrack_game::{audio::SoundSource, content::mix::Mixer, map::WorldMap};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("project");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    let id = map.place("spawn", [192, 128])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let wave = tmp.path().join("beep.wav");
    let bad = tmp.path().join("broken.wav");
    let frames = vec![[0.5, 0.25]; 2400];
    let bytes = Mixer::new(48000, 4, 4)?.wave(&frames)?;
    std::fs::write(&wave, &bytes)?;
    std::fs::write(&bad, b"missing waveform")?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("content-drawer");
    ui.update(|s| {
        s.set_content_filter(6);
        s.invoke_action("content-search".into());
    });
    let input = wave.display().to_string();
    ui.update(|s| s.invoke_load_sounds(vec![input.clone(), bad.display().to_string()]));
    wait_for_import(&mut ui)?;
    assert!(ui.component().get_failed());
    assert!(ui.component().get_content_items().is_empty());
    ui.update(|s| s.invoke_load_sounds(vec![input]));
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_content_is_sound());
    assert_eq!(ui.component().get_content_duration(), 50);
    assert_eq!(ui.component().get_content_wave().matches('M').count(), 80);
    assert_eq!(ui.component().get_content_items().len(), 1);
    assert_eq!(ui.component().get_use_count(), 0);
    ui.click("sound-attach");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_drawer());
    ui.click("undo");
    ui.click("content-drawer");
    assert_eq!(ui.component().get_use_count(), 0);
    drag_payload(&mut ui, [230., 518.], [600., 370.]);
    assert!(
        !ui.component().get_drawer(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("content-drawer");
    assert_eq!(ui.component().get_use_count(), 1);
    ui.click("view-references");
    let uses = ui.component().get_usage_rows();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].object, i64::from(id));
    ui.update(|s| s.invoke_follow_reference(0));
    std::fs::write(&wave, b"truncated")?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(ui.component().get_failed());
    ui.click("content-drawer");
    assert_eq!(ui.component().get_content_duration(), 50);
    ui.click("close-drawer");
    std::fs::write(&wave, bytes)?;
    ui.update(|s| s.invoke_action("refresh-assets".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let packed = tmp.path().join("packed");
    studio::build_project(&root, &packed, false)?;
    std::fs::remove_file(wave)?;
    std::fs::rename(root, tmp.path().join("old"))?;
    let relocated = tmp.path().join("relocated");
    std::fs::rename(packed, &relocated)?;
    let release =
        studio::player::PlayerProject::open_streaming(&relocated, studio::GameProfile::new()?)?;
    let saves = tmp.path().join("saves");
    std::fs::create_dir(&saves)?;
    let mut game = release.start(0, &saves)?;
    assert_eq!(game.assets().sounds.len(), 1);
    assert!(game.assets().meshes.is_empty());
    let cursor = |s: &studio::play::Session| {
        s.runtime
            .app
            .world
            .get::<SoundSource>(s.entity(id).unwrap())
            .unwrap()
            .cursor
    };
    game.simulation.session.audio_mode(AudioMode::Capture);
    game.simulation.session.step()?;
    assert_eq!(cursor(&game.simulation.session), 960);
    let signal = game.simulation.session.audio_frames();
    assert_eq!(signal.len(), 960);
    assert!(signal.iter().all(|[l, r]| *l > 0.2 && l == r));
    game.suspend()?;
    assert!(game.simulation.session.audio_frames().is_empty());
    let mut replay = release.start(0, &saves)?;
    assert_eq!(cursor(&replay.simulation.session), 960);
    game.resume();
    replay.simulation.session.audio_mode(AudioMode::Capture);
    for expected in [1920, 2400, 2400] {
        for sample in [&mut game, &mut replay] {
            sample.simulation.session.step()?;
            assert_eq!(cursor(&sample.simulation.session), expected);
        }
        assert_eq!(
            game.simulation.session.audio_frames(),
            replay.simulation.session.audio_frames()
        );
    }
    assert!(
        game.simulation
            .session
            .audio_frames()
            .iter()
            .all(|pair| *pair == [0.; 2])
    );
    Ok(())
}

#[test]
fn art_planes_transform_paint_and_stay_separate_from_gameplay_terrain()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{map::WorldMap, terrain::Surface};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("studio");
    projects::create(&root, "empty")?;
    let mut map = WorldMap::new([24, 16], [16; 2])?;
    map.place("spawn", [192, 128])?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let path = tmp.path().join("paint.png");
    xrack_assets::write_rgba_png(std::fs::File::create(&path)?, [4, 2], &[250; 32])?;
    let (mut app, scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let edit = |ui: &mut UiDriver<Studio>, action: &str, n: i32| {
        ui.update(|s| s.invoke_send(action.into(), n.into(), 0., 0., 0.));
        assert!(
            !ui.component().get_failed(),
            "{} · {action}",
            ui.component().get_notice()
        );
    };
    ui.click("tile-mode");
    ui.click("art-manager");
    assert!(
        ui.component().get_atlas_form().art,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_load_textures(vec![path.display().to_string()]));
    wait_for_import(&mut ui)?;
    edit(&mut ui, "atlas-cols", 2);
    edit(&mut ui, "atlas-first", 1);
    ui.update(|s| s.set_art_name("Leaves".into()));
    ui.click("art-turn");
    ui.click("art-plane");
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_art_target(),
        "Leaves",
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_art_bits(), 6);
    assert!(ui.component().get_under_art().is_empty());
    assert_eq!(ui.component().get_over_art().len(), 1);
    ui.click("tile-box-tool");
    drag(&mut ui, [580., 350.], [640., 410.])?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let cell = 8 * 24 + 12;
    let layer = ui.component().get_over_art()[0].clone();
    assert_eq!(layer.cells.snapshot()[cell], 1);
    assert_eq!(layer.transforms.snapshot()[cell], 6);
    let key = layer.cells.row_key(0);
    ui.click("undo");
    assert_eq!(ui.component().get_over_art()[0].cells.snapshot()[cell], -1);
    ui.click("redo");
    assert_eq!(ui.component().get_over_art()[0].cells.row_key(0), key);
    assert_eq!(ui.component().get_over_art()[0].cells.snapshot()[cell], 1);
    ui.click("art-rotate");
    assert_eq!(ui.component().get_art_bits(), 3);
    ui.click("art-eraser");
    ui.click("tile-stroke-tool");
    drag(&mut ui, [612., 385.], [613., 385.])?;
    assert_eq!(ui.component().get_over_art()[0].cells.snapshot()[cell], -1);
    ui.click("undo");
    ui.click("art-manager");
    ui.click("art-lock");
    ui.click("atlas-apply");
    assert!(ui.component().get_art_readonly());
    edit(&mut ui, "atlas-open", 0);
    ui.click("art-new");
    ui.update(|s| s.set_art_name("Leaves".into()));
    ui.click("atlas-apply");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_art_count(), 1);
    ui.update(|s| s.set_art_name("Path".into()));
    edit(&mut ui, "atlas-layer-order", 1);
    edit(&mut ui, "atlas-cols", 2);
    edit(&mut ui, "atlas-layer-opacity", 55);
    ui.click("atlas-apply");
    assert_eq!(
        ui.component().get_art_count(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert!((ui.component().get_under_art()[0].alpha - 0.55).abs() < 1e-6);
    ui.click("tile-fill-tool");
    drag(&mut ui, [612., 384.], [613., 385.])?;
    assert!(
        ui.component().get_under_art()[0]
            .cells
            .snapshot()
            .iter()
            .all(|&v| v == 0)
    );
    ui.click("art-manager");
    ui.click("art-show");
    ui.click("atlas-apply");
    assert!(ui.component().get_under_art().is_empty());
    ui.click("undo");
    assert_eq!(ui.component().get_under_art().len(), 1);
    ui.click("content-drawer");
    ui.update(|s| {
        s.set_content_filter(5);
        s.invoke_action("content-search".into());
    });
    ui.click("view-references");
    let rows = ui.component().get_usage_rows();
    assert_eq!(
        rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
        ["Path", "Leaves"]
    );
    ui.update(|s| s.invoke_follow_reference(1));
    assert_eq!(ui.component().get_art_target(), "Leaves");
    assert!(ui.component().get_art_readonly());
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, scope));
    let map = WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    assert!(
        map.scene
            .terrain
            .as_ref()
            .unwrap()
            .surfaces()
            .iter()
            .all(|&s| s == Surface::Grass)
    );
    assert_eq!(map.scene.tile_layers[0].id(), "Path");
    assert!(map.scene.tile_layers[1].locked);
    let export = tmp.path().join("relocated");
    studio::build_project(&root, &export, false)?;
    std::fs::remove_file(&path)?;
    let (player, _scope) = studio::open_project(&export, true)?;
    assert!(player.get_playing() && !player.get_preview());
    assert_eq!(player.get_over_art()[0].transforms.snapshot()[cell], 6);
    assert_eq!(player.get_under_art()[0].cells.snapshot().len(), 24 * 16);
    Ok(())
}

#[test]
fn named_sprite_actor_runs_the_same_callbacks_and_events_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, rc::Rc};
    use studio::play::Appearance;
    use xrack_ecs::Inspection;
    use xrack_game::{
        atlas::{Flipbook, Grid, Playback, SpriteClip, Strip},
        map::WorldMap,
    };
    let source = include_str!("../samples/clips.xr");
    let projection = studio::logic::source::Projection::parse(source)?;
    let profile = studio::GameProfile::new()?;
    studio::logic::host::check(&projection, &profile)?;
    let ast = xrack_compiler::parse_document(source, "clips.xr", Some(&[]))?;
    let (module, _) = xrack_compiler::prepare_runtime_module(&ast, "clips.xr", Some(&[]))?;
    let live = xrack_interpreter::Program::from_module(&module)?.create("ActorLogic")?;
    let mut native = clips_ui::ActorLogic::new();
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let trace = a.clone();
    native.on_play_clip(move |name, restart| trace.borrow_mut().push(format!("{name} {restart}")));
    native.on_active_clip(|| "Cast".into());
    native.on_has_clip(|name| matches!(name.as_str(), "Idle" | "Cast"));
    let trace = a.clone();
    native.on_turn_by(move |degree| {
        trace.borrow_mut().push(format!("turn {degree}"));
        degree
    });
    let trace = b.clone();
    live.on_mut("play-clip", move |args| {
        let [Value::String(name), Value::Bool(restart)] = args else {
            panic!("Missing clip arguments")
        };
        trace.borrow_mut().push(format!("{name} {restart}"));
        Ok(None)
    })?;
    live.on_mut("active-clip", move |_| {
        Ok(Some(Value::String("Cast".into())))
    })?;
    live.on_mut("has-clip", |args| {
        let [Value::String(name)] = args else {
            panic!("Missing clip name")
        };
        Ok(Some(Value::Bool(matches!(name.as_str(), "Idle" | "Cast"))))
    })?;
    let trace = b.clone();
    live.on_mut("turn-by", move |args| {
        let [Value::Int(degree)] = args else {
            panic!("Missing degrees")
        };
        trace.borrow_mut().push(format!("turn {degree}"));
        Ok(Some(Value::Int(*degree)))
    })?;
    for (frame, hp) in [(0, 0), (0, 100), (2, 90)] {
        native.invoke_tick(frame, hp);
        live.invoke("tick", &[Value::Int(frame), Value::Int(hp)])?;
    }
    for name in ["Idle", "Cast"] {
        native.emit_clip_finished(name.into(), 3);
        live.emit_signal(
            "clip-finished",
            &[Value::String(name.into()), Value::Int(3)],
        )?;
    }
    native.emit_clip_looped("Idle".into(), 2);
    live.emit_signal(
        "clip-looped",
        &[Value::String("Idle".into()), Value::Int(2)],
    )?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(*a.borrow(), ["Cast true", "Idle true", "turn 30"]);

    // Dispatch the same code through the reflected host, including save and
    // resume between starting and finishing an attack.
    let mut map = WorldMap::new([6, 4], [16; 2])?;
    let id = map.place("spawn", [40, 16])?;
    let mut sprite = Flipbook {
        grid: Grid {
            columns: 4,
            ..Default::default()
        },
        ..Default::default()
    };
    for (name, first, mode) in [("Idle", 0, Playback::Loop), ("Cast", 2, Playback::Once)] {
        sprite.define(
            None,
            SpriteClip {
                keys: vec![],
                name: name.into(),
                strip: Strip {
                    first,
                    frames: 2,
                    ticks: 1,
                },
                mode,
            },
        )?;
    }
    let script = studio::logic::ActorSource {
        source: source.into(),
        ..Default::default()
    };
    map.set_components(
        id,
        [
            (
                "Appearance".into(),
                Inspection::collect(&Appearance::default()).stored,
            ),
            ("Flipbook".into(), Inspection::collect(&sprite).stored),
            ("XRack".into(), Inspection::collect(&script).stored),
        ]
        .into(),
    )?;
    let state = |s: &studio::play::Session| {
        let e = s.entity(id).unwrap();
        let w = &s.runtime.app.world;
        let sprite = w.get::<Flipbook>(e).unwrap();
        (
            sprite.active.clone(),
            sprite.frame(),
            w.get::<Appearance>(e).unwrap().yaw,
        )
    };
    let mut session = profile.start(&map, Default::default())?;
    assert_eq!(state(&session), ("Cast".into(), 2, 0));
    session.step()?;
    assert_eq!(state(&session), ("Cast".into(), 3, 0));
    let mut restored = session.fork(&map)?;
    for expected in [("Idle", 0, 0), ("Idle", 1, 0), ("Idle", 0, 15)] {
        session.step()?;
        restored.step()?;
        assert_eq!(state(&session), state(&restored));
        assert_eq!(state(&session), (expected.0.into(), expected.1, expected.2));
    }
    Ok(())
}

#[test]
fn action_bindings_capture_preview_conflict_and_live_save() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_game::activity::{InputActions, PadButton};
    use xrack_runtime::{EventResult, GamepadEvent, KeyEvent, Vector3D, WindowStatus};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("controls");
    projects::create(&root, "arena")?;
    let (app, guard) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let key = |ui: &mut UiDriver<Studio>, key: &str, pressed: bool| {
        ui.dispatch_focus_key(
            &KeyEvent {
                key: key.into(),
                ..Default::default()
            },
            pressed,
        )
    };
    let rows = |ui: &UiDriver<Studio>| ui.component().get_input_form().rows.snapshot();
    ui.update(|w| {
        w.publish_window_status(WindowStatus {
            active: true,
            ..Default::default()
        })
    });
    ui.click("open-data");
    ui.click("data-inputs");
    assert!(
        ui.component().get_input_open(),
        "{}",
        ui.component().get_notice()
    );
    assert!(!ui.component().get_input_form().attached);
    ui.click("action-next-actor");
    assert_eq!(ui.component().get_input_form().actor, 2);
    ui.click("action-previous-actor");
    assert_eq!(ui.component().get_input_form().actor, 1);
    ui.click("action-test");
    assert_eq!(key(&mut ui, "w", true), EventResult::Accept);
    assert_eq!(ui.component().get_input_form().move_z, -1.);
    assert!(rows(&ui)[2].held);
    ui.update(|w| w.publish_window_status(WindowStatus::default()));
    assert!(!rows(&ui)[2].held);
    ui.update(|w| {
        w.publish_window_status(WindowStatus {
            active: true,
            ..Default::default()
        })
    });
    let pad = GamepadEvent {
        device: 2,
        connected: true,
        left_stick: Vector3D::new(0.59, 0., 0.),
        buttons: 1,
        ..Default::default()
    };
    ui.update(|w| w.gamepad_changed(pad));
    assert!((ui.component().get_input_form().move_x - 0.5).abs() < 1e-8);
    assert!(rows(&ui)[4].held);
    ui.update(|w| w.gamepad_changed(GamepadEvent::disconnected(2)));
    assert!(!rows(&ui)[4].held);
    ui.click("action-test");
    assert!(!ui.component().get_dirty());
    ui.click("action-attach");
    assert!(
        ui.component().get_input_form().attached,
        "{}",
        ui.component().get_notice()
    );
    ui.click("action-primary");
    assert_eq!(key(&mut ui, "D", true), EventResult::Accept);
    assert!(ui.component().get_failed());
    assert_eq!(rows(&ui)[0].primary, "a");
    ui.click("action-swap");
    ui.click("action-primary");
    assert_eq!(key(&mut ui, "D", true), EventResult::Accept);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(rows(&ui)[0].primary, "d");
    assert_eq!(rows(&ui)[1].primary, "a");
    ui.click("action-undo");
    assert_eq!(rows(&ui)[0].primary, "a");
    ui.click("action-redo");
    assert_eq!(rows(&ui)[0].primary, "d");
    ui.click("action-alternate");
    key(&mut ui, "Escape", true);
    assert_eq!(ui.component().get_input_capture(), 0);
    assert_eq!(rows(&ui)[0].alternate, "ArrowLeft");
    ui.update(|s| s.set_input_name("dash".into()));
    ui.click("action-add");
    assert_eq!(rows(&ui)[5].name, "dash");
    ui.click("action-primary");
    key(&mut ui, "j", true);
    ui.click("action-listen");
    ui.update(|w| w.gamepad_changed(GamepadEvent { buttons: 2, ..pad }));
    assert_eq!(rows(&ui)[5].pad, 2);
    ui.click("action-direct");
    assert!(
        ui.component().get_input_form().direct,
        "{}",
        ui.component().get_notice()
    );
    ui.update(|s| s.invoke_data_action("input-speed".into(), 310, String::new()));
    assert_eq!(ui.component().get_input_form().speed, 310);
    ui.update(|s| s.invoke_data_action("input-radius".into(), -1, String::new()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_input_form().radius, 24);
    ui.click("action-undo");
    assert_eq!(ui.component().get_input_form().speed, 500);
    ui.click("action-redo");
    assert_eq!(ui.component().get_input_form().speed, 310);
    ui.click("action-back");
    ui.click("data-close");
    ui.click("all-save");
    assert!(
        !ui.component().get_dirty(),
        "{}",
        ui.component().get_notice()
    );
    drop((ui, guard));
    let saved = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let table = studio::play::read::<InputActions>(&saved, 1, "InputActions").unwrap();
    assert_eq!(table.bindings()[0].key, "d");
    assert_eq!(table.bindings()[5].button, PadButton::East);
    assert_eq!(
        studio::play::read::<xrack_game::navigation::TopDownController>(
            &saved,
            1,
            "TopDownController"
        )
        .unwrap()
        .speed,
        310
    );
    let (app, _guard) = studio::open_project(&root, true)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_movement_keys(), "W D S A");
    assert!(ui.component().get_control_guide().contains("W D S A"));
    assert_eq!(key(&mut ui, "j", true), EventResult::Accept);
    assert_eq!(key(&mut ui, "j", false), EventResult::Accept);
    Ok(())
}

#[test]
fn local_play_recording_survives_scene_switch_and_rejects_bad_input_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    use xrack_runtime::{EventResult, KeyEvent};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("actions");
    projects::create(&root, "arena")?;
    let path = root.join("arena.xrscene");
    let mut map = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let mut data = map.scene.components(1).unwrap().clone();
    data.insert("InputActions".into(), Default::default());
    data.insert("TopDownController".into(), Default::default());
    map.set_components(1, data)?;
    std::fs::write(&path, map.to_scene()?)?;
    let before = std::fs::read(&path)?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let advance = |ui: &mut UiDriver<Studio>, n: usize| {
        for _ in 0..n {
            ui.update(|s| s.invoke_action("tick".into()));
            assert!(
                !ui.component().get_failed(),
                "{}",
                ui.component().get_notice()
            );
        }
    };
    let key = |ui: &mut UiDriver<Studio>, pressed| {
        ui.dispatch_focus_key(
            &KeyEvent {
                key: "a".into(),
                ..Default::default()
            },
            pressed,
        )
    };
    ui.update(|s| s.invoke_action("play".into()));
    ui.click("take-record");
    assert!(
        ui.component().get_action_recording(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(key(&mut ui, true), EventResult::Accept);
    advance(&mut ui, 7);
    assert_eq!(key(&mut ui, false), EventResult::Accept);
    advance(&mut ui, 2);
    ui.update(|s| s.invoke_send("open-scene".into(), 0., 0., 0., 0.));
    assert!(!ui.component().get_action_replay());
    ui.update(|s| s.invoke_send("open-scene".into(), 1., 0., 0., 0.));
    assert_eq!(
        ui.component().get_action_length(),
        9,
        "{}",
        ui.component().get_notice()
    );
    let file = tmp.path().join("walk.xrreplay");
    ui.update(|s| s.emit_recording_file(true, file.display().to_string()));
    assert_eq!(studio::verify_replay(&root, &file)?, 9);
    let json = std::fs::read(&file)?;
    ui.update(|s| s.emit_recording_file(true, file.display().to_string()));
    assert!(ui.component().get_failed());
    assert_eq!(std::fs::read(&file)?, json);
    ui.click("take-play");
    advance(&mut ui, 4);
    assert_eq!(ui.component().get_play_tick(), 4);
    let guide = ui.component().get_control_guide();
    assert!(
        guide.contains('4') && guide.contains('9') && !guide.contains("W A S D"),
        "{guide}"
    );
    ui.click("take-record");
    assert!(!ui.component().get_action_replaying());
    assert!(ui.component().get_playing());
    assert_eq!(key(&mut ui, true), EventResult::Accept);
    advance(&mut ui, 2);
    let mut data: serde_json::Value = serde_json::from_slice(&json)?;
    data["channels"][0]["input"]["names"][0] = "unavailable".into();
    let bad = tmp.path().join("wrong.xrreplay");
    std::fs::write(&bad, serde_json::to_vec(&data)?)?;
    ui.update(|s| s.emit_recording_file(false, bad.display().to_string()));
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_play_tick(), 6);
    assert!(!ui.component().get_action_replaying());
    assert!(studio::verify_replay(&root, &bad).is_err());
    ui.update(|s| s.emit_recording_file(false, file.display().to_string()));
    assert!(ui.component().get_action_replaying());
    advance(&mut ui, 9);
    assert_eq!(ui.component().get_play_tick(), 9);
    assert!(ui.component().get_paused());
    assert!(!ui.component().get_action_replaying());
    assert!(!ui.component().get_dirty());
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn terrain_pattern_grid_edits_weights_order_and_undo() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{map::WorldMap, terrain::Surface};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("patterns");
    projects::create(&root, "empty")?;
    let image = tmp.path().join("coast.png");
    xrack_assets::write_rgba_png(
        std::fs::File::create(&image)?,
        [64, 16],
        &[255; 64 * 16 * 4],
    )?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tile-mode");
    ui.click("atlas-launch");
    ui.update(|app| app.invoke_load_textures(vec![image.display().to_string()]));
    wait_for_import(&mut ui)?;
    let command = |ui: &mut UiDriver<Studio>, verb: &str, n: f64| {
        ui.update(|app| app.invoke_send(verb.into(), n, 0., 0., 0.))
    };
    command(&mut ui, "atlas-cols", 4.);
    ui.click("atlas-apply");
    ui.click("atlas-pattern-open");
    let f = ui.component().get_atlas_form();
    assert!(f.advanced, "{}", ui.component().get_notice());
    for _ in 0..7 {
        ui.click("pattern-north");
    }
    ui.click("pattern-sw");
    ui.click("pattern-east");
    ui.click("pattern-east");
    command(&mut ui, "atlas-pattern-seed", 17.);
    command(&mut ui, "atlas-first", 1.);
    command(&mut ui, "atlas-pattern-weight", 3.);
    ui.click("variant-add");
    command(&mut ui, "atlas-first", 2.);
    ui.click("variant-prev");
    assert_eq!(ui.component().get_atlas_form().weight, 3);
    ui.click("pattern-new");
    ui.click("pattern-up");
    ui.click("pattern-apply");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("atlas-close");
    ui.update(|app| app.invoke_action("undo".into()));
    ui.click("atlas-launch");
    ui.click("atlas-pattern-open");
    assert_eq!(ui.component().get_atlas_form().pattern_count, 1);
    ui.click("atlas-close");
    ui.update(|app| app.invoke_action("redo".into()));
    ui.update(|app| app.invoke_action("save".into()));
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let map = WorldMap::from_scene(&std::fs::read(root.join("scene.xrscene"))?)?;
    let rules = &map.scene.tileset.as_ref().unwrap().tiles[f.surface as usize].patterns;
    assert_eq!(rules.len(), 2);
    let pattern = &rules[1];
    assert_eq!(pattern.neighbors[&1], Surface::Water);
    assert_eq!(
        (pattern.connected, pattern.disconnected, pattern.seed),
        (64, 2, 17)
    );
    assert_eq!(
        pattern
            .variants
            .iter()
            .map(|v| (v.strip.first, v.weight))
            .collect::<Vec<_>>(),
        [(1, 3), (2, 1)]
    );
    Ok(())
}
