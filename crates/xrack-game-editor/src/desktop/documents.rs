//! Desktop document navigation. Stage the target before replacing the
//! live editor. File dialogs never get direct write access to open maps.
use super::{Editor, SceneScope, Studio, invalid};
use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, PartialEq)]
enum Target {
    Map(PathBuf),
    Project(PathBuf),
    New(PathBuf, &'static str),
}
impl Target {
    fn path(&self) -> &Path {
        match self {
            Self::Map(p) | Self::Project(p) | Self::New(p, _) => p,
        }
    }
    fn label(&self) -> String {
        self.path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    pending: Option<Target>,
    recent: Vec<Target>,
}

impl Editor {
    fn location(&self) -> Target {
        self.levels.directory.as_ref().map_or_else(
            || Target::Map(self.file.path().to_owned()),
            |p| Target::Project(p.clone()),
        )
    }
    pub(super) fn can_leave(&self) -> bool {
        self.pending_changes() == 0
            || (self.levels.directory.is_none()
                && self.file.baseline().is_none()
                && !self.doc.can_undo()
                && !self.doc.can_redo()
                && !self.levels.imported
                && self.levels.catalog.names().len() == 1)
    }
    fn move_to(&mut self, ui: &mut Studio, target: Target) -> io::Result<()> {
        let profile = self.inspector.profile().clone();
        let mut next = match &target {
            Target::New(root, template) => {
                profile.create_project(root, template)?;
                Self::project_levels(root, profile, false)?
            }
            Target::Project(root) => Self::project_levels(root, profile, false)?,
            Target::Map(path) => {
                let path = path.canonicalize()?;
                let (file, doc) = Self::document(&path, false, &profile)?;
                Self::from_document(file, doc, Default::default(), Default::default(), profile)?
            }
        };
        for (_, map) in next.documents() {
            next.inspector.validate(map)?;
        }
        // Nothing below may alter the old document until loading succeeds.
        super::terrain_mesh(next.doc.current())?;
        let previous = self.location();
        let current = next.location();
        if previous == current {
            return Err(invalid(
                "Project already open. Use Reload to read from disk.",
            ));
        }
        self.clear_owned()?;
        next.open_workspace();
        next.nav.recent = std::mem::take(&mut self.nav.recent);
        next.nav.recent.retain(|p| p != &previous && p != &current);
        if previous.path().exists() {
            next.nav.recent.insert(0, previous);
        }
        next.nav.recent.truncate(4);
        next.plugins = std::mem::take(&mut self.plugins);
        next.preview = matches!(current, Target::Project(_));
        *self = next;
        self.plugin_event(super::PluginEvent::Opened);
        self.inspector.bind(ui);
        ui.bind_model_tree(self.tree_model.clone());
        ui.bind_model_projections(self.projection_model.clone());
        ui.set_layout_state(String::new());
        ui.set_stage_ratio(0.);
        self.read_layout(ui);
        ui.set_detached(false);
        ui.set_content_items(Vec::new());
        ui.set_content_model(Default::default());
        ui.set_browser_model(Default::default());
        ui.set_candidates(Vec::new());
        ui.set_recent_files(
            self.nav
                .recent
                .iter()
                .enumerate()
                .map(|(i, target)| crate::studio_ui::Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: target.label(),
                    chosen: false,
                })
                .collect(),
        );
        ui.invoke_reset_workspace();
        self.set_terrain(ui)?;
        Ok(())
    }
    fn navigate(
        &mut self,
        ui: &mut Studio,
        operation: &str,
        path: &str,
    ) -> io::Result<&'static str> {
        if self.session.is_some() || self.peer.is_some() || ui.get_player() {
            return Err(invalid("Stop play or collaboration first"));
        }
        if self.pending_import.is_some() && operation != "cancel" {
            return Err(invalid("Finish or cancel asset import"));
        }
        if operation == "cancel" {
            self.nav.pending = None;
            return Ok("Current workspace retained");
        }
        if operation == "export-as" {
            if path.trim().is_empty() {
                return Err(invalid("Choose export location"));
            }
            self.export(Path::new(path))?;
            ui.set_hub(false);
            return Ok("Project copy exported. Keep editing this project");
        }
        let destination = match operation {
            "save-open" | "discard-open" => {
                let pending = self
                    .nav
                    .pending
                    .clone()
                    .ok_or_else(|| invalid("No pending project switch"))?;
                if operation == "save-open" {
                    if self.levels.directory.is_none()
                        && (self.levels.imported || self.levels.catalog.names().len() > 1)
                    {
                        return Err(invalid(
                            "Cancel switch and export project. Keep models and scene data",
                        ));
                    }
                    self.save_documents(true)?;
                }
                pending
            }
            _ => {
                if path.trim().is_empty() {
                    return Err(invalid("Select a path"));
                }
                let target = match operation {
                    "project" => Target::Project(path.into()),
                    "map" => Target::Map(path.into()),
                    name if name.starts_with("example-") => {
                        let template = self
                            .inspector
                            .profile()
                            .templates
                            .iter()
                            .find(|t| Some(t.id) == name.strip_prefix("example-"))
                            .ok_or_else(|| invalid("Unknown project template"))?;
                        Target::New(path.into(), template.id)
                    }
                    "empty" => Target::New(path.into(), "empty"),
                    "recent" => path
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| self.nav.recent.get(i))
                        .cloned()
                        .ok_or_else(|| invalid("Select a recent project"))?,
                    _ => return Err(invalid("Unknown file action")),
                };
                if !self.can_leave() {
                    self.nav.pending = Some(target);
                    return Ok("Choose what to do with unsaved edits");
                }
                target
            }
        };
        self.move_to(ui, destination)?;
        Ok("Workspace switched")
    }

    pub(super) fn bind_documents(
        state: &Rc<RefCell<Self>>,
        ui: &mut Studio,
        scope: &mut SceneScope,
    ) {
        let editor = state.clone();
        scope.keep(
            ui.file_action()
                .connect_component(ui.as_weak(), move |ui, (action, path)| {
                    let mut state = editor.borrow_mut();
                    let result = state.navigate(ui, action, path);
                    ui.set_pending_file(
                        state
                            .nav
                            .pending
                            .as_ref()
                            .map(Target::label)
                            .unwrap_or_default(),
                    );
                    state.draw(ui, false);
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(str::to_string).unwrap_or_else(|e| e.to_string()));
                }),
        );
        let editor = state.clone();
        scope.keep(
            ui.save_layout()
                .connect_component(ui.as_weak(), move |ui, (layout, ratio)| {
                    if let Ok(mut state) = editor.try_borrow_mut()
                        && !ui.get_player()
                        && state.peer.is_none()
                        && let Err(e) = state.store_layout(ui, layout, *ratio)
                    {
                        ui.set_notice(e.to_string());
                    }
                }),
        );
    }
}
