use crate::{Access, Descriptor, Failure, OPERATIONS};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub(crate) fn digest_id(bytes: &[u8]) -> String {
    let mut id = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(id, "{byte:02x}");
    }
    id
}

pub struct Workspace {
    pub(crate) root: PathBuf,
    id: String,
    pub(crate) access: Access,
    pub(crate) caller: String,
    pub(crate) tasks: Option<crate::tasks::Registry>,
    pub(crate) parse_cache: Option<crate::language::ParseCache>,
}

impl Workspace {
    pub fn open(path: &Path) -> Result<Self, Failure> {
        let root = path.canonicalize().map_err(Failure::io)?;
        if !root.is_dir() {
            return Err(Failure::invalid("Expected a workspace directory"));
        }
        let id = digest_id(&Sha256::digest(root.as_os_str().as_encoded_bytes()));
        Ok(Self {
            root,
            id,
            access: Access::default(),
            caller: "cli".into(),
            tasks: None,
            parse_cache: None,
        })
    }

    pub fn with_access(mut self, access: Access) -> Self {
        self.access = access;
        self
    }
    pub fn for_mcp(mut self) -> Result<Self, Failure> {
        self.caller = xrack_devtools_bridge::random_id().map_err(Failure::io)?;
        self.parse_cache = Some(Default::default());
        Ok(self)
    }
    pub fn for_mcp_with_state(mut self, state: &Path) -> Result<Self, Failure> {
        self.caller = xrack_devtools_bridge::client_identity(&self.root, state).map_err(|_| {
            Failure::new(
                "DENIED",
                "Use a private, workspace-specific --client-state file outside the workspace",
                4,
            )
        })?;
        self.parse_cache = Some(Default::default());
        Ok(self)
    }
    pub fn with_tasks(mut self, path: Option<&Path>) -> Result<Self, Failure> {
        if let Some(path) = path {
            self.tasks = Some(crate::tasks::Registry::open(path, &self)?);
        }
        Ok(self)
    }

    pub fn enabled(&self, d: &Descriptor) -> bool {
        d.allowed(self.access)
            || d.op == crate::Operation::Tasks
                && self
                    .tasks
                    .as_ref()
                    .is_some_and(|jobs| jobs.supports(d, self.caller != "cli"))
    }
    pub fn operations(&self) -> impl Iterator<Item = &'static Descriptor> + '_ {
        OPERATIONS.iter().filter(|d| self.enabled(d))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn relative(&self, path: &Path) -> Result<String, Failure> {
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| Failure::denied())?;
        Ok(relative
            .to_str()
            .ok_or_else(|| Failure::invalid("Expected a UTF-8 source path"))?
            .replace('\\', "/"))
    }

    pub(crate) fn source(&self, directory: &Path, name: &str) -> Result<PathBuf, Failure> {
        if Path::new(name).extension().is_none_or(|ext| ext != "xr") {
            return Err(Failure::denied());
        }
        let real = self.resolve(directory, name)?;
        if !real.is_file() || real.extension().is_none_or(|ext| ext != "xr") {
            return Err(Failure::denied());
        }
        Ok(real)
    }

    pub(crate) fn resolve(&self, directory: &Path, name: &str) -> Result<PathBuf, Failure> {
        let path = Path::new(name);
        if path.has_root() || name.contains([':', '\\', '\0']) || name.is_empty() {
            return Err(Failure::denied());
        }
        let mut candidate = directory.to_owned();
        for part in path.components() {
            match part {
                std::path::Component::CurDir => continue,
                std::path::Component::ParentDir if candidate != self.root => {
                    candidate.pop();
                }
                std::path::Component::Normal(segment) => candidate.push(segment),
                _ => return Err(Failure::denied()),
            }
            let meta = candidate.symlink_metadata().map_err(Failure::io)?;
            if meta.is_symlink() {
                return Err(Failure::denied());
            }
            #[cfg(windows)]
            if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
                return Err(Failure::denied());
            }
        }
        let real = candidate.canonicalize().map_err(Failure::io)?;
        if !real.starts_with(&self.root) {
            return Err(Failure::denied());
        }
        Ok(real)
    }

    pub(crate) fn describe(&self) -> Value {
        let markers: Vec<_> = [
            "Cargo.toml",
            "BUILD.bazel",
            "MODULE.bazel",
            "ui/main.xr",
            "main.xr",
            "world/game.json",
            "game.json",
        ]
        .into_iter()
        .filter(|name| self.root.join(name).is_file())
        .collect();
        json!({
            "name":self.root.file_name().and_then(|s|s.to_str()).unwrap_or("."),
            "markers":markers,"contractMajor":1,
            "operations":self.operations().map(|op|op.id()).collect::<Vec<_>>(),
            "sourceKinds":["disk"],"liveDiscovery":true,"legacySockets":cfg!(unix),
        })
    }
}
