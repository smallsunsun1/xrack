use super::*;
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

fn options(sample: Sample) -> Options {
    Options {
        profile: None,
        source: None,
        edits: vec![],
        locale: None,
        root: None,
        sample,
        world: false,
        tick: 18,
        inspect_slot: None,
        bake_light: false,
        bake_section: false,
        material: None,
        check: true,
        save_as: None,
        export: None,
        cache: None,
        replay: None,
        sheet: None,
        frames: 6,
        stride: 2,
        snapshot: None,
        edit: false,
    }
}

#[test]
fn window_commands_and_timeline_match_interpreted_source()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let path = "crates/xrack-game-editor/ui/assets/atelier.xr";
    let mut prepared =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(path)?, path, Default::default())?;
    let catalog = prepared.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        path,
        catalog,
    )?;
    let live = program.create("AtelierDesk")?;
    let mut compiled = AtelierDesk::new();
    compiled.set_ticks(23);
    live.set("ticks", Value::Int(23))?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    let _one = compiled
        .command()
        .connect(move |(op, n)| out.borrow_mut().push((op.clone(), *n)));
    let out = b.clone();
    let _two = live.connect("command", move |args| {
        if let [Value::String(op), Value::Int(n)] = args {
            out.borrow_mut().push((op.clone(), *n));
        }
    })?;
    let size = Size::new(1360., 854.);
    let mut left = UiDriver::headless(compiled, size);
    let mut right = UiDriver::headless(live.clone(), size);
    for (button, op, n) in [
        ("rig-page", "workspace", 1),
        ("map-page", "workspace", 2),
        ("effects-page", "workspace", 0),
        ("reload-art", "reload-art", 0),
        ("debug-mode", "panel", 1),
        ("undo-edit", "undo", 0),
        ("redo-edit", "redo", 0),
        ("forward", "seek", 24),
        ("previous", "seek", 22),
        ("cycle", "loop", 0),
        ("impact", "stop", 0),
    ] {
        left.click(button);
        right.click(button);
        assert_eq!(*a.borrow(), *b.borrow(), "{button}");
        assert_eq!(a.borrow().last(), Some(&(op.to_owned(), n)), "{button}");
    }
    left.click("play");
    right.click("play");
    assert!(left.component().get_playing());
    assert_eq!(live.get("playing")?, Value::Bool(true));
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn effect_edit_recompile_and_export_resume_the_same_clock() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut state = Session::new(&options(Sample::Aurora))?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    assert!(!ui.get_nodes().is_empty());
    let key = state.effect.program.source_key;
    state.property("layer/rate", "35")?;
    state.publish(&mut ui, true)?;
    assert_ne!(state.effect.program.source_key, key);
    assert_eq!(state.effect.timeline.cursor(), 18);
    state.command("undo", 0)?;
    state.publish(&mut ui, true)?;
    assert_eq!(state.effect.program.source_key, key);
    state.stroke("begin", [400., 155.], [0.; 2])?;
    assert_eq!(state.tick, 19);
    let asset = dir.path().join("dawn.xrvfx");
    state.save(&asset)?;
    let cache = dir.path().join("dawn.xrsim");
    state.cache(&cache)?;
    let mut config = options(Sample::Aurora);
    config.source = Some(asset);
    config.replay = Some(cache);
    config.tick = 19;
    let restored = Session::new(&config)?;
    assert_eq!(
        state.effect.timeline.state().particles(),
        restored.effect.timeline.state().particles()
    );
    Ok(())
}

#[test]
fn rig_strokes_and_fragment_updates_round_trip_through_cooked_assets() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut state = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    state.command("tool", 2)?;
    let at = [520., 154.];
    state.stroke("begin", at, [0.; 2])?;
    state.stroke("move", at, [0., 13.])?;
    state.stroke("end", at, [0.; 2])?;
    assert!(state.skin.dirty());
    state.command("undo", 0)?;
    assert!(!state.skin.dirty());
    state.command("redo", 0)?;
    state.publish(&mut ui, true)?;
    let file = dir.path().join("pond.xrsprite");
    state.save(&file)?;
    state.open(&file)?;
    let out = dir.path().join("koi.xratlas");
    state.export(&out, 1, 1)?;
    let bundle = sprites::Bundle::open(&out)?;
    let shape = &bundle.book.rigs.values().next().unwrap().shapes[0];
    assert!(shape.delta.iter().any(|p| p[1] > 1.));
    state.command("workspace", 2)?;
    state.publish(&mut ui, true)?;
    state.command("tool", 2)?;
    let tile = state.map.source.map.get(1, [0, 0]).unwrap();
    assert_eq!(tile.id, 3);
    for phase in ["begin", "end"] {
        state.stroke(phase, [400., 154.], [0.; 2])?;
    }
    assert!(state.map.source.map.get(1, [0, 0]).is_none());
    state.map.advance(5)?;
    assert!(!state.map.fragments.is_empty());
    state.publish(&mut ui, true)?;
    state.command("undo", 0)?;
    assert_eq!(state.map.source.map.get(1, [0, 0]), Some(tile));
    state.command("redo", 0)?;
    let map = dir.path().join("island.xrworld");
    state.save(&map)?;
    assert!(tiled::Imported::reopen(&map)?.map.get(1, [0, 0]).is_none());
    Ok(())
}

#[test]
fn generated_examples_survive_editable_graph_round_trips() -> Result<()> {
    for sample in [Sample::Aurora, Sample::Fire, Sample::Comet] {
        let page = effect::Emitter::load(sample, None, 16, fx::Limits::desktop())?;
        let g = page.doc.asset();
        let decoded = fx::EffectGraph::decode(&g.encode()?)?;
        assert_eq!(decoded, *g);
        assert_eq!(decoded.source_key()?, page.program.source_key);
    }
    Ok(())
}

#[test]
fn curve_handles_and_event_wires_update_the_live_preview_without_losing_timing() -> Result<()> {
    let mut session = Session::new(&options(Sample::Aurora))?;
    let mut ui = AtelierDesk::new();
    session.publish(&mut ui, true)?;
    let original = session.effect.doc.asset().clone();
    assert_eq!(ui.get_key_points().len(), 4);
    session.canvas("curve", 1, 3, 11., 16.)?;
    session.publish(&mut ui, true)?;
    assert_ne!(session.effect.doc.asset(), &original);
    session.command("key-add", 0)?;
    session.publish(&mut ui, true)?;
    assert_eq!(ui.get_key_points().len(), 5);
    session.command("key-remove", 0)?;
    let count = session.effect.doc.asset().emitters.len();
    session.command("emitter-add", 0)?;
    assert_eq!(session.effect.doc.asset().emitters.len(), count + 1);
    session.command("links", 0)?;
    let slot = session.effect.doc.asset().links.len();
    session.canvas("wire", count as i64 + 2, slot as i64, 2., 0.)?;
    session.publish(&mut ui, true)?;
    assert_eq!(
        session.effect.doc.asset().links[slot].source.as_deref(),
        Some("Jade")
    );
    session.property(&format!("graph/links/{slot}/count"), "5")?;
    assert_eq!(session.effect.doc.asset().links[slot].count, 5);
    session.canvas("wire", count as i64 + 2, slot as i64, 0., 0.)?;
    assert_eq!(session.effect.doc.asset().links.len(), slot);
    session.command("emitter-remove", 0)?;
    session.publish(&mut ui, true)?;
    assert_eq!(session.effect.doc.asset().emitters.len(), count);
    assert_eq!(session.effect.timeline.cursor(), 18);
    Ok(())
}

#[test]
fn spline_drawing_closing_and_undo_share_player_geometry() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    let start = s.map.stage.borrow().art.draws.len();
    s.command("tool", 7)?;
    for at in [[250., 42.], [552., 42.], [552., 235.], [250., 235.]] {
        s.stroke("begin", at, [0.; 2])?;
        s.stroke("end", at, [0.; 2])?;
    }
    s.property("path-solid", "true")?;
    s.property("path-shadow", "true")?;
    s.command("tool", 9)?;
    s.publish(&mut ui, true)?;
    assert_eq!(s.map.stage.borrow().art.draws.len(), start + 2);
    let expected = s.map.source.index.strips.clone();
    assert_eq!(expected.len(), 1);
    s.command("undo", 0)?;
    assert!(s.map.source.index.strips.is_empty());
    s.command("redo", 0)?;
    assert_eq!(s.map.source.index.strips, expected);
    let file = dir.path().join("roads.xrworld");
    s.save(&file)?;
    assert_eq!(s.map.name(), "roads.xrworld");
    assert!(!s.map.dirty());
    s.command("undo", 0)?;
    assert!(s.map.dirty());
    s.export(&dir.path().join("preview.xrworld"), 1, 1)?;
    assert!(s.map.dirty());
    assert_eq!(s.map.name(), "roads.xrworld");
    s.command("redo", 0)?;
    assert!(!s.map.dirty());
    s.map.reload()?;
    assert_eq!(s.map.source.index.strips, expected);
    assert_eq!(s.map.name(), "roads.xrworld");
    let restored = tiled::Imported::reopen(&file)?;
    assert_eq!(restored.index.strips, expected);
    assert_eq!(restored.index.strips[0].contours()?.len(), 1);
    s.command("gi", 0)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_gi());
    s.command("lightmap", 0)?;
    s.publish(&mut ui, true)?;
    assert!(!ui.get_gi() && s.map.stage.borrow().art.baked.is_some());
    Ok(())
}

#[test]
fn field_brush_inserts_a_compiled_force_and_groups_each_stroke() -> Result<()> {
    let mut session = Session::new(&options(Sample::Comet))?;
    let mut ui = AtelierDesk::new();
    session.command("field", 0)?;
    session.publish(&mut ui, true)?;
    assert!(ui.get_flow_mode());
    let before = session.effect.doc.asset().source_key()?;
    let key = session.effect.pencil.as_ref().unwrap().name.clone();
    session.property("brush-force", "11")?;
    session.stroke("begin", [390., 154.], [0.; 2])?;
    session.stroke("move", [400., 154.], [10., 0.])?;
    session.publish(&mut ui, true)?;
    assert_eq!(session.effect.doc.asset().source_key()?, before);
    session.stroke("end", [400., 154.], [0.; 2])?;
    session.publish(&mut ui, true)?;
    let v = session.effect.doc.asset().fields[&key].sample([0.; 3]);
    assert!(v[0] > 7. && v[1].abs() < 0.01);
    assert_eq!(
        session.effect.program.source_key,
        session.effect.doc.asset().source_key()?
    );
    session.command("undo", 0)?;
    assert_eq!(session.effect.doc.asset().source_key()?, before);
    Ok(())
}

#[test]
fn fracture_preview_can_seek_through_impact_events_and_pose_history() -> Result<()> {
    let mut state = Session::new(&options(Sample::Fracture))?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    let initial = ui.get_scenery();
    assert_eq!(initial.objects().len(), 2);
    state.command("seek", 62)?;
    state.publish(&mut ui, true)?;
    let result = ui.get_scenery();
    assert_eq!(result.objects().len(), 22);
    let matrices = result
        .objects()
        .iter()
        .map(|m| m.transform_rows())
        .collect::<Vec<_>>();
    let projected = state.effect.timeline.state().particles().to_vec();
    assert!(projected.iter().any(fx::Particle::alive));
    state.command("seek", 15)?;
    state.effect.play(47)?;
    state.tick = state.effect.timeline.cursor();
    state.publish(&mut ui, true)?;
    let actual = ui.get_scenery();
    assert_eq!(
        matrices,
        actual
            .objects()
            .iter()
            .map(|m| m.transform_rows())
            .collect::<Vec<_>>()
    );
    assert_eq!(projected, state.effect.timeline.state().particles());
    assert!((24..360).any(|t| !state.effect.timeline.inputs(t).is_empty() && t > 24));
    Ok(())
}

#[test]
fn mounted_desktop_commands_change_the_document_and_active_preview() -> Result<()> {
    let state = Session::new(&options(Sample::Aurora))?;
    let (mut ui, _scope) = session::mount(state)?;
    ui.set_playing(false);
    let mut driver = UiDriver::headless(ui, Size::new(1360., 854.));
    assert_eq!(driver.component().get_ticks(), 18);
    for (key, mode) in [("rig-page", 1), ("map-page", 2), ("effects-page", 0)] {
        driver.click(key);
        assert_eq!(driver.component().get_failure(), "");
        assert_eq!(driver.component().get_mode(), mode, "{key}");
        if mode == 2 {
            driver.click("realtime");
            assert!(driver.component().get_gi());
            driver.click("realtime");
            assert!(!driver.component().get_gi());
        }
    }
    driver.click("flow");
    assert_eq!(driver.component().get_failure(), "");
    assert!(driver.component().get_flow_mode() && driver.component().get_dirty());
    driver.click("undo-edit");
    assert!(!driver.component().get_dirty());
    driver.click("debug-mode");
    assert!(driver.component().get_inspecting());
    let before = driver.component().get_ticks();
    assert!(driver.component().get_probe_pending());
    driver.advance_frame(std::time::Duration::from_millis(50));
    // The pending asynchronous readback can refresh a paused scene but
    // must never advance the simulation.
    assert_eq!(driver.component().get_ticks(), before);
    driver.click("forward");
    assert_eq!(driver.component().get_ticks(), before + 1);
    driver.click("spatial-view");
    assert!(driver.component().get_world());
    driver.click("canvas-view");
    assert!(!driver.component().get_world());
    Ok(())
}

#[test]
fn changing_accessories_keeps_the_body_and_uses_the_same_animated_socket() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    assert_eq!(s.skin.layers(), 3);
    let original = s.skin.stage.borrow().art.draws.clone();
    assert_eq!(original.len(), 2);
    let expected = s.skin.stage.borrow().art.skins.clone();
    let id = *expected.keys().next().unwrap();
    let check_pose = |rows: &[art::Draw]| {
        let body = rows.iter().find(|d| d.id == id).unwrap();
        let slot = rows.iter().find(|d| d.id != id).unwrap();
        let joint = expected[&id].pose.world[2].then(body.transform);
        let tie = slot.transform.map([0., -7.]);
        assert!(
            difference(tie, joint.offset)
                .iter()
                .all(|d| d.abs() < 0.001)
        );
    };
    check_pose(&original);
    s.command("tool", 9)?;
    s.publish(&mut ui, true)?;
    let after = s.skin.stage.borrow().art.draws.clone();
    check_pose(&after);
    assert_eq!(
        expected[&id].pose,
        s.skin.stage.borrow().art.skins[&id].pose
    );
    assert_ne!(
        original.iter().find(|d| d.id != id).unwrap().mesh,
        after.iter().find(|d| d.id != id).unwrap().mesh
    );
    let path = dir.path().join("wear.xrsprite");
    s.save(&path)?;
    let packed = dir.path().join("wear.xratlas");
    s.export(&packed, 1, 1)?;
    let library = sprites::Bundle::open(&packed)?;
    let wardrobe = library.book.wardrobes.values().next().unwrap();
    assert_eq!(wardrobe.active.as_deref(), Some("Ribbon"));
    s.open(&path)?;
    s.publish(&mut ui, true)?;
    let mut a = view::Artwork::new([500., 200.]);
    let body = library.book.wardrobes.keys().next().unwrap().clone();
    let mounted = a.mount(library.book, library.atlas)?;
    let mut actor = view::Actor::new(1, art::Transform::default());
    actor.layers.insert(
        body,
        view::Appearance {
            outfit: Some("unknown".into()),
            ..Default::default()
        },
    );
    assert!(mounted.play(&mut a, &actor, "default", 0).is_err());
    assert!(a.draws.is_empty() && a.skins.is_empty());
    Ok(())
}

#[test]
fn translating_the_tools_preserves_the_active_edit_and_property_values() -> Result<()> {
    fn visible(n: &xrack_runtime::Node, label: &str) -> bool {
        n.text("text").is_some_and(|v| v.contains(label))
            || n.children.iter().any(|child| visible(child, label))
    }
    let mut config = options(Sample::Skin);
    config.locale = Some("en-US".into());
    let mut state = Session::new(&config)?;
    state.property("outfit", "Ribbon")?;
    let (mut ui, _scope) = session::mount(state)?;
    ui.set_playing(false);
    let mut d = UiDriver::headless(ui, Size::new(1360., 854.));
    assert!(d.component().get_dirty());
    let read = |ui: &AtelierDesk| {
        ui.get_fields()
            .iter()
            .find(|f| f.key == "outfit")
            .map(|f| f.content.clone())
    };
    assert!(visible(d.scene(), "Add weight"));
    assert_eq!(read(d.component()).as_deref(), Some("Ribbon"));
    d.click("language");
    assert!(d.component().get_chinese() && d.component().get_dirty());
    assert!(visible(d.scene(), "增加权重"));
    assert!(visible(d.scene(), "当前装扮"));
    assert_eq!(read(d.component()).as_deref(), Some("Ribbon"));
    d.click("map-page");
    assert!(visible(d.scene(), "破碎"));
    d.click("effects-page");
    assert!(visible(d.scene(), "每秒发射数"));
    d.click("language");
    assert!(visible(d.scene(), "Particles per second"));
    d.click("rig-page");
    assert_eq!(read(d.component()).as_deref(), Some("Ribbon"));
    Ok(())
}

#[test]
fn renaming_an_animated_joint_carries_costume_slots_across_undo_and_reimport() -> Result<()> {
    let mut s = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    s.command("gi", 0)?;
    s.skin.joint = 2;
    s.property("joint-name", "tail")?;
    s.publish(&mut ui, true)?;
    assert_eq!(s.skin.stage.borrow().art.draws.len(), 2);
    let names = |session: &Session| {
        session
            .skin
            .stage
            .borrow()
            .art
            .skins
            .values()
            .next()
            .unwrap()
            .rig
            .joints
            .iter()
            .map(|j| j.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&s)[2], "tail");
    assert!(s.property("joint-name", "joint-2").is_err());
    assert_eq!(names(&s)[2], "tail");
    for (op, name) in [("undo", "joint-3"), ("redo", "tail"), ("sample", "tail")] {
        s.command(op, 0)?;
        s.publish(&mut ui, true)?;
        assert_eq!(names(&s)[2], name);
        assert_eq!(s.skin.stage.borrow().art.draws.len(), 2);
        assert!(ui.get_gi());
    }
    Ok(())
}

#[test]
fn joint_drag_becomes_one_key_and_replays_from_the_cooked_atlas() -> Result<()> {
    let folder = tempfile::tempdir().unwrap();
    let mut s = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    s.skin.joint = 2;
    s.command("motion", 0)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_motion());
    assert_eq!(ui.get_duration(), 96);
    assert_eq!(ui.get_marks().len(), 8);
    let pose = |session: &Session| {
        session
            .skin
            .stage
            .borrow()
            .art
            .skins
            .values()
            .next()
            .unwrap()
            .pose
            .clone()
    };
    let before = pose(&s);
    let center = {
        let stage = s.skin.stage.borrow();
        let body = stage
            .art
            .draws
            .iter()
            .find(|d| stage.art.skins.contains_key(&d.id))
            .unwrap();
        body.transform.map(before.world[2].offset)
    };
    let draw = |session: &mut Session, finish: &str| -> Result<()> {
        for (phase, x, y) in [
            ("begin", 50., 0.),
            ("move", 46., 10.),
            ("move", 44., 12.),
            (finish, 44., 15.),
        ] {
            session.stroke(phase, [center[0] + x, center[1] + y], [0.; 2])?;
        }
        Ok(())
    };
    draw(&mut s, "cancel")?;
    s.publish(&mut ui, true)?;
    assert!(!s.skin.dirty());
    assert_eq!(pose(&s), before);
    draw(&mut s, "end")?;
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_marks().len(), 9);
    assert!(
        ui.get_marks()
            .iter()
            .any(|mark| mark.tick == 18 && !mark.shape)
    );
    let authored = pose(&s);
    assert_ne!(before, authored);
    s.command("undo", 0)?;
    s.publish(&mut ui, true)?;
    assert_eq!(pose(&s), before);
    assert!(!s.skin.dirty());
    s.command("redo", 0)?;
    s.publish(&mut ui, true)?;
    assert_eq!(pose(&s), authored);
    s.command("motion", 5)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_onion());
    assert_eq!(s.skin.stage.borrow().art.draws.len(), 6);
    assert_eq!(pose(&s), authored);
    assert!(s.property("motion-duration", "1").is_err());
    assert!(s.property("motion-scale", "[0,1]").is_err());
    s.publish(&mut ui, true)?;
    assert_eq!(pose(&s), authored);
    let document = folder.path().join("turn.xrsprite");
    let atlas = folder.path().join("turn.xratlas");
    s.save(&document)?;
    s.export(&atlas, 1, 1)?;
    s.open(&document)?;
    s.command("seek", 18)?;
    s.publish(&mut ui, true)?;
    assert_eq!(pose(&s), authored);
    let bundle = sprites::Bundle::open(&atlas)?;
    let mut art = view::Artwork::new([800., 308.]);
    let mounted = art.mount(bundle.book, bundle.atlas)?;
    let actor = view::Actor::new(1, Default::default());
    mounted.play(&mut art, &actor, "default", 300)?;
    assert_eq!(art.draws.len(), 2);
    assert_eq!(art.skins.values().next().unwrap().pose, authored);
    Ok(())
}

#[test]
fn cancelling_a_pointer_rolls_back_map_and_field_brush_changes() -> Result<()> {
    let mut s = Session::new(&options(Sample::Map))?;
    let tile = s.map.source.map.get(1, [0, 0]);
    s.stroke("begin", [400., 154.], [0.; 2])?;
    assert!(s.map.dirty());
    s.stroke("cancel", [0.; 2], [0.; 2])?;
    assert_eq!(s.map.source.map.get(1, [0, 0]), tile);
    assert!(!s.map.dirty());
    s.command("tool", 7)?;
    s.stroke("begin", [350., 146.], [0.; 2])?;
    s.stroke("cancel", [0.; 2], [0.; 2])?;
    assert!(!s.map.dirty());
    s.command("workspace", 0)?;
    s.command("field", 0)?;
    let before = s.effect.doc.asset().source_key()?;
    s.stroke("begin", [350., 146.], [0.; 2])?;
    s.stroke("move", [375., 161.], [25., 15.])?;
    s.stroke("cancel", [0.; 2], [0.; 2])?;
    assert_eq!(s.effect.doc.asset().source_key()?, before);
    Ok(())
}

#[test]
fn pose_controls_switch_clips_and_preserve_the_track_after_rebinding() -> Result<()> {
    let mut state = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    let point = [520., 154.];
    state.command("tool", 2)?;
    for phase in ["begin", "move", "end"] {
        state.stroke(phase, point, [0., 11.])?;
    }
    state.command("tool", 5)?;
    state.publish(&mut ui, true)?;
    {
        let stage = state.skin.stage.borrow();
        let rig = &stage.art.skins.values().next().unwrap().rig;
        assert!(rig.shapes[0].delta.iter().any(|p| p[1] > 0.1));
        assert_eq!(rig.motion.active.as_deref(), Some("Swim"));
    }
    state.property("motion-shape", "0.6")?;
    state.publish(&mut ui, true)?;
    assert!(ui.get_marks().iter().any(|m| m.tick == 18 && m.shape));
    let (mut window, _scope) = session::mount(state)?;
    window.set_playing(false);
    let mut d = UiDriver::headless(window, Size::new(1360., 854.));
    assert!(d.component().get_motion());
    d.click("onion-skin");
    assert!(d.component().get_onion());
    d.click("new-clip");
    assert_eq!(d.component().get_failure(), "");
    assert_eq!(d.component().get_ticks(), 0);
    assert_ne!(d.component().get_clip_label(), "Swim");
    d.click("key-now");
    assert_eq!(d.component().get_marks().len(), 1);
    d.click("drop-now");
    assert!(d.component().get_marks().is_empty());
    d.click("drop-clip");
    assert_eq!(d.component().get_clip_label(), "Swim");
    d.click("pose-keys");
    assert!(!d.component().get_motion());
    Ok(())
}

#[test]
fn patterned_brush_roundtrips_as_authoring_data_and_undo_keeps_a_whole_stroke() -> Result<()> {
    let mut state = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    let dir = tempfile::tempdir().unwrap();
    let layout = state.map.source.map.layout;
    state.command("tool", 13)?;
    state.stroke("begin", layout.center([0, 0]), [0.; 2])?;
    state.stroke("move", layout.center([1, 0]), [48., 0.])?;
    state.stroke("end", layout.center([1, 0]), [0.; 2])?;
    state.property("stamp-name", "Pier")?;
    let entries = state.map.stamps.shelf.entries.clone();
    assert_eq!(entries[0].0, "Pier");
    assert_eq!(entries[0].1.stamps.len(), 2);
    let file = dir.path().join("reef.xrworld");
    state.save(&file)?;
    assert!(dir.path().join("reef.xrworld.brushes").is_file());
    let a = [-3, -3];
    let z = [2, -3];
    let snapshot = |s: &Session| {
        (-3..=3)
            .map(|x| s.map.source.map.get(1, [x, -3]))
            .collect::<Vec<_>>()
    };
    let prior = snapshot(&state);
    state.stroke("begin", layout.center(a), [0.; 2])?;
    state.stroke("end", layout.center(z), [0.; 2])?;
    let painted = snapshot(&state);
    assert!(painted[..6].iter().all(|t| t.is_some_and(|v| v.id == 3)));
    assert_eq!(painted[6].unwrap().id, 2);
    state.command("undo", 0)?;
    assert_eq!(snapshot(&state), prior);
    assert!(!state.map.dirty());
    state.command("redo", 0)?;
    assert_eq!(snapshot(&state), painted);
    let out = dir.path().join("shipping.xrworld");
    state.export(&out, 1, 1)?;
    assert!(!dir.path().join("shipping.xrworld.brushes").exists());
    state.command("undo", 0)?;
    state.open(&file)?;
    state.publish(&mut ui, true)?;
    assert_eq!(state.map.stamps.shelf.entries, entries);
    assert!(ui.get_nodes().iter().any(|v| v.title == "Pier"));
    state.command("tool", 15)?;
    assert!(state.map.stamps.shelf.entries.is_empty());
    state.command("undo", 0)?;
    assert_eq!(state.map.stamps.shelf.entries, entries);
    Ok(())
}

#[test]
fn moving_a_light_keeps_occluders_and_invalidates_external_probe_pages() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("lanterns.xrworld");
    let mut state = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    let boundaries = state.map.stage.borrow().art.lighting.edges.clone();
    let original = state.map.source.index.lights.clone();
    assert!(original.lamps.len() > 8);
    state.command("tool", 16)?;
    for phase in ["begin", "end"] {
        state.stroke(phase, [400., 154.], [0.; 2])?;
    }
    let index = original.lamps.len();
    assert_eq!(state.map.source.index.lights.lamps.len(), index + 1);
    state.property("light-color", "[0.3,1.5,0.4]")?;
    state.property("light-power", "1.55")?;
    state.property(
        "light-shape",
        r#"{"Spot":{"direction":[1,0],"inner":0.22,"outer":0.8}}"#,
    )?;
    assert!(state.property("light-radius", "0").is_err());
    assert!(
        state
            .property("light-shape", r#"{"Sprite":{"image":9999,"angle":0}}"#)
            .is_err()
    );
    let prior = state.map.source.index.lights.clone();
    state.stroke("begin", [400., 154.], [0.; 2])?;
    state.stroke("move", [427., 156.], [27., 2.])?;
    state.stroke("cancel", [0.; 2], [0.; 2])?;
    assert_eq!(state.map.source.index.lights, prior);
    state.stroke("begin", [400., 154.], [0.; 2])?;
    state.stroke("end", [440., 120.], [0.; 2])?;
    let shifted = state.map.source.index.lights.clone();
    assert_eq!(shifted.lamps[index].position, [440., 120.]);
    state.command("undo", 0)?;
    assert_eq!(state.map.source.index.lights, prior);
    state.command("redo", 0)?;
    state.publish(&mut ui, true)?;
    assert_eq!(state.map.stage.borrow().art.lighting.edges, boundaries);
    state.command("lightmap", 0)?;
    state.publish(&mut ui, true)?;
    assert!(ui.get_light_baked());
    state.save(&file)?;
    assert!(!state.map.dirty());
    let world = art::WorldIndex::decode(&std::fs::read(&file).unwrap())?;
    assert_eq!(world.lights, shifted);
    let key = world.light_map.unwrap();
    let page = temp.path().join(&key);
    assert!(page.is_file());
    state.open(&file)?;
    state.publish(&mut ui, true)?;
    assert!(ui.get_light_baked());
    assert_eq!(state.map.source.index.lights, shifted);
    state.property("light-power", "0.4")?;
    state.publish(&mut ui, true)?;
    assert!(!ui.get_light_baked());
    state.save(&file)?;
    let edited = art::WorldIndex::decode(&std::fs::read(&file).unwrap())?;
    assert!(edited.light_map.is_none());
    Ok(())
}

#[test]
fn reloading_same_named_geometry_preserves_state_and_rejects_partial_replacements() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mesh = dir.path().join("leaf.obj");
    let path = dir.path().join("signal.xrvfx");
    let obj = |x: f32| format!("v 0 0 0\nv {x} 0 0\nv 0 1 0\nf 1 2 3\n");
    std::fs::write(&mesh, obj(1.)).unwrap();
    let graph = fx::EffectGraph {
        emitters: vec![fx::Layer {
            outputs: vec![fx::Output::Mesh {
                asset: "leaf.obj".into(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    std::fs::write(&path, graph.encode()?).unwrap();
    let mut cfg = options(Sample::Aurora);
    cfg.source = Some(path);
    let mut s = Session::new(&cfg)?;
    s.property("layer/rate", "41")?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    let before = s.effect.timeline.state().particles().to_vec();
    let prior = s.effect.binding.clone();
    std::fs::write(&mesh, b"broken OBJ").unwrap();
    assert!(s.command("reload-art", 0).is_err());
    assert_eq!(s.effect.binding, prior);
    let vertices = |s: &Session| {
        s.effect.assets.meshes["leaf.obj"]
            .iter()
            .map(|v| v.position)
            .collect::<Vec<_>>()
    };
    let original = vertices(&s);
    std::fs::write(&mesh, obj(2.)).unwrap();
    s.command("reload-art", 0)?;
    s.publish(&mut ui, true)?;
    assert_ne!(vertices(&s), original);
    assert_ne!(s.effect.binding, prior);
    assert_eq!(s.effect.timeline.state().particles(), before);
    assert_eq!(s.effect.player.target(), cfg.tick);
    assert!(s.effect.doc.dirty());
    s.command("undo", 0)?;
    s.publish(&mut ui, true)?;
    assert_eq!(s.effect.doc.asset(), &graph);
    Ok(())
}

#[test]
fn profiles_match_the_game_and_caches_validate_their_specification() -> Result<()> {
    let dir = tempfile::tempdir().map_err(err)?;
    for mode in [Profile::Desktop, Profile::MobileCompute, Profile::MobileCpu] {
        let mut args = options(Sample::Fire);
        args.tick = 1;
        args.profile = Some(mode);
        let mut state = Session::new(&args)?;
        let graph = state.effect.doc.asset().clone();
        let runtime = graph.compile(mode.limits())?;
        assert_eq!(state.effect.program.signature, runtime.signature);
        let path = dir.path().join("fire.xrsim");
        state.effect.timeline.export(&path, 3, 1)?;
        let data = std::fs::read(&path).map_err(err)?;
        let load = |name: &str| std::fs::read(dir.path().join(name)).map_err(err);
        let (program, archive) = fx::Archive::open(&data, load)?;
        assert_eq!(program.signature, runtime.signature);
        assert!(archive.frame(&runtime, 1, load)?.is_some());
        assert!(fx::Archive::open(&data, |_| Ok(vec![])).is_err());
        args.profile = None;
        args.replay = Some(path);
        assert_eq!(
            Session::new(&args)?.effect.program.signature,
            runtime.signature
        );
    }
    Ok(())
}
#[test]
fn a_reused_sprite_sheet_validates_every_grid_in_both_orders() -> Result<()> {
    let dir = tempfile::tempdir().map_err(err)?;
    let mut bytes = vec![];
    xrack_assets::write_rgba_png(&mut bytes, [52, 2], &[255; 52 * 2 * 4])?;
    std::fs::write(dir.path().join("test.png"), bytes).map_err(err)?;
    for (a, b, ok) in [(2, 3, false), (3, 2, false), (2, 4, true)] {
        let g = fx::EffectGraph {
            emitters: vec![fx::Layer {
                outputs: [a, b]
                    .map(|columns| fx::Output::Sprite {
                        additive: false,
                        sheet: Some(fx::Sheet {
                            image: "test.png".into(),
                            columns,
                            rows: 1,
                            fps: 12.,
                        }),
                    })
                    .into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(atelier::library::resolve(&g, dir.path()).is_ok(), ok);
    }
    Ok(())
}

#[test]
fn rig_tools_edit_real_keys_and_publish_the_controller_to_the_atlas() -> Result<()> {
    let mut state = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    state.skin.joint = 2;
    state.command("tool", 12)?;
    state.stroke("begin", [370., 159.], [0.; 2])?;
    state.stroke("move", [404., 128.], [34., -31.])?;
    state.stroke("end", [409., 131.], [5., 3.])?;
    assert_eq!(state.skin.joint, 4);
    state.command("tool", 16)?;
    assert_eq!(state.skin.joint, 5);
    state.command("tool", 17)?;
    assert_eq!(state.skin.joint, 4);
    state.command("tool", 18)?;
    state.stroke("begin", [401., 160.], [0.; 2])?;
    state.stroke("end", [407., 170.], [6., 10.])?;
    state.property("chain-solver", "Fabrik")?;
    state.property("chain-weight", "0.65")?;
    state.command("tool", 19)?;
    state.command("tool", 21)?;
    state.property("cue-effect", "impact")?;
    state.property("cue-hit", "swing")?;
    state.publish(&mut ui, true)?;
    assert!(ui.get_marks().iter().any(|m| m.cue));
    state.command("tool", 20)?;
    state.publish(&mut ui, true)?;
    assert!(!ui.get_nodes().is_empty());
    let tmp = tempfile::tempdir().map_err(err)?;
    let path = tmp.path().join("actor.xratlas");
    state.export(&path, 1, 1)?;
    let pack = sprites::Bundle::open(&path)?;
    let skin = pack.book.rigs.values().next().ok_or("Missing rig")?;
    assert_eq!(skin.joints.len(), 5);
    assert_eq!(skin.motion.constraints[0].solver, art::Solver::Fabrik);
    assert_eq!(skin.motion.springs.len(), 1);
    assert_eq!(skin.motion.current().unwrap().cues.len(), 2);
    assert!(!skin.motion.graph.states.is_empty());
    Ok(())
}

#[test]
fn map_objects_draw_drag_undo_and_reopen_with_a_distinct_class() -> Result<()> {
    let mut state = Session::new(&options(Sample::Map))?;
    state.command("tool", 21)?;
    for point in [[320., 130.], [390., 180.], [337., 220.]] {
        state.stroke("begin", point, [0.; 2])?;
        state.stroke("end", point, [0.; 2])?;
    }
    state.command("tool", 23)?;
    state.property("object-class", "checkpoint")?;
    let first = state.map.source.index.landmarks[0].clone();
    state.stroke("begin", [337., 160.], [0.; 2])?;
    state.stroke("end", [353., 162.], [16., 2.])?;
    assert_ne!(state.map.source.index.landmarks[0].at, first.at);
    state.command("undo", 0)?;
    assert_eq!(state.map.source.index.landmarks[0], first);
    let dir = tempfile::tempdir().map_err(err)?;
    let out = dir.path().join("posted.xrworld");
    state.save(&out)?;
    let imported = tiled::Imported::reopen(&out)?;
    assert_eq!(imported.index.landmarks[0], first);
    Ok(())
}

#[test]
fn selected_groups_templates_and_reference_comparisons_share_one_edit_session() -> Result<()> {
    let mut ui = AtelierDesk::new();
    let mut s = Session::new(&options(Sample::Aurora))?;
    s.publish(&mut ui, true)?;
    let n = ui.get_tools().len();
    s.property("query", "Multiply")?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_tools().len() > 0 && ui.get_tools().len() < n);
    s.property("annotation", "Trail width")?;
    s.property("node-group", "Style")?;
    s.command("all-nodes", 0)?;
    s.command("copy-nodes", 0)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_multi_select());
    s.command("undo", 0)?;
    s.command("pin-frame", 0)?;
    s.command("seek", 28)?;
    s.property("attribute-column", "velocity")?;
    s.publish(&mut ui, true)?;
    assert!(
        ui.get_particle_table()
            && ui
                .get_fields()
                .iter()
                .any(|v| v.content.contains("slots changed"))
    );
    s.command("particle-table", 0)?;
    s.publish(&mut ui, true)?;
    assert!(!ui.get_particle_table());
    Ok(())
}

#[test]
fn water_workspace_exports_and_replays_splashes_and_three_solvers() -> Result<()> {
    let mut args = options(Sample::Tank);
    args.tick = 2;
    let mut s = Session::new(&args)?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_mode(), 3);
    s.stroke("begin", [230., 220.], [0.; 2])?;
    s.publish(&mut ui, true)?;
    let first = s.water.details();
    let dir = tempfile::tempdir().map_err(err)?;
    let path = dir.path().join("harbor.xrwater");
    s.save(&path)?;
    args.source = Some(path);
    args.tick = s.tick;
    let replay = Session::new(&args)?;
    assert_eq!(replay.water.details(), first);
    for i in [1, 2] {
        s.command("section", i)?;
        s.command("seek", 8)?;
        s.publish(&mut ui, true)?;
        assert!(ui.get_scenery().objects().len() >= 2);
        let pulse_count = s.water.details()["pulses"].as_u64().unwrap();
        s.stroke("splash", [-1., -0.25], [0.3, 0.])?;
        assert_eq!(s.water.details()["pulses"], pulse_count + 1);
        assert_eq!(s.tick, 9);
    }
    Ok(())
}

#[test]
fn bridge_support_loss_is_visible_and_seekable() -> Result<()> {
    let mut s = Session::new(&options(Sample::Cascade))?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    let rest = ui.get_scenery();
    assert!(rest.objects().len() > 15);
    assert!(!s.effect.timeline.inputs(24).is_empty());
    assert!(!s.effect.timeline.inputs(66).is_empty());
    s.command("seek", 89)?;
    assert!(
        s.effect
            .timeline
            .state()
            .particles()
            .iter()
            .any(fx::Particle::alive)
    );
    let dir = tempfile::tempdir().map_err(err)?;
    let dest = dir.path().join("bridgelights.xrvfx");
    s.save(&dest)?;
    let mut opts = options(Sample::Cascade);
    opts.tick = 89;
    opts.source = Some(dest);
    let mut reopened = Session::new(&opts)?;
    reopened.publish(&mut ui, true)?;
    assert_eq!(ui.get_scenery().objects().len(), rest.objects().len());
    assert_eq!(
        s.effect.timeline.state().particles(),
        reopened.effect.timeline.state().particles()
    );
    s.command("seek", 156)?;
    s.publish(&mut ui, true)?;
    let fallen = ui.get_scenery();
    assert_eq!(fallen.objects().len(), rest.objects().len());
    assert!(
        fallen
            .objects()
            .iter()
            .zip(rest.objects().iter())
            .any(|(a, b)| a.transform_rows() != b.transform_rows())
    );
    Ok(())
}

#[test]
fn reservoir_surfaces_stay_drawable_as_water_passes_an_obstacle() -> Result<()> {
    let mut opts = options(Sample::Reservoir);
    opts.tick = 0;
    let mut s = Session::new(&opts)?;
    let mut ui = AtelierDesk::new();
    for tick in [0, 11, 31, 54, 62, 91, 136] {
        s.command("seek", tick)?;
        s.publish(&mut ui, true)?;
        let view = ui.get_scenery();
        assert!(view.objects().len() > 26);
    }
    Ok(())
}

#[test]
fn a_world_touch_records_the_same_surface_point_in_live_and_aot()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use xrack_testing::{ContactPhase, PointerDevice, PointerStep};
    fn click<C: xrack_runtime::Component>(
        ui: C,
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut driver = UiDriver::headless(ui, Size::new(1360., 854.));
        for position in [[510., 276.], [253., 128.]] {
            for phase in [ContactPhase::Down, ContactPhase::Up] {
                driver.dispatch_pointer_event(PointerStep {
                    device: PointerDevice::Touch,
                    contact: 1,
                    phase,
                    at: position,
                    button: Default::default(),
                })?;
            }
        }
        Ok(())
    }
    let path = "crates/xrack-game-editor/ui/assets/atelier.xr";
    let mut prepared =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(path)?, path, Default::default())?;
    let catalog = prepared.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        path,
        catalog,
    )?;
    let live = program.create("AtelierDesk")?;
    let mut ui = AtelierDesk::new();
    let mut s = Session::new(&options(Sample::Tide))?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_world());
    live.set("mode", Value::Int(3))?;
    live.set("world", Value::Bool(true))?;
    live.set("scenery", Value::SceneObjects(ui.get_scenery()))?;
    let a = Rc::new(RefCell::new(vec![]));
    let b = Rc::new(RefCell::new(vec![]));
    let sink = a.clone();
    let _a = ui
        .stroke()
        .connect(move |(phase, x, y, z, _)| sink.borrow_mut().push((phase.clone(), [*x, *y, *z])));
    let sink = b.clone();
    let _b = live.connect("stroke", move |values| {
        if let [
            Value::String(op),
            Value::Float(x),
            Value::Float(y),
            Value::Float(z),
            _,
        ] = values
        {
            sink.borrow_mut().push((op.clone(), [*x, *y, *z]));
        }
    })?;
    click(ui)?;
    click(live.clone())?;
    assert_eq!(live.take_error(), None);
    assert_eq!(
        a.borrow().len(),
        1,
        "Only a hit on water or bed can add an impulse"
    );
    assert_eq!(*a.borrow(), *b.borrow());
    let (phase, [x, y, z]) = &a.borrow()[0];
    assert_eq!(phase, "splash");
    assert!(*x < 0. && x.abs() < 2.75 && z.abs() < 1.76);
    let volume = s.water.details()["volume"].as_f64().unwrap();
    s.stroke(phase, [*x as f32, *y as f32], [*z as f32, 0.])?;
    assert!(s.water.details()["volume"].as_f64().unwrap() > volume);
    s.command("undo", 0)?;
    assert!(!s.water.dirty());
    Ok(())
}

#[test]
fn authored_canvas_units_place_bursts_and_field_arrows_under_the_pointer() -> Result<()> {
    let folder = tempfile::tempdir().map_err(err)?;
    let path = folder.path().join("pulse.xrvfx");
    let mut graph = demos::impact();
    graph.space = fx::Space::Canvas;
    graph.emitters[0].size = 5.;
    std::fs::write(&path, graph.encode()?).map_err(err)?;
    let mut opt = options(Sample::Aurora);
    opt.source = Some(path);
    opt.tick = 0;
    let mut state = Session::new(&opt)?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    assert_eq!(state.effect.scale, 1.);
    let pointer = [464., 182.];
    state.stroke("begin", pointer, [0.; 2])?;
    let [Command::Trigger(event)] = state.effect.timeline.inputs(0) else {
        return Err("Expected one game input".into());
    };
    assert_eq!(event.particle.position(), [64., 28., 0.]);
    state.property("preview-scale", "2")?;
    assert_eq!(state.effect.effect_point(pointer), [32., 14., 0.]);
    assert!(!state.effect.doc.dirty());
    assert!(state.property("preview-scale", "0").is_err());
    assert_eq!(state.effect.scale, 2.);
    state.command("field", 0)?;
    state.stroke("begin", pointer, [0.; 2])?;
    state.stroke("move", pointer, [0., 24.])?;
    state.stroke("end", pointer, [0.; 2])?;
    state.publish(&mut ui, true)?;
    let field = state
        .effect
        .doc
        .asset()
        .fields
        .values()
        .next()
        .ok_or("No grid")?;
    let v = field.sample([32., 14., 0.]);
    assert!(v[1] > 0. && v[0] == 0.);
    assert_eq!(field.sample([32., -84., 0.]), [0.; 3]);
    let world = Session::new(&options(Sample::Aurora))?;
    assert!(world.effect.effect_point(pointer)[1] < 0.);
    Ok(())
}

/// A missing palette entry can be reported while another view is reloading.
/// A failed undo must keep its slot, cache and document state for a retry.
#[test]
fn failed_tile_undo_keeps_history_and_does_not_recreate_the_asset() -> Result<()> {
    let mut s = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    s.property("brush", "3")?;
    let before = s.map.source.map.palette[&3].hit_points;
    s.property("hp", "37")?;
    s.map.bake_light()?;
    let edited = s.map.source.map.palette.remove(&3).unwrap();
    assert_eq!(edited.hit_points, 37);
    assert!(s.map.history(true).is_err());
    assert!(!s.map.source.map.palette.contains_key(&3));
    assert!(s.map.stage.borrow().art.baked.is_some());
    s.map.source.map.palette.insert(3, edited);
    s.map.history(true)?;
    assert_eq!(s.map.source.map.palette[&3].hit_points, before);
    assert!(s.map.stage.borrow().art.baked.is_none());
    s.map.history(false)?;
    assert_eq!(s.map.source.map.palette[&3].hit_points, 37);
    Ok(())
}
