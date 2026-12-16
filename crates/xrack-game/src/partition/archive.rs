//! A single atomic journal relative to a sealed, versioned content baseline.
//! Rows are keyed by permanent identity, so moving does not write two cells.
use super::*;
use std::{fs::File, io::Read, path::Path};
const LIMIT: usize = 64 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: u32,
    source: String,
    tick: u64,
    origin: Cell,
    #[serde(default)]
    resources: ComponentData,
    changes: Vec<(PersistentId, Option<Record>)>,
    pinned: BTreeSet<PersistentId>,
}
impl Journal {
    fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > LIMIT {
            return Err(invalid("world delta is too large"));
        }
        let journal: Self = serde_json::from_slice(bytes)?;
        if journal.version != 1 || journal.source.is_empty() || journal.tick == u64::MAX {
            return Err(invalid("invalid world delta header"));
        }
        Ok(journal)
    }
}
impl WorldPartition {
    /// Refresh this key immediately before taking a checkpoint. Unknown
    /// resource keys survive loading in a host with a different plugin set.
    pub fn capture_resource<T: xrack_ecs::Resource + xrack_ecs::Reflect + Default>(
        &mut self,
        w: &World,
        key: &str,
    ) -> io::Result<()> {
        if key.trim().is_empty() || key.len() > 128 {
            return Err(invalid("invalid world resource key"));
        }
        let value = w
            .resource::<T>()
            .ok_or_else(|| invalid("missing world resource"))?;
        let fields = xrack_ecs::Inspection::collect(value).stored;
        T::from_fields(&fields).map_err(io::Error::other)?;
        self.resources.insert(key.into(), fields);
        Ok(())
    }
    pub fn restore_resource<T: xrack_ecs::Resource + xrack_ecs::Reflect + Default>(
        &self,
        w: &mut World,
        key: &str,
    ) -> io::Result<bool> {
        let Some(fields) = self.resources.get(key) else {
            return Ok(false);
        };
        w.insert_resource(T::from_fields(fields).map_err(io::Error::other)?);
        Ok(true)
    }

    /// Call between simulation steps. Live changes and sleeping records share one transaction.
    pub fn checkpoint(&mut self, w: &mut World, reg: &Registry) -> io::Result<Vec<u8>> {
        self.collect(w)?;
        let mut changed = self.dirty.clone();
        changed.extend(self.live.keys().copied());
        let mut changes = Vec::with_capacity(changed.len());
        for id in changed {
            let row = if self.live.contains_key(&id) {
                Some(self.capture(w, reg, id)?)
            } else {
                self.rows.get(&id).cloned()
            };
            if let Some(row) = &row {
                validate(row, reg, self.tick)?;
            }
            changes.push((id, row));
        }
        let bytes = serde_json::to_vec(&Journal {
            version: 1,
            source: self.source.clone(),
            resources: self.resources.clone(),
            tick: self.tick,
            origin: self.origin,
            changes,
            pinned: self.pinned.clone(),
        })?;
        if bytes.len() > LIMIT || self.source.is_empty() || self.tick == u64::MAX {
            return Err(invalid("invalid or oversized world delta"));
        }
        Ok(bytes)
    }

    /// Validate into an independent catalog. Invoke on a newly loaded authored
    /// baseline and swap the world only after successful host reconstruction.
    pub fn restore(&self, reg: &Registry, bytes: &[u8]) -> io::Result<Self> {
        let j = Journal::parse(bytes)?;
        if self.source != j.source
            || self.tick != 0
            || !self.dirty.is_empty()
            || !self.live.is_empty()
        {
            return Err(invalid("expected matching sealed world baseline"));
        }
        let mut next = Self::new(j.source);
        next.resources = j.resources;
        next.rows = self.rows.clone();
        next.cells = self.cells.clone();
        next.tick = j.tick;
        next.origin = j.origin;
        for (id, row) in j.changes {
            if id.0 == 0 || !next.dirty.insert(id) {
                return Err(invalid("invalid or duplicate persistent ID"));
            }
            if let Some(mut row) = row {
                reg.upgrade(&mut row.data).map_err(io::Error::other)?;
                validate(&row, reg, j.tick)?;
                next.put(id, row);
            } else {
                if let Some(old) = next.rows.remove(&id) {
                    next.unlink(old.position.cell, id)
                }
                next.deleted.insert(id);
            }
        }
        if j.pinned.iter().any(|k| !next.rows.contains_key(k)) {
            return Err(invalid("pin points to missing actor"));
        }
        next.pinned = j.pinned;
        Ok(next)
    }
    pub fn write(&mut self, w: &mut World, reg: &Registry, path: &Path) -> io::Result<()> {
        let bytes = self.checkpoint(w, reg)?;
        if path.try_exists()? {
            let mut prev = Vec::new();
            File::open(path)?
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut prev)?;
            if Journal::parse(&prev)?.source != self.source {
                return Err(invalid("different world at destination"));
            }
        }
        crate::save::atomic_write(path, &bytes)
    }
}
fn validate(row: &Record, reg: &Registry, tick: u64) -> io::Result<()> {
    if row
        .velocity
        .is_some_and(|v| v.iter().any(|&n| !f64::from_bits(n).is_finite()))
        || row.last > tick
        || row.position != WorldPosition::new(row.position.cell, row.position.local)?
        || !row.basis.iter().all(|&n| f64::from_bits(n).is_finite())
    {
        return Err(invalid("invalid actor pose or clock"));
    }
    if !row.data.is_empty() {
        let mut scratch = World::new();
        let id = scratch.spawn((row.position,));
        reg.apply(&mut scratch, id, &row.data)
            .map_err(io::Error::other)?;
    }
    Ok(())
}
