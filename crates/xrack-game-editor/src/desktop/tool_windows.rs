//! Per-document transaction navigation and transform tools. Window state
//! lives in Studio, while edits always target the active editor document.
use super::{Editor, Studio, WorldMap, invalid, lift_subtrees, play};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Gizmo {
    pub local: bool,
    grid: u8,
    turn: u8,
    scale: u8,
    pub fine: bool,
    #[serde(skip)]
    pub snap: bool,
}
impl Default for Gizmo {
    fn default() -> Self {
        Self {
            local: false,
            grid: 0,
            turn: 2,
            scale: 1,
            fine: false,
            snap: false,
        }
    }
}
impl Gizmo {
    const GRID: [u32; 7] = [0, 1, 2, 4, 8, 16, 32];
    const ANGLES: [i32; 6] = [1, 5, 15, 30, 45, 90];
    const SCALES: [i32; 5] = [1, 5, 10, 25, 50];
    pub fn step(self, tile: u32) -> u32 {
        Self::GRID
            .get(self.grid as usize)
            .copied()
            .filter(|s| *s > 0)
            .unwrap_or(tile.max(1))
    }
    pub fn angle(self) -> i32 {
        Self::ANGLES.get(self.turn as usize).copied().unwrap_or(15)
    }
    pub fn size(self) -> i32 {
        Self::SCALES.get(self.scale as usize).copied().unwrap_or(5)
    }
    pub fn gain(self) -> f64 {
        if self.fine { 0.2 } else { 1. }
    }
    pub fn direction(self, map: &WorldMap, id: u32, axis: usize) -> [f64; 3] {
        let yaw = if self.local {
            f64::from(play::appearance(map, id).yaw).to_radians()
        } else {
            0.
        };
        let (s, c) = yaw.sin_cos();
        match axis {
            0 => [c, 0., -s],
            1 => [0., 1., 0.],
            _ => [s, 0., c],
        }
    }
}

impl Editor {
    pub(super) fn gizmo(&self) -> Gizmo {
        Gizmo {
            snap: self.work.snap,
            ..self.prefs.gizmo
        }
    }
    pub(super) fn draw_tools(&self, ui: &mut Studio) {
        if self.session.is_some() || self.peer.is_some() || ui.get_player() {
            ui.set_tools_open(false);
            return;
        }
        if !ui.get_tools_open() {
            return;
        }
        self.draw_extensions(ui);
        let prefs = self.gizmo();
        ui.set_local_axes(prefs.local);
        ui.set_fine_drag(prefs.fine);
        ui.set_grid_unit(if prefs.grid == 0 {
            "Map tile".into()
        } else {
            format!("{} px", prefs.step(1))
        });
        ui.set_turn_unit(i64::from(prefs.angle()));
        ui.set_size_unit(i64::from(prefs.size()));
        let map = self.doc.current();
        ui.set_transform_readout(
            self.selected
                .and_then(|id| map.objects.iter().find(|p| p.id == id))
                .map_or_else(
                    || "Select an object in the main view".into(),
                    |p| {
                        let v = play::appearance(map, p.id);
                        format!(
                            "#{}    X {}   Y {}   Z {}     ·     Yaw {}°    Scale {}%",
                            p.id,
                            p.at[0],
                            play::height(map, p.id),
                            p.at[1],
                            v.yaw,
                            v.scale
                        )
                    },
                ),
        );
        let h = &self.doc;
        let cursor = h.cursor();
        let mut future = false;
        let mut rows = Vec::new();
        for (i, entry) in h.points().enumerate() {
            let selected = entry.id == cursor;
            let saved = Some(entry.id) == h.saved_cursor();
            rows.push(crate::studio_ui::Entry {
                slot: i as i64,
                key: entry.id as i64,
                chosen: selected,
                label: format!(
                    "{:02}    {}    {}{}",
                    i,
                    if selected {
                        "●  Current"
                    } else if future {
                        "→  Redo"
                    } else {
                        " ·  Applied"
                    },
                    entry.label,
                    if saved { "     ·    Saved" } else { "" }
                ),
            });
            if selected {
                future = true;
            }
        }
        rows.reverse();
        for (i, r) in rows.iter_mut().enumerate() {
            r.slot = i as i64;
        }
        ui.set_history_summary(format!(
            "{}  ·  {} steps  ·  {}",
            self.levels.catalog.names()[self.levels.index]
                .chars()
                .take(9)
                .collect::<String>(),
            rows.len() - 1,
            if h.dirty() { "Unsaved" } else { "Saved" }
        ));
        ui.set_history_rows(rows);
        ui.set_history_cursor(cursor as i64);
        ui.set_history_saved(
            h.saved_cursor()
                .filter(|&key| h.points().any(|p| p.id == key))
                .map_or(-1, |id| id as i64),
        );
    }
    pub(super) fn tool_window_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        key: i64,
    ) -> io::Result<&'static str> {
        if self.peer.is_some() || self.session.is_some() || self.pending_import.is_some() {
            return Err(invalid("Use tools in local edit mode"));
        }
        if action == "tools-open" {
            ui.set_tools_open(true);
            return Ok("Editor tools");
        }
        if !ui.get_tools_open() {
            return Err(invalid("Tool window closed"));
        }
        if action == "history-jump" || action == "history-group" {
            if ui.get_history_cursor() != self.doc.cursor() as i64
                || self.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer()
            {
                return Err(invalid("Apply the draft or refresh history"));
            }
            self.drag = None;
            self.camera_drag = None;
            if action == "history-group" {
                let name = ui
                    .get_history_group()
                    .trim()
                    .chars()
                    .take(32)
                    .collect::<String>();
                if name.is_empty() || !self.doc.group_since(key as u64, name) {
                    return Err(invalid(
                        "Name the group and select a starting point at least two steps back, within the current save point.",
                    ));
                }
                return Ok("Transactions merged. Undo as a group");
            }
            if !self.doc.seek(key as u64) {
                return Err(invalid("History expired"));
            }
            self.reconcile_selection();
            if self.pending_changes() == 0 {
                self.clear_owned()?;
            }
            return Ok("Transaction located, Further edits create a new branch");
        }
        if action == "gizmo-nudge" {
            let id = self
                .selected
                .ok_or_else(|| invalid("Select an object first"))?;
            let group = self.targets(id);
            let g = self.gizmo();
            if !(1..=3).contains(&key.unsigned_abs()) {
                return Err(invalid("Invalid axis"));
            }
            let axis = key.unsigned_abs() as usize - 1;
            if axis == 1 {
                self.doc.transaction("Adjust height", |m| {
                    lift_subtrees(&self.inspector, m, &group, key.signum() as i32)
                })?;
            } else {
                let m = self.doc.current();
                let d = g.direction(m, id, axis);
                let step = if g.snap {
                    g.step(m.tile_size[axis / 2])
                } else {
                    1
                };
                self.doc.translate(
                    &group,
                    [d[0], d[2]].map(|v| (v * f64::from(step)).round() as i64 * key.signum()),
                )?;
            }
            return Ok("Selection moved");
        }
        let mut next = self.prefs.clone();
        let g = &mut next.gizmo;
        match action {
            "gizmo-local" => g.local = !g.local,
            "gizmo-fine" => g.fine = !g.fine,
            "gizmo-grid" => g.grid = g.grid.wrapping_add(1) % Gizmo::GRID.len() as u8,
            "gizmo-turn" => g.turn = g.turn.wrapping_add(1) % Gizmo::ANGLES.len() as u8,
            "gizmo-scale" => g.scale = g.scale.wrapping_add(1) % Gizmo::SCALES.len() as u8,
            _ => return Err(invalid("Unknown transform option")),
        }
        self.persist(next)?;
        Ok("Transform settings saved")
    }
}
pub(super) fn edit_name(verb: &str) -> &str {
    match verb {
        "canvas" | "gizmo-nudge" => "Transform object",
        "delete" => "Delete object",
        "duplicate" => "Duplicate object",
        "asset" => "Place asset",
        "plugin-run" => "Apply extension command",
        "wb-space-apply" => "Apply animation blend",
        "wb-mi-apply" => "Apply instance",
        "wb-fx-apply" => "Apply particles",
        "graph-prune" => "Clean up material nodes",
        "graph-connect" => "Link nodes",
        "graph-unlink" => "Disconnect",
        "graph-new" => "Add node",
        _ if verb.starts_with("graph-") => "Edit graph",
        _ if verb.starts_with("film-") => "Edit cinematic track",
        _ if verb.starts_with("xr-") => "Edit XRack Blueprint",
        _ if verb.starts_with("wb-") => "Edit workbench asset",
        _ => verb,
    }
}
