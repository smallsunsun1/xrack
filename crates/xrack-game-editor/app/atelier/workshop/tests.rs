use super::super::tests::options;
use super::*;
use std::fs;

fn scene(dir: &Path, count: usize, frequency: u32) -> Result<Options> {
    let graph = fx::EffectGraph {
        space: fx::Space::Canvas,
        frequency,
        event_capacity: 1,
        types: [("range".into(), fx::FieldType::Scalar)].into(),
        parameters: [("range".into(), [0.; 4])].into(),
        emitters: vec![fx::Layer {
            capacity: 3,
            burst: 8,
            lifetime: 1.,
            rate: 0,
            ..Default::default()
        }],
        ..Default::default()
    };
    fs::write(dir.join("smoke.xrvfx"), graph.encode()?).map_err(err)?;
    let skill = seq::Skill {
        graph: "smoke.xrvfx".into(),
        bindings: [(
            "range".into(),
            seq::Binding {
                source: seq::Source::WaterDepth,
                fallback: Some(fx::Datum::Scalar(2.)),
            },
        )]
        .into(),
        ..Default::default()
    };
    fs::write(dir.join("smoke.xrskill"), skill.encode()?).map_err(err)?;
    let path = dir.join("work.xrstage");
    fs::write(
        &path,
        seq::Scene {
            duration: 80,
            casts: (0..count)
                .map(|id| seq::Cast {
                    id: format!("Mist {id:03}"),
                    skill: "smoke.xrskill".into(),
                    offset: [30. + id as f32, 20.],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
        .encode()?,
    )
    .map_err(err)?;
    let mut op = options(Sample::Stage);
    op.source = Some(path);
    op.tick = 4;
    Ok(op)
}

#[test]
fn batch_across_pages_invalidates_stale_proposals_and_is_one_history_entry() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let mut s = Session::new(&scene(temp.path(), 23, 60)?)?;
    let original = s.production.player.plan.scene.clone();
    s.property("work", "batch")?;
    s.command("work-next", 0)?;
    assert_eq!(s.work.page, 1);
    s.property("work-query", "mist 01")?;
    // Both "Mist 001" and "Mist 010" contain the search token "01".
    assert_eq!(s.work.results.len(), 11);
    s.command("work-all", 0)?;
    s.property("work-query", "")?;
    s.property("work-mark", "Mist 022")?;
    assert_eq!(s.work.checked.len(), 12);
    s.property("work-field", "delay")?;
    s.property("work-value", "-6")?;
    assert!(s.command("work-preview", 0).is_err());
    assert_eq!(s.production.player.plan.scene, original);
    s.property("work-value", "3")?;
    s.command("work-preview", 0)?;
    assert!(!s.production.dirty());
    s.property("work-value", "7")?;
    assert!(s.command("work-apply", 0).is_err());
    s.command("work-preview", 0)?;
    s.command("work-apply", 0)?;
    for (i, c) in s.production.player.plan.scene.casts.iter().enumerate() {
        assert_eq!(
            c.start,
            if (10..20).contains(&i) || i == 22 || i == 1 {
                7
            } else {
                0
            }
        );
    }
    assert!(s.production.dirty());
    s.command("work-undo", 0)?;
    assert_eq!(s.production.player.plan.scene, original);
    assert!(!s.production.dirty());
    s.command("work-redo", 0)?;
    assert_eq!(s.production.player.plan.scene.casts[22].start, 7);
    Ok(())
}
#[test]
fn private_spatial_binding_reopens_and_an_undo_restores_the_shared_reference() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut s = Session::new(&scene(dir, 2, 60)?)?;
    let original = fs::read(dir.join("smoke.xrskill")).unwrap();
    s.property("work", "space")?;
    s.property("work-pick", "Mist 001 / range")?;
    s.property("work-value", "-2")?;
    assert!(s.command("work-bind", 0).is_err());
    s.property("work-value", "44")?;
    s.property("work-extra", "12")?;
    s.command("work-mode", 0)?;
    s.command("work-bind", 0)?;
    let file = s.production.player.plan.scene.casts[1].skill.clone();
    assert_ne!(file, "smoke.xrskill");
    assert_eq!(
        s.production.player.plan.scene.casts[0].skill,
        "smoke.xrskill"
    );
    assert!(s.production.player.frame.bindings[0].fallback);
    assert!(!s.production.player.frame.bindings[1].fallback);
    assert_eq!(
        s.production.player.frame.bindings[1]
            .nearby
            .as_ref()
            .unwrap()
            .count,
        0
    );
    s.command("work-undo", 0)?;
    assert_eq!(
        s.production.player.plan.scene.casts[1].skill,
        "smoke.xrskill"
    );
    s.command("work-redo", 0)?;
    s.command("work-close", 0)?;
    let dest = dir.join("published/review.xrstage");
    s.save(&dest)?;
    let stage = production::Desk::open(Some(&dest), None, 4)?;
    assert_eq!(
        stage.player.frame.bindings,
        s.production.player.frame.bindings
    );
    assert_eq!(fs::read(dir.join("smoke.xrskill")).unwrap(), original);
    assert!(matches!(
        stage.player.plan.skills[1].script.bindings["range"].source,
        seq::Source::Nearby {
            query: seq::Neighborhood {
                radius: 44.,
                plane: Some(12),
                ..
            },
            output: seq::Measure::Falloff
        }
    ));
    Ok(())
}

#[test]
fn monitor_collects_every_substep_and_restores_the_stage_while_solo_only_filters_drawing()
-> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let mut s = Session::new(&scene(temp.path(), 96, 120)?)?;
    s.production.player.sounds.push("pending".into());
    let before = s.production.player.instances()[0].checkpoint()?.encode()?;
    s.property("work", "monitor")?;
    s.property("work-value", "0..6")?;
    s.command("work-capture", 0)?;
    let report = s.work.monitor.as_ref().unwrap();
    assert_eq!(report.frames.len(), 7);
    assert_eq!(report.frames[1].live, 96 * 3);
    assert_eq!(report.frames[1].problems, 96 * (5 + 2 + 1));
    assert_eq!(report.tracks.len(), 96);
    assert_eq!(report.tracks[14].substeps, 12);
    let row = &report.tracks[14].emitters[0].load;
    assert_eq!((row.rejected, row.lost, row.first_issue), (5, 2, Some(1)));
    assert_eq!(s.production.player.sounds, ["pending"]);
    assert_eq!(
        s.production.player.instances()[0].checkpoint()?.encode()?,
        before
    );
    s.property("work-pick", "14")?;
    s.command("work-solo", 0)?;
    assert_eq!(s.production.player.stage.borrow().art.effects.len(), 1);
    s.command("work-drill", 0)?;
    s.command("work-issue", 0)?;
    assert_eq!(s.tick, 1);
    assert!(s.production.player.sounds.is_empty());
    assert!(
        s.production
            .player
            .instances()
            .iter()
            .all(|c| c.tick() == 2)
    );
    s.command("work-close", 0)?;
    assert_eq!(s.production.player.stage.borrow().art.effects.len(), 96);
    assert!(!s.production.dirty());
    s.production.toggle_take()?;
    s.property("work", "monitor")?;
    s.property("work-value", "0..6")?;
    s.command("work-capture", 0)?;
    assert!(s.production.player.baked());
    assert_eq!(s.work.monitor.as_ref().unwrap().frames[1].live, 288);
    Ok(())
}
#[test]
fn slower_clocks_do_not_repeat_the_previous_steps_counters() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let mut s = Session::new(&scene(temp.path(), 1, 30)?)?;
    let result = monitor::Monitor::stage(&mut s.production.player, 0, 5)?;
    assert_eq!(result.tracks[0].substeps, 2);
    assert_eq!(result.tracks[0].load.rejected, 5);
    assert_eq!(result.frames[2].born, 3);
    assert_eq!(result.frames[3].born, 0);
    assert_eq!(result.frames[3].live, 3);
    assert_eq!(result.frames[3].problems, 1);
    assert_eq!(result.tracks[0].fallback["Mist 000.range"], 5);
    Ok(())
}
#[test]
fn sprite_probe_follows_the_visible_world_pose_and_respects_a_pinned_sample() -> Result<()> {
    let mut s = Session::new(&options(Sample::Skin))?;
    let mut ui = AtelierDesk::new();
    s.command("tool", 19)?;
    s.command("tool", 20)?;
    s.canvas("blend-grid", 0, 0, 0., 0.)?;
    s.command("seek", 9)?;
    s.property("states-parameters", r#"{"x":1.0,"y":0.0}"#)?;
    s.property("work", "motion")?;
    s.property("work-pick", "joint-3")?;
    s.property("work-value", "0..36")?;
    s.command("work-capture", 0)?;
    s.command("work-seek", 24)?;
    s.publish(&mut ui, true)?;
    assert_eq!(ui.get_work_dots().len(), 2);
    let trace = s.work.motion.as_ref().unwrap();
    assert!(
        !trace.frames[8]
            .joint
            .as_ref()
            .unwrap()
            .inputs
            .contains_key("x")
    );
    let at = trace.frames[24].joint.as_ref().unwrap();
    assert_eq!(at.inputs["x"], 1.);
    {
        let stage = s.skin.stage.borrow();
        let (&id, layer) = stage.art.skins.iter().next().unwrap();
        let drawing = stage.art.draws.iter().find(|v| v.id == id).unwrap();
        let world = layer.pose.world[2].then(drawing.transform);
        for i in 0..2 {
            assert!((at.at[i] - world.offset[i]).abs() < 0.001);
        }
    }
    s.command("work-pin", 0)?;
    s.command("work-seek", 20)?;
    s.publish(&mut ui, true)?;
    assert!(ui.get_work_lines().iter().any(|l| l.topic == "delta"));
    s.command("work-at-pin", 0)?;
    assert_eq!(s.tick, 24);
    Ok(())
}
#[test]
fn project_explorer_follows_references_without_overwriting_an_unsaved_document() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let opt = scene(temp.path(), 1, 60)?;
    let mut s = Session::new(&opt)?;
    s.property("work", "assets")?;
    s.property("work-pick", "smoke.xrvfx")?;
    s.command("work-impact", 0)?;
    assert_eq!(s.work.results.len(), 2);
    s.property("work-pick", "work.xrstage")?;
    s.command("work-dependencies", 0)?;
    assert_eq!(s.work.results.len(), 2);
    s.command("work-close", 0)?;
    s.property("work", "batch")?;
    for op in ["all", "preview", "apply"] {
        s.property("work-do", op)?;
    }
    s.property("work", "assets")?;
    s.property("work-pick", "work.xrstage")?;
    assert!(s.command("work-open-asset", 0).is_err());
    assert!(s.production.dirty());
    assert_eq!(s.production.player.plan.scene.casts[0].start, 6);
    Ok(())
}

fn click<C: xrack_runtime::Component>(
    driver: &mut xrack_testing::UiDriver<C>,
    label: &str,
) -> Result<()> {
    fn find(n: &xrack_runtime::Node, key: &str, path: &mut Vec<usize>) -> bool {
        // Fluent can isolate interpolated captions with Unicode FSI/PDI.
        if n.text("accessible-name")
            .is_some_and(|v| v.replace(['\u{2068}', '\u{2069}'], "") == key)
        {
            return true;
        }
        for (i, child) in n.children.iter().enumerate() {
            path.push(i);
            if find(child, key, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = vec![];
    if !find(driver.scene(), label, &mut path) {
        fn choices(n: &xrack_runtime::Node, out: &mut Vec<String>) {
            if let Some(text) = n.text("accessible-name")
                && text.len() <= 56
            {
                out.push(text.to_string());
            }
            for child in &n.children {
                choices(child, out);
            }
        }
        let mut names = Vec::new();
        choices(driver.scene(), &mut names);
        return Err(format!(
            "No control named {label}. Available controls {names:?}"
        ));
    }
    driver.click_at_path(&path);
    Ok(())
}

#[test]
fn mounted_batch_checks_preview_and_apply_in_the_real_window() -> Result<()> {
    use xrack_testing::{Size, UiDriver};
    let mut setup = options(Sample::Skin);
    setup.locale = Some("zh-CN".into());
    let state = Session::new(&setup)?;

    let (ui, _scope) = session::mount(state)?;
    let mut app = UiDriver::headless(ui, Size::new(1360., 854.));
    app.click("work-open");
    assert!(app.component().get_work_opened());
    assert!(!app.component().get_playing());
    assert_eq!(app.component().get_work_rows().len(), 3);
    app.click("work-all");
    assert_eq!(app.component().get_work_marked(), 3);
    click(&mut app, "✓")?;
    assert_eq!(app.component().get_work_marked(), 2);

    click(&mut app, "预览差异")?;
    assert_eq!(app.component().get_failure(), "");
    assert_eq!(app.component().get_work_status(), "review");
    assert!(!app.component().get_dirty());
    let after = app.component().get_work_source();
    click(&mut app, "查看原图")?;
    assert_ne!(after, app.component().get_work_source());
    click(&mut app, "查看改后效果")?;
    assert_eq!(after, app.component().get_work_source());
    click(&mut app, "不透明度，0 – 100 %")?;
    app.fill_focused("40");
    assert!(!app.component().get_work_actions()[1].active);
    assert_eq!(app.component().get_work_value(), "40");
    assert!(!app.component().get_dirty());
    click(&mut app, "预览差异")?;
    click(&mut app, "应用整批修改")?;
    assert_eq!(app.component().get_failure(), "");
    assert!(app.component().get_dirty());
    assert_eq!(app.component().get_work_status(), "applied");
    app.click("work-history-back");
    assert!(!app.component().get_dirty());
    app.click("work-close");
    assert!(!app.component().get_work_opened());
    assert!(!app.component().get_playing());
    Ok(())
}
#[test]
fn interpreted_and_compiled_production_panel_agree_on_rows_tabs_and_command_order()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{ComponentExt, RecordList, RecordValue, Value};
    use xrack_testing::{Size, UiDriver};
    let path = "crates/xrack-game-editor/ui/assets/atelier.xr";
    let mut resolved =
        xrack_compiler::prepare_preview(&fs::read_to_string(path)?, path, Default::default())?;
    let resources = resolved.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &resolved.module,
        path,
        resources,
    )?;
    let live = program.create("AtelierDesk")?;
    let mut compiled = AtelierDesk::new();
    compiled.set_mode(4);
    compiled.set_work_opened(true);
    compiled.set_work_tab(0);
    compiled.set_work_count(1);
    compiled.set_work_rows(vec![atelier_ui::WorkRow {
        id: 17,
        title: "Ink".into(),
        detail: "Hero".into(),
        amount: "12".into(),
        tone: Color(MINT),
        active: false,
        marked: false,
        fraction: 0.5,
    }]);
    live.set("mode", Value::Int(4))?;
    live.set("work-opened", Value::Bool(true))?;
    live.set("work-tab", Value::Int(0))?;
    live.set("work-count", Value::Int(1))?;
    let fields = [
        ("id".into(), Value::Int(17)),
        ("title".into(), Value::String("Ink".into())),
        ("detail".into(), Value::String("Hero".into())),
        ("amount".into(), Value::String("12".into())),
        ("tone".into(), Value::Color(Color(MINT))),
        ("active".into(), Value::Bool(false)),
        ("marked".into(), Value::Bool(false)),
        ("fraction".into(), Value::Float(0.5)),
    ]
    .into();
    live.set(
        "work-rows",
        Value::RecordList(RecordList::new(
            "WorkRow",
            vec![RecordValue::new("WorkRow", fields)],
        )),
    )?;

    let controls = ["machine", "wgsl", "device", "generate", "exchange"];
    compiled.set_work_shortcuts(
        controls
            .iter()
            .enumerate()
            .map(|(i, k)| tool(i, k, i == 0, MINT))
            .collect(),
    );
    live.set(
        "work-shortcuts",
        Value::RecordList(RecordList::new(
            "PanelItem",
            controls
                .iter()
                .enumerate()
                .map(|(i, key)| {
                    RecordValue::new(
                        "PanelItem",
                        [
                            ("id".into(), Value::Int(i as i64)),
                            ("title".into(), Value::String(String::new())),
                            ("detail".into(), Value::String(String::new())),
                            ("active".into(), Value::Bool(i == 0)),
                            ("topic".into(), Value::String(key.to_string())),
                            ("sockets".into(), Value::Int(0)),
                            ("tone".into(), Value::Color(Color(MINT))),
                        ]
                        .into(),
                    )
                })
                .collect(),
        )),
    )?;
    let a = Rc::new(RefCell::new(Vec::new()));
    let b = Rc::new(RefCell::new(Vec::new()));
    let out = a.clone();
    let _one = compiled
        .command()
        .connect(move |(key, id)| out.borrow_mut().push((key.clone(), *id)));
    let out = b.clone();
    let _two = live.connect("command", move |args| {
        if let [Value::String(key), Value::Int(id)] = args {
            out.borrow_mut().push((key.clone(), *id));
        }
    })?;
    let context = xrack_runtime::LocaleContext::default();
    compiled.set_locale_context(context.clone());
    live.set_locale_context(context.clone());
    let dims = Size::new(1360., 854.);
    let mut left = UiDriver::headless(compiled, dims);
    let mut right = UiDriver::headless(live.clone(), dims);
    for (locale, word) in [("en-US", "Batch edit"), ("zh-CN", "批量编辑")] {
        context.set_locale(locale)?;
        left.resize(dims);
        right.resize(dims);
        assert!(super::super::tests::visible(left.scene(), word));
        assert!(super::super::tests::visible(right.scene(), word));
        for (target, cmd) in [("+", "work-mark"), ("Ink", "work-pick")] {
            click(&mut left, target)?;
            click(&mut right, target)?;
            assert_eq!(*a.borrow(), *b.borrow());
            assert_eq!(a.borrow().last(), Some(&(cmd.to_string(), 17)));
        }

        let labels = if locale == "en-US" {
            [
                "State machines",
                "WGSL function",
                "GPU & memory",
                "Presets",
                "Cross-project",
            ]
        } else {
            [
                "状态机",
                "WGSL 函数",
                "GPU 与显存",
                "程序化预设",
                "跨项目导入",
            ]
        };
        for (i, label) in labels.into_iter().enumerate() {
            click(&mut left, label)?;
            click(&mut right, label)?;
            assert_eq!(*a.borrow(), *b.borrow());
            assert_eq!(
                a.borrow().last(),
                Some(&(format!("work-{}", controls[i]), i as i64))
            );
        }
        for (id, op, n) in [
            ("work-assets", "work-tab", 1),
            ("work-motion", "work-tab", 2),
            ("work-space", "work-tab", 4),
            ("work-monitor", "work-tab", 5),
            ("work-all", "work-all", 0),
            ("work-close", "work-close", 0),
        ] {
            left.click(id);
            right.click(id);
            assert_eq!(*a.borrow(), *b.borrow());
            assert_eq!(a.borrow().last(), Some(&(op.into(), n)));
        }
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}

#[test]
fn slow_display_frame_stops_exactly_at_the_next_warning_and_preserves_solo() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let mut s = Session::new(&scene(temp.path(), 2, 120)?)?;
    let mut ui = AtelierDesk::new();
    s.property("work", "monitor")?;
    s.property("work-value", "0..32")?;
    s.command("work-capture", 0)?;
    s.command("work-seek", 0)?;
    s.command("work-solo", 0)?;
    s.command("work-run", 0)?;
    assert_eq!(s.work.goal, Some(1));
    s.pulse_work(&mut ui, 0.23)?;
    assert_eq!(s.tick, 1);
    assert_eq!(s.work.goal, None);
    assert!(!ui.get_work_running());
    assert_eq!(s.production.player.stage.borrow().art.effects.len(), 1);
    assert!(s.production.player.sounds.is_empty());
    s.command("work-step-next", 0)?;
    assert_eq!(s.tick, 2);
    s.command("work-step-back", 0)?;
    assert_eq!(s.tick, 1);
    Ok(())
}
#[test]
fn group_preview_follows_wires_and_promotes_a_pin_without_changing_the_recorded_effect()
-> Result<()> {
    use fx::{Input, Operation as Op};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("group.xrvfx");
    let mut graph = fx::EffectGraph {
        space: fx::Space::Canvas,
        frequency: 60,
        emitters: vec![fx::Layer {
            rate: 0,
            burst: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    let g = &mut graph.emitters[0].update;
    let a = g.push(Op::Pass, [Input::scalar(0.25)]);
    let unrelated = g.push(Op::Pass, [Input::scalar(0.3)]);
    let c = g.push(Op::Add, [Input::Socket(a), Input::scalar(0.25)]);
    g.push(Op::Store(fx::Attribute::Color), [Input::Socket(c)]);
    fs::write(&path, graph.encode()?).map_err(err)?;
    let mut op = options(Sample::Aurora);
    op.source = Some(path);
    let mut s = Session::new(&op)?;
    let color = s.effect.timeline.state().particles()[0].color();
    s.property("work", "groups")?;
    s.property("work-pick", &c.to_string())?;
    s.command("work-tree", 0)?;
    assert!(!s.work.checked.contains(&unrelated.to_string()));
    assert_eq!(s.work.checked.len(), 2);
    let diagram = s.sheet(Tab::Groups)?;
    let id = diagram
        .cards
        .iter()
        .find(|card| card.title.ends_with(&format!("#{a}")))
        .ok_or("Missing upstream card")?
        .id;
    s.command("work-link", id)?;
    assert_eq!(s.work.key()?, a.to_string());
    s.property("work-pick", &c.to_string())?;
    s.property("work-value", "LayerGain")?;
    s.command("work-extract", 0)?;
    s.command("work-enter", 0)?;
    s.property("work-pick", &a.to_string())?;
    s.property("work-extra", "gain")?;
    s.command("work-expose", 0)?;
    s.property("work-extra", "weight")?;
    s.command("work-expose", 0)?;
    s.command("work-back", 0)?;
    assert_eq!(
        s.effect.doc.asset().subgraphs["LayerGain"].arguments,
        ["weight"]
    );
    assert_eq!(s.effect.timeline.state().particles()[0].color(), color);
    s.command("work-inline", 0)?;
    assert_eq!(s.effect.timeline.state().particles()[0].color(), color);
    assert!(s.effect.doc.callers("LayerGain")?.is_empty());
    s.command("work-undo", 0)?;
    assert_eq!(s.effect.doc.callers("LayerGain")?.len(), 1);
    Ok(())
}

#[test]
fn asset_collection_reloads_and_opens_a_separate_copy_with_external_pages() -> Result<()> {
    let input = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let options = scene(input.path(), 2, 60)?;
    let mut s = Session::new(&options)?;
    s.property("work", "assets")?;
    s.property("work-mark", "work.xrstage")?;
    let report = output.path().join("assets.json");
    s.export_report(&report)?;
    s.command("work-none", 0)?;
    s.property("work-list", report.to_str().unwrap())?;
    assert_eq!(s.work.results.len(), 1);
    s.property("work-copy", output.path().to_str().unwrap())?;
    let dest = s.work.copied.as_ref().unwrap();
    let file = dest.join("work.xrstage");
    let copy = production::Desk::open(Some(&file), None, 4)?;
    assert_eq!(
        copy.player.particle_count(),
        s.production.player.particle_count()
    );
    assert_eq!(
        copy.player.plan.identity()?,
        s.production.player.plan.identity()?
    );
    assert!(!s.production.dirty());
    Ok(())
}

#[test]
fn stage_inspection_accepts_a_baked_take_and_range_edits_never_use_old_counters() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut args = scene(dir, 2, 60)?;
    let mut source = Session::new(&args)?;
    let file = dir.join("record.xrtake");
    source.production.cache(&file)?;
    args.replay = Some(file);
    args.edits = vec![
        "work=monitor".into(),
        "work-value=0..12".into(),
        "work-do=capture".into(),
    ];
    let mut s = Session::new(&args)?;
    for pair in &args.edits {
        let (k, v) = pair.split_once('=').unwrap();
        s.property(k, v)?;
    }
    assert!(s.production.player.baked());
    assert_eq!(s.work.monitor.as_ref().unwrap().frames.len(), 13);
    s.property("work-value", "20..30")?;
    assert!(s.work.monitor.is_none());
    assert!(s.command("work-peak", 0).is_err());
    s.command("work-capture", 0)?;
    assert_eq!(s.work.monitor.as_ref().unwrap().from, 20);
    s.property("work", "space")?;
    assert!(s.command("work-bind", 0).is_err());
    args.edits.push("work-do=apply".into());
    assert!(Session::new(&args).is_err());
    assert!(!inspection("work-do=extract"));
    assert!(inspection("work-do=enter"));
    assert!(!inspection("work-do=bind"));
    Ok(())
}
#[test]
fn project_checkmarks_survive_opening_a_dependency_but_not_changing_roots() -> Result<()> {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut s = Session::new(&scene(a.path(), 1, 60)?)?;
    s.property("work", "assets")?;
    s.property("work-mark", "work.xrstage")?;
    let diagram = s.sheet(Tab::Assets)?;
    let link = diagram
        .cards
        .iter()
        .find(|v| v.title == "smoke.xrskill")
        .unwrap()
        .id;
    s.command("work-link", link)?;
    assert_eq!(s.work.key()?, "smoke.xrskill");
    s.command("work-close", 0)?;
    s.property("work", "batch")?;
    assert!(s.work.checked.is_empty());
    s.command("work-tab", 1)?;
    assert!(s.work.checked.contains("work.xrstage"));
    s.choose_folder(b.path())?;
    assert!(s.work.checked.is_empty());
    Ok(())
}

#[test]
fn editing_the_motion_range_discards_earlier_frames_and_reference_without_seeking() -> Result<()> {
    let mut s = Session::new(&options(Sample::Skin))?;
    s.command("tool", 20)?;
    s.canvas("blend-grid", 0, 0, 0., 0.)?;
    s.property("work", "motion")?;
    s.property("work-value", "0..90")?;
    s.command("work-capture", 0)?;
    let trace = s.work.motion.as_ref().unwrap();
    assert_eq!(trace.frames.len(), 91);
    s.command("work-seek", 37)?;
    s.command("work-pin", 0)?;
    s.property("work-value", "5..66")?;
    assert!(s.work.motion.is_none() && s.work.reference.is_none());
    assert_eq!(s.tick, 37);
    Ok(())
}

#[test]
fn mounted_project_refresh_and_copy_finish_on_the_paused_window_clock() -> Result<()> {
    use std::time::{Duration, Instant};
    use xrack_testing::{Size, UiDriver};
    let dir = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let state = Session::new(&scene(dir.path(), 3, 60)?)?;
    let (mut ui, _scope) = session::mount(state)?;
    ui.set_playing(false);
    let mut app = UiDriver::headless(ui, Size::new(1360., 854.));
    app.click("work-open");
    app.click("work-assets");
    let until = Instant::now() + Duration::from_secs(10);
    while app.component().get_work_busy() && Instant::now() < until {
        app.advance_frame(Duration::from_millis(17));
        std::thread::yield_now();
    }
    assert!(!app.component().get_work_busy());
    assert_eq!(app.component().get_failure(), "");
    assert_eq!(app.component().get_work_total(), 3);
    app.click("work-search");
    app.fill_focused("work.xrstage");
    assert_eq!(app.component().get_work_count(), 1);
    app.click("work-all");
    assert_eq!(app.component().get_work_marked(), 1);
    use xrack_runtime::{NativeDialogQueue, NativeDialogResult};
    app.click("work-collect");
    let pending = app.scene().native_dialogs();
    assert_eq!(pending.len(), 1);
    let mut queue = NativeDialogQueue::default();
    queue.sync(&[&pending[0]]);
    let request = queue.begin_next().ok_or("Missing folder picker")?;
    assert!(queue.complete(
        request.id,
        NativeDialogResult::Files(vec![dest.path().to_string_lossy().into_owned()])
    ));
    app.resize(Size::new(1360., 854.));
    let until = Instant::now() + Duration::from_secs(10);
    while app.component().get_work_copying() && Instant::now() < until {
        app.advance_frame(Duration::from_millis(17));
        std::thread::yield_now();
    }
    assert_eq!(app.component().get_failure(), "");
    assert!(!app.component().get_work_copying());
    assert_eq!(app.component().get_work_status(), "copied");
    assert_eq!(app.component().get_ticks(), 4);
    assert!(!app.component().get_dirty() && !app.component().get_playing());
    assert!(dest.path().join("XRack-Assets-0001/smoke.xrvfx").exists());
    Ok(())
}

#[test]
fn extension_editor_installs_checked_code_and_replays_streams_without_editing_source() -> Result<()>
{
    let mut s = Session::new(&options(Sample::Aurora))?;
    s.property("work", "groups")?;
    s.command("work-wgsl", 0)?;
    s.property("work-value", "Rim")?;
    s.property(
        "work-code",
        "fn mix_pure(a:vec4f,b:f32)->vec4f{return a*b;}",
    )?;
    s.command("work-install", 0)?;
    let revision = s.effect.doc.revision();
    assert_eq!(s.effect.doc.asset().kernels["Rim"].inputs.len(), 2);
    s.property(
        "work-code",
        "fn invalid(a:vec4f)->vec4f{loop{break;}return a;}",
    )?;
    assert!(s.command("work-install", 0).is_err());
    assert_eq!(s.effect.doc.revision(), revision);
    s.command("work-reload-def", 0)?;
    s.command("work-insert-fn", 0)?;
    assert!(s.work.pane.is_empty());
    s.command("work-data", 0)?;
    s.property("work-value", "wind")?;
    s.command("work-install", 0)?;
    let before = s.effect.doc.revision();
    let cursor = s.tick;
    let d = fx::DataGrid {
        size: [2, 1, 1],
        sampling: fx::Sampling::Linear,
        element: fx::FieldType::Color,
        values: vec![[0.5; 4], [1.; 4]],
    };
    s.property("work-code", &pose::json(&d))?;
    s.command("work-stream", 0)?;
    assert_eq!(s.tick, cursor + 1);
    assert_eq!(
        s.effect.timeline.state().sample_data("wind", [0.5; 4])?,
        [0.75; 4]
    );
    assert_eq!(s.effect.doc.revision(), before);
    s.effect.timeline.seek(0)?;
    assert_ne!(
        s.effect.timeline.state().sample_data("wind", [0.5; 4])?,
        [0.75; 4]
    );
    s.effect.timeline.seek(cursor + 1)?;
    assert_eq!(
        s.effect.timeline.state().sample_data("wind", [0.5; 4])?,
        [0.75; 4]
    );
    Ok(())
}

#[test]
fn device_panel_does_not_invent_values_for_a_headless_view() -> Result<()> {
    let mut s = Session::new(&options(Sample::Aurora))?;
    s.property("work", "monitor")?;
    s.command("work-device", 0)?;
    let p = &s.work.live.profiles[0];
    assert_eq!(p.bytes.total(), 0);
    assert_eq!(p.backend, None);
    assert!(p.samples.is_empty());
    assert_eq!(p.average_ns(effects::Interval::Simulation), None);
    s.command("work-live", 0)?;
    let before = s.tick;
    s.pulse_work(&mut AtelierDesk::new(), 0.1)?;
    assert!(s.tick > before);
    s.command("work-freeze", 0)?;
    s.command("work-counters", 0)?;
    assert!(!s.effect.player.device_profile()?.enabled);
    Ok(())
}

#[test]
fn state_groups_parallel_layers_and_motion_transfer_are_validated_before_history() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source.xrsprite");
    let mut s = Session::new(&options(Sample::Skin))?;
    s.command("tool", 20)?;
    s.canvas("blend-grid", 0, 0, 0., 0.)?;
    s.save(&source)?;
    let start = s.skin.selected().unwrap().motion.clone();
    let root = s.skin.selected().unwrap().joints[0].name.clone();
    s.property("work", "motion")?;
    s.command("work-machine", 0)?;
    s.property("work-value", "locomotion")?;
    s.command("work-wrap-states", 0)?;
    s.property("work-value", "head")?;
    s.property("work-extra", &root)?;
    s.command("work-layer-states", 0)?;
    assert_eq!(s.skin.selected().unwrap().motion, start);
    s.command("work-apply-motion", 0)?;
    let g = &s.skin.selected().unwrap().motion.graph;
    assert_eq!(g.regions["head"].root, Some(0));
    assert!(g.groups.contains_key("locomotion"));
    s.command("work-undo", 0)?;
    assert_eq!(s.skin.selected().unwrap().motion, start);
    s.command("work-redo", 0)?;
    s.command("work-retarget", 0)?;
    s.property("work-value", &source.to_string_lossy())?;
    s.command("work-inspect-map", 0)?;
    let preview = s.work.mapping.as_ref().unwrap();
    assert_eq!(preview.report.clips.len(), start.clips.len());
    s.property("work-extra", "none")?;
    assert!(s.command("work-apply-motion", 0).is_err());
    s.property("work-extra", "")?;
    s.command("work-inspect-map", 0)?;
    s.command("work-apply-motion", 0)?;
    assert_eq!(
        s.skin.selected().unwrap().motion.clips.len(),
        2 * start.clips.len()
    );
    s.command("work-undo", 0)?;
    s.command("work-analyze", 0)?;
    s.property("work-value", "0..8")?;
    s.command("work-capture", 0)?;
    let sample = s.work.motion.as_ref().unwrap().frames[4]
        .joint
        .as_ref()
        .unwrap();
    assert!(sample.regions.contains_key("head"));
    assert!(sample.path.contains(&"locomotion".to_string()));
    Ok(())
}

#[test]
fn existing_projects_receive_a_reviewed_transfer_and_undo_survives_a_tab_change() -> Result<()> {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut s = Session::new(&scene(a.path(), 2, 60)?)?;
    s.property("work", "assets")?;
    s.property("work-mark", "work.xrstage")?;
    s.command("work-exchange", 0)?;
    s.property("work-value", &b.path().to_string_lossy())?;
    s.property("work-extra", "art")?;
    s.command("work-check-disk", 0)?;
    assert_eq!(
        s.work
            .maintenance
            .draft
            .as_ref()
            .unwrap()
            .summary()
            .changes(),
        3
    );
    let f = b.path().join("art/work.xrstage");
    assert!(!f.exists());
    s.property("work-extra", "alternate")?;
    assert!(s.command("work-publish-disk", 0).is_err());
    s.property("work-extra", "art")?;
    s.command("work-check-disk", 0)?;
    s.command("work-publish-disk", 0)?;
    assert!(production::Desk::open(Some(&f), None, 4).is_ok());
    s.command("work-catalog", 0)?;
    s.command("work-exchange", 0)?;
    s.command("work-undo-disk", 0)?;
    assert!(!f.exists());
    s.command("work-redo-disk", 0)?;
    assert!(f.is_file());
    Ok(())
}

#[test]
fn recipe_preview_variation_shared_module_and_undo_are_independent_of_the_live_timeline()
-> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("cosmos.xrvfxlib");
    let mut s = Session::new(&options(Sample::Aurora))?;
    s.command("seek", 18)?;
    let tick = s.tick;
    let base = s.effect.doc.asset().clone();
    s.property("work", "groups")?;
    s.command("work-generate", 0)?;
    s.property("work-pick", "Bloom")?;
    s.command("work-seek", 30)?;
    s.command("work-run", 0)?;
    s.pulse_work(&mut AtelierDesk::new(), 0.12)?;
    assert!(s.work.gallery.preview.as_ref().unwrap().tick > 30);
    s.command("work-run", 0)?;
    s.property("work-value", "Petals")?;
    s.command("work-vary", 0)?;
    let draft = s.work.code.clone();
    s.property("work-save-recipe", path.to_str().unwrap())?;
    assert_eq!(s.tick, tick);
    assert_eq!(s.effect.doc.asset(), &base);
    s.command("work-append-fx", 0)?;
    assert!(
        s.effect
            .doc
            .asset()
            .kernels
            .contains_key("Petals/trajectory")
    );
    s.command("work-undo", 0)?;
    assert_eq!(s.effect.doc.asset(), &base);
    s.property("work-open-recipes", path.to_str().unwrap())?;
    assert_eq!(s.work.code, draft);
    s.command("work-replace-fx", 0)?;
    assert_eq!(
        s.effect.doc.asset(),
        &fx::EffectRecipe::decode(draft.as_bytes())?.build()?
    );
    s.command("work-undo", 0)?;
    assert_eq!(s.effect.doc.asset(), &base);
    Ok(())
}
#[test]
fn fluid_authoring_reports_the_draft_and_rejects_invalid_jets_before_publication() -> Result<()> {
    let mut s = Session::new(&options(Sample::Aurora))?;
    s.property("work", "groups")?;
    s.command("work-fluid", 0)?;
    s.property("work-pick", "Nebula")?;
    s.command("work-seek", 4)?;
    s.command("work-change-integrator", 0)?;
    s.command("work-plus-jet", 0)?;
    s.command("work-plus-lamp", 0)?;
    s.command("work-audit-fluid", 0)?;
    assert_eq!(s.work.gallery_data()["field"]["tick"], 4);
    assert!(s.work.gallery_data()["field"]["occupied"].as_u64().unwrap() > 0);
    assert!(s.effect.doc.asset().medium.is_none());
    s.command("work-apply-medium", 0)?;
    let m = s.effect.doc.asset().medium.as_ref().unwrap();
    assert_eq!(m.lights.len(), 3);
    assert_eq!(m.transport.method, fx::Advection::Euler);
    s.property("work-code", r#"{"transport":{"substeps":0}}"#)?;
    assert!(s.command("work-preview-fx", 0).is_err());
    assert!(s.command("work-apply-medium", 0).is_err());
    assert_eq!(
        s.effect.doc.asset().medium.as_ref().unwrap().lights.len(),
        3
    );
    Ok(())
}

#[test]
fn real_chooser_keeps_a_draft_private_until_apply_and_supports_undo() -> Result<()> {
    use xrack_testing::{Size, UiDriver};
    let mut setup = options(Sample::Aurora);
    setup.locale = Some("en-US".into());
    let (ui, _lease) = session::mount(Session::new(&setup)?)?;
    let mut app = UiDriver::headless(ui, Size::new(1360., 854.));
    app.click("work-open");
    app.click("work-groups");
    click(&mut app, "Presets")?;
    click(&mut app, "Bloom")?;
    let base = app.component().get_work_source();
    click(&mut app, "New variation")?;
    assert_ne!(base, app.component().get_work_source());
    let cursor = app.component().get_work_preview_tick();
    app.click("work-step-next");
    assert_eq!(app.component().get_work_preview_tick(), cursor + 1);
    assert_eq!(app.component().get_work_dials().len(), 8);
    let before = app.component().get_work_dials()[0].amount.clone();
    click(&mut app, "Increase Density")?;
    assert_ne!(before, app.component().get_work_dials()[0].amount);
    assert_eq!(app.component().get_work_preview_tick(), cursor + 1);

    click(&mut app, "Edit settings")?;
    assert_eq!(app.component().get_work_pane(), "recipe");
    click(&mut app, "Run preview")?;
    assert!(!app.component().get_dirty());
    click(&mut app, "Replace graph")?;
    assert_eq!(app.component().get_failure(), "");
    assert!(app.component().get_dirty());
    app.click("work-history-back");
    assert!(!app.component().get_dirty());
    Ok(())
}

#[test]
fn studio_previews_leave_the_document_alone_and_only_apply_commands_request_a_save() {
    for command in [
        "work-open-recipes=palette.xrvfxlib",
        "work-save-recipe=draft.xrvfxlib",
        "work-do=machine",
        "work-do=layer-states",
        "work-do=retarget",
        "work-do=inspect-map",
        "work-do=analyze",
        "work-do=sequencer",
        "work-do=append-section",
        "work-do=repair",
        "work-do=auto-link",
        "work-do=publish-disk",
        "work-do=check-disk",
        "work-do=exchange",
        "work-do=recook",
        "work-do=fluid",
        "work-do=plus-jet",
        "work-do=generate",
        "work-do=change-integrator",
        "work-do=edit-fx",
        "work-do=preview-fx",
        "work-do=vary",
        "work-do=audit-fluid",
    ] {
        assert!(
            inspection(command),
            "Should not save the source document for {command}"
        );
    }
    for op in [
        "apply",
        "apply-motion",
        "connect",
        "result",
        "install",
        "insert-fn",
        "append-fx",
        "replace-fx",
        "apply-medium",
    ] {
        assert!(
            !inspection(&format!("work-do={op}")),
            "Expected an edit for {op}"
        );
    }
}

#[test]
fn project_hints_keep_the_filename_in_both_locales() {
    let s = path_hint(Path::new(
        r"\\?\C:\Users\Someone\Documents\An excessively long project name\External\特效包.xrvfxlib",
    ));
    assert!(s.starts_with("C:…") && s.ends_with("/特效包.xrvfxlib"));
    assert_eq!(
        path_hint(Path::new("Rig/Compass.xrsprite")),
        "Rig/Compass.xrsprite"
    );
}
