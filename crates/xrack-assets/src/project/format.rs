//! Shared XRA directory layout. Serialization never imports UI values.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

pub(crate) fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) const MAGIC: &[u8; 8] = b"XRA\0\x02\0\0\0";

pub(crate) const MAX_INDEX: u64 = 16 << 20;
pub(crate) const SLAB: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Mesh,
    Texture,
    Environment,
    Shader,
    Sky,
    Effect,
    Points,
    Instances,
    Image,
    Fonts,
    Translations,
    Values,
    File,
}
#[derive(Serialize, Deserialize, Clone, Copy)]
pub(crate) struct Region {
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) stamp: u64,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Index {
    pub(crate) entries: BTreeMap<Kind, BTreeMap<String, Region>>,
    pub(crate) meshes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) textures: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) values: Option<String>,
}
#[cfg(feature = "render")]
impl Index {
    // The interface includes names and roles only. Changing a material,
    // a texture size or a whole skeleton does not touch the Rust output.
    pub(crate) fn interface(&self) -> io::Result<u64> {
        let mut parts: BTreeMap<Kind, Vec<_>> = self
            .entries
            .iter()
            .map(|(&k, m)| (k, m.keys().collect()))
            .collect();
        for (kind, files) in [(Kind::Mesh, &self.meshes), (Kind::Texture, &self.textures)] {
            if !files.is_empty() {
                let keys = parts.entry(kind).or_default();
                keys.extend(files.keys());
                keys.sort_unstable();
            }
        }
        if self.values.is_some() {
            parts.entry(Kind::Values).or_default();
        }
        Ok(stamp(&serde_json::to_vec(&parts)?))
    }
}

// Fast accidental corruption detection for local cooked data. The release
// installer separately validates each file against its trusted manifest.
pub(crate) const SEED: u64 = 0xcbf29ce484222325;
pub(crate) fn stamp(data: &[u8]) -> u64 {
    stamp_bytes(SEED, data) ^ data.len() as u64
}

pub(crate) fn stamp_bytes(mut value: u64, data: &[u8]) -> u64 {
    let (words, tail) = data.as_chunks::<8>();
    for word in words {
        value = (value ^ u64::from_le_bytes(*word)).wrapping_mul(0x100000001b3);
    }
    for &byte in tail {
        value = (value ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    value
}
pub(crate) fn project_name(name: &str) -> bool {
    !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
