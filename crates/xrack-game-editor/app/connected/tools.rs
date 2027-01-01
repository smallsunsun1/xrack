//! The normal Studio authoring surface runs against a disposable project.
//! An acknowledged revision pins its self-contained assets through undo/redo.
use super::{ConnectedPlayer, Pending, Request, Workspace, invalid};
use std::{
    io,
    path::{Path, PathBuf},
    rc::Rc,
};
use xrack_game_editor as studio;
use xrack_runtime::{ComponentExt, DynamicChildren, SceneScope};

#[derive(Clone)]
pub(super) struct Bundle {
    pub path: PathBuf,
    _directory: Option<Rc<tempfile::TempDir>>,
}
impl PartialEq for Bundle {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}
impl Bundle {
    pub fn existing(path: PathBuf) -> Self {
        Self {
            path,
            _directory: None,
        }
    }
    fn temporary() -> io::Result<Self> {
        let dir = Rc::new(tempfile::Builder::new().prefix("xrack-tools-").tempdir()?);
        Ok(Self {
            path: dir.path().join("project"),
            _directory: Some(dir),
        })
    }
}
pub(super) struct Draft {
    inputs: studio::StudioInputs,
    pub marks: Vec<u8>,
    pub bytes: Vec<u8>,
    pub bundle: Bundle,
    pub selected: Option<u32>,
    pub actors: Vec<(u32, String)>,
}
pub(super) struct Desk {
    slot: Rc<DynamicChildren>,
    handle: Option<i64>,
    editor: studio::Studio,
    session: studio::LinkedStudio,
    _scope: SceneScope,
    _work: Bundle,
}
impl Drop for Desk {
    fn drop(&mut self) {
        self.detach();
    }
}
impl Desk {
    pub fn open(
        ui: &mut ConnectedPlayer,
        bytes: &[u8],
        base: Option<&Path>,
        sources: Option<&Path>,
        selected: Option<u32>,
        mirrored: bool,
    ) -> io::Result<Self> {
        let work = Bundle::temporary()?;
        let slot = ui
            .dynamic_container("workbench-slot")
            .ok_or_else(|| invalid("Missing Studio workbench slot"))?;
        let (mut child, scope, session) =
            studio::LinkedStudio::open(bytes, base, &work.path, selected, ui.get_palette_items())?;
        session.bind_sources(&mut child, sources, sources != base)?;
        child.set_mirror_layout(mirrored);
        let locale = xrack_runtime::LocaleContext::default();
        locale
            .set_locale(&ui.get_language())
            .map_err(io::Error::other)?;
        child.set_locale_context(locale);
        // Publish the nested Studio viewport before resolving child layouts.
        child.publish_window_geometry(xrack_runtime::WindowGeometry {
            size: [1200., 740.],
            ..Default::default()
        });
        Ok(Self {
            slot,
            editor: child,
            handle: None,
            session,
            _scope: scope,
            _work: work,
        })
    }
    pub fn child(&self) -> io::Result<studio::Studio> {
        self.editor
            .as_weak()
            .upgrade()
            .ok_or_else(|| invalid("Released workbench"))
    }
    // A hidden dynamic child still participates in scene preparation.
    // Retain the live draft, history and callbacks outside the scene tree.
    fn detach(&mut self) {
        if let Some(id) = self.handle.take() {
            self.slot.remove(id);
        }
    }
    fn mount(&mut self) -> io::Result<()> {
        if self.handle.is_none() {
            let child = self.child()?;
            let weak = child.as_weak();
            self.handle = Some(self.slot.mount(child, weak));
        }
        Ok(())
    }
    pub(super) fn stage(
        &self,
        compile_buffer: bool,
        previous: Option<&Draft>,
    ) -> io::Result<Draft> {
        let mut child = self.child()?;
        if compile_buffer
            && child.get_panel() == 10
            && child.get_xr_source() != child.get_xr_buffer()
        {
            child.invoke_action("xr-apply".into());
            if child.get_failed() {
                return Err(invalid(child.get_notice()));
            }
        }
        self.session.refresh_sources(&mut child)?;
        let inputs = self.session.inputs()?;
        let (bundle, bytes, selected, marks) =
            if let Some(previous) = previous.filter(|p| p.inputs == inputs) {
                let next = self.session.live_scene(&child)?;
                (
                    previous.bundle.clone(),
                    next.scene,
                    next.selected,
                    next.marks,
                )
            } else {
                let bundle = Bundle::temporary()?;
                let (bytes, selected) = self.session.snapshot(&child, &bundle.path)?;
                let file = bundle.path.join("debug.json");
                let marks = if file.is_file() {
                    std::fs::read(file)?
                } else {
                    Vec::new()
                };
                (bundle, bytes, selected, marks)
            };
        if bytes.len() > xrack_game_editor::ipc::MAX_SCENE {
            return Err(invalid("Workspace exceeds the negotiated scene size"));
        }
        let map = xrack_game::map::WorldMap::from_tiled(&bytes)?;
        let actors = map
            .objects
            .iter()
            .map(|p| {
                (
                    p.id,
                    format!("{}   ·   #{}", map.label(p.id).unwrap_or(&p.kind), p.id),
                )
            })
            .collect();
        Ok(Draft {
            inputs,
            marks,
            actors,
            bytes,
            bundle,
            selected,
        })
    }
}
impl Workspace {
    pub(super) fn hide_tools(&mut self, ui: &mut ConnectedPlayer) {
        if let Some(desk) = &mut self.desk {
            desk.detach();
        }
        ui.set_tools_open(false);
    }
    pub(super) fn show_tools(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        self.desk
            .as_mut()
            .ok_or_else(|| invalid("Missing workbench"))?
            .mount()?;
        ui.set_tools_open(true);
        Ok(())
    }
    pub(super) fn tools_command(&mut self, ui: &mut ConnectedPlayer, cmd: &str) -> io::Result<()> {
        if !self.panel_ready() || !ui.get_tools_enabled() || !ui.get_writable() {
            return Ok(());
        }
        match cmd {
            "workbench" if self.desk.is_none() => {
                ui.set_paused(true);
                self.single = 0;
                self.events.clear();
                self.commands.push_back(Request::Checkout {
                    world: self.outliner.world,
                    copy: false,
                });
            }
            "discard-tools" if ui.get_trial() => {
                self.hide_tools(ui);
                ui.set_failed(false);
                ui.set_notice(String::new());
                self.refresh = true;
            }
            "discard-tools" if !ui.get_confirm_discard() => ui.set_confirm_discard(true),
            "discard-tools" => self.close_tools(ui),
            "run-trial" if !ui.get_tools_enabled() || ui.get_trial() => {}
            "publish-tools" | "run-trial" => {
                ui.set_confirm_discard(false);
                let desk = self
                    .desk
                    .as_ref()
                    .ok_or_else(|| invalid("Open a workspace first"))?;
                let previous = self.trial_draft.as_ref();
                match desk.stage(cmd == "run-trial" || ui.get_trial(), previous) {
                    Ok(draft) => {
                        if previous.is_some_and(|prev| {
                            prev.bundle == draft.bundle
                                && prev.bytes == draft.bytes
                                && prev.marks == draft.marks
                        }) {
                            self.hide_tools(ui);
                            ui.set_failed(false);
                            ui.set_notice(String::new());
                            self.refresh = true;
                            return Ok(());
                        }
                        let mut body = draft.bytes.clone();
                        let mut path = Some(draft.bundle.path.as_path());
                        let request = if cmd == "run-trial" {
                            Request::Trial {
                                world: self.outliner.world,
                            }
                        } else if let Some(world) = self.trial_world {
                            let controls = self
                                .report
                                .as_ref()
                                .and_then(|r| r.controls.as_ref())
                                .ok_or_else(|| invalid("Missing live trial controls"))?;
                            let old = self
                                .trial_draft
                                .as_ref()
                                .ok_or_else(|| invalid("Missing trial source"))?;
                            let reuse = old.bundle == draft.bundle
                                || xrack_game_editor::ipc::pack::same_inputs(
                                    &old.bundle.path,
                                    &draft.bundle.path,
                                )
                                .unwrap_or(false);
                            if reuse {
                                body.extend_from_slice(&draft.marks);
                                path = None;
                            }
                            Request::Reconfigure {
                                world,
                                revision: controls.revision,
                                reuse,
                                scene_len: draft.bytes.len() as u32,
                            }
                        } else {
                            Request::Publish {
                                world: self.outliner.world,
                            }
                        };
                        let client = self
                            .client
                            .as_mut()
                            .ok_or_else(|| invalid("Disconnected game"))?;
                        client.transfer(request.clone(), body, path)?;
                        self.staged = Some(draft);
                        self.pending = Some(Pending::Command(request));
                        ui.set_applying(true);
                        ui.set_notice(String::new());
                        ui.set_failed(false);
                    }
                    Err(e) => {
                        ui.set_failed(true);
                        ui.set_notice(e.to_string());
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn close_tools(&mut self, ui: &mut ConnectedPlayer) {
        self.refresh = true;
        self.desk = None;
        self.staged = None;
        self.hide_tools(ui);
        ui.set_applying(false);
        ui.set_confirm_discard(false);
        ui.set_failed(false);
        ui.set_notice(String::new());
    }
}

impl Workspace {
    pub(super) fn accept_trial(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        let draft = self
            .staged
            .take()
            .ok_or_else(|| invalid("Missing trial draft"))?;
        ui.set_trial_actors(
            draft
                .actors
                .iter()
                .map(|(_, label)| label.clone())
                .collect(),
        );
        self.trial_draft = Some(draft);
        Ok(())
    }
    pub(super) fn publish_controls(
        &self,
        ui: &mut ConnectedPlayer,
        r: &xrack_game_editor::ipc::objects::SimulationReport,
    ) -> io::Result<()> {
        let c = r
            .controls
            .as_ref()
            .ok_or_else(|| invalid("Missing live trial controls"))?;
        if c.moments.len() > 48 || c.moments.windows(2).any(|w| w[0].id >= w[1].id) {
            return Err(invalid("Invalid snapshot history"));
        }
        let cursor = c
            .cursor
            .and_then(|id| c.moments.iter().position(|m| m.id == id));
        if c.cursor.is_some() && cursor.is_none() {
            return Err(invalid("Unknown history cursor"));
        }
        let labels: Vec<_> = c
            .moments
            .iter()
            .map(|m| format!("#{}   ·   {} / {}", m.id, m.tick, m.simulation_tick))
            .collect();
        if ui.get_moments() != labels {
            ui.set_moments(labels);
        }
        ui.set_moment_index(cursor.map_or(-1, |i| i as i64));
        ui.set_recording(c.recording);
        ui.set_has_earlier(cursor.unwrap_or(c.moments.len()) > 0);
        ui.set_has_later(cursor.is_some_and(|i| i + 1 < c.moments.len()));
        let Some(draft) = self.trial_draft.as_ref() else {
            return Err(invalid("Missing trial draft"));
        };
        let id = c
            .selected
            .or_else(|| r.sample.as_ref().map(|p| p.id))
            .or(draft.selected);
        ui.set_trial_index(
            draft
                .actors
                .iter()
                .position(|(key, _)| Some(*key) == id)
                .map_or(-1, |i| i as i64),
        );
        ui.set_can_keep_pose(
            r.sample
                .as_ref()
                .is_some_and(|p| Some(p.id) == id && (p.yaw.is_some() || p.scale.is_some())),
        );
        Ok(())
    }
    pub(super) fn trial_control(
        &mut self,
        ui: &mut ConnectedPlayer,
        cmd: &str,
        item: Option<&str>,
    ) {
        use xrack_game_editor::ipc::objects::Control;
        let (Some(world), Some(c), Some(draft)) = (
            self.trial_world,
            self.report.as_ref().and_then(|r| r.controls.as_ref()),
            self.trial_draft.as_ref(),
        ) else {
            return;
        };
        let index = ui.get_moment_index();
        let id = draft.actors.get(ui.get_trial_index() as usize).map(|p| p.0);
        let action = match cmd {
            "trial-record" => Control::Record {
                enabled: !c.recording,
            },
            "trial-snapshot" => Control::Snapshot,
            "trial-actor" => {
                let Some((id, _)) = draft
                    .actors
                    .iter()
                    .find(|(_, label)| Some(label.as_str()) == item)
                else {
                    return;
                };
                Control::Observe { id: *id }
            }
            "keep-at" | "keep-look" if ui.get_paused() => {
                let Some(id) = id else { return };
                if cmd == "keep-at" {
                    Control::KeepPosition { id }
                } else {
                    Control::KeepAppearance { id }
                }
            }
            "moment" | "earlier" | "later" => {
                let i = match cmd {
                    "moment" => ui
                        .get_moments()
                        .iter()
                        .position(|name| Some(name.as_str()) == item),
                    "earlier" if index < 0 => c.moments.len().checked_sub(1),
                    "earlier" => usize::try_from(index - 1).ok(),
                    _ => usize::try_from(index + 1).ok(),
                };
                let Some(m) = i.and_then(|i| c.moments.get(i)) else {
                    return;
                };
                ui.set_paused(true);
                self.single = 0;
                self.events.clear();
                Control::Seek { point: m.id }
            }
            _ => return,
        };
        self.commands.push_back(Request::Control {
            world,
            revision: c.revision,
            action,
        });
    }
    pub(super) fn keep_trial(
        &self,
        value: xrack_game_editor::ipc::objects::Captured,
    ) -> io::Result<()> {
        use xrack_game_editor::ipc::objects::Captured;
        let desk = self
            .desk
            .as_ref()
            .ok_or_else(|| invalid("Missing workbench"))?;
        let draft = self
            .trial_draft
            .as_ref()
            .ok_or_else(|| invalid("Missing trial source"))?;
        let mut child = desk.child()?;
        match value {
            Captured::Position { id, at } => {
                desk.session
                    .keep(&mut child, &draft.bytes, id, Some(at), None)
            }
            Captured::Appearance { id, angles, scale } => {
                desk.session
                    .keep(&mut child, &draft.bytes, id, None, Some((angles, scale)))
            }
        }
    }
}
