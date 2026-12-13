//! Read bounded portions of mesh, heightfield and texture files.

use super::Workspace;
use crate::analysis::Source;
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub(super) fn scene_metadata(
    asset: &str,
    workspace: &Workspace<'_>,
) -> Option<xrack_parser::gltf_metadata::GltfMetadata> {
    let relative = Path::new(asset);
    if relative.is_absolute()
        || asset.contains(':')
        || !matches_asset_extension(relative, &["glb", "gltf"])
    {
        return None;
    }
    let path = workspace.entry.parent()?.join(relative);
    const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
    if matches_asset_extension(relative, &["gltf"])
        && let Some((_, text)) = workspace.open.get(&super::normalize(&path))
    {
        if text.len() > MAX_JSON_BYTES {
            return None;
        }
        return serde_json::from_str(text).ok();
    }
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let size = usize::try_from(metadata.len()).ok()?;
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0; 20];
    let header = &mut header[..size.min(20)];
    file.read_exact(header).ok()?;
    let json = xrack_parser::gltf_metadata::json_range(header, size)?;
    // Large GLBs can still have a small JSON chunk. The editor only reads that chunk.
    if json.len() > MAX_JSON_BYTES {
        return None;
    }
    file.seek(SeekFrom::Start(json.start as u64)).ok()?;
    let mut bytes = vec![0; json.len()];
    file.read_exact(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(super) struct ObjMetadata {
    pub(super) vertices: usize,
    pub(super) faces: usize,
    pub(super) default_slot: bool,
    pub(super) names: Vec<String>,
}

impl ObjMetadata {
    pub(super) fn slots(&self) -> impl Iterator<Item = (Cow<'_, str>, Option<&str>)> {
        self.default_slot
            .then_some((Cow::Borrowed("#default"), None))
            .into_iter()
            .chain(
                self.names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| (Cow::Owned(format!("#{index}")), Some(name.as_str()))),
            )
    }
}

pub(super) fn obj_metadata(asset: &str, workspace: &Workspace<'_>) -> Option<ObjMetadata> {
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    let relative = Path::new(asset);
    if relative.is_absolute() || asset.contains(':') {
        return None;
    }
    let path = workspace.entry.parent()?.join(relative);
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut current = None;
    let mut seen = BTreeSet::new();
    let mut info = ObjMetadata {
        vertices: 0,
        faces: 0,
        default_slot: false,
        names: Vec::new(),
    };
    for (_, command, value) in xrack_parser::wavefront::directives(&text) {
        match command {
            "v" => info.vertices += 1,
            "usemtl" => current = Some(value).filter(|value| !value.is_empty()),
            "f" => {
                info.faces += 1;
                if let Some(name) = current {
                    if info.names.len() < 1024 && seen.insert(name) {
                        info.names.push(name.to_owned());
                    }
                } else {
                    info.default_slot = true;
                }
            }
            _ => {}
        }
    }
    Some(info)
}

pub(super) fn heightfield_description(asset: &str, workspace: &Workspace<'_>) -> Option<String> {
    let relative = Path::new(asset);
    if relative.is_absolute() || asset.contains(':') {
        return None;
    }
    let path = workspace.entry.parent()?.join(relative);
    if !fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut header = [0; 29];
    fs::File::open(path).ok()?.read_exact(&mut header).ok()?;
    if header[..16] != *b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"
        || header[25] != 0
        || !matches!(header[24], 8 | 16)
    {
        return None;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    let depth = header[24];
    Some(format!(
        "PNG heightfield · {width} × {height} samples · {depth}-bit grayscale\n\nImage columns map to +X and rows to +Z. Black is Y = 0 and white is Y = 1 before the model transform."
    ))
}

pub(in crate::completion) fn ktx_texture_hover(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let (url, path) = tokens.windows(4).find_map(|tokens| {
        let [url, open, path, close] = tokens else {
            return None;
        };
        (matches!(url.text, "@texture-url" | "@environment-url")
            && open.text == "("
            && path.quoted()
            && matches!(close.text, ")" | ",")
            && (url.range.contains(&cursor) || path.range.contains(&cursor)))
        .then_some((url, path))
    })?;
    let asset: String = serde_json::from_str(path.text).ok()?;
    let relative = Path::new(&asset);
    if relative.is_absolute()
        || asset.contains(':')
        || !matches_asset_extension(relative, &["ktx", "ktx2"])
    {
        return None;
    }
    let file = workspace.entry.parent()?.join(relative);
    if !fs::metadata(&file).ok()?.is_file() {
        return None;
    }
    let mut header = [0; 64];
    fs::File::open(file).ok()?.read_exact(&mut header).ok()?;
    let (format, [width, height, faces, levels], big_endian) = match &header[..12] {
        b"\xABKTX 11\xBB\r\n\x1A\n" => {
            let big_endian = match &header[12..16] {
                [1, 2, 3, 4] => false,
                [4, 3, 2, 1] => true,
                _ => return None,
            };
            ("KTX", [36, 40, 52, 56], big_endian)
        }
        b"\xABKTX 20\xBB\r\n\x1A\n" => ("KTX2", [20, 24, 36, 40], false),
        _ => return None,
    };
    let field = |offset: usize| {
        let bytes = header.get(offset..offset + 4)?.try_into().ok()?;
        Some(if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    let (width, height, faces, levels) =
        (field(width)?, field(height)?, field(faces)?, field(levels)?);
    let kind = match faces {
        1 => "2D texture",
        6 => "cubemap",
        _ => return None,
    };
    if width == 0 || height == 0 {
        return None;
    }
    let mips = match levels {
        0 => "base level · mip generation requested".to_owned(),
        1 => "1 authored mip level".to_owned(),
        _ => format!("{levels} authored mip levels"),
    };
    let compression = match (format, field(12), field(44)) {
        ("KTX", _, _) if field(16) == Some(0) => " · GPU blocks",
        ("KTX2", Some(0), Some(2)) => " · Basis Universal + Zstandard",
        ("KTX2", Some(0), _) => " · Basis Universal",
        ("KTX2", _, Some(2)) => " · Zstandard",
        ("KTX2", _, Some(3)) => " · ZLIB",
        _ => "",
    };
    Some(json!({
        "contents": {"kind":"plaintext","value": format!("{format} {kind} · {width} × {height} · {mips}{compression}")},
        "range": source.range(url.range.start, path.range.end),
    }))
}

pub(super) fn matches_asset_extension(path: &Path, extensions: &[&str]) -> bool {
    extensions.is_empty()
        || path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                extensions
                    .iter()
                    .any(|expected| ext.eq_ignore_ascii_case(expected))
            })
}
