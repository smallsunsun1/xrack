use super::*;
use xrack_testing::{Size, UiDriver};

#[test]
fn edit_shots_preview_one_and_reopen_the_saved_scene() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("shots");
    projects::create(&root, "arena")?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_action("model".into());
    app.invoke_action("film-open".into());
    app.invoke_action("film-record".into());
    app.invoke_send("film-seek".into(), 10., 0., 0., 0.);
    app.invoke_action("film-record".into());
    app.invoke_action("film-prev".into());
    assert_eq!(app.get_film_shot_frames(), "10");
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.update(|a| {
        a.set_film_shot_name("Entrance".into());
        a.set_film_shot_frames("4".into());
    });
    ui.click("shot-apply");
    assert_eq!(
        ui.component().get_film_end(),
        294,
        "{}",
        ui.component().get_notice()
    );
    ui.click("shot-copy");
    assert_eq!(ui.component().get_film_frame(), 4);
    assert_eq!(ui.component().get_film_shots()[1].first, 4);
    ui.click("shot-later");
    assert_eq!(ui.component().get_film_frame(), 295);
    ui.click("shot-earlier");
    ui.update(|a| a.invoke_action("undo".into()));
    assert_eq!(ui.component().get_film_lanes()[0].count, 3);
    ui.update(|a| a.invoke_action("redo".into()));
    ui.update(|a| a.invoke_send("film-seek".into(), 5., 0., 0., 0.));
    ui.click("shot-preview");
    assert_eq!(ui.component().get_film_frame(), 4);
    ui.update(|a| {
        for _ in 0..5 {
            a.invoke_action("film-step".into());
        }
    });
    assert_eq!(ui.component().get_film_frame(), 7);
    assert!(!ui.component().get_film_running());
    ui.update(|a| {
        a.invoke_action("film-close".into());
        a.invoke_action("save".into());
    });
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    drop(ui);
    drop(_owner);
    let (mut reopened, _owner) = studio::open_project(&root, false)?;
    reopened.invoke_action("model".into());
    reopened.invoke_action("film-open".into());
    assert_eq!(reopened.get_film_shot_name(), "Entrance");
    assert_eq!(reopened.get_film_shot_frames(), "4");
    Ok(())
}

#[test]
fn production_cinematic_tracks_are_portable_and_seek_never_dispatches_cues()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("xr-cutscene-{}", std::process::id()));
    let export = root.with_extension("copy");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("model".into());
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(
        r#"export component ActorLogic inherits Object {
        signal pose(yaw: int, scale: int);
        signal tilt(pitch: int, roll: int);
        signal drive(vx: int, vz: int);
        public function tick(frame: int, hp: int) {}
        signal scene-cue(code: int);
        on root.scene-cue(code) => {root.tilt.emit(code, 0);}
    }"#
        .into(),
    );
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("camera-tools");
    ui.click("open-track");
    ui.click("record-key");
    ui.update(|a| {
        a.invoke_seek_track(30.);
        a.invoke_nav("truck".into(), 0, 80., 0., 0., 0.);
    });
    ui.click("record-key");
    ui.click("restore-track");
    ui.click("camera-tools");
    ui.click("film-launch");
    assert!(ui.component().get_film_open());
    ui.click("film-import");
    assert_eq!(ui.component().get_film_lanes()[0].count, 2);
    ui.click("film-add");
    assert_eq!(ui.component().get_film_lanes().len(), 4);
    ui.click("film-property");
    ui.update(|a| {
        a.set_film_scalar("45".into());
        a.invoke_action("film-record".into());
    });
    assert_eq!(ui.component().get_film_lanes().len(), 5);
    assert_eq!(ui.component().get_film_lanes()[4].count, 1);
    ui.update(|a| a.invoke_send("film-select".into(), 1., 1., 0., 0.));
    let start = ui.component().get_film_x().parse::<f64>()?;
    ui.update(|a| {
        a.invoke_send("film-seek".into(), 30., 0., 0., 0.);
        a.set_film_x((start + 6.).to_string());
    });
    ui.click("film-write");
    ui.update(|a| a.invoke_send("film-seek".into(), 15., 0., 0., 0.));
    assert!((ui.component().get_points()[0].x - start - 3.).abs() < 0.001);
    ui.update(|a| {
        a.invoke_send("film-select".into(), 1., 2., 0., 0.);
        a.set_film_clip("No clip".into());
        a.invoke_action("film-record".into());
        assert!(a.get_failed());
        a.set_film_clip("Travel".into());
        a.set_film_speed("0".into());
        a.invoke_action("film-record".into());
        assert!(a.get_failed());
        a.set_film_speed("50".into());
        a.set_film_offset("3".into());
        a.set_film_span("21".into());
        a.invoke_action("film-record".into());
        assert_eq!(a.get_points()[0].clip, "Travel", "{}", a.get_notice());
        a.invoke_send("film-seek".into(), 10., 0., 0., 0.);
        let before = a.get_points()[0].clip_time;
        a.invoke_action("film-split".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
        assert_eq!(a.get_film_offset(), "8");
        assert_eq!(a.get_film_span(), "11");
        assert_eq!(a.get_points()[0].clip_time, before);
        a.invoke_send("film-select".into(), 1., 3., 3., 0.);
        a.set_film_code("42".into());
        a.invoke_action("film-record".into());
        assert!(!a.get_failed(), "{}", a.get_notice());
    });
    ui.click("film-later");
    assert_eq!(ui.component().get_film_frame(), 4);
    ui.click("film-earlier");
    ui.update(|a| {
        a.invoke_send("film-duration".into(), 10., 0., 0., 0.);
        assert!(a.get_failed());
        assert_eq!(a.get_film_end(), 300);
        a.invoke_send("film-seek".into(), 0., 0., 0., 0.);
        a.invoke_send("film-seek".into(), 3., 0., 0., 0.);
        assert_ne!(a.get_points()[0].pitch, 42.);
    });
    ui.click("film-auto");
    ui.click("film-close");
    assert!((ui.component().get_points()[0].x - start).abs() < 0.001);
    ui.click("save");
    let mut app = ui.component().as_weak().upgrade().unwrap();
    app.invoke_request_file("export-as".into(), export.to_string_lossy().into_owned());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let (mut opened, _scope) = studio::open_project(&export, false)?;
    opened.invoke_action("play".into());
    assert_eq!(
        opened.get_points()[0].clip,
        "Travel",
        "{}",
        opened.get_notice()
    );
    for i in 1..=25 {
        opened.invoke_action("step".into());
        assert_eq!(
            opened.get_points()[0].pitch == 42.,
            i == 5,
            "step {i} · {}",
            opened.get_notice()
        );
        if i == 5 {
            opened.invoke_action("save-game".into());
            opened.invoke_action("restore-game".into());
            assert!(!opened.get_failed(), "{}", opened.get_notice());
        }
    }
    assert!((opened.get_points()[0].x - start - 3.).abs() < 0.001);
    if let Some(capture) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::copy(
            root.join("arena.xrscene"),
            std::path::PathBuf::from(capture).join("sequence.xrscene"),
        )?;
    }
    std::fs::remove_dir_all(root)?;
    std::fs::remove_dir_all(export)?;
    Ok(())
}

#[test]
fn sequencer_batch_edit_is_atomic_and_loop_respects_both_markers()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("studio-sequencer-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("model".into());
    app.invoke_action("film-open".into());
    app.invoke_action("film-record".into());
    app.invoke_action("film-add".into());
    app.invoke_send("film-select".into(), 1., 3., 0., 0.);
    app.set_film_code("7".into());
    app.invoke_action("film-record".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("film-batch");
    ui.click("range-all");
    assert_eq!(ui.component().get_film_lane_count(), 4);
    ui.update(|a| {
        a.invoke_send("film-range-mark".into(), 0., 0., 0., 0.);
        a.set_film_delta("30".into());
    });
    ui.click("range-copy");
    let lanes = ui.component().get_film_lanes();
    assert_eq!(lanes[0].count, 2, "{}", ui.component().get_notice());
    assert_eq!(lanes[1].count, 2);
    assert_eq!(lanes[3].count, 2);
    ui.update(|a| a.invoke_send("film-range-mark".into(), 0., 0., 0., 0.));
    ui.click("range-copy");
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_film_lanes()[3].count, 2);
    ui.update(|a| a.invoke_action("undo".into()));
    assert_eq!(ui.component().get_film_lanes()[0].count, 1);
    ui.update(|a| a.invoke_send("film-range-mark".into(), 24., 10., 0., 0.));
    ui.click("range-loop");
    assert!(ui.component().get_film_range_loop());
    assert_eq!(
        (
            ui.component().get_film_first(),
            ui.component().get_film_last()
        ),
        (10, 24)
    );
    ui.update(|a| {
        a.invoke_send("film-seek".into(), 23., 0., 0., 0.);
        a.invoke_action("film-play".into());
        a.invoke_action("film-step".into());
        assert_eq!(a.get_film_frame(), 24);
        a.invoke_action("film-step".into());
        assert_eq!(a.get_film_frame(), 10);
        assert!(a.get_film_running());
    });
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn bind_a_reflected_property_and_scrub_without_committing_preview_values()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("reflected");
    projects::create(&root, "arena")?;
    let (mut app, _owner) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("model".into());
    app.invoke_action("film-open".into());
    app.invoke_action("film-add".into());
    app.set_film_field_path("Appearance.missing".into());
    app.invoke_action("film-bind".into());
    assert!(app.get_failed());
    app.set_film_field_path("Appearance.pitch".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("film-bind");
    ui.update(|app| {
        assert_eq!(
            app.get_film_channel(),
            "Appearance.pitch",
            "{}",
            app.get_notice()
        );
        app.invoke_send("film-seek".into(), 30., 0., 0., 0.);
        app.set_film_scalar("80".into());
        app.invoke_action("film-record".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
        app.invoke_send("film-seek".into(), 15., 0., 0., 0.);
        assert_eq!(app.get_film_scalar(), "40");
        assert_eq!(app.get_points()[0].pitch, 40.);
        app.invoke_action("film-close".into());
        assert_eq!(app.get_points()[0].pitch, 0.);
        app.invoke_action("save".into());
        assert!(!app.get_failed(), "{}", app.get_notice());
    });
    let map = xrack_game::map::WorldMap::from_scene(&std::fs::read(root.join("arena.xrscene"))?)?;
    let track = &map.scene.cinematic.as_ref().unwrap().actors[&1].fields[&0];
    assert_eq!(track.keys[&30].value, "80");
    assert!(!track.keys.contains_key(&15));
    Ok(())
}
