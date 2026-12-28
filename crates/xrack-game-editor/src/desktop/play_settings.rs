//! Draft authoring for the project-level gameplay document. Nothing in this
//! panel mutates the active ECS or writes individual fields to play.json.
use super::{Editor, invalid, project::ManifestLock};
use crate::{
    interface::{ProjectInterface, SETTINGS},
    studio_ui::PlaySetup,
};
use std::{
    io::{self, Write},
    path::Path,
};
use xrack_game::{
    campaign::{GameSettings, Seat, Split},
    map::WorldMap,
};

const LAYOUTS: [Split; 4] = [
    Split::Shared,
    Split::Auto,
    Split::Horizontal,
    Split::Vertical,
];

pub(super) struct Draft {
    before: GameSettings,
    data: GameSettings,
    original: Option<Vec<u8>>,
    level: usize,
    seat: usize,
    candidate: usize,
}
impl Draft {
    pub(super) fn dirty(&self) -> bool {
        self.before != self.data
    }
    fn actor(&self, scene: &str) -> Option<u32> {
        self.data.players.get(self.seat)?.actors.get(scene).copied()
    }
    fn choices(&self, map: &WorldMap, scene: &str) -> Vec<u32> {
        map.objects
            .iter()
            .filter(|obj| {
                map.scene
                    .components(obj.id)
                    .is_some_and(|items| items.contains_key("InputActions"))
                    || self.owns(scene, obj.id)
            })
            .map(|obj| obj.id)
            .collect()
    }
    fn owns(&self, scene: &str, id: u32) -> bool {
        self.data
            .players
            .iter()
            .any(|seat| seat.actors.get(scene) == Some(&id))
    }
    fn hud(&self) -> &str {
        self.before.hud.as_deref().unwrap_or("ui/hud.xr")
    }
    fn pick(&mut self, editor: &Editor) {
        self.seat = self.seat.min(self.data.players.len().saturating_sub(1));
        let Some((scene, map)) = editor.setup_level(self.level) else {
            return;
        };
        let actors = self.choices(map, scene);
        self.candidate = actors
            .iter()
            .position(|&id| !self.owns(scene, id))
            .unwrap_or(0);
    }
    fn edit(&mut self, editor: &Editor, key: &str, n: i64) -> io::Result<()> {
        let (scene, map) = editor
            .setup_level(self.level)
            .ok_or_else(|| invalid("Choose a scene"))?;
        let cycle =
            |i: usize, len: usize| (i as i64 + n.signum()).rem_euclid(len.max(1) as i64) as usize;
        match key {
            "layout" => {
                self.data.views = *LAYOUTS
                    .get(n as usize)
                    .ok_or_else(|| invalid("Invalid split layout"))?
            }
            "fade" => {
                self.data.fade_ms =
                    (i64::from(self.data.fade_ms) + 50 * n.signum()).clamp(0, 10000) as u32
            }
            "hud" => self.data.hud = self.data.hud.is_none().then(|| self.hud().to_owned()),
            "scene" => {
                self.level = cycle(self.level, editor.levels.catalog.names().len());
                self.pick(editor);
            }
            "seat" => {
                self.seat = cycle(self.seat, self.data.players.len());
                self.pick(editor);
            }
            "cycle" => self.candidate = cycle(self.candidate, self.choices(map, scene).len()),
            "add" | "assign" => {
                let id = *self
                    .choices(map, scene)
                    .get(self.candidate)
                    .ok_or_else(|| invalid("Choose an actor with InputActions"))?;
                if self.owns(scene, id) {
                    return Err(invalid("This actor already has a local player"));
                }
                if key == "add" {
                    if self.data.players.len() >= 4 {
                        return Err(invalid("Four local players are already in use"));
                    }
                    let fresh = (1..=4)
                        .map(|i| format!("player-{i}"))
                        .find(|name| !self.data.players.iter().any(|p| &p.id == name))
                        .ok_or_else(|| invalid("No free player name"))?;
                    self.seat = self.data.players.len();
                    self.data.players.push(Seat {
                        id: fresh,
                        gamepad: true,
                        keyboard: !self.data.players.iter().any(|p| p.keyboard),
                        touch: !self.data.players.iter().any(|p| p.touch),
                        ..Default::default()
                    });
                }
                let seat = self
                    .data
                    .players
                    .get_mut(self.seat)
                    .ok_or_else(|| invalid("Choose a player"))?;
                seat.actors.insert(scene.to_owned(), id);
                self.pick(editor);
            }
            "clear" => {
                let seat = self
                    .data
                    .players
                    .get_mut(self.seat)
                    .ok_or_else(|| invalid("Choose a player"))?;
                if seat.actors.remove(scene).is_none() {
                    return Err(invalid("No assignment in this scene"));
                }
                if seat.actors.is_empty() {
                    self.data.players.remove(self.seat);
                }
                self.pick(editor);
            }
            "keyboard" | "touch" | "gamepad" => {
                if self.seat >= self.data.players.len() {
                    return Err(invalid("Choose a player"));
                }
                for (slot, seat) in self.data.players.iter_mut().enumerate() {
                    match key {
                        "keyboard" => seat.keyboard = slot == self.seat && !seat.keyboard,
                        "touch" => seat.touch = slot == self.seat && !seat.touch,
                        _ if slot == self.seat => seat.gamepad = !seat.gamepad,
                        _ => {}
                    }
                }
            }
            _ => return Err(invalid("Unknown play settings action")),
        }
        Ok(())
    }
    fn publish(&self, editor: &mut Editor, root: &Path) -> io::Result<()> {
        if !self.dirty() {
            return Ok(());
        }
        let path = root.join(SETTINGS);
        let mut bytes = serde_json::to_vec_pretty(&self.data)?;
        bytes.push(b'\n');
        let mut profile = editor.inspector.profile().clone();
        let candidate = ProjectInterface::prepare(
            root.to_owned(),
            &editor.levels.catalog,
            &profile,
            bytes.clone(),
        )?;
        profile.configure_play(&editor.levels.catalog, &candidate);
        // Validate with the same native module registry, actor bindings and
        // component policies as Play. A menu can intentionally have no actor.
        for (i, (_, map)) in editor.documents().enumerate() {
            let name = &editor.levels.catalog.names()[i];
            profile
                .start_level(name, map, Default::default())
                .map_err(|e| io::Error::other(format!("Cannot start {name}: {e}")))?;
        }
        if editor.pending_changes() != 0 && self.data.players != self.before.players {
            // An unrelated unsaved edit is fine. Never publish an assignment
            // that will fail when opening the most recently saved scenes.
            let saved = Editor::project_snapshots(root, profile.without_project(), false)?;
            self.data.validate(&saved.levels.catalog)?;
            for (i, (_, map)) in saved.documents().enumerate() {
                let name = &saved.levels.catalog.names()[i];
                profile
                    .start_level(name, map, Default::default())
                    .map_err(|_| {
                        invalid("Save the affected scenes before assigning these players")
                    })?;
            }
        }
        let mut pending = tempfile::NamedTempFile::new_in(root)?;
        pending.write_all(&bytes)?;
        pending.as_file().sync_all()?;
        if let Some(original) = self.original.as_deref() {
            let _lock = ManifestLock::acquire(&path, original)?;
            crate::game_content::replace_locked_manifest(pending, &path)?;
        } else {
            pending.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        editor.levels.interface = candidate;
        editor
            .inspector
            .configure_play(&editor.levels.catalog, &editor.levels.interface);
        Ok(())
    }
}

impl Editor {
    fn setup_level(&self, level: usize) -> Option<(&str, &WorldMap)> {
        let name = self.levels.catalog.names().get(level)?.as_str();
        let map = if level == self.levels.index {
            self.doc.current()
        } else {
            self.levels.parked.get(&level)?.doc.current()
        };
        Some((name, map))
    }
    fn setup_root(&self) -> Option<&Path> {
        if self.session.is_some()
            || self.peer.is_some()
            || self.levels.saves.is_some()
            || self.panels.mode != 1
        {
            return None;
        }
        self.levels.directory.as_deref()
    }
    pub(super) fn play_setup(&self) -> PlaySetup {
        let Some(folder) = self.setup_root() else {
            return Default::default();
        };
        let Some(draft) = &self.panels.setup else {
            return PlaySetup {
                available: true,
                ..Default::default()
            };
        };
        let Some((scene, map)) = self.setup_level(draft.level) else {
            return Default::default();
        };
        let seat = draft.data.players.get(draft.seat);
        let actors = draft.choices(map, scene);
        let next = actors.get(draft.candidate).copied();
        let current = draft.actor(scene);
        let free = next.is_some_and(|id| !draft.owns(scene, id));
        let label = |id: Option<u32>| {
            id.map_or_else(String::new, |id| {
                let name = map
                    .label(id)
                    .or_else(|| {
                        map.objects
                            .iter()
                            .find(|p| p.id == id)
                            .map(|p| p.kind.as_str())
                    })
                    .unwrap_or_default();
                format!("#{id}  {}", name.chars().take(20).collect::<String>())
            })
        };
        PlaySetup {
            available: true,
            opened: true,
            dirty: draft.dirty(),
            scene: scene.into(),
            layout: LAYOUTS
                .iter()
                .position(|x| *x == draft.data.views)
                .unwrap_or_default() as i64,
            fade: draft.data.fade_ms.into(),
            hud: draft.hud().to_owned(),
            can_hud: draft.data.hud.is_some() || folder.join(draft.hud()).is_file(),
            custom: draft.data.hud.is_some(),
            seats: draft.data.players.len() as i64,
            player_id: seat.map_or_else(String::new, |p| p.id.clone()),
            actor: label(current),
            candidate: label(next),
            candidates: actors.len() as i64,
            can_assign: seat.is_some() && free,
            can_add: free && draft.data.players.len() < 4,
            last_binding: seat.is_some_and(|p| p.actors.len() == 1 && current.is_some()),
            keyboard: seat.is_some_and(|p| p.keyboard),
            touch: seat.is_some_and(|p| p.touch),
            gamepad: seat.is_some_and(|p| p.gamepad),
        }
    }
    pub(super) fn play_config_action(&mut self, action: &str, n: f64) -> io::Result<&'static str> {
        let folder = self
            .setup_root()
            .ok_or_else(|| invalid("Open a local project and stop Play to edit settings"))?
            .to_owned();
        let key = action
            .strip_prefix("play-config-")
            .ok_or_else(|| invalid("Unknown play settings action"))?;
        if key == "open" {
            if self.panels.setup.is_some() {
                return Err(invalid("Play settings are already open"));
            }
            let ui = &self.levels.interface;
            let before = ui.settings().map(|c| (**c).clone()).unwrap_or_default();
            let original = ui
                .documents()
                .find(|(name, _)| *name == SETTINGS)
                .map(|(_, bytes)| bytes.to_vec());
            let mut draft = Draft {
                data: before.clone(),
                before,
                original,
                seat: 0,
                level: self.levels.index,
                candidate: 0,
            };
            draft.pick(self);
            self.panels.setup = Some(draft);
        } else if key == "cancel" {
            self.panels.setup = None;
        } else {
            let mut draft = self
                .panels
                .setup
                .take()
                .ok_or_else(|| invalid("Open play settings first"))?;
            let result = if key == "apply" {
                draft.publish(self, &folder)
            } else {
                draft.edit(self, key, n as i64)
            };
            if key != "apply" || result.is_err() {
                self.panels.setup = Some(draft);
            }
            result?;
        }
        Ok("")
    }
}
