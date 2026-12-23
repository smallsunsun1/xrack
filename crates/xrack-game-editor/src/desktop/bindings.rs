//! Connect Studio signals to a single editor session and own their subscriptions.
use super::{
    Editor, FieldEdit, LinkedStudio, PathBuf, PluginEvent, SceneScope, Studio, configure_language,
    imports, invalid, io, tool_windows, workspace,
};

pub(super) fn mount_session(
    mut editor: Editor,
    play: bool,
) -> io::Result<(Studio, SceneScope, LinkedStudio)> {
    editor.plugin_event(PluginEvent::Opened);
    if play && editor.session.is_none() {
        editor.preview = true;
        editor.handle("play", [0.; 2], [0.; 2])?;
    }
    let path = editor.file.path();
    let mut ui = Studio::new();
    ui.set_project_examples(
        editor
            .inspector
            .profile()
            .starter_ids()
            .enumerate()
            .map(|(slot, id)| crate::studio_ui::Entry {
                slot: slot as i64,
                label: id.into(),
                key: slot as i64,
                chosen: editor
                    .inspector
                    .profile()
                    .starter(id)
                    .is_some_and(|s| !s.scene),
            })
            .collect(),
    );
    configure_language(&mut ui, None);
    ui.set_mirror_layout(
        editor
            .playtest
            .as_ref()
            .is_some_and(|host| host.mirror_layout),
    );
    #[cfg(not(feature = "studio_live"))]
    {
        editor.inspector.bind(&mut ui);
        ui.bind_model_tree(editor.tree_model.clone());
        ui.bind_model_stamps(editor.stamps.model());
        ui.bind_model_projections(editor.projection_model.clone());
    }
    let mut scope = SceneScope::new();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    ui.set_file_name(if name.chars().count() > 17 {
        format!("{}…", name.chars().take(16).collect::<String>())
    } else {
        name.into_owned()
    });
    if !play && editor.peer.is_none() {
        editor.read_layout(&mut ui);
    }
    editor.open_workspace();
    editor.set_terrain(&mut ui)?;
    editor.draw(&mut ui, false);
    let editor = std::rc::Rc::new(std::cell::RefCell::new(editor));
    Editor::bind_gameplay(&editor, &mut ui)?;
    let link = LinkedStudio(editor.clone());
    let recording = editor.clone();
    scope.keep(
        ui.recording_file()
            .connect_component(ui.as_weak(), move |ui, (save, path)| {
                let mut editor = recording.borrow_mut();
                let result = editor.replay_command(
                    if *save { "input-save" } else { "input-load" },
                    Some(std::path::Path::new(path)),
                );
                editor.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let keyboard = editor.clone();
    ui.on_input_key(move |key, down| {
        let mut editor = keyboard.borrow_mut();
        !editor.gameplay.transitioning()
            && editor
                .session
                .as_mut()
                .is_some_and(|s| s.input_key(&key, down))
    });
    let controller = editor.clone();
    scope.keep(
        ui.input_pad()
            .connect(move |(device, connected, left, right, buttons)| {
                let mut editor = controller.borrow_mut();
                if (!*connected || !editor.gameplay.transitioning())
                    && let Some(session) = editor.session.as_mut()
                {
                    session.input_gamepad(xrack_runtime::GamepadEvent {
                        device: *device,
                        connected: *connected,
                        left_stick: *left,
                        right_stick: *right,
                        buttons: *buttons,
                        ..Default::default()
                    });
                }
            }),
    );
    let focus = editor.clone();
    scope.keep(ui.release_inputs().connect(move |_| {
        if let Some(session) = focus.borrow_mut().session.as_mut() {
            session.release_inputs();
        }
    }));
    Editor::bind_documents(&editor, &mut ui, &mut scope);
    super::tuning::bind(&editor, &mut ui, &mut scope);
    let frames = editor.clone();
    scope.keep(
        ui.advance_preview()
            .connect_component(ui.as_weak(), move |ui, _| {
                frames.borrow_mut().step_sprite_preview(ui);
            }),
    );
    let atlas = editor.clone();
    scope.keep(
        ui.artwork_file()
            .connect_component(ui.as_weak(), move |ui, (save, path)| {
                let result = atlas
                    .borrow_mut()
                    .atlas_file(ui, *save, std::path::Path::new(path));
                ui.set_failed(result.is_err());
                ui.set_notice(result.err().map(|e| e.to_string()).unwrap_or_default());
            }),
    );
    let palette_state = editor.clone();
    scope.keep(
        ui.graph_tint()
            .connect_component(ui.as_weak(), move |ui, (id, value)| {
                let mut state = palette_state.borrow_mut();
                let [r, g, b, _] = value.0.to_be_bytes();
                let result = state.graph_action(
                    "graph-rgb",
                    [*id as f64, f64::from(r)],
                    [f64::from(g), f64::from(b)],
                );
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let dock_state = editor.clone();
    scope.keep(
        ui.dock_tab()
            .connect_component(ui.as_weak(), move |ui, (key, side, at, split)| {
                let mut state = dock_state.borrow_mut();
                let result = state.dock_panel(ui, *key, *side, *at, split);
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let preferences = editor.clone();
    scope.keep(ui.preference().connect_component(
        ui.as_weak(),
        move |ui, (request, index, split)| {
            let mut state = preferences.borrow_mut();
            let result = state.preference(ui, request, *index, split);
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
        },
    ));
    let timeline = editor.clone();
    scope.keep(
        ui.track()
            .connect_component(ui.as_weak(), move |ui, (verb, frame)| {
                let mut state = timeline.borrow_mut();
                let result = state.camera_track(ui, verb, *frame);
                if result.is_err() {
                    ui.set_track_running(false);
                }
                state.draw(ui, true);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let navigation = editor.clone();
    scope.keep(ui.navigate_view().connect_component(
        ui.as_weak(),
        move |ui, (verb, slot, ax, ay, bx, by)| {
            if ui.get_player() || ui.get_hub() {
                return;
            }
            let mut state = navigation.borrow_mut();
            let result = state.navigate_view(verb, *slot, [*ax, *ay], [*bx, *by]);
            state.draw(ui, !matches!(verb.as_str(), "plane-pick" | "quad"));
            ui.set_failed(result.is_err());
            ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
        },
    ));
    let transform = editor.clone();
    scope.keep(ui.commit_transform().connect_component(
        ui.as_weak(),
        move |ui, (id, field, value)| {
            if ui.get_player() {
                return;
            }
            let mut state = transform.borrow_mut();
            let previous = state.doc.cursor();
            let result = state.set_transform(*id, field, value);
            state
                .doc
                .label_last_edit(previous, format!("Transform #{} · {}", id, field));
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(
                result
                    .map(|_| "Transform updated".to_string())
                    .unwrap_or_else(|e| e.to_string()),
            );
        },
    ));
    let placement = editor.clone();
    scope.keep(
        ui.place_content()
            .connect_component(ui.as_weak(), move |ui, (source, x, y)| {
                let mut state = placement.borrow_mut();
                if ui.get_player() || state.session.is_some() {
                    return;
                }
                let result = if let Some(key) = source.strip_prefix("image:") {
                    state.image_drop(ui, key, [*x, *y])
                } else if let Some(key) = source.strip_prefix("sound:") {
                    state
                        .drop_target(ui, [*x, *y])
                        .and_then(|hit| state.attach_sound(ui, key, hit))
                } else {
                    source
                        .parse::<u32>()
                        .map_err(|_| invalid("Invalid asset ID"))
                        .and_then(|key| state.handle("drop", [f64::from(key), 0.], [*x, *y]))
                };
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let importer = editor.clone();
    scope.keep(
        ui.import_models()
            .connect_component(ui.as_weak(), move |ui, paths| {
                importer.borrow_mut().request_import(
                    ui,
                    paths.iter().map(PathBuf::from).collect(),
                    imports::Kind::Models,
                );
            }),
    );
    let importer = editor.clone();
    scope.keep(
        ui.import_directory()
            .connect_component(ui.as_weak(), move |ui, path| {
                let filter = imports::Folder::for_panel(ui);
                importer.borrow_mut().request_import(
                    ui,
                    vec![PathBuf::from(path)],
                    imports::Kind::Directory(filter),
                );
            }),
    );
    let sounds = editor.clone();
    scope.keep(
        ui.import_sounds()
            .connect_component(ui.as_weak(), move |ui, paths| {
                sounds.borrow_mut().request_import(
                    ui,
                    paths.iter().map(PathBuf::from).collect(),
                    imports::Kind::Sounds,
                );
            }),
    );
    let textures = editor.clone();
    scope.keep(
        ui.import_textures()
            .connect_component(ui.as_weak(), move |ui, paths| {
                textures.borrow_mut().request_import(
                    ui,
                    paths.iter().map(PathBuf::from).collect(),
                    imports::Kind::Textures,
                );
            }),
    );
    let hierarchy = editor.clone();
    scope.keep(
        ui.reparent()
            .connect_component(ui.as_weak(), move |ui, (source, target)| {
                if ui.get_player() {
                    return;
                }
                let mut state = hierarchy.borrow_mut();
                let result = (|| {
                    let child = source
                        .parse::<u32>()
                        .map_err(|_| invalid("Invalid object ID"))?;
                    let parent = u32::try_from(*target).map_err(|_| invalid("Invalid parent"))?;
                    if !state.doc.current().objects.iter().any(|o| o.id == child) {
                        return Err(invalid("Object removed"));
                    }
                    state.execute(workspace::Command::Reparent { child, parent })
                })();
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(str::to_string).unwrap_or_else(|e| e.to_string()));
            }),
    );
    let editing = editor.clone();
    scope.keep(ui.commit_field().connect_component(
        ui.as_weak(),
        move |ui, (object, component, key, text)| {
            let mut state = editing.borrow_mut();
            let id = *object as u32;
            if ui.get_player()
                || state.session.as_ref().is_some_and(|s| !s.live)
                || state.selected != Some(id)
                || state.inspector.name() != component
            {
                return;
            }
            let previous = state.doc.cursor();
            let result = state.edit_field(id, FieldEdit::Set(key, text));
            state
                .doc
                .label_last_edit(previous, format!("Edit property · {key}"));
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(
                result
                    .map(|_| "Property updated".to_string())
                    .unwrap_or_else(|e| e.to_string()),
            );
        },
    ));
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (action, a, b, c, d)| {
                if ui.get_player()
                    && !matches!(
                        action.as_str(),
                        "tick"
                            | "travel-frame"
                            | "play-present"
                            | "seat-ground"
                            | "seat-ray"
                            | "world-poll"
                            | "remote-export"
                            | "remote-tape"
                            | "remote-sync"
                            | "remote-rollback"
                            | "remote-predict"
                            | "pause"
                            | "restart"
                            | "canvas"
                            | "save-game"
                            | "restore-game"
                            | "scene-change"
                            | "ally"
                            | "choice-yes"
                            | "choice-no"
                            | "cast"
                    )
                {
                    return;
                }
                let mut editor = editor.borrow_mut();
                if action == "travel-frame" {
                    editor.advance_travel(ui);
                    return;
                }
                if action == "play-present" {
                    editor.display_frame(ui, *a);
                    return;
                }
                if editor.gameplay.transitioning() && action != "stop" {
                    return;
                }
                if matches!(action.as_str(), "seat-ground" | "seat-ray") {
                    if let Some(s) = &mut editor.session
                        && let Err(e) =
                            s.direct_view(*a as u32, [720, 480], [*b, *c], action == "seat-ray")
                    {
                        ui.set_notice(e.to_string());
                        ui.set_failed(true);
                    }
                    return;
                }
                if matches!(
                    action.as_str(),
                    "input-seek" | "input-previous" | "input-next" | "input-cancel" | "input-poll"
                ) {
                    editor.navigate_replay(ui, action, *a);
                    return;
                }
                if editor.seeking() {
                    if action == "tick" {
                        return;
                    }
                    if matches!(
                        action.as_str(),
                        "stop"
                            | "cancel"
                            | "restart"
                            | "scene-change"
                            | "open-scene"
                            | "restore-game"
                            | "input-live"
                            | "input-replay"
                            | "input-record"
                    ) {
                        editor.cancel_seek();
                    } else if matches!(
                        action.as_str(),
                        "step"
                            | "pause"
                            | "cast"
                            | "canvas"
                            | "choice-yes"
                            | "choice-no"
                            | "live"
                            | "reload-logic"
                            | "spawn"
                            | "keep-spawn"
                            | "retire"
                            | "ally"
                    ) {
                        return;
                    }
                }
                if let Some(mut remote) = editor.remote.take() {
                    let result = remote.event(&mut editor, ui, action, [*c, *d]);
                    editor.remote = Some(remote);
                    if let Err(error) = result {
                        ui.set_failed(true);
                        ui.set_notice(error.to_string());
                    } else if matches!(
                        action.as_str(),
                        "canvas"
                            | "cast"
                            | "remote-export"
                            | "remote-tape"
                            | "remote-sync"
                            | "remote-rollback"
                            | "remote-predict"
                    ) {
                        ui.set_failed(false);
                    }
                    return;
                }
                // Playback never edits the document or changes selection.
                // Avoid evaluating draft, panel and import controls for every pose.
                if matches!(action.as_str(), "pie-tick" | "pie-present") {
                    editor.viewport_input(ui, action, [*a, *b, *c, *d], false);
                    return;
                }
                if action.starts_with("lab-") {
                    let result = editor.lab_action(ui, action, *a as i64);
                    ui.set_lab_failed(result.is_err());
                    if result.is_err() || !matches!(action.as_str(), "lab-clock" | "lab-poll") {
                        ui.set_lab_message(
                            result
                                .map(|msg| {
                                    if action == "lab-export" {
                                        format!("{msg} · {}", ui.get_lab_capture())
                                    } else {
                                        String::from(msg)
                                    }
                                })
                                .unwrap_or_else(|e| e.to_string()),
                        );
                    }
                    return;
                }
                if matches!(action.as_str(), "play" | "world-preview") && editor.lab.is_some() {
                    let _ = editor.lab_action(ui, "lab-close", 0);
                }
                editor.work.helpers_hidden = ui.get_clean_view();
                if action == "peer-follow" {
                    editor.next_peer(ui);
                    return;
                }
                if action.starts_with("resolve-") {
                    let outcome = editor.conflict_action(ui, action);
                    ui.set_failed(outcome.is_err());
                    ui.set_notice(outcome.unwrap_or_else(|e| e.to_string()));
                    if action == "resolve-apply" {
                        editor.draw(ui, false);
                    }
                    return;
                }
                if action == "sync-tick" || action == "accept-remote" {
                    if action == "sync-tick"
                        && let Err(e) = editor.cursor([*a, *b], *c > 0.)
                    {
                        editor.offline = true;
                        editor.sync_label(ui);
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                        return;
                    }
                    let event = editor.sync_tick(ui, action == "accept-remote");
                    let focused = editor.follow_peer(ui);
                    editor.show_peers(ui);
                    if focused && matches!(event, Ok(None)) {
                        editor.draw(ui, false);
                    }
                    match event {
                        Ok(None) => return,
                        Ok(Some(message)) => {
                            editor.draw(ui, false);
                            ui.set_notice(message);
                            ui.set_failed(false);
                        }
                        Err(e) => {
                            editor.sync_label(ui);
                            ui.set_failed(true);
                            ui.set_notice(e.to_string());
                        }
                    }
                    return;
                }
                if action == "xr-file-tick" || action == "play" && editor.session.is_none() {
                    let pending =
                        editor.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer();
                    let changed = editor.refresh_interface(ui).and_then(|hud| {
                        editor.refresh_scripts(pending).map(|actors| hud || actors)
                    });
                    match changed {
                        Ok(true) => {
                            editor.draw(ui, false);
                            ui.set_failed(false);
                            ui.set_notice("External .xr changes applied".into());
                        }
                        Ok(false) => (),
                        Err(error) => {
                            ui.set_failed(true);
                            ui.set_notice(error.to_string());
                            return;
                        }
                    }
                    if action == "xr-file-tick" {
                        return;
                    }
                }
                if action == "watch-tick" {
                    match editor.changed_files() {
                        Ok(None) => return,
                        Ok(Some(message)) => {
                            editor.draw(ui, false);
                            let outcome = editor.set_terrain(ui);
                            ui.set_failed(outcome.is_err());
                            ui.set_notice(
                                outcome
                                    .map(|_| message.to_string())
                                    .unwrap_or_else(|e| e.to_string()),
                            );
                        }
                        Err(e) => {
                            ui.set_failed(true);
                            ui.set_notice(format!("Hot reload failed · {e}"));
                        }
                    }
                    return;
                }
                if action == "picker" {
                    let result = editor
                        .selected
                        .ok_or_else(|| invalid("No object selected"))
                        .and_then(|id| {
                            let map = editor
                                .session
                                .as_ref()
                                .map_or(editor.doc.current(), |s| &s.scene);
                            editor.inspector.candidates(ui, map, id, *a as usize)
                        });
                    if let Err(e) = result {
                        ui.set_candidates(vec![]);
                        ui.set_notice(e.to_string());
                    }
                    return;
                }
                if matches!(action.as_str(), "import-poll" | "cancel-import") {
                    editor.finish_import(ui, action == "cancel-import");
                    return;
                }
                if matches!(
                    action.as_str(),
                    "world-begin" | "world-trace" | "world-cancel"
                ) {
                    if (ui.get_landscape() && ui.get_ground_mode() != 2)
                        || (ui.get_tile_edit() && !ui.get_preview())
                    {
                        if action == "world-cancel" {
                            editor.world_view.cancel_trace(ui)
                        } else {
                            editor
                                .world_view
                                .trace(ui, [*a, *b], action == "world-begin");
                        }
                    }
                    return;
                }
                if action == "world-poll" {
                    if ui.get_world_pending() > 0
                        || ui.get_scenery_pending() > 0
                        || ui.get_mesh_pending()
                        || ui.get_mesh_instances() > 0
                    {
                        editor.draw(ui, true);
                    }
                    return;
                }
                if action.starts_with("world-") || action == "paint-foliage" {
                    let result = editor.world_action(ui, action, [*a, *b], [*c, *d]);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action.starts_with("paint-layer-") {
                    let result = editor.paint_action(ui, action, *a as i64);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if matches!(
                    action.as_str(),
                    "sound-listen" | "sound-stop" | "sound-attach"
                ) {
                    let result = editor.sound_action(ui, action, *a as usize);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if matches!(action.as_str(), "image-tiles" | "image-sprite") {
                    let result = (|| {
                        let name = ui.get_content_title();
                        if editor.image_slot(*a as usize) != Some(&name) {
                            return Err(invalid("Image selection changed"));
                        }
                        let actor = if action == "image-sprite" {
                            Some(
                                editor
                                    .selected
                                    .ok_or_else(|| invalid("Select a sprite actor"))?,
                            )
                        } else {
                            None
                        };
                        editor.image_panel(ui, &name, actor)
                    })();
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action.starts_with("atlas-") {
                    let result = editor.atlas_action(ui, action, *a, *b);
                    if matches!(result, Ok(true)) {
                        editor.plugin_event(PluginEvent::SceneChanged);
                        editor.draw(ui, false);
                    }
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.err().map(|e| e.to_string()).unwrap_or_default());
                    return;
                }
                if action == "tile-stroke" {
                    let previous = editor.doc.cursor();
                    let result = editor.tile_stroke(ui, [*a, *b], [*c, *d]);
                    if previous != editor.doc.cursor() {
                        editor.plugin_event(PluginEvent::SceneChanged);
                    }
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action == "paint-ground" {
                    let result = editor.stroke_landscape(ui, [*a, *b], [*c, *d]);
                    editor.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_owned).unwrap_or_else(|e| e.to_string()));
                    return;
                }
                if action == "checkpoint" {
                    if let Err(e) = editor.execute(workspace::Command::Checkpoint) {
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                    }
                    return;
                }
                if matches!(
                    action.as_str(),
                    "step"
                        | "pause"
                        | "stop"
                        | "play"
                        | "restart"
                        | "restore-game"
                        | "reload-logic"
                ) {
                    editor.panels.xr.clear_trace();
                }
                let pending_xr =
                    editor.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer();
                if ui.get_film_open()
                    && matches!(
                        action.as_str(),
                        "play"
                            | "open-scene"
                            | "scene-change"
                            | "new-scene"
                            | "duplicate-scene"
                            | "flat"
                            | "panel"
                            | "xr-open"
                            | "wb-open"
                            | "plugin"
                            | "load"
                            | "recover"
                    )
                {
                    editor.leave_film(ui);
                }
                if matches!(
                    action.as_str(),
                    "play"
                        | "stop"
                        | "restart"
                        | "restore-game"
                        | "select"
                        | "open-scene"
                        | "scene-change"
                ) {
                    editor.motion_monitor.follow();
                }
                if editor.viewport_input(ui, action, [*a, *b, *c, *d], pending_xr) {
                    return;
                }
                let previous = editor.doc.cursor();
                let result = match action.as_str() {
                    verb if verb.starts_with("scene-file-") => editor.scene_file_action(ui, verb),
                    verb if verb.starts_with("motion-region-") => {
                        editor.region_command(ui, verb, *a as i64)
                    }
                    verb if verb.starts_with("motion-library-") => {
                        editor.motion_library_action(ui, verb)
                    }
                    verb if verb.starts_with("details-") => editor.detail_command(ui, verb, *a),
                    verb if verb.starts_with("groups-") => editor.group_action(ui, verb, *a as i64),
                    verb if verb.starts_with("layer-") => editor.layer_action(ui, verb, *a as i64),
                    verb if verb.starts_with("ext-") => {
                        editor.extension_action(ui, verb, *a as i64)
                    }
                    verb if verb.starts_with("mf-") => editor.function_action(ui, verb, *a as i64),
                    verb if verb.starts_with("history-")
                        || verb.starts_with("gizmo-")
                        || verb == "tools-open" =>
                    {
                        editor.tool_window_action(ui, verb, *a as i64)
                    }
                    name if name.starts_with("plugin-") && name != "plugin-run" => {
                        editor.tool_action(action, *a as i64)
                    }
                    name if name.starts_with("motion-") => editor.debug_motion(ui, name),
                    name if name.starts_with("profile-") => editor.profile_action(name, *a as i64),
                    name if name.starts_with("film-") => editor.film_action(ui, name, [*a, *b, *c]),
                    "play"
                    | "save"
                    | "save-all"
                    | "undo"
                    | "redo"
                    | "panel"
                    | "load"
                    | "close-panel"
                    | "review-native"
                    | "review-native-toggle"
                    | "review-commit"
                        if pending_xr =>
                    {
                        Err(invalid(
                            "Apply or revert the .xr draft before leaving, saving or playing.",
                        ))
                    }
                    name if name.starts_with("package-") => {
                        editor.package_action(ui, name, *a as usize)
                    }
                    name if name.starts_with("wb-") => {
                        if pending_xr {
                            Err(invalid("Apply or revert blueprint source"))
                        } else {
                            editor.work_action(ui, name, *a as i64, [*b, *c])
                        }
                    }
                    name if name.starts_with("xr-") => {
                        editor.xr_action(ui, name, [*a, *b], [*c, *d])
                    }
                    name if name.starts_with("review-") => {
                        editor.review_action(ui, name, *a as usize)
                    }
                    "source-dependents" => editor.source_dependents(ui, *a as usize),
                    "open-dependent" => editor.open_dependent(ui, *a as usize),
                    verb if verb.starts_with("batch-") => editor.batch_content(ui, verb, *a as i64),
                    "material-log" => {
                        Ok("Click WGSL Use the node number above to find the expression")
                    }
                    "references" => editor.show_references(ui),
                    "jump-reference" if a.is_finite() && *a >= 0. && a.fract() == 0. => {
                        editor.jump_reference(ui, *a as usize)
                    }
                    _ => editor.handle(action, [*a, *b], [*c, *d]),
                }
                .and_then(|message| {
                    if !action.starts_with("details-")
                        && !action.starts_with("mf-")
                        && !matches!(
                            action.as_str(),
                            "undo"
                                | "redo"
                                | "wb-undo"
                                | "wb-redo"
                                | "history-jump"
                                | "history-group"
                        )
                    {
                        editor
                            .doc
                            .label_last_edit(previous, tool_windows::edit_name(action));
                    }
                    if let Some(event) = match action.as_str() {
                        "select" | "canvas" => Some(PluginEvent::Selection),
                        "open-scene" | "scene-change" | "new-scene" | "duplicate-scene" => {
                            Some(PluginEvent::SceneChanged)
                        }
                        "history-jump" if previous != editor.doc.cursor() => {
                            Some(if previous > editor.doc.cursor() {
                                PluginEvent::Undo
                            } else {
                                PluginEvent::Redo
                            })
                        }
                        "undo" | "wb-undo" => Some(PluginEvent::Undo),
                        "redo" | "wb-redo" => Some(PluginEvent::Redo),
                        "plugin-run" => Some(PluginEvent::CommandApplied),
                        "save" | "save-all" if editor.session.is_none() => Some(PluginEvent::Saved),
                        "play" | "restart" => Some(PluginEvent::PlayStarted),
                        "stop" => Some(PluginEvent::PlayStopped),
                        _ => None,
                    } {
                        editor.plugin_event(event);
                    }
                    if matches!(
                        action.as_str(),
                        "play" | "restart" | "restore-game" | "open-scene" | "scene-change"
                    ) {
                        editor.panels.capture = Default::default();
                        editor.panels.last_view = None;
                    }
                    editor.sync_documents(ui, action)?;
                    if action == "open-scene" && ui.get_scene_groups_open() {
                        ui.set_group_project(false);
                        ui.set_scene_group_query(String::new());
                        ui.set_scene_group_only(false);
                    }
                    if ui.get_film_open()
                        && matches!(action.as_str(), "undo" | "redo" | "delete" | "history-jump")
                    {
                        editor.show_film(ui);
                    }
                    if !matches!(
                        action.as_str(),
                        "tick" | "drag" | "wb-rig-preview" | "wb-space-pad"
                    ) {
                        editor.refresh_pins(ui);
                    }
                    if matches!(
                        action.as_str(),
                        "load"
                            | "recover"
                            | "plugin-run"
                            | "history-jump"
                            | "undo"
                            | "redo"
                            | "open-scene"
                            | "jump-reference"
                            | "scene-change"
                            | "new-scene"
                            | "duplicate-scene"
                    ) {
                        editor.set_terrain(ui)?;
                    }
                    Ok(message)
                });
                editor.draw(
                    ui,
                    matches!(
                        action.as_str(),
                        "tick" | "step" | "drag" | "cancel-drag" | "film-step" | "film-seek"
                    ),
                );
                if action != "tick" || result.is_err() || !ui.get_failed() {
                    ui.set_failed(result.is_err());
                    if result.is_ok()
                        && matches!(action.as_str(), "tick" | "step" | "play" | "restart")
                        && ui.get_paused()
                        && ui.get_xr_hit()
                        && editor.panels.mode == 10
                    {
                        ui.set_notice(format!(
                            "Paused at end of simulation step    ·    {}    ·    {}",
                            ui.get_xr_sample_name(),
                            ui.get_xr_selection()
                        ));
                    } else {
                        ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
                    }
                }
            }),
    );
    Ok((ui, scope, link))
}
