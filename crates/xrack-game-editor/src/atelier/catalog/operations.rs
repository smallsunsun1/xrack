//! Preview and commit form one revision-checked change set. Large files
//! are streamed into same-directory temporary files. Before images live
//! in a private temporary directory for rollback and explicit undo.
use super::*;
use crate::atelier::{folder, lock_directory};
use serde::Serialize;
use std::io;
use tempfile::{NamedTempFile, TempDir};
use xrack_game::content::digest_reader;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    digest: String,
}
fn error(e: impl ToString) -> String {
    e.to_string()
}
fn stamp(path: &Path) -> Result<Option<Stamp>> {
    let m = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if linked(&m) || !m.is_file() {
        return Err(format!("Expected a regular asset {}", path.display()));
    }
    let file = fs::File::open(path).map_err(error)?;
    Ok(Some(Stamp {
        bytes: m.len(),
        digest: digest_reader(file).map_err(error)?,
    }))
}
fn signature(path: &Path) -> Result<Stamp> {
    stamp(path)?.ok_or_else(|| format!("Missing file {}", path.display()))
}

pub(super) fn location(root: &Path, key: &str) -> Result<PathBuf> {
    if resolve("", key, false)? != key {
        return Err("Use a project-relative asset name".into());
    }
    if linked(&fs::symlink_metadata(root).map_err(error)?)
        || root.canonicalize().map_err(error)? != root
    {
        return Err("Project root changed".into());
    }
    let mut path = root.to_owned();
    for part in key.split('/') {
        if part.starts_with('.')
            || part.ends_with([' ', '.'])
            || part.starts_with("bazel-")
            || matches!(part, "node_modules" | "target")
        {
            return Err(format!("Outside indexed project paths: {key}"));
        }
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) if linked(&m) => return Err(format!("Linked asset path: {key}")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{key}: {e}")),
        }
    }
    Ok(path)
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub enum WriteKind {
    Create,
    Update,
    Reuse,
}
#[derive(Clone, Debug, Serialize)]
pub struct Revision {
    pub key: String,
    pub kind: WriteKind,
    pub bytes: u64,
    pub digest: String,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub files: Vec<Revision>,
    pub affected: BTreeSet<String>,
    pub repairs: BTreeMap<String, BTreeSet<String>>,
    pub warnings: Vec<String>,
    pub written_bytes: u64,
}
impl Summary {
    pub fn changes(&self) -> usize {
        self.files
            .iter()
            .filter(|r| r.kind != WriteKind::Reuse)
            .count()
    }
}
struct Operation {
    key: String,
    before: Option<(Stamp, PathBuf)>,
    after: Stamp,
    prepared: PathBuf,
    manifest: bool,
}
impl Operation {
    fn expected(&self, forward: bool) -> Option<&Stamp> {
        if forward {
            self.before.as_ref().map(|p| &p.0)
        } else {
            Some(&self.after)
        }
    }
    fn input(&self, forward: bool) -> Option<&Path> {
        if forward {
            Some(&self.prepared)
        } else {
            self.before.as_ref().map(|p| p.1.as_path())
        }
    }
}
pub struct Transaction {
    root: PathBuf,
    existing_users: BTreeMap<String, BTreeSet<String>>,
    spool: TempDir,
    pub(super) summary: Summary,
    rules: BTreeMap<PathBuf, Stamp>,
    targets: BTreeMap<String, (String, Stamp)>,
    absent: BTreeSet<String>,
    files: Vec<Operation>,
    created: Vec<PathBuf>,
    applied: bool,
    blocked: bool,
}
impl Transaction {
    pub(super) fn new(index: &Index) -> Result<Self> {
        Ok(Self {
            root: index.root.clone(),
            existing_users: index
                .entries
                .iter()
                .filter(|(_, v)| v.missing)
                .map(|(k, e)| (k.clone(), e.users.clone()))
                .collect(),
            spool: tempfile::tempdir().map_err(error)?,
            summary: Summary::default(),
            rules: BTreeMap::new(),
            targets: BTreeMap::new(),
            absent: BTreeSet::new(),
            files: vec![],
            created: vec![],
            applied: false,
            blocked: false,
        })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn applied(&self) -> bool {
        self.applied
    }
    pub fn summary(&self) -> &Summary {
        &self.summary
    }
    pub(super) fn watch(&mut self, index: &Index, key: &str) -> Result<PathBuf> {
        let path = index.unchanged(key)?;
        if !self.rules.contains_key(&path) {
            self.rules.insert(path.clone(), signature(&path)?);
        }
        Ok(path)
    }
    pub(super) fn identity(&self, file: &Path) -> Result<&str> {
        self.rules
            .get(file)
            .map(|s| s.digest.as_str())
            .ok_or_else(|| "Untracked source".into())
    }
    pub(super) fn expect_link(&mut self, owner: &str, target: &str) {
        self.summary
            .repairs
            .entry(owner.into())
            .or_default()
            .insert(target.into());
    }
    pub(super) fn revise(&mut self, key: &str, original: &[u8], rewritten: &[u8]) -> Result<()> {
        self.write(key, rewritten, true)?;
        let expected = xrack_game::content::digest(original);
        if !self.files.last().is_some_and(|v| {
            v.key == key && v.before.as_ref().is_some_and(|p| p.0.digest == expected)
        }) {
            return Err(format!("{key} changed during repair"));
        }
        Ok(())
    }
    pub(super) fn missing(&mut self, key: &str) {
        self.absent.insert(key.into());
    }
    pub(super) fn write(&mut self, key: &str, data: &[u8], replace: bool) -> Result<()> {
        let id = self.files.len();
        let path = self.spool.path().join(format!("draft-{id}"));
        fs::write(&path, data).map_err(error)?;
        self.copy(key, &path, replace)
    }
    pub(super) fn copy(&mut self, key: &str, source: &Path, replace: bool) -> Result<()> {
        let dst = location(&self.root, key)?;
        let after = match self.rules.get(source) {
            Some(s) => s.clone(),
            None => signature(source)?,
        };
        let folded = key.to_lowercase();
        if let Some((other, record)) = self.targets.get(&folded) {
            if other == key && *record == after {
                return Ok(());
            }
            return Err(format!("Two assets compete for {key}"));
        }
        self.targets.insert(folded, (key.into(), after.clone()));
        let current = stamp(&dst)?;
        let kind = match current.as_ref() {
            None => WriteKind::Create,
            Some(s) if *s == after => WriteKind::Reuse,
            Some(_) if replace => WriteKind::Update,
            Some(_) => {
                return Err(format!(
                    "{key} already has different content. Import to a new folder."
                ));
            }
        };
        self.summary.files.push(Revision {
            key: key.into(),
            kind: kind.clone(),
            bytes: after.bytes,
            digest: after.digest.clone(),
        });
        if kind == WriteKind::Reuse {
            self.rules.insert(dst, after);
            return Ok(());
        }
        let before = if let Some(s) = current {
            let backup = self
                .spool
                .path()
                .join(format!("saved-{}", self.files.len()));
            fs::copy(&dst, &backup).map_err(error)?;
            if signature(&backup)? != s {
                return Err(format!("{key} changed during preview"));
            }
            Some((s, backup))
        } else {
            None
        };
        self.summary.written_bytes = self
            .summary
            .written_bytes
            .checked_add(after.bytes)
            .ok_or("Asset size overflow")?;
        let manifest = references::manifest(&extension(key));
        self.files.push(Operation {
            key: key.into(),
            before,
            after,
            prepared: source.into(),
            manifest,
        });
        Ok(())
    }
    fn check_rules(&self) -> Result<()> {
        for file in &self.absent {
            if location(&self.root, file)?.try_exists().map_err(error)? {
                return Err(format!("{file} reappeared. Refresh the repair preview."));
            }
        }
        for (path, s) in &self.rules {
            if stamp(path)?.as_ref() != Some(s) {
                return Err(format!("Source changed: {}", path.display()));
            }
        }
        Ok(())
    }
    fn check_file(&self, n: usize, forward: bool) -> Result<PathBuf> {
        let item = &self.files[n];
        let path = location(&self.root, &item.key)?;
        if stamp(&path)?.as_ref() != item.expected(forward) {
            return Err(format!(
                "{} changed after preview. Refresh before writing.",
                item.key
            ));
        }
        Ok(path)
    }
    fn prepare_dirs(&mut self, dirs: &BTreeSet<PathBuf>) -> Result<()> {
        for dir in dirs {
            let mut path = self.root.clone();
            for part in dir.strip_prefix(&self.root).map_err(error)?.components() {
                path.push(part);
                match fs::create_dir(&path) {
                    Ok(()) => self.created.push(path.clone()),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(error(e)),
                }
                let m = fs::symlink_metadata(&path).map_err(error)?;
                if !m.is_dir() || linked(&m) {
                    return Err("Asset directory was replaced".into());
                }
            }
        }
        Ok(())
    }
    fn stage(&self, n: usize, forward: bool) -> Result<Option<NamedTempFile>> {
        let op = &self.files[n];
        let Some(src) = op.input(forward) else {
            return Ok(None);
        };
        let dst = location(&self.root, &op.key)?;
        let mut tmp = NamedTempFile::new_in(folder(&dst)).map_err(error)?;
        io::copy(&mut fs::File::open(src).map_err(error)?, tmp.as_file_mut()).map_err(error)?;
        tmp.as_file().sync_all().map_err(error)?;
        if Some(&signature(tmp.path())?) != op.expected(!forward) {
            return Err(format!("Stale source for {}", op.key));
        }
        Ok(Some(tmp))
    }
    fn publish(&self, n: usize, forward: bool, tmp: Option<NamedTempFile>) -> Result<()> {
        let dst = self.check_file(n, forward)?;
        if let Some(file) = tmp {
            if self.files[n].expected(forward).is_some() {
                file.persist(&dst).map_err(error)?;
            } else {
                file.persist_noclobber(&dst).map_err(error)?;
            }
        } else {
            fs::remove_file(&dst).map_err(error)?;
        }
        Ok(())
    }
    fn run(&mut self, forward: bool, mut progress: impl FnMut(usize) -> Result<()>) -> Result<()> {
        if self.blocked || self.applied == forward {
            return Err("Change set is no longer applicable".into());
        }
        let mut dirs = BTreeSet::new();
        for n in 0..self.files.len() {
            dirs.insert(folder(&self.check_file(n, forward)?).to_path_buf());
        }
        if forward {
            self.check_rules()?;
            self.prepare_dirs(&dirs)?;
        } else {
            // A new reference from a third document must not be stranded by undo.
            let index = Index::scan(&self.root, None)?;
            let ours = self
                .files
                .iter()
                .map(|item| item.key.as_str())
                .collect::<BTreeSet<_>>();
            for op in &self.files {
                if op.before.is_none()
                    && index.entries.get(&op.key).is_some_and(|e| {
                        e.users.iter().any(|u| {
                            !ours.contains(u.as_str())
                                && !self
                                    .existing_users
                                    .get(&op.key)
                                    .is_some_and(|old| old.contains(u))
                        })
                    })
                {
                    return Err(format!("A new document now uses {}", op.key));
                }
            }
        }
        let _locks = dirs
            .iter()
            .map(|p| lock_directory(p))
            .collect::<Result<Vec<_>>>()?;
        let mut order = (0..self.files.len()).collect::<Vec<_>>();
        order.sort_by_key(|n| self.files[*n].manifest);
        if !forward {
            order.reverse();
        }
        let mut pending = Vec::new();
        for &n in &order {
            pending.push((n, self.stage(n, forward)?));
            progress(pending.len())?;
        }
        let mut written = Vec::new();
        let attempt = (|| {
            for (n, file) in pending {
                self.publish(n, forward, file)?;
                written.push(n);
            }
            for &n in &written {
                self.check_file(n, !forward)?;
            }
            if forward {
                let index = Index::scan(&self.root, None)?;

                for (owner, links) in &self.summary.repairs {
                    if !index
                        .entries
                        .get(owner)
                        .is_some_and(|e| links.is_subset(&e.dependencies))
                    {
                        return Err(format!("Unresolved dependencies in {owner}"));
                    }
                }
                for key in &self.summary.affected {
                    if let Some(problem) = &index
                        .entries
                        .get(key)
                        .ok_or_else(|| format!("Missing output {key}"))?
                        .problem
                    {
                        return Err(format!("{}: {problem}", key));
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = attempt {
            let mut failed = vec![];
            for &n in written.iter().rev() {
                if self
                    .stage(n, !forward)
                    .and_then(|tmp| self.publish(n, !forward, tmp))
                    .is_err()
                {
                    failed.push(&self.files[n].key);
                }
            }
            if !failed.is_empty() {
                self.blocked = true;
                return Err(format!(
                    "{e}. Could not restore concurrently changed files {failed:?}"
                ));
            }
            return Err(e);
        }
        self.applied = forward;
        Ok(())
    }
    pub fn commit(&mut self, progress: impl FnMut(usize) -> Result<()>) -> Result<()> {
        self.execute(true, progress)
    }
    pub fn undo(&mut self, progress: impl FnMut(usize) -> Result<()>) -> Result<()> {
        self.execute(false, progress)
    }
    fn execute(&mut self, forward: bool, progress: impl FnMut(usize) -> Result<()>) -> Result<()> {
        let result = self.run(forward, progress);
        if !self.applied && !self.blocked {
            for path in self.created.drain(..).rev() {
                if path.starts_with(&self.root) {
                    let _ = fs::remove_dir(path);
                }
            }
        }
        result
    }
}
