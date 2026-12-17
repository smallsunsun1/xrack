//! Local package publishing. Review hashes detect changes; they do not
//! authenticate a publisher. Keep distribution and trust in the host.
use super::*;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Package {
    target: String,
    base: Option<String>,
    manifest: Manifest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hlod: Option<Blob>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub digest: String,
    pub target: String,
    pub base: Option<String>,
    pub cells: usize,
    pub assets: Vec<u32>,
    pub objects: usize,
}
fn review(pkg: &Package, raw: &[u8]) -> io::Result<Review> {
    pkg.manifest.validate()?;
    if let Some(index) = &pkg.hlod {
        index.check()?;
    }
    if pkg.target.trim().is_empty()
        || pkg.target.len() > 128
        || pkg.base.as_ref().is_some_and(|id| !valid_key(id))
    {
        return Err(bad("invalid package"));
    }
    Ok(Review {
        digest: digest(raw),
        target: pkg.target.clone(),
        base: pkg.base.clone(),
        cells: pkg.manifest.cells.len(),
        assets: pkg.manifest.assets.keys().copied().collect(),
        objects: pkg.manifest.cells.iter().map(|e| e.objects.len()).sum(),
    })
}
fn package(dir: &Path) -> io::Result<(Package, Review)> {
    let raw = limited(&dir.join("release.json"), MAX_CHUNK)?;
    let pkg: Package = serde_json::from_slice(&raw)?;
    let result = review(&pkg, &raw)?;
    Ok((pkg, result))
}
impl Edit {
    pub fn bind_geometry(&mut self, id: u32, mesh: Blob) -> io::Result<()> {
        let g = geometry::Geometry::decode(&self.base.cache.read(&mesh)?)?;
        for page in g.pages() {
            self.base.cache.read(page)?;
        }
        self.bind(id, Some(mesh))?;
        self.geometry.insert(id);
        Ok(())
    }
    /// Rebase independent object edits in the same cell. A conflict leaves
    /// the entire pending transaction and the published world intact.
    pub fn rebase(&mut self) -> io::Result<()> {
        let next = Snapshot::open(&self.base.cache.root)?;
        for key in self.assets.keys() {
            if (next.asset(*key), next.manifest.geometry.contains(key))
                != (
                    self.base.asset(*key),
                    self.base.manifest.geometry.contains(key),
                )
            {
                return Err(bad("concurrent asset edit"));
            }
        }
        let index = |v: Vec<Object>| {
            v.into_iter()
                .map(|row| (row.id, row))
                .collect::<BTreeMap<_, _>>()
        };
        let mut changes = BTreeMap::new();
        for (&cell, staged) in &self.cells {
            if next.entry(cell) == self.base.entry(cell) {
                continue;
            }
            let original = index(self.base.read(cell)?);
            let ours = index(staged.clone());
            let mut theirs = index(next.read(cell)?);
            let ids = ours
                .keys()
                .chain(original.keys())
                .copied()
                .collect::<BTreeSet<_>>();
            for id in ids {
                if ours.get(&id) == original.get(&id) {
                    continue;
                }
                if theirs.get(&id) != original.get(&id) && theirs.get(&id) != ours.get(&id) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("conflicting object {}", id.0),
                    ));
                }
                if let Some(row) = ours.get(&id) {
                    theirs.insert(id, row.clone());
                } else {
                    theirs.remove(&id);
                }
            }
            if theirs.len() > MAX_OBJECTS {
                return Err(bad("split oversized cell"));
            }
            changes.insert(cell, theirs.into_values().collect());
        }
        self.base = next;
        self.cells.extend(changes);
        Ok(())
    }
}
impl Snapshot {
    fn closure(&self) -> io::Result<BTreeMap<String, Blob>> {
        let mut files = BTreeMap::new();
        for e in self.cells() {
            files.insert(e.payload.hash.clone(), e.payload.clone());
        }
        for (id, blob) in self.assets() {
            files.insert(blob.hash.clone(), blob.clone());
            if self.manifest.geometry.contains(&id) {
                for page in geometry::Geometry::decode(&self.cache.read(blob)?)?.pages() {
                    files.insert(page.hash.clone(), page.clone());
                }
            }
        }
        Ok(files)
    }
    /// Publish the complete target catalog and only the objects not in base.
    pub fn publish(&self, target: &str, base: Option<&Snapshot>, dir: &Path) -> io::Result<Review> {
        self.publish_impl(target, base, dir, None)
    }
    /// Include the reviewed HLOD index and all of its immutable dependencies.
    /// The base world revision alone cannot guarantee that optional proxy
    /// data was installed, so ship the proxy dependencies with each patch.
    pub fn publish_with_hlod(
        &self,
        target: &str,
        base: Option<&Snapshot>,
        dir: &Path,
        proxies: &hlod::Hlod,
    ) -> io::Result<Review> {
        if !proxies.matches(self) {
            return Err(bad("stale release proxies"));
        }
        self.publish_impl(target, base, dir, Some(proxies))
    }
    fn publish_impl(
        &self,
        target: &str,
        base: Option<&Snapshot>,
        dir: &Path,
        proxies: Option<&hlod::Hlod>,
    ) -> io::Result<Review> {
        let destination = Cache::new(dir);
        let index = if let Some(proxies) = proxies {
            let bytes = serde_json::to_vec(proxies)?;
            hlod::Hlod::decode(self, &bytes)?;
            self.copy_proxies(proxies, |b| {
                destination.store(&self.cache.read(b)?).map(|_| ())
            })?;
            Some(destination.store(&bytes)?)
        } else {
            None
        };
        let package = Package {
            hlod: index,
            target: target.into(),
            base: base
                .map(|s| s.revision.clone().ok_or_else(|| bad("unpublished base")))
                .transpose()?,
            manifest: self.manifest.clone(),
        };
        let raw = serde_json::to_vec(&package)?;
        if raw.len() > MAX_CHUNK {
            return Err(bad("release catalog too large"));
        }
        let review = review(&package, &raw)?;
        let known = base.map(Self::closure).transpose()?.unwrap_or_default();
        for (hash, blob) in self.closure()? {
            if !known.contains_key(&hash) {
                destination.store(&self.cache.read(&blob)?)?;
            }
        }
        replace(&dir.join("release.json"), &raw)?;
        Ok(review)
    }
    fn copy_proxies(
        &self,
        index: &hlod::Hlod,
        mut copy: impl FnMut(&Blob) -> io::Result<()>,
    ) -> io::Result<()> {
        for blob in index.payloads() {
            copy(blob)?;
        }
        for item in index.merged().values() {
            copy(&item.geometry)?;
            copy(&item.atlas)?;
            Texture::decode(&self.cache.read(&item.atlas)?)?;
            let geometry = geometry::Geometry::decode(&self.cache.read(&item.geometry)?)?;
            for page in geometry.pages() {
                copy(page)?;
            }
        }
        for entry in self.cells() {
            for tier in [
                crate::partition::SimulationTier::Reduced,
                crate::partition::SimulationTier::Background,
            ] {
                index.read(self, entry.cell, tier)?;
            }
        }
        Ok(())
    }
    pub fn inspect(dir: &Path) -> io::Result<Review> {
        Ok(package(dir)?.1)
    }
    /// Prepare everything by immutable hash and switch the catalog last.
    pub fn install(dir: &Path, out: &Path, target: &str, accepted: &Review) -> io::Result<Self> {
        let (pkg, current) = package(dir)?;
        if accepted != &current || current.target != target {
            return Err(bad("release changed or target mismatch"));
        }
        let before = Self::open(out)?;
        if before.revision != pkg.base {
            return Err(bad("wrong base revision"));
        }
        let input = Cache::new(dir);
        let output = before.cache.clone();
        let copy = |b: &Blob| -> io::Result<()> {
            if output.read(b).is_err() {
                output.store(&input.read(b)?)?;
            }
            Ok(())
        };
        for id in &pkg.manifest.geometry {
            copy(&pkg.manifest.assets[id])?;
        }
        let raw = serde_json::to_vec(&pkg.manifest)?;
        let staged = Self {
            cache: output.clone(),
            manifest: pkg.manifest,
            revision: Some(digest(&raw)),
        };
        for item in staged.closure()?.values() {
            copy(item)?;
        }
        staged.validate()?;
        let index = if let Some(blob) = &pkg.hlod {
            let bytes = input.read(blob)?;
            let index = hlod::Hlod::decode(&staged, &bytes)?;
            staged.copy_proxies(&index, copy)?;
            Some(bytes)
        } else {
            None
        };
        fs::create_dir_all(out)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(out.join("world.lock"))?;
        lock.lock()?;
        if Self::open(out)?.revision != pkg.base {
            return Err(bad("concurrent installation"));
        }
        if let Some(bytes) = index {
            replace(&hlod::Hlod::installed_path(&staged), &bytes)?;
        }
        replace(&out.join("world.json"), &raw)?;
        Self::open(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_delta_and_merge_independent_objects() -> io::Result<()> {
        let dir = super::super::tests::Scratch::new();
        let root = dir.0.join("world");
        let dest = dir.0.join("console");
        let mut e = Snapshot::open(&root)?.edit();
        e.set(
            [0, 0],
            vec![
                Object::new(PersistentId(1), 1, [0.; 3]),
                Object::new(PersistentId(2), 1, [5.; 3]),
            ],
        )?;
        let base = e.commit()?;
        let full = dir.0.join("full");
        let r = base.publish("desktop", None, &full)?;
        assert!(Snapshot::install(&full, &dest, "mobile", &r).is_err());
        Snapshot::install(&full, &dest, "desktop", &r)?;
        let pos = |x| WorldPosition::new([0, 0], [x, 0., 0.]);
        let mut a = base.edit();
        let mut b = base.edit();
        a.relocate([0, 0], PersistentId(1), pos(1.)?)?;
        b.relocate([0, 0], PersistentId(2), pos(7.)?)?;
        a.commit()?;
        b.rebase()?;
        let latest = b.commit()?;
        let patch = dir.0.join("patch");
        let review = latest.publish("desktop", Some(&base), &patch)?;
        assert!(Snapshot::install(&patch, &dest, "desktop", &r).is_err());
        let new = Snapshot::install(&patch, &dest, "desktop", &review)?;
        assert_eq!(
            new.read([0, 0])?
                .iter()
                .map(|p| p.position[0])
                .collect::<Vec<_>>(),
            [1., 7.]
        );
        assert!(Snapshot::install(&patch, &dest, "desktop", &review).is_err());
        Ok(())
    }
}
