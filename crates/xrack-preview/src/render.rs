//! Load programs and produce frames, measurements, and animation previews.

use super::*;

impl Host {
    pub(super) fn start_renderer(&mut self) {
        if !self.check && self.renderer.is_none() {
            self.renderer_startup
                .get_or_insert_with(HeadlessRendererStartup::start);
        }
    }

    pub(super) fn load(
        &mut self,
        filename: &str,
        text: &str,
        buffers: BTreeMap<PathBuf, String>,
        component: Option<String>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.load_with_mode(filename, text, buffers, component, LoadMode::Live)
    }

    pub(super) fn load_with_mode(
        &mut self,
        filename: &str,
        text: &str,
        buffers: BTreeMap<PathBuf, String>,
        component: Option<String>,
        mode: LoadMode<'_>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.pending = None;
        self.start_renderer();
        let preview = self
            .compiler
            .prepare(text, filename, buffers)
            .map_err(|error| failure(error.to_string()))?;
        self.stage_module(preview, filename, component, mode)
    }

    pub(super) fn stage_module(
        &mut self,
        mut preview: PreviewModule,
        filename: &str,
        component: Option<String>,
        mode: LoadMode<'_>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let translations = preview.take_translation_catalog();
        let (program, assets) = if let Some(debugger) = &self.debugger {
            Program::from_module_for_debugging(
                &preview.module,
                filename,
                translations,
                debugger.clone(),
            )?
        } else {
            Program::from_module_with_file_resources(&preview.module, filename, translations)?
        };
        preview.inputs.extend(assets);
        self.stage(
            filename,
            (program, Rc::new(render_schedule(&preview.module))),
            preview.components,
            preview.inputs.into_iter().collect(),
            component,
            mode,
        )
    }

    pub(super) fn stage(
        &mut self,
        filename: &str,
        (program, schedule): (Program, Rc<RenderSchedule>),
        components: Vec<String>,
        inputs: Vec<PathBuf>,
        component: Option<String>,
        mode: LoadMode<'_>,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let selected = component
            .filter(|name| components.contains(name))
            .or_else(|| components.first().cloned())
            .ok_or_else(|| failure("this file has no component to preview"))?;
        let scope = if let Some(active) = &self.active
            && active.filename == filename
            && active.component == selected
        {
            active.scope
        } else {
            self.scope = self.scope.wrapping_add(1);
            self.scope
        };
        let instance = program.create(&selected).map_err(PreviewError::from)?;
        if matches!(mode, LoadMode::KeepGame) {
            let active = self
                .active
                .as_ref()
                .filter(|active| {
                    self.debugger.is_none()
                        && active.filename == filename
                        && active.component == selected
                        && !active.windows.closed()
                })
                .ok_or_else(|| failure("Keep game requires the same live component."))?;
            // Import into the isolated candidate. In particular, do not share a
            // writable model that a rejected import could mutate in the old game.
            game_file::restore_on_edit(&active.instance, &instance)?;
        } else {
            if let Some(active) = &self.active
                && active.filename == filename
            {
                instance.restore_preview_state(&active.instance)?;
            }
            if let LoadMode::Startup(startup) = mode
                && instance.invoke(startup, &[])? != Some(Value::Bool(true))
            {
                return Err(failure(
                    "Stage could not be loaded. Check diagnostics in the stage editor.",
                ));
            }
        }
        let mut windows = Windows::new(Box::new(instance.clone()));
        if let Some(active) = &self.active
            && active.filename == filename
            && active.component == selected
        {
            windows.release_restored_gamepads(&active.windows);
            windows.set_paused(active.windows.paused());
        }
        let history = if matches!(mode, LoadMode::KeepGame)
            && let Some(previous) = &self.active
            && previous.timeline.is_recording()
            && previous.windows.timeline_available()
        {
            windows.restore_paused_steps(previous.windows.manual_steps());
            previous.timeline.clone()
        } else {
            timeline::Timeline::new(&instance)
        };
        let initial_scene = instance.try_render().map_err(PreviewError::from)?;
        let png = if self.check {
            Vec::new()
        } else {
            if self.renderer.is_none() {
                let startup = self
                    .renderer_startup
                    .take()
                    .unwrap_or_else(HeadlessRendererStartup::start);
                let (renderer, _) = startup.finish(&initial_scene).map_err(failure)?;
                self.renderer = Some(renderer);
            }
            drop(initial_scene);
            let renderer = self
                .renderer
                .as_mut()
                .ok_or_else(|| failure("preview renderer was not initialized"))?;
            windows
                .render(renderer, self.scale.unwrap_or(1.0), scope)
                .map_err(failure)?
        };
        if let Some(error) = instance.take_error() {
            return Err(error.into());
        }
        let reply = Reply {
            debug_locations: self.debugger.as_ref().map(|debugger| debugger.locations()),
            components,
            inputs,
            component: Some(selected.clone()),
            next_frame_ms: next_frame_ms(&windows),
            simulation: self
                .debugger
                .is_none()
                .then(|| SimulationSnapshot::capture(&instance, &windows)),
            windows: windows.descriptions(),
            window: windows.selection(),
            window_minimized: windows.selected().window_status().minimized,
            gamepad_enabled: windows.selected().accepts_gamepad(),
            size: (!png.is_empty()).then(|| windows.selected().logical_size()),
            ime_area: ime_area(windows.selected()),
            scene_editing: has_scene_viewport(windows.selected()),
            viewport_statistics: self
                .renderer
                .as_ref()
                .and_then(Renderer::viewport_statistics)
                .map(viewport_statistics_json),
            ..Reply::default()
        };
        self.pending = Some(Preview {
            schedule,
            filename: filename.into(),
            component: selected,
            scope,
            program,
            timeline: history,
            instance,
            windows,
        });
        Ok((reply, png))
    }

    pub(super) fn interact(
        &mut self,
        action: impl FnOnce(&mut PreviewScene),
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.interact_if(|scene| {
            action(scene);
            true
        })
    }

    pub(super) fn interact_if(
        &mut self,
        action: impl FnOnce(&mut PreviewScene) -> bool,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        self.interact_with(|scene, _| action(scene))
    }

    pub(super) fn interact_with(
        &mut self,
        action: impl FnOnce(&mut PreviewScene, &mut Renderer) -> bool,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let (windows, renderer) = match (&mut self.active, &mut self.renderer) {
            (Some(preview), Some(renderer)) => (&mut preview.windows, renderer),
            (None, _) => return Err(failure("no preview component is loaded")),
            _ => return Err(failure("no preview renderer is active")),
        };
        let _canvas = windows.selected().canvas_callback_scope(renderer);
        let redraw = !windows.closed() && action(windows.selected_mut(), renderer);
        self.render_active(redraw)
    }

    pub(super) fn active_windows(&mut self) -> Result<&mut Windows, PreviewError> {
        self.active
            .as_mut()
            .map(|preview| &mut preview.windows)
            .ok_or_else(|| failure("no preview component is loaded"))
    }

    pub(super) fn edit_measurement(
        &mut self,
        action: scene_measure::MeasureAction,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let measurement = self.active_windows()?.edit_measurement(action);
        Ok((
            Reply {
                scene_measurement: Some(measurement),
                ..Reply::default()
            },
            Vec::new(),
        ))
    }

    pub(super) fn render_active(&mut self, redraw: bool) -> Result<(Reply, Vec<u8>), PreviewError> {
        let Preview {
            instance,
            windows,
            scope,
            ..
        } = self
            .active
            .as_mut()
            .ok_or_else(|| failure("no preview component is loaded"))?;
        if let Some(error) = instance.take_error() {
            return Err(error.into());
        }
        if windows.closed() {
            return Ok((
                Reply {
                    window_closed: true,
                    ..Reply::default()
                },
                Vec::new(),
            ));
        }
        if !redraw {
            return Ok((Reply::default(), Vec::new()));
        }
        if self.check {
            instance.try_render()?;
            return Ok((
                Reply {
                    simulation: self
                        .debugger
                        .is_none()
                        .then(|| SimulationSnapshot::capture(instance, windows)),
                    ..Reply::default()
                },
                Vec::new(),
            ));
        }
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| failure("no preview renderer is active"))?;
        renderer.poll_viewport_gpu_timing();
        instance.try_render().map_err(PreviewError::from)?;
        let png = windows
            .render(renderer, self.scale.unwrap_or(1.0), *scope)
            .map_err(failure)?;
        if let Some(error) = instance.take_error() {
            return Err(error.into());
        }
        let clipboard = windows.take_clipboard_request().map(|request| Clipboard {
            id: request.id,
            text: request.text,
        });
        let native_dialog = windows.begin_native_dialog().map(dialog::Panel::from);
        let scene = windows.selected();
        Ok((
            Reply {
                clipboard,
                native_dialog,
                window_closed: windows.closed(),
                window_minimized: scene.window_status().minimized,
                gamepad_enabled: scene.accepts_gamepad(),
                simulation: self
                    .debugger
                    .is_none()
                    .then(|| SimulationSnapshot::capture(instance, windows)),
                next_frame_ms: next_frame_ms(windows)
                    .into_iter()
                    .chain(renderer.render_stats_pending().then_some(8))
                    .min(),
                windows: windows.descriptions(),
                window: windows.selection(),
                size: (!png.is_empty()).then(|| scene.logical_size()),
                table_tab_enabled: scene.table_tab_enabled(),
                control_navigation_enabled: scene.control_navigation_enabled(),
                menu_open: scene.menu_open(),
                cursor: Some(cursor_name(scene.cursor_shape())),
                ime_area: ime_area(scene),
                scene_editing: has_scene_viewport(scene),
                camera_framed: scene.is_viewport_framed(),
                camera_overridden: scene.has_viewport_camera_override(),
                scene_measurement: windows.measurement(),
                delay_keyboard_enabled: scene.delay_keyboard_enabled(),
                viewport_statistics: renderer.viewport_statistics().map(viewport_statistics_json),
                ..Reply::default()
            },
            png,
        ))
    }

    // The joint editor owns a separate preview process. Sample after rendering
    // so hit targets use the exact fitted cameras that produced this PNG.
    // Lanes and layer weights are editable only in the instrumented copy.
    // Read all values before returning the matching image from this instance.
    pub(super) fn curve_frame(
        &mut self,
        time: f64,
        slot: i64,
        values: [f64; 4],
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        if !time.is_finite()
            || time < 0.0
            || !(-1..64 * 512).contains(&slot)
            || !values.into_iter().all(f64::is_finite)
        {
            return Err(failure("Invalid curve sample"));
        }
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| failure("No curve scene is loaded"))?;
        active.windows.set_paused(true);
        let [at, value, incoming, outgoing] = values.map(Value::Float);
        let Some(Value::Record(sample)) = active.instance.invoke(
            "xrack-curve-sample",
            &[
                Value::Float(time),
                Value::Int(slot),
                at,
                value,
                incoming,
                outgoing,
            ],
        )?
        else {
            return Err(failure("Expected curve values"));
        };
        let mut fields = BTreeMap::new();
        for (name, value) in sample.fields() {
            let Value::Float(n) = value else {
                return Err(failure("Expected a numeric track"));
            };
            if !n.is_finite() || fields.len() >= 66 {
                return Err(failure("Invalid curve response"));
            }
            fields.insert(name.to_owned(), *n);
        }
        let (mut reply, png) = self.render_active(true)?;
        reply.curve_frame = Some(fields);
        Ok((reply, png))
    }

    // The IK editor compiles an in-memory copy of the scene with a typed
    // sampler. Seek and draw the very same instance with game clocks paused.
    pub(super) fn ik_frame(
        &mut self,
        time: f64,
        slot: i64,
        point: [f64; 3],
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        if !time.is_finite()
            || time < 0.
            || !(-1..1024).contains(&slot)
            || !point.into_iter().all(f64::is_finite)
        {
            return Err(failure("Invalid IK sample"));
        }
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| failure("No IK scene is loaded"))?;
        active.windows.set_paused(true);
        let pos = xrack_runtime::Point3D::new(point[0], point[1], point[2]);
        let Some(Value::Record(data)) = active.instance.invoke(
            "xrack-ik-sample",
            &[Value::Float(time), Value::Int(slot), Value::Point3D(pos)],
        )?
        else {
            return Err(failure("Expected an IK sample record"));
        };
        let xyz = |field| match data.field(field) {
            Some(Value::Point3D(p)) if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() => {
                Ok([p.x, p.y, p.z])
            }
            _ => Err(failure("Missing or non-finite IK coordinate")),
        };
        let scalar = |field| match data.field(field) {
            Some(Value::Float(n)) if n.is_finite() => Ok(*n),
            _ => Err(failure("Missing or non-finite IK length")),
        };
        let flag = |field| match data.field(field) {
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(failure("Missing IK flag")),
        };
        let pose = IkPose {
            anchor: xyz("anchor")?,
            target: xyz("target")?,
            pole: xyz("pole")?,
            joint: xyz("joint")?,
            tip: xyz("tip")?,
            upper: scalar("upper")?,
            lower: scalar("lower")?,
            valid: flag("valid")?,
            reached: flag("reached")?,
            clockwise: flag("clockwise")?,
        };
        let (mut reply, png) = self.render_active(true)?;
        reply.ik_frame = Some(pose);
        Ok((reply, png))
    }

    pub(super) fn joint_frame(
        &mut self,
        clip: String,
        time: f64,
        yaw: f64,
        pitch: f64,
        strength: f64,
        joints: [Vec<i64>; 2],
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        if joints
            .iter()
            .any(|side| side.len() > 512 || side.iter().any(|id| *id < 0))
            || !time.is_finite()
            || time < 0.0
            || !yaw.is_finite()
            || !(-89.0..=89.0).contains(&pitch)
            || !(0.0..=1.0).contains(&strength)
        {
            return Err(failure("Invalid joint preview parameters"));
        }
        let view = self
            .active
            .as_ref()
            .filter(|p| p.component == "XrackJointPreview")
            .ok_or_else(|| failure("Open a joint preview before sampling"))?;
        let instance = view.instance.clone();
        for (name, value) in [
            ("clip-name", Value::String(clip)),
            ("time", Value::Float(time)),
            ("yaw", Value::Float(yaw)),
            ("pitch", Value::Float(pitch)),
            ("strength", Value::Float(strength)),
        ] {
            instance.set(name, value)?;
        }
        let (mut reply, png) = self.render_active(true)?;
        let mut points = [Vec::new(), Vec::new()];
        for (side, indices) in joints.into_iter().enumerate() {
            for id in indices {
                let Some(Value::ProjectedPoint3D(p)) =
                    instance.invoke("joint-at", &[Value::Bool(side == 1), Value::Int(id)])?
                else {
                    return Err(failure("Expected a projected joint"));
                };
                points[side].push((p.valid && p.inside).then_some([
                    p.point.x.0,
                    p.point.y.0,
                    p.depth,
                ]));
            }
        }
        let (Value::Float(duration), Value::Bool(valid)) =
            (instance.get("duration")?, instance.get("valid")?)
        else {
            return Err(failure("Invalid retarget preview state"));
        };
        reply.joint_frame = Some(JointFrame {
            duration,
            valid,
            points,
        });
        Ok((reply, png))
    }
}
