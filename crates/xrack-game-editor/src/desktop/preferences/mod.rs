//! Per-workspace editor state, kept out of the portable game project.
//! A second window must never silently replace the first window's changes.
use super::{Editor, Studio, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    io::{Read, Write},
    path::Path,
};
use xrack_game::view::CameraPose;
use xrack_runtime::{ComponentExt, LocaleContext};
mod docks;
mod track;

const LANGUAGE_FILE: &str = "language.txt";

fn language_id(tag: &str) -> io::Result<&str> {
    match tag {
        "en-US" | "zh-CN" => Ok(tag),
        _ => Err(invalid("Unsupported editor language")),
    }
}

fn read_language(dir: &Path) -> io::Result<Option<String>> {
    let f = match fs::File::open(dir.join(LANGUAGE_FILE)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut value = String::new();
    f.take(33).read_to_string(&mut value)?;
    if value.len() > 32 {
        return Err(invalid("Invalid editor language preference"));
    }
    Ok(Some(language_id(value.trim())?.to_owned()))
}

fn save_language(dir: &Path, language: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(temp, "{language}")?;
    temp.persist(dir.join(LANGUAGE_FILE)).map_err(|e| e.error)?;
    Ok(())
}

/// Attach a reactive locale without opening a project or replacing its draft.
/// Embedded editors can omit the directory for a session-only preference.
pub fn configure_language(ui: &mut Studio, directory: Option<&Path>) {
    let locale = LocaleContext::default();
    if let Some(dir) = directory {
        match read_language(dir) {
            Ok(Some(tag)) => {
                if let Err(e) = locale.set_locale(&tag) {
                    ui.set_notice(e);
                }
            }
            Ok(None) => {}
            Err(e) => ui.set_notice(format!("Could not restore the editor language · {e}")),
        }
    }
    ui.set_locale_context(locale.clone());
    if ui.get_game_host() {
        ui.invoke_action("pie-locale".into());
    }
    let weak = ui.as_weak();
    let folder = directory.map(Path::to_owned);
    ui.on_select_language(move |tag| {
        let Some(mut ui) = weak.upgrade() else {
            return;
        };
        let result = language_id(&tag).and_then(|language| {
            locale.set_locale(language).map_err(io::Error::other)?;
            if ui.get_game_host() {
                ui.invoke_action("pie-locale".into());
            }
            if let Some(dir) = &folder {
                save_language(dir, language)?;
            }
            Ok(())
        });
        if let Err(e) = result {
            ui.set_notice(format!("Could not save the editor language · {e}"));
            ui.set_failed(true);
        }
    });
}

const LIMIT: usize = 256 * 1024;
const MAX_LAYOUTS: usize = 12;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layout {
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    monitor: bool,
    inspector: bool,
    float_bounds: Option<[f64; 4]>,
    column_ratios: [f64; 2],
    work_side: i64,
    work_fraction: f64,
    split: String,
    ratio: f64,
    quad: bool,
    hide_outline: bool,
    hide_details: bool,
    shelf: bool,
    tabs: Option<docks::Tabs>,
}
impl Layout {
    fn capture(ui: &Studio, split: &str, ratio: f64, previous: &Layout) -> Self {
        Self {
            name: String::new(),
            monitor: ui.get_detached(),
            inspector: ui.get_details_open(),
            float_bounds: Some([
                ui.get_float_x(),
                ui.get_float_y(),
                ui.get_float_width(),
                ui.get_float_height(),
            ]),
            column_ratios: [ui.get_left_ratio(), ui.get_right_ratio()],
            work_side: ui.get_work_side(),
            work_fraction: ui.get_work_fraction(),
            split: split.into(),
            ratio,
            quad: ui.get_quad(),
            hide_outline: ui.get_hide_outline(),
            hide_details: ui.get_hide_details(),
            shelf: ui.get_shelf(),
            tabs: if ui.get_tabbed() {
                previous.tabs.clone()
            } else {
                None
            },
        }
    }
    fn apply(&self, ui: &mut Studio) {
        let tabs = self.tabs.as_ref().filter(|t| t.valid());
        ui.set_work_side(match self.work_side {
            1 | 2 | 4 | 5 => self.work_side,
            _ => 0,
        });
        ui.set_work_fraction(if (0.30..=0.72).contains(&self.work_fraction) {
            self.work_fraction
        } else {
            0.49
        });
        let [left, right] = self
            .column_ratios
            .map(|v| if (0.3..=0.7).contains(&v) { v } else { 0.5 });
        ui.set_left_ratio(left);
        ui.set_right_ratio(right);
        let [x, y, w, h] = self.float_bounds.unwrap_or([0.48, 0.22, 336., 410.]);
        ui.set_float_x(x.clamp(0., 1.));
        ui.set_float_y(y.clamp(0., 1.));
        ui.set_float_width(w.clamp(232., 760.));
        ui.set_float_height(h.clamp(316., 1400.));
        ui.set_tabbed(tabs.is_some());
        if let Some(t) = tabs {
            t.apply(ui);
        }
        ui.set_quad(self.quad);
        ui.set_shelf(self.shelf);
        ui.set_hide_outline(self.hide_outline);
        ui.set_hide_details(self.hide_details);
        // SplitView publishes measured sizes after layout. Seed the panel
        // bodies from the same persisted pane IDs for the very first frame.
        let sizes =
            xrack_runtime::decode_split_sizes(&["outline", "viewdock", "details"], &self.split);
        let width = |index: usize, min: f32| {
            f64::from(
                sizes
                    .as_ref()
                    .and_then(|s| s.get(index))
                    .copied()
                    .flatten()
                    .unwrap_or(230.)
                    .clamp(min, 480.),
            )
        };
        ui.invoke_seed_panes(width(0, 210.), width(2, 224.));
        ui.set_layout_state(self.split.clone());
        ui.set_stage_ratio(if (0.1..=1.).contains(&self.ratio) {
            self.ratio
        } else {
            0.
        });
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Preferences {
    layout: Layout,
    pub(super) gizmo: super::tool_windows::Gizmo,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) blueprints: BTreeMap<String, super::logic::SceneMarks>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) function_versions: BTreeMap<String, Vec<xrack_ecs::Fields>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) material_functions: BTreeMap<String, xrack_ecs::Fields>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) plugin_presets: super::plugins::Presets,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) packages: BTreeMap<String, super::plugins::packages::Installed>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) regions: BTreeMap<String, Vec<super::world::Bookmark>>,
    layouts: Vec<Option<Layout>>,
    #[serde(skip)]
    prior: Option<Layout>,
    cameras: BTreeMap<String, [Option<CameraPose>; 4]>,
    pub(super) stars: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) favorite_fields: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) asset_pins: Vec<crate::desktop::workbench::Pin>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) tools: Vec<(u8, u8)>,
    tracks: BTreeMap<String, track::Track>,
    #[serde(skip)]
    original: Option<Vec<u8>>,
}
impl Preferences {
    fn read(data: &[u8]) -> io::Result<Self> {
        if let Ok((split, ratio)) = serde_json::from_slice::<(String, f64)>(data) {
            return Ok(Self {
                layout: Layout {
                    split,
                    ratio,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        let prefs: Self = serde_json::from_slice(data).map_err(io::Error::other)?;
        if prefs.layouts.len() > MAX_LAYOUTS {
            return Err(invalid("Too many workspace layouts"));
        }
        Ok(prefs)
    }

    fn layout_name(&self, name: &str, except: Option<usize>) -> io::Result<String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err(invalid("Use a layout name of 1 to 48 printable characters"));
        }
        let folded = name.to_lowercase();
        if self.layouts.iter().enumerate().any(|(slot, layout)| {
            Some(slot) != except
                && layout
                    .as_ref()
                    .is_some_and(|l| l.name.to_lowercase() == folded)
        }) {
            return Err(invalid("This layout name is already in use"));
        }
        Ok(name.to_owned())
    }

    fn save_profile(
        &mut self,
        slot: usize,
        name: String,
        ui: &Studio,
        split: &str,
    ) -> io::Result<()> {
        if slot >= MAX_LAYOUTS {
            return Err(invalid("Remove a layout before adding another"));
        }
        if self.layouts.len() <= slot {
            self.layouts.resize_with(slot + 1, || None);
        }
        self.layout = Layout::capture(ui, split, ui.get_stage_ratio(), &self.layout);
        let mut saved = self.layout.clone();
        saved.name = name;
        self.layouts[slot] = Some(saved);
        Ok(())
    }
}
impl Editor {
    fn pref_bytes(&self) -> io::Result<Option<Vec<u8>>> {
        let path = self.draft_path().with_extension("layout");
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= LIMIT as u64 => fs::read(path).map(Some),
            Ok(_) => Err(invalid("Invalid or oversized layout file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub(super) fn read_layout(&mut self, ui: &mut Studio) {
        self.prefs = Preferences::default();
        match self.pref_bytes().and_then(|bytes| match bytes {
            None => Ok(Preferences::default()),
            Some(data) => Ok(Preferences {
                original: Some(data.clone()),
                ..Preferences::read(&data)?
            }),
        }) {
            Ok(prefs) => self.prefs = prefs,
            Err(e) => ui.set_notice(format!("Layout not restored · {e}")),
        }
        self.restore_local_functions();
        self.restore_pins();
        self.prefs.layout.apply(ui);
    }
    pub(super) fn persist(&mut self, mut next: Preferences) -> io::Result<()> {
        let data = serde_json::to_vec(&next).map_err(io::Error::other)?;
        if data.len() > LIMIT {
            return Err(invalid("Workspace layout exceeds limit"));
        }
        if self.prefs.original.as_ref() == Some(&data) {
            self.prefs.prior = next.prior;
            return Ok(());
        }
        let path = self.draft_path().with_extension("layout");
        let mut tmp = tempfile::NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| invalid("No layout directory"))?,
        )?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        if self.pref_bytes()? != self.prefs.original {
            return Err(invalid(
                "Workspace settings changed in another window. Reopen the project",
            ));
        }
        if self.prefs.original.is_none() {
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        } else {
            tmp.persist(&path).map_err(|e| e.error)?;
        }
        next.original = Some(data);
        self.prefs = next;
        Ok(())
    }
    pub(super) fn store_layout(&mut self, ui: &Studio, split: &str, ratio: f64) -> io::Result<()> {
        let mut p = self.prefs.clone();
        p.layout = Layout::capture(ui, split, ratio, &p.layout);
        self.persist(p)
    }
    fn scene_key(&self) -> &str {
        &self.levels.catalog.names()[self.levels.index]
    }
    pub(super) fn star_key(&self, kind: i64, name: &str) -> String {
        if kind == 3 {
            format!("prefab/{}/{name}", self.scene_key())
        } else {
            format!("{kind}/{name}")
        }
    }
    pub(super) fn is_starred(&self, kind: i64, name: &str) -> bool {
        self.prefs.stars.contains(&self.star_key(kind, name))
    }
    pub(super) fn publish_preferences(&self, ui: &mut Studio) {
        let cameras = self.prefs.cameras.get(self.scene_key());
        ui.set_camera_marks(
            (0..4)
                .map(|i| super::Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: (i + 1).to_string(),
                    chosen: cameras.is_some_and(|c| c[i].is_some()),
                })
                .collect(),
        );
        let saved = self
            .prefs
            .layouts
            .iter()
            .enumerate()
            .filter_map(|(slot, profile)| {
                let layout = profile.as_ref()?;
                Some(crate::studio_ui::WorkspaceProfile {
                    key: slot as i64,
                    label: layout.name.clone(),
                    chosen: true,
                    quad: layout.quad,
                    shelf: layout.shelf,
                    docked: layout.tabs.is_some(),
                    floating: layout.monitor
                        || layout.inspector
                        || layout.tabs.as_ref().is_some_and(|tabs| tabs.has_floating()),
                    wide: layout.hide_outline || layout.hide_details,
                })
            })
            .collect::<Vec<_>>();
        if ui.get_profiles() != saved {
            ui.set_profiles(saved);
        }
        ui.set_can_return_layout(self.prefs.prior.is_some());
    }
    pub(super) fn preference(
        &mut self,
        ui: &mut Studio,
        request: &str,
        index: i64,
        split: &str,
    ) -> io::Result<&'static str> {
        if ui.get_player() || self.peer.is_some() || self.session.is_some() {
            return Err(invalid("Use workspace settings in local edit mode"));
        }
        let i = usize::try_from(index).map_err(|_| invalid("Invalid ID"))?;
        if request == "remember-layout" {
            self.prefs.prior = Some(Layout::capture(
                ui,
                split,
                ui.get_stage_ratio(),
                &self.prefs.layout,
            ));
            return Ok("Current layout captured");
        }
        let mut next = self.prefs.clone();
        let notice = match request {
            "save" | "overwrite" => {
                let saved = next.layouts.get(i).and_then(Option::as_ref);
                if request == "overwrite" && saved.is_none() {
                    return Err(invalid("Layout not saved"));
                }
                let name = saved
                    .map(|profile| profile.name.clone())
                    .unwrap_or_default();
                next.save_profile(i, name, ui, split)?;
                "Layout saved"
            }
            "create-layout" => {
                let name = next.layout_name(&ui.get_layout_name(), None)?;
                let slot = next
                    .layouts
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(next.layouts.len());
                next.save_profile(slot, name, ui, split)?;
                "Layout saved"
            }
            "rename-layout" => {
                let name = next.layout_name(&ui.get_layout_name(), Some(i))?;
                next.layouts
                    .get_mut(i)
                    .and_then(Option::as_mut)
                    .ok_or_else(|| invalid("Layout not saved"))?
                    .name = name;
                "Layout renamed"
            }
            "delete-layout" => {
                let slot = next
                    .layouts
                    .get_mut(i)
                    .filter(|entry| entry.is_some())
                    .ok_or_else(|| invalid("Layout not saved"))?;
                *slot = None;
                "Layout removed"
            }
            "restore" | "previous-layout" => {
                let layout = if request == "restore" {
                    next.layouts.get(i).and_then(Option::as_ref)
                } else {
                    next.prior.as_ref()
                }
                .cloned()
                .ok_or_else(|| invalid("Layout not saved"))?;
                if layout.tabs.as_ref().is_some_and(|tabs| !tabs.valid()) {
                    return Err(invalid("Invalid saved docking arrangement"));
                }
                next.prior = Some(Layout::capture(
                    ui,
                    split,
                    ui.get_stage_ratio(),
                    &next.layout,
                ));
                next.layout = layout;
                "Workspace layout restored"
            }
            "tabs" => {
                next.prior = Some(Layout::capture(
                    ui,
                    split,
                    ui.get_stage_ratio(),
                    &next.layout,
                ));
                let mut layout = Layout::capture(ui, split, 0., &next.layout);
                layout.tabs = if ui.get_tabbed() {
                    None
                } else {
                    Some(docks::Tabs::default())
                };
                layout.shelf = false;
                layout.hide_outline = false;
                layout.hide_details = false;
                next.layout = layout;
                if ui.get_tabbed() {
                    "Default panels restored"
                } else {
                    ""
                }
            }
            "reset" => {
                next.prior = Some(Layout::capture(
                    ui,
                    split,
                    ui.get_stage_ratio(),
                    &next.layout,
                ));
                next.layout = Layout::default();
                "Default layout restored. Keep personal presets"
            }
            "star" => {
                let cards = ui.get_content_items();
                let item = cards
                    .iter()
                    .find(|c| c.key == index)
                    .ok_or_else(|| invalid("Select content"))?;
                let key = self.star_key(item.kind, &item.name);
                if next.stars.remove(&key) {
                    "Favorite removed"
                } else {
                    next.stars.insert(key);
                    "Starred"
                }
            }
            "mark" | "recall" | "clear" if i < 4 && self.preview => {
                let slot = &mut next.cameras.entry(self.scene_key().into()).or_default()[i];
                if request == "recall" {
                    let pose =
                        slot.ok_or_else(|| invalid("Hold Ctrl / ⌘ and save the numbered camera"))?;
                    if !self.camera.restore(pose) {
                        return Err(invalid("Invalid camera bookmark"));
                    }
                    self.camera_drag = None;
                    self.drag = None;
                    self.deck.center(self.camera.center());
                    return Ok("Camera restored");
                }
                if request == "clear" {
                    *slot = None;
                    "Bookmark removed"
                } else {
                    *slot = Some(self.camera.pose());
                    "Scene camera saved"
                }
            }
            _ => return Err(invalid("Workspace action unavailable")),
        };
        self.persist(next)?;
        if matches!(
            request,
            "create-layout" | "rename-layout" | "delete-layout" | "overwrite"
        ) {
            ui.set_layout_name(String::new());
            ui.set_layout_edit(-1);
            ui.set_layout_prompt(String::new());
        }
        if matches!(request, "restore" | "previous-layout" | "reset" | "tabs") {
            if request != "tabs" {
                ui.set_detached(self.prefs.layout.monitor);
                ui.set_details_open(self.prefs.layout.inspector);
                if self.prefs.layout.quad {
                    self.preview = true;
                }
            }
            self.prefs.layout.apply(ui);
            ui.invoke_apply_layout();
        }
        Ok(notice)
    }
}

// User preferences follow the editor across project and map switches. They
// must never be saved to the authored scene or bundled into the player.
pub fn settings_directory() -> Option<std::path::PathBuf> {
    let root = |key| {
        std::env::var_os(key)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(target_os = "macos")]
    let dir = root("HOME")?.join("Library/Application Support");
    #[cfg(target_os = "windows")]
    let dir = root("APPDATA")?;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let dir = root("XDG_CONFIG_HOME").or_else(|| root("HOME").map(|p| p.join(".config")))?;
    Some(dir.join("xrack-studio"))
}

/// Attach desktop history only for an interactive Studio window. Players,
/// collaboration peers and embedded authoring tools keep a session-only list.
pub fn configure_project_history(ui: &mut Studio) {
    if let Some(folder) = settings_directory() {
        ui.invoke_request_file("history-init".into(), folder.to_string_lossy().into_owned());
    }
}

pub fn configure_desktop_language(ui: &mut Studio) {
    configure_language(ui, settings_directory().as_deref());
}

/// Share the same language preference with auxiliary Studio workspaces.
pub fn desktop_language() -> io::Result<Option<String>> {
    settings_directory().map_or(Ok(None), |folder| read_language(&folder))
}

pub fn remember_desktop_language(tag: &str) -> io::Result<()> {
    let tag = language_id(tag)?;
    if let Some(folder) = settings_directory() {
        save_language(&folder, tag)?;
    }
    Ok(())
}
