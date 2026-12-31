//! Dedicated stage and ability timeline authoring. History contains only
//! editable documents. Loading a bad binding cannot replace a working player.
use super::*;
use atelier::production::Document;
use effects::stage2d::Production;
use fx::DeviceTier;
use std::sync::Arc;
use xrack::game::stage2d as seq;
mod bindings;
mod spatial;
pub(super) use spatial::SpatialPort;
mod editing;
mod owners;
mod panel;
mod templates;
mod watch;

pub(super) struct Desk {
    root: PathBuf,
    file: Option<PathBuf>,
    doc: History<Document>,
    pub player: Production<'static>,
    pub binding: String,
    pub(super) registration: effects::Binding,
    selection: usize,
    marker: Option<usize>,
    port: usize,
    source: usize,
    drag: Option<(usize, art::Point)>,
    pub filter: String,
    watch: watch::Assets,
    versions: atelier::publish_stage::Revisions,
    context: owners::Context,
}
impl Desk {
    pub fn open(file: Option<&Path>, profile: Option<Profile>, tick: u64) -> Result<Self> {
        Self::open_in(file, profile, tick, None)
    }
    pub fn open_in(
        file: Option<&Path>,
        profile: Option<Profile>,
        tick: u64,
        scope: Option<&Path>,
    ) -> Result<Self> {
        let mut context = owners::Context::default();
        let level = match profile {
            Some(Profile::MobileCompute) => DeviceTier::MobileCompute,
            Some(Profile::MobileCpu) => DeviceTier::MobileCpu,
            _ => DeviceTier::Desktop,
        };
        let root = file
            .map(folder)
            .unwrap_or_else(|| Path::new("."))
            .canonicalize()
            .map_err(err)?;
        let is_skill = file.is_some_and(|p| {
            p.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xrskill"))
        });
        let is_atlas = file.is_some_and(|p| {
            p.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xratlas"))
        });
        let mut doc = Document::default();
        if let Some(file) = file {
            if is_atlas {
                let book = art::Book::decode(&atelier::read(file, 64 << 20)?)?;
                let sprite = if book
                    .sample("default", 0)
                    .is_none_or(|(_, e)| e.parts.is_empty())
                {
                    book.sprites.keys().next().cloned()
                } else {
                    None
                };
                let path = doc.import(&root, file)?;
                doc.scene.actors.push(seq::Actor {
                    atlas: path,
                    at: doc.scene.camera,
                    sprite,
                    ..Default::default()
                });
            } else if is_skill {
                let asset = doc.import(&root, file)?;
                context = owners::Context::discover(file, scope.unwrap_or(&root), tick)?;
                if let Some(index) = context.preferred() {
                    match context.clone().open(index, profile, false) {
                        Ok(owner) => return Ok(owner),
                        Err(_) if context.choices.len() > 1 => context.selected = None,
                        Err(e) => return Err(e),
                    }
                }
                if context.pending {
                    let mut pending = Self::open(None, profile, 0)?;
                    pending.context = context;
                    return Ok(pending);
                }
                let skill = seq::Skill::decode(&atelier::read(file, 8 << 20)?)?;
                if skill.cues.iter().any(|m| {
                    matches!(
                        m.action,
                        seq::Action::Animate(_)
                            | seq::Action::Montage(_)
                            | seq::Action::StopSlot { .. }
                            | seq::Action::Resume { .. }
                            | seq::Action::Fracture { .. }
                            | seq::Action::BreakTile { .. }
                            | seq::Action::Splash { .. }
                    )
                }) {
                    return Err(
                        "Open the owning stage for skills that need actors, tiles or water".into(),
                    );
                }
                doc.scene.casts.push(seq::Cast {
                    id: "Preview".into(),
                    offset: doc.scene.camera,
                    skill: asset,
                    target: Some([820., 400.]),
                    ..Default::default()
                });
            } else {
                doc = Document::open(file)?;
            }
        }
        let player = doc.launch(&root, level, tick.min(u64::from(doc.scene.duration)) as u32)?;
        let binding = registration("stage");
        let handle = player.bind(&binding)?;
        let selection = if doc.scene.casts.is_empty() {
            0
        } else {
            doc.scene.actors.len() + 1
        };
        let file = file.filter(|_| !is_skill && !is_atlas).map(Path::to_owned);
        let versions = doc.revisions(&root, file.as_deref(), &player.plan)?;
        let mut result = Self {
            context,
            versions,
            watch: Default::default(),
            root,
            file,
            doc: History::new(doc)?,
            player,
            binding,
            registration: handle,
            selection,
            marker: None,
            port: 0,
            source: 0,
            drag: None,
            filter: String::new(),
        };
        result.watch = result.files();
        Ok(result)
    }
    pub fn dirty(&self) -> bool {
        self.doc.dirty()
    }
    pub fn name(&self) -> String {
        if self.context.pending {
            return self.context.title.clone();
        }
        self.file
            .as_deref()
            .map_or_else(|| "scene.xrstage".into(), name)
    }
    pub fn duration(&self) -> u64 {
        self.player.plan.scene.duration.into()
    }
    pub fn tick(&self) -> u64 {
        self.player.frame.tick.into()
    }
    fn scene(&self) -> &seq::Scene {
        &self.doc.get().scene
    }
    fn cast(&self) -> Option<usize> {
        self.selection
            .checked_sub(self.scene().actors.len() + 1)
            .filter(|i| *i < self.scene().casts.len())
    }
    fn actor(&self) -> Option<usize> {
        self.selection
            .checked_sub(1)
            .filter(|i| *i < self.scene().actors.len())
    }
    pub fn select(&mut self, i: usize) -> Result<()> {
        if i > self.scene().actors.len() + self.scene().casts.len() {
            return Err("Unknown stage item".into());
        }
        self.selection = i;
        self.port = 0;
        self.source = 0;
        self.marker = None;
        Ok(())
    }
    fn install(&mut self, play: Production<'static>) -> Result<()> {
        self.doc
            .get()
            .track_skills(&self.root, &play.plan, &mut self.versions)?;
        self.bind_player(play)
    }
    fn bind_player(&mut self, play: Production<'static>) -> Result<()> {
        let name = registration("stage");
        let binding = play.bind(&name)?;
        self.binding = name;
        self.registration = binding;
        self.player = play;
        self.watch = self.files();
        self.selection = self
            .selection
            .min(self.scene().actors.len() + self.scene().casts.len());
        self.drag = None;
        Ok(())
    }
    fn change(&mut self, run: impl FnOnce(&mut Document) -> Result<()>) -> Result<()> {
        self.require_owner()?;
        let mut draft = self.doc.get().clone();
        run(&mut draft)?;
        let player = draft.launch(&self.root, self.player.quality, self.player.frame.tick)?;
        draft.scene = player.plan.scene.clone();
        self.doc.edit(|v| {
            *v = draft;
            Ok(())
        })?;
        if let Err(e) = self.install(player) {
            self.doc.undo()?;
            return Err(e);
        }
        Ok(())
    }
    pub fn history(&mut self, back: bool) -> Result<()> {
        let found = if back {
            self.doc.undo()?
        } else {
            self.doc.redo()?
        };
        if !found {
            return Ok(());
        }
        let result = self
            .doc
            .get()
            .launch(&self.root, self.player.quality, self.player.frame.tick)
            .and_then(|p| self.install(p));
        if let Err(e) = result {
            if back {
                self.doc.redo()?;
            } else {
                self.doc.undo()?;
            }
            return Err(e);
        }
        self.marker = None;
        Ok(())
    }
    pub fn reload(&mut self) -> Result<()> {
        let clean = !self.doc.dirty();
        if clean && let Some(file) = &self.file {
            let doc = Document::open(file)?;
            let next = doc.launch(&self.root, self.player.quality, self.player.frame.tick)?;
            let versions = doc.revisions(&self.root, Some(file), &next.plan)?;
            let history = History::new(doc)?;
            self.bind_player(next)?;
            self.doc = history;
            self.versions = versions;
            self.watch = self.files();
            self.marker = None;
            return Ok(());
        }
        let next =
            self.doc
                .get()
                .launch(&self.root, self.player.quality, self.player.frame.tick)?;
        self.install(next)
    }
    pub fn tier(&mut self) -> Result<()> {
        let tier = match self.player.quality {
            DeviceTier::Desktop => DeviceTier::MobileCompute,
            DeviceTier::MobileCompute => DeviceTier::MobileCpu,
            DeviceTier::MobileCpu => DeviceTier::Desktop,
        };
        let next = self
            .doc
            .get()
            .launch(&self.root, tier, self.player.frame.tick)?;
        self.install(next)
    }
    pub fn save(&mut self, file: &Path, save: bool) -> Result<()> {
        self.require_owner()?;
        let current = self.doc.get();
        let verified = current.launch(&self.root, self.player.quality, self.player.frame.tick)?;
        let (reloaded, linked, versions) = current.save(
            &self.root,
            file,
            &verified.plan,
            &self.versions,
            self.player.frame.tick,
        )?;
        let root = folder(file).canonicalize().map_err(err)?;
        if save {
            if self.root != root || !current.mounts.is_empty() || self.file.as_deref() != Some(file)
            {
                self.context = Default::default();
                self.root = root;
                self.doc = History::new(reloaded)?;
            } else {
                self.doc.mark_saved()?;
            }
            self.file = Some(file.into());
            self.bind_player(linked)?;
            self.versions = versions;
        }
        Ok(())
    }
    pub fn seek(&mut self, tick: u64) -> Result<()> {
        self.player.seek(tick.min(self.duration()) as u32)
    }
    pub fn cache(&mut self, file: &Path) -> Result<()> {
        self.require_owner()?;
        required(file, "xrtake")?;
        let take = self.player.plan.record()?;
        take.validate(&self.player.plan)?;
        atelier::publish(file, &take.encode()?)
    }
    pub fn replay(&mut self, file: &Path) -> Result<()> {
        self.require_owner()?;
        let take = seq::Take::decode(&self.player.plan, &atelier::read(file, seq::Take::LIMIT)?)?;
        self.player.use_take(Some(Arc::new(take)))
    }
    pub fn toggle_take(&mut self) -> Result<()> {
        let recording = if self.player.baked() {
            None
        } else {
            Some(Arc::new(self.player.plan.record()?))
        };
        self.player.use_take(recording)
    }
    pub fn summary(&self) -> serde_json::Value {
        let plan = &self.player.plan;
        let s = &self.player.frame;
        serde_json::json!({
            "needs_context":self.context.pending,"residents":self.player.resident_regions(),"light_pages":self.player.resident_light_pages(),
            "context":self.context.selected,
            "owners":self.context.choices.iter().map(|o|(&o.key,&o.actor)).collect::<Vec<_>>(),
            "entries":self.player.plan.scene.casts.iter().map(|c|(&c.id,&c.event)).collect::<Vec<_>>(),
            "actors":plan.scene.actors.len(),"instances":plan.skills.len(),"profile":format!("{:?}",plan.tier),
            "ticks":plan.scene.duration,"baked":self.player.baked(),"bindings":s.bindings,"animations":s.clips, "motion_events":s.motion_events, "motion_cues":s.motion_cues,
            "contacts":s.contacts,"water_entries":s.water_entries,"contact_events":s.contact_events,"pieces":s.fragments.len(),"destroyed":s.destroyed,
            "splashes":s.splashes,"volume":s.water_volume,"events":s.triggers.len(),
            "alive":self.player.particle_count(),"assets":plan.users,
        })
    }
    pub fn audio(&self, ui: &mut AtelierDesk) -> Result<()> {
        for path in &self.player.sounds {
            let source = self.doc.get().resolve(&self.root, path)?;
            ui.invoke_play_cue(source.to_string_lossy().replace('\\', "/"));
        }
        Ok(())
    }
}

impl Desk {
    pub(super) fn revision(&self) -> u64 {
        self.doc.revision()
    }
    pub(super) fn selected_id(&self) -> Option<String> {
        self.actor()
            .map(|i| self.scene().actors[i].id.clone())
            .or_else(|| self.cast().map(|i| self.scene().casts[i].id.clone()))
    }
    pub(super) fn locate(&mut self, name: &str) -> Result<()> {
        let s = self.scene();
        let n = s
            .actors
            .iter()
            .map(|v| &v.id)
            .chain(s.casts.iter().map(|v| &v.id))
            .position(|k| k == name)
            .ok_or("Unknown actor or cast")?;
        self.select(n + 1)
    }

    pub(super) fn preview(&self, scene: seq::Scene) -> Result<(String, effects::Binding)> {
        self.require_owner()?;
        let mut doc = self.doc.get().clone();
        doc.scene = scene;
        let candidate = doc.launch(&self.root, self.player.quality, self.player.frame.tick)?;
        let key = registration("review");
        let binding = candidate.bind(&key)?;
        Ok((key, binding))
    }
    pub(super) fn apply_scene(&mut self, scene: seq::Scene) -> Result<()> {
        self.change(|d| {
            d.scene = scene;
            Ok(())
        })
    }
}
