use super::*;

#[test]
fn plugin_validation_is_atomic_and_success_is_undoable() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    struct Tool(bool);
    impl studio::EditorPlugin for Tool {
        fn title(&self) -> &str {
            if self.0 { "Valid" } else { "Invalid" }
        }
        fn describe(&self, _: &WorldMap, ids: &[u32]) -> String {
            format!("Selected {}", ids.len())
        }
        fn apply(&self, map: &mut WorldMap, ids: &[u32]) -> std::io::Result<()> {
            let mut pose = map.transform3d(ids[0])?.unwrap();
            pose.x = if self.0 { 11.125 } else { f64::INFINITY };
            map.set_transform3d(ids[0], pose)
        }
    }
    let root = std::env::temp_dir().join(format!("plugin-{}.xrgame", std::process::id()));
    projects::create(&root, "empty")?;
    let (mut ui, _scope) = studio::open_project_with_plugins(
        &root,
        vec![Box::new(Tool(false)), Box::new(Tool(true))],
    )?;
    ui.invoke_action("plugin".into());
    assert_eq!(ui.get_plugin_info(), "Selected 1");
    let x = ui.get_points()[0].x;
    ui.invoke_action("plugin-run".into());
    assert!(ui.get_failed());
    assert_eq!(ui.get_points()[0].x, x);
    ui.invoke_send("plugin".into(), 1., 0., 0., 0.);
    ui.invoke_action("plugin-run".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert_ne!(ui.get_points()[0].x, x);
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].x, x);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn production_plugin_preview_is_validated_committed_once_and_observable()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    use studio::{EditorPlugin, PluginCommand, PluginEvent, PluginInput};
    use xrack_game::map::WorldMap;
    struct Shift(Rc<Cell<u32>>, Rc<RefCell<Vec<PluginEvent>>>);
    impl EditorPlugin for Shift {
        fn title(&self) -> &str {
            "Shift"
        }
        fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
            "Test".into()
        }
        fn apply(&self, _: &mut WorldMap, _: &[u32]) -> std::io::Result<()> {
            unreachable!()
        }
        fn commands(&self) -> &'static [PluginCommand] {
            &[PluginCommand {
                key: "shift",
                title: "Move",
                input: Some(PluginInput {
                    label: "px",
                    initial: 1,
                    min: -10,
                    max: 10,
                }),
            }]
        }
        fn run(&self, key: &str, n: i32, map: &mut WorldMap, ids: &[u32]) -> std::io::Result<()> {
            assert_eq!(key, "shift");
            self.0.set(self.0.get() + 1);
            map.move_subtrees(ids, [i64::from(n), 0])
        }
        fn validate(&self, map: &WorldMap) -> std::io::Result<()> {
            if map.objects[0].at[0] > 520 {
                return Err(std::io::Error::other("outside"));
            }
            Ok(())
        }
        fn on_event(&self, e: PluginEvent, _: &WorldMap, _: &[u32]) {
            self.1.borrow_mut().push(e);
        }
    }
    let dir = std::env::temp_dir().join(format!("extension-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let count = Rc::new(Cell::new(0));
    let events = Rc::new(RefCell::new(vec![]));
    let (mut app, _scope) = studio::open_project_with_plugins(
        &dir,
        vec![Box::new(Shift(count.clone(), events.clone()))],
    )?;
    app.invoke_action("plugin".into());
    let before = app.get_points()[0].x;
    app.invoke_send("plugin-input".into(), 11., 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_send("plugin-input".into(), 10., 0., 0., 0.);
    app.invoke_action("plugin-preview".into());
    assert!(app.get_failed());
    assert_eq!(app.get_points()[0].x, before);
    app.invoke_send("plugin-input".into(), 5., 0., 0., 0.);
    app.invoke_action("plugin-preview".into());
    assert!(app.get_plugin_staged(), "{}", app.get_notice());
    assert_eq!(app.get_points()[0].x, before);
    app.invoke_action("plugin-run".into());
    assert_eq!(count.get(), 2);
    assert!(app.get_points()[0].x > before);
    app.invoke_action("undo".into());
    assert_eq!(app.get_points()[0].x, before);
    assert_eq!(
        events.borrow().as_slice(),
        [
            PluginEvent::Opened,
            PluginEvent::CommandApplied,
            PluginEvent::Undo
        ]
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn extension_presets_recall_both_offsets_and_preview_is_atomic()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("xrack-plugin-preset-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    let (mut app, scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("plugin".into());
    app.set_plugin_query("Plane offset".into());
    app.invoke_action("plugin-filter".into());
    let tools = app.get_plugin_commands();
    assert_eq!(tools.len(), 1);
    app.invoke_send("plugin-pick".into(), tools[0].key as f64, 0., 0., 0.);
    assert_eq!(app.get_plugin_parameters().len(), 2);
    app.invoke_send("plugin-input".into(), 35., 0., 0., 0.);
    app.invoke_send("plugin-parameter".into(), 1., 0., 0., 0.);
    app.invoke_send("plugin-input".into(), -26., 0., 0., 0.);
    app.invoke_action("plugin-save".into());
    assert!(
        app.get_plugin_preset() && !app.get_dirty(),
        "{}",
        app.get_notice()
    );
    drop((app, scope));
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("plugin".into());
    app.invoke_send("plugin-command".into(), 3., 0., 0., 0.);
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("plugin-restore");
    assert_eq!(ui.component().get_plugin_value(), 35);
    ui.update(|a| a.invoke_send("plugin-parameter".into(), 1., 0., 0., 0.));
    assert_eq!(ui.component().get_plugin_value(), -26);
    let p = ui.component().get_points()[0].clone();
    ui.click("plugin-preview");
    assert!(ui.component().get_plugin_staged());
    ui.click("plugin-more");
    assert!(!ui.component().get_plugin_staged());
    ui.click("plugin-restore");
    ui.click("plugin-preview");
    assert_eq!(ui.component().get_points()[0].x, p.x);
    ui.click("apply-plugin");
    let moved = ui.component().get_points()[0].clone();
    assert_ne!(p.x, moved.x);
    assert_ne!(p.z, moved.z);
    ui.click("undo");
    assert_eq!(ui.component().get_points()[0].x, p.x);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn named_plugin_schema_and_cross_plugin_search_respect_stable_ids()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{EditorPlugin, PluginInput, PluginParameter};
    use xrack_game::map::WorldMap;
    struct Tool(&'static str, &'static str, bool);
    const X: PluginParameter = PluginParameter {
        key: "x",
        input: PluginInput {
            label: "Offset",
            min: -10,
            max: 10,
            initial: 0,
        },
    };
    impl EditorPlugin for Tool {
        fn id(&self) -> &str {
            self.0
        }
        fn title(&self) -> &str {
            self.1
        }
        fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
            self.0.into()
        }
        fn parameters(&self, _: &str) -> &'static [PluginParameter] {
            if self.2 { &[X, X] } else { &[X] }
        }
    }
    let dir = std::env::temp_dir().join(format!("xrack-schemas-{}", std::process::id()));
    projects::create(&dir, "empty")?;
    assert!(studio::open_project_with_plugins(&dir, vec![Box::new(Tool("a", "A", true))]).is_err());
    assert!(
        studio::open_project_with_plugins(
            &dir,
            vec![
                Box::new(Tool("a", "A", false)),
                Box::new(Tool("a", "B", false))
            ]
        )
        .is_err()
    );
    let (mut app, _scope) = studio::open_project_with_plugins(
        &dir,
        vec![
            Box::new(Tool("north", "Left", false)),
            Box::new(Tool("south", "Right", false)),
        ],
    )?;
    app.invoke_action("plugin".into());
    app.set_plugin_query("SOUTH apply".into());
    app.invoke_action("plugin-filter".into());
    let commands = app.get_plugin_commands();
    assert_eq!(commands.len(), 1);
    app.invoke_send("plugin-pick".into(), commands[0].key as f64, 0., 0., 0.);
    assert_eq!(app.get_plugin_info(), "south");
    app.invoke_send("plugin-input".into(), 11., 0., 0., 0.);
    assert!(app.get_failed());
    assert_eq!(app.get_plugin_value(), 0);
    app.invoke_send("plugin-input".into(), 6., 0., 0., 0.);
    app.invoke_action("plugin-save".into());
    app.invoke_send("plugin-pick".into(), 0., 0., 0., 0.);
    assert!(!app.get_plugin_preset());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn transaction_window_groups_reversible_changes_and_rejects_stale_targets()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("history-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    let (mut app, _scope) = studio::open_project(&dir, false)?;
    app.invoke_action("model".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("edit-tools");
    let windows = ui.component().secondary_windows().unwrap();
    assert_eq!(windows.len(), 1);
    let mut tools = UiDriver::headless(windows[0].mount().unwrap(), Size::new(598., 568.));
    let start = ui.component().get_history_cursor();
    let original = ui.component().get_points()[0].x;
    ui.update(|a| a.invoke_edit_transform(1, "x".into(), "312".into()));
    let mid = ui.component().get_history_cursor();
    ui.update(|a| a.invoke_edit_transform(1, "yaw".into(), "90".into()));
    let end = ui.component().get_history_cursor();
    assert_eq!(ui.component().get_history_rows().len(), 3);
    ui.update(|a| {
        a.set_history_group("Place actors".into());
        a.invoke_send("history-group".into(), start as f64, 0., 0., 0.);
    });
    assert_eq!(
        ui.component().get_history_rows().len(),
        2,
        "{}",
        ui.component().get_notice()
    );
    assert!(
        ui.component().get_history_rows()[0]
            .label
            .contains("Place actors")
    );
    tools.update(|_| {});
    tools.click("history-back");
    assert_eq!(ui.component().get_history_cursor(), start);
    assert_eq!(ui.component().get_points()[0].x, original);
    assert!(!ui.component().get_dirty());
    ui.update(|a| a.invoke_send("history-jump".into(), mid as f64, 0., 0., 0.));
    assert!(ui.component().get_failed());
    tools.click("history-forward");
    assert_eq!(ui.component().get_history_cursor(), end);
    ui.update(|a| a.invoke_send("open-scene".into(), 0., 0., 0., 0.));
    assert_ne!(ui.component().get_history_cursor(), end);
    ui.update(|a| a.invoke_send("history-jump".into(), end as f64, 0., 0., 0.));
    assert!(ui.component().get_failed());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn registered_panels_render_values_and_route_only_declared_commands()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{EditorPlugin, PanelItem, PluginPanel};
    use xrack_game::map::WorldMap;
    struct Inspector(bool);
    const PANEL: PluginPanel = PluginPanel {
        key: "info",
        title: "Actor Info",
    };
    impl EditorPlugin for Inspector {
        fn title(&self) -> &str {
            "Actor Tools"
        }
        fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
            "actor command".into()
        }
        fn panels(&self) -> &'static [PluginPanel] {
            if self.0 { &[PANEL, PANEL] } else { &[PANEL] }
        }
        fn panel_items(&self, _: &str, _: &WorldMap, ids: &[u32]) -> Vec<PanelItem> {
            vec![
                PanelItem::Heading("Actor".into()),
                PanelItem::Value {
                    label: "Actor ID".into(),
                    value: format!("{ids:?}"),
                },
                PanelItem::Meter {
                    label: "Ratio".into(),
                    value: 0.5,
                    maximum: 1.,
                },
                PanelItem::Meter {
                    label: "Invalid".into(),
                    value: f64::NAN,
                    maximum: 1.,
                },
                PanelItem::Command {
                    key: "hidden".into(),
                    label: "Missing".into(),
                },
                PanelItem::Command {
                    key: "apply".into(),
                    label: "Apply".into(),
                },
            ]
        }
    }
    let dir = std::env::temp_dir().join(format!("panel-tools-{}", std::process::id()));
    projects::create(&dir, "arena")?;
    assert!(studio::open_project_with_plugins(&dir, vec![Box::new(Inspector(true))]).is_err());
    let (mut app, _scope) =
        studio::open_project_with_plugins(&dir, vec![Box::new(Inspector(false))])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.invoke_action("tools-open".into());
    let windows = app.secondary_windows().unwrap();
    let mut child = UiDriver::headless(windows[0].mount().unwrap(), Size::new(598., 568.));
    child.click("show-extensions");
    assert_eq!(app.get_tools_tab(), 2);
    let items = app.get_extension_items();
    assert_eq!(items[1].value, "[1]");
    assert_eq!(items[2].ratio, 0.5);
    assert_eq!(items[3].value, "—");
    assert_eq!(items[4].action, -1);
    app.invoke_send("select".into(), 2., 0., 0., 0.);
    assert_eq!(app.get_extension_items()[1].value, "[2]");
    app.invoke_send("ext-command".into(), 1., 0., 0., 0.);
    assert!(app.get_failed());
    app.invoke_send("ext-command".into(), items[5].action as f64, 0., 0., 0.);
    assert_eq!(app.get_panel(), 8, "{}", app.get_notice());
    assert_eq!(app.get_plugin_info(), "actor command");
    assert!(!app.get_dirty());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn plugin_controls_validate_registration_and_live_widget_limits()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::{EditorPlugin, PropertyControl, PropertyEditor};
    struct Controls(bool);
    impl EditorPlugin for Controls {
        fn title(&self) -> &str {
            "Custom Properties"
        }
        fn describe(&self, _: &xrack_game::map::WorldMap, _: &[u32]) -> String {
            String::new()
        }
        fn property_editors(&self) -> &'static [PropertyEditor] {
            if self.0 {
                &[PropertyEditor {
                    component: "Appearance",
                    path: "yaw",
                    title: "Invalid",
                    control: PropertyControl::Slider {
                        min: 120,
                        max: -30,
                        step: 1,
                    },
                }]
            } else {
                &[
                    PropertyEditor {
                        component: "Appearance",
                        path: "yaw",
                        title: "Compass",
                        control: PropertyControl::Slider {
                            min: -180,
                            max: 180,
                            step: 10,
                        },
                    },
                    PropertyEditor {
                        component: "Appearance",
                        path: "scale",
                        title: "Gauge",
                        control: PropertyControl::Meter { min: 25, max: 300 },
                    },
                ]
            }
        }
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("game");
    projects::create(&root, "arena")?;
    assert!(studio::open_project_with_plugins(&root, vec![Box::new(Controls(true))]).is_err());
    let (mut app, _scope) =
        studio::open_project_with_plugins(&root, vec![Box::new(Controls(false))])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Compass".into());
    app.invoke_action("details-open".into());
    assert_eq!(app.get_details_step(), 10);
    assert_eq!(app.get_details_max(), 180);
    app.invoke_send("details-number".into(), 17., 0., 0., 0.);
    assert!(app.get_failed() && !app.get_dirty());
    app.invoke_send("details-number".into(), 30., 0., 0., 0.);
    assert_eq!(app.get_details_value(), "30");
    app.set_details_search("Gauge".into());
    app.invoke_action("details-filter".into());
    assert_eq!(app.get_details_kind(), 2);
    assert!(app.get_details_lock());
    app.set_details_draft("150".into());
    app.invoke_action("details-commit".into());
    assert!(app.get_failed());
    Ok(())
}

#[test]
fn tool_bindings_search_across_levels_and_reopen_with_dock_position()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("tools");
    projects::create(&root, "arena")?;
    let (mut a, _owner) = studio::open_project(&root, false)?;
    a.invoke_open_workbench();
    a.invoke_send("wb-bind-tool".into(), 0., 0., 0., 0.);
    a.invoke_send("wb-bind-side".into(), 0., 0., 0., 0.);
    a.invoke_send("wb-bind-side".into(), 0., 0., 0., 0.);
    assert_eq!(
        a.get_work_data().shortcuts.snapshot()[0].key,
        4,
        "{}",
        a.get_notice()
    );
    for (query, needle) in [
        ("@prism", "Model"),
        (".Animator", "Animator"),
        ("/scene", "Scene"),
        ("#scene 1", "scene"),
    ] {
        a.set_work_query(query.into());
        a.invoke_action("wb-search".into());
        assert!(
            a.get_work_rows().iter().any(|r| r.label.contains(needle)),
            "{query} {}",
            a.get_notice()
        );
    }
    a.invoke_send("wb-pick".into(), 0., 0., 0., 0.);
    assert!(!a.get_failed(), "{}", a.get_notice());
    assert_eq!(a.get_work_mode(), 0);
    assert!(!a.get_dirty());
    let (app, _scope) = studio::open_project(&root, false)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let mut event = xrack_runtime::KeyEvent {
        key: "F1".into(),
        ..Default::default()
    };
    event.modifiers.shift = true;
    ui.dispatch_focus_key(&event, true);
    ui.dispatch_focus_key(&event, false);
    assert_eq!(
        ui.component().get_work_mode(),
        4,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_work_side(), 1);
    Ok(())
}

#[test]
fn package_versions_validate_inertly_and_never_install_native_code()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("packages");
    let file = temp.path().join("tools.json");
    projects::create(&root, "arena")?;
    let (mut a, _s) = studio::open_project(&root, false)?;
    a.invoke_send("select".into(), 1., 0., 0., 0.);
    a.invoke_action("plugin".into());
    a.invoke_action("package-open".into());
    a.set_package_path(file.to_string_lossy().into_owned());
    let package = |version: i32, value: i32, source: &str| {
        format!(
            r#"{{"format":1,"id":"xrack.example","version":[1,{version},0],"title":"Scene tools","entries":[{{"type":"tool","title":"Shift along X","host":"xrack.align","command":"shift","values":{{"value":{value}}}}},{{"type":"blueprint","title":"Actor logic","source":"{source}"}}]}}"#
        )
    };
    let source = include_str!("../samples/functions.xr").replace('\n', "\\n");
    std::fs::write(&file, package(0, 12, "broken"))?;
    a.invoke_action("package-check".into());
    assert!(a.get_failed() && !a.get_package_pending());
    std::fs::write(&file, package(0, 2048, &source))?;
    a.invoke_action("package-check".into());
    assert!(a.get_failed());
    for (n, value) in [(0, 33), (1, 44)] {
        std::fs::write(&file, package(n, value, &source))?;
        a.invoke_action("package-check".into());
        assert!(a.get_package_pending(), "{}", a.get_notice());
        a.invoke_action("package-install".into());
        assert!(!a.get_failed() && !a.get_dirty(), "{}", a.get_notice());
        assert_eq!(a.get_package_entries().len(), 2);
    }
    a.invoke_action("package-check".into());
    assert!(a.get_failed());
    a.invoke_action("package-toggle".into());
    a.invoke_send("package-use".into(), 0., 0., 0., 0.);
    assert!(a.get_failed());
    let (mut b, _owner) = studio::open_project(&root, false)?;
    b.invoke_send("select".into(), 1., 0., 0., 0.);
    b.invoke_action("plugin".into());
    b.invoke_action("package-open".into());
    assert!(!b.get_package_enabled() && b.get_package_rollback());
    b.invoke_action("package-rollback".into());
    assert!(b.get_package_name().contains("1.0.0"));
    b.invoke_action("package-toggle".into());
    b.invoke_send("package-use".into(), 0., 0., 0., 0.);
    assert!(!b.get_dirty() && !b.get_plugin_staged());
    assert_eq!(b.get_plugin_value(), 33);
    b.invoke_action("package-open".into());
    b.invoke_send("package-use".into(), 1., 0., 0., 0.);
    assert_eq!(b.get_panel(), 10);
    assert_eq!(b.get_xr_buffer(), include_str!("../samples/functions.xr"));
    assert!(!b.get_dirty());
    b.invoke_action("xr-apply".into());
    assert!(!b.get_failed() && b.get_dirty(), "{}", b.get_notice());
    Ok(())
}

#[test]
fn native_review_keeps_local_overrides_until_selected_and_rejects_stale_data()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::{
        map::{EditChoice, WorldMap},
        scenes::SceneCatalog,
    };
    let root = tempfile::tempdir()?;
    let dir = root.path().join("native");
    projects::create(&dir, "empty")?;
    let profile = studio::GameProfile::new()?.with::<rotor::RotorModule>()?;
    let mut catalog = SceneCatalog::default();
    catalog.set_modules(profile.modules())?;
    std::fs::write(dir.join("scenes.json"), catalog.encode()?)?;
    std::fs::create_dir(dir.join("scripts"))?;
    std::fs::write(dir.join(rotor::NAME), rotor::SCRIPT)?;
    let mut defaults = profile.declarations("scene")?;
    let r = defaults[0].components.get_mut("Rotor").unwrap();
    r.insert("angle".into(), "10".into());
    r.insert("step".into(), "3".into());
    let initial = WorldMap::new([32, 20], [32, 32])?;
    let plan = initial.regenerate(defaults, &profile, |_| Ok(EditChoice::Local))?;
    let mut map = plan.preview().clone();
    let id = map.generated_id("rotor.main").unwrap();
    let mut data = map.scene.components(id).unwrap().clone();
    data.get_mut("Rotor")
        .unwrap()
        .insert("angle".into(), "90".into());
    map.set_components(id, data)?;
    map.set_label(id, "Edited")?;
    let path = dir.join("scene.xrscene");
    std::fs::write(&path, map.to_scene()?)?;
    let allowed = studio::GameProfile::new()?.allow::<rotor::RotorModule>()?;
    let (app, _scope) = studio::open_project_with_profile(&dir, false, allowed)?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("files");
    ui.click("sync-native");
    assert_eq!(
        ui.component().get_review_mode(),
        4,
        "{}",
        ui.component().get_notice()
    );
    assert_eq!(ui.component().get_review_options().len(), 1);
    assert!(!ui.component().get_review_options()[0].chosen);
    ui.click("review-commit");
    ui.click("save");
    let merged = WorldMap::from_scene(&std::fs::read(&path)?)?;
    let values = &merged.scene.components(id).unwrap()["Rotor"];
    assert_eq!(values["angle"], "90");
    assert_eq!(values["step"], "7");
    assert_eq!(merged.label(id), Some("Edited"));
    ui.click("undo");
    ui.click("files");
    ui.click("sync-native");
    ui.update(|app| app.invoke_send("review-native-toggle".into(), 0., 0., 0., 0.));
    assert!(
        ui.component().get_review_options()[0].chosen,
        "{}",
        ui.component().get_notice()
    );
    ui.click("review-commit");
    ui.click("save");
    let accepted = WorldMap::from_scene(&std::fs::read(&path)?)?;
    assert_eq!(
        accepted.scene.components(id).unwrap()["Rotor"]["angle"],
        "0"
    );
    assert_eq!(accepted.generated_id("rotor.main"), Some(id));
    Ok(())
}

#[test]
fn independently_built_plugin_runs_in_a_transaction() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("Workspace.xrgame");
    projects::create(&project, "empty")?;
    let plugin =
        studio::ProcessPlugin::new(std::path::Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let (mut ui, _scope) = studio::open_project_with_plugins(&project, vec![Box::new(plugin)])?;
    ui.invoke_action("plugin".into());
    ui.invoke_action("plugin-run".into());
    assert!(!ui.get_failed(), "{}", ui.get_notice());
    assert!((ui.get_points()[0].base_y - 1.25).abs() < 1e-6);
    ui.invoke_action("undo".into());
    assert_eq!(ui.get_points()[0].base_y, 0.);
    Ok(())
}

#[test]
fn external_plugin_cannot_publish_an_unselected_object_edit()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    use studio::EditorPlugin;
    use xrack_game::{map::WorldMap, scene::SceneTransform};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("invalid-plugin");
    std::fs::write(
        &path,
        r#"#!/bin/sh
printf '%s' '{"version":VERSION,"changes":[{"op":"rename","id":1,"label":"First"},{"op":"rename","id":2,"label":"Other"}]}'
"#.replace("VERSION",&studio::plugin_api::VERSION.to_string()),
    )?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    let plugin = studio::ProcessPlugin::new(&path)?;
    let mut map = WorldMap::new_scene()?;
    map.place_3d("first", None, SceneTransform::default())?;
    map.place_3d("second", None, SceneTransform::default())?;
    let before = map.clone();
    let err = plugin.apply(&mut map, &[1]).unwrap_err();
    assert!(err.to_string().contains("outside"), "{err}");
    assert_eq!(map, before);
    Ok(())
}

#[test]
fn external_extension_supplies_inspector_cancellable_import_and_export_gate()
-> Result<(), Box<dyn std::error::Error>> {
    use studio::EditorPlugin;
    let root = tempfile::tempdir()?;
    let project = root.path().join("Actors.xrgame");
    projects::create(&project, "arena")?;
    let plugin =
        studio::ProcessPlugin::extension(std::path::Path::new(&std::env::var("XRACK_TEST_LIFT")?))?;
    let mut map = xrack_game::map::WorldMap::new_scene()?;
    assert!(plugin.check_export(&map).is_err());
    map.place("actor", [1, 1])?;
    plugin.check_export(&map)?;
    let import = plugin.model_converter().unwrap();
    let input = root.path().join("sources");
    std::fs::create_dir(&input)?;
    let path = input.join("marker.stl");
    let mut bytes = vec![0; 80];
    bytes.extend_from_slice(&1u32.to_le_bytes());
    for value in [0f32, 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0.] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    std::fs::write(&path, &bytes)?;
    assert!(import.accepts(&path));
    let (mut app, _scope) = studio::open_project_with_plugins(&project, vec![Box::new(plugin)])?;
    app.invoke_send("select".into(), 1., 0., 0., 0.);
    app.set_details_search("Bearing".into());
    app.invoke_action("details-open".into());
    assert_eq!(app.get_details_step(), 15);
    assert!(!app.get_sensor_shapes().iter().any(|s| s.guide));
    app.invoke_action("model".into());
    assert!(app.get_preview());
    let guides = app
        .get_sensor_shapes()
        .into_iter()
        .filter(|s| s.guide)
        .collect::<Vec<_>>();
    assert_eq!(guides.len(), 2);
    assert_eq!(guides[0].mesh, "primitive:box");
    assert_eq!(guides[0].extent.z, 2.5);
    assert_eq!(guides[1].mesh, "primitive:sphere");
    app.invoke_action("details-close".into());
    assert!(!app.get_sensor_shapes().iter().any(|s| s.guide));
    app.invoke_action("flat".into());
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    let begin = |ui: &mut Studio| ui.invoke_import_folder(input.to_string_lossy().into_owned());
    ui.update(begin);
    ui.click("cancel-import");
    assert!(!ui.component().get_import_busy());
    assert!(
        !ui.component()
            .get_library()
            .iter()
            .any(|e| e.label.ends_with("marker.glb"))
    );
    ui.update(begin);
    wait_for_import(&mut ui)?;
    assert!(
        !ui.component().get_failed(),
        "{}",
        ui.component().get_notice()
    );
    assert!(
        ui.component()
            .get_library()
            .iter()
            .any(|e| e.label.ends_with("marker.glb"))
    );
    ui.update(|app| app.invoke_action("save".into()));
    assert!(std::fs::read_to_string(project.join("assets.json"))?.contains("marker.glb"));
    Ok(())
}
