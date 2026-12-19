//! Local project index. This file never contains executable paths, game data
//! or a list of trusted hosts. Failed opens never touch the index.
use super::{Studio, Target, invalid};
use crate::studio_ui::RecentPlace;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: usize = 16;
const MAX_BYTES: u64 = 128 * 1024;
const INDEX: &str = "recent-v1.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    path: PathBuf,
    project: bool,
    pinned: bool,
}

impl Place {
    fn target(&self) -> Target {
        if self.project {
            Target::Project(self.path.clone())
        } else {
            Target::Map(self.path.clone())
        }
    }

    fn matches(&self, other: &Self) -> bool {
        self.path == other.path && self.project == other.project
    }
}

#[derive(Default)]
pub(super) struct History {
    directory: Option<PathBuf>,
    entries: Vec<Place>,
    query: String,
}

fn read(dir: &Path) -> io::Result<Vec<Place>> {
    let path = dir.join(INDEX);
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(invalid("Invalid Studio history file"));
    }
    let entries: Vec<Place> = serde_json::from_reader(File::open(path)?.take(MAX_BYTES))?;
    if entries.len() > LIMIT || entries.iter().any(|p| !p.path.is_absolute()) {
        return Err(invalid("Invalid Studio history entries"));
    }
    Ok(entries)
}

impl History {
    // Serialize mutations from multiple Studio windows and merge into the
    // latest on-disk order. Never replace a damaged or unreadable file.
    fn update(&mut self, edit: impl FnOnce(&mut Vec<Place>) -> io::Result<()>) -> io::Result<()> {
        let Some(dir) = &self.directory else {
            return edit(&mut self.entries);
        };
        fs::create_dir_all(dir)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("recent.lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        let mut entries = read(dir)?;
        edit(&mut entries)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, &entries)?;
        tmp.flush()?;
        if tmp.as_file().metadata()?.len() > MAX_BYTES {
            return Err(invalid("Studio history too large"));
        }
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join(INDEX)).map_err(|e| e.error)?;
        self.entries = entries;
        Ok(())
    }

    pub(super) fn attach(&mut self, dir: &Path, current: &Target) -> io::Result<()> {
        if !dir.is_absolute() {
            return Err(invalid("Expected an absolute Studio settings directory"));
        }
        self.directory = Some(dir.to_owned());
        self.refresh()?;
        self.visit(current)
    }

    pub(super) fn refresh(&mut self) -> io::Result<()> {
        if let Some(dir) = &self.directory {
            self.entries = read(dir)?;
        }
        Ok(())
    }

    pub(super) fn visit(&mut self, target: &Target) -> io::Result<()> {
        let Ok(path) = target.path().canonicalize() else {
            // A new, never saved map has no file to reopen.
            return Ok(());
        };
        let mut place = Place {
            path,
            project: matches!(target, Target::Project(_)),
            pinned: false,
        };
        self.update(|entries| {
            if let Some(index) = entries.iter().position(|p| p.matches(&place)) {
                place.pinned = entries.remove(index).pinned;
            }
            entries.insert(0, place);
            entries.sort_by_key(|p| !p.pinned);
            entries.truncate(LIMIT);
            Ok(())
        })
    }

    pub(super) fn search(&mut self, text: &str) {
        self.query = text.trim().to_lowercase();
    }

    fn entry(&self, key: &str, current: &Target) -> io::Result<&Place> {
        let index = key
            .parse::<usize>()
            .map_err(|_| invalid("Invalid project row"))?;
        self.entries
            .iter()
            .filter(|p| p.target() != *current)
            .nth(index)
            .ok_or_else(|| invalid("Select a recent project"))
    }

    pub(super) fn target(&self, key: &str, current: &Target) -> io::Result<Target> {
        self.entry(key, current).map(Place::target)
    }

    pub(super) fn change(&mut self, key: &str, current: &Target, forget: bool) -> io::Result<()> {
        let selected = self.entry(key, current)?.clone();
        self.update(|entries| {
            let i = entries
                .iter()
                .position(|p| p.matches(&selected))
                .ok_or_else(|| invalid("History changed in another window. Refresh the list."))?;
            if forget {
                entries.remove(i);
            } else {
                entries[i].pinned = !selected.pinned;
                entries.sort_by_key(|p| !p.pinned);
            }
            Ok(())
        })
    }

    pub(super) fn publish(&self, ui: &mut Studio, current: &Target) {
        let entries = self
            .entries
            .iter()
            .filter(|p| p.target() != *current)
            .enumerate()
            .filter(|(_, p)| {
                self.query.is_empty()
                    || p.path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&self.query)
            })
            .map(|(id, p)| {
                let draft = if p.project {
                    p.path.join(".xrack-recovery")
                } else {
                    p.path.with_added_extension("recovery")
                };
                RecentPlace {
                    key: id as i64,
                    label: p.target().label(),
                    location: p.path.to_string_lossy().into_owned(),
                    project: p.project,
                    pinned: p.pinned,
                    recovery: draft.is_file(),
                    available: if p.project {
                        p.path.is_dir()
                    } else {
                        p.path.is_file()
                    },
                }
            })
            .collect();
        ui.set_recent_files(entries);
    }
}
