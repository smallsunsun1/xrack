//! Content-addressed immutable objects and a derived data cache. The
//! tool version and platform are part of the recipe, not filenames.
use super::*;
#[derive(Clone)]
pub struct Cache {
    pub(super) root: PathBuf,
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
        }
    }
    pub fn read(&self, blob: &Blob) -> io::Result<Vec<u8>> {
        blob.check()?;
        let raw = limited(
            &self.root.join("objects").join(&blob.hash),
            blob.bytes as usize,
        )?;
        if raw.len() as u64 != blob.bytes || digest(&raw) != blob.hash {
            return Err(bad("content hash mismatch"));
        }
        Ok(raw)
    }
    pub fn store(&self, bytes: &[u8]) -> io::Result<Blob> {
        let blob = Blob {
            hash: digest(bytes),
            bytes: bytes.len() as u64,
        };
        blob.check()?;
        let path = self.root.join("objects").join(&blob.hash);
        if !path.exists() || self.read(&blob).is_err() {
            replace(&path, bytes)?;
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
        let path = self.root.join("recipes").join(hex(&hash.finalize()));
        if let Ok(raw) = limited(&path, 512)
            && let Ok(blob) = serde_json::from_slice::<Blob>(&raw)
            && self.read(&blob).is_ok()
        {
            return Ok(Artifact { blob, hit: true });
        }
        let blob = self.store(&build()?)?;
        replace(&path, &serde_json::to_vec(&blob)?)?;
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
