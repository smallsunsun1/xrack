//! The tail index keeps large assets off both the Rust action inputs and
//! the launch path. A section is verified and decoded on first use only.
use super::{TextureEncoder, bad, wire::Encoder};
use std::{
    fs::File,
    io::{self, BufWriter, Read, Write},
    path::Path,
};

pub(super) use crate::project::format::Kind;
use crate::project::format::{
    Index, MAGIC, MAX_INDEX, Region, SEED, SLAB, project_name, stamp, stamp_bytes,
};

/// Streaming builder used by the native resource compiler. Temporary binary
/// storage scales with the largest individual record, not the whole archive.
pub struct Writer {
    file: BufWriter<File>,
    end: u64,
    index: Index,
    encode_image: TextureEncoder,
}
impl Writer {
    pub fn create(path: &Path, encode_image: TextureEncoder) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(MAGIC)?;
        Ok(Self {
            file,
            end: 8,
            index: Index::default(),
            encode_image,
        })
    }

    pub(super) fn write(
        &mut self,
        kind: Kind,
        key: &str,
        fill: impl FnOnce(&mut Encoder) -> io::Result<()>,
    ) -> io::Result<()> {
        let entries = self.index.entries.entry(kind).or_default();
        if entries.contains_key(key)
            || (kind == Kind::Values && self.index.values.is_some())
            || (kind == Kind::Mesh && self.index.meshes.contains_key(key))
            || (kind == Kind::Texture && self.index.textures.contains_key(key))
        {
            return Err(bad("duplicate native resource"));
        }
        let mut w = Encoder::new(self.encode_image);
        fill(&mut w)?;
        let data = w.data;
        let region = Region {
            offset: self.end,
            len: data.len() as u64,
            stamp: stamp(&data),
        };
        self.file.write_all(&data)?;
        self.end = self
            .end
            .checked_add(region.len)
            .ok_or_else(|| bad("resource pack overflow"))?;
        entries.insert(key.to_owned(), region);
        Ok(())
    }

    /// An authored project file, kept outside the executable. Names are
    /// catalog lookups only and are never joined to a filesystem path.
    pub fn project_file(&mut self, name: &str, mut input: impl Read) -> io::Result<()> {
        if !project_name(name) {
            return Err(bad("invalid project file name"));
        }
        let entries = self.index.entries.entry(Kind::File).or_default();
        if entries.contains_key(name) {
            return Err(bad("duplicate project file"));
        }
        let offset = self.end;
        let mut digest = SEED;
        // Only the final slab may end inside an eight-byte stamp word.
        let mut buf = Vec::with_capacity(SLAB);
        loop {
            buf.clear();
            let n = input.by_ref().take(SLAB as u64).read_to_end(&mut buf)?;
            digest = stamp_bytes(digest, &buf);
            self.file.write_all(&buf)?;
            self.end = self
                .end
                .checked_add(n as u64)
                .ok_or_else(|| bad("project archive overflow"))?;
            if n < SLAB {
                break;
            }
        }
        let len = self.end - offset;
        entries.insert(
            name.to_owned(),
            Region {
                offset,
                len,
                stamp: digest ^ len,
            },
        );
        Ok(())
    }

    pub fn values_file(&mut self, name: &str) -> io::Result<()> {
        if self.index.values.is_some()
            || !portable(name)
            || self.index.entries.contains_key(&Kind::Values)
        {
            return Err(bad("invalid AOT value table reference"));
        }
        self.index.values = Some(name.to_owned());
        Ok(())
    }
    pub fn mesh_file(&mut self, key: &str, name: &str) -> io::Result<()> {
        self.reference(Kind::Mesh, key, name)
    }
    pub fn texture_file(&mut self, key: &str, name: &str) -> io::Result<()> {
        self.reference(Kind::Texture, key, name)
    }
    fn reference(&mut self, kind: Kind, key: &str, name: &str) -> io::Result<()> {
        let files = match kind {
            Kind::Mesh => &mut self.index.meshes,
            Kind::Texture => &mut self.index.textures,
            _ => return Err(bad("invalid external resource type")),
        };
        if !portable(name)
            || self
                .index
                .entries
                .get(&kind)
                .is_some_and(|map| map.contains_key(key))
            || files.contains_key(key)
        {
            return Err(bad("invalid native resource file"));
        }
        files.insert(key.into(), name.into());
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<u64> {
        let index = serde_json::to_vec(&self.index)?;
        if index.len() as u64 > MAX_INDEX {
            return Err(bad("oversized native resource index"));
        }
        self.file.write_all(&index)?;
        self.file.write_all(&self.end.to_le_bytes())?;
        self.file.write_all(&stamp(&index).to_le_bytes())?;
        self.file.write_all(MAGIC)?;
        self.file.flush()?;
        self.index.interface()
    }
}

pub(super) fn portable(name: &str) -> bool {
    name.ends_with(".xra")
        && name.len() > 4
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.starts_with('.')
}

#[cfg(not(xrack_compiler_data))]
mod reader;
#[cfg(not(xrack_compiler_data))]
pub use reader::Pack;
#[cfg(not(xrack_compiler_data))]
pub(super) use reader::verify_member;
