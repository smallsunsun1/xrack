//! Versioned, validated asset publications share unchanged content blocks. Clients
//! request numerical file and chunk indices, never file-system paths.
pub(super) mod upload;
use super::*;
use crate::scenes::SceneCatalog;
use crate::transport::Packet;
use serde::{Deserialize, Serialize};
pub(super) const PROJECT: u8 = 40;
pub(super) const SUBSCRIBE: u8 = 41;
pub(super) const FETCH: u8 = 42;
const CONTENT: u8 = 43;
pub(super) const REVISION: u8 = 44;
pub(super) const REQUEST: u8 = 45;
pub(super) const PART: u8 = 46;
use sha2::{Digest, Sha256};
use std::sync::Arc;
type Hash = [u8; 32];
fn hash(data: &[u8]) -> Hash {
    Sha256::digest(data).into()
}

const BLOCK: usize = 256 * 1024;
pub const MAX_PROJECT_BYTES: usize = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u32,
    entry: usize,
    scenes: Vec<String>,
    files: Vec<(String, usize)>,
    generation: u64,
    hashes: Vec<Vec<Hash>>,
}
fn check(c: &Catalog) -> io::Result<()> {
    if c.version != 2
        || c.generation == 0
        || c.hashes.len() != c.files.len()
        || c.scenes.len() > crate::scenes::MAX_SCENES
        || c.entry >= c.scenes.len()
        || c.files.len() > 4096
    {
        return Err(invalid("invalid shared project catalog"));
    }
    let mut remaining = MAX_PROJECT_BYTES;
    let mut seen = std::collections::BTreeSet::new();
    for ((key, size), hashes) in c.files.iter().zip(&c.hashes) {
        if size.div_ceil(BLOCK) != hashes.len() {
            return Err(invalid("invalid asset page count"));
        }
        if !(key == "assets.json" || key.starts_with("assets/"))
            || key.len() > 1024
            || key.contains(['\\', ':', '\0'])
            || key
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
            || !seen.insert(key)
        {
            return Err(invalid("invalid published asset name"));
        }
        remaining = remaining
            .checked_sub(*size)
            .ok_or_else(|| invalid("shared project too large"))?;
    }
    Ok(())
}

pub(super) struct Publication {
    pub header: Vec<u8>,
    files: Vec<Arc<[u8]>>,
    catalog: Catalog,
}
impl Publication {
    pub fn new(scenes: &SceneCatalog, files: BTreeMap<String, Vec<u8>>) -> io::Result<Self> {
        let catalog = Catalog {
            version: 2,
            generation: 1,
            hashes: files
                .values()
                .map(|f| f.chunks(BLOCK).map(hash).collect())
                .collect(),
            entry: scenes.entry(),
            scenes: scenes.names().to_owned(),
            files: files.iter().map(|(k, v)| (k.clone(), v.len())).collect(),
        };
        check(&catalog)?;
        let header = serde_json::to_vec(&catalog)?;
        if header.len() > MAP_PACKET {
            return Err(invalid("oversized project catalog"));
        }
        Ok(Self {
            header,
            catalog,
            files: files.into_values().map(Arc::from).collect(),
        })
    }
    pub fn chunk(&self, request: &[u8]) -> Option<&[u8]> {
        let (index, part): (usize, usize) = serde_json::from_slice(request).ok()?;
        self.files.get(index)?.chunks(BLOCK).nth(part)
    }
}
impl DocumentServer {
    pub async fn project(
        addr: SocketAddr,
        limit: usize,
        dir: &Path,
        scenes: &SceneCatalog,
        files: BTreeMap<String, Vec<u8>>,
        reg: &Registry,
    ) -> io::Result<Self> {
        let root = dir.canonicalize()?;
        let publication = Publication::new(scenes, files)?;
        let mut docs = vec![];
        for i in 0..scenes.names().len() {
            let path = root.join(scenes.file(i)?);
            if path.canonicalize()? != path {
                return Err(invalid("scene outside project"));
            }
            docs.push(Document::open(&path, reg)?);
        }
        Ok(Self {
            listener: Listener::bind(addr, limit, MAP_PACKET).await?,
            docs,
            active: Default::default(),
            reservations: Default::default(),
            boot: Default::default(),
            uploads: None,
            publication: Some(Arc::new(publication)),
            entry: scenes.entry(),
        })
    }
    pub fn documents(&self) -> impl Iterator<Item = &WorldMap> {
        self.docs.iter().map(|doc| &doc.map)
    }
}
pub(super) async fn receive(channel: &mut Channel) -> io::Result<Packet> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(packet) = channel.receive()? {
                return Ok::<_, io::Error>(packet);
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await?
}

impl Collaborator {
    /// Join the entry scene or a named scene and fetch the same asset snapshot.
    pub async fn subscribe(mut channel: Channel, scene: Option<&str>) -> io::Result<Self> {
        let mut hello = receive(&mut channel).await?;
        let mut assets = AssetStore::default();
        let mut name = None;
        if hello.kind == PROJECT {
            let catalog: Catalog = serde_json::from_slice(&hello.bytes)?;
            check(&catalog)?;
            let index = match scene {
                None => catalog.entry,
                Some(key) => catalog
                    .scenes
                    .iter()
                    .position(|v| v == key)
                    .ok_or_else(|| invalid("scene is not in the published catalog"))?,
            };
            name = Some(catalog.scenes[index].clone());
            for (i, (file, size)) in catalog.files.iter().cloned().enumerate() {
                let mut bytes = Vec::with_capacity(size);
                for chunk in 0..size.div_ceil(BLOCK) {
                    channel.send(FETCH, &serde_json::to_vec(&(i, chunk))?)?;
                    let packet = receive(&mut channel).await?;
                    if packet.kind != CONTENT
                        || packet.bytes.len() != (size - bytes.len()).min(BLOCK)
                    {
                        return Err(invalid("invalid shared asset chunk"));
                    }
                    if hash(&packet.bytes) != catalog.hashes[i][chunk] {
                        return Err(invalid("initial asset digest mismatch"));
                    }
                    bytes.extend(packet.bytes);
                }
                assets.ready.insert(file, bytes.into());
            }
            assets.current = Some(catalog);
            channel.send(SUBSCRIBE, &(index as u32).to_le_bytes())?;
            hello = receive(&mut channel).await?;
        } else if scene.is_some() {
            return Err(invalid("a named scene requires a project server"));
        }
        if hello.kind != INITIAL {
            return Err(invalid("expected map authority"));
        }
        let (revision, remote) = decode(&hello.bytes)?;
        Ok(Self {
            channel,
            revision,
            based_on: remote.clone(),
            remote,
            pending: None,
            conflict: None,
            assets,
            scene: name,
            cursors: BTreeMap::new(),
            cells: Vec::new(),
            own: None,
            lease_status: Default::default(),
            outstanding_leases: 0,
            cursor: None,
        })
    }
    pub fn scene_name(&self) -> Option<&str> {
        self.scene.as_deref()
    }
    /// Copy current content for a decoder while retaining the delta base.
    pub fn take_assets(&mut self) -> BTreeMap<String, Vec<u8>> {
        self.assets
            .ready
            .iter()
            .map(|(name, bytes)| (name.clone(), bytes.to_vec()))
            .collect()
    }
}

pub(super) fn serve_chunk(listener: &mut Listener, project: &Publication, id: NetId, data: &[u8]) {
    if let Some(block) = project.chunk(data) {
        listener.send(id, CONTENT, block)
    } else {
        listener.close(id)
    }
}

impl DocumentServer {
    /// Complete validation before calling. An unchanged generation never
    /// invalidates a client cache. Only the block manifest is broadcast.
    pub fn publish(&mut self, files: BTreeMap<String, Vec<u8>>) -> io::Result<bool> {
        let old = self
            .publication
            .as_ref()
            .ok_or_else(|| invalid("standalone map has no assets"))?;
        let catalog = Catalog {
            version: 2,
            generation: old
                .catalog
                .generation
                .checked_add(1)
                .ok_or_else(|| invalid("asset generations exhausted"))?,
            scenes: old.catalog.scenes.clone(),
            entry: old.catalog.entry,
            files: files.iter().map(|(k, v)| (k.clone(), v.len())).collect(),
            hashes: files
                .values()
                .map(|f| f.chunks(BLOCK).map(hash).collect())
                .collect(),
        };
        check(&catalog)?;
        if old.catalog.files == catalog.files && old.catalog.hashes == catalog.hashes {
            return Ok(false);
        }
        let header = serde_json::to_vec(&catalog)?;
        if header.len() > MAP_PACKET {
            return Err(invalid("asset catalog too large"));
        }
        self.install_assets(Arc::new(Publication {
            header,
            catalog,
            files: files.into_values().map(Arc::from).collect(),
        }));
        Ok(true)
    }
    fn install_assets(&mut self, next: Arc<Publication>) {
        for &peer in self.active.keys() {
            self.listener.send(peer, REVISION, &next.header);
        }
        self.publication = Some(next);
    }
}
impl Publication {
    pub(super) fn generation(&self) -> u64 {
        self.catalog.generation
    }
    pub(super) fn serve(&self, listener: &mut Listener, id: NetId, request: &[u8]) {
        let Ok((generation, i, k)) = serde_json::from_slice::<(u64, usize, usize)>(request) else {
            listener.close(id);
            return;
        };
        if generation != self.generation() {
            return;
        }
        let Some(block) = self.files.get(i).and_then(|file| file.chunks(BLOCK).nth(k)) else {
            listener.close(id);
            return;
        };
        let mut bytes = generation.to_le_bytes().to_vec();
        bytes.extend_from_slice(block);
        listener.send(id, PART, &bytes);
    }
}
#[derive(Default)]
pub(super) struct AssetStore {
    ready: BTreeMap<String, Arc<[u8]>>,
    current: Option<Catalog>,
    next: Option<Download>,
    transferred: u64,
    published: bool,
    submitted: bool,
    receipt: Option<io::Result<u64>>,
}
struct Download {
    catalog: Catalog,
    missing: VecDeque<(usize, usize)>,
    files: BTreeMap<String, Arc<[u8]>>,
}
impl AssetStore {
    pub(super) fn downloading(&self) -> bool {
        self.next.is_some()
    }
    pub(super) fn changed(&mut self) -> bool {
        std::mem::take(&mut self.published)
    }
    pub(super) fn receive(
        &mut self,
        channel: &mut Channel,
        kind: u8,
        data: &[u8],
    ) -> io::Result<()> {
        if kind == REVISION {
            let catalog: Catalog = serde_json::from_slice(data)?;
            check(&catalog)?;
            let base = self
                .current
                .as_ref()
                .ok_or_else(|| invalid("unexpected asset update"))?;
            let generation = self
                .next
                .as_ref()
                .map_or(base.generation, |d| d.catalog.generation);
            if catalog.generation <= generation
                || catalog.scenes != base.scenes
                || catalog.entry != base.entry
            {
                return Err(invalid("stale or incompatible resource catalog"));
            }
            let mut old = BTreeMap::new();
            for ((key, _), hashes) in base.files.iter().zip(&base.hashes) {
                for (idx, digest) in hashes.iter().enumerate() {
                    old.insert(*digest, (key, idx));
                }
            }
            let mut files = BTreeMap::new();
            let mut missing = VecDeque::new();
            for (i, (key, size)) in catalog.files.iter().enumerate() {
                if let Some(index) = base.files.binary_search_by(|v| v.0.cmp(key)).ok()
                    && base.hashes[index] == catalog.hashes[i]
                    && base.files[index].1 == *size
                {
                    files.insert(key.clone(), self.ready[key].clone());
                    continue;
                }
                let mut output = vec![0; *size];
                for (k, chunk) in output.chunks_mut(BLOCK).enumerate() {
                    if let Some(&(file, index)) = old.get(&catalog.hashes[i][k]) {
                        let src = &self.ready[file];
                        let bytes = &src[index * BLOCK..src.len().min((index + 1) * BLOCK)];
                        if bytes.len() != chunk.len() {
                            return Err(invalid("reused block length mismatch"));
                        }
                        chunk.copy_from_slice(bytes);
                    } else {
                        missing.push_back((i, k))
                    }
                }
                files.insert(key.clone(), Arc::from(output));
            }
            self.next = Some(Download {
                catalog,
                files,
                missing,
            });
        } else {
            let Some((version, payload)) = data.split_at_checked(8) else {
                return Err(invalid("truncated asset block"));
            };
            let Some(d) = self.next.as_mut() else {
                return Ok(());
            };
            if version != d.catalog.generation.to_le_bytes() {
                return Ok(());
            }
            let (i, k) = d
                .missing
                .pop_front()
                .ok_or_else(|| invalid("unexpected asset data"))?;
            let (key, size) = &d.catalog.files[i];
            if payload.len() != BLOCK.min(*size - k * BLOCK)
                || hash(payload) != d.catalog.hashes[i][k]
            {
                return Err(invalid("invalid asset digest"));
            }
            let file = d
                .files
                .get_mut(key)
                .and_then(Arc::get_mut)
                .ok_or_else(|| invalid("invalid staging buffer"))?;
            file[k * BLOCK..k * BLOCK + payload.len()].copy_from_slice(payload);
            self.transferred += payload.len() as u64;
        }
        if let Some(d) = &self.next
            && let Some(&(i, k)) = d.missing.front()
        {
            return channel.send(REQUEST, &serde_json::to_vec(&(d.catalog.generation, i, k))?);
        }
        if let Some(d) = self.next.take() {
            self.current = Some(d.catalog);
            self.ready = d.files;
            self.published = true;
        }
        Ok(())
    }
}
impl Collaborator {
    pub fn asset_generation(&self) -> u64 {
        self.assets.current.as_ref().map_or(0, |c| c.generation)
    }
    /// Network payload bytes after bootstrap, excluding manifests and framing.
    pub fn asset_delta_bytes(&self) -> u64 {
        self.assets.transferred
    }
    pub fn asset_files(&self) -> &BTreeMap<String, Arc<[u8]>> {
        &self.assets.ready
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asset_revision_only_moves_changed_blocks_and_never_publishes_partial_files() -> io::Result<()>
    {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(async {
                let root =
                    std::env::temp_dir().join(format!("project-delta-{}", std::process::id()));
                std::fs::create_dir(&root)?;
                let initial = WorldMap::new([8, 8], [16, 16])?;
                MapFile::new(root.join("scene.xrscene")).save(&initial)?;
                let reg = Registry::default();
                let key = "assets/tiles.bin".to_string();
                let mut files = BTreeMap::from([
                    (key.clone(), vec![1; 2 * BLOCK + 4]),
                    ("assets/keep".into(), vec![4; 16]),
                ]);
                let mut host = DocumentServer::project(
                    "127.0.0.1:0".parse().unwrap(),
                    2,
                    &root,
                    &SceneCatalog::default(),
                    files.clone(),
                    &reg,
                )
                .await?;
                let addr = host.address()?;
                let join = tokio::spawn(Collaborator::connect(addr));
                let wait = || tokio::time::sleep(Duration::from_millis(2));
                for _ in 0..500 {
                    host.poll(&reg, |_| Ok(()))?;
                    if join.is_finished() {
                        break;
                    }
                    wait().await;
                }
                let mut client = join.await??;
                assert_eq!(client.asset_generation(), 1);
                assert!(!host.publish(files.clone())?);
                files.get_mut(&key).unwrap()[BLOCK + 1] = 23;
                assert!(host.publish(files.clone())?);
                for _ in 0..100 {
                    wait().await;
                    host.poll(&reg, |_| Ok(()))?;
                    if matches!(client.sync(&initial, &reg)?, Update::Assets) {
                        break;
                    }
                    assert_eq!(client.asset_files()[&key][BLOCK + 1], 1);
                }
                assert_eq!(client.asset_delta_bytes(), BLOCK as u64);
                assert_eq!(client.asset_generation(), 2);
                assert_eq!(client.asset_files()[&key].as_ref(), files[&key]);
                // The older response is allowed to arrive after a new manifest.
                files.get_mut(&key).unwrap()[BLOCK] = 33;
                host.publish(files.clone())?;
                wait().await;
                client.sync(&initial, &reg)?;
                files.get_mut(&key).unwrap()[0] = 16;
                files.remove("assets/keep");
                host.publish(files.clone())?;
                for _ in 0..100 {
                    wait().await;
                    host.poll(&reg, |_| Ok(()))?;
                    client.sync(&initial, &reg)?;
                    if client.asset_generation() == 4 {
                        break;
                    }
                    assert_eq!(client.asset_generation(), 2);
                }
                assert_eq!(client.asset_generation(), 4);
                assert_eq!(client.asset_files().len(), 1);
                assert_eq!(client.asset_files()[&key].as_ref(), files[&key]);
                assert_eq!(client.revision(), 1);
                assert!(
                    host.publish(BTreeMap::from([("../secret".into(), vec![1])]))
                        .is_err()
                );
                std::fs::remove_dir_all(root)
            })
    }
}
