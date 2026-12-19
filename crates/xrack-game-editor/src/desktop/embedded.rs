//! Trusted project adapters render inside the editor. Their simulations own
//! separate worlds. Only explicit commands can publish an authored change.
use super::{Editor, Studio, WorldMap, invalid};
use std::io;

pub enum ViewportEdit {
    Display,
    Select(u32),
    Commit {
        map: Box<WorldMap>,
        select: Option<u32>,
        label: &'static str,
    },
}

pub trait GameViewport {
    /// A document revision, selection, or project change. Do not advance time.
    fn sync(&mut self, ui: &mut Studio, map: &WorldMap, selected: Option<u32>) -> io::Result<()>;
    fn command(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        action: &str,
        args: [f64; 4],
    ) -> io::Result<ViewportEdit>;
}

impl Editor {
    pub(super) fn sync_viewport(&mut self, ui: &mut Studio) {
        let Some(view) = self.playtest.as_mut().and_then(|h| h.viewport.as_mut()) else {
            return;
        };
        ui.set_game_host(true);
        if let Err(e) = view.sync(ui, self.doc.current(), self.selected) {
            ui.set_game_problem(e.to_string());
        }
    }

    pub(super) fn viewport_input(
        &mut self,
        ui: &mut Studio,
        action: &str,
        args: [f64; 4],
        pending: bool,
    ) -> bool {
        let Some(host) = &self.playtest else {
            return false;
        };
        let active = ui.get_game_mode() > 0;
        let detached = action == "pie-external" || action == "play" && host.viewport.is_none();
        if !detached && action != "play" && !action.starts_with("pie-") {
            // The embedded world owns the keyboard and pointer while playing.
            // Keep the document available for inspection without authoring through it.
            return active
                && !matches!(
                    action,
                    "checkpoint" | "select" | "watch-tick" | "world-poll" | "import-poll"
                );
        }
        let result = (|| {
            if pending && (detached || matches!(action, "play" | "pie-sim" | "pie-pair")) {
                return Err(invalid("Apply or revert the .xr draft before playing"));
            }
            if detached || matches!(action, "play" | "pie-sim" | "pie-reset" | "pie-pair") {
                self.validate_playtest()?;
            }
            if detached {
                (self
                    .playtest
                    .as_ref()
                    .ok_or_else(|| invalid("Missing player"))?
                    .launch)(self.doc.current())?;
                return Ok(());
            }
            if matches!(action, "play" | "pie-sim") && !active && ui.get_panel() != 0 {
                self.handle("close-panel", [0.; 2], [0.; 2])?;
                self.draw(ui, false);
            }
            let cursor = self.doc.cursor();
            let view = self
                .playtest
                .as_mut()
                .and_then(|h| h.viewport.as_mut())
                .ok_or_else(|| invalid("Missing game viewport"))?;
            let edit = view.command(ui, self.doc.current(), self.selected, action, args)?;
            match edit {
                ViewportEdit::Display => return Ok(()),
                ViewportEdit::Select(id) => {
                    self.handle("select", [f64::from(id), 0.], [0.; 2])?;
                }
                ViewportEdit::Commit { map, select, label } => {
                    self.inspector.validate(&map)?;
                    self.validate_plugins(&map)?;
                    self.doc.edit(|draft| {
                        *draft = *map;
                        Ok::<(), io::Error>(())
                    })?;
                    self.doc.label_last_edit(cursor, label);
                    if let Some(id) = select {
                        self.handle("select", [f64::from(id), 0.], [0.; 2])?;
                    }
                    self.sync_documents(ui, "viewport")?;
                    self.set_terrain(ui)?;
                }
            }
            self.draw(ui, false);
            Ok::<_, io::Error>(())
        })();
        if let Err(e) = result {
            ui.set_failed(true);
            ui.set_notice(e.to_string());
        } else if !matches!(action, "pie-tick" | "pie-present" | "pie-locale") {
            ui.set_failed(false);
            ui.set_notice(String::new());
        }
        true
    }
}
