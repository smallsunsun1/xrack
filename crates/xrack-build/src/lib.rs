//! Compile an XRack UI from a Cargo build script.
use std::{env, io, path::Path, path::PathBuf, process::Command};

#[cfg(feature = "bundled")]
mod bundled;

/// Compile an entry point into the file consumed by `xrack::include_modules!()`.
///
/// The released crate uses its host compiler package by default. Set `XRACKC`
/// to the path of an alternative compiler when working on XRack itself.
pub fn compile(input: impl AsRef<Path>) -> io::Result<()> {
    compile_into(input.as_ref(), "xrack_ui.rs", &[])
}

/// Compile an AOT UI and expose the public component APIs to JS and TypeScript.
/// Pair with `xrack::include_web_modules!()` in a wasm-bindgen cdylib.
pub fn compile_web(input: impl AsRef<Path>) -> io::Result<()> {
    compile_web_into(input.as_ref(), "xrack_ui.rs", "xrack_web.rs")
}

/// Compile an independent .xr file and its complete web interface. Exported
/// JavaScript classes and TypeScript declaration names must be unique across groups.
pub fn compile_web_group(input: impl AsRef<Path>, group: &str) -> io::Result<()> {
    if !valid_group(group) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid browser group name",
        ));
    }
    compile_web_into(
        input.as_ref(),
        &format!("xrack_group_{group}.rs"),
        &format!("xrack_web_{group}.rs"),
    )
}

fn valid_group(group: &str) -> bool {
    !group.is_empty()
        && group
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn compile_web_into(input: &Path, file: &str, bindings: &str) -> io::Result<()> {
    if cfg!(feature = "live-reload") {
        return Err(io::Error::other(
            "browser bindings require AOT compilation without live-reload",
        ));
    }
    compile_into(input, file, &[])?;
    let (out, compiler) = build_tools()?;
    let status = Command::new(compiler)
        .args(["--emit", "web-bindings"])
        .arg(input)
        .arg("-o")
        .arg(out.join(bindings))
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "xrackc failed to generate web bindings for {} ({status})",
            input.display()
        )));
    }
    Ok(())
}

/// Compile selected roots and their dependencies to an independent AOT file.
/// Include each group in its own Rust module with `xrack::include_modules!("group")`.
/// Keep roots that exchange generated types in the same group.
pub fn compile_group(input: impl AsRef<Path>, group: &str, roots: &[&str]) -> io::Result<()> {
    if !valid_group(group) || roots.is_empty() || roots.iter().any(|root| root.trim().is_empty()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "use a nonempty ASCII group name (letters, digits, _) and at least one component",
        ));
    }
    compile_into(input.as_ref(), &format!("xrack_group_{group}.rs"), roots)
}

fn compile_into(input: &Path, file: &str, roots: &[&str]) -> io::Result<()> {
    let (out, compiler) = build_tools()?;
    let mut command = Command::new(&compiler);
    command.args(["--cargo", "--cargo-facade"]);
    for root in roots {
        command.arg("--rust-component").arg(root);
    }
    if cfg!(feature = "live-reload") && roots.is_empty() {
        let path = compiler
            .to_str()
            .ok_or_else(|| io::Error::other("xrackc path must be UTF-8"))?;
        if path.contains(['\r', '\n']) {
            return Err(io::Error::other("invalid xrackc path for live reload"));
        }
        println!("cargo::rustc-env=XRACK_LIVE_COMPILER={path}");
        command.arg("--live-reload").arg(input.canonicalize()?);
    } else {
        command.arg(input);
    }
    let status = command.arg("-o").arg(out.join(file)).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "xrackc failed to compile {} ({status})",
            input.display()
        )))
    }
}

#[cfg(feature = "bundled")]
fn bundled_compiler(out: &Path) -> io::Result<PathBuf> {
    bundled::materialize(out)
}

#[cfg(not(feature = "bundled"))]
fn bundled_compiler(_: &Path) -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "this build of xrack-build has no bundled compiler; set XRACKC",
    ))
}

fn build_tools() -> io::Result<(PathBuf, PathBuf)> {
    println!("cargo::rerun-if-env-changed=XRACKC");
    println!("cargo::rerun-if-env-changed=XRACK_IMPORT_PATH");
    let out = env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("xrack-build requires OUT_DIR in a Cargo build script"))?;
    let compiler = if let Some(path) = env::var_os("XRACKC") {
        let path = PathBuf::from(path).canonicalize()?;
        println!("cargo::rerun-if-changed={}", path.display());
        path
    } else {
        bundled_compiler(&out)?
    };
    Ok((out, compiler))
}

/// Generate only the requested SDK components and their dependencies.
/// Include the resulting Rust module with xrack::include_widgets!().
/// This is always ahead-of-time, even when another UI uses live reload.
pub fn widgets(names: &[&str]) -> io::Result<()> {
    if names.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "select at least one SDK widget",
        ));
    }
    let (out, compiler) = build_tools()?;
    let imports = env::var_os("XRACK_IMPORT_PATH").unwrap_or_default();
    let installed = compiler
        .parent()
        .and_then(Path::parent)
        .map(|path| path.join("share"));
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_owned);
    let ui = env::split_paths(&imports)
        .filter(|path| !path.as_os_str().is_empty())
        .chain(installed)
        .chain(source)
        .map(|root| root.join("xrack/ui"))
        .find(|ui| ui.is_dir())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no XRack UI library. Set XRACK_IMPORT_PATH to the directory containing xrack/ui",
            )
        })?;
    println!("cargo::rerun-if-changed={}", ui.display());
    let mut cmd = Command::new(compiler);
    cmd.args(["--emit", "rust-widgets"]);
    for name in names {
        cmd.arg("--rust-component").arg(name);
    }
    let status = cmd
        .arg("-o")
        .arg(out.join("xrack_widgets.rs"))
        .arg(ui)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "xrackc failed to generate SDK widgets ({status})"
        )));
    }
    Ok(())
}
