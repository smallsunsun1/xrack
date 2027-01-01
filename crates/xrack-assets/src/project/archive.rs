//! Read a project directory from platform byte ranges. Only game files,
//! never generated component factories, can be resolved from this archive.
use super::{
    Source,
    format::{
        Index, Kind, MAGIC, MAX_INDEX, Region, SEED, SLAB, bad, project_name, stamp, stamp_bytes,
    },
};
use std::{collections::BTreeMap, io, sync::OnceLock};

const FOOTER: u64 = 24;

pub(crate) fn directory(file: &Source) -> io::Result<Index> {
    let end = file
        .length()
        .checked_sub(FOOTER)
        .ok_or_else(|| bad("no native asset directory"))?;
    if file.read(0, 8)? != MAGIC {
        return Err(bad("unsupported native asset version"));
    }
    let tail = file.read(end, FOOTER)?;
    let ([address, checksum, magic], []) = tail.as_chunks::<8>() else {
        return Err(bad("truncated native asset footer"));
    };
    let pos = u64::from_le_bytes(*address);
    let expected = u64::from_le_bytes(*checksum);
    if magic != MAGIC || pos < 8 || pos > end || end - pos > MAX_INDEX {
        return Err(bad("invalid native asset directory"));
    }
    let data = file.read(pos, end - pos)?;
    if stamp(&data) != expected {
        return Err(bad("corrupt native asset directory"));
    }
    let index: Index = serde_json::from_slice(&data)?;
    let mut ranges: Vec<_> = index
        .entries
        .values()
        .flat_map(|group| group.values())
        .collect();
    ranges.sort_unstable_by_key(|v| v.offset);
    let mut cursor = 8;
    for region in ranges {
        if region.offset != cursor || region.len > pos - cursor {
            return Err(bad("invalid native resource range"));
        }
        cursor += region.len;
    }
    if cursor != pos {
        return Err(bad("incomplete native resource directory"));
    }
    Ok(index)
}

impl Region {
    // Verify opaque project files in bounded slabs even for multi-GB videos.
    // The stream writer and verifier split on the same aligned word boundary.
    pub(crate) fn verify(&self, file: &Source) -> io::Result<()> {
        let mut digest = SEED;
        let mut done = 0;
        while done < self.len {
            let n = (self.len - done).min(SLAB as u64);
            let bytes = file.read(self.offset + done, n)?;
            digest = stamp_bytes(digest, &bytes);
            done += n;
        }
        if digest ^ self.len != self.stamp {
            return Err(bad("corrupt native asset record"));
        }
        Ok(())
    }

    pub(crate) fn read(&self, file: &Source) -> io::Result<Vec<u8>> {
        let bytes = file.read(self.offset, self.len)?;
        if stamp(&bytes) != self.stamp {
            return Err(bad("corrupt native asset record"));
        }
        Ok(bytes)
    }
}

struct ProjectFile {
    region: Region,
    loaded: OnceLock<Result<Vec<u8>, String>>,
}

/// An immutable world.xra archive. A size check on the directory entry
/// precedes all allocation and reads of the corresponding payload.
pub struct ProjectArchive {
    source: Source,
    files: BTreeMap<String, ProjectFile>,
}

impl ProjectArchive {
    pub fn open(source: Source) -> io::Result<Self> {
        let mut index = directory(&source)?;
        if !index.meshes.is_empty()
            || !index.textures.is_empty()
            || index.values.is_some()
            || index.entries.len() != 1
        {
            return Err(bad("expected a self-contained project archive"));
        }
        let entries = index
            .entries
            .remove(&Kind::File)
            .filter(|files| files.contains_key("game.json"))
            .ok_or_else(|| bad("invalid project file directory"))?;
        Self::from_files(source, entries)
    }

    pub(crate) fn from_files(
        source: Source,
        entries: BTreeMap<String, Region>,
    ) -> io::Result<Self> {
        if !entries.keys().all(|k| project_name(k)) {
            return Err(bad("invalid project file name"));
        }
        let files = entries
            .into_iter()
            .map(|(name, region)| {
                (
                    name,
                    ProjectFile {
                        region,
                        loaded: OnceLock::new(),
                    },
                )
            })
            .collect();
        Ok(Self { source, files })
    }

    pub fn file(&self, name: &str, limit: usize) -> io::Result<&[u8]> {
        let entry = self.files.get(name).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing project file {name}"),
            )
        })?;
        if entry.region.len > limit as u64 {
            return Err(bad(format!("project file {name} exceeds the size limit")));
        }
        match entry
            .loaded
            .get_or_init(|| entry.region.read(&self.source).map_err(|e| e.to_string()))
        {
            Ok(bytes) => Ok(bytes),
            Err(e) => Err(bad(format!("invalid project file {name}: {e}"))),
        }
    }

    /// Validate the entire archive in slabs without retaining all payloads.
    pub fn verify(&self) -> io::Result<()> {
        for (name, file) in &self.files {
            file.region
                .verify(&self.source)
                .map_err(|e| bad(format!("invalid project file {name}: {e}")))?;
        }
        Ok(())
    }
}
