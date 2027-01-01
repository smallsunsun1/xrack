//! Route editor requests to the active preview and game services.

use super::*;

impl Host {
    fn game_file_instance(&self) -> Result<&Instance, PreviewError> {
        let active = self
            .active
            .as_ref()
            .ok_or_else(|| failure("No preview is loaded."))?;
        if self.debugger.is_some()
            || active.windows.selection().is_some()
            || active.windows.closed()
        {
            return Err(failure("Open the main live preview to use game files."));
        }
        Ok(&active.instance)
    }

    fn load_game_file(
        &mut self,
        kind: game_file::GameFile,
        value: Value,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let accepted = game_file::load(self.game_file_instance()?, kind, value)?;
        if accepted && let Some(preview) = &mut self.active {
            preview.timeline.clear();
        }
        let (mut reply, frame) = self.render_active(!self.check)?;
        match kind {
            game_file::GameFile::Replay => reply.replay_loaded = Some(accepted),
            game_file::GameFile::Save => reply.game_save_loaded = Some(accepted),
            game_file::GameFile::Stage => reply.stage_loaded = Some(accepted),
        }
        Ok((reply, frame))
    }

    fn save_game_file(&self, kind: game_file::GameFile) -> Result<(Reply, Vec<u8>), PreviewError> {
        let value = game_file::save(self.game_file_instance()?, kind)?;
        let reply = match (kind, value) {
            (game_file::GameFile::Replay, Value::StringList(tokens)) => Reply {
                replay_tokens: Some(tokens),
                ..Reply::default()
            },
            (game_file::GameFile::Save, Value::StringList(tokens)) => Reply {
                game_save_tokens: Some(tokens),
                ..Reply::default()
            },
            (game_file::GameFile::Stage, Value::String(contents)) => Reply {
                stage_contents: Some(contents),
                ..Reply::default()
            },
            _ => return Err(failure("Unexpected data from the game file callback.")),
        };
        Ok((reply, Vec::new()))
    }

    pub(super) fn request(&mut self, request: Request) -> Result<(Reply, Vec<u8>), PreviewError> {
        let staged = matches!(request, Request::Load { .. } | Request::LoadMlir { .. });
        let sample = !matches!(
            request,
            Request::Frame
                | Request::AnimationGraph { .. }
                | Request::WorldSnapshot { .. }
                | Request::WorldFrame { .. }
                | Request::WorldStep { .. }
                | Request::WorldImpulse { .. }
                | Request::WorldDrive { .. }
                | Request::WorldBatch { .. }
                | Request::WorldOffset { .. }
                | Request::CurveFrame { .. }
                | Request::IkFrame { .. }
                | Request::JointFrame { .. }
                | Request::Scale { .. }
                | Request::SeekSimulation { .. }
                | Request::ViewportStatistics { .. }
        );
        let (mut reply, frame) = self.dispatch(request)?;
        if let Some(simulation) = &mut reply.simulation {
            let preview = if staged {
                &mut self.pending
            } else {
                &mut self.active
            };
            if let Some(preview) = preview {
                if !preview.windows.timeline_available() {
                    preview.timeline.clear();
                } else if !staged && sample {
                    preview
                        .timeline
                        .observe(&preview.instance, &preview.windows);
                }
                simulation.timeline = preview.timeline.status(&preview.windows);
            }
        }
        Ok((reply, frame))
    }

    fn dispatch(&mut self, request: Request) -> Result<(Reply, Vec<u8>), PreviewError> {
        match request {
            Request::RecordSimulation { enabled, revision } => {
                self.record_simulation(enabled, revision)
            }
            Request::SeekSimulation { index, revision } => self.seek_simulation(index, revision),
            Request::DebugBreakpoints { breakpoints } => {
                self.debugger
                    .as_ref()
                    .ok_or_else(|| failure("preview was not started with debugging"))?
                    .set_breakpoints(breakpoints);
                Ok((Reply::default(), Vec::new()))
            }
            Request::DebugResume { .. } => Err(failure("preview is not paused")),
            Request::Load {
                filename,
                text,
                buffers,
                component,
                scale,
                startup,
                keep_game,
            } => {
                if let Some(scale) = scale {
                    self.scale = Some(scale);
                }
                match (keep_game, startup.as_deref()) {
                    (true, Some(_)) => {
                        self.pending = None;
                        Err(failure("Keep game cannot run a stage startup callback."))
                    }
                    (true, None) => self.load_with_mode(
                        &filename,
                        &text,
                        buffers,
                        component,
                        LoadMode::KeepGame,
                    ),
                    (false, Some(startup)) => self.load_with_mode(
                        &filename,
                        &text,
                        buffers,
                        component,
                        LoadMode::Startup(startup),
                    ),
                    (false, None) => self.load(&filename, &text, buffers, component),
                }
            }
            Request::LoadMlir {
                filename,
                component,
            } => {
                self.pending = None;
                let source = std::fs::read_to_string(&filename)
                    .map_err(|error| failure(format!("{}: {error}", filename.display())))?;
                let filename = filename.to_string_lossy();
                self.start_renderer();
                let preview = xrack_compiler::prepare_mlir_preview(&source, &filename)
                    .map_err(|error| failure(error.to_string()))?;
                self.stage_module(preview, &filename, component, LoadMode::Live)
            }
            Request::Activate { scene_selection } => {
                let mut preview = self
                    .pending
                    .take()
                    .ok_or_else(|| failure("no preview to activate"))?;
                let previous = self
                    .active
                    .as_ref()
                    .filter(|active| active.scope == preview.scope);
                if let Some(active) = previous {
                    preview.windows.restore_root_measurement(&active.windows);
                }
                let scene_object = scene_selection.and_then(|selection| {
                    let active = previous?;
                    if active.windows.selection().is_some() || preview.windows.selection().is_some()
                    {
                        return None;
                    }
                    let (old, old_layout, _) = active.windows.selected().inspect_frame()?;
                    let (new, new_layout, _) = preview.windows.selected().inspect_frame()?;
                    scene_edit::restore_selection((old, old_layout), (new, new_layout), &selection)
                });
                let reply = Reply {
                    replay_files: if self.debugger.is_none() {
                        game_file::capabilities(&preview.instance, game_file::GameFile::Replay)
                    } else {
                        None
                    },
                    game_save_files: if self.debugger.is_none() {
                        game_file::capabilities(&preview.instance, game_file::GameFile::Save)
                    } else {
                        None
                    },
                    stage_files: if self.debugger.is_none() {
                        game_file::capabilities(&preview.instance, game_file::GameFile::Stage)
                    } else {
                        None
                    },
                    native_dialog: preview
                        .windows
                        .begin_native_dialog()
                        .map(dialog::Panel::from),
                    window_closed: preview.windows.closed(),
                    scene_object,
                    scene_measurement: preview.windows.measurement(),
                    ..Reply::default()
                };
                self.activation = self.activation.wrapping_add(1);
                self.active = Some(preview);
                Ok((reply, Vec::new()))
            }
            Request::Frame => self.render_active(true),
            Request::WorldOffset {
                child,
                ticket,
                parent,
                parent_ticket,
            } => {
                let active = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                let offset =
                    world_offset(&active.instance, child, &ticket, parent, &parent_ticket)?;
                Ok((
                    Reply {
                        world_offset: Some(offset),
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::WorldStep { steps, threshold } => {
                if !(1..=4).contains(&steps) || threshold.is_some_and(|v| !v.is_finite() || v <= 0.)
                {
                    return Err(failure(
                        "Expected one to four steps and a positive impulse threshold",
                    ));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                active.windows.set_paused(true);
                let mut completed = 0;
                let mut paused = false;
                // Check every fixed tick, including the middle of a batch.
                for _ in 0..steps {
                    let Some(Value::Float(peak)) =
                        active.instance.invoke("xrack-world-step", &[])?
                    else {
                        return Err(failure("Missing world step sample"));
                    };
                    if !peak.is_finite() || peak < 0. {
                        return Err(failure(
                            "The world could not step. Check its active dynamic bodies.",
                        ));
                    }
                    completed += 1;
                    if threshold.is_some_and(|limit| peak >= limit) {
                        paused = true;
                        break;
                    }
                }
                let (mut reply, bytes) = self.render_active(true)?;
                reply.world_advance = Some(serde_json::json!({"steps":completed,"paused":paused}));
                Ok((reply, bytes))
            }
            Request::WorldDrive {
                id,
                first_ticket,
                second_ticket,
                target,
            } => {
                let parse = |text: &str| {
                    text.parse::<i64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| failure("Invalid joint ticket"))
                };
                let a = parse(&first_ticket)?;
                let b = parse(&second_ticket)?;
                if a == b || id.trim().is_empty() || !target.is_finite() || target.abs() > 1e6 {
                    return Err(failure("Invalid joint target"));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                active.windows.set_paused(true);
                if active.instance.invoke(
                    "xrack-world-drive",
                    &[
                        Value::String(id),
                        Value::Int(a),
                        Value::Int(b),
                        Value::Float(target),
                    ],
                )? != Some(Value::Bool(true))
                {
                    return Err(failure(
                        "Select an active motor and a target inside its limits.",
                    ));
                }
                self.render_active(true)
            }
            Request::WorldImpulse {
                index,
                ticket,
                amount,
            } => {
                let ticket = ticket
                    .parse::<i64>()
                    .map_err(|_| failure("Invalid rigid body ticket"))?;
                if !(0..2048).contains(&index)
                    || ticket <= 0
                    || !amount.into_iter().all(|v| v.abs() <= 1e6)
                {
                    return Err(failure("Invalid impulse"));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                let [x, y, z] = amount;
                let impulse = Value::Vector3D(xrack_runtime::scene3d::Vector3D::new(x, y, z));
                active.windows.set_paused(true);
                if active.instance.invoke(
                    "xrack-world-impulse",
                    &[Value::Int(index), Value::Int(ticket), impulse],
                )? != Some(Value::Bool(true))
                {
                    return Err(failure("Select an active dynamic body and check its axes."));
                }
                self.render_active(true)
            }
            Request::WorldBatch { edits } => {
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                world_batch(&active.instance, edits)?;
                active.windows.set_paused(true);
                self.render_active(true)
            }
            Request::WorldFrame {
                index,
                ticket,
                center,
                position,
                transform,
            } => {
                use xrack_runtime::{
                    Length, Point2D,
                    scene3d::{Point3D, Vector3D},
                };
                let ticket = ticket
                    .parse::<i64>()
                    .map_err(|_| failure("Invalid placement ticket"))?;
                if !(0..2048).contains(&index)
                    || ticket <= 0
                    || !center.into_iter().chain(position).all(f64::is_finite)
                {
                    return Err(failure("Invalid placement sample"));
                }
                let active = self
                    .active
                    .as_mut()
                    .ok_or_else(|| failure("No layout is loaded"))?;
                active.windows.set_paused(true);
                let (method, a, b) = if let Some(shape) = transform {
                    if !shape.rotation.into_iter().all(f64::is_finite)
                        || !shape.scale.into_iter().all(|s| (0.01..=100.).contains(&s))
                    {
                        return Err(failure("Invalid placement rotation or scale"));
                    }
                    let vector = |[x, y, z]: [f64; 3]| Value::Vector3D(Vector3D::new(x, y, z));
                    (
                        "xrack-world-transform",
                        vector(shape.rotation),
                        vector(shape.scale),
                    )
                } else {
                    (
                        "xrack-world-drag",
                        Value::Point2D(Point2D::new(Length(center[0]), Length(center[1]))),
                        Value::Point3D(Point3D::new(position[0], position[1], position[2])),
                    )
                };
                let result = active
                    .instance
                    .invoke(method, &[Value::Int(index), Value::Int(ticket), a, b])?;
                if result != Some(Value::Bool(true)) {
                    return Err(failure("The placement is no longer active."));
                }
                self.render_active(true)
            }
            Request::WorldSnapshot { id, since, views } => {
                let preview = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("No world scene is running."))?;
                // Reloading the same component preserves its selection scope.
                // A newly activated instance can reuse the old revision, so
                // only cache within one activation. A missing revision forces
                // a full report.
                let world_revision = preview
                    .instance
                    .cached_preview_child_integer(&id, "revision", None)
                    .map(|revision| format!("{}:{id}:{revision}", self.activation));
                // The camera and layout may change without a world mutation.
                let report =
                    if views.is_none() && world_revision.is_some() && since == world_revision {
                        None
                    } else {
                        let projection =
                            views.as_ref().and_then(|views| {
                                preview.windows.selected().inspect_frame().map(
                                    |(root, layout, _)| {
                                        scene_edit::WorldProjection::new(root, layout, views)
                                    },
                                )
                            });
                        Some(world_snapshot(&preview.instance, projection.as_ref())?)
                    };
                Ok((
                    Reply {
                        world_snapshot: report,
                        world_revision,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::AnimationGraph { id } => {
                let active = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("No scene is running."))?;
                let read = |name, field| {
                    active
                        .instance
                        .cached_preview_child_integer(&id, name, field)
                };
                let animation_graph =
                    read("playback", Some("ticket")).map(|ticket| AnimationGraphSnapshot {
                        state: read("state-index", None).unwrap_or(-1),
                        transition: read("transition-index", None).unwrap_or(-1),
                        ticket: ticket.to_string(),
                    });
                Ok((
                    Reply {
                        animation_graph,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::CurveFrame { time, slot, values } => self.curve_frame(time, slot, values),
            Request::IkFrame { time, slot, point } => self.ik_frame(time, slot, point),
            Request::JointFrame {
                clip,
                time,
                yaw,
                pitch,
                strength,
                joints,
            } => self.joint_frame(clip, time, yaw, pitch, strength, joints),
            Request::PauseSimulation { paused } => {
                if self.debugger.is_some() {
                    return Err(failure("Clock controls require a live preview"));
                }
                self.active_windows()?.set_paused(paused);
                self.render_active(true)
            }
            Request::StepSimulation => {
                if self.debugger.is_some() || !self.active_windows()?.step() {
                    return Err(failure("Pause the simulation before stepping"));
                }
                self.render_active(true)
            }
            Request::LoadReplay { tokens } => {
                self.load_game_file(game_file::GameFile::Replay, Value::StringList(tokens))
            }
            Request::SaveReplay => self.save_game_file(game_file::GameFile::Replay),
            Request::LoadGameSave { tokens } => {
                self.load_game_file(game_file::GameFile::Save, Value::StringList(tokens))
            }
            Request::SaveGameSave => self.save_game_file(game_file::GameFile::Save),
            Request::LoadStage { contents } => {
                self.load_game_file(game_file::GameFile::Stage, Value::String(contents))
            }
            Request::ReloadStage { contents } => {
                let accepted = game_file::reload_stage(self.game_file_instance()?, contents)?;
                if accepted && let Some(preview) = &mut self.active {
                    preview.timeline.clear();
                }
                let (mut reply, frame) = self.render_active(accepted && !self.check)?;
                reply.stage_loaded = Some(accepted);
                Ok((reply, frame))
            }
            Request::SaveStage => self.save_game_file(game_file::GameFile::Stage),
            Request::ViewportStatistics { enabled } => {
                let renderer = self
                    .renderer
                    .as_mut()
                    .ok_or_else(|| failure("no preview renderer is active"))?;
                renderer.set_viewport_statistics_enabled(enabled);
                self.render_active(true)
            }
            Request::Inspect => {
                let Preview {
                    instance,
                    windows,
                    schedule,
                    ..
                } = self
                    .active
                    .as_ref()
                    .ok_or_else(|| failure("no preview component is loaded"))?;
                let mut inspection = inspect(windows.selected(), schedule)?;
                if windows.selection().is_none() {
                    inspection.properties = instance
                        .properties()
                        .take(128)
                        .map(|(name, ty, writable)| InspectedProperty {
                            name: name.into(),
                            kind: format!("{ty:?}"),
                            writable,
                        })
                        .collect();
                }
                Ok((
                    Reply {
                        inspection: Some(inspection),
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::SceneTree => {
                let scene = self.active_windows()?.selected();
                let scene_tree = scene
                    .inspect_frame()
                    .map(|(node, layout, _)| scene_edit::tree(node, layout));
                Ok((
                    Reply {
                        scene_tree,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::SelectSceneNode {
                viewport_path,
                row,
                id,
                node_reference,
            } => {
                let scene = self.active_windows()?.selected();
                let scene_object = scene.inspect_frame().and_then(|(node, layout, _)| {
                    let row = match node_reference.as_deref() {
                        Some(reference) => Some(scene_edit::resolve_node_row(
                            node,
                            &viewport_path,
                            reference,
                        )?),
                        None => row,
                    };
                    scene_edit::select(node, layout, &viewport_path, row, &id)
                });
                Ok((
                    Reply {
                        scene_object,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::SelectSceneInstance {
                viewport_path,
                row,
                mesh_node,
                index,
                node_reference,
            } => {
                let scene = self.active_windows()?.selected();
                let scene_object = scene.inspect_frame().and_then(|(node, layout, _)| {
                    let row = match node_reference.as_deref() {
                        Some(reference) => {
                            scene_edit::resolve_node_row(node, &viewport_path, reference)?
                        }
                        None => row,
                    };
                    scene_edit::select_instance(
                        node,
                        layout,
                        &viewport_path,
                        row,
                        [mesh_node, index],
                    )
                });
                Ok((
                    Reply {
                        scene_object,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::FrameSceneSelection {
                viewport_path,
                row,
                instance,
            } => {
                let windows = self.active_windows()?;
                let scene = windows.selected();
                let (node, layout, _) = scene
                    .inspect_frame()
                    .ok_or_else(|| failure("no preview frame"))?;
                let (target, bounds) =
                    scene_edit::frame_selection(node, layout, &viewport_path, row, instance)
                        .ok_or_else(|| failure("the selection has no frameable geometry"))?;
                windows
                    .selected_mut()
                    .set_viewport_camera_fit(target, bounds);
                self.render_active(true)
            }
            Request::UseSceneCamera {
                viewport_path,
                row,
                id,
            } => {
                let windows = self.active_windows()?;
                let scene = windows.selected();
                let (node, layout, _) = scene
                    .inspect_frame()
                    .ok_or_else(|| failure("no preview frame"))?;
                let (target, reference) =
                    scene_edit::preview_camera_selection(node, layout, &viewport_path, row, &id)
                        .ok_or_else(|| failure("the selected camera is no longer available"))?;
                windows
                    .selected_mut()
                    .set_viewport_camera(target, id, reference);
                self.render_active(true)
            }
            Request::ResetSceneCamera => {
                let redraw = self
                    .active_windows()?
                    .selected_mut()
                    .reset_viewport_camera();
                self.render_active(redraw)
            }
            Request::NavigateSceneCamera { orbit, pan, zoom } => {
                let redraw = self
                    .active_windows()?
                    .selected_mut()
                    .navigate_viewport_camera(orbit, pan, zoom);
                self.render_active(redraw)
            }
            Request::PickSceneObject { x, y, parent } => {
                let scene = self.active_windows()?.selected();
                let scene_object = scene.inspect_frame().and_then(|(node, layout, _)| {
                    scene_edit::pick(node, layout, Point { x, y }, parent)
                });
                Ok((
                    Reply {
                        scene_object,
                        ..Reply::default()
                    },
                    Vec::new(),
                ))
            }
            Request::MeasureScenePoint {
                x,
                y,
                follow_surface,
            } => {
                let point = Point { x, y };
                self.edit_measurement(if follow_surface {
                    scene_measure::MeasureAction::Follow(point)
                } else {
                    scene_measure::MeasureAction::Add(point)
                })
            }
            Request::UndoSceneMeasurement => {
                self.edit_measurement(scene_measure::MeasureAction::Undo)
            }
            Request::ClearSceneMeasurement => {
                self.edit_measurement(scene_measure::MeasureAction::Clear)
            }
            Request::RestoreWindow => self.interact(PreviewScene::request_window_restore),
            Request::Scale { scale } => {
                self.scale = Some(scale);
                self.render_active(true)
            }
            Request::SelectWindow { window } => {
                let changed = self.active_windows()?.select(window);
                self.render_active(changed)
            }
            Request::NativeDialogResult { id, result } => {
                let changed = self
                    .active_windows()?
                    .finish_native_dialog(id, result.into());
                self.render_active(changed)
            }
            Request::ClipboardResult { id, success, text } => {
                let changed = self.active_windows()?.finish_clipboard(id, success, &text);
                self.render_active(changed)
            }
            Request::Escape => self.interact(PreviewScene::escape),
            Request::Gamepad { input } => {
                let input = GamepadInput::decode(input).map_err(failure)?;
                if self.check {
                    self.active_windows()?.selected_mut().gamepad_input(input);
                    Ok((Reply::default(), Vec::new()))
                } else {
                    self.interact_if(|scene| scene.gamepad_input(input))
                }
            }
            Request::Composition { id, phase } => match phase {
                CompositionPhase::Start => {
                    self.interact_with(|scene, renderer| scene.begin_text_composition(renderer, id))
                }
                CompositionPhase::Update { text } => {
                    self.interact_if(|scene| scene.update_text_composition(id, text))
                }
                CompositionPhase::Commit { text } => {
                    self.interact_if(|scene| scene.finish_text_composition(id, &text))
                }
                CompositionPhase::Cancel => {
                    self.interact_if(|scene| scene.cancel_text_composition(id))
                }
            },
            Request::Key {
                key,
                text,
                pressed,
                repeat,
                control,
                shift,
                alt,
                meta,
                primary,
                macos,
            } => {
                let event = KeyEvent {
                    key,
                    text,
                    repeat,
                    modifiers: KeyModifiers {
                        control,
                        shift,
                        alt,
                        meta,
                        primary,
                    },
                };
                self.interact_with(|scene, renderer| {
                    scene.keyboard_for_platform(
                        renderer,
                        &event,
                        pressed,
                        macos.unwrap_or(cfg!(target_os = "macos")),
                    )
                })
            }
            Request::Click { x, y } if x.is_finite() && y.is_finite() => {
                self.interact(|scene| scene.click(Point { x, y }))
            }
            Request::Click { .. } => Err(failure("invalid click position")),
            Request::ContextMenu { x, y } if x.is_finite() && y.is_finite() => {
                self.interact_if(|scene| scene.open_context_menu(Some(Point { x, y })))
            }
            Request::Hover { x, y } if x.is_finite() && y.is_finite() => {
                self.interact_if(|scene| scene.hover(Point { x, y }))
            }
            Request::Leave => self.interact_if(PreviewScene::leave),
            Request::ContextMenu { .. } | Request::Hover { .. } => {
                Err(failure("invalid menu pointer position"))
            }
            Request::Pointer {
                phase,
                x,
                y,
                click,
                pan,
                contact,
                primary,
                touch,
                button,
                control,
                shift,
                alt,
                meta,
            } if x.is_finite() && y.is_finite() => {
                let point = Point { x, y };
                let contact = PointerContact {
                    id: contact,
                    primary,
                    event: PointerEvent {
                        button: if pan {
                            PointerButton::Middle
                        } else {
                            button.into()
                        },
                        is_touch: touch,
                        modifiers: KeyModifiers {
                            control,
                            shift,
                            alt,
                            meta,
                            primary: if cfg!(target_os = "macos") {
                                meta
                            } else {
                                control
                            },
                        },
                        ..Default::default()
                    },
                };
                self.interact_if(|scene| match phase {
                    PointerPhase::Press => scene.press_contact(contact, point, pan),
                    PointerPhase::Move => scene.move_contact(contact, point),
                    PointerPhase::Release => scene.finish_contact(contact, point, click, false),
                    PointerPhase::Cancel => scene.finish_contact(contact, point, false, true),
                })
            }
            Request::Pointer { .. } => Err(failure("invalid pointer position")),
            Request::FileDrag {
                sequence,
                x,
                y,
                paths,
                drop,
            } if x.is_finite() && y.is_finite() => {
                self.interact_if(|scene| scene.file_drag(sequence, Point { x, y }, paths, drop))
            }
            Request::FileDrag { .. } => Err(failure("invalid file drop position")),
            Request::FileDragLeave { sequence } => {
                self.interact_if(|scene| scene.leave_file_drag(sequence))
            }
            Request::DelayKey { key, pressed } => {
                self.interact_if(|scene| match (key.map(ActivationKey::from), pressed) {
                    (Some(key), true) => scene.press_delay_key(key),
                    (Some(key), false) => scene.release_delay_key(key),
                    (None, _) => scene.cancel_delay_key(),
                })
            }
            Request::SplitDrag { phase, x, y, start }
                if x.is_finite()
                    && y.is_finite()
                    && start.is_none_or(|(x, y)| x.is_finite() && y.is_finite()) =>
            {
                let point = Point { x, y };
                self.interact_if(|scene| match phase {
                    SplitPhase::Start => start.is_some_and(|(x, y)| {
                        scene.begin_split_drag(Point { x, y }) && scene.move_split_drag(point)
                    }),
                    SplitPhase::Move => scene.move_split_drag(point),
                    SplitPhase::Finish => {
                        scene.move_split_drag(point);
                        scene.finish_split_drag()
                    }
                    SplitPhase::Cancel => scene.finish_split_drag(),
                })
            }
            Request::SplitDrag { .. } => Err(failure("invalid split position")),
            Request::Wheel {
                x,
                y,
                dx,
                dy,
                shift,
                control,
                alt,
                meta,
                lines,
            } if [x, y, dx, dy].into_iter().all(f32::is_finite)
                && lines.is_none_or(|(x, y)| x.is_finite() && y.is_finite()) =>
            {
                let event = xrack_runtime::WheelEvent {
                    delta_x: xrack_runtime::Length(f64::from(dx)),
                    delta_y: xrack_runtime::Length(f64::from(dy)),
                    lines_x: lines.map_or(0.0, |(x, _)| f64::from(x)),
                    lines_y: lines.map_or(0.0, |(_, y)| f64::from(y)),
                    is_line: lines.is_some(),
                    modifiers: KeyModifiers {
                        shift,
                        control,
                        alt,
                        meta,
                        primary: if cfg!(target_os = "macos") {
                            meta
                        } else {
                            control
                        },
                    },
                    ..Default::default()
                };
                self.interact_with(|scene, renderer| {
                    scene.wheel_event_with_renderer(renderer, Point { x, y }, event);
                    true
                })
            }
            Request::Wheel { .. } => Err(failure("invalid wheel input")),
            Request::Edit {
                action,
                text,
                select,
            } => {
                let action = match action.as_str() {
                    "paste" => return self.interact(|scene| scene.paste(&text)),
                    "undo" => return self.interact(|scene| scene.replay_edit(false)),
                    "redo" => return self.interact(|scene| scene.replay_edit(true)),
                    "tab" => return self.interact(|scene| scene.table_tab(select)),
                    "up" => {
                        return self.interact(|scene| scene.navigate(NavigationKey::Up, select));
                    }
                    "down" => {
                        return self.interact(|scene| scene.navigate(NavigationKey::Down, select));
                    }
                    "page_up" => {
                        return self
                            .interact(|scene| scene.navigate(NavigationKey::PageUp, select));
                    }
                    "page_down" => {
                        return self
                            .interact(|scene| scene.navigate(NavigationKey::PageDown, select));
                    }
                    "insert" => EditAction::Insert(&text),
                    "backspace" => EditAction::Backspace,
                    "delete" => EditAction::Delete,
                    "left" => EditAction::Left(select),
                    "right" => EditAction::Right(select),
                    "home" => EditAction::Home(select),
                    "end" => EditAction::End(select),
                    "select_all" => EditAction::SelectAll,
                    _ => return Err(failure("unknown text edit action")),
                };
                self.interact(|scene| scene.edit(action))
            }
        }
    }
}
