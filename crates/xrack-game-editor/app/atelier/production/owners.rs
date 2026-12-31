//! An asset can be bound to several actors in several different stages.
//! Resolve by the user's chosen instance, never by directory order.
use super::*;

#[derive(Clone)]
pub(super) struct Owner {
    pub file: PathBuf,
    pub key: String,
    pub actor: String,
    pub cast: String,
}
#[derive(Clone, Default)]
pub(super) struct Context {
    skill: PathBuf,
    scope: PathBuf,
    pub choices: Vec<Owner>,
    pub selected: Option<String>,
    pub pending: bool,
    pub title: String,
    tick: u64,
}
thread_local! {
    static RECENT: RefCell<BTreeMap<PathBuf, String>> = const { RefCell::new(BTreeMap::new()) };
}

fn preference(skill: &Path) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    #[cfg(target_os = "windows")]
    let path = std::env::var_os("APPDATA").map(PathBuf::from)?;
    #[cfg(target_os = "macos")]
    let path = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let path = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    let id = xrack::game::asset_id::digest(skill.as_os_str().as_encoded_bytes());
    path.is_absolute()
        .then(|| path.join("xrack-studio/skill-previews").join(id))
}

impl Context {
    pub fn discover(file: &Path, scope: &Path, tick: u64) -> Result<Self> {
        let real = file.canonicalize().map_err(err)?;
        let base = scope.canonicalize().map_err(err)?;
        if !real.starts_with(&base) {
            return Err("The preview root must contain this skill".into());
        }
        let mut dirs = vec![base.clone()];
        let mut choices = vec![];
        while let Some(dir) = dirs.pop() {
            for item in std::fs::read_dir(dir).map_err(err)? {
                let item = item.map_err(err)?;
                let kind = item.file_type().map_err(err)?;
                let file = item.path();
                if kind.is_dir() {
                    if real.starts_with(&file) {
                        dirs.push(file);
                    }
                    continue;
                }
                if !kind.is_file()
                    || !file
                        .extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case("xrstage"))
                {
                    continue;
                }
                let Ok(doc) = Document::open(&file) else {
                    continue;
                };
                for cast in &doc.scene.casts {
                    if !cast.skill.ends_with(".xrskill")
                        || !folder(&file)
                            .join(&cast.skill)
                            .canonicalize()
                            .is_ok_and(|p| p == real)
                    {
                        continue;
                    }
                    let relative = file
                        .strip_prefix(&base)
                        .map_err(err)?
                        .to_string_lossy()
                        .replace('\\', "/");
                    choices.push(Owner {
                        file: file.clone(),
                        key: format!("{relative}#{}", cast.id),
                        actor: cast.actor.clone().unwrap_or_default(),
                        cast: cast.id.clone(),
                    });
                }
            }
        }
        choices.sort_by(|a, b| a.key.cmp(&b.key));
        let previous = RECENT.with(|f| f.borrow().get(&real).cloned()).or_else(|| {
            preference(&real)
                .and_then(|p| atelier::read(&p, 4096).ok())
                .and_then(|v| String::from_utf8(v).ok())
        });
        let selected = previous.filter(|key| choices.iter().any(|c| c.key == *key));
        Ok(Self {
            title: name(file),
            skill: real,
            scope: base,
            selected,
            pending: !choices.is_empty(),
            choices,
            tick,
        })
    }
    pub fn preferred(&self) -> Option<usize> {
        if self.choices.len() == 1 {
            return Some(0);
        }
        self.choices
            .iter()
            .position(|o| self.selected.as_ref() == Some(&o.key))
    }
    fn save(&self, key: &str) {
        RECENT.with(|f| {
            f.borrow_mut().insert(self.skill.clone(), key.to_owned());
        });
        if let Some(path) = preference(&self.skill) {
            let _ = atelier::publish(&path, key.as_bytes());
        }
    }
    pub fn open(mut self, slot: usize, profile: Option<Profile>, remember: bool) -> Result<Desk> {
        let owner = self.choices.get(slot).ok_or("Unknown skill preview")?;
        let mut next = Desk::open(Some(&owner.file), profile, self.tick)?;
        let i = next
            .scene()
            .casts
            .iter()
            .position(|c| {
                c.id == owner.cast
                    && next
                        .root
                        .join(&c.skill)
                        .canonicalize()
                        .is_ok_and(|p| p == self.skill)
            })
            .ok_or("This reference changed. Reopen the skill.")?;
        next.select(next.scene().actors.len() + 1 + i)?;
        if remember {
            self.save(&owner.key);
        }
        self.selected = Some(owner.key.clone());
        self.pending = false;
        next.context = self;
        Ok(next)
    }
}

impl Desk {
    pub fn choose_owner(&mut self, slot: usize, remember: bool) -> Result<()> {
        if self.dirty() {
            return Err("Save the scene before changing the preview owner".into());
        }
        let profile = match self.player.quality {
            DeviceTier::Desktop => Profile::Desktop,
            DeviceTier::MobileCompute => Profile::MobileCompute,
            DeviceTier::MobileCpu => Profile::MobileCpu,
        };
        *self = self.context.clone().open(slot, Some(profile), remember)?;
        Ok(())
    }
    pub fn choose_by_name(&mut self, key: &str) -> Result<()> {
        let index = self
            .context
            .choices
            .iter()
            .position(|v| v.key == key)
            .ok_or_else(|| {
                format!(
                    "Use stage-context with a listed scene#instance: {:?}",
                    self.context
                        .choices
                        .iter()
                        .map(|v| &v.key)
                        .collect::<Vec<_>>()
                )
            })?;
        self.choose_owner(index, false)
    }
    pub fn show_owners(&mut self) -> Result<()> {
        if self.dirty() {
            return Err("Save changes before selecting a different owner".into());
        }
        let i = self.cast().ok_or("Select a shared skill")?;
        let key = &self.scene().casts[i].skill;
        if !key.ends_with(".xrskill") {
            return Err("Choose a saved skill to see its references".into());
        }
        let path = self.doc.get().resolve(&self.root, key)?;
        let base = if path == self.context.skill {
            &self.context.scope
        } else {
            &self.root
        };
        self.context = Context::discover(&path, base, self.tick())?;
        if self.context.choices.is_empty() {
            return Err("No saved stage references this skill".into());
        }
        self.context.tick = self.tick();
        self.context.pending = true;
        Ok(())
    }
    pub fn require_owner(&self) -> Result<()> {
        if self.context.pending {
            return Err(
                "Choose a scene and instance before editing or exporting this shared skill".into(),
            );
        }
        Ok(())
    }
}
