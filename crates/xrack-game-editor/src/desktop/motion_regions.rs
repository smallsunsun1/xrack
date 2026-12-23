//! Region navigation and selection are editor state. A mutation publishes a
//! normal, checked MotionSet and refreshes its linked graphs in one undo step.
use super::{Editor, Studio, invalid, workbench};
use crate::{motion::library, studio_ui::Entry};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use xrack_game::graph::motion::MotionSet;

#[derive(Default)]
pub(super) struct Browser {
    owner: Option<(usize, u32, String)>,
    name: String,
    order: Vec<String>,
    selected: Vec<u32>,
}

pub(super) fn read(path: &Path) -> io::Result<MotionSet> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > 512 * 1024 {
        return Err(invalid("Expected a local .xrmotion file up to 512 KiB"));
    }
    MotionSet::decode(&fs::read(path)?)
}
pub(super) fn write(path: &Path, asset: &MotionSet) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut out = tempfile::NamedTempFile::new_in(dir)?;
    out.write_all(&asset.encode()?)?;
    out.as_file().sync_all()?;
    out.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

impl Editor {
    fn selected_motion(&self) -> io::Result<(u32, MotionSet)> {
        if self.session.is_some() || self.peer.is_some() {
            return Err(invalid(
                "Stop Play and open a local actor to edit animation regions",
            ));
        }
        let id = self.selected.ok_or_else(|| invalid("Select an actor"))?;
        Ok((
            id,
            library::export(self.doc.current(), id, format!("Actor-{id}"))?,
        ))
    }

    pub(super) fn draw_motion_regions(&mut self, ui: &mut Studio) {
        if !ui.get_motion_regions_open() {
            return;
        }
        let Ok((actor, source)) = self.selected_motion() else {
            ui.set_motion_regions_open(false);
            self.motion_monitor.regions = Browser::default();
            return;
        };
        let browser = &mut self.motion_monitor.regions;
        let owner = (self.levels.index, actor, source.key.clone());
        if browser.owner.as_ref() != Some(&owner) || !source.regions.contains_key(&browser.name) {
            browser.owner = Some(owner);
            browser.name.clone_from(&source.root);
            browser.selected.clear();
            ui.set_motion_group_name(String::new());
        }
        let mut stack = vec![(&source.root, 0usize)];
        let mut regions = Vec::new();
        browser.order.clear();
        while let Some((key, depth)) = stack.pop() {
            let branch = &source.regions[key];
            stack.extend(branch.children.iter().rev().map(|child| (child, depth + 1)));
            let slot = regions.len() as i64;
            regions.push(Entry {
                key: slot,
                slot,
                label: format!("{}{}", "   ".repeat(depth.min(6)), key),
                chosen: *key == browser.name,
            });
            browser.order.push(key.clone());
        }
        let current = &source.regions[&browser.name];
        browser
            .selected
            .retain(|id| current.states.iter().any(|s| s.id == *id));
        // Keep export based on the shared definition. Show local clip
        // overrides in this actor's inspector and mark them with an asterisk.
        let resolved = crate::play::read::<xrack_game::graph::MotionGraph>(
            self.doc.current(),
            actor,
            "MotionGraph",
        );
        let states = current
            .states
            .iter()
            .enumerate()
            .map(|(i, state)| {
                let node = resolved.as_ref().and_then(|g| g.graph.node(state.id));
                let clip = match node.map(|n| &n.kind) {
                    Some(xrack_game::graph::NodeKind::State { clip, .. }) => clip,
                    _ => &state.clip,
                };
                Entry {
                    key: i64::from(state.id),
                    slot: i as i64,
                    chosen: browser.selected.contains(&state.id),
                    label: format!(
                        "{}#{}   {}{}",
                        if state.id == current.entry {
                            "●  "
                        } else {
                            ""
                        },
                        state.id,
                        clip,
                        if clip != &state.clip { " *" } else { "" }
                    ),
                }
            })
            .collect();
        ui.set_motion_region_rows(regions);
        ui.set_motion_state_rows(states);
        ui.set_motion_region_path(format!(
            "#{actor}   /   {}   /   {}",
            source.key, browser.name
        ));
        ui.set_motion_group_count(browser.selected.len() as i64);
        ui.set_motion_group_entry(
            browser
                .selected
                .first()
                .copied()
                .map(i64::from)
                .unwrap_or(0),
        );
    }

    pub(super) fn region_command(
        &mut self,
        ui: &mut Studio,
        action: &str,
        value: i64,
    ) -> io::Result<&'static str> {
        if self.pending_import.is_some() {
            return Err(invalid(
                "Finish asset imports before editing animation regions",
            ));
        }
        let (actor, mut source) = self.selected_motion()?;
        if action == "motion-region-open" {
            ui.set_motion_regions_open(true);
            self.motion_monitor.regions = Browser::default();
            return Ok("");
        }
        let browser = &mut self.motion_monitor.regions;
        if !ui.get_motion_regions_open()
            || browser.owner.as_ref() != Some(&(self.levels.index, actor, source.key.clone()))
        {
            return Err(invalid(
                "The animation owner changed. Reopen the region browser",
            ));
        }
        let name = browser.name.clone();
        let branch = source
            .regions
            .get(&name)
            .ok_or_else(|| invalid("Animation region was removed"))?;
        let select = match action {
            "motion-region-pick" => {
                let index = usize::try_from(value).map_err(|_| invalid("Invalid region"))?;
                let row = browser
                    .order
                    .get(index)
                    .ok_or_else(|| invalid("Missing animation region"))?;
                browser.name.clone_from(row);
                browser.selected.clear();
                return Ok("");
            }
            "motion-region-toggle" => {
                let id = u32::try_from(value).map_err(|_| invalid("Invalid animation state"))?;
                if !branch.states.iter().any(|s| s.id == id) {
                    return Err(invalid("Choose a direct state in the selected region"));
                }
                if let Some(i) = browser.selected.iter().position(|k| *k == id) {
                    browser.selected.remove(i);
                } else {
                    browser.selected.push(id);
                }
                return Ok("");
            }
            "motion-region-save" => {
                write(Path::new(&ui.get_motion_file()), &source.branch(&name)?)?;
                return Ok("");
            }
            "motion-region-replace" => {
                let replacement = read(Path::new(&ui.get_motion_file()))?;
                source.replace_branch(&name, &replacement)?;
                name
            }
            "motion-region-group" => {
                let entry = *browser
                    .selected
                    .first()
                    .ok_or_else(|| invalid("Select states to group"))?;
                let key = ui.get_motion_group_name().trim().to_owned();
                source.group(&name, &key, entry, &browser.selected)?;
                key
            }
            _ => return Err(invalid("Unknown animation region action")),
        };
        self.doc.transaction("Update animation region", |map| {
            library::apply(map, &[actor], source, self.inspector.registry())?;
            workbench::motion::validate(map, &self.assets)?;
            self.inspector.validate(map)?;
            Ok::<_, io::Error>(())
        })?;
        browser.name = select;
        browser.selected.clear();
        ui.set_motion_group_name(String::new());
        Ok("")
    }
}
