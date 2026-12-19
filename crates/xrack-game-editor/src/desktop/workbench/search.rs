//! Search results are reconstructed before use, so a stale row cannot jump
//! to an unrelated object after an asset refresh or a level switch.
use super::{Editor, Entry, Studio, WorldMap, invalid, row};
use std::{cell::RefCell, collections::HashMap, io, rc::Rc};

// A revision is allocated by History on every committed change, including
// branching after undo. Keep only the current index of each visited scene.
// No mutable scene references or live ECS handles survive an edit.
#[derive(Default)]
pub(crate) struct SearchIndex(RefCell<HashMap<usize, Rc<SceneIndex>>>);

struct SceneIndex {
    revision: u64,
    name: String,
    objects: Vec<ObjectEntry>,
    tree: Vec<(usize, usize)>,
    components: Vec<(String, String)>,
}

struct ObjectEntry {
    id: u32,
    label: String,
    folded: String,
    component_ids: Vec<usize>,
}

impl SceneIndex {
    fn build(map: &WorldMap, revision: u64, name: &str) -> Self {
        let mut slots = HashMap::with_capacity(map.objects.len());
        let mut names = HashMap::new();
        let mut components = Vec::new();
        let objects = map
            .objects
            .iter()
            .enumerate()
            .map(|(slot, object)| {
                let id = object.id;
                slots.insert(id, slot);
                let label = format!("#{id}   {}", map.label(id).unwrap_or(&object.kind));
                let component_ids = map
                    .scene
                    .components(id)
                    .into_iter()
                    .flat_map(|fields| fields.keys())
                    .map(|key| {
                        *names.entry(key).or_insert_with(|| {
                            components.push((key.clone(), key.to_lowercase()));
                            components.len() - 1
                        })
                    })
                    .collect();
                ObjectEntry {
                    id,
                    folded: label.to_lowercase(),
                    label,
                    component_ids,
                }
            })
            .collect();
        let tree = map
            .hierarchy()
            .into_iter()
            .map(|(id, depth)| (slots[&id], depth))
            .collect();
        Self {
            revision,
            name: name.to_string(),
            objects,
            tree,
            components,
        }
    }
}

impl Editor {
    fn indexed_scene(&self, level: usize) -> Option<Rc<SceneIndex>> {
        let doc = if level == self.levels.index {
            &self.doc
        } else {
            &self.levels.parked.get(&level)?.doc
        };
        let name = self.levels.catalog.names().get(level)?;
        let revision = doc.cursor();
        let mut cache = self.search_index.0.borrow_mut();
        if let Some(index) = cache.get(&level)
            && index.revision == revision
            && &index.name == name
        {
            return Some(index.clone());
        }
        let index = Rc::new(SceneIndex::build(doc.current(), revision, name));
        cache.insert(level, index.clone());
        Some(index)
    }

    pub(super) fn append_hierarchy(&self, query: &str, selected: u32, rows: &mut Vec<Entry>) {
        let Some(index) = self.indexed_scene(self.levels.index) else {
            return;
        };
        for &(slot, depth) in &index.tree {
            let object = &index.objects[slot];
            if query.is_empty() || object.folded.contains(query) {
                let label = if depth == 0 {
                    object.label.clone()
                } else {
                    format!("{}{}", "  ".repeat(depth.min(5)), object.label)
                };
                row(rows, object.id.into(), label, object.id == selected);
            }
        }
    }
}

const TOOLS: [&str; 11] = [
    "Unassigned",
    "Search",
    "Prefab",
    "Resources",
    "Material",
    "Animation",
    "Physics",
    "Blend",
    "Mapping",
    "Particles",
    "Instances",
];
const DEFAULTS: [u8; 6] = [3, 4, 5, 7, 9, 6];
const SIDES: [&str; 7] = [
    "Center",
    "Left",
    "Right",
    "Floating",
    "Above",
    "Below",
    "Follow layout",
];
enum Target {
    Command(usize, usize),
    Mesh(String),
    Actor(usize, u32, Option<String>),
    Scene(usize),
}
struct Match {
    label: String,
    target: Target,
}
impl Editor {
    fn lookup(&self, query: &str) -> Vec<Match> {
        let mut results = Vec::new();
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return results;
        }
        let (scope, text) = match query.chars().next() {
            Some(c @ ('@' | '/' | '.' | '#' | '!')) => (c, query[1..].trim()),
            _ => (' ', query.as_str()),
        };
        let terms = text.split_whitespace().collect::<Vec<_>>();
        let matches = |s: &str| {
            let lower = s.to_lowercase();
            terms.iter().all(|word| lower.contains(word))
        };
        if matches!(scope, '!' | ' ') {
            for (owner, plugin) in self.plugins.iter().enumerate() {
                for (slot, command) in plugin.commands().iter().enumerate() {
                    if matches(&format!(
                        "{} {} {} {}",
                        plugin.id(),
                        plugin.title(),
                        command.key,
                        command.title
                    )) {
                        results.push(Match {
                            label: format!("Extension   {}  /  {}", plugin.title(), command.title),
                            target: Target::Command(owner, slot),
                        });
                    }
                }
            }
            if scope == '!' {
                return results;
            }
        }
        if matches!(scope, '@' | ' ') {
            for name in self.assets.keys().filter(|s| matches(s)).take(150) {
                results.push(Match {
                    label: format!("Model   {name}"),
                    target: Target::Mesh(name.clone()),
                });
            }
        }
        for (level, scene) in self.levels.catalog.names().iter().enumerate() {
            if matches!(scope, '/' | ' ') && matches(scene) {
                results.push(Match {
                    label: format!("Scene   {scene}"),
                    target: Target::Scene(level),
                });
            }
            if scope == '/' || scope == '@' {
                continue;
            }
            let Some(index) = self.indexed_scene(level) else {
                continue;
            };
            let include_objects = scope != '.' && (scope == '#' || level != self.levels.index);
            let prefix = format!("{scene}  /  ").to_lowercase();
            let component_matches = index
                .components
                .iter()
                .map(|(_, folded)| {
                    matches!(scope, '.' | ' ') && terms.iter().all(|t| folded.contains(t))
                })
                .collect::<Vec<_>>();
            if !include_objects && !component_matches.contains(&true) {
                continue;
            }
            for object in &index.objects {
                if results.len() >= 300 {
                    return results;
                }
                let id = object.id;
                if include_objects
                    && terms
                        .iter()
                        .all(|t| prefix.contains(t) || object.folded.contains(t))
                {
                    results.push(Match {
                        label: format!("{scene}  /  {}", object.label),
                        target: Target::Actor(level, id, None),
                    });
                } else {
                    for &key in &object.component_ids {
                        if component_matches[key] {
                            let name = &index.components[key].0;
                            results.push(Match {
                                label: format!("{name}   ·   {scene} #{id}"),
                                target: Target::Actor(level, id, Some(name.clone())),
                            });
                            if results.len() >= 300 {
                                return results;
                            }
                        }
                    }
                }
            }
        }
        results
    }
    pub(super) fn append_matches(&self, query: &str, rows: &mut Vec<Entry>) {
        for (i, m) in self.lookup(query).into_iter().enumerate() {
            super::row(rows, -100 - i as i64, m.label, false);
        }
    }
    pub(super) fn visit_match(
        &mut self,
        ui: &mut Studio,
        item: &Entry,
    ) -> io::Result<&'static str> {
        let i = (-100 - item.key) as usize;
        let hit = self
            .lookup(&ui.get_work_query())
            .into_iter()
            .nth(i)
            .filter(|m| m.label == item.label)
            .ok_or_else(|| invalid("Search results changed, Search again"))?;
        let (level, object) = match hit.target {
            Target::Command(owner, slot) => {
                self.bench.remember(ui);
                self.panels.mode = 8;
                self.tool_action("plugin-pick", (owner * 128 + slot) as i64)?;
                ui.set_plugin_query(String::new());
                self.bench.mode = 0;
                ui.set_work_mode(0);
                ui.set_work_floating(false);
                ui.set_work_query(String::new());
                return Ok("Command selected. Adjust and preview parameters before confirming.");
            }
            Target::Mesh(key) => {
                self.open_page(ui, 3, Some(key))?;
                self.publish_work(ui)?;
                return Ok("Model asset located");
            }
            Target::Scene(level) => (level, None),
            Target::Actor(level, id, component) => (level, Some((id, component))),
        };
        if level != self.levels.index {
            self.handle("open-scene", [level as f64, 0.], [0.; 2])?;
            self.set_terrain(ui)?;
            ui.set_library_window(false);
        }
        self.panels.mode = 0;
        if let Some((id, component)) = object {
            self.pick_actor(id)?;
            if let Some(name) = component {
                self.inspector.select_component(&name)?;
                self.panels.mode = 2;
            }
        }
        self.bench.mode = 0;
        ui.set_work_mode(0);
        ui.set_work_floating(false);
        ui.set_work_query(String::new());
        Ok("Project content located")
    }

    fn shortcuts(&self) -> [(u8, u8); 6] {
        std::array::from_fn(|i| {
            self.prefs
                .tools
                .get(i)
                .copied()
                .filter(|(tool, dock)| *tool <= 10 && *dock <= 6)
                .unwrap_or((DEFAULTS[i], 6))
        })
    }
    pub(super) fn shortcut_rows(&self) -> Vec<Entry> {
        self.shortcuts()
            .iter()
            .enumerate()
            .map(|(i, &(tool, dock))| Entry {
                slot: i as i64,
                key: tool.into(),
                chosen: tool != 0,
                label: if dock == 6 {
                    TOOLS[tool as usize].to_owned()
                } else {
                    format!("{} / {}", TOOLS[tool as usize], SIDES[dock as usize])
                },
            })
            .collect()
    }
    pub(super) fn shortcut(
        &mut self,
        ui: &mut Studio,
        index: i64,
        verb: &str,
    ) -> io::Result<&'static str> {
        let mut slots = self.shortcuts();
        let (tool, dock) = slots
            .get_mut(index as usize)
            .ok_or_else(|| invalid("Shortcut not found"))?;
        match verb {
            "wb-shortcut" => {
                if *tool == 0 {
                    return Err(invalid("Key unassigned"));
                }
                self.bench_tab(ui, i64::from(*tool))?;
                if *dock != 6 {
                    ui.set_work_floating(*dock == 3);
                    if *dock != 3 {
                        ui.set_work_side((*dock).into());
                    }
                }
                self.publish_work(ui)?;
                return Ok("Quick tools opened");
            }
            "wb-bind-tool" => *tool = (*tool + 1) % 11,
            "wb-bind-side" => *dock = (*dock + 1) % 7,
            "wb-bind-reset" => slots = DEFAULTS.map(|mode| (mode, 6)),
            _ => return Err(invalid("Unknown shortcut")),
        }
        let mut prefs = self.prefs.clone();
        prefs.tools = slots.to_vec();
        self.persist(prefs)?;
        self.publish_work(ui)?;
        Ok("Shortcuts and docking saved in the local workspace")
    }
}
