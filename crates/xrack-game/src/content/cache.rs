//! Content-addressed immutable objects and a derived data cache. The
//! tool version and platform are part of the recipe, not filenames.
use super::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedAccess {
    ReadOnly,
    Publish,
}
#[derive(Clone)]
struct Shared {
    root: PathBuf,
    access: SharedAccess,
}
#[derive(Default)]
struct Counters {
    local_hits: AtomicU64,
    shared_hits: AtomicU64,
    transferred_bytes: AtomicU64,
    builds: AtomicU64,
    publish_errors: AtomicU64,
}
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct CacheStats {
    pub local_hits: u64,
    pub shared_hits: u64,
    pub transferred_bytes: u64,
    pub builds: u64,
    pub publish_errors: u64,
}

#[derive(Clone)]
pub struct Cache {
    pub(super) root: PathBuf,
    shared: Option<Shared>,
    stats: Arc<Counters>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub blob: Blob,
    pub hit: bool,
}
impl Cache {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_owned(),
            shared: None,
            stats: Default::default(),
        }
    }

    /// Trust the recipe mappings in a team-managed directory. Each payload
    /// must still match its recorded length and digest before local promotion.
    pub fn with_shared(mut self, root: impl AsRef<Path>, access: SharedAccess) -> Self {
        self.shared = Some(Shared {
            root: root.as_ref().to_owned(),
            access,
        });
        self
    }

    pub fn stats(&self) -> CacheStats {
        let c = &self.stats;
        CacheStats {
            local_hits: c.local_hits.load(Ordering::Relaxed),
            shared_hits: c.shared_hits.load(Ordering::Relaxed),
            transferred_bytes: c.transferred_bytes.load(Ordering::Relaxed),
            builds: c.builds.load(Ordering::Relaxed),
            publish_errors: c.publish_errors.load(Ordering::Relaxed),
        }
    }

    fn publisher(&self) -> Option<&Path> {
        self.shared
            .as_ref()
            .filter(|s| s.access == SharedAccess::Publish)
            .map(|s| s.root.as_path())
    }

    fn object(root: &Path, blob: &Blob) -> io::Result<Vec<u8>> {
        blob.check()?;
        let raw = limited(&root.join("objects").join(&blob.hash), blob.bytes as usize)?;
        if raw.len() as u64 != blob.bytes || digest(&raw) != blob.hash {
            return Err(bad("content hash mismatch"));
        }
        Ok(raw)
    }
    pub fn read(&self, blob: &Blob) -> io::Result<Vec<u8>> {
        let local = Self::object(&self.root, blob);
        if local.is_ok() {
            return local;
        }
        let Some(shared) = &self.shared else {
            return local;
        };
        let raw = Self::object(&shared.root, blob)?;
        replace(&self.root.join("objects").join(&blob.hash), &raw)?;
        self.stats
            .transferred_bytes
            .fetch_add(blob.bytes, Ordering::Relaxed);
        Ok(raw)
    }

    fn publish(&self, path: &Path, bytes: &[u8]) {
        if replace(path, bytes).is_err() {
            self.stats.publish_errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn store(&self, bytes: &[u8]) -> io::Result<Blob> {
        let blob = Blob {
            hash: digest(bytes),
            bytes: bytes.len() as u64,
        };
        blob.check()?;
        let path = self.root.join("objects").join(&blob.hash);
        if !path.exists() || Self::object(&self.root, &blob).is_err() {
            replace(&path, bytes)?;
        }
        if let Some(root) = self.publisher()
            && Self::object(root, &blob).is_err()
        {
            self.publish(&root.join("objects").join(&blob.hash), bytes);
        }
        Ok(blob)
    }
    /// Include every input in stable slot order. A corrupt artifact is rebuilt.
    pub fn derive(
        &self,
        target: &str,
        recipe: &str,
        inputs: &[&[u8]],
        build: impl FnOnce() -> io::Result<Vec<u8>>,
    ) -> io::Result<Artifact> {
        if target.is_empty() || recipe.is_empty() {
            return Err(bad("empty cache key"));
        }
        let mut hash = Sha256::new();
        for value in [
            b"xrack-ddc-1".as_slice(),
            target.as_bytes(),
            recipe.as_bytes(),
        ]
        .into_iter()
        .chain(inputs.iter().copied())
        {
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value);
        }
        let key = hex(&hash.finalize());
        let path = self.root.join("recipes").join(&key);
        let lookup = |file: &Path| -> Option<Blob> {
            let blob = serde_json::from_slice(&limited(file, 512).ok()?).ok()?;
            self.read(&blob).ok()?;
            Some(blob)
        };
        if let Some(blob) = lookup(&path) {
            self.stats.local_hits.fetch_add(1, Ordering::Relaxed);
            return Ok(Artifact { blob, hit: true });
        }
        if let Some(shared) = &self.shared
            && let Some(blob) = lookup(&shared.root.join("recipes").join(&key))
        {
            replace(&path, &serde_json::to_vec(&blob)?)?;
            self.stats.shared_hits.fetch_add(1, Ordering::Relaxed);
            return Ok(Artifact { blob, hit: true });
        }
        let failures = self.stats.publish_errors.load(Ordering::Relaxed);
        let blob = self.store(&build()?)?;
        let recipe = serde_json::to_vec(&blob)?;
        replace(&path, &recipe)?;
        self.stats.builds.fetch_add(1, Ordering::Relaxed);
        // The builder may have stored dependent geometry pages. Publish
        // the recipe last, only if every shared write succeeded.
        if let Some(root) = self.publisher()
            && self.stats.publish_errors.load(Ordering::Relaxed) == failures
        {
            self.publish(&root.join("recipes").join(&key), &recipe);
        }
        Ok(Artifact { blob, hit: false })
    }
    pub fn texture(
        &self,
        target: &str,
        format: PixelFormat,
        size: [u32; 2],
        rgba: &[u8],
    ) -> io::Result<Artifact> {
        let [w, h] = size;
        self.derive(
            target,
            "linear-rgba-mips-v1",
            &[&[format as u8], &w.to_le_bytes(), &h.to_le_bytes(), rgba],
            || {
                let expected = length(size)?;
                if rgba.len() != expected {
                    return Err(bad("invalid source texel count"));
                }
                let mut buf = b"XRT1".to_vec();
                buf.push(format as u8);
                buf.extend(w.to_le_bytes());
                buf.extend(h.to_le_bytes());
                let mut image = rgba.to_vec();
                if format == PixelFormat::Bgra8 {
                    for px in image.as_chunks_mut::<4>().0 {
                        px.swap(0, 2);
                    }
                }
                let mut dims = size;
                loop {
                    if buf.len() + image.len() > MAX_CHUNK {
                        return Err(bad("texture requires tiling"));
                    }
                    buf.extend_from_slice(&image);
                    if dims == [1, 1] {
                        break;
                    }
                    let [x, y] = dims;
                    dims = dims.map(|a| (a / 2).max(1));
                    let [nx, ny] = dims;
                    let mut next = Vec::with_capacity(length(dims)?);
                    // Integer area bins include the last texel of odd-sized images.
                    for r in 0..ny {
                        for c in 0..nx {
                            let mut sum = [0u32; 4];
                            let mut count = 0;
                            for j in r * y / ny..(r + 1) * y / ny {
                                for i in c * x / nx..(c + 1) * x / nx {
                                    let base = ((j * x + i) * 4) as usize;
                                    for k in 0..4 {
                                        sum[k] += u32::from(image[base + k]);
                                    }
                                    count += 1;
                                }
                            }
                            next.extend(sum.map(|s| ((s + count / 2) / count) as u8));
                        }
                    }
                    image = next;
                }
                Ok(buf)
            },
        )
    }
}

fn length([w, h]: [u32; 2]) -> io::Result<usize> {
    if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) || w * h > MAX_CHUNK as u32 / 4 {
        return Err(bad("unsupported texture size"));
    }
    Ok((w * h * 4) as usize)
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba8 = 0,
    Bgra8 = 1,
}
pub struct Texture<'a> {
    pub format: PixelFormat,
    pub levels: Vec<([u32; 2], &'a [u8])>,
}
impl<'a> Texture<'a> {
    pub fn decode(data: &'a [u8]) -> io::Result<Self> {
        if data.len() < 13 || data.len() > MAX_CHUNK || &data[..4] != b"XRT1" {
            return Err(bad("bad texture header"));
        }
        let format = match data[4] {
            0 => PixelFormat::Rgba8,
            1 => PixelFormat::Bgra8,
            _ => return Err(bad("unknown texture format")),
        };
        let field = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let mut size = [field(5), field(9)];
        let mut rest = &data[13..];
        let mut levels = vec![];
        loop {
            let (level, tail) = rest
                .split_at_checked(length(size)?)
                .ok_or_else(|| bad("short mip"))?;
            levels.push((size, level));
            rest = tail;
            if size == [1, 1] {
                break;
            }
            size = size.map(|a| (a / 2).max(1));
        }
        if !rest.is_empty() {
            return Err(bad("trailing mip data"));
        }
        Ok(Self { format, levels })
    }
}
