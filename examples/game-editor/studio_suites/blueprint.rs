use super::*;

#[test]
fn graph_canvas_links_moves_rejects_cycles_and_reopens() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("graph-canvas-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    drag(&mut ui, [55., 177.], [55., 177.])?;
    ui.click("logic-tab");
    ui.click("open-graph");
    assert_eq!(ui.component().get_panel(), 5);
    assert!(!ui.component().get_graph_attached());
    ui.click("enable-graph");
    assert!(
        ui.component().get_graph_attached(),
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_graph_edges().len(), 6);
    let root_node = [308., 371.];
    field(&mut ui, 1, "output-pin");
    drag(&mut ui, root_node, root_node)?;
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_graph_edges().len(), 6);
    field(&mut ui, 1, "output-pin");
    drag(&mut ui, root_node, [340., 400.])?;
    let moved = ui.component().get_graph_nodes()[0].clone();
    assert_eq!((moved.x, moved.y), (48, 149));
    ui.click("next-wire");
    ui.click("unlink-wire");
    assert_eq!(ui.component().get_graph_edges().len(), 5);
    ui.click("undo");
    assert_eq!(ui.component().get_graph_edges().len(), 6);
    ui.click("graph-action");
    let extra = ui.component().get_graph_nodes().last().unwrap().clone();
    let pos = [(252 + extra.x + 35) as f32, (229 + extra.y + 20) as f32];
    field(&mut ui, 0, "output-pin");
    drag(&mut ui, pos, pos)?;
    assert_eq!(
        ui.component().get_graph_edges().len(),
        7,
        "{}",
        ui.component().get_notice()
    );
    ui.click("save");
    let (mut restored, _scope) = studio::open_project(&root, false)?;
    restored.invoke_send("select".into(), 2., 0., 0., 0.);
    restored.invoke_send("panel".into(), 2., 0., 0., 0.);
    restored.invoke_action("graph-open".into());
    assert_eq!(restored.get_graph_nodes(), ui.component().get_graph_nodes());
    restored.invoke_action("play".into());
    restored.invoke_action("step".into());
    assert!(
        restored
            .get_graph_nodes()
            .iter()
            .any(|r| r.running && r.title == "Approach target")
    );
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn graph_layout_and_profile_history_keep_source_and_live_state_separate()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("graph-history-{}", std::process::id()));
    projects::create(&root, "arena")?;
    let (mut ui, _scope) = studio::open_project(&root, false)?;
    ui.invoke_send("select".into(), 2., 0., 0., 0.);
    ui.invoke_send("panel".into(), 2., 0., 0., 0.);
    ui.invoke_action("graph-open".into());
    ui.invoke_action("graph-enable".into());
    let n = ui.get_graph_nodes().len();
    ui.invoke_action("graph-clone".into());
    assert_eq!(ui.get_graph_nodes().len(), n + 1);
    ui.invoke_action("graph-layout".into());
    let rows = ui.get_graph_nodes();
    let positions = rows
        .iter()
        .map(|r| (r.x, r.y))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(positions.len(), n + 1);
    ui.invoke_send("graph-node".into(), rows[0].key as f64, 0., 1000., 510.);
    assert!(ui.get_graph_nodes()[0].x > 580);
    for _ in 0..3 {
        ui.invoke_action("undo".into());
    }
    ui.invoke_action("close-panel".into());
    ui.invoke_action("play".into());
    ui.invoke_send("panel".into(), 3., 0., 0., 0.);
    for _ in 0..4 {
        ui.invoke_action("step".into());
    }
    assert!(ui.get_timeline().len() >= 4, "{}", ui.get_notice());
    ui.invoke_action("peak".into());
    assert!(!ui.get_following());
    assert_eq!(ui.get_timeline().iter().filter(|s| s.active).count(), 1);
    ui.invoke_action("follow".into());
    assert!(ui.get_following());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn blueprint_history_persists_marks_and_pauses_after_one_real_event()
-> Result<(), Box<dyn std::error::Error>> {
    let map = event_scene("bp-history")?;
    let (mut app, scope) = studio::open(&map, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("../samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    let original = std::fs::read(&map)?;
    app.set_xr_palette(true);
    app.invoke_action("xr-search".into());
    for path in ["yaw", "scale"] {
        let row = app
            .get_xr_fields()
            .iter()
            .position(|f| f.path == path)
            .unwrap();
        app.invoke_send("xr-watch".into(), row as f64, 0., 0., 0.);
        assert!(app.get_xr_fields()[row].watching, "{}", app.get_notice());
    }
    app.set_xr_palette(false);
    let old = app.get_xr_cards()[3].clone();
    app.invoke_send("xr-select".into(), 3., 0., 52., 17.);
    app.invoke_action("xr-break".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_xr_marked() && app.get_xr_debug());
    assert!(!app.get_dirty());
    assert_eq!(std::fs::read(&map)?, original);
    // Keep the same actor and event through an inserted statement and new line numbers.
    app.set_xr_buffer(
        app.get_xr_source()
            .replace("let angle", "let extra = hp;\n        let angle"),
    );
    app.invoke_action("xr-apply".into());
    assert!(app.get_xr_cards()[4].marked);
    assert_eq!(app.get_xr_cards()[4].x, old.x + 52);
    app.invoke_action("undo".into());
    assert!(app.get_xr_cards()[3].marked);
    drop((scope, app));
    let (mut app, _scope) = studio::open(&map, &[])?;
    app.invoke_action("play".into());
    for _ in 1..50 {
        app.invoke_action("tick".into());
        assert!(!app.get_paused(), "{}", app.get_notice());
    }
    assert_eq!(app.get_panel(), 0);
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_hit() && app.get_xr_debug(),
        "{}",
        app.get_notice()
    );
    assert_eq!(app.get_panel(), 10);
    assert_eq!(app.get_xr_key(), 3);
    let node = app.get_xr_cards()[3].clone();
    assert!(node.current && node.marked);
    assert_eq!((node.x, node.y), (old.x + 52, old.y + 17));
    assert_eq!(app.get_xr_sample_name(), "Frame 50   /   second");
    assert_eq!(app.get_xr_arguments(), "seconds = 1");
    assert!(
        app.get_xr_inspection().contains("resize(125)"),
        "{}",
        app.get_xr_inspection()
    );
    assert_eq!(app.get_points()[0].yaw, 61.);
    assert_eq!(app.get_points()[0].size_factor, 1.25);
    assert_eq!(
        app.get_xr_watches()
            .iter()
            .map(|w| w.label.as_str())
            .collect::<Vec<_>>(),
        ["Appearance.yaw  61", "Appearance.scale  125"]
    );
    let records = app.get_xr_history();
    assert_eq!(records.len(), 52);
    assert_eq!(records.iter().filter(|s| s.hit).count(), 1);
    assert!(records[51].event && records[51].active);
    app.invoke_action("xr-prev".into());
    assert_eq!(app.get_xr_key(), 2);
    app.invoke_action("xr-older".into());
    assert_eq!(app.get_xr_arguments(), "frame = 50    hp = 100");
    assert_eq!(app.get_xr_key(), 1);
    app.invoke_send("xr-history".into(), 0., 0., 0., 0.);
    assert_eq!(
        app.get_xr_watches()
            .iter()
            .map(|w| w.label.as_str())
            .collect::<Vec<_>>(),
        ["Appearance.yaw  11", "Appearance.scale  100"]
    );
    assert!(
        app.get_xr_inspection().contains("turn-by(1) = 11"),
        "{}",
        app.get_xr_inspection()
    );
    assert_eq!(app.get_points()[0].yaw, 61.);
    app.invoke_action("xr-pin-sample".into());
    assert!(app.get_xr_baseline(), "{}", app.get_notice());
    let pinned = app.get_xr_key();
    app.invoke_action("xr-next-hit".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert_eq!(app.get_xr_key(), pinned);
    assert!(
        app.get_xr_inspection().contains("Appearance.yaw  11 → 12"),
        "{}",
        app.get_xr_inspection()
    );
    app.invoke_action("xr-previous-hit".into());
    assert_eq!(app.get_xr_watches()[0].label, "Appearance.yaw  11");
    // A source node may execute repeatedly within a single call. Start
    // at its first statement before checking the history boundary.
    app.invoke_send("xr-history".into(), 0., 0., 0., 0.);
    app.invoke_send("xr-goto".into(), 0., 0., 0., 0.);
    app.invoke_action("xr-previous-hit".into());
    assert!(
        app.get_failed(),
        "{} {}",
        app.get_notice(),
        app.get_xr_history_label()
    );
    assert_eq!(app.get_points()[0].yaw, 61.);
    app.invoke_action("xr-pin-sample".into());
    assert!(!app.get_xr_baseline());
    app.invoke_action("xr-latest".into());
    app.invoke_action("xr-clear-breaks".into());
    app.invoke_action("pause".into());
    for _ in 0..121 {
        app.invoke_action("tick".into());
    }
    assert!(!app.get_paused());
    assert_eq!(app.get_xr_history().len(), 120);
    assert_eq!(app.get_xr_watches()[0].label, "Appearance.yaw  182");
    assert_eq!(app.get_points()[0].yaw, 182.);
    app.invoke_action("stop".into());
    assert!(app.get_xr_history().is_empty());
    assert_eq!(app.get_points()[0].yaw, 10.);
    assert_eq!(app.get_xr_break_count(), 0);
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(map.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_history_is_actor_scoped_and_traces_the_committed_frame_zero()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("bp-start")?;
    let mut map = xrack_game::map::WorldMap::from_scene(&std::fs::read(&file)?)?;
    let second = map.place("camp", [350, 320])?;
    for (id, yaw) in [(1, "10"), (second, "35")] {
        map.set_components(
            id,
            [
                ("Appearance".into(), [("yaw".into(), yaw.into())].into()),
                (
                    "XRack".into(),
                    [(
                        "source".into(),
                        include_str!("../samples/field-actor.xr").into(),
                    )]
                    .into(),
                ),
            ]
            .into(),
        )?;
    }
    std::fs::write(&file, map.to_scene()?)?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), second as f64, 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_send("xr-line".into(), 3., 0., 0., 0.);
    app.invoke_action("close-panel".into());
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("play".into());
    assert!(app.get_paused(), "{}", app.get_notice());
    assert_eq!(app.get_panel(), 10);
    assert_eq!(app.get_xr_history()[0].frame, 0);
    assert_eq!(app.get_xr_history().len(), 1);
    assert!(
        app.get_xr_inspection().contains("angle = 35"),
        "{}",
        app.get_xr_inspection()
    );
    assert!(app.get_xr_inspection().contains("next = 37"));
    assert!(app.get_xr_inspection().contains("#0"));
    assert!(!app.get_xr_active_edge().is_empty());
    assert!(app.get_xr_inspection().contains("Appearance.yaw ← 37"));
    assert_eq!(
        app.get_points().iter().map(|o| o.yaw).collect::<Vec<_>>(),
        [12., 37.]
    );
    app.invoke_action("step".into());
    assert!(app.get_paused() && app.get_xr_hit());
    assert_eq!(
        app.get_points().iter().map(|o| o.yaw).collect::<Vec<_>>(),
        [14., 39.]
    );
    app.invoke_action("xr-debug".into());
    assert!(!app.get_xr_debug());
    app.invoke_action("pause".into());
    app.invoke_action("tick".into());
    assert!(app.get_xr_debug() && app.get_paused());
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_debug_controls_attach_during_play_and_preserve_other_windows()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("bp-session")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("../samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    let (mut stale, _other) = studio::open(&file, &[])?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("play");
    assert!(ui.component().get_playing());
    ui.click("xr-debugger");
    assert!(ui.component().get_xr_debug());
    ui.click("xr-show-fields");
    field(&mut ui, 0, "xr-watch");
    assert!(ui.component().get_xr_fields()[0].watching);
    ui.click("xr-hide-fields");
    field(&mut ui, 1, "xr-line");
    assert_eq!(ui.component().get_xr_break_count(), 1);
    ui.update(|app| app.invoke_action("tick".into()));
    assert!(ui.component().get_paused());
    assert_eq!(ui.component().get_xr_history().len(), 1);
    assert_eq!(ui.component().get_xr_watch_count(), 1);
    ui.click("xr-clear-breaks");
    ui.click("step-one");
    assert_eq!(ui.component().get_xr_history().len(), 2);
    field(&mut ui, 0, "xr-bar-hit");
    assert_eq!(ui.component().get_xr_sample_name(), "Frame 1   /   tick");
    field(&mut ui, 0, "xr-stop-hit");
    assert_eq!(ui.component().get_xr_key(), 0);
    ui.click("xr-latest");
    assert_eq!(ui.component().get_xr_sample_name(), "Frame 2   /   tick");
    stale.invoke_action("xr-open".into());
    stale.invoke_send("xr-select".into(), 1., 0., 30., 0.);
    assert!(
        stale.get_failed() && stale.get_notice().contains("another window"),
        "{}",
        stale.get_notice()
    );
    assert_eq!(stale.get_xr_cards()[1].x, 252);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_source_navigation_uses_utf8_offsets_and_the_innermost_statement()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("bp-locate")?;
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_action("xr-open".into());
    let text = studio::logic::source::EXAMPLE.replace("if hp", "// 示例: 分支选择\n        if hp");
    app.set_xr_buffer(text.clone());
    app.invoke_action("xr-apply".into());
    let byte = text.find("125").unwrap();
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("xr-text-tab");
    ui.click("xr-editor");
    ui.edit_focused(xrack_testing::EditAction::ReplaceRange {
        start: byte as i64,
        end: (byte + 3) as i64,
        text: "135",
    });
    assert!(ui.component().get_xr_buffer().contains("135"));
    ui.click("xr-source-locate");
    assert!(ui.component().get_failed());
    ui.click("xr-commit");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    ui.click("xr-source-locate");
    assert_eq!(
        ui.component().get_xr_key(),
        3,
        "{}",
        ui.component().get_notice()
    );
    let target = text.find("100);").unwrap();
    ui.update(|app| app.invoke_send("xr-locate".into(), target as f64, 0., 0., 0.));
    assert_eq!(ui.component().get_xr_key(), 4);
    ui.update(|app| {
        app.invoke_send(
            "xr-locate".into(),
            (text.find('示').unwrap() + 1) as f64,
            0.,
            0.,
            0.,
        )
    });
    assert!(ui.component().get_failed());
    assert_eq!(ui.component().get_xr_key(), 4);
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn blueprint_project_stops_are_local_to_the_editor() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("debug-project-{}", std::process::id()));
    projects::create(&dir, "patrol")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("../samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    app.invoke_send("xr-line".into(), 3., 0., 0., 0.);
    assert!(app.get_xr_marked(), "{}", app.get_notice());
    drop((scope, app));
    assert!(dir.join(".xrack-recovery.layout").is_file());
    let (mut editor, _scope) = studio::open_project(&dir, false)?;
    let (mut player, _player_scope) = studio::open_project(&dir, true)?;
    editor.invoke_action("play".into());
    for _ in 0..50 {
        player.invoke_action("tick".into());
        editor.invoke_action("tick".into());
    }
    assert!(editor.get_paused() && editor.get_xr_hit());
    assert!(!player.get_paused());
    assert!(player.get_xr_history().is_empty());
    assert_eq!(
        editor.get_points()[0].size_factor,
        player.get_points()[0].size_factor
    );
    player.invoke_action("tick".into());
    assert_ne!(editor.get_points()[0].yaw, player.get_points()[0].yaw);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn production_blueprint_catalog_preserves_instances_across_projects_and_revisions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("asset-library-{}", std::process::id()));
    let export = root.with_extension("copy");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    let (mut stale, _other) = studio::open_project(&root, false)?;
    let source = studio::logic::source::EXAMPLE.replace(
        "let angle = frame * 2 % 360;",
        "let speed = 2; let angle = frame * speed % 360;",
    );
    let choose = |a: &mut Studio, id: f64| {
        a.invoke_send("select".into(), id, 0., 0., 0.);
        a.invoke_action("xr-open".into());
        a.invoke_action("xr-bp-open".into());
    };
    choose(&mut app, 1.);
    app.set_xr_buffer(source.clone());
    app.invoke_action("xr-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.set_bp_name("Spinner".into());
    app.invoke_action("xr-bp-create".into());
    assert_eq!(app.get_bp_active(), "Spinner", "{}", app.get_notice());
    assert_eq!(app.get_bp_params().len(), 1);
    app.invoke_action("xr-bp-param".into());
    assert_eq!(app.get_bp_key(), "speed");
    app.set_bp_value("4".into());
    app.set_bp_name("Fast".into());
    app.invoke_action("xr-bp-derive".into());
    assert_eq!(app.get_bp_active(), "Fast", "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    app.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    choose(&mut app, 4.);
    app.invoke_action("xr-bp-mount".into());
    assert!(
        app.get_xr_source().contains("let speed = 4;"),
        "{}",
        app.get_notice()
    );
    app.invoke_action("xr-bp-param".into());
    app.set_bp_value("true".into());
    app.invoke_action("xr-bp-override".into());
    assert!(app.get_failed());
    assert!(app.get_xr_source().contains("let speed = 4;"));
    app.set_bp_value("7".into());
    app.invoke_action("xr-bp-override".into());
    assert!(
        app.get_xr_source().contains("let speed = 7;"),
        "{}",
        app.get_notice()
    );
    app.invoke_action("undo".into());
    assert!(app.get_xr_source().contains("let speed = 4;"));
    app.invoke_action("redo".into());
    app.invoke_action("close-panel".into());
    app.invoke_send("open-scene".into(), 1., 0., 0., 0.);
    choose(&mut app, 1.);
    app.invoke_send("xr-bp-select".into(), 1., 0., 0., 0.);
    let first = std::fs::read(root.join("blueprints.json"))?;
    app.set_xr_buffer(studio::logic::source::EXAMPLE.into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("xr-bp-update".into());
    assert!(app.get_failed(), "variant parameter must still exist");
    assert_eq!(first, std::fs::read(root.join("blueprints.json"))?);
    app.set_xr_buffer(source.replace("125", "150"));
    app.invoke_action("xr-apply".into());
    app.invoke_action("xr-bp-update".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("close-panel".into());
    app.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    choose(&mut app, 4.);
    assert!(app.get_xr_source().contains("125"));
    app.invoke_action("xr-bp-pull".into());
    assert!(app.get_xr_source().contains("150"));
    assert!(app.get_xr_source().contains("let speed = 7;"));
    app.invoke_action("save-all".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_request_file("export-as".into(), export.to_string_lossy().into_owned());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(export.join("blueprints.json").exists());
    let (mut opened, _scope) = studio::open_project(&export, false)?;
    opened.invoke_send("open-scene".into(), 0., 0., 0., 0.);
    choose(&mut opened, 4.);
    assert_eq!(opened.get_asset_link(), "Fast");
    assert_eq!(opened.get_bp_entries().len(), 2);
    opened.invoke_action("xr-bp-reset".into());
    assert!(opened.get_xr_source().contains("let speed = 4;"));
    opened.invoke_action("xr-bp-fork".into());
    assert_eq!(opened.get_asset_link(), "");
    choose(&mut stale, 1.);
    stale.invoke_action("xr-create".into());
    stale.set_bp_name("Other".into());
    stale.invoke_action("xr-bp-create".into());
    assert!(stale.get_failed());
    std::fs::remove_dir_all(root)?;
    std::fs::remove_dir_all(export)?;
    Ok(())
}

#[test]
fn conditional_breakpoints_match_committed_frames_and_real_locals()
-> Result<(), Box<dyn std::error::Error>> {
    let file = event_scene("conditional")?;
    let (mut app, scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(include_str!("../samples/events.xr").into());
    app.invoke_action("xr-apply".into());
    app.invoke_action("save".into());
    let original = std::fs::read(&file)?;
    app.invoke_send("xr-select".into(), 0., 0., 0., 0.);
    app.set_xr_palette(true);
    app.invoke_action("xr-search".into());
    let watch = app
        .get_xr_fields()
        .iter()
        .position(|v| v.path == "yaw")
        .unwrap();
    app.invoke_send("xr-watch".into(), watch as f64, 0., 0., 0.);
    app.set_xr_palette(false);
    app.set_xr_rule_source("Appearance.yaw".into());
    app.set_xr_rule_limit("13".into());
    app.set_xr_rule_every("0".into());
    app.invoke_action("xr-rule-apply".into());
    assert!(app.get_failed() && !app.get_xr_marked());
    app.set_xr_rule_every("2".into());
    app.invoke_action("xr-rule-apply".into());
    assert!(
        app.get_xr_marked() && !app.get_failed(),
        "{}",
        app.get_notice()
    );
    assert_eq!(std::fs::read(&file)?, original);
    drop((app, scope));
    let (mut app, scope) = studio::open(&file, &[])?;
    app.invoke_action("play".into());
    // This actor runs tick(0) when Play initializes, raising yaw from 10 to 11.
    assert_eq!(app.get_points()[0].yaw, 11.);
    for _ in 0..2 {
        app.invoke_action("tick".into());
        assert!(!app.get_paused(), "{}", app.get_notice());
    }
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_hit(),
        "{} {}",
        app.get_notice(),
        app.get_xr_rule_summary()
    );
    assert!(app.get_xr_rule_summary().contains("Matches 2"));
    assert_eq!(app.get_points()[0].yaw, 14.);
    app.invoke_action("xr-rule-edit".into());
    assert_eq!(app.get_xr_rule_source(), "Appearance.yaw");
    assert!(app.get_xr_inspection().contains("Call stack"));
    assert!(app.get_xr_watches()[0].chosen);
    app.invoke_send("xr-watch-back".into(), 0., 0., 0., 0.);
    assert_eq!(app.get_xr_watches()[0].label, "Appearance.yaw  13");
    assert_eq!(app.get_points()[0].yaw, 14.);
    app.invoke_action("xr-latest".into());
    app.invoke_action("xr-clear-breaks".into());
    assert_eq!(app.get_xr_rule_summary(), "");
    app.invoke_action("stop".into());
    app.invoke_action("xr-open".into());
    app.invoke_send("xr-select".into(), 0., 0., 0., 0.);
    app.set_xr_rule_source("tick".into());
    app.set_xr_rule_op(7);
    app.set_xr_rule_limit(String::new());
    app.set_xr_rule_every("1".into());
    app.invoke_action("xr-rule-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("play".into());
    // tick(0) seeds the previous sample at session initialization.
    assert!(!app.get_paused());
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_rule_summary().contains("Increased"),
        "{}",
        app.get_xr_rule_summary()
    );
    app.invoke_action("xr-clear-breaks".into());
    drop((app, scope));
    let (mut app, _scope) = studio::open(&file, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.set_xr_buffer(studio::logic::source::EXAMPLE.into());
    app.invoke_action("xr-apply".into());
    app.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    app.set_xr_rule_source("angle".into());
    app.set_xr_rule_limit("6".into());
    app.set_xr_rule_op(2);
    app.invoke_action("xr-rule-apply".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    app.invoke_action("play".into());
    for _ in 0..2 {
        app.invoke_action("tick".into());
        assert!(!app.get_paused());
    }
    app.invoke_action("tick".into());
    assert!(
        app.get_paused() && app.get_xr_inspection().contains("angle = 6"),
        "{} {}",
        app.get_xr_inspection(),
        app.get_notice()
    );
    std::fs::remove_dir_all(file.parent().unwrap())?;
    Ok(())
}

#[test]
fn tree_canvas_addresses_branches_and_uses_bone_subtree_in_play()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    let (mut app, _scope) = studio::open_project(&root, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_send("wb-tab".into(), 7., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("tree-toggle");
    ui.click("tree-canvas");
    let d = ui.component().get_work_data();
    assert_eq!(d.tree_nodes.len(), 3);
    assert_eq!(d.tree_path.matches("M").count(), 2);
    ui.update(|u| u.invoke_send("wb-space-exchange".into(), 2., 0., 0., 0.));
    assert!(ui.component().get_failed(), "ancestor cannot be exchanged");
    ui.update(|a| {
        a.invoke_send("wb-space-slot".into(), 1., 0., 0., 0.);
        a.invoke_send("wb-space-exchange".into(), 2., 0., 0., 0.);
        a.invoke_send("wb-space-position".into(), 0., 21., 15., 0.);
    });
    assert_eq!(
        ui.component().get_work_data().tree_nodes.snapshot()[1].label,
        "Travel"
    );
    assert_eq!(
        ui.component().get_work_data().tree_nodes.snapshot()[0].x,
        d.tree_nodes.snapshot()[0].x + 21.
    );
    ui.click("tree-arrange");
    assert_eq!(
        ui.component().get_work_data().tree_nodes.snapshot()[0].x,
        d.tree_nodes.snapshot()[0].x
    );
    ui.click("tree-mask");
    ui.click("tree-return");
    ui.update(|a| a.invoke_send("wb-space-pad".into(), 0., 0.5, 0., 0.));
    let mix = ui.component().get_work_data().mix;
    assert_eq!(mix.layers.len(), 2);
    let mask = mix.layers.snapshot()[0].root_node.clone();
    assert!(mask.starts_with('#'));
    assert!(
        mix.layers
            .snapshot()
            .iter()
            .all(|l| l.root_node == mask && l.mode == "override")
    );
    ui.click("space-drive");
    ui.click("apply-space");
    ui.click("work-close");
    ui.click("save");
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    let (mut app, _again) = studio::open_project(&root, false)?;
    app.invoke_action("play".into());
    app.invoke_action("step".into());
    assert_eq!(app.get_points()[0].mix.layers.snapshot()[0].root_node, mask);
    studio::check_project(&root, 4)?;
    Ok(())
}

#[test]
fn graph_duplicate_and_guard_are_checked_source_edits() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("test.xrscene");
    let (mut app, _scope) = studio::open(&path, &[])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-open".into());
    app.invoke_action("xr-create".into());
    let template = app.get_xr_source();
    app.invoke_action("xr-duplicate".into());
    assert!(app.get_failed());
    app.invoke_send("xr-select".into(), 1., 0., 0., 0.);
    app.invoke_action("xr-guard".into());
    assert!(
        app.get_failed(),
        "a live local cannot move out of the scope of its users"
    );
    assert_eq!(app.get_xr_source(), template);
    app.invoke_action("xr-duplicate".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(
        app.get_xr_source()
            .contains("let value1 = frame * 2 % 360;")
    );
    assert_eq!(app.get_xr_key(), 2);
    app.invoke_action("undo".into());
    assert_eq!(app.get_xr_source(), template);
    app.invoke_send("xr-select".into(), 2., 0., 0., 0.);
    app.invoke_action("xr-duplicate".into());
    assert_eq!(app.get_xr_source().matches("if hp < 50").count(), 2);
    assert_eq!(app.get_xr_key(), 5);
    app.invoke_action("undo".into());
    app.invoke_send("xr-select".into(), 3., 0., 0., 0.);
    app.invoke_action("xr-guard".into());
    assert!(!app.get_failed(), "{}", app.get_notice());
    assert!(app.get_xr_source().contains("if true {"));
    app.invoke_action("xr-preview".into());
    assert!(app.get_xr_result().contains("125%"));
    app.invoke_action("save".into());
    let (mut next, _owner) = studio::open(&path, &[])?;
    next.invoke_send("select".into(), 1., 0., 0., 0.);
    next.invoke_action("xr-open".into());
    assert_eq!(next.get_xr_source(), app.get_xr_source());
    Ok(())
}

#[test]
fn linked_sources_guard_conflicts_and_reload_live_world() -> Result<(), Box<dyn std::error::Error>>
{
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("project");
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    let run = |a: &mut Studio, command: &str| {
        a.invoke_action(command.into());
        assert!(!a.get_failed(), "{command} · {}", a.get_notice());
    };
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    run(&mut app, "xr-open");
    run(&mut app, "xr-create");
    let original = app.get_xr_source();
    app.set_xr_file("scripts/../Bad.xr".into());
    app.invoke_action("xr-file-link".into());
    assert!(app.get_failed());
    assert!(!dir.join("Bad.xr").exists());
    let name = "scripts/Spin.xr";
    let file = dir.join(name);
    app.set_xr_file(name.into());
    run(&mut app, "xr-file-link");
    assert_eq!(std::fs::read_to_string(&file)?, original);
    assert!(app.get_xr_watch_files());
    assert_eq!(app.get_xr_linked_file(), name);
    run(&mut app, "save");
    let fast = original.replace("frame * 2", "frame * 5");
    let slow = original.replace("frame * 2", "frame * 3");
    std::fs::write(&file, &fast)?;
    run(&mut app, "xr-file-tick");
    assert_eq!(app.get_xr_buffer(), fast);
    run(&mut app, "undo");
    assert_eq!(app.get_xr_source(), original);
    run(&mut app, "xr-file-tick");
    assert_eq!(app.get_xr_source(), original);
    run(&mut app, "redo");
    app.set_xr_buffer(slow.clone());
    std::fs::write(&file, &original)?;
    app.invoke_action("xr-file-tick".into());
    assert!(app.get_failed());
    assert_eq!(app.get_xr_buffer(), slow);
    run(&mut app, "xr-apply");
    assert!(app.get_xr_file_dirty());
    for cmd in ["xr-file-write", "save"] {
        app.invoke_action(cmd.into());
        assert!(app.get_failed(), "{cmd}");
        assert_eq!(std::fs::read_to_string(&file)?, original);
    }
    run(&mut app, "xr-file-reload");
    assert_eq!(app.get_xr_source(), original);
    app.set_xr_buffer(slow.clone());
    run(&mut app, "xr-apply");
    run(&mut app, "xr-file-write");
    assert_eq!(std::fs::read_to_string(&file)?, slow);
    run(&mut app, "save");
    run(&mut app, "play");
    run(&mut app, "pause");
    run(&mut app, "step");
    assert_eq!(app.get_points()[0].yaw, 3.);
    run(&mut app, "spawn");
    std::fs::write(&file, "invalid")?;
    app.invoke_action("xr-file-tick".into());
    assert!(app.get_failed());
    run(&mut app, "step");
    assert_eq!(app.get_points()[0].yaw, 6.);
    std::fs::write(&file, &fast)?;
    run(&mut app, "xr-file-tick");
    run(&mut app, "step");
    assert_eq!(app.get_points()[0].yaw, 15.);
    assert_eq!(app.get_points().last().unwrap().yaw, 15.);
    run(&mut app, "stop");
    let output = tmp.path().join("snapshot");
    studio::build_project(&dir, &output, false)?;
    assert_eq!(std::fs::read_to_string(output.join(name))?, fast);
    std::fs::remove_file(&file)?;
    assert_eq!(studio::check_project(&output, 4)?, 4);
    assert!(studio::check_project(&dir, 0).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(output.join(name), &file)?;
        assert!(studio::check_project(&dir, 0).is_err());
    }
    Ok(())
}
