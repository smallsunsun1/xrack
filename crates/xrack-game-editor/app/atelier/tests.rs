use super::*;
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

pub(super) fn options(sample: Sample) -> Options {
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
    compiled.set_event_input("impact".into());
    live.set("event-input", Value::String("impact".into()))?;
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
    let stage_view = compiled.as_weak();
    let mut left = UiDriver::headless(compiled, size);
    let mut right = UiDriver::headless(live.clone(), size);
    for (button, op, n) in [
        ("rig-page", "workspace", 1),
        ("map-page", "workspace", 2),
        ("stage-page", "workspace", 4),
        ("effects-page", "workspace", 0),
        ("event-prev", "event-next", 1),
        ("event-next", "event-next", 0),
        ("event-fire", "event-fire", 0),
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
    stage_view
        .upgrade()
        .unwrap()
        .set_stage_entry("impact".into());
    live.set("stage-entry", Value::String("impact".into()))?;
    stage_view.upgrade().unwrap().set_mode(4);
    live.set("mode", Value::Int(4))?;
    left.resize(size);
    right.resize(size);
    for (button, op) in [
        ("stage-channel", "stage-channel"),
        ("stage-tier", "stage-tier"),
        ("stage-copy", "stage-copy"),
        ("stage-event", "stage-event"),
        ("stage-take", "stage-take"),
    ] {
        left.click(button);
        right.click(button);
        assert_eq!(*a.borrow(), *b.borrow(), "{button}");
        assert_eq!(a.borrow().last(), Some(&(op.to_owned(), 0)));
    }
    use xrack_runtime::{RecordList, RecordValue};
    let row = PanelItem {
        id: 2,
        title: "Level#Dash".into(),
        detail: "Hero".into(),
        active: false,
        tone: Color(0x42ceceff),
        sockets: 0,
        topic: String::new(),
    };
    let fields = [
        ("id".into(), Value::Int(row.id)),
        ("title".into(), Value::String(row.title.clone())),
        ("detail".into(), Value::String(row.detail.clone())),
        ("active".into(), Value::Bool(false)),
        ("tone".into(), Value::Color(row.tone)),
        ("topic".into(), Value::String(String::new())),
        ("sockets".into(), Value::Int(0)),
    ]
    .into();
    let mut screen = stage_view.upgrade().unwrap();
    screen.set_owner_rows(vec![row]);
    screen.set_choose_owner(true);
    live.set(
        "owner-rows",
        Value::RecordList(RecordList::new(
            "PanelItem",
            vec![RecordValue::new("PanelItem", fields)],
        )),
    )?;
    live.set("choose-owner", Value::Bool(true))?;
    left.resize(size);
    right.resize(size);
    // OwnerRow contains a native Button. Exercise its hit target and
    // activation in both drivers instead of dispatching to a TouchArea.
    left.try_click("launch")?;
    right.try_click("launch")?;
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(a.borrow().last(), Some(&("stage-owner".to_owned(), 2)));
    screen.set_choose_owner(false);
    live.set("choose-owner", Value::Bool(false))?;
    let row = FormValue {
        key: String::new(),
        title: "Dawn · Run".into(),
        content: "land  ·  20 ms".into(),
        editable: false,
        topic: "marker-foot".into(),
        ordinal: 0,
    };
    let parts = [
        ("key".into(), Value::String(String::new())),
        ("title".into(), Value::String(row.title.clone())),
        ("content".into(), Value::String(row.content.clone())),
        ("editable".into(), Value::Bool(false)),
        ("topic".into(), Value::String(row.topic.clone())),
        ("ordinal".into(), Value::Int(0)),
    ]
    .into();
    screen.set_fields(vec![row]);
    live.set(
        "fields",
        Value::RecordList(RecordList::new(
            "FormValue",
            vec![RecordValue::new("FormValue", parts)],
        )),
    )?;
    let context = xrack_runtime::LocaleContext::default();
    xrack_runtime::ComponentExt::set_locale_context(left.component(), context.clone());
    xrack_runtime::ComponentExt::set_locale_context(&live, context.clone());
    for (language, label) in [("en-US", "Footstep"), ("zh-CN", "脚步")] {
        context.set_locale(language)?;
        left.resize(size);
        right.resize(size);
        assert!(visible(left.scene(), label), "{language} compiled marker");
        assert!(
            visible(right.scene(), label),
            "{language} interpreted marker"
        );
    }
    left.resize(size);
    right.resize(size);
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

pub(super) fn visible(n: &xrack_runtime::Node, label: &str) -> bool {
    n.text("text").is_some_and(|v| v.contains(label))
        || n.children.iter().any(|child| visible(child, label))
}

#[test]
fn translating_the_tools_preserves_the_active_edit_and_property_values() -> Result<()> {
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
    assert!(!ui.get_tools().is_empty() && ui.get_tools().len() < n);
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
    // A transient preview is not itself an undoable document change.
    let sample = s.map.sample_light()?;
    s.map.stage.borrow_mut().art.baked = Some(sample);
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

#[test]
fn rebake_imported_sections_clear_save_and_undo_share_a_document() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("island.xrworld");
    let mut options = options(Sample::Map);
    let mut s = Session::new(&options)?;
    s.map.bake_section()?;
    s.save(&file)?;
    options.source = Some(file);
    let mut s = Session::new(&options)?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    assert!(ui.get_light_baked());
    s.property("hp", "57")?;
    s.publish(&mut ui, true)?;
    assert!(!ui.get_light_baked());
    s.map.bake_light()?;
    let out = dir.path().join("copy/map.xrworld");
    s.save(&out)?;
    let cooked = tiled::Imported::reopen(&out)?;
    assert_eq!(cooked.index.irradiance.len(), 1);
    let bounds = s.map.stage.borrow().art.bounds;
    let restored = cooked.preview_pages(bounds)?.ok_or("Missing bake")?;
    let stage = s.map.stage.borrow();
    assert_eq!(
        restored.indirect,
        stage.art.baked.as_ref().unwrap().indirect
    );
    drop(stage);
    s.command("lightmap", 0)?;
    s.publish(&mut ui, true)?;
    assert!(!ui.get_light_baked() && s.map.dirty());
    s.save(&out)?;
    assert_eq!(tiled::Imported::reopen(&out)?.page_count(), 0);
    s.command("undo", 0)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_light_baked() && s.map.dirty());
    s.command("redo", 0)?;
    s.publish(&mut ui, true)?;
    assert!(!ui.get_light_baked() && !s.map.dirty());
    Ok(())
}

#[test]
fn preview_controller_keeps_input_changes_across_seek_and_refreshes_the_active_card() -> Result<()>
{
    let mut s = Session::new(&options(Sample::Skin))?;
    s.command("tool", 20)?;
    s.property("states-data",r#"{"entry":"Cruise","states":{"Cruise":{"parameter":"","points":[{"at":0,"clip":"Swim"}]},"Surge":{"parameter":"","points":[{"at":0,"clip":"Swim"}]}},"transitions":[{"from":"Cruise","to":"Surge","gate":{"Above":["trigger",0.5]},"fade_ms":175,"minimum_ms":50},{"from":"Surge","to":"Cruise","gate":{"After":660},"fade_ms":220,"minimum_ms":50}]}"#)?;
    let mut ui = AtelierDesk::new();
    for (tick, signal, expected) in [
        (36, Some(0), "Cruise"),
        (37, Some(1), "Surge"),
        (43, Some(0), "Surge"),
        (76, None, "Cruise"),
        (43, None, "Surge"),
        (36, None, "Cruise"),
        (76, None, "Cruise"),
    ] {
        s.tick = tick;
        if let Some(v) = signal {
            s.property("states-parameters", &format!("{{\"trigger\":{v}}}"))?;
        }
        s.publish(&mut ui, signal.is_some())?;
        let active = ui
            .get_nodes()
            .iter()
            .filter(|i| i.tone == Color(panel::MINT))
            .map(|i| i.title.clone())
            .collect::<Vec<_>>();
        assert_eq!(active, [expected], "tick {tick}");
        let legend = ui.get_legend();
        assert_eq!(legend.kind, "state-time");
        assert_eq!(legend.a, expected);
        if tick == 37 {
            assert_eq!(legend.b, "16");
        }
        if tick == 43 {
            assert_eq!(legend.b, "116");
        }
    }
    Ok(())
}

#[test]
fn material_resolution_reaches_ordinary_tiles() -> Result<()> {
    let map = demos::island()?;
    let mut pack = map.sprites(Default::default())?;
    let mut art = view::Artwork::new([800., 308.]);
    for key in pack.book.sprites.keys() {
        pack.book.materials.insert(
            key.clone(),
            art::Material {
                smooth: true,
                cast: 4,
                emission: [3., 2., 1.],
                ..Default::default()
            },
        );
        assert!(pack.book.material(key, 0, Default::default())?.smooth);
    }
    let library = art.mount(pack.book, pack.atlas)?;
    assert!(library.map(&mut art, &map.index, &map.map, 0, 0)? > 0);
    assert!(
        art.draws.iter().all(|d| d.material.smooth
            && d.material.cast == 4
            && d.material.emission == [3., 2., 1.])
    );
    Ok(())
}

#[test]
fn selected_emitter_uses_its_external_channel_even_when_links_move() -> Result<()> {
    let mut graph = demos::impact();
    let mut layer = graph.emitters[0].clone();
    layer.name = "foam".into();
    graph.emitters.push(layer);
    graph.channels.push("splash".into());
    graph.links.push(fx::Link::new(
        None,
        fx::Signal::Channel("splash".into()),
        "foam",
        12,
    ));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("spray.xrvfx");
    std::fs::write(&path, graph.encode()?).map_err(err)?;
    let mut o = options(Sample::Aurora);
    o.source = Some(path);
    o.tick = 0;
    let mut s = Session::new(&o)?;
    let page = graph::pages(s.effect.doc.asset())
        .iter()
        .position(|s| matches!(s,Page::Layer(name,fx::Stage::Update) if name=="foam"))
        .unwrap();
    s.effect.select(page)?;
    s.stroke("begin", [400., 154.], [0.; 2])?;
    s.effect.seek(4)?;
    let report = s.effect.timeline.report();
    assert_eq!(report.layer_counts[0].1, 0);
    assert_eq!(report.layer_counts[1].1, 12);
    s.property("preview-event", "break")?;
    s.effect.doc.edit(|g| {
        g.links.reverse();
        Ok(())
    })?;
    s.effect.synchronize()?;
    s.effect.trigger(400., 154.)?;
    let [Command::Trigger(e)] = s.effect.timeline.inputs(4) else {
        return Err("No event".into());
    };
    assert_eq!(
        Some(e.signals()),
        s.effect
            .program
            .signal(&fx::Signal::Channel("break".into()))
    );
    Ok(())
}

#[test]
fn moving_a_blend_sample_and_previewing_input_survive_reopen() -> Result<()> {
    let mut state = Session::new(&options(Sample::Skin))?;
    state.command("tool", 20)?;
    let mut ui = AtelierDesk::new();
    state.publish(&mut ui, true)?;
    state.canvas("blend-grid", 0, 0, 0., 0.)?;
    state.publish(&mut ui, true)?;
    assert!(ui.get_controller_view() && !ui.get_blend_wires().is_empty());
    assert_eq!(ui.get_blend_points().len(), 10);
    state.canvas("blend-start", 0, 0, 200., 108.)?;
    state.canvas("blend-end", 0, 0, 180., 120.)?;
    state.canvas("blend-start", 0, 0, 120., 133.)?;
    state.canvas("blend-end", 0, 0, 120., 133.)?;
    state.publish(&mut ui, true)?;
    let cursor = ui.get_blend_points().last().cloned().unwrap();
    assert!((cursor.x - 120.).abs() < 0.01);
    state.property("states-layer", "Swim")?;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("hero.xratlas");
    state.export(&target, 1, 1)?;
    let asset = sprites::Bundle::open(&target)?;
    let graph = &asset.book.rigs.values().next().unwrap().motion.graph;
    assert_eq!(graph.overlays.len(), 1);
    let p = &graph.states.values().next().unwrap().points[1];
    assert_eq!([p.at, p.y], [0.78, -0.13]);
    Ok(())
}

#[test]
fn painted_caster_and_cutouts_are_portable_and_undoable() -> Result<()> {
    let mut s = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    s.command("tool", 23)?;
    for p in [[340., 125.], [445., 125.], [445., 173.], [340., 173.]] {
        s.stroke("begin", p, [0.; 2])?;
        s.stroke("end", p, [0.; 2])?;
    }
    let scratch = tempfile::tempdir().unwrap();
    assert!(s.skin.dirty());
    assert!(s.skin.save(&scratch.path().join("body.xrsprite")).is_err());
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_legend().kind, "contour-points");
    assert_eq!(ui.get_legend().a, "4");
    assert!(s.skin.export(&scratch.path().join("body.xratlas")).is_err());
    assert!(s.skin.select(0).is_err());
    assert!(scratch.path().read_dir().unwrap().next().is_none());
    s.command("undo", 0)?;
    s.stroke("begin", [340., 173.], [0.; 2])?;
    s.stroke("end", [340., 173.], [0.; 2])?;
    s.command("tool", 24)?;
    s.publish(&mut ui, true)?;
    assert!(
        !s.skin
            .stage
            .borrow()
            .art
            .lighting_for_pose()?
            .edges
            .is_empty()
    );
    s.command("undo", 0)?;
    s.publish(&mut ui, true)?;
    assert!(
        s.skin
            .stage
            .borrow()
            .art
            .lighting_for_pose()?
            .edges
            .is_empty()
    );
    s.command("redo", 0)?;
    s.property("mat-smooth", "true")?;
    s.property("mat-dissolve", "0.3")?;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("body.xratlas");
    s.export(&out, 1, 1)?;
    let asset = sprites::Bundle::open(&out)?;
    let key = asset.book.materials.keys().next().unwrap();
    let material = asset.book.material(key, 0, Default::default())?;
    assert_eq!(asset.book.sprites[key].silhouette.len(), 1);
    assert!(material.shadow == art::ShadowSource::Outline && material.smooth);
    assert_eq!(material.dissolve, 0.3);
    s.property("mat-source", "Alpha")?;
    s.property("mat-dissolve", "1")?;
    s.publish(&mut ui, true)?;
    assert!(
        s.skin
            .stage
            .borrow()
            .art
            .lighting_for_pose()?
            .edges
            .is_empty()
    );
    Ok(())
}

#[test]
fn scene_light_envelopes_are_independent_of_drawing_halos_and_replay_at_the_same_tick() -> Result<()>
{
    let mut o = options(Sample::Aurora);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lamp.xrvfx");
    std::fs::write(&path, demos::impact().encode()?).map_err(err)?;
    o.source = Some(path);
    o.tick = 0;
    let mut s = Session::new(&o)?;
    let mut ui = AtelierDesk::new();
    s.property("lamp-enabled", "true")?;
    s.property("halo-enabled", "false")?;
    s.property("lamp-setup",r#"{"anchor":"Ballistic","range":3,"color":[1,0.15,0.08],"seconds":0.3,"shadows":true,"limit":1}"#)?;
    s.publish(&mut ui, true)?;
    s.command("event-fire", 0)?;
    s.world = true;
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_lamps().len(), 1);
    assert!(ui.get_lamps()[0].casts_shadow);
    assert!(
        s.effect.doc.asset().emitters[0]
            .outputs
            .iter()
            .all(|o| !matches!(o, fx::Output::Light { .. }))
    );
    s.command("seek", 7)?;
    s.publish(&mut ui, true)?;
    let p = ui.get_lamps()[0].y;
    assert!(p > 0.);
    s.command("seek", 24)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_lamps().is_empty());
    s.command("seek", 7)?;
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_lamps()[0].y, p);
    Ok(())
}

#[test]
fn a_platform_can_be_previewed_undone_and_reloaded_with_its_collision_shape() -> Result<()> {
    let mut s = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    s.property("platform-one-way", "true")?;
    s.property("platform-travel", "[26,12]")?;
    s.property("platform-period", "800")?;
    assert!(s.property("platform-period", "0").is_err());
    s.property(
        "tile-contours",
        r#"[{"vertices":[[-0.5,0.5],[0.5,-0.5],[0.5,0.5]]}]"#,
    )?;
    s.tick = 24;
    s.publish(&mut ui, true)?;
    let id = s.map.brush;
    let tile = &s.map.source.map.palette[&id];
    assert_eq!(tile.displacement(400), [26., 12.]);
    let shapes = tile.outlines.clone();
    s.command("undo", 0)?;
    assert_ne!(s.map.source.map.palette[&id].outlines, shapes);
    s.command("redo", 0)?;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moving.xrworld");
    s.save(&path)?;
    let reopened = tiled::Imported::reopen(&path)?;
    assert_eq!(reopened.map.palette[&id].outlines, shapes);
    assert!(reopened.map.palette[&id].platform.unwrap().one_way);
    Ok(())
}

#[test]
fn reusable_stage_assets_keep_overrides_and_reject_a_bad_reload_without_losing_the_last_view()
-> Result<()> {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let atlas = root.join("hero.xratlas");
    Session::new(&options(Sample::Skin))?.export(&atlas, 1, 1)?;
    let mut v = demos::impact();
    v.space = fx::Space::Canvas;
    let effect = root.join("sparks.xrvfx");
    let bytes = v.encode()?;
    std::fs::write(&effect, &bytes).unwrap();
    let mut s = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    s.command("workspace", 4)?;
    s.production.drop_files(
        &[
            atlas.to_string_lossy().into_owned(),
            effect.to_string_lossy().into_owned(),
        ],
        [400., 154.],
    )?;
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_mode(), 4);
    assert_eq!(ui.get_stage_tracks().len(), 1);
    assert_eq!(
        s.production.player.plan.scene.casts[0].actor.as_deref(),
        Some("hero")
    );
    assert_eq!(s.production.player.plan.scene.actors[0].at, [640., 360.]);
    let initial = s.production.binding.clone();
    assert!(s.property("cast-socket", "missing").is_err());
    assert_eq!(s.production.binding, initial);
    s.property("cast-socket", "joint-1")?;
    s.command("seek", 7)?;
    s.command("stage-event", 0)?;
    s.command("stage-copy", 0)?;
    s.property("cast-offset", "[14,2]")?;
    let scene = &s.production.player.plan.scene;
    assert_eq!(scene.casts[0].skill, scene.casts[1].skill);
    assert_ne!(scene.casts[0].offset, scene.casts[1].offset);
    s.canvas("stage-cue", 0, 1, 15., 0.)?;
    assert_eq!(s.production.player.plan.skills[0].script.cues[1].tick, 10);
    assert_eq!(s.production.player.plan.skills[1].script.cues[1].tick, 10);
    s.command("undo", 0)?;
    assert_eq!(s.production.player.plan.skills[1].script.cues[1].tick, 7);
    s.command("redo", 0)?;
    let before = s.production.binding.clone();
    std::fs::write(&effect, b"broken graph").unwrap();
    assert!(s.command("sample", 0).is_err());
    assert_eq!(s.production.binding, before);
    s.publish(&mut ui, true)?;
    std::fs::write(&effect, bytes).unwrap();
    s.command("sample", 0)?;
    assert_ne!(s.production.binding, before);
    let id = s.production.player.plan.identity()?;
    let save = root.join("publish/test.xrstage");
    s.save(&save)?;
    assert!(!s.production.dirty());
    assert_eq!(s.production.player.plan.identity()?, id);
    let cache = root.join("test.xrtake");
    s.cache(&cache)?;
    s.command("stage-tier", 0)?;
    s.production.replay(&cache)?;
    assert!(s.production.player.baked());
    s.command("seek", 11)?;
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_stage_keys().len(), 4);
    assert_eq!(s.production.player.frame.triggers.len(), 1);
    assert_eq!(ui.get_ticks(), 11);
    s.command("stage-take", 0)?;
    assert!(!s.production.player.baked());
    Ok(())
}

#[test]
fn typed_trigger_fields_and_contact_properties_are_checked_before_scheduling() -> Result<()> {
    let mut graph = demos::impact();
    graph.attributes = vec!["amount".into()];
    graph.payloads.insert(
        "break".into(),
        [("amount".into(), fx::FieldType::Integer)].into(),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.xrvfx");
    std::fs::write(&path, graph.encode()?).unwrap();
    let mut o = options(Sample::Aurora);
    o.source = Some(path);
    o.tick = 0;
    let mut s = Session::new(&o)?;
    s.property("event-position", "[13.75,-4,2]")?;
    assert!(s.property("event-position", "[0,0]").is_err());
    assert!(s.property("event-position", "[0,0,2e30]").is_err());
    s.property("event-velocity", "[4,5,0]")?;
    s.property("event-impact", "0.7")?;
    s.property("event-value/amount", "9")?;
    assert!(s.property("event-value/amount", "2.75").is_err());
    assert!(s.property("preview-event", "oops").is_err());
    s.command("event-fire", 0)?;
    let [Command::Trigger(event)] = s.effect.timeline.inputs(0) else {
        return Err("Missing input".into());
    };
    assert_eq!(
        event.payload(&s.effect.program, "break")?["amount"],
        fx::Datum::Integer(9)
    );
    assert_eq!(event.particle.position(), [13.75, -4., 2.]);
    assert_eq!(event.particle.data[fx::VEL][0], 4.);
    assert_eq!(event.particle.data[fx::HIT][3], 0.7);
    let pointer = s.effect.effect_point([510., 82.]);
    s.effect.trigger(510., 82.)?;
    s.command("event-fire", 0)?;
    let [Command::Trigger(repeated)] = s.effect.timeline.inputs(2) else {
        return Err("Expected a repeated event".into());
    };
    assert_eq!(repeated.particle.position(), pointer);
    Ok(())
}

#[test]
fn moving_actor_and_bound_light_survive_a_template_export_with_generated_water() -> Result<()> {
    let root = tempfile::tempdir().unwrap();
    let mut s = Session::new(&options(Sample::Skin))?;
    let file = root.path().join("actor.xratlas");
    s.export(&file, 1, 1)?;
    s.command("workspace", 4)?;
    s.property("stage-file", file.to_str().unwrap())?;
    s.property("actor-path", r#"[{"tick":20,"at":[740,360]}]"#)?;
    s.property("stage-template", "fire")?;
    s.property("stage-template", "wave")?;
    s.property("stage-template", "entry")?;
    s.command("seek", 21)?;
    let play = &s.production.player;
    assert_eq!(play.frame.splashes, 2);
    assert!(play.frame.water_volume > 0.);
    let flash = play.players[0].planar_lights(4)?;
    assert_eq!(flash.len(), 1);
    assert_eq!(flash[0].position, [740., 360.]);
    let path = root.path().join("release/session.xrstage");
    s.export(&path, 1, 1)?;
    let mut o = options(Sample::Map);
    o.source = Some(path);
    o.tick = 21;
    let loaded = Session::new(&o)?;
    let play = &s.production.player;
    assert_eq!(loaded.production.player.frame.surface, play.frame.surface);
    assert_eq!(
        loaded.production.player.particle_count(),
        play.particle_count()
    );
    assert_eq!(
        loaded.production.player.plan.identity()?,
        play.plan.identity()?
    );
    Ok(())
}

#[test]
fn stage_binding_picker_infers_custom_fields_and_never_changes_its_external_graph() -> Result<()> {
    let mut graph = demos::impact();
    graph.space = fx::Space::Canvas;
    graph.types.insert("time".into(), fx::FieldType::Scalar);
    graph.parameters.insert("time".into(), [0.; 4]);
    graph.attributes = vec!["emit".into()];
    graph.payloads.insert(
        "break".into(),
        [("emit".into(), fx::FieldType::Point)].into(),
    );
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("burst.xrvfx");
    let bytes = graph.encode()?;
    std::fs::write(&path, &bytes).unwrap();
    let mut s = Session::new(&options(Sample::Aurora))?;
    s.command("workspace", 4)?;
    s.property("stage-file", path.to_str().unwrap())?;
    s.canvas("stage-cue", 0, 0, 0., 0.)?;
    s.command("select-source", 0)?;
    s.command("bind-port", 0)?;
    let stage = &s.production.player;
    let trigger = &stage.frame.triggers[0];
    assert_eq!(
        trigger
            .event
            .payload(&stage.plan.skills[0].program, "break")?["emit"],
        fx::Datum::Point([0., 0., 0.])
    );
    let raw = stage
        .frame
        .bindings
        .iter()
        .find(|v| v.field == "break.emit")
        .unwrap();
    assert_eq!(raw.value, fx::Datum::Point([640., 360., 0.]));
    let local = trigger.event.particle.position();
    let world = stage
        .plan
        .placement(0, stage.frame.anchors[0])
        .map([local[0], local[1]]);
    assert_eq!(world, [640., 360.]);
    assert!(stage.plan.scene.casts[0].local);
    s.command("select-port", 0)?;
    s.command("bind-port", 0)?;
    s.command("seek", 61)?;
    assert_eq!(s.production.player.frame.values[0].2[0], 1.);
    s.command("reset-port", 0)?;
    assert!(s.production.player.frame.values.is_empty());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    Ok(())
}

#[test]
fn map_markers_and_splines_resolve_companions_after_a_second_book() -> Result<()> {
    let mut m = demos::island()?;
    let mut art = view::Artwork::new([800., 308.]);
    art.textures.push(art::Image::blank([1, 1])?);
    let layer = m.index.layers[0].key;
    let id = 3;
    m.index.landmarks.push(art::Landmark {
        id: 739,
        layer,
        shape: art::ObjectShape::Tile(art::Tile::new(id)),
        name: "Fixture".into(),
        class: String::new(),
        visible: true,
        template: None,
        projection: art::Transform::default(),
        at: [75., 77.],
        size: [32.; 2],
        angle: 0.,
        properties: Default::default(),
    });
    let key = |at| art::Control {
        at,
        width: 7.,
        incoming: [0.; 2],
        outgoing: [0.; 2],
    };
    m.index.strips.push(art::Strip {
        layer,
        path: art::Path {
            closed: true,
            keys: vec![
                key([25., 32.]),
                key([200., 32.]),
                key([200., 152.]),
                key([25., 152.]),
            ],
        },
        border: id,
        fill: Some(id),
        repeat: 18.,
        solid: false,
        occludes: false,
        tolerance: 0.1,
        decorations: vec![art::Decoration::along(id, 42.)],
    });
    for sprite in &m.images {
        m.surfaces.insert(
            sprite.key.clone(),
            art::SurfaceMaps {
                material: art::Material {
                    smooth: true,
                    cast: 8,
                    lights: 2,
                    emission: [1., 0., 0.],
                    ..Default::default()
                },
                channels: [
                    Some(sprite.image.clone()),
                    None,
                    None,
                    Some(sprite.image.clone()),
                ],
                ..Default::default()
            },
        );
    }
    let bundle = m.sprites(Default::default())?;
    let lib = art.mount(bundle.book, bundle.atlas)?;
    let before = lib.map(&mut art, &m.index, &m.map, 10, 42)?;
    assert!(before > 196);
    assert!(art.draws.iter().any(|d| d.key.order == 1));
    assert!(
        art.draws
            .iter()
            .all(|d| d.material.normals.is_some_and(|p| p >= 2)
                && d.material.glow.is_some_and(|p| p >= 2)
                && d.material.lights == 2
                && d.material.cast == 8
                && d.material.smooth)
    );
    art.view().validate()?;
    Ok(())
}

#[test]
fn a_scrub_uses_the_same_spring_history_as_continuous_motion() -> Result<()> {
    let mut s = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    s.skin.joint = 2;
    s.command("tool", 19)?;
    s.command("tool", 20)?;
    for i in 0..=45 {
        s.tick = i;
        s.publish(&mut ui, i == 0)?;
    }
    let pose = || -> Result<art::Pose> {
        s.skin
            .stage
            .borrow()
            .art
            .skins
            .values()
            .next()
            .map(|a| a.pose.clone())
            .ok_or("No skinned draw".into())
    };
    let expected = pose()?;
    for tick in [12, 45] {
        s.command("seek", tick)?;
        s.publish(&mut ui, true)?;
    }
    let stage = s.skin.stage.borrow();
    assert_eq!(stage.art.skins.values().next().unwrap().pose, expected);
    Ok(())
}

#[test]
fn watched_graph_and_mesh_publish_without_linking_assets_into_the_player() -> Result<()> {
    use xrack::game::stage2d as seq;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("leaf.obj");
    std::fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let effect = fx::EffectGraph {
        emitters: vec![fx::Layer {
            outputs: vec![fx::Output::Mesh {
                asset: "leaf.obj".into(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let graph = root.join("effect.xrvfx");
    let original = effect.encode()?;
    std::fs::write(&graph, &original).unwrap();
    let mut scene = seq::Scene::default();
    scene.casts.push(seq::Cast {
        id: "leaves".into(),
        skill: "effect.xrvfx".into(),
        ..Default::default()
    });
    let input = root.join("hero.xrstage");
    std::fs::write(&input, scene.encode()?).unwrap();
    let mut desk = production::Desk::open(Some(&input), None, 3)?;
    let initial = desk.binding.clone();
    std::fs::write(&graph, "broken").unwrap();
    let message = desk.poll(1.).unwrap_err();
    assert!(message.contains("leaves") && message.contains("Kept last"));
    assert_eq!(initial, desk.binding);
    std::fs::write(&graph, original).unwrap();
    assert!(desk.poll(0.75)?);
    assert_ne!(desk.binding, initial);
    assert_eq!(desk.tick(), 3);
    let out = root.join("publish");
    let dest = out.join("copy.xrstage");
    desk.save(&dest, false)?;
    let scene = seq::Scene::decode(&std::fs::read(&dest).unwrap())?;
    assert!(out.join(&scene.geometry["leaf.obj"].file).is_file());
    let mut native =
        effects::stage2d::Production::open(scene.clone(), fx::DeviceTier::Desktop, |key| {
            assert!(!key.ends_with(".obj"));
            std::fs::read(out.join(key)).map_err(err)
        })?;
    native.seek(3)?;
    assert_eq!(native.plan.identity()?, desk.player.plan.identity()?);
    assert!(
        effects::stage2d::Production::open(scene, fx::DeviceTier::Desktop, |key| {
            if key.ends_with(".xra") {
                return Ok(vec![7; 40]);
            }
            std::fs::read(out.join(key)).map_err(err)
        })
        .is_err()
    );
    Ok(())
}

#[test]
fn painted_tile_collision_and_material_reimport_round_trip_as_runtime_pages() -> Result<()> {
    let mut s = Session::new(&options(Sample::Map))?;
    let mut ui = AtelierDesk::new();
    s.publish(&mut ui, true)?;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lit.xrm2d");
    std::fs::write(
        &path,
        r#"{"settings":{"smooth":true,"lights":12,"cast":8,"emission":[0.5,0.2,0.1]}}"#,
    )
    .unwrap();
    let initial = s.map.source.map.layout;
    let layer = s.map.source.index.layers[0].key;
    let mut cell = None;
    s.map
        .source
        .map
        .visit(layer, [[-20, -20], [20, 20]], |p, _, _| {
            let at = initial.center(p);
            if cell.is_none() && (60.0..740.).contains(&at[0]) && (42.0..266.).contains(&at[1]) {
                cell = Some(p);
            }
        })?;
    let cell = cell.ok_or("No visible test tile")?;
    let at = initial.center(cell);
    let id = s.map.source.map.get(layer, cell).unwrap().id;
    s.command("tool", 27)?;
    for p in [[-3., -2.], [3., -2.], [3., 2.]] {
        s.stroke("begin", translate(at, p), [0.; 2])?;
        s.stroke("end", translate(at, p), [0.; 2])?;
    }
    s.command("tool", 28)?;
    assert_eq!(s.map.brush, id);
    assert!(s.map.source.map.palette[&id].solid);
    assert_eq!(s.map.source.map.palette[&id].outlines[0].vertices.len(), 3);
    s.command("lightmap", 0)?;
    s.property("tile-material", path.to_str().unwrap())?;
    s.publish(&mut ui, true)?;
    assert!(!ui.get_light_baked());
    assert!(
        s.map
            .stage
            .borrow()
            .art
            .draws
            .iter()
            .any(|d| d.material.smooth && d.material.cast == 8)
    );
    s.command("undo", 0)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_light_baked());
    s.command("redo", 0)?;
    let destination = dir.path().join("map.xrworld");
    s.save(&destination)?;
    let map = tiled::Imported::reopen(&destination)?;
    let mat = map.surfaces[&map.map.palette[&id].frame].material;
    assert_eq!(mat.emission, [0.5, 0.2, 0.1]);
    assert_eq!(mat.lights, 12);
    Ok(())
}

#[test]
fn stage_multifile_drop_preserves_coordinates_in_both_backends()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use xrack_runtime::{Component, DragEvent, Length};
    let path = "crates/xrack-game-editor/ui/assets/atelier.xr";
    let mut compiled =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(path)?, path, Default::default())?;
    let cat = compiled.take_translation_catalog();
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&compiled.module, path, cat)?;
    let mut live = program.create("AtelierDesk")?;
    let mut native = AtelierDesk::new();
    native.set_mode(4);
    live.set("mode", Value::Int(4))?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let dst = a.clone();
    let _a = native
        .place_files()
        .connect(move |(items, x, y)| dst.borrow_mut().push((items.clone(), [*x, *y])));
    let dst = b.clone();
    let _b = live.connect("place-files", move |values| {
        if let [Value::StringList(paths), Value::Float(x), Value::Float(y)] = values {
            dst.borrow_mut().push((paths.clone(), [*x, *y]));
        }
    })?;
    let size = Size::new(1360., 854.);
    let path = UiDriver::headless(live.clone(), size).path("asset-drop");
    let files: Arc<[String]> = vec!["actor.xratlas".to_string(), "fire.xrvfx".to_string()].into();
    for ui in [&mut native as &mut dyn Component, &mut live] {
        let scene = ui.render_shared();
        assert!(ui.drag_event_at(&scene, &path, &DragEvent::FilesEntered(files.clone())));
        assert!(ui.drag_event_at(
            &scene,
            &path,
            &DragEvent::Moved {
                x: Length(311.5),
                y: Length(164.)
            }
        ));
        assert!(ui.drag_event_at(&scene, &path, &DragEvent::FilesDropped(files.clone())));
    }
    assert_eq!(*a.borrow(), [(files.to_vec(), [311.5, 164.])]);
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn a_recorded_controller_plays_on_the_attached_stage_actor_after_reopen() -> Result<()> {
    let mut state = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    state.skin.joint = 2;
    state.command("tool", 19)?;
    state.command("tool", 20)?;
    state.canvas("blend-grid", 0, 0, 0., 0.)?;
    state.command("seek", 9)?;
    state.property("states-parameters", r#"{"x":1.0,"y":0.0}"#)?;
    state.publish(&mut ui, true)?;
    state.command("seek", 24)?;
    state.publish(&mut ui, true)?;
    let before = state
        .skin
        .stage
        .borrow()
        .art
        .skins
        .values()
        .next()
        .unwrap()
        .pose
        .clone();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("hero.xratlas");
    state.export(&path, 1, 1)?;
    state.command("workspace", 4)?;
    state.property("stage-file", path.to_str().unwrap())?;
    state.command("tool", 10)?;
    state.command("seek", 24)?;
    let input = &state.production.player.plan.scene.actors[0].controller;
    assert_eq!(input.as_ref().unwrap().changes[&9]["x"], 1.);
    let scene = temp.path().join("target/sample.xrstage");
    state.save(&scene)?;
    let mut reloaded = production::Desk::open(Some(&scene), None, 24)?;
    reloaded.seek(8)?;
    reloaded.seek(24)?;
    let expected = state.production.player.stage.borrow();
    let actual = reloaded.player.stage.borrow();
    let (&id, rig) = expected.art.skins.iter().next().unwrap();
    assert_eq!(rig.pose, before);
    assert!(!reloaded.player.frame.poses.is_empty());
    assert_eq!(rig.pose, actual.art.skins[&id].pose);
    Ok(())
}

#[test]
fn paused_stage_shows_rig_markers_and_filters_without_editing() -> Result<()> {
    use xrack::game::stage2d::MotionCue;
    let mut state = Session::new(&options(Sample::Stage))?;
    let tick = state.production.player.frame.tick;
    let mut ui = AtelierDesk::new();
    ui.set_playing(false);
    let marker = |actor: &str, name: &str| MotionCue {
        slot: None,
        section: None,
        actor: actor.into(),
        part: "Hull".into(),
        tick,
        cast: None,
        marker: art::FiredCue {
            track: art::CueTrack::Clip,
            at_ms: 100,
            clip: "Run".into(),
            cue: art::Cue {
                kind: art::CueKind::Foot,
                name: name.into(),
                at_ms: 20,
                joint: Some(0),
            },
        },
    };
    state.production.player.frame.motion_cues =
        vec![marker("Dawn", "Stone"), marker("Jade", "Wood")];
    state.property("stage-filter", "stoNE")?;
    assert!(!state.needs_probe());
    assert!(state.inspect);
    state.production.publish(&mut ui, true);
    state.production.pose(&mut ui);
    assert_eq!(ui.get_legend().kind, "stage-markers");
    assert_eq!(ui.get_legend().c, "Stone");
    let fields = ui.get_fields();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[1].topic, "marker-foot");
    assert!(!fields[1].editable);
    assert!(fields[1].content.contains("20 ms"));
    assert!(!state.production.dirty());
    Ok(())
}

#[test]
fn opening_a_draft_cannot_adopt_a_newer_disk_revision() -> Result<()> {
    use atelier::production::Document;
    use xrack::game::{stage2d as seq, vfx::DeviceTier};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let stage = root.join("loaded.xrstage");
    let file = root.join("burst.xrskill");
    std::fs::write(root.join("impact.xrvfx"), demos::impact().encode()?).unwrap();
    let mut skill = seq::Skill {
        graph: "impact.xrvfx".into(),
        ..Default::default()
    };
    let mut scene = seq::Scene::default();
    scene.casts.push(seq::Cast {
        id: "Burst".into(),
        skill: "burst.xrskill".into(),
        ..Default::default()
    });
    std::fs::write(&file, skill.encode()?).unwrap();
    std::fs::write(&stage, scene.encode()?).unwrap();
    let doc = Document::open(&stage)?;
    let linked = doc.launch(root, DeviceTier::Desktop, 0)?;
    doc.revisions(root, Some(&stage), &linked.plan)?;
    // A second process writes after decoding but before the version snapshot.
    scene.duration += 1;
    std::fs::write(&stage, scene.encode()?).unwrap();
    assert!(doc.revisions(root, Some(&stage), &linked.plan).is_err());
    std::fs::write(&stage, doc.scene.encode()?).unwrap();
    skill.cues.push(seq::Marker {
        tick: 3,
        action: seq::Action::Camera {
            offset: [1., 1.],
            duration: 5,
        },
    });
    std::fs::write(&file, skill.encode()?).unwrap();
    assert!(doc.revisions(root, Some(&stage), &linked.plan).is_err());
    let fresh = doc.launch(root, DeviceTier::Desktop, 0)?;
    doc.revisions(root, Some(&stage), &fresh.plan)?;
    Ok(())
}

#[test]
fn concurrent_skill_writers_cannot_discard_a_newer_timeline() -> Result<()> {
    use xrack::game::stage2d as seq;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let main = dir.join("scene.xrstage");
    let shared = dir.join("burst.xrskill");
    std::fs::write(dir.join("impact.xrvfx"), demos::impact().encode()?).unwrap();
    let script = seq::Skill {
        graph: "impact.xrvfx".into(),
        ..Default::default()
    };
    std::fs::write(&shared, script.encode()?).unwrap();
    let mut scene = seq::Scene::default();
    scene.casts.push(seq::Cast {
        id: "Burst".into(),
        skill: "burst.xrskill".into(),
        ..Default::default()
    });
    std::fs::write(&main, scene.encode()?).unwrap();
    let mut a = production::Desk::open(Some(&main), None, 27)?;
    let mut b = production::Desk::open(Some(&main), None, 51)?;
    a.cue("add-camera")?;
    b.cue("add-camera")?;
    b.save(&main, true)?;
    let saved = std::fs::read(&shared).unwrap();
    assert_eq!(seq::Skill::decode(&saved)?.cues[0].tick, 51);
    assert!(a.save(&main, true).is_err());
    assert!(a.poll(1.).is_err());
    a.edit("stage-duration", "239")?;
    let sibling = dir.join("variant.xrstage");
    assert!(a.save(&sibling, true).is_err());
    assert!(!sibling.exists());
    assert!(a.dirty());
    assert_eq!(std::fs::read(&shared).unwrap(), saved);
    let independent = dir.join("copy/variant.xrstage");
    a.save(&independent, true)?;
    assert!(!a.dirty());
    assert_eq!(
        seq::Skill::decode(&std::fs::read(dir.join("copy/burst.xrskill")).unwrap())?.cues[0].tick,
        27
    );
    assert_eq!(std::fs::read(&shared).unwrap(), saved);
    b.seek(65)?;
    b.cue("add-camera")?;
    b.save(&main, true)?;
    assert_eq!(
        seq::Skill::decode(&std::fs::read(&shared).unwrap())?
            .cues
            .len(),
        2
    );
    Ok(())
}

#[test]
fn shared_skill_requires_an_explicit_owner_and_forks_one_instance() -> Result<()> {
    use xrack::game::stage2d as seq;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let skill = dir.join("common.xrskill");
    let effect = dir.join("impact.xrvfx");
    std::fs::write(&effect, demos::impact().encode()?).unwrap();
    let original = seq::Skill {
        graph: "impact.xrvfx".into(),
        ..Default::default()
    }
    .encode()?;
    std::fs::write(&skill, &original).unwrap();
    let level = seq::Scene {
        casts: vec![
            seq::Cast {
                id: "Alpha".into(),
                skill: "common.xrskill".into(),
                ..Default::default()
            },
            seq::Cast {
                id: "Beta".into(),
                skill: "common.xrskill".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    for name in ["A.xrstage", "B.xrstage"] {
        std::fs::write(dir.join(name), level.encode()?).unwrap();
    }
    let mut ui = AtelierDesk::new();
    let mut owner = production::Desk::open(Some(&skill), None, 14)?;
    owner.publish(&mut ui, false);
    assert!(ui.get_choose_owner());
    assert_eq!(ui.get_owner_rows().len(), 4);
    let mut preview = options(Sample::Stage);
    preview.source = Some(skill.clone());
    preview.tick = 32;
    preview.edits.push("stage-context=A.xrstage#Beta".into());
    let mut chosen = Session::new(&preview)?;
    assert_eq!(chosen.summary()["tick"], 32);
    assert_eq!(chosen.summary()["content"]["context"], "A.xrstage#Beta");
    assert_eq!(chosen.production.name(), "A.xrstage");
    let tape = dir.join("checked.xrtake");
    chosen.production.cache(&tape)?;
    // Exercise the actual argument conflicts as well as the session API.
    #[derive(clap::Parser)]
    struct Flags {
        #[command(flatten)]
        options: Options,
    }
    let mut args = <Flags as clap::Parser>::try_parse_from([
        "xrack-atelier",
        "--set",
        "stage-context=A.xrstage#Beta",
        "--replay",
        "checked.xrtake",
        "--tick",
        "32",
        "--check",
    ])
    .map_err(err)?
    .options;
    args.source = Some(skill.clone());
    args.replay = Some(tape);
    args.edits.push("stage-filter=Beta".into());
    let mut replay = Session::new(&args)?;
    replay.property("stage-filter", "Beta")?;
    assert!(replay.inspect);
    assert!(!replay.needs_probe());
    assert_eq!(replay.summary()["tick"], 32);
    assert_eq!(replay.summary()["content"]["context"], "A.xrstage#Beta");
    assert!(replay.production.player.baked());
    args.edits.push("stage-duration=40".into());
    assert!(Session::new(&args).is_err());
    assert!(owner.save(&dir.join("empty.xrstage"), true).is_err());
    owner.choose_owner(3, true)?;
    assert_eq!(owner.name(), "B.xrstage");
    let again = production::Desk::open(Some(&skill), None, 14)?;
    assert_eq!(again.name(), "B.xrstage");
    owner.fork_skill()?;
    owner.cue("add-camera")?;
    owner.save(&dir.join("B.xrstage"), true)?;
    let level = seq::Scene::decode(&std::fs::read(dir.join("B.xrstage")).unwrap())?;
    assert_eq!(level.casts[0].skill, "common.xrskill");
    assert_ne!(level.casts[1].skill, "common.xrskill");
    assert_eq!(std::fs::read(&skill).unwrap(), original);
    assert_eq!(
        seq::Skill::decode(&std::fs::read(dir.join(&level.casts[1].skill)).unwrap())?.cues[0].tick,
        14
    );
    Ok(())
}

#[test]
fn explicit_graph_entry_survives_reordering_and_missing_entry_is_diagnosed() -> Result<()> {
    use xrack::game::stage2d as seq;
    let dir = tempfile::tempdir().unwrap();
    let effect = dir.path().join("burst.xrvfx");
    let mut graph = demos::impact();
    graph.channels.push("dawn".into());
    graph.links.push(fx::Link::new(
        None,
        fx::Signal::Channel("dawn".into()),
        "shower",
        7,
    ));
    std::fs::write(&effect, graph.encode()?).unwrap();
    let mut desk = production::Desk::open(None, None, 0)?;
    desk.drop_files(&[effect.to_string_lossy().into_owned()], [400., 154.])?;
    assert_eq!(
        desk.player.plan.scene.casts[0].event.as_deref(),
        Some("break")
    );
    desk.edit("cast-event", "dawn")?;
    let out = dir.path().join("export/target.xrstage");
    desk.save(&out, true)?;
    let scene = seq::Scene::decode(&std::fs::read(&out).unwrap())?;
    assert_eq!(scene.casts[0].event.as_deref(), Some("dawn"));
    let path = out.parent().unwrap().join(&scene.casts[0].skill);
    graph.links.reverse();
    std::fs::write(&path, graph.encode()?).unwrap();
    let mut reloaded = production::Desk::open(Some(&out), None, 1)?;
    assert_eq!(reloaded.player.frame.triggers[0].channel, "dawn");
    reloaded.seek(8)?;
    reloaded.cue("add-cue")?;
    let seq::Action::Emit(event) = &reloaded.player.plan.skills[0].script.cues[1].action else {
        panic!("missing cue")
    };
    assert_eq!(event.channel, "dawn");
    graph.links.remove(0);
    std::fs::write(&path, graph.encode()?).unwrap();
    assert!(
        production::Desk::open(Some(&out), None, 1)
            .err()
            .unwrap()
            .contains("dawn")
    );
    Ok(())
}

#[test]
fn export_rejects_a_required_input_that_is_missing_after_the_preview_tick() -> Result<()> {
    use xrack::game::stage2d as seq;
    let temp = tempfile::tempdir().unwrap();
    let mut graph = demos::impact();
    graph.attributes = vec!["face".into()];
    graph.payloads.insert(
        "break".into(),
        [("face".into(), fx::FieldType::Direction)].into(),
    );
    let path = temp.path().join("burst.xrvfx");
    std::fs::write(&path, graph.encode()?).unwrap();
    let mut d = production::Desk::open(None, None, 0)?;
    d.drop_files(&[path.to_string_lossy().into_owned()], [400., 154.])?;
    let cues = vec![seq::Marker {
        tick: 58,
        action: seq::Action::Emit(seq::Emission {
            channel: "break".into(),
            fields: [(
                "face".into(),
                seq::Binding {
                    source: seq::Source::Normal,
                    fallback: None,
                },
            )]
            .into(),
            ..Default::default()
        }),
    }];
    d.edit("skill-cues", &pose::json(&cues))?;
    let out = temp.path().join("export/preview.xrstage");
    let problem = d.save(&out, false).unwrap_err();
    assert!(
        problem.contains("frame 59") && problem.contains("break.face"),
        "{problem}"
    );
    assert!(!out.exists());
    assert_eq!(d.tick(), 0);
    Ok(())
}

#[test]
fn streamed_stage_keeps_remote_damage_and_untouched_irradiance_across_camera_cuts() -> Result<()> {
    use effects::stage2d::Production;
    use xrack::game::stage2d::{Action, Cast, Marker, Scene, Skill, StageView, Waypoint};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let mut s = Session::new(&options(Sample::Map))?;
    s.map.source.map.transaction((0..256).map(|i| art::Edit {
        layer: 1,
        at: [(6 + i) * 32, 0],
        value: Some(art::Tile::new(2)),
    }))?;
    s.map.bake_section()?;
    s.save(&base.join("island.xrworld"))?;
    let skill = Skill {
        graph: "impact.xrvfx".into(),
        cues: vec![Marker {
            tick: 3,
            action: Action::BreakTile {
                layer: 1,
                cell: [192, 0],
            },
        }],
        ..Default::default()
    };
    std::fs::write(base.join("impact.xrvfx"), demos::impact().encode()?).unwrap();
    std::fs::write(base.join("break.xrskill"), skill.encode()?).unwrap();
    let near = [400., 154.];
    let far = s.map.source.map.layout.center([192, 0]);
    let mut scene = Scene {
        view: [800., 308.],
        camera: near,
        map: Some("island.xrworld".into()),
        duration: 14,
        casts: vec![Cast {
            id: "break".into(),
            skill: "break.xrskill".into(),
            ..Default::default()
        }],
        camera_path: vec![
            Waypoint { tick: 6, at: near },
            Waypoint { tick: 7, at: far },
            Waypoint { tick: 10, at: far },
            Waypoint { tick: 11, at: near },
        ],
        ..Default::default()
    };
    scene.streaming.lookahead = 0;
    let count = std::cell::Cell::new(0);
    let fetch = |key: &str| {
        if key.ends_with(".xrchunk") {
            count.set(count.get() + 1);
        }
        std::fs::read(base.join(key)).map_err(err)
    };
    let mut view = Production::open(scene.clone(), fx::DeviceTier::Desktop, fetch)?;
    assert_eq!(view.plan.index.as_ref().unwrap().chunks.len(), 260);
    assert_eq!((count.get(), view.resident_regions()), (4, 4));
    let original = view.stage.borrow().art.baked.clone().unwrap();
    view.advance(4)?;
    assert_eq!(view.frame.destroyed.len(), 1);
    assert_eq!(
        view.stage.borrow().art.baked.as_ref().unwrap().indirect,
        original.indirect
    );
    view.advance(3)?;
    let region = art::Region::locate(1, [192, 0]).0;
    assert!(view.resident_map().unwrap().resident(region));
    assert!(view.resident_map().unwrap().get(1, [192, 0]).is_none());
    assert_eq!(view.resident_light_pages(), 0);
    view.advance(4)?;
    assert_eq!(view.resident_regions(), 4);
    assert_eq!(
        view.stage.borrow().art.baked.as_ref().unwrap().indirect,
        original.indirect
    );
    let take = view.plan.record()?;
    take.validate(&view.plan)?;
    view.use_take(Some(std::sync::Arc::new(take)))?;
    view.seek(2)?;
    assert!(view.frame.destroyed.is_empty());
    view.seek(8)?;
    assert!(view.resident_map().unwrap().resident(region));
    assert!(view.resident_map().unwrap().get(1, [192, 0]).is_none());
    scene.streaming.views.push(StageView {
        name: "Scout".into(),
        center: far,
        size: [48., 48.],
        path: vec![],
    });
    let split = Production::open(scene, fx::DeviceTier::Desktop, fetch)?;
    assert!(split.resident_map().unwrap().resident(region));
    assert!(split.resident_regions() < 8);
    Ok(())
}
