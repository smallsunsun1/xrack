//! Cooperative ownership for authenticated rooms sharing a trusted local directory.
//! A separate, stable lock inode survives atomic replacement of the state file.
use super::{NetId, World, invalid};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use xrack_ecs::Component;

const MAX_STATE: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    version: u8,
    id: NetId,
    epoch: u64,
    state: T,
}
struct Lease<T> {
    _lock: File,
    path: PathBuf,
    epoch: u64,
    saved: Option<T>,
    first: bool,
}
pub(super) trait Handoff: Send {
    fn replica_status(&self) -> Option<ReplicaStatus> {
        None
    }
    fn acquire(&mut self, id: NetId) -> io::Result<bool>;
    fn restore(&self, world: &mut World, id: NetId) -> io::Result<()>;
    fn checkpoint(&mut self, world: &World) -> io::Result<()>;
    fn release(&mut self, id: NetId) -> io::Result<()>;
}
pub(super) struct Directory<T> {
    root: PathBuf,
    active: BTreeMap<NetId, Lease<T>>,
}
impl<T> Directory<T> {
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            root: dir.canonicalize()?,
            active: BTreeMap::new(),
        })
    }
}
impl<T: Component + Serialize + DeserializeOwned + Clone + PartialEq> Handoff for Directory<T> {
    fn acquire(&mut self, id: NetId) -> io::Result<bool> {
        if self.active.contains_key(&id) {
            return Ok(false);
        }
        let path = self.root.join(format!("{}.json", id.0));
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(false),
            Err(TryLockError::Error(e)) => return Err(e),
        }
        let (epoch, saved) = match File::open(&path) {
            Ok(f) => {
                let mut bytes = vec![];
                f.take(MAX_STATE as u64 + 1).read_to_end(&mut bytes)?;
                if bytes.len() > MAX_STATE {
                    return Err(invalid("oversized player checkpoint"));
                }
                let record: Record<T> = serde_json::from_slice(&bytes)?;
                if record.version != 1 || record.id != id || record.epoch == 0 {
                    return Err(invalid("incompatible player checkpoint"));
                }
                let epoch = record
                    .epoch
                    .checked_add(1)
                    .ok_or_else(|| invalid("player epoch exhausted"))?;
                (epoch, Some(record.state))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (1, None),
            Err(e) => return Err(e),
        };
        self.active.insert(
            id,
            Lease {
                _lock: lock,
                path,
                epoch,
                saved,
                first: true,
            },
        );
        Ok(true)
    }
    fn restore(&self, world: &mut World, id: NetId) -> io::Result<()> {
        restore_state(world, id, &self.active[&id].saved)
    }
    fn checkpoint(&mut self, world: &World) -> io::Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for (_, id, state) in world.join::<NetId, T>() {
            let Some(lease) = self.active.get_mut(id) else {
                continue;
            };
            if !seen.insert(*id) {
                return Err(invalid("duplicate player checkpoint"));
            }
            lease.save(id, state)?;
        }
        if seen.len() != self.active.len() {
            return Err(invalid("player disappeared before checkpoint"));
        }
        Ok(())
    }
    fn release(&mut self, id: NetId) -> io::Result<()> {
        self.active.remove(&id);
        Ok(())
    }
}

mod remote;
pub(super) use remote::{Cluster, Remote};
pub use remote::{Coordinator, Replica, ReplicaStatus};

fn restore_state<T: Component + Clone>(
    world: &mut World,
    id: NetId,
    saved: &Option<T>,
) -> io::Result<()> {
    let mut matches = world.query::<NetId>().filter(|(_, key)| **key == id);
    let (entity, _) = matches
        .next()
        .ok_or_else(|| invalid("missing player entity"))?;
    if matches.next().is_some() {
        return Err(invalid("duplicate player entity"));
    }
    drop(matches);
    let state = world
        .get_mut::<T>(entity)
        .ok_or_else(|| invalid("missing player state component"))?;
    if let Some(saved) = saved {
        state.clone_from(saved);
    }
    Ok(())
}

impl<T: Clone + Serialize + PartialEq> Lease<T> {
    fn save(&mut self, id: &NetId, state: &T) -> io::Result<()> {
        let lease = self;
        if !lease.first && lease.saved.as_ref() == Some(state) {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&Record {
            id: *id,
            version: 1,
            epoch: lease.epoch,
            state,
        })?;
        if bytes.len() > MAX_STATE {
            return Err(invalid("oversized player checkpoint"));
        }
        let stage = lease.path.with_extension("next");
        // Only this owner can leave a staging file behind after a crash.
        match fs::remove_file(&stage) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let mut out = File::create_new(&stage)?;
        out.write_all(&bytes)?;
        out.sync_data()?;
        drop(out);
        fs::rename(stage, &lease.path)?;
        #[cfg(unix)]
        if let Some(dir) = lease.path.parent() {
            File::open(dir)?.sync_all()?;
        }
        lease.saved = Some(state.clone());
        lease.first = false;

        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::super::Position;
    use super::*;
    #[test]
    fn handoff_records_require_matching_version_identity_and_epoch() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("xrack-lease-{}", std::process::id()));
        fs::create_dir(&root)?;
        let mut dir = Directory::<Position>::open(&root)?;
        let path = root.join("1.json");
        let id = NetId(1);
        for (version, player, epoch) in [(0, 1, 1), (1, 2, 1), (1, 1, 0), (1, 1, u64::MAX)] {
            fs::write(
                &path,
                serde_json::to_vec(&Record {
                    version,
                    id: NetId(player),
                    epoch,
                    state: Position::default(),
                })?,
            )?;
            assert!(dir.acquire(id).is_err());
        }
        fs::write(&path, vec![0; MAX_STATE + 1])?;
        assert!(dir.acquire(id).is_err());
        fs::remove_file(&path)?;
        let mut world = World::default();
        world.spawn((id, Position([9, 5])));
        for epoch in 1..=3 {
            assert!(dir.acquire(id)?);
            assert!(!dir.acquire(id)?);
            dir.checkpoint(&world)?;
            dir.release(id)?;
            let current: Record<Position> = serde_json::from_slice(&fs::read(&path)?)?;
            assert_eq!(current.epoch, epoch);
            assert_eq!(current.state, Position([9, 5]));
        }
        fs::remove_dir_all(&root)
    }
}
