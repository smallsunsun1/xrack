//! Optional authenticated, generation-checked asset edits. The wire carries
//! indices and changed blocks only. No client-supplied filesystem names.
use super::*;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

pub(in crate::collaboration) const LEASE: u8 = 50;
pub(in crate::collaboration) const PUSH: u8 = 47;
pub(in crate::collaboration) const SAVED: u8 = 48;
pub(in crate::collaboration) const DENIED: u8 = 49;

fn patch(generation: u64, index: usize, old: &[u8], new: &[u8]) -> io::Result<Vec<u8>> {
    if new.is_empty() || new.len() > MAX_PROJECT_BYTES || old == new {
        return Err(invalid("empty, oversized or unchanged asset"));
    }
    let mut out = generation.to_le_bytes().to_vec();
    out.extend((index as u32).to_le_bytes());
    out.extend((new.len() as u32).to_le_bytes());
    out.extend(hash(new));
    for (i, chunk) in new.chunks(BLOCK).enumerate() {
        let offset = i * BLOCK;
        if old.get(offset..offset + chunk.len()) == Some(chunk) {
            continue;
        }
        if out.len() + 4 + chunk.len() > MAP_PACKET {
            return Err(invalid("asset delta exceeds packet budget"));
        }
        out.extend((i as u32).to_le_bytes());
        out.extend(chunk);
    }
    Ok(out)
}
fn read<const N: usize>(bytes: &mut &[u8]) -> io::Result<[u8; N]> {
    let (prefix, tail) = bytes
        .split_first_chunk::<N>()
        .ok_or_else(|| invalid("truncated patch"))?;
    *bytes = tail;
    Ok(*prefix)
}

/// A staged replacement for an existing file. Keys always come from the
/// server's publication. Unchanged files are shared with the old snapshot.
pub struct AssetChange {
    old: Arc<Publication>,
    new: Arc<Publication>,
    index: usize,
}
impl AssetChange {
    pub fn key(&self) -> &str {
        &self.old.catalog.files[self.index].0
    }
    pub fn previous(&self) -> &[u8] {
        &self.old.files[self.index]
    }
    pub fn replacement(&self) -> &[u8] {
        &self.new.files[self.index]
    }
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.new
            .catalog
            .files
            .iter()
            .zip(&self.new.files)
            .map(|((k, _), v)| (k.as_str(), v.as_ref()))
    }
    fn decode(old: Arc<Publication>, mut bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAP_PACKET || u64::from_le_bytes(read(&mut bytes)?) != old.generation() {
            return Err(invalid("stale or oversized patch"));
        }
        let index = u32::from_le_bytes(read(&mut bytes)?) as usize;
        let len = u32::from_le_bytes(read(&mut bytes)?) as usize;
        let expected: Hash = read(&mut bytes)?;
        let mut catalog = old.catalog.clone();
        let (key, size) = catalog
            .files
            .get_mut(index)
            .ok_or_else(|| invalid("unknown file index"))?;
        if !key.starts_with("assets/") || len == 0 || len > MAX_PROJECT_BYTES {
            return Err(invalid("only existing asset files may be replaced"));
        }
        *size = len;
        catalog.hashes[index].resize(len.div_ceil(BLOCK), [0; 32]);
        catalog.generation = catalog
            .generation
            .checked_add(1)
            .ok_or_else(|| invalid("asset generations exhausted"))?;
        check(&catalog)?;
        let base = &old.files[index];
        let mut next = Vec::with_capacity(len);
        let mut pending = if bytes.is_empty() {
            None
        } else {
            Some(u32::from_le_bytes(read(&mut bytes)?) as usize)
        };
        for (i, digest) in catalog.hashes[index].iter_mut().enumerate() {
            let start = i * BLOCK;
            let end = (start + BLOCK).min(len);
            let chunk = if pending == Some(i) {
                let (chunk, tail) = bytes
                    .split_at_checked(end - start)
                    .ok_or_else(|| invalid("truncated asset block"))?;
                bytes = tail;
                pending = if bytes.is_empty() {
                    None
                } else {
                    Some(u32::from_le_bytes(read(&mut bytes)?) as usize)
                };
                chunk
            } else {
                base.get(start..end)
                    .ok_or_else(|| invalid("missing asset block"))?
            };
            *digest = hash(chunk);
            next.extend_from_slice(chunk);
        }
        if pending.is_some()
            || !bytes.is_empty()
            || hash(&next) != expected
            || next == base.as_ref()
        {
            return Err(invalid("invalid or redundant delta"));
        }
        let header = serde_json::to_vec(&catalog)?;
        if header.len() > MAP_PACKET {
            return Err(invalid("asset catalog too large"));
        }
        let mut files = old.files.clone();
        files[index] = next.into();
        let new = Arc::new(Publication {
            header,
            catalog,
            files,
        });
        Ok(Self { old, new, index })
    }
}

/// Runs on the authority thread after checking that the original publication
/// and session are still current. Return an error to retain the old version.
pub type AssetCommit = Box<dyn FnOnce() -> io::Result<()> + Send>;
type Prepare = Arc<dyn Fn(&AssetChange) -> io::Result<AssetCommit> + Send + Sync>;
struct Pending {
    owner: Option<NetId>,
    rx: Receiver<io::Result<(AssetChange, AssetCommit)>>,
}
pub(in crate::collaboration) struct Uploads {
    runtime: tokio::runtime::Handle,
    prepare: Prepare,
    pending: Option<Pending>,
    leases: BTreeMap<String, (NetId, std::time::Instant)>,
}
impl DocumentServer {
    /// Enable one staged change at a time. Run validation and import on
    /// Tokio's blocking pool. Asset publication always stays on the host.
    pub fn allow_uploads(
        mut self,
        prepare: impl Fn(&AssetChange) -> io::Result<AssetCommit> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if !self.listener.authenticated() || self.publication.is_none() || self.uploads.is_some() {
            return Err(invalid("asset uploads require an authenticated project"));
        }
        self.uploads = Some(Uploads {
            runtime: tokio::runtime::Handle::try_current().map_err(io::Error::other)?,
            prepare: Arc::new(prepare),
            pending: None,
            leases: Default::default(),
        });
        Ok(self)
    }
    pub fn asset_generation(&self) -> u64 {
        self.publication.as_ref().map_or(0, |p| p.generation())
    }
    /// A reservation and a patch use the same authenticated connection.
    /// The catalog index is interpreted only against its exact generation.
    pub(in crate::collaboration) fn reserve_asset(&mut self, id: NetId, bytes: &[u8]) {
        let allowed = self.listener.can_edit(id);
        let result = (|| -> io::Result<u64> {
            let mut data = bytes;
            let generation = u64::from_le_bytes(read(&mut data)?);
            let index = u32::from_le_bytes(read(&mut data)?) as usize;
            let acquire = match data {
                [0] => false,
                [1] => true,
                _ => return Err(invalid("invalid reservation")),
            };
            if !allowed {
                return Err(invalid("read-only account"));
            }
            let engine = self
                .uploads
                .as_mut()
                .ok_or_else(|| invalid("asset uploads disabled"))?;
            let p = self
                .publication
                .as_ref()
                .filter(|p| p.generation() == generation)
                .ok_or_else(|| invalid("stale project"))?;
            let (key, _) = p
                .catalog
                .files
                .get(index)
                .filter(|(key, _)| key.starts_with("assets/"))
                .ok_or_else(|| invalid("unknown asset"))?;
            let now = std::time::Instant::now();
            engine.leases.retain(|_, (_, until)| *until > now);
            if engine
                .leases
                .get(key)
                .is_some_and(|(owner, _)| *owner != id)
            {
                return Err(invalid("asset reserved by another editor"));
            }
            if acquire {
                if engine.pending.is_some() {
                    return Err(invalid("asset edit in progress"));
                }
                engine
                    .leases
                    .insert(key.clone(), (id, now + std::time::Duration::from_secs(60)));
            } else {
                engine.leases.remove(key);
            }
            Ok(generation)
        })();
        match result {
            Ok(n) => self.listener.send(id, SAVED, &n.to_le_bytes()),
            Err(e) => self.listener.send(id, DENIED, e.to_string().as_bytes()),
        }
    }
    pub(in crate::collaboration) fn stage_asset(&mut self, id: NetId, data: Vec<u8>) {
        let (Some(engine), Some(old)) = (&mut self.uploads, &self.publication) else {
            self.listener.send(id, DENIED, b"asset uploads disabled");
            return;
        };
        if !self.listener.can_edit(id) {
            self.listener.send(id, DENIED, b"read-only account");
            return;
        }
        let mut header = data.as_slice();
        if read::<8>(&mut header).is_ok()
            && let Ok(bytes) = read::<4>(&mut header)
            && let Some((key, _)) = old.catalog.files.get(u32::from_le_bytes(bytes) as usize)
            && engine
                .leases
                .get(key)
                .is_some_and(|(owner, until)| *owner != id && *until > std::time::Instant::now())
        {
            self.listener
                .send(id, DENIED, b"asset reserved by another editor");
            return;
        }
        if engine.pending.is_some() {
            self.listener
                .send(id, DENIED, b"another asset edit is in progress");
            return;
        }
        let (tx, rx) = sync_channel(1);
        let old = old.clone();
        let prepare = engine.prepare.clone();
        engine.runtime.spawn_blocking(move || {
            let result = AssetChange::decode(old, &data).and_then(|change| {
                let commit = prepare(&change)?;
                Ok((change, commit))
            });
            let _ = tx.send(result);
        });
        engine.pending = Some(Pending {
            owner: Some(id),
            rx,
        });
    }
    pub(in crate::collaboration) fn abandon_asset(&mut self, id: NetId) {
        if let Some(uploads) = &mut self.uploads {
            uploads.leases.retain(|_, (owner, _)| *owner != id);
        }
        if let Some(job) = self.uploads.as_mut().and_then(|u| u.pending.as_mut())
            && job.owner == Some(id)
        {
            job.owner = None;
        }
    }
    pub(in crate::collaboration) fn finish_asset(&mut self) {
        let Some(engine) = &mut self.uploads else {
            return;
        };
        let Some(job) = &engine.pending else { return };
        let result = match job.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(invalid("asset worker stopped")),
            Ok(result) => result,
        };
        let owner = job.owner;
        engine.pending = None;
        let Some(id) = owner else { return };
        let next = result.and_then(|(change, commit)| {
            if !self
                .publication
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(p, &change.old))
            {
                return Err(invalid("asset edit superseded"));
            }
            commit()?;
            Ok(change.new)
        });
        match next {
            Ok(p) => {
                let generation = p.generation();
                self.install_assets(p);
                self.listener.send(id, SAVED, &generation.to_le_bytes());
            }
            Err(e) => {
                eprintln!("Asset edit rejected for account {} {e}", id.0);
                self.listener
                    .send(id, DENIED, b"asset validation or version check failed");
            }
        }
    }
}

/// Three-way merge of fixed-offset asset blocks. Keep the local draft
/// untouched and refuse any length ambiguity or overlapping changed blocks.
pub fn merge_asset_blocks(base: &[u8], local: &[u8], remote: &[u8]) -> io::Result<Vec<u8>> {
    if [base, local, remote]
        .iter()
        .any(|part| part.len() > MAX_PROJECT_BYTES)
    {
        return Err(invalid("asset exceeds project limit"));
    }
    if base == remote || local == remote {
        return Ok(local.to_vec());
    }
    if base == local {
        return Ok(remote.to_vec());
    }
    if base.len() != remote.len() || base.len() != local.len() {
        return Err(invalid("both edits require equal-length asset inputs"));
    }
    let mut merged = Vec::with_capacity(base.len());
    for (index, ((old, left), right)) in base
        .chunks(BLOCK)
        .zip(local.chunks(BLOCK))
        .zip(remote.chunks(BLOCK))
        .enumerate()
    {
        if left == old {
            merged.extend_from_slice(right);
        } else if right == old || right == left {
            merged.extend_from_slice(left);
        } else {
            return Err(invalid(&format!(
                "overlapping edits in block {index} at byte {}",
                index * BLOCK
            )));
        }
    }
    Ok(merged)
}
impl Collaborator {
    /// Reserve or renew one asset for sixty seconds, or release it. Drive
    /// sync and consume take_asset_result before starting another request.
    pub fn reserve_asset(&mut self, name: &str, acquire: bool) -> io::Result<()> {
        let store = &mut self.assets;
        if store.submitted || store.receipt.is_some() || store.downloading() {
            return Err(invalid("asset transaction busy"));
        }
        let catalog = store
            .current
            .as_ref()
            .ok_or_else(|| invalid("expected shared project"))?;
        let index = catalog
            .files
            .iter()
            .position(|(k, _)| k == name && k.starts_with("assets/"))
            .ok_or_else(|| invalid("unknown asset"))?;
        let mut bytes = catalog.generation.to_le_bytes().to_vec();
        bytes.extend((index as u32).to_le_bytes());
        bytes.push(u8::from(acquire));
        self.channel.send(LEASE, &bytes)?;
        store.submitted = true;
        Ok(())
    }
    /// Propose a replacement against an explicit local base. Drive sync()
    /// until take_asset_result() yields the accepted generation or an error.
    pub fn push_asset(&mut self, name: &str, base: &[u8], content: &[u8]) -> io::Result<usize> {
        let store = &mut self.assets;
        if store.submitted || store.receipt.is_some() || store.downloading() {
            return Err(invalid("finish the current asset transaction first"));
        }
        let catalog = store
            .current
            .as_ref()
            .ok_or_else(|| invalid("expected shared project"))?;
        if !name.starts_with("assets/") || store.ready.get(name).map(AsRef::as_ref) != Some(base) {
            return Err(invalid("unknown asset or stale local base"));
        }
        let i = catalog
            .files
            .iter()
            .position(|(k, _)| k == name)
            .ok_or_else(|| invalid("unknown asset"))?;
        let bytes = patch(catalog.generation, i, base, content)?;
        self.channel.send(PUSH, &bytes)?;
        store.submitted = true;
        Ok(bytes.len())
    }
    pub fn take_asset_result(&mut self) -> Option<io::Result<u64>> {
        self.assets.receipt.take()
    }
}
impl AssetStore {
    pub(in crate::collaboration) fn acknowledge(
        &mut self,
        kind: u8,
        bytes: &[u8],
    ) -> io::Result<()> {
        if !self.submitted {
            return Err(invalid("unexpected asset acknowledgement"));
        }
        self.submitted = false;
        self.receipt = Some(if kind == SAVED {
            Ok(u64::from_le_bytes(
                bytes
                    .try_into()
                    .map_err(|_| invalid("invalid asset generation"))?,
            ))
        } else {
            Err(invalid(&String::from_utf8_lossy(bytes)))
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_edits_merge_without_overwriting_a_conflict() -> io::Result<()> {
        let base = vec![1; 2 * BLOCK + 10];
        let mut a = base.clone();
        let mut b = base.clone();
        a[0] = 3;
        b[BLOCK + 1] = 9;
        let result = merge_asset_blocks(&base, &a, &b)?;
        assert_eq!([result[0], result[BLOCK + 1]], [3, 9]);
        assert_eq!(result, merge_asset_blocks(&base, &b, &a)?);
        b[12] = 4;
        assert!(
            merge_asset_blocks(&base, &a, &b)
                .unwrap_err()
                .to_string()
                .contains("block 0")
        );
        assert!(merge_asset_blocks(&base, &a[..23], &b).is_err());
        assert_eq!(merge_asset_blocks(&base, &a, &a)?, a);
        Ok(())
    }

    #[test]
    fn sparse_patch_requires_order_length_generation_and_digest() -> io::Result<()> {
        let base = vec![4; 10 * BLOCK + 9];
        let project = Arc::new(Publication::new(
            &SceneCatalog::default(),
            BTreeMap::from([
                ("assets.json".to_string(), b"{}".to_vec()),
                ("assets/art".to_string(), base.clone()),
            ]),
        )?);
        let mut next = base.clone();
        next[BLOCK + 10] = 0;
        next.push(5);
        let encoded = patch(1, 1, &base, &next)?;
        assert_eq!(encoded.len(), 48 + 8 + BLOCK + 10);
        let change = AssetChange::decode(project.clone(), &encoded)?;
        assert_eq!(change.previous(), base);
        assert_eq!(change.replacement(), next);
        assert!(Arc::ptr_eq(&project.files[0], &change.new.files[0]));
        let tail = patch(1, 1, &base, &base[..31])?;
        assert_eq!(tail.len(), 48);
        assert_eq!(
            AssetChange::decode(project.clone(), &tail)?.replacement(),
            &base[..31]
        );
        let bad = |input: &[u8]| assert!(AssetChange::decode(project.clone(), input).is_err());
        bad(&encoded[..47]);
        bad(&encoded[..encoded.len() - 1]);
        bad(&patch(1, 0, b"{}", b"bad")?);
        bad(&patch(1, 9, b"{}", b"bad")?);
        bad(&patch(2, 1, &base, &next)?);
        for index in [16, 48, 52, 52 + BLOCK] {
            let mut corrupt = encoded.clone();
            corrupt[index] ^= 1;
            bad(&corrupt);
        }
        assert!(patch(1, 1, &base, &base).is_err());
        assert!(patch(1, 1, &base, &vec![2; 9 * BLOCK]).is_err());
        Ok(())
    }
}
