//! Stable content identity for project inputs. Never infer an edit from a
//! filename alone, and never replace an ambiguous match without a user plan.
use super::{AssetChanges, AssetMove, invalid, project, relocate};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use xrack_assets::AssetDatabase;
use xrack_game::content::digest_reader;

const MAX_FILES: usize = 65_536;
const MAX_SCAN_BYTES: u64 = 16 << 30;
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone)]
struct Stamp {
    bytes: u64,
    sha256: String,
}
type Index = BTreeMap<PathBuf, Stamp>;

fn stamp(path: &Path) -> io::Result<Stamp> {
    let disk = project::FileStamp::read(path)?;
    let file = fs::File::open(path)?;
    let bytes = file.metadata()?.len();
    let sha256 = digest_reader(file)?;
    if project::FileStamp::read(path)? != disk {
        return Err(invalid("Asset changed while fingerprinting"));
    }
    Ok(Stamp { bytes, sha256 })
}

pub(super) fn manifest(root: &Path, db: &AssetDatabase) -> io::Result<Vec<u8>> {
    let root = root.canonicalize()?;
    let mut index = Index::new();
    for path in db.dependents().keys() {
        let file = relocate::check_source(&root, path)?;
        index.insert(path.to_path_buf(), stamp(&file)?);
    }
    let mut manifest: serde_json::Value = serde_json::from_slice(&db.manifest()?)?;
    if !index.is_empty() {
        manifest["source_fingerprints"] = serde_json::to_value(index)?;
    }
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    if bytes.len() > 16 << 20 {
        return Err(invalid("Indexed manifest exceeds 16 MiB"));
    }
    Ok(bytes)
}

/// Explicit opt-in for an existing project. New imports are indexed at save.
pub fn index_asset_inputs(project: &Path) -> io::Result<usize> {
    let root = project.canonicalize()?;
    let path = relocate::check_source(&root, Path::new("assets.json"))?;
    if path.metadata()?.len() > 16 << 20 {
        return Err(invalid("Invalid asset manifest"));
    }
    let source = fs::read(&path)?;
    let db = AssetDatabase::from_manifest(&source)?;
    let mut lock = project::ManifestLock::acquire(&path, &source)?;
    let data = manifest(&root, &db)?;
    if data != source {
        let mut file = tempfile::NamedTempFile::new_in(&root)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        lock.verify(&path, &source)?;
        file.persist(path).map_err(|e| e.error)?;
    }
    Ok(db.dependents().len())
}

pub(super) fn suggest(root: &Path, original: &[u8], report: &mut AssetChanges) -> io::Result<()> {
    if report.inputs.iter().all(|i| i.existing) {
        return Ok(());
    }
    #[derive(Deserialize)]
    struct Info {
        #[serde(default)]
        source_fingerprints: Index,
    }
    let index = serde_json::from_slice::<Info>(original)?.source_fingerprints;
    let mut needed = BTreeMap::<Stamp, Vec<usize>>::new();
    let mut present = BTreeSet::new();
    for (i, row) in report.inputs.iter().enumerate() {
        if row.existing {
            present.insert(row.file.clone());
        } else if let Some(s) = index.get(&row.file) {
            needed.entry(s.clone()).or_default().push(i);
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let sizes: BTreeSet<_> = needed.keys().map(|s| s.bytes).collect();
    let mut todo = vec![root.to_owned()];
    let mut count = 0usize;
    let mut total = 0u64;
    while let Some(dir) = todo.pop() {
        for file in fs::read_dir(dir)? {
            let file = file?;
            count += 1;
            if count > MAX_FILES {
                return Err(invalid("Input repair scan exceeds 65536 entries"));
            }
            let path = file.path();
            let ty = file.file_type()?;
            if ty.is_symlink() || file.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if ty.is_dir() {
                todo.push(path);
                continue;
            }
            if !ty.is_file() {
                continue;
            }
            let name = path.strip_prefix(root).map_err(io::Error::other)?;
            if present.contains(name)
                || !relocate::portable(name)
                || name == Path::new("assets.json")
            {
                continue;
            }
            let len = file.metadata()?.len();
            if !sizes.contains(&len) {
                continue;
            }
            total = total.saturating_add(len);
            if total > MAX_SCAN_BYTES {
                return Err(invalid("Asset repair scan exceeds 16 GiB"));
            }
            if let Some(rows) = needed.get(&stamp(&relocate::check_source(root, name)?)?) {
                for &i in rows {
                    let row = &mut report.inputs[i];
                    if name
                        .extension()
                        .and_then(|e| e.to_str())
                        .zip(row.file.extension().and_then(|e| e.to_str()))
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                    {
                        if row.candidates.len() >= 256 {
                            return Err(invalid(
                                "Too many matching files. Use an explicit relocation plan",
                            ));
                        }
                        row.candidates.push(name.to_owned());
                    }
                }
            }
        }
    }
    for rows in needed.values() {
        for &i in rows {
            let row = &mut report.inputs[i];
            row.candidates.sort();
            if rows.len() == 1
                && let [to] = row.candidates.as_slice()
            {
                report.suggested.push(AssetMove {
                    from: row.file.clone(),
                    to: to.clone(),
                    relink: true,
                });
            }
        }
    }
    report.suggested.sort_by(|a, b| a.from.cmp(&b.from));
    Ok(())
}
