use super::*;
use std::sync::Arc;
use xrack_game::{
    activity::{Beat, Cue, Sequence},
    combat::{Attributes, Skill, SkillKind, Vitals},
};
use xrack_runtime::{GamepadEvent, Vector3D};

fn pair() -> std::io::Result<WorldMap> {
    let mut map = WorldMap::new([36, 24], [16; 2])?;
    for x in [14, 22] {
        let id = map.place("spawn", [x * 16, 12 * 16])?;
        let mut data = xrack_ecs::ComponentData::from([
            (
                "InputActions".into(),
                Inspection::collect(&InputActions::default()).stored,
            ),
            (
                "TopDownController".into(),
                Inspection::collect(&TopDownController::default()).stored,
            ),
            (
                "Attributes".into(),
                Inspection::collect(&Attributes::default()).stored,
            ),
        ]);
        if id == 1 {
            let story = Sequence {
                beats: vec![
                    Beat {
                        cue: Cue::Choice {
                            prompt: "Follow the trail?".into(),
                            accept: "Walk".into(),
                            decline: "Wait".into(),
                        },
                        next: 2,
                        otherwise: 3,
                        ..Default::default()
                    },
                    Beat {
                        cue: Cue::Dialogue("Walking".into()),
                        duration: 30,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            };
            data.insert("Sequence".into(), Inspection::collect(&story).stored);
            let shield = Skill {
                kind: SkillKind::Shield,
                ..Default::default()
            };
            data.insert("Skill".into(), Inspection::collect(&shield).stored);
        }
        map.set_components(id, data)?;
    }
    Ok(map)
}

#[test]
fn each_local_player_keeps_its_own_keyboard_pad_and_touch_holds()
-> Result<(), Box<dyn std::error::Error>> {
    let map = pair()?;
    let profile = studio::GameProfile::new()?;
    let mut s = profile.start(&map, Default::default())?;
    let pad = GamepadEvent {
        device: 4,
        connected: true,
        left_stick: Vector3D::new(1., 0., 0.),
        ..Default::default()
    };
    assert!(!s.input_key_for(99, "a", true));
    assert!(s.input_key_for(1, "a", true));
    assert!(s.input_gamepad_for(2, pad));
    assert!(s.input_action_for(2, "interact", true));
    let first = s.position(1).unwrap()[0];
    let second = s.position(2).unwrap()[0];
    s.step()?;
    let action = |s: &Session, id| {
        s.runtime
            .app
            .world
            .get::<InputActions>(s.entity(id).unwrap())
            .unwrap()
            .held("interact")
    };
    assert!(!action(&s, 1) && action(&s, 2));
    assert!(s.position(1).unwrap()[0] < first && s.position(2).unwrap()[0] > second);
    s.pause(true);
    assert!(!s.input_stick_for(1, [1., 0.]));
    s.pause(false);
    let before = [s.position(1), s.position(2)];
    s.step()?;
    assert!(!action(&s, 2));
    assert_eq!(before, [s.position(1), s.position(2)]);
    Ok(())
}

#[test]
fn local_trial_routes_action_names_sticks_casts_and_dialogue_without_extending_ipc()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("pair");
    projects::create(&root, "empty")?;
    let map = pair()?;
    std::fs::write(root.join("scene.xrscene"), map.to_scene()?)?;
    let source = tmp.path().join("pair.json");
    let path = tmp.path().join("pair.xrreplay");
    let profile = studio::GameProfile::new()?;
    let events = r#"[
        {"steps":3,"events":[
            {"type":"action","actor":1,"name":"left","down":true},
            {"type":"stick","actor":2,"x":0.75,"z":0}
        ]},
        {"steps":4,"events":[
            {"type":"action","actor":1,"name":"left","down":false},
            {"type":"stick","actor":2,"x":0,"z":0},
            {"type":"choice","actor":1,"beat":0,"accept":true},
            {"type":"cast","actor":1},
            {"type":"move","actor":2,"x":7,"z":3}
        ]}
    ]"#;
    let record = || studio::record_input_replay(&root, &path, &source, 7, None, &profile);
    for invalid in [
        events.replace("0.75", "1.1"),
        events.replace("\"beat\":0", "\"beat\":1"),
        events.replace("\"actor\":2", "\"actor\":999"),
        events.replace("\"actor\":1", "\"aktor\":1"),
        events.replace("\"actor\":1", "\"actor\":0"),
        events.replace("\"cast\",\"actor\":1", "\"cast\",\"actor\":2"),
        events.replace("\"x\":7", "\"x\":9999"),
    ] {
        std::fs::write(&source, invalid)?;
        assert!(record().is_err());
        assert!(!path.exists());
    }
    std::fs::write(&source, events)?;
    assert!(studio::TrialBatch::read(Some(&source), 7).is_err());
    record()?;
    let tape = Arc::new(studio::play::ActionReplay::read(&path)?);
    assert_eq!(tape.commands(), 3);
    assert_eq!(tape.actors().collect::<Vec<_>>(), [1, 2]);
    assert_eq!(tape.change_ticks(), [1, 4]);
    assert_eq!(tape.input(2).unwrap().frame_at(1).unwrap().movement.x, 0.75);
    assert!(tape.input(99).is_none());
    let mut s = profile.start(&map, Default::default())?;
    s.replay_actions("scene", tape)?;
    assert!(!s.input_action_for(2, "up", true));
    let first = s.position(1).unwrap()[0];
    let second = s.position(2).unwrap()[0];
    for _ in 0..3 {
        s.step()?;
    }
    assert!(s.position(1).unwrap()[0] < first && s.position(2).unwrap()[0] > second);
    assert!(s.pending_choice().is_some());
    for _ in 0..4 {
        s.step()?;
    }
    assert_eq!(s.current_dialogue().unwrap().2, "Walking");
    let stats = s
        .runtime
        .app
        .world
        .get::<Vitals>(s.entity(1).unwrap())
        .unwrap();
    assert!(stats.mana < 100);
    assert_eq!(studio::verify_replay(&root, &path)?, 7);
    Ok(())
}

#[test]
fn replay_seek_checks_the_prefix_and_preserves_the_previous_world_on_cancel_or_error()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::Studio;
    use xrack_testing::{Size, UiDriver};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("trace");
    projects::create(&root, "arena")?;
    let map = pair()?;
    let scene = root.join("arena.xrscene");
    let bytes = map.to_scene()?;
    std::fs::write(&scene, &bytes)?;
    let input = tmp.path().join("trial.json");
    std::fs::write(
        &input,
        r#"[
        {"steps":4,"events":[]},
        {"steps":16,"events":[{"type":"key","actor":2,"key":"d","down":true,"shift":false,"control":false}]},
        {"steps":40,"events":[{"type":"key","actor":2,"key":"d","down":false,"shift":false,"control":false}]},
        {"steps":60,"events":[{"type":"choice","actor":1,"beat":0,"accept":true}]}
    ]"#,
    )?;
    let path = tmp.path().join("walk.xrreplay");
    studio::record_input_replay(
        &root,
        &path,
        &input,
        120,
        None,
        &studio::GameProfile::new()?,
    )?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let finish = |ui: &mut UiDriver<Studio>| {
        for _ in 0..150 {
            if !ui.component().get_replay_seeking() {
                return;
            }
            ui.advance_time(std::time::Duration::from_millis(9));
        }
        panic!("Seek did not settle");
    };
    let jump = |ui: &mut UiDriver<Studio>, at: f64| {
        ui.update(|s| s.invoke_send("input-seek".into(), at, 0., 0., 0.));
    };
    ui.update(|s| s.invoke_action("play".into()));
    ui.update(|s| s.emit_recording_file(false, path.display().to_string()));
    assert_eq!(ui.component().get_action_changes(), [5, 21, 61]);
    ui.click("take-next-input");
    finish(&mut ui);
    assert_eq!(ui.component().get_play_tick(), 5);
    assert!(ui.component().get_paused());
    assert_eq!(ui.component().get_replay_actor(), 1);
    let visible = ui.component().get_points()[1].x;
    ui.click("take-forward");
    finish(&mut ui);
    assert_eq!(ui.component().get_play_tick(), 6);
    assert!(ui.component().get_points()[1].x > visible);
    ui.click("take-back");
    finish(&mut ui);
    assert_eq!(ui.component().get_points()[1].x, visible);
    let bar = ui.bounds("ruler");
    let at = |f: f32| [bar.x + bar.width * f, bar.y + 27.];
    drag(&mut ui, at(0.15), at(0.9))?;
    assert!(ui.component().get_replay_seeking());
    assert_eq!(ui.component().get_replay_target(), 108);
    assert_eq!(ui.component().get_play_tick(), 5);
    ui.click("take-cancel");
    finish(&mut ui);
    assert_eq!(ui.component().get_play_tick(), 5);
    assert_eq!(ui.component().get_points()[1].x, visible);
    jump(&mut ui, 120.);
    jump(&mut ui, 100.);
    finish(&mut ui);
    assert_eq!(ui.component().get_play_tick(), 100);
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("take-prev-input");
    finish(&mut ui);
    assert_eq!(ui.component().get_play_tick(), 61);
    assert_eq!(ui.component().get_dialogue_text(), "Walking");
    let original = std::fs::read(&path)?;
    ui.click("take-branch");
    assert!(ui.component().get_action_recording());
    assert!(!ui.component().get_paused());
    ui.update(|s| s.invoke_action("tick".into()));
    ui.update(|s| s.invoke_action("tick".into()));
    ui.click("take-record");
    assert!(ui.component().get_paused());
    assert_eq!(ui.component().get_action_length(), 63);
    let branch = tmp.path().join("fork.xrreplay");
    ui.update(|s| s.emit_recording_file(true, branch.display().to_string()));
    assert_eq!(studio::verify_replay(&root, &branch)?, 63);
    let fork = studio::play::ActionReplay::read(&branch)?;
    assert_eq!(fork.commands(), 1);
    assert_eq!(fork.change_ticks(), [5, 21, 61]);
    assert_eq!(std::fs::read(&path)?, original);
    ui.update(|s| s.emit_recording_file(false, path.display().to_string()));
    jump(&mut ui, 60.);
    finish(&mut ui);
    assert_eq!(ui.component().get_dialogue_yes(), "Walk");
    jump(&mut ui, 120.);
    finish(&mut ui);
    assert!(!ui.component().get_action_replaying());
    ui.click("take-back");
    finish(&mut ui);
    assert_eq!(ui.component().get_play_tick(), 119);
    assert!(ui.component().get_action_replaying());
    ui.update(|s| s.invoke_action("pause".into()));
    ui.update(|s| s.invoke_action("tick".into()));
    assert_eq!(ui.component().get_play_tick(), 120);
    let mut damaged: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    damaged["checks"][80] = serde_json::Value::from(damaged["checks"][80].as_u64().unwrap() ^ 1);
    let bad = tmp.path().join("wrong.xrreplay");
    std::fs::write(&bad, serde_json::to_vec(&damaged)?)?;
    ui.update(|s| s.emit_recording_file(false, bad.display().to_string()));
    jump(&mut ui, 5.);
    finish(&mut ui);
    jump(&mut ui, 110.);
    finish(&mut ui);
    assert!(ui.component().get_failed());
    assert!(
        ui.component().get_notice().contains("frame 81"),
        "{}",
        ui.component().get_notice()
    );
    assert!(ui.component().get_paused());
    assert_eq!(ui.component().get_play_tick(), 5);
    assert_eq!(ui.component().get_points()[1].x, visible);
    jump(&mut ui, 121.);
    assert!(ui.component().get_failed());
    jump(&mut ui, 110.);
    assert!(ui.component().get_replay_seeking());
    ui.update(|s| s.invoke_send("open-scene".into(), 0., 0., 0., 0.));
    assert!(!ui.component().get_replay_seeking());
    assert!(!ui.component().get_action_replay());
    ui.update(|s| s.invoke_action("input-poll".into()));
    assert!(!ui.component().get_action_replay());
    assert_eq!(std::fs::read(&scene)?, bytes);
    Ok(())
}

#[test]
fn replay_ruler_and_transport_emit_identical_requests_in_live_and_compiled_studio()
-> Result<(), Box<dyn std::error::Error>> {
    use studio_ui::Studio;
    use xrack_runtime::{Component, LocaleContext};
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
    native.set_playing(true);
    native.set_action_replay(true);
    native.set_action_replaying(true);
    native.set_paused(true);
    native.set_action_changes(vec![1, 17, 21, 85]);
    native.set_action_length(120);
    native.set_play_tick(20);
    for key in ["playing", "action-replay", "action-replaying", "paused"] {
        live.set(key, Value::Bool(true))?;
    }
    live.set("action-changes", Value::IntList(vec![1, 17, 21, 85]))?;
    live.set("action-length", Value::Int(120))?;
    live.set("play-tick", Value::Int(20))?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let sink = a.clone();
    let _native = native.issue().connect(move |(name, step, _, _, _)| {
        if name.starts_with("input-") {
            sink.borrow_mut().push((name.clone(), *step));
        }
    });
    let sink = b.clone();
    let _live = live.connect("issue", move |args| {
        if let [Value::String(name), Value::Float(step), ..] = args
            && name.starts_with("input-")
        {
            sink.borrow_mut().push((name.clone(), *step));
        }
    })?;
    let size = Size::new(1200., 740.);
    let mut x = UiDriver::headless(native, size);
    let mut y = UiDriver::headless(live, size);
    for lang in ["en-US", "zh-CN"] {
        locale.set_locale(lang)?;
        x.update(|_| {});
        y.update(|_| {});
        let messages =
            std::fs::read_to_string(format!("crates/xrack-game-editor/ui/i18n/{lang}.ftl"))?;
        let label = messages
            .lines()
            .find_map(|s| s.strip_prefix("take-prev-input = "))
            .unwrap();
        assert_eq!(x.node("take-prev-input").text("text"), Some(label));
        assert_eq!(y.node("take-prev-input").text("text"), Some(label));
        for id in [
            "take-back",
            "take-forward",
            "take-prev-input",
            "take-next-input",
        ] {
            x.click(id);
            y.click(id);
        }
        let bounds = x.bounds("ruler");
        let start = [bounds.x + 18., bounds.y + 30.];
        let end = [bounds.x + bounds.width * 0.75, bounds.y + 30.];
        drag(&mut x, start, end)?;
        drag(&mut y, start, end)?;
        assert_eq!(*a.borrow(), *b.borrow());
        assert_eq!(a.borrow().last(), Some(&("input-seek".into(), 90.)));
    }
    x.update(|s| s.set_replay_seeking(true));
    y.update(|s| s.set("replay-seeking", Value::Bool(true)).unwrap());
    x.advance_time(std::time::Duration::from_millis(10));
    y.advance_time(std::time::Duration::from_millis(10));
    assert_eq!(a.borrow().last(), Some(&("input-poll".into(), 0.)));
    x.click("take-cancel");
    y.click("take-cancel");
    assert_eq!(*a.borrow(), *b.borrow());
    assert_eq!(a.borrow().len(), 12);
    assert_eq!(a.borrow().last(), Some(&("input-cancel".into(), 0.)));
    Ok(())
}
