//! Bridge the project-authored .xr interface to the same game session as
//! Studio's play controls. All operations execute on the window thread.
use super::{Editor, PluginEvent, Studio, invalid};
use crate::interface::HudAction;
use std::{cell::RefCell, io, rc::Rc, time::Duration};

impl Editor {
    pub(super) fn refresh_interface(&mut self, ui: &mut Studio) -> io::Result<bool> {
        let Some(root) = &self.levels.directory else {
            return Ok(false);
        };
        if self.peer.is_some()
            || self.gameplay.transitioning()
            || self.levels.saves.is_some()
            || !self.levels.interface.changed(root)?
        {
            return Ok(false);
        }
        let candidate = crate::interface::ProjectInterface::load(
            root,
            &self.levels.catalog,
            self.inspector.profile(),
        )?;
        if self.session.is_some() && candidate.settings() != self.levels.interface.settings() {
            return Err(invalid("Stop Play to apply changes to play.json"));
        }
        // Keep both the loaded program and the mounted component until the
        // new instance has consumed the current world and passed validation.
        let fresh = self.gameplay.new_mount();
        let previous = std::mem::replace(&mut self.levels.interface, candidate);
        let old = std::mem::replace(&mut self.gameplay, fresh);
        if let Err(error) = self.show_project_hud(ui) {
            self.levels.interface = previous;
            self.gameplay = old;
            return Err(error);
        }
        self.inspector
            .configure_play(&self.levels.catalog, &self.levels.interface);
        Ok(true)
    }
    pub(super) fn display_frame(&mut self, ui: &mut Studio, seconds: f64) {
        if !self.gameplay.transitioning()
            && let Some(game) = &mut self.session
            && self.gameplay.display(game, seconds)
        {
            self.draw(ui, true);
        }
    }
    pub(super) fn bind_gameplay(state: &Rc<RefCell<Self>>, ui: &mut Studio) -> io::Result<()> {
        let editor = Rc::downgrade(state);
        let window = ui.as_weak();
        state.borrow_mut().gameplay.bind(move |event| {
            let (Some(state), Some(mut ui)) = (editor.upgrade(), window.upgrade()) else {
                return;
            };
            let Ok(mut host) = state.try_borrow_mut() else {
                return;
            };
            if host.gameplay.transitioning() || host.session.is_none() {
                return;
            }
            let result = host.game_event(event);
            host.gameplay.notice = result
                .as_ref()
                .err()
                .map(ToString::to_string)
                .unwrap_or_default();
            ui.set_failed(result.is_err());
            ui.set_notice(host.gameplay.notice.clone());
            host.draw(&mut ui, false);
        });
        state.borrow_mut().show_project_hud(ui)
    }
    pub(super) fn show_project_hud(&mut self, ui: &mut Studio) -> io::Result<()> {
        let active = if let Some(session) = &self.session {
            let level = self
                .levels
                .catalog
                .names()
                .get(self.levels.index)
                .map_or("scene", String::as_str);
            self.gameplay.publish(
                &self.levels.interface,
                ui.dynamic_container("game-hud-slot"),
                session,
                level,
                [720., 480.],
                &ui.get_ui_language(),
            )?
        } else {
            self.gameplay.stop();
            self.levels.suspended.clear();
            false
        };
        ui.set_project_hud(active);
        ui.set_changing_scene(self.gameplay.transitioning());
        ui.set_transition_alpha(self.gameplay.transition.opacity());
        Ok(())
    }
    fn game_event(&mut self, event: HudAction) -> io::Result<()> {
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| invalid("Play the game first"))?;
        match event {
            HudAction::Navigate(path) => {
                self.gameplay
                    .navigate(session, &self.levels.catalog, self.levels.index, path)?;
            }
            HudAction::Pause(on) => session.pause(on),
            HudAction::Save => {
                self.handle("save-game", [0.; 2], [0.; 2])?;
            }
            HudAction::Load => {
                let paused = session.runtime.app.paused();
                self.handle("restore-game", [0.; 2], [0.; 2])?;
                if let Some(next) = self.session.as_mut() {
                    next.pause(paused);
                }
            }
            event => session.hud_input(event)?,
        }
        Ok(())
    }
    pub(super) fn advance_travel(&mut self, ui: &mut Studio) {
        if !self.gameplay.transitioning() {
            return;
        }
        // All Studio maps are resident in the document set. switch_level
        // validates and constructs the world before swapping the document.
        let staged = self
            .gameplay
            .transition
            .advance(Duration::from_millis(16), true);
        let Some((index, _)) = staged else {
            ui.set_transition_alpha(self.gameplay.transition.opacity());
            if !self.gameplay.transitioning() {
                self.draw(ui, true);
            }
            return;
        };
        let result = (|| -> io::Result<()> {
            self.switch_level(index)?;
            self.gameplay.transition.commit()?;
            self.plugin_event(PluginEvent::SceneChanged);
            self.sync_documents(ui, "scene-change")?;
            self.set_terrain(ui)?;
            self.refresh_pins(ui);
            Ok(())
        })();
        if let Err(error) = result {
            self.gameplay.transition.cancel();
            self.gameplay.notice = error.to_string();
            ui.set_notice(error.to_string());
            ui.set_failed(true);
        }
        self.draw(ui, false);
    }
}

/// Keep writable progress outside an installed (possibly signed) bundle.
/// Embedders may provide an explicit per-game directory for multiple profiles.
pub fn open_installed_project(
    directory: &std::path::Path,
    profile: crate::GameProfile,
    saves: Option<&std::path::Path>,
) -> io::Result<(Studio, super::SceneScope)> {
    use std::fs;
    let mut editor = Editor::project_levels(directory, profile, true)?;
    let root = directory.canonicalize()?;
    let folder = if let Some(path) = saves {
        path.to_owned()
    } else {
        let id = editor
            .levels
            .interface
            .settings()
            .and_then(|s| s.save_id.clone())
            .unwrap_or_else(|| {
                let code = root
                    .to_string_lossy()
                    .bytes()
                    .fold(0xcbf29ce484222325u64, |n, b| {
                        (n ^ u64::from(b)).wrapping_mul(0x100000001b3)
                    });
                format!("installation-{code:016x}")
            });
        let env = |name: &str| {
            std::env::var_os(name)
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        #[cfg(target_os = "macos")]
        let home = env("HOME").map(|p| p.join("Library/Application Support"));
        #[cfg(target_os = "windows")]
        let home = env("LOCALAPPDATA");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let home = env("XDG_DATA_HOME").or_else(|| env("HOME").map(|p| p.join(".local/share")));
        home.ok_or_else(|| invalid("No player data directory available"))?
            .join("XRack/Games")
            .join(format!("game-{id}"))
    };
    if folder.starts_with(&root) {
        return Err(invalid("Choose a save folder outside the installation"));
    }
    fs::create_dir_all(&folder)?;
    if !folder.symlink_metadata()?.is_dir() || folder.canonicalize()?.starts_with(&root) {
        return Err(invalid(
            "Choose a private save folder outside the installation",
        ));
    }
    let active = crate::player::last_scene(&editor.levels.catalog, &folder)?;
    editor.switch_level(active)?;
    editor.levels.saves = Some(folder);
    let slot = editor.progress_path();
    if slot.try_exists()? {
        if !slot.symlink_metadata()?.is_file() {
            return Err(invalid("Expected a regular save file"));
        }
        editor.handle("restore-game", [0.; 2], [0.; 2])?;
        if let Some(active) = &mut editor.session {
            active.pause(false);
        }
        editor.preview = !crate::board::flat(editor.doc.current());
    }
    let (mut ui, scope) = super::mount(editor, true)?;
    ui.set_player(true);
    Ok((ui, scope))
}
impl Editor {
    pub(super) fn progress_path(&self) -> std::path::PathBuf {
        self.levels.saves.as_ref().map_or_else(
            || self.file.path().with_extension("xrsave"),
            |dir| dir.join(format!("{}.xrsave", self.level_name())),
        )
    }
}
