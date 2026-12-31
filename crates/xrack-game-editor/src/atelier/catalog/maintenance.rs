//! Staged cross-project transfers, sprite cooks and missing-reference repair.
use super::*;
use crate::atelier::{art::Project, read};
use xrack_game::content::digest;

fn child(base: &str, file: &str) -> String {
    if base.is_empty() {
        file.into()
    } else {
        format!("{base}/{file}")
    }
}
impl Index {
    /// The imported subtree preserves project-relative paths. Never infer
    /// permission to replace an existing file from a filename collision.
    pub fn preview_import(
        &self,
        source: &Index,
        marked: &BTreeSet<String>,
        prefix: &str,
    ) -> Result<Transaction> {
        if self.root.starts_with(&source.root) || source.root.starts_with(&self.root) {
            return Err("Choose independent source and destination projects".into());
        }
        if !prefix.is_empty() {
            operations::location(&self.root, prefix)?;
        }
        let mut txn = Transaction::new(self)?;
        for key in source.selection(marked)?.files {
            let dest = child(prefix, &key);
            let file = txn.watch(source, &key)?;
            txn.copy(&dest, &file, false)?;
            txn.summary.affected.insert(dest);
        }
        Ok(txn)
    }
    /// Select either the authoring recipe itself or changed image/material
    /// inputs. A shared texture may invalidate many sprite recipes.
    pub fn sprite_projects(&self, marked: &BTreeSet<String>) -> Result<BTreeSet<String>> {
        let mut seen = BTreeSet::new();
        let mut projects = BTreeSet::new();
        let mut todo = marked.iter().cloned().collect::<Vec<_>>();
        while let Some(k) = todo.pop() {
            if !seen.insert(k.clone()) {
                continue;
            }
            let entry = self
                .entries
                .get(&k)
                .ok_or_else(|| format!("Missing project asset {k}"))?;
            match entry.kind.as_str() {
                "xrsprite" => {
                    projects.insert(k);
                }
                "xratlas" => {
                    let source = format!("{}.xrsprite", k.trim_end_matches(".xratlas"));
                    if self.entries.contains_key(&source) {
                        todo.push(source);
                    }
                }
                _ => todo.extend(entry.users.iter().cloned()),
            }
        }
        if projects.is_empty() {
            return Err("Select sprite documents or their artwork".into());
        }
        Ok(projects)
    }

    /// Recook the current pixels, rig curves, overrides and material channels
    /// to sibling books. Only one cooked atlas is held in memory at a time.
    pub fn preview_reimport(&self, marked: &BTreeSet<String>) -> Result<Transaction> {
        let selected = self.sprite_projects(marked)?;
        let mut txn = Transaction::new(self)?;
        for key in self.selection(&selected)?.files {
            txn.watch(self, &key)?;
        }
        for key in selected {
            let (project, _) = Project::open_document(&self.unchanged(&key)?)?;
            let bundle = project.build().map_err(|e| format!("{key}: {e}"))?;
            let base = directory(&key);
            let mut book = bundle.book;
            if book.pages.len() != bundle.atlas.pages.len() || book.sprites != bundle.atlas.frames {
                return Err("Atlas layout mismatch".into());
            }
            for (page, src) in book.pages.iter_mut().zip(&bundle.atlas.pages) {
                if page.size != src.pixels.size() {
                    return Err(format!("{key}: page dimensions changed"));
                }
                let mut png = Vec::new();
                xrack_assets::write_rgba_png(&mut png, page.size, src.pixels.pixels())?;
                page.file = format!("{}.png", digest(&png));
                txn.write(&child(&base, &page.file), &png, false)?;
            }
            let name = key.rsplit_once('.').ok_or("Expected .xrsprite")?.0;
            let atlas = format!("{name}.xratlas");
            if let Some(e) = self.entries.get(&atlas)
                && !e.missing
            {
                self.unchanged(&atlas)?;
            }
            txn.write(&atlas, &book.encode()?, true)?;
            txn.summary.affected.insert(atlas);
            txn.summary
                .warnings
                .extend(bundle.warnings.into_iter().map(|v| format!("{key}: {v}")));
        }
        Ok(txn)
    }

    /// List healthy candidates by basename. Never choose the first of several matches.
    pub fn candidates(&self, missing: &str) -> Result<Vec<String>> {
        let entry = self
            .entries
            .get(missing)
            .ok_or("Unknown missing reference")?;
        if !entry.missing {
            return Err("Select a missing reference".into());
        }
        let leaf = missing.rsplit('/').next().ok_or("Missing file name")?;
        let mut choices = Vec::new();
        for (key, e) in &self.entries {
            if e.kind == entry.kind
                && e.problem.is_none()
                && key
                    .rsplit('/')
                    .next()
                    .is_some_and(|v| v.eq_ignore_ascii_case(leaf))
            {
                choices.push(key.clone());
            }
        }
        Ok(choices)
    }
    pub fn suggest(&self, marked: &BTreeSet<String>) -> Result<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for k in marked {
            let choices = self.candidates(k)?;
            if let [only] = choices.as_slice() {
                out.insert(k.clone(), only.clone());
            }
        }
        Ok(out)
    }
    /// Repair known reference fields only. Data with a content-addressed
    /// filename is restored at the expected path after checking its digest.
    pub fn preview_repair(&self, map: &BTreeMap<String, String>) -> Result<Transaction> {
        if map.is_empty() {
            return Err("Choose a missing reference and a local replacement".into());
        }
        let mut txn = Transaction::new(self)?;
        let mut edits = BTreeMap::<String, BTreeMap<String, String>>::new();
        for (from, to) in map {
            let old = self
                .entries
                .get(from)
                .filter(|e| e.missing && !e.users.is_empty())
                .ok_or_else(|| format!("Expected a missing reference {from}"))?;
            let entry = self
                .entries
                .get(to)
                .filter(|e| e.problem.is_none())
                .ok_or_else(|| format!("Choose a healthy target for {to}"))?;
            if old.kind != entry.kind && extension(from) != extension(to) {
                return Err(format!("Incompatible file types for {from}"));
            }
            let source = txn.watch(self, to)?;
            let stem = Path::new(from)
                .file_stem()
                .and_then(|v| v.to_str())
                .ok_or("Invalid missing filename")?;
            let hashed = stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit());
            let mut patches = Vec::new();
            let mut restore = hashed;
            for owner in &old.users {
                let rule = &self.entries[owner].kind;
                if Path::new(owner)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    // Content addresses are immutable, including material and module manifests.
                    restore = true;
                }

                let bases = self
                    .contexts
                    .get(owner)
                    .ok_or("Missing reference context")?;
                if bases.len() != 1 {
                    return Err(format!(
                        "{owner} is loaded from multiple directories. Repair it separately."
                    ));
                }
                let base = bases.first().ok_or("Missing root for reference")?;
                let relative = matches!(
                    rule.as_str(),
                    "tmj" | "tmx" | "tsx" | "tsj" | "tj" | "tx" | "gltf"
                );
                let new_link = rewrite::relative(base, to);
                if !relative && new_link.starts_with("../")
                    || matches!(rule.as_str(), "xratlas" | "xrsim")
                    || matches!(rule.as_str(), "xrsprite" | "xrm2d") && new_link.contains('/')
                {
                    restore = true;
                }
                let mut found = false;
                for raw in &self.cache[owner].links {
                    if resolve(base, raw, relative)? == *from {
                        patches.push((owner.clone(), raw.clone(), new_link.clone()));
                        found = true;
                    }
                }
                if !found {
                    return Err(format!("No reference field in {owner}"));
                }
            }
            if restore {
                if !entry.dependencies.is_empty() {
                    return Err(format!("{to} must be restored with its dependency subtree"));
                }
                if hashed && txn.identity(&source)? != stem {
                    return Err(format!("Replacement content does not match {from}"));
                }
                txn.copy(from, &source, false)?;
                txn.summary.affected.insert(from.clone());
                txn.summary.warnings.push(format!("{to} → {from}"));
            } else {
                txn.missing(from);
                for (owner, raw, link) in patches {
                    txn.expect_link(&owner, to);
                    edits.entry(owner).or_default().insert(raw, link);
                }
            }
        }
        for (owner, replacements) in edits {
            let file = self.unchanged(&owner)?;
            let data = read(&file, 64 << 20)?;
            let next = rewrite::document(&self.entries[&owner].kind, &data, &replacements)?;
            txn.revise(&owner, &data, &next)?;
        }
        Ok(txn)
    }
}
