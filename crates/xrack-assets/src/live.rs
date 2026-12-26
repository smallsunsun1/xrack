//! Opt-in import graphs, content polling and renderer ownership.
use crate::{AssetEvent, AssetHandle, AssetKey, AssetServer, AssetSource, AssetStatus};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    hash::Hasher,
    io::{self, Read},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Retains the entire import graph, including sidecars used by the root.
pub struct AssetGraph<T> {
    handle: AssetHandle<T>,
    root: Rc<T>,
    imports: BTreeMap<String, Rc<T>>,
}
impl<T> AssetGraph<T> {
    pub fn handle(&self) -> &AssetHandle<T> {
        &self.handle
    }
    pub fn root(&self) -> &Rc<T> {
        &self.root
    }
    pub fn get(&self, key: &str) -> Option<&Rc<T>> {
        self.imports.get(key)
    }
}

type Import<T> = dyn Fn(&AssetSource, &BTreeMap<String, Rc<T>>) -> io::Result<(T, usize)>;
struct Watch<T> {
    key: AssetKey<T>,
    graph: RefCell<Rc<AssetGraph<T>>>,
    loader: Box<Import<T>>,
}
/// Old snapshots stay usable when a file is missing or its import fails.
pub struct LiveAsset<T>(Rc<Watch<T>>);
impl<T> LiveAsset<T> {
    pub fn snapshot(&self) -> Rc<AssetGraph<T>> {
        self.0.graph.borrow().clone()
    }
}

/// One token for one submitted use. Only this small, thread-safe object
/// crosses into the queue callback. Dropping it does not mean success.
#[must_use]
pub struct GpuSubmission(Option<Arc<AtomicBool>>);
impl GpuSubmission {
    pub fn complete(mut self) {
        self.0.take();
    }
}
impl Drop for GpuSubmission {
    fn drop(&mut self) {
        if let Some(signal) = self.0.take() {
            signal.store(true, Ordering::Release);
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuOutcome {
    Completed,
    Abandoned,
}

struct Retirement<T> {
    handle: AssetHandle<T>,
    residency: u64,
    abandoned: Arc<AtomicBool>,
}

type Notify = Box<dyn FnOnce(Option<Arc<AtomicBool>>)>;
struct Release {
    id: u64,
    notify: Option<Notify>,
    uses: RefCell<Option<Arc<AtomicBool>>>,
}
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(f) = self.notify.take() {
            f(self.uses.take());
        }
    }
}
/// All owners of one import revision share one residency until final drop.
#[derive(Clone)]
pub struct GpuLease {
    release: Rc<Release>,
}
impl GpuLease {
    pub fn residency(&self) -> u64 {
        self.release.id
    }
    /// Create a receipt after submission and complete it from the backend
    /// callback. No asset or renderer object needs to cross threads.
    pub fn track_submission(&self) -> GpuSubmission {
        let mut uses = self.release.uses.borrow_mut();
        GpuSubmission(Some(
            uses.get_or_insert_with(|| Arc::new(AtomicBool::new(false)))
                .clone(),
        ))
    }
}

pub(crate) struct Watches<T> {
    readers: Vec<Weak<Watch<T>>>,
    files: BTreeMap<PathBuf, Option<u64>>,
    last: Option<Instant>,
    gpu: BTreeMap<(String, u64), Weak<Release>>,
    next_gpu: u64,
    retired: Rc<RefCell<Vec<Retirement<T>>>>,
}
impl<T> Default for Watches<T> {
    fn default() -> Self {
        Self {
            readers: vec![],
            files: BTreeMap::new(),
            last: None,
            gpu: BTreeMap::new(),
            next_gpu: 0,
            retired: Rc::default(),
        }
    }
}
impl<T> Watches<T> {
    pub fn due(&self) -> bool {
        !self.readers.is_empty()
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
    }
}

fn fingerprint(path: &Path) -> io::Result<Option<u64>> {
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Expected regular asset input"));
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let mut data = [0; 16384];
    loop {
        let n = file.read(&mut data)?;
        if n == 0 {
            break;
        }
        hash.write(&data[..n]);
    }
    Ok(Some(hash.finish()))
}

impl<T: Send + 'static> AssetServer<T> {
    /// Loads topologically and pins the dependencies until the graph drops.
    pub fn load_graph(
        &mut self,
        key: &AssetKey<T>,
        load: impl Fn(&AssetSource, &BTreeMap<String, Rc<T>>) -> io::Result<(T, usize)>,
    ) -> io::Result<AssetGraph<T>> {
        let handle = self
            .resolve(key)
            .ok_or_else(|| io::Error::other("Foreign asset key"))?;
        let mut imports = BTreeMap::new();
        for id in self.database().dependency_order(key.key())? {
            let dep = self
                .key(&id)
                .ok_or_else(|| io::Error::other("Missing dependency"))?;
            let value = self.load_now(&dep, |source| load(source, &imports))?;
            imports.insert(id, value);
        }
        let root = imports
            .get(key.key())
            .ok_or_else(|| io::Error::other("Missing root"))?
            .clone();
        self.events
            .send(|| AssetEvent::ReadyWithDependencies(handle.clone()));
        Ok(AssetGraph {
            handle,
            root,
            imports,
        })
    }

    /// Intended for local development. Only explicitly watched inputs are
    /// read from disk. The server checks them on poll, at most four times/s.
    pub fn watch(
        &mut self,
        key: &AssetKey<T>,
        load: impl Fn(&AssetSource, &BTreeMap<String, Rc<T>>) -> io::Result<(T, usize)> + 'static,
    ) -> io::Result<LiveAsset<T>> {
        let graph = self.load_graph(key, &load)?;
        let mut inputs = BTreeMap::new();
        for id in graph.imports.keys() {
            if let Some(source) = self.database().source(id) {
                for file in &source.inputs {
                    if !self.live.files.contains_key(file) && !inputs.contains_key(file) {
                        inputs.insert(file.clone(), fingerprint(file)?);
                    }
                }
            }
        }
        let watch = Rc::new(Watch {
            key: key.clone(),
            graph: RefCell::new(Rc::new(graph)),
            loader: Box::new(load),
        });
        self.live.files.extend(inputs);
        self.live.readers.push(Rc::downgrade(&watch));
        Ok(LiveAsset(watch))
    }

    /// Force an immediate check. Merge shared source invalidations and
    /// publish a replacement only after its complete graph succeeds.
    pub fn poll_files(&mut self) -> Vec<(String, String)> {
        let mut errors = Vec::new();
        self.live.last = Some(Instant::now());
        let readers: Vec<_> = self.live.readers.iter().filter_map(Weak::upgrade).collect();
        if readers.len() != self.live.readers.len() {
            self.live.readers.retain(|w| w.strong_count() != 0);
            let mut active = std::collections::BTreeSet::new();
            for r in &readers {
                for id in r.graph.borrow().imports.keys() {
                    if let Some(source) = self.database().source(id) {
                        active.extend(source.inputs.iter().cloned());
                    }
                }
            }
            self.live.files.retain(|path, _| active.contains(path));
        }
        let mut changed = Vec::new();
        for (path, old) in &self.live.files {
            match fingerprint(path) {
                Ok(new) if *old != new => changed.push((path.clone(), new)),
                Ok(_) => {}
                Err(err) => errors.push((path.display().to_string(), err.to_string())),
            }
        }
        if !changed.is_empty() {
            if let Err(err) = self.invalidate_many(changed.iter().map(|(path, _)| path.as_path())) {
                errors.push((String::new(), err.to_string()));
                return errors;
            }
            self.live.files.extend(changed);
        }
        for r in readers {
            if self.status(r.graph.borrow().handle()) != AssetStatus::Stale {
                continue;
            }
            match self.load_graph(&r.key, &*r.loader) {
                Ok(graph) => {
                    r.graph.replace(Rc::new(graph));
                }
                Err(err) => errors.push((r.key.key().to_owned(), err.to_string())),
            }
        }
        errors
    }

    /// Leases for the same import revision share one last-release notice.
    pub fn gpu_lease(&mut self, handle: &AssetHandle<T>) -> Option<GpuLease> {
        if self.status(handle) != AssetStatus::Ready {
            return None;
        }
        let slot = (handle.key().to_owned(), handle.revision());
        if let Some(token) = self.live.gpu.get(&slot).and_then(Weak::upgrade) {
            return Some(GpuLease { release: token });
        }
        self.live.gpu.retain(|_, x| x.strong_count() != 0);
        let events = self.events.clone();
        let h = handle.clone();
        self.live.next_gpu = self.live.next_gpu.checked_add(1)?;
        let id = self.live.next_gpu;
        let retired = Rc::downgrade(&self.live.retired);
        let token = Rc::new(Release {
            id,
            uses: RefCell::new(None),
            notify: Some(Box::new(move |uses| {
                events.send(|| AssetEvent::GpuReleased(h.clone()));
                if let Some(abandoned) = uses
                    && let Some(retired) = retired.upgrade()
                {
                    retired.borrow_mut().push(Retirement {
                        handle: h,
                        residency: id,
                        abandoned,
                    });
                }
            })),
        });
        self.live.gpu.insert(slot, Rc::downgrade(&token));
        Some(GpuLease { release: token })
    }

    /// Publish on the owning thread. There is one record per released
    /// residency, regardless of frame count or the number of queues.
    pub fn poll_gpu(&mut self) -> usize {
        let mut pending = self.live.retired.borrow_mut();
        let before = pending.len();
        pending.retain_mut(|r| {
            // Exclusive access also synchronizes with the last callback.
            let Some(signal) = Arc::get_mut(&mut r.abandoned) else {
                return true;
            };
            let outcome = if *signal.get_mut() {
                GpuOutcome::Abandoned
            } else {
                GpuOutcome::Completed
            };
            self.events.send(|| AssetEvent::GpuRetired {
                handle: r.handle.clone(),
                residency: r.residency,
                outcome,
            });
            false
        });
        before - pending.len()
    }
    pub fn pending_gpu_retirements(&self) -> usize {
        self.live.retired.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AssetDatabase;
    #[test]
    fn queue_receipts_wait_for_all_owners_and_distinguish_abandonment() -> io::Result<()> {
        let mut db = AssetDatabase::default();
        db.register("mesh", "mesh".into(), Default::default())?;
        let mut server = AssetServer::new(db, 64, 1);
        let key = server.key("mesh").unwrap();
        let graph = server.load_graph(&key, |_, _| Ok(((), 1)))?;
        let mut events = server.subscribe();
        let old = server.gpu_lease(graph.handle()).unwrap();
        let id = old.residency();
        let first = old.track_submission();
        let second = old.track_submission();
        let other = old.clone();
        drop(old);
        first.complete();
        assert_eq!(server.poll_gpu(), 0);
        assert!(events.next().is_none());
        drop(other);
        assert!(matches!(events.next(), Some(AssetEvent::GpuReleased(_))));
        assert_eq!(server.pending_gpu_retirements(), 1);
        assert_eq!(server.poll_gpu(), 0);
        let next = server.gpu_lease(graph.handle()).unwrap();
        let new = next.residency();
        assert_ne!(id, new);
        drop(next.track_submission());
        drop(next);
        server.poll();
        assert!(matches!(events.next(), Some(AssetEvent::GpuReleased(_))));
        assert!(
            matches!(events.next(),Some(AssetEvent::GpuRetired{residency,outcome:GpuOutcome::Abandoned,..}) if residency==new)
        );
        std::thread::spawn(move || second.complete())
            .join()
            .unwrap();
        assert_eq!(server.poll_gpu(), 1);
        assert!(
            matches!(events.next(),Some(AssetEvent::GpuRetired{residency,outcome:GpuOutcome::Completed,..}) if residency==id)
        );
        assert_eq!(server.poll_gpu(), 0);
        assert!(events.next().is_none());
        Ok(())
    }

    #[test]
    fn changed_sidecars_replace_complete_graphs_and_retain_the_last_good_frame() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!(
            "xrack-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root)?;
        let texture = root.join("texture");
        let mesh = root.join("mesh");
        std::fs::write(&texture, "red")?;
        std::fs::write(&mesh, "model")?;
        let mut db = AssetDatabase::default();
        db.register("color", texture.clone(), Default::default())?;
        db.register("mesh", mesh.clone(), [texture.clone()].into())?;
        let mut server = AssetServer::<String>::new(db, 4096, 1);
        let key = server.key("mesh").unwrap();
        let mut events = server.subscribe();
        let live = server.watch(&key, |source, inputs| {
            let mut value = std::fs::read_to_string(&source.file)?;
            if let Some(color) = inputs.get("color") {
                value.push_str(color);
            }
            Ok((value, 32))
        })?;
        let old = live.snapshot();
        assert_eq!(old.root().as_str(), "modelred");
        assert!(matches!(events.next(),Some(AssetEvent::Ready(h)) if h.key()=="color"));
        assert!(matches!(events.next(),Some(AssetEvent::Ready(h)) if h.key()=="mesh"));
        assert!(matches!(
            events.next(),
            Some(AssetEvent::ReadyWithDependencies(_))
        ));
        let one = server.gpu_lease(old.handle()).unwrap();
        let two = server.gpu_lease(old.handle()).unwrap();
        drop(one);
        assert!(events.next().is_none());
        std::fs::write(&texture, "sky")?;
        server.live.last = None;
        assert!(server.poll().is_empty());
        assert_eq!(live.snapshot().root().as_str(), "modelsky");
        assert_eq!(old.root().as_str(), "modelred");
        assert!(server.gpu_lease(old.handle()).is_none());
        drop(two);
        assert_eq!(
            events
                .by_ref()
                .filter(|e| matches!(e,AssetEvent::GpuReleased(h) if h.revision()==1))
                .count(),
            1
        );
        std::fs::remove_file(&texture)?;
        assert_eq!(server.poll_files().len(), 1);
        assert_eq!(live.snapshot().root().as_str(), "modelsky");
        std::fs::write(&texture, "green")?;
        assert!(server.poll_files().is_empty());
        assert_eq!(live.snapshot().root().as_str(), "modelgreen");
        drop(live);
        server.poll_files();
        assert!(server.live.files.is_empty());
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
