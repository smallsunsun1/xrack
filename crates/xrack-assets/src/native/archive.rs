//! The tail index keeps large assets off both the Rust action inputs and
//! the launch path. A section is verified and decoded on first use only.
use super::{Source, TextureEncoder, bad, value::Value, wire::Encoder};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

const MAGIC: &[u8; 8] = b"XRA\0\x01\0\0\0";
const FOOTER: u64 = 24;
const MAX_INDEX: u64 = 16 << 20;
const SLAB: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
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
struct Region {
    offset: u64,
    len: u64,
    stamp: u64,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Index {
    entries: BTreeMap<Kind, BTreeMap<String, Region>>,
    meshes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    textures: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    values: Option<String>,
}
impl Index {
    // The interface includes names and roles only. Changing a material,
    // a texture size or a whole skeleton does not touch the Rust output.
    fn interface(&self) -> io::Result<u64> {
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
const SEED: u64 = 0xcbf29ce484222325;
fn stamp(data: &[u8]) -> u64 {
    stamp_bytes(SEED, data) ^ data.len() as u64
}

fn stamp_bytes(mut value: u64, data: &[u8]) -> u64 {
    let (words, tail) = data.as_chunks::<8>();
    for word in words {
        value = (value ^ u64::from_le_bytes(*word)).wrapping_mul(0x100000001b3);
    }
    for &byte in tail {
        value = (value ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    value
}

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

fn project_name(name: &str) -> bool {
    !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn directory(file: &Source) -> io::Result<Index> {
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

struct Entry {
    file: Source,
    region: Region,
    loaded: OnceLock<Result<Value, String>>,
}

impl Region {
    // Verify opaque project files in bounded slabs even for multi-GB videos.
    // The stream writer and verifier split on the same aligned word boundary.
    fn verify(&self, file: &Source) -> io::Result<()> {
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
}

impl Entry {
    fn decode(&self, kind: Kind) -> io::Result<Value> {
        let Region {
            offset,
            len,
            stamp: expected,
        } = self.region;
        let bytes = self.file.read(offset, len)?;
        if stamp(&bytes) != expected {
            return Err(bad("corrupt native asset record"));
        }
        Value::read(kind, bytes)
    }
}

/// A single immutable generation of the resources for an AOT library.
/// Open handles keep lazy loads on the same installation across replacement.
pub struct Pack {
    entries: BTreeMap<Kind, BTreeMap<String, Entry>>,
}

impl Pack {
    pub fn open(path: &Path, interface: u64) -> io::Result<Self> {
        let mut pack = Self {
            entries: BTreeMap::new(),
        };
        let main = pack.attach(path, None)?;
        if main.interface()? != interface {
            return Err(bad("native asset names do not match the generated UI"));
        }
        for (kind, files) in [(Kind::Mesh, &main.meshes), (Kind::Texture, &main.textures)] {
            let mut peers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (key, name) in files {
                if !portable(name) {
                    return Err(bad("invalid external resource path"));
                }
                peers.entry(name).or_default().push(key);
            }
            for (name, keys) in peers {
                pack.attach(&path.with_file_name(name), Some((kind, &keys)))?;
            }
        }
        if let Some(name) = main.values {
            if !portable(&name) {
                return Err(bad("invalid AOT value table name"));
            }
            pack.attach(&path.with_file_name(name), Some((Kind::Values, &[""])))?;
        }
        Ok(pack)
    }

    fn attach(&mut self, path: &Path, expected: Option<(Kind, &[&str])>) -> io::Result<Index> {
        let file = File::open(path).and_then(Source::file).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("open native resources {}: {e}", path.display()),
            )
        })?;
        let index = directory(&file).map_err(|e| bad(format!("{}: {e}", path.display())))?;
        if let Some((kind, keys)) = expected
            && (!index.meshes.is_empty()
                || !index.textures.is_empty()
                || index.values.is_some()
                || index.entries.len() != 1
                || !index.entries.get(&kind).is_some_and(|entries| {
                    entries.keys().map(String::as_str).eq(keys.iter().copied())
                }))
        {
            return Err(bad(format!(
                "wrong resource inventory in {}",
                path.display()
            )));
        }
        self.insert(&file, &index)?;
        Ok(index)
    }

    fn insert(&mut self, file: &Source, index: &Index) -> io::Result<()> {
        for (&kind, entries) in &index.entries {
            let table = self.entries.entry(kind).or_default();
            for (name, &region) in entries {
                let entry = Entry {
                    file: file.clone(),
                    region,
                    loaded: OnceLock::new(),
                };
                if table.insert(name.clone(), entry).is_some() {
                    return Err(bad("duplicate native asset"));
                }
            }
        }
        Ok(())
    }

    /// Open an individual UI archive on platforms without a regular
    /// filesystem. A detached shard is never a complete view.
    pub fn from_source(file: Source, interface: u64) -> io::Result<Self> {
        let (pack, index) = Self::single(file)?;
        if index.interface()? != interface || index.entries.contains_key(&Kind::File) {
            return Err(bad("native asset names do not match the generated UI"));
        }
        Ok(pack)
    }

    /// Check a standalone view when the exporter does not own its generated schema.
    pub fn verify_view(file: Source) -> io::Result<()> {
        let (pack, index) = Self::single(file)?;
        if index.entries.contains_key(&Kind::File) {
            return Err(bad("expected a view archive"));
        }
        pack.verify()
    }

    /// Open a project archive independently of the generated view schema.
    pub fn project(file: Source) -> io::Result<Self> {
        let (pack, index) = Self::single(file)?;
        if index.entries.len() != 1
            || !index.entries.get(&Kind::File).is_some_and(|entries| {
                entries.contains_key("game.json") && entries.keys().all(|k| project_name(k))
            })
        {
            return Err(bad("invalid project file directory"));
        }
        Ok(pack)
    }

    fn single(file: Source) -> io::Result<(Self, Index)> {
        let index = directory(&file)?;
        if !index.meshes.is_empty() || !index.textures.is_empty() || index.values.is_some() {
            return Err(bad("expected a self-contained resource archive"));
        }
        let mut pack = Self {
            entries: BTreeMap::new(),
        };
        pack.insert(&file, &index)?;
        Ok((pack, index))
    }

    /// Resolve a logical entry from this installation only.
    pub fn project_file(&self, name: &str) -> io::Result<&[u8]> {
        let Some(entry) = self.entries.get(&Kind::File).and_then(|t| t.get(name)) else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing project file {name}"),
            ));
        };
        match entry
            .loaded
            .get_or_init(|| entry.decode(Kind::File).map_err(|e| e.to_string()))
        {
            Ok(Value::File(bytes)) => Ok(bytes),
            Err(e) => Err(bad(format!("invalid project file {name}: {e}"))),
            _ => Err(bad("invalid project file record")),
        }
    }

    /// Locate installed files beside the player, in macOS Resources or
    /// under Bazel's runfiles. Never search an arbitrary working directory.
    pub fn locate(name: &str, runfile: &str, interface: u64) -> io::Result<Self> {
        if !portable(name) {
            return Err(bad("invalid native resource name"));
        }
        let exe = std::env::current_exe()?;
        let dir = exe
            .parent()
            .ok_or_else(|| bad("missing executable directory"))?;
        let mut paths = vec![dir.join(name), dir.join("content").join(name)];
        if dir.ends_with("Contents/MacOS") {
            paths.insert(0, dir.with_file_name("Resources").join(name));
        }
        // Cargo passes this only to its own child processes. Installed
        // content always wins and may not fall back after a decode error.
        if runfile == name
            && let Some(root) = std::env::var_os("XRACK_CARGO_ASSET_DIR")
            && Path::new(&root).is_absolute()
        {
            paths.push(PathBuf::from(root).join(name));
        }
        for var in ["RUNFILES_DIR", "TEST_SRCDIR"] {
            if let Some(root) = std::env::var_os(var) {
                paths.push(PathBuf::from(root).join(runfile));
            }
        }
        paths.push(exe.with_added_extension("runfiles").join(runfile));
        if let Some(path) = paths.iter().find(|p| p.is_file()) {
            return Self::open(path, interface);
        }
        if let Some(manifest) = std::env::var_os("RUNFILES_MANIFEST_FILE") {
            for line in BufReader::new(File::open(manifest)?).lines() {
                let line = line?;
                if let Some(full) = line.strip_prefix(runfile).and_then(|v| v.strip_prefix(' ')) {
                    return Self::open(Path::new(full), interface);
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "missing required XRack resources {name} for {}",
                exe.display()
            ),
        ))
    }

    pub(super) fn value(&self, kind: Kind, key: &str) -> Option<&Value> {
        let entry = self.entries.get(&kind)?.get(key)?;
        entry
            .loaded
            .get_or_init(|| {
                entry.decode(kind).map_err(|e| {
                    let error = format!("invalid {kind:?} resource {key:?}: {e}");
                    eprintln!("XRack {error}");
                    error
                })
            })
            .as_ref()
            .ok()
    }

    /// Check every payload and decoder without retaining the whole game.
    pub fn verify(&self) -> io::Result<()> {
        for (&kind, entries) in &self.entries {
            for (key, v) in entries {
                let result = if kind == Kind::File {
                    v.region.verify(&v.file)
                } else {
                    v.decode(kind).map(drop)
                };
                result.map_err(|e| bad(format!("invalid {kind:?} resource {key:?}: {e}")))?;
            }
        }
        Ok(())
    }
}

pub(super) fn verify_member(
    path: &Path,
    files: &std::collections::BTreeSet<&str>,
) -> io::Result<()> {
    let file = Source::file(File::open(path)?)?;
    let index = directory(&file)?;
    for peer in index
        .meshes
        .values()
        .chain(index.textures.values())
        .chain(index.values.iter())
    {
        if !files.contains(peer.as_str()) {
            return Err(bad(format!("missing native resource dependency {peer}")));
        }
    }
    for region in index.entries.values().flatten().map(|(_, region)| region) {
        region
            .verify(&file)
            .map_err(|e| bad(format!("damaged native resource {}: {e}", path.display())))?;
    }
    Ok(())
}
