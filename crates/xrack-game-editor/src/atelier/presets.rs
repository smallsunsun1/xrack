//! Artist-authored recipes share .xrvfxlib files with templates, tables
//! and graph functions. Updating a recipe keeps all unrelated exports.
use super::{Result, folder, lock_directory, publish, read};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
};
use xrack_game::{
    content::digest,
    vfx::{EffectRecipe, Module},
};

#[derive(Default)]
pub struct RecipeLibrary {
    module: Module,
    opened: Option<(PathBuf, String)>,
}
fn path(file: &Path) -> Result<PathBuf> {
    if file.extension().is_none_or(|v| v != "xrvfxlib") || file.is_symlink() {
        return Err("Use a local file with the .xrvfxlib extension".into());
    }
    Ok(folder(file)
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join(file.file_name().ok_or("Choose a filename")?))
}
fn valid(name: &str, recipe: &EffectRecipe) -> Result<()> {
    if name.trim().is_empty()
        || name.len() > 64
        || name
            .chars()
            .any(|k| k.is_control() || matches!(k, '/' | '\\'))
    {
        return Err("Choose a short unique recipe name".into());
    }
    recipe.validate()
}
impl RecipeLibrary {
    pub fn open(file: &Path) -> Result<Self> {
        let file = path(file)?;
        let bytes = read(&file, 32 << 20)?;
        let module: Module = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if module.recipes.len() > 1024 {
            return Err("Too many recipes in one library".into());
        }
        for (key, recipe) in &module.recipes {
            valid(key, recipe)?;
        }
        Ok(Self {
            opened: Some((file, digest(&bytes))),
            module,
        })
    }
    pub fn path(&self) -> Option<&Path> {
        self.opened.as_ref().map(|(p, _)| p.as_path())
    }
    pub fn recipes(&self) -> &BTreeMap<String, EffectRecipe> {
        &self.module.recipes
    }
    pub fn save(&mut self, file: &Path, key: &str, recipe: EffectRecipe) -> Result<()> {
        valid(key, &recipe)?;
        let file = path(file)?;
        let _guard = lock_directory(folder(&file))?;
        let prior = self.opened.as_ref().filter(|(p, _)| *p == file);
        if let Some((_, hash)) = prior {
            if digest(&read(&file, 32 << 20)?) != *hash {
                return Err("Library changed on disk. Reopen before saving.".into());
            }
        } else if file.exists() {
            return Err("Open the existing library before editing it".into());
        }
        let mut module = if prior.is_some() {
            self.module.clone()
        } else {
            Module::default()
        };
        module.recipes.insert(key.into(), recipe);
        let data = serde_json::to_vec_pretty(&module).map_err(|e| e.to_string())?;
        if module.recipes.len() > 1024 || data.len() > 32 << 20 {
            return Err("Effect module exceeds its size limit".into());
        }
        if prior.is_some() {
            publish(&file, &data)?;
        } else {
            let mut tmp =
                tempfile::NamedTempFile::new_in(folder(&file)).map_err(|e| e.to_string())?;
            tmp.write_all(&data)
                .and_then(|_| tmp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            tmp.persist_noclobber(&file).map_err(|e| e.to_string())?;
        }
        self.module = module;
        self.opened = Some((file, digest(&data)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recipe_save_preserves_unrelated_exports_and_detects_another_writer() -> Result<()> {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("stars.xrvfxlib");
        std::fs::write(&file, r#"{"templates":{"glow":{"name":"glow"}}}"#).unwrap();
        let r = EffectRecipe::default();
        assert!(
            RecipeLibrary::default()
                .save(&file, "star", r.clone())
                .is_err()
        );
        let mut a = RecipeLibrary::open(&file)?;
        let mut b = RecipeLibrary::open(&file)?;
        a.save(&file, "star", r.clone())?;
        assert!(b.save(&file, "other", r.variant(1)).is_err());
        let loaded = RecipeLibrary::open(&file)?;
        assert_eq!(loaded.recipes()["star"], r);
        assert!(loaded.module.templates.contains_key("glow"));
        Ok(())
    }
}
