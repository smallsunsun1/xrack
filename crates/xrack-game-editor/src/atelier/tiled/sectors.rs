//! The editable workspace keeps compressed dirty regions separate from a
//! published read-only catalog. Saving to another directory preserves every
//! unloaded chunk and never writes into the original package.
use super::*;
use std::sync::Arc;

type Bake = (u64, Arc<LightMap>);

/// Shared samples keep undo entries cheap, including across Save As.
#[derive(Clone, Default)]
pub struct LightRevision {
    pages: Vec<Bake>,
    base: Option<Bake>,
    published: Vec<LightSection>,
    file: Option<String>,
}

#[derive(Default)]
pub struct Partitions {
    pages: Vec<Bake>,
    base: Option<Bake>,
    pub(super) source: PathBuf,
    names: BTreeMap<Region, String>,
    modified: BTreeMap<Region, Vec<u8>>,
}
impl Partitions {
    pub(super) fn new(dir: &FsPath, index: &WorldIndex) -> Self {
        Self {
            source: dir.to_owned(),
            names: index.chunks.iter().cloned().collect(),
            ..Default::default()
        }
    }
    pub fn paged(&self) -> bool {
        self.names.len() > 512 || !self.modified.is_empty()
    }
    fn known(&self, key: &Region) -> bool {
        self.modified.contains_key(key) || self.names.contains_key(key)
    }
    fn read_region(&self, key: Region) -> Result<Option<Vec<u8>>> {
        if let Some(v) = self.modified.get(&key) {
            return Ok(Some(v.clone()));
        }
        let Some(name) = self.names.get(&key) else {
            return Ok(None);
        };
        let bytes = read(&self.source.join(name), 262144)?;
        if !xrack_game::asset_id::matches(name, &bytes) {
            return Err("Partition changed outside the editor".into());
        }
        Ok(Some(bytes))
    }
    pub(super) fn publish(&self, map: &WorldMap, dir: &FsPath) -> Result<Vec<(Region, String)>> {
        let keys = self
            .names
            .keys()
            .chain(self.modified.keys())
            .copied()
            .chain(map.regions())
            .collect::<BTreeSet<_>>();
        let mut out = Vec::with_capacity(keys.len());
        for r in keys {
            let data = if map.resident(r) {
                map.encode_chunk(r)?
            } else {
                self.read_region(r)?
                    .ok_or("Partition disappeared during export")?
            };
            out.push((r, blob(dir, "xrchunk", &data)?));
        }
        Ok(out)
    }
}
impl ChunkStore for Partitions {
    fn load(&mut self, key: Region) -> Result<Option<Vec<u8>>> {
        self.read_region(key)
    }
    fn save(&mut self, key: Region, data: &[u8]) -> Result<()> {
        if self
            .names
            .get(&key)
            .is_some_and(|name| xrack_game::asset_id::matches(name, data))
        {
            self.modified.remove(&key);
        } else {
            self.modified.insert(key, data.to_vec());
        }
        Ok(())
    }
}
impl Imported {
    pub(super) fn apply_import_batch(&mut self, edits: Vec<Edit>) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let keys = edits
            .iter()
            .map(|e| Region::locate(e.layer, e.at).0)
            .collect::<BTreeSet<_>>();
        // Reload a partially filled region before applying the next source chunk.
        if self.partitions.paged() || self.map.regions().count() + keys.len() > 1024 {
            self.map.stream(keys, &mut self.partitions)?;
        }
        self.map.transaction(edits)?;
        Ok(())
    }
    pub fn open_window(&mut self, bounds: [Point; 2]) -> Result<()> {
        if !self.partitions.paged() {
            return Ok(());
        }
        let center = std::array::from_fn(|i| (bounds[0][i] + bounds[1][i]) * 0.5);
        let mut visible = self.index.window(center, bounds)?;
        visible.retain(|k| self.partitions.known(k) || self.map.resident(*k));
        if visible.len() > 4096 {
            return Err("Zoom in to edit this region".into());
        }
        self.map.stream(visible, &mut self.partitions)
    }
    pub fn apply_history(&mut self, edits: &[Edit]) -> Result<Vec<Edit>> {
        if self.partitions.paged() {
            let need = edits.iter().map(|e| Region::locate(e.layer, e.at).0);
            self.map.stream(need, &mut self.partitions)?;
        }
        Ok(self.map.transaction(edits.iter().copied())?.previous)
    }
}

impl Imported {
    fn revision(&self) -> Result<WorldIndex> {
        let mut index = self.index.clone();
        index.layout = self.map.layout;
        index.palette = self.map.palette.clone();
        let mut names = self.partitions.names.clone();
        for (&k, bytes) in &self.partitions.modified {
            names.insert(k, format!("{}.xrchunk", digest(bytes)));
        }
        for k in self.map.regions() {
            names.insert(k, format!("{}.xrchunk", digest(&self.map.encode_chunk(k)?)));
        }
        index.chunks = names.into_iter().collect();
        index.light_map = None;
        index.retain_current_pages()?;
        Ok(index)
    }
    pub fn light_revision(&self) -> LightRevision {
        LightRevision {
            pages: self.partitions.pages.clone(),
            base: self.partitions.base.clone(),
            published: self.index.irradiance.clone(),
            file: self.index.light_map.clone(),
        }
    }
    pub fn exchange_lighting(&mut self, other: &mut LightRevision) {
        std::mem::swap(&mut self.partitions.pages, &mut other.pages);
        std::mem::swap(&mut self.partitions.base, &mut other.base);
        std::mem::swap(&mut self.index.irradiance, &mut other.published);
        std::mem::swap(&mut self.index.light_map, &mut other.file);
    }
    pub fn clear_bakes(&mut self, bounds: [Point; 2]) {
        let visible =
            |b: [Point; 2]| (0..2).all(|i| b[0][i] < bounds[1][i] && b[1][i] > bounds[0][i]);
        self.partitions.pages.retain(|p| !visible(p.1.bounds));
        self.index.irradiance.retain(|p| !visible(p.bounds));
        if self
            .partitions
            .base
            .as_ref()
            .is_some_and(|p| visible(p.1.bounds))
        {
            self.partitions.base = None;
            self.index.light_map = None;
        }
    }
    pub fn freeze_base(&mut self, map: LightMap) -> Result<()> {
        map.validate()?;
        let key = self.revision()?.light_key()?;
        self.partitions.base = Some((key, Arc::new(map)));
        self.index.light_map = None;
        Ok(())
    }
    pub(super) fn read_base(&mut self) -> Result<()> {
        if let Some(base) = self
            .index
            .load_light_map(|key| read(&self.partitions.source.join(key), LightMap::MAX_BYTES))?
        {
            self.partitions.base = Some((self.index.light_key()?, Arc::new(base)));
        }
        Ok(())
    }
    pub(super) fn valid_base(&self) -> Result<Option<&LightMap>> {
        let Some((key, page)) = &self.partitions.base else {
            return Ok(None);
        };
        Ok((*key == self.revision()?.light_key()?).then_some(page.as_ref()))
    }
    pub fn freeze_region(&mut self, map: LightMap) -> Result<()> {
        map.validate()?;
        let key = self.revision()?.section_key(map.bounds)?;
        self.partitions.pages.retain(|p| p.1.bounds != map.bounds);
        self.partitions.pages.push((key, Arc::new(map)));
        Ok(())
    }
    pub fn page_count(&self) -> usize {
        self.partitions.pages.len() + self.index.irradiance.len()
    }
    fn stage_pages(&self, index: &mut WorldIndex) -> Result<BTreeMap<String, Vec<u8>>> {
        let mut data = BTreeMap::new();
        let mut source = index.clone();
        source.atlas = self.index.atlas.clone();
        for (key, page) in &self.partitions.pages {
            if *key != source.section_key(page.bounds)? {
                continue;
            }
            index.irradiance.retain(|v| v.bounds != page.bounds);
            let (entry, bytes) = index.page(page)?;
            data.insert(entry.file.clone(), bytes);
            index.irradiance.push(entry);
        }
        Ok(data)
    }
    pub fn preview_pages(&self, bounds: [Point; 2]) -> Result<Option<LightMap>> {
        let base = self.valid_base()?.cloned();
        if self.page_count() == 0 {
            return Ok(base);
        }
        let mut preview = self.revision()?;
        let staged = self.stage_pages(&mut preview)?;
        preview.compose_light(bounds, [100, 39], base, |name| {
            if let Some(bytes) = staged.get(name) {
                Ok(bytes.clone())
            } else {
                read(&self.partitions.source.join(name), LightMap::MAX_BYTES)
            }
        })
    }
    pub(super) fn publish_pages(&self, dir: &FsPath, index: &mut WorldIndex) -> Result<()> {
        index.retain_current_pages()?;
        let staged = self.stage_pages(index)?;
        for s in &index.irradiance {
            let data = if let Some(bytes) = staged.get(&s.file) {
                bytes.clone()
            } else {
                read(&self.partitions.source.join(&s.file), LightMap::MAX_BYTES)?
            };
            index.validate_page(s, &data)?;
            blob(dir, "xrlight", &data)?;
        }
        Ok(())
    }
}
