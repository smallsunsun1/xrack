//! Append only changed page groups. The commit seal is written after the
//! payload is durable. Readers ignore a torn final append and a later writer
//! can discard that uncommitted suffix while holding the file lock.
use super::*;
use std::{fs::OpenOptions, io::Write, time::SystemTime};

const START: &[u8] = b"XRACK-EDIT ";
const SEAL: &[u8] = b"XRACK-COMMIT\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Version {
    length: u64,
    stamp: u32,
    slots: usize,
}
impl Version {
    pub(super) fn new(length: u64, directory: &[u8], slots: usize) -> Self {
        Self {
            length,
            stamp: Block::new(directory).checksum,
            slots,
        }
    }
    pub(super) fn slot_limit(self) -> usize {
        self.slots
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    base: Version,
    retire: BTreeSet<u64>,
    pages: Vec<ScenePage>,
    next_id: u32,
    slots: usize,
}
fn conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "Scene revision changed. Reopen the cells before saving",
    )
}

impl<R: Read + Seek> SceneArchive<R> {
    pub(super) fn apply_edits(&mut self, length: u64) -> io::Result<()> {
        let mut active: BTreeMap<u64, ScenePage> = BTreeMap::new();
        if self.version.length == length {
            return Ok(());
        }
        for (offset, page) in self.offsets.drain(..).zip(self.index.pages.drain(..)) {
            active.insert(offset, page);
        }
        let mut cursor = self.version.length;
        while cursor < length {
            self.source.seek(SeekFrom::Start(cursor))?;
            let mut line = vec![];
            self.source
                .by_ref()
                .take(INDEX_BYTES as u64)
                .read_until(b'\n', &mut line)?;
            if !line.starts_with(START) {
                if START.starts_with(&line) {
                    break;
                }
                return Err(invalid("Unexpected data after scene archive"));
            }
            if line.last() != Some(&b'\n') {
                if line.len() >= INDEX_BYTES {
                    return Err(invalid("Scene edit header too large"));
                }
                break;
            }
            let header = &line[START.len()..line.len() - 1];
            let (sum, body) = header
                .split_at_checked(8)
                .ok_or_else(|| invalid("Truncated edit header"))?;
            if sum != format!("{:08x}", Block::new(body).checksum).as_bytes() {
                return Err(invalid("Damaged edit directory"));
            }
            let patch: Patch = serde_json::from_slice(body)?;
            if patch.base != self.version
                || patch.slots < self.version.slots
                || patch.slots - self.version.slots > MAX_OBJECTS
                || patch.pages.len() > MAX_OBJECTS
                || patch.next_id == 0
                || self.next_id.is_some_and(|v| v > patch.next_id)
            {
                return Err(invalid("Invalid scene revision"));
            }
            let mut end = cursor + line.len() as u64;
            for page in &patch.pages {
                if !(1..=PAGE_ROWS).contains(&page.count)
                    || !(1..=PAGE_BYTES).contains(&page.block.bytes)
                {
                    return Err(invalid("Invalid changed page"));
                }
                end += page.block.bytes as u64;
            }
            if end + SEAL.len() as u64 > length {
                break;
            }
            self.source.seek(SeekFrom::Start(end))?;
            let mut seal = [0; SEAL.len()];
            self.source.read_exact(&mut seal)?;
            if seal != SEAL {
                return Err(invalid("Invalid scene commit"));
            }
            for old in patch.retire {
                let previous = active
                    .remove(&old)
                    .ok_or_else(|| invalid("Unknown retired page"))?;
                self.count -= previous.count;
            }
            cursor += line.len() as u64;
            for page in patch.pages {
                let offset = cursor;
                cursor += page.block.bytes as u64;
                self.count += page.count;
                active.insert(offset, page);
            }
            if self.count > MAX_OBJECTS {
                return Err(invalid("Too many scene objects"));
            }
            self.next_id = Some(patch.next_id);
            cursor += SEAL.len() as u64;
            self.version = Version::new(cursor, &line, patch.slots);
        }
        let mut entries: Vec<_> = active.into_iter().collect();
        entries.sort_by_key(|(_, p)| p.cell);
        (self.offsets, self.index.pages) = entries.into_iter().unzip();
        Ok(())
    }
}

/// Directory-only checkout estimate. Page bytes exclude shared metadata and assets.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct CellEditPlan {
    pub selected: Vec<Cell>,
    pub dependencies: Vec<Cell>,
    pub pages: usize,
    pub objects: usize,
    pub page_bytes: usize,
}
impl<R: Read + Seek> SceneArchive<R> {
    pub fn plan_edit(&self, requested: &[Cell]) -> io::Result<CellEditPlan> {
        if requested.is_empty() {
            return Err(invalid("Select a cell to edit"));
        }
        let mut edges = BTreeMap::<Cell, BTreeSet<Cell>>::new();
        for page in self.pages() {
            for key in &page.related {
                edges.entry(page.cell).or_default().insert(*key);
                edges.entry(*key).or_default().insert(page.cell);
            }
        }
        let mut cells = BTreeSet::new();
        let mut pending = requested.to_vec();
        while let Some(key) = pending.pop() {
            if cells.insert(key)
                && let Some(neighbors) = edges.get(&key)
            {
                pending.extend(neighbors);
            }
        }

        let selected: BTreeSet<_> = requested.iter().copied().collect();
        let mut plan = CellEditPlan {
            selected: selected.iter().copied().collect(),
            dependencies: cells.difference(&selected).copied().collect(),
            pages: 0,
            objects: 0,
            page_bytes: 0,
        };
        for page in self
            .pages()
            .iter()
            .filter(|page| cells.contains(&page.cell))
        {
            plan.pages += 1;
            plan.objects = plan
                .objects
                .checked_add(page.count)
                .ok_or_else(|| invalid("Too many cell objects"))?;
            plan.page_bytes = plan
                .page_bytes
                .checked_add(page.bytes())
                .ok_or_else(|| invalid("Cell page size overflow"))?;
        }
        Ok(plan)
    }
}

/// A bounded checkout includes the requested cells and any cells needed
/// by the parent hierarchy. A commit can move rows across cell boundaries.
pub struct CellSession {
    cells: Vec<Cell>,
    version: Version,
    observed: (u64, SystemTime),
    slots: BTreeMap<u32, usize>,
    pages: BTreeMap<u64, Vec<u32>>,
    next_id: u32,
    settings: Vec<u8>,
    written: usize,
}
fn stamp(file: &File) -> io::Result<(u64, SystemTime)> {
    let meta = file.metadata()?;
    Ok((meta.len(), meta.modified()?))
}
impl CellSession {
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }
    pub fn last_write_bytes(&self) -> usize {
        self.written
    }
    pub fn resident_pages(&self) -> usize {
        self.pages.len()
    }
    pub fn open(path: &Path, requested: &[Cell]) -> io::Result<(Self, WorldMap)> {
        Self::open_bounded(path, requested, usize::MAX)
    }
    pub fn open_bounded(
        path: &Path,
        requested: &[Cell],
        max_page_bytes: usize,
    ) -> io::Result<(Self, WorldMap)> {
        let mut archive = SceneArchive::open(path)?;
        let plan = archive.plan_edit(requested)?;
        if plan.page_bytes > max_page_bytes {
            return Err(io::Error::other(format!(
                "Checkout needs {} bytes in {} pages including {} dependent cells, exceeding the {} byte budget",
                plan.page_bytes,
                plan.pages,
                plan.dependencies.len(),
                max_page_bytes
            )));
        }
        let cells: BTreeSet<_> = plan.selected.into_iter().chain(plan.dependencies).collect();
        let observed = stamp(archive.source.get_ref())?;
        let bytes = archive.block(archive.metadata, archive.index.metadata)?;
        let mut doc: Document = serde_json::from_slice(&bytes)?;
        if !doc.objects.is_empty() {
            return Err(invalid("Unexpected metadata objects"));
        }
        if let Some(next) = archive.next_id {
            doc.next_id = next;
        }
        let mut rows = vec![];
        let mut pages = BTreeMap::new();
        for i in 0..archive.pages().len() {
            if !cells.contains(&archive.pages()[i].cell) {
                continue;
            }
            let chunk = archive.rows(i)?;
            pages.insert(
                archive.offsets[i],
                chunk.iter().map(|r| r.node.id).collect(),
            );
            rows.extend(chunk);
        }
        rows.sort_by_key(|r| r.slot);
        let mut slots = BTreeMap::new();
        let mut positions = Vec::new();
        let mut last = None;
        for row in rows {
            if last == Some(row.slot) {
                return Err(invalid("Repeated object slot"));
            }
            last = Some(row.slot);
            slots.insert(row.node.id, row.slot);
            positions.push((row.node.id, row.world()?));
            doc.objects.push(row.node);
        }
        doc.settings
            .retain_resident(&slots.keys().copied().collect());
        let next_id = doc.next_id;
        let map = WorldMap::from_document(doc).map_err(|e| {
            invalid(format!(
                "Cell dependencies require a wider selection or a full scene: {e}"
            ))
        })?;
        let poses = map.scene_matrices(|_| 0.)?;
        for (id, pose) in positions {
            if poses
                .world(id)?
                .coefficients()
                .iter()
                .zip(pose.matrix().coefficients())
                .any(|(a, b)| (a - b).abs() > 1e-7 * b.abs().max(1.))
            {
                return Err(invalid("Stale cell transform"));
            }
        }
        let mut baseline = map.document()?;
        baseline.objects.clear();
        let settings = serde_json::to_vec(&baseline)?;
        Ok((
            Self {
                cells: cells.into_iter().collect(),
                version: archive.version,
                observed,
                slots,
                pages,
                next_id,
                settings,
                written: 0,
            },
            map,
        ))
    }
    pub fn check(&self, path: &Path) -> io::Result<()> {
        let file = File::open(path)?;
        if stamp(&file)? != self.observed || SceneArchive::read(file)?.version != self.version {
            return Err(conflict());
        }
        Ok(())
    }
    pub fn save(&mut self, path: &Path, map: &WorldMap) -> io::Result<()> {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        file.try_lock().map_err(io::Error::other)?;
        if stamp(&file)? != self.observed {
            return Err(conflict());
        }
        let mut archive = SceneArchive::read(&file)?;
        if archive.version != self.version {
            return Err(conflict());
        }
        let mut doc = map.document()?;
        let new_next = self.next_id.max(doc.next_id);
        let nodes = std::mem::take(&mut doc.objects);
        doc.next_id = self.next_id;
        if serde_json::to_vec(&doc)? != self.settings {
            return Err(invalid(
                "Open the full scene to edit global settings or template definitions",
            ));
        }
        let poses = map.scene_matrices(|_| 0.)?;
        let mut slots = self.slots.clone();
        let mut next_slot = self.version.slots;
        let mut cells = BTreeMap::new();
        let mut rows = BTreeMap::new();
        for node in nodes {
            let id = node.id;
            if !slots.contains_key(&id) && id < self.next_id {
                return Err(invalid("Object belongs to an unloaded cell"));
            }
            let slot = *slots.entry(id).or_insert_with(|| {
                next_slot += 1;
                next_slot - 1
            });
            let resolved = match node.space {
                Space::Local(_) if node.parent.is_none() && map.scene.parent(id).is_none() => None,
                _ => Some(SceneTransform::from_matrix(poses.world(id)?)?),
            };
            let row = Row {
                slot,
                node,
                resolved,
            };
            cells.insert(id, cell(row.world()?)?);
            rows.insert(id, row);
        }
        let mut patch = Patch {
            base: self.version,
            retire: BTreeSet::new(),
            pages: vec![],
            next_id: new_next,
            slots: next_slot,
        };
        let mut pending = BTreeMap::<Cell, Vec<Row>>::new();
        let mut kept = BTreeMap::new();
        let lookup: BTreeMap<_, _> = archive
            .offsets
            .iter()
            .enumerate()
            .map(|(i, offset)| (*offset, i))
            .collect();
        let anchors = instance_anchors(map);
        let mut active = archive.count;
        for (&offset, ids) in &self.pages {
            let i = *lookup.get(&offset).ok_or_else(conflict)?;
            let old = archive.rows(i)?;
            let mut updated: Vec<_> = ids.iter().filter_map(|id| rows.remove(id)).collect();
            if dependencies(&updated, archive.pages()[i].cell, &cells, &anchors)
                == archive.pages()[i].related
                && serde_json::to_vec(&old)? == serde_json::to_vec(&updated)?
            {
                kept.insert(offset, ids.clone());
            } else {
                patch.retire.insert(offset);
                active -= old.len();
                for row in updated.drain(..) {
                    pending.entry(cells[&row.node.id]).or_default().push(row);
                }
            }
        }
        for (_, row) in rows {
            pending.entry(cells[&row.node.id]).or_default().push(row);
        }
        let mut payload = Vec::new();
        for (key, mut group) in pending {
            group.sort_by_key(|r| r.slot);
            active += group.len();
            for part in group.chunks(PAGE_ROWS) {
                append(part, key, &mut patch.pages, &mut payload, &cells, &anchors)?;
            }
        }
        if active > MAX_OBJECTS {
            return Err(invalid("Too many scene objects"));
        }
        self.written = 0;
        if patch.retire.is_empty() && patch.pages.is_empty() && new_next == self.next_id {
            return Ok(());
        }
        let body = serde_json::to_vec(&patch)?;
        let mut header = START.to_vec();
        write!(header, "{:08x}", Block::new(&body).checksum)?;
        header.extend(body);
        header.push(b'\n');
        let bytes = header.len() + payload.len() + SEAL.len();
        if bytes as u64 + self.version.length > MAX_SCENE_BYTES as u64 || header.len() > INDEX_BYTES
        {
            return Err(invalid(
                "Compact the full scene before saving additional edits",
            ));
        }
        let mut start = 0;
        for page in &patch.pages {
            let end = start + page.bytes();
            let slice: Vec<Row> = serde_json::from_slice(&payload[start..end])?;
            kept.insert(
                self.version.length + header.len() as u64 + start as u64,
                slice.into_iter().map(|r| r.node.id).collect(),
            );
            start = end;
        }
        drop(archive);
        if stamp(&File::open(path)?)? != self.observed {
            return Err(conflict());
        }
        file.set_len(self.version.length)?;
        file.seek(SeekFrom::Start(self.version.length))?;
        let result = (|| -> io::Result<()> {
            file.write_all(&header)?;
            file.write_all(&payload)?;
            file.sync_data()?;
            file.write_all(SEAL)?;
            file.sync_all()
        })();
        if let Err(e) = result {
            file.set_len(self.version.length)?;
            self.observed = stamp(&file)?;
            return Err(e);
        }
        self.version = Version::new(self.version.length + bytes as u64, &header, next_slot);
        self.observed = stamp(&file)?;
        self.next_id = new_next;
        doc.next_id = new_next;
        self.settings = serde_json::to_vec(&doc)?;
        self.cells.extend(cells.values().copied());
        self.cells.sort_unstable();
        self.cells.dedup();
        self.pages = kept;
        self.slots = slots;
        self.written = bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::MapFile;
    #[test]
    fn multi_root_cells_include_peers_and_keep_remote_layer_members() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("resident-prefab-{}.xrscene", std::process::id()));
        let mut map = WorldMap::new_scene()?;
        let a = map.place_3d("post", None, SceneTransform::at([1., 0., 0.]))?;
        let b = map.place_3d("lamp", None, SceneTransform::at([150., 0., 0.]))?;
        let prefab = map.capture_prefab("Gate".into(), &[a, b])?;
        let remote = map.instantiate_3d(prefab, [1300., 0., 0.])?;
        map.scene
            .layers
            .entry("Gates".into())
            .or_default()
            .members
            .extend([b, remote[1]]);
        std::fs::write(&path, encode(&map, map.document()?)?)?;
        let plan = SceneArchive::open(&path)?.plan_edit(&[[1, 0], [1, 0]])?;
        assert_eq!(plan.selected, vec![[1, 0]]);
        assert_eq!(plan.dependencies, vec![[0, 0]]);
        assert_eq!((plan.pages, plan.objects), (2, 2));
        assert!(CellSession::open_bounded(&path, &[[1, 0]], plan.page_bytes - 1).is_err());
        let (mut file, mut local) = MapFile::open_cells_bounded(&path, &[[1, 0]], plan.page_bytes)?;
        assert_eq!(local.objects.len(), 2);
        assert_eq!(local.scene.instances().len(), 1);
        assert_eq!(local.scene.layers["Gates"].members, BTreeSet::from([b]));
        local.set_label(a, "West")?;
        local.translate_3d(&[b], [180., 0., 0.])?;
        file.save(&local)?;
        let (_, shifted) = MapFile::open_cells(&path, &[[0, 0]])?;
        assert_eq!(shifted.objects.len(), 2);
        map.set_label(a, "West")?;
        map.translate_3d(&[b], [180., 0., 0.])?;
        assert_eq!(SceneArchive::open(&path)?.load()?, map);
        std::fs::remove_file(path)
    }
    #[test]
    fn cell_updates_are_bounded_preserve_other_pages_and_detect_races() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("cell-edits-{}.xrscene", std::process::id()));
        let mut map = WorldMap::new_scene()?;
        let root = map.place_3d("base", None, SceneTransform::at([127.25, 1., 0.]))?;
        let child = map.place_3d("arm", Some(root), SceneTransform::at([1., 0., 0.]))?;
        map.place_many_3d(
            (0..4300).map(|n| ("tower", None, SceneTransform::at([-300., 0., f64::from(n)]))),
        )?;
        MapFile::new(&path).save(&map)?;
        let initial = std::fs::read(&path)?;
        let (mut writer, mut local) = MapFile::open_cells(&path, &[[0, 0]])?;
        let (mut other, stale) = MapFile::open_cells(&path, &[[-3, 0]])?;
        assert_eq!(local.objects.len(), 2);
        assert_eq!(writer.cell_session().unwrap().resident_pages(), 2);
        local.translate_3d(&[root], [140., 0., 0.])?;
        writer.save(&local)?;
        let delta = writer.cell_session().unwrap().last_write_bytes();
        assert!(delta > 0 && delta < initial.len() / 50);
        let bytes = std::fs::read(&path)?;
        assert_eq!(&bytes[..initial.len()], initial);
        assert_eq!(WorldMap::from_scene(&bytes[..bytes.len() - 2])?, map);
        let mut active = SceneArchive::open(&path)?;
        assert!(active.read_cell([0, 0])?.is_empty());
        assert_eq!(active.read_cell([2, 0])?.len(), 2);
        assert_eq!(active.load()?.world_pose(child)?.origin().x, 268.25);
        assert_eq!(
            other.save(&stale).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        writer.save(&local)?;
        assert_eq!(writer.cell_session().unwrap().last_write_bytes(), 0);
        local.set_label(child, "Gantry")?;
        let new = local.place_3d("crate", None, SceneTransform::at([-300., 0., 4.]))?;
        writer.save(&local)?;
        assert!(local.remove(root));
        writer.save(&local)?;
        let mut file = MapFile::new(&path);
        let complete = file.load(|_| Ok(()))?;
        assert_eq!(complete.objects.len(), 4302);
        assert_eq!(complete.label(child), Some("Gantry"));
        assert_eq!(complete.world_pose(new)?.origin().x, -300.);
        assert_eq!(complete.world_pose(child)?.origin().x, 268.25);
        assert_eq!(complete.objects[1], map.objects[2]);
        file.save(&complete)?;
        assert_eq!(file.load(|_| Ok(()))?, complete);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
