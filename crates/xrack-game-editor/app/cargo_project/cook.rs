//! Studio can cook a declared external view once per operation. A fresh
//! archive may travel with a cached binary only if the entire generated
//! Rust source is identical to that package's actual Cargo output.
use super::{Build, build, invalid, run};
use std::{
    env, fs,
    hash::{DefaultHasher, Hasher},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};

pub(super) struct Cooked {
    folder: tempfile::TempDir,
    token: String,
}

pub(super) fn compiler() -> Option<PathBuf> {
    if let Some(exe) = env::var_os("XRACKC") {
        return Some(exe.into());
    }
    let file = env::current_exe()
        .ok()?
        .with_file_name(format!("xrackc{}", env::consts::EXE_SUFFIX));
    file.is_file().then_some(file)
}

impl Build {
    pub(super) fn cook_ui(&self) -> io::Result<Option<Cooked>> {
        let (Some(entry), Some(compiler)) = (&self.external_ui, compiler()) else {
            return Ok(None);
        };
        let root = self
            .manifest
            .parent()
            .ok_or_else(|| invalid("Missing game folder"))?;
        if entry.starts_with('-')
            || entry.contains(['\r', '\n'])
            || !Path::new(entry)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(invalid("external-ui must be a package-relative file"));
        }
        let input = build::project_path(root, entry)?;
        if !input.is_file() || input.extension().is_none_or(|s| s != "xr") {
            return Err(invalid("Expected an XRack UI entry file"));
        }
        let folder = tempfile::Builder::new().prefix("xrack-export-").tempdir()?;
        let code = folder.path().join("xrack_ui.rs");
        run(Command::new(compiler)
            .env_remove("XRACK_STUDIO_UI")
            .current_dir(root)
            .args(["--cargo", "--cargo-facade", "--rust-external-assets"])
            .arg(entry)
            .arg("-o")
            .arg(&code))?;
        if !folder.path().join("xrack_ui.xra").is_file() {
            return Err(invalid("Compiler did not emit the external UI archive"));
        }
        // A cache hint only. checked_folder rechecks every byte on each
        // host and target build, including when Cargo says it is fresh.
        let mut hash = DefaultHasher::new();
        let mut source = fs::File::open(code)?;
        let mut buffer = [0; 32 * 1024];
        loop {
            let n = source.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.write(&buffer[..n]);
        }
        let token = format!("{:016x}:{}", hash.finish(), input.display());
        Ok(Some(Cooked { folder, token }))
    }
}

pub(super) fn configure(cmd: &mut Command, prepared: Option<&Cooked>) {
    if let Some(ui) = prepared {
        cmd.env("XRACK_STUDIO_UI", &ui.token);
    } else {
        cmd.env_remove("XRACK_STUDIO_UI");
    }
}

pub(super) fn checked_folder(
    native: Option<PathBuf>,
    prepared: Option<&Cooked>,
) -> io::Result<Option<PathBuf>> {
    let Some(ui) = prepared else {
        return Ok(native);
    };
    let output = native
        .ok_or_else(|| invalid("external-ui requires compile_external_assets in build.rs"))?;
    let path = ui.folder.path();
    if !same_file(&path.join("xrack_ui.rs"), &output.join("xrack_ui.rs"))? {
        return Err(invalid(
            "Generated UI changed during the build or differs from build.rs. Check external-ui and rebuild.",
        ));
    }
    Ok(Some(path.to_owned()))
}

fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    let mut a = fs::File::open(a)?;
    let mut b = fs::File::open(b)?;
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut x = [0; 32 * 1024];
    let mut y = [0; 32 * 1024];
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identical_interface_can_replace_only_the_archive() -> io::Result<()> {
        let ui = Cooked {
            folder: tempfile::tempdir()?,
            token: "probe".into(),
        };
        let original = tempfile::tempdir()?;
        let source = original.path().join("xrack_ui.rs");
        let new = ui.folder.path().join("xrack_ui.rs");
        let mut code = vec![b'a'; 65537];
        fs::write(&source, &code)?;
        fs::write(&new, &code)?;
        fs::write(original.path().join("xrack_ui.xra"), b"old")?;
        fs::write(ui.folder.path().join("xrack_ui.xra"), b"new")?;
        let check = || checked_folder(Some(original.path().to_owned()), Some(&ui));
        let picked = check()?.unwrap();
        assert_eq!(fs::read(picked.join("xrack_ui.xra"))?, b"new");
        assert_eq!(fs::read(original.path().join("xrack_ui.xra"))?, b"old");
        assert!(checked_folder(None, Some(&ui)).is_err());
        *code.last_mut().unwrap() = b'b';
        fs::write(&new, &code)?;
        assert!(check().is_err(), "same-sized Rust edit");
        fs::write(&new, &code[..65536])?;
        assert!(check().is_err(), "truncated generated Rust");
        fs::remove_file(source)?;
        assert!(check().is_err(), "missing package proof");
        assert!(checked_folder(None, None)?.is_none());
        Ok(())
    }
}
