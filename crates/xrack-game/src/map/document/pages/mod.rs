//! Seekable UTF-8 scene container. The directory, metadata and each page
//! occupy separate lines. Offsets are derived from bounded record lengths.
//! Rows keep their authoring slot so spatial order never changes object order.
mod edit;
use super::{
    Document, MAX_OBJECTS, MAX_SCENE_BYTES, Node, SceneTransform, Space, TRANSFORM, WorldMap,
    invalid,
};
use crate::partition::{Cell, WorldPosition};
pub use edit::{CellEditPlan, CellSession};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

pub(super) const MAGIC: &[u8] = b"XRACK-CELLS 1\n";
pub(super) const INLINE_OBJECTS: usize = 4096;
pub(super) const INLINE_BYTES: usize = 2 * 1024 * 1024;
const PAGE_ROWS: usize = 256;
const PAGE_BYTES: usize = 4 * 1024 * 1024;
const INDEX_BYTES: usize = 24 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    metadata: Block,
    pages: Vec<ScenePage>,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Block {
    bytes: usize,
    checksum: u32,
}
impl Block {
    fn new(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len(),
            checksum: crate::foliage::page_checksum(bytes),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenePage {
    pub cell: Cell,
    pub count: usize,
    block: Block,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    related: Vec<Cell>,
}
impl ScenePage {
    pub fn bytes(&self) -> usize {
        self.block.bytes
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    slot: usize,
    node: Node,
    // A parent may be in another cell. Cache its resolved result only for
    // nontrivial rows. Full loads always re-evaluate the authoritative TRS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resolved: Option<SceneTransform>,
}
impl Row {
    fn world(&self) -> io::Result<SceneTransform> {
        let world = match (&self.node.space, self.resolved) {
            (_, Some(cached)) => cached,
            (Space::Local(local), None) if self.node.parent.is_none() => *local,
            _ => return Err(invalid("Missing resolved page pose")),
        };
        world.validate()?;
        Ok(world)
    }
}

pub struct CellObject {
    pub id: u32,
    pub parent: Option<u32>,
    pub kind: String,
    pub label: Option<String>,
    pub local: Option<SceneTransform>,
    pub world: SceneTransform,
    pub components: xrack_ecs::ComponentData,
}

fn cell(pose: SceneTransform) -> io::Result<Cell> {
    Ok(WorldPosition::new([0, 0], [pose.x, pose.y, pose.z])?.cell)
}
// Store one edge per member to its instance anchor. The directory stays
// small even when a template has many independent roots in distant cells.
fn instance_anchors(map: &WorldMap) -> BTreeMap<u32, u32> {
    let mut links = BTreeMap::new();
    for group in map.scene.instances() {
        if let Some((&anchor, rest)) = group.members().split_first() {
            links.extend(rest.iter().map(|&id| (id, anchor)));
        }
    }
    links
}
fn dependencies(
    rows: &[Row],
    key: Cell,
    cells: &BTreeMap<u32, Cell>,
    anchors: &BTreeMap<u32, u32>,
) -> Vec<Cell> {
    rows.iter()
        .flat_map(|r| {
            r.node
                .parent
                .into_iter()
                .chain(anchors.get(&r.node.id).copied())
        })
        .filter_map(|id| cells.get(&id).copied())
        .filter(|c| *c != key)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn append(
    rows: &[Row],
    key: Cell,
    pages: &mut Vec<ScenePage>,
    data: &mut Vec<u8>,
    cells: &BTreeMap<u32, Cell>,
    anchors: &BTreeMap<u32, u32>,
) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(rows)?;
    bytes.push(b'\n');
    if bytes.len() > PAGE_BYTES {
        if rows.len() <= 1 {
            return Err(invalid("Scene object exceeds page size"));
        }
        let (a, b) = rows.split_at(rows.len() / 2);
        append(a, key, pages, data, cells, anchors)?;
        return append(b, key, pages, data, cells, anchors);
    }
    if data.len() + bytes.len() > MAX_SCENE_BYTES {
        return Err(invalid("Scene exceeds size limit"));
    }
    pages.push(ScenePage {
        cell: key,
        count: rows.len(),
        block: Block::new(&bytes),
        related: dependencies(rows, key, cells, anchors),
    });
    data.extend(bytes);
    Ok(())
}
pub(super) fn encode(map: &WorldMap, mut doc: Document) -> io::Result<Vec<u8>> {
    let poses = map.scene_matrices(|_| 0.)?;
    let mut groups = BTreeMap::<Cell, Vec<Row>>::new();
    for (slot, node) in std::mem::take(&mut doc.objects).into_iter().enumerate() {
        let resolved = match node.space {
            Space::Local(_) if node.parent.is_none() && map.scene.parent(node.id).is_none() => None,
            _ => Some(SceneTransform::from_matrix(poses.world(node.id)?)?),
        };
        let row = Row {
            slot,
            node,
            resolved,
        };
        groups.entry(cell(row.world()?)?).or_default().push(row);
    }
    let mut data = serde_json::to_vec(&doc)?;
    data.push(b'\n');
    let mut index = Index {
        metadata: Block::new(&data),
        pages: vec![],
    };
    let cells = groups
        .iter()
        .flat_map(|(key, rows)| rows.iter().map(move |r| (r.node.id, *key)))
        .collect();
    let anchors = instance_anchors(map);
    for (key, rows) in groups {
        for part in rows.chunks(PAGE_ROWS) {
            append(part, key, &mut index.pages, &mut data, &cells, &anchors)?;
        }
    }
    let mut output = MAGIC.to_vec();
    serde_json::to_writer(&mut output, &index)?;
    output.push(b'\n');
    if output.len() > INDEX_BYTES || output.len() + data.len() > MAX_SCENE_BYTES {
        return Err(invalid("Scene or page directory exceeds its size limit"));
    }
    output.append(&mut data);
    Ok(output)
}

/// Pinned reader. Opening reads the directory, not the scene or its objects.
/// Use one reader per concurrent stream to avoid sharing a seek cursor.
pub struct SceneArchive<R = File> {
    source: BufReader<R>,
    index: Index,
    metadata: u64,
    offsets: Vec<u64>,
    count: usize,
    version: edit::Version,
    next_id: Option<u32>,
}
impl SceneArchive<File> {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::read(File::open(path)?)
    }
}
impl<R: Read + Seek> SceneArchive<R> {
    pub fn read(mut input: R) -> io::Result<Self> {
        let length = input.seek(SeekFrom::End(0))?;
        if length > MAX_SCENE_BYTES as u64 {
            return Err(invalid("Scene exceeds size limit"));
        }
        input.rewind()?;
        let mut source = BufReader::new(input);
        let mut signature = [0; MAGIC.len()];
        source.read_exact(&mut signature)?;
        if signature != MAGIC {
            return Err(invalid("Expected an indexed XRack scene"));
        }
        let mut line = Vec::new();
        source
            .by_ref()
            .take(INDEX_BYTES as u64)
            .read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(invalid("Truncated or oversized scene directory"));
        }
        let index: Index = serde_json::from_slice(&line)?;
        if index.metadata.bytes == 0
            || index.metadata.bytes > MAX_SCENE_BYTES
            || index.pages.is_empty()
            || index.pages.len() > MAX_OBJECTS
        {
            return Err(invalid("Invalid scene directory"));
        }
        let metadata = source.stream_position()?;
        let mut start = metadata + index.metadata.bytes as u64;
        let mut offsets = Vec::with_capacity(index.pages.len());
        let mut count = 0;
        let mut previous = None;
        for page in &index.pages {
            if !(1..=PAGE_ROWS).contains(&page.count)
                || !(1..=PAGE_BYTES).contains(&page.block.bytes)
                || previous.is_some_and(|last| last > page.cell)
            {
                return Err(invalid("Invalid scene page"));
            }
            previous = Some(page.cell);
            offsets.push(start);
            start += page.block.bytes as u64;
            count += page.count;
        }
        if start > length || count > MAX_OBJECTS {
            return Err(invalid(
                "Scene length or object count does not match the index",
            ));
        }
        let mut archive = Self {
            source,
            index,
            metadata,
            offsets,
            count,
            next_id: None,
            version: edit::Version::new(start, &line, count),
        };
        archive.apply_edits(length)?;
        Ok(archive)
    }
    pub fn pages(&self) -> &[ScenePage] {
        &self.index.pages
    }
    pub fn object_count(&self) -> usize {
        self.count
    }
    fn block(&mut self, start: u64, block: Block) -> io::Result<Vec<u8>> {
        self.source.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![0; block.bytes];
        self.source.read_exact(&mut bytes)?;
        if bytes.last() != Some(&b'\n') || Block::new(&bytes).checksum != block.checksum {
            return Err(invalid(format!("Damaged scene block at byte {start}")));
        }
        Ok(bytes)
    }
    fn rows(&mut self, i: usize) -> io::Result<Vec<Row>> {
        let page = self.index.pages[i].clone();
        let bytes = self.block(self.offsets[i], page.block)?;
        let rows: Vec<Row> = serde_json::from_slice(&bytes)?;
        if rows.len() != page.count {
            return Err(invalid("Page count mismatch"));
        }
        for row in &rows {
            let node = &row.node;
            if row.slot >= self.version.slot_limit()
                || node.id == 0
                || node.parent == Some(node.id)
                || node.kind.trim().is_empty()
                || node.kind.len() > 96
                || node.components.contains_key(TRANSFORM)
                || cell(row.world()?)? != page.cell
            {
                return Err(invalid("Inconsistent scene page object"));
            }
            if let Space::Local(pose) = node.space {
                pose.validate()?;
            }
            crate::authoring::check_data(&node.components)?;
        }
        Ok(rows)
    }
    pub fn read_cell(&mut self, key: Cell) -> io::Result<Vec<CellObject>> {
        let start = self.pages().partition_point(|p| p.cell < key);
        let end = self.pages().partition_point(|p| p.cell <= key);
        let mut result = Vec::new();
        let mut seen = BTreeSet::new();
        for index in start..end {
            for row in self.rows(index)? {
                if !seen.insert(row.node.id) {
                    return Err(invalid("Repeated cell object"));
                }
                let world = row.world()?;
                let Node {
                    id,
                    kind,
                    label,
                    parent,
                    space,
                    components,
                } = row.node;
                let local = match space {
                    Space::Local(local) => Some(local),
                    Space::Point(_) => None,
                };
                result.push(CellObject {
                    id,
                    kind,
                    label,
                    parent,
                    local,
                    world,
                    components,
                });
            }
        }
        Ok(result)
    }
    pub fn load(mut self) -> io::Result<WorldMap> {
        let bytes = self.block(self.metadata, self.index.metadata)?;
        let mut doc: Document = serde_json::from_slice(&bytes)?;
        if let Some(next) = self.next_id {
            doc.next_id = next;
        }
        if !doc.objects.is_empty() {
            return Err(invalid("Duplicate inline scene rows"));
        }
        let mut rows = Vec::with_capacity(self.count);
        for i in 0..self.pages().len() {
            rows.extend(self.rows(i)?);
        }
        rows.sort_unstable_by_key(|r| r.slot);
        let mut expected = Vec::with_capacity(rows.len());
        let mut previous = None;
        for row in rows {
            if previous == Some(row.slot) {
                return Err(invalid("Invalid or repeated scene slot"));
            }
            previous = Some(row.slot);
            expected.push((row.node.id, row.world()?));
            doc.objects.push(row.node);
        }
        let map = WorldMap::from_document(doc)?;
        let poses = map.scene_matrices(|_| 0.)?;
        for (id, world) in expected {
            let actual = poses.world(id)?;
            if world
                .matrix()
                .coefficients()
                .iter()
                .zip(actual.coefficients())
                .any(|(a, b)| (a - b).abs() > 1e-7 * b.abs().max(1.))
            {
                return Err(invalid(format!("Stale spatial index for object #{id}")));
            }
        }
        Ok(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn cells_preserve_authoring_order_and_isolate_corruption() -> io::Result<()> {
        let mut map = WorldMap::new_scene()?;
        let parent = map.place_3d("root", None, SceneTransform::at([127.75, 4., 0.]))?;
        let child = map.place_3d("leaf", Some(parent), SceneTransform::at([0.5, 1., 0.]))?;
        // Fill a single negative cell with many pages and a separate
        // interleaved cell. Cross-cell parents stay independently readable.
        map.place_many_3d((0..12_288).map(|i| {
            let x = if i % 2 == 0 { -257.125 } else { 320.25 };
            (
                "courtyard-tower",
                None,
                SceneTransform::at([x, 0., (i % 32) as f64]),
            )
        }))?;
        let bytes = map.to_scene()?;
        assert!(bytes.len() > 2 * 1024 * 1024);
        if let Some(dir) = std::env::var_os("XRACK_CELL_CAPTURE") {
            std::fs::write(std::path::PathBuf::from(dir).join("scene.xrscene"), &bytes)?;
        }
        let mut reader = SceneArchive::read(Cursor::new(&bytes))?;
        assert_eq!(reader.object_count(), 12290);
        assert!(reader.read_cell([3, 3])?.is_empty());
        assert_eq!(reader.read_cell([-3, 0])?.len(), 6144);
        let leaf = reader.read_cell([1, 0])?;
        assert_eq!(leaf[0].id, child);
        assert_eq!(leaf[0].parent, Some(parent));
        assert_eq!(leaf[0].world.x, 128.25);
        assert_eq!(leaf[0].world.y, 5.);
        assert_eq!(leaf[0].local.unwrap().x, 0.5);
        let offset = reader.offsets[0] as usize;
        assert_eq!(reader.load()?, map);
        let mut corrupted = bytes;
        corrupted[offset] ^= 1;
        let mut local = SceneArchive::read(Cursor::new(&corrupted))?;
        assert_eq!(local.read_cell([1, 0])?[0].id, child);
        assert!(local.read_cell([-3, 0]).is_err());
        assert!(local.load().is_err());
        corrupted.pop();
        assert!(SceneArchive::read(Cursor::new(&corrupted)).is_err());
        Ok(())
    }

    #[test]
    fn world_capture_reprojects_changed_parents_in_one_snapshot() -> io::Result<()> {
        let mut registry = xrack_ecs::Registry::default();
        registry
            .register::<SceneTransform>(TRANSFORM)
            .map_err(io::Error::other)?;
        let mut map = WorldMap::new_scene()?;
        let root = map.place_3d("camp", None, SceneTransform::default())?;
        let leaf = map.place_3d("leaf", Some(root), SceneTransform::at([1., 0., 0.]))?;
        let (mut world, layer) = map.instantiate_world(&registry)?;
        assert_eq!(
            map.capture_world_components(&registry, &world, &layer)?,
            map
        );
        world
            .get_mut::<SceneTransform>(layer.entity(root).unwrap())
            .unwrap()
            .x = 3.125;
        let changed = map.capture_world_components(&registry, &world, &layer)?;
        assert_eq!(changed.world_pose(leaf)?.origin().x, 4.125);
        assert_eq!(
            changed.objects[1].at,
            changed.project_position([4.125, 0., 0.])
        );
        assert_ne!(changed.objects[1].at, map.objects[1].at);
        assert!(
            map.capture_world_components(&registry, &world, &Default::default())
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn failed_bulk_placement_does_not_consume_ids() -> io::Result<()> {
        let mut map = WorldMap::new_scene()?;
        let pose = SceneTransform::default();
        assert!(
            map.place_many_3d([("base", None, pose), ("part", Some(99), pose)])
                .is_err()
        );
        assert!(map.objects.is_empty());
        assert_eq!(map.place_3d("base", None, pose)?, 1);
        assert!(SceneArchive::read(Cursor::new(map.to_scene()?)).is_err());
        Ok(())
    }
}
