//! Compile an XRack UI from a Cargo build script.
use std::{env, io, path::Path, path::PathBuf, process::Command};

#[cfg(feature = "bundled")]
mod bundled;

#[cfg(feature = "derive")]
pub use xrack_macros::item_source;

/// Publish the interfaces derived from Rust to this Cargo package's direct
/// dependents. Use a unique links key and keep generated files under OUT_DIR.
pub fn export_items(source: &str) -> io::Result<PathBuf> {
    let root = env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("export_items must run in build.rs"))?;
    let package = env::var("CARGO_PKG_NAME").map_err(io::Error::other)?;
    let entry = root.join(format!("{package}.xr"));
    if std::fs::read_to_string(&entry).as_deref().ok() != Some(source) {
        std::fs::write(&entry, source)?;
    }
    println!("cargo::metadata=XRACK_ITEM_API={}", entry.display());
    Ok(entry)
}

/// Opt a provider into the consuming app's registration list. Its register()
/// function returns one guard and must be called on the UI thread.
pub fn export_package(source: &str) -> io::Result<PathBuf> {
    let path = export_items(source)?;
    let package = env::var("CARGO_PKG_NAME").map_err(io::Error::other)?;
    println!("cargo::metadata=XRACK_ITEM_PROVIDER={package}");
    Ok(path)
}

// A package can inherit a renamed dependency from its workspace. Cargo
// passes the provider package name via links metadata, but Rust code must
// refer to the member's local crate identifier.
fn workspace_providers(file: &Path, doc: &toml::Table) -> io::Result<toml::Table> {
    let inherited = doc
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .is_some_and(|deps| {
            deps.values()
                .any(|d| d.get("workspace").and_then(toml::Value::as_bool) == Some(true))
        });
    let Some(root) = file.parent().filter(|_| inherited) else {
        return Ok(Default::default());
    };
    let explicit = doc
        .get("package")
        .and_then(|p| p.get("workspace"))
        .and_then(toml::Value::as_str)
        .map(|dir| root.join(dir));
    for dir in explicit
        .as_deref()
        .into_iter()
        .chain(root.ancestors().take_while(|_| explicit.is_none()))
    {
        let path = dir.join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let path = path.canonicalize()?;
        println!("cargo::rerun-if-changed={}", path.display());
        let manifest = std::fs::read_to_string(path)?
            .parse::<toml::Table>()
            .map_err(io::Error::other)?;
        if let Some(workspace) = manifest.get("workspace") {
            return Ok(workspace
                .get("dependencies")
                .and_then(toml::Value::as_table)
                .cloned()
                .unwrap_or_default());
        }
    }
    Ok(Default::default())
}

fn emit_registrations(out: &Path) -> io::Result<()> {
    let mut providers = std::collections::BTreeSet::new();
    for (key, value) in env::vars_os() {
        if key
            .to_str()
            .is_some_and(|s| s.starts_with("DEP_") && s.ends_with("_XRACK_ITEM_PROVIDER"))
        {
            providers.insert(
                value
                    .into_string()
                    .map_err(|_| io::Error::other("invalid provider name"))?,
            );
        }
    }
    let mut registrations = String::from(
        "(|| -> ::core::result::Result<::std::vec::Vec<::xrack::CustomItemRegistration>,::std::string::String>{Ok(::std::vec![",
    );
    if !providers.is_empty() {
        let file = PathBuf::from(
            env::var_os("CARGO_MANIFEST_DIR")
                .ok_or_else(|| io::Error::other("missing Cargo manifest directory"))?,
        )
        .join("Cargo.toml");
        println!("cargo::rerun-if-changed={}", file.display());
        let manifest = std::fs::read_to_string(&file)?
            .parse::<toml::Table>()
            .map_err(io::Error::other)?;
        let workspace = workspace_providers(&file, &manifest)?;
        for package in providers {
            let local = manifest
                .get("dependencies")
                .and_then(toml::Value::as_table)
                .and_then(|deps| {
                    deps.iter().find_map(|(n, d)| {
                        let d = if d.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                            workspace.get(n)?
                        } else {
                            d
                        };
                        (d.get("package").and_then(toml::Value::as_str).unwrap_or(n) == package)
                            .then_some(n)
                    })
                })
                .unwrap_or(&package)
                .replace('-', "_");
            if local.is_empty()
                || !local
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            {
                return Err(io::Error::other("invalid provider crate identifier"));
            }
            registrations.push_str(&format!("::{local}::register()?,"));
        }
    }
    registrations.push_str("])})()");
    std::fs::write(out.join("xrack_packages.rs"), registrations)
}

/// Compile an entry point into the file consumed by `xrack::include_modules!()`.
///
/// The released crate uses its host compiler package by default. Set `XRACKC`
/// to the path of an alternative compiler when working on XRack itself.
pub fn compile(input: impl AsRef<Path>) -> io::Result<()> {
    compile_into(input.as_ref(), "xrack_ui.rs", &[])
}

/// Compile a game UI without linking its art into the player.
///
/// Mobile and web hosts can mount platform storage with the generated
/// `xrack_assets_from` entry point before constructing the first component.
///
/// Ship the returned archive next to the executable, in its `content`
/// subdirectory, or in macOS `Contents/Resources`. For `cargo run` and
/// `cargo test` the build directory is also searched at runtime. The
/// installed executable never needs an absolute path to the build tree.
/// This explicitly selects ahead-of-time compilation, even with live reload.
pub fn compile_external_assets(input: impl AsRef<Path>) -> io::Result<PathBuf> {
    let out = compile_ui(input.as_ref(), "xrack_ui.rs", &[], true)?;
    let dir = out
        .to_str()
        .filter(|path| !path.contains(['\r', '\n']) && out.is_absolute())
        .ok_or_else(|| io::Error::other("invalid native asset output directory"))?;
    let pack = out.join("xrack_ui.xra");
    if !pack.is_file() {
        return Err(io::Error::other(
            "xrackc did not produce the native asset archive",
        ));
    }
    println!("cargo::rustc-env=XRACK_CARGO_ASSET_DIR={dir}");
    Ok(pack)
}

/// Generate the native Rust interface for exported CustomItem components.
/// Include it in the implementation crate with xrack::include_item_api!().
pub fn item_api(input: impl AsRef<Path>) -> io::Result<()> {
    let input = input.as_ref();
    let (out, compiler) = build_tools()?;
    let entry = input.canonicalize()?;
    let path = entry
        .to_str()
        .filter(|path| !path.contains(['\r', '\n']))
        .ok_or_else(|| io::Error::other("invalid native item entry path"))?;
    println!("cargo::rerun-if-changed={path}");
    // A Cargo 'links' key exposes this metadata to direct consumers, even
    // when the dependency lives in a registry or is renamed by the app.
    println!("cargo::metadata=XRACK_ITEM_API={path}");
    println!(
        "cargo::rustc-env=XRACK_ITEM_API={}",
        out.join("xrack_item_api.rs").display()
    );
    let status = ui_compiler(compiler)?
        .args(["--emit", "item-api"])
        .arg(input)
        .arg("-o")
        .arg(out.join("xrack_item_api.rs"))
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "xrackc failed to generate the item API for {} ({status})",
            input.display()
        )));
    }
    Ok(())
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
    let status = ui_compiler(compiler)?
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

/// A compiler built by Bazel has no installed share directory. Only a
/// workspace copy of xrack-build can contribute this source fallback.
fn checkout_imports(
    manifest: &Path,
    compiler: &Path,
    configured: &std::ffi::OsStr,
) -> io::Result<Option<std::ffi::OsString>> {
    let Some(root) = manifest.parent() else {
        return Ok(None);
    };
    if !root.is_absolute()
        || !root.ends_with("crates")
        || !root.join("xrack/ui").is_dir()
        || compiler
            .parent()
            .and_then(Path::parent)
            .is_some_and(|prefix| prefix.join("share/xrack/ui").is_dir())
    {
        return Ok(None);
    }
    let mut paths: Vec<_> = env::split_paths(configured)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    if paths.iter().any(|dir| dir.join("xrack/ui").is_dir()) {
        return Ok(None);
    }
    paths.push(root.to_owned());
    Ok(Some(env::join_paths(paths).map_err(io::Error::other)?))
}

/// Expose only files exported by direct dependencies to this compiler process.
/// Other files in a provider's OUT_DIR are private to that build script.
fn ui_compiler(compiler: PathBuf) -> io::Result<Command> {
    let mut command = Command::new(&compiler);
    if let Some(imports) = checkout_imports(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &compiler,
        &env::var_os("XRACK_IMPORT_PATH").unwrap_or_default(),
    )? {
        command.env("XRACK_IMPORT_PATH", imports);
    }
    let mut entries = std::collections::BTreeMap::new();
    for (name, path) in env::vars_os() {
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("DEP_") || !name.ends_with("_XRACK_ITEM_API") {
            continue;
        }
        let path = PathBuf::from(path);
        let Some(file) = path.file_name() else {
            continue;
        };
        if let Some(previous) = entries.insert(file.to_owned(), path.clone())
            && previous != path
        {
            return Err(io::Error::other(format!(
                "ambiguous native item import: {} and {}",
                previous.display(),
                path.display()
            )));
        }
    }
    if !entries.is_empty() {
        command.env(
            "XRACK_ITEM_FILES",
            env::join_paths(entries.values()).map_err(io::Error::other)?,
        );
    }
    Ok(command)
}

fn compile_into(input: &Path, file: &str, roots: &[&str]) -> io::Result<()> {
    compile_ui(input, file, roots, false).map(|_| ())
}

fn prepared_asset(line: &str) -> bool {
    let Some(extension) = line
        .strip_prefix("cargo::rerun-if-changed=")
        .and_then(|p| Path::new(p).extension())
        .and_then(|s| s.to_str())
    else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "glb"
            | "gltf"
            | "bin"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "svg"
            | "hdr"
            | "ktx2"
            | "wgsl"
            | "otf"
            | "ttf"
            | "ftl"
    )
}

// In an opt-in Studio build the editor cooks the view before running Cargo.
// It supplies a key derived from the generated Rust and verifies the full
// source in OUT_DIR before using the fresh archive. A normal Cargo command
// and all other packages keep their original input tracking.
fn run_ui_compiler(
    command: &mut Command,
    input: &Path,
    external: bool,
) -> io::Result<std::process::ExitStatus> {
    if !external {
        return command.status();
    }
    println!("cargo::rerun-if-env-changed=XRACK_STUDIO_UI");
    let token = env::var("XRACK_STUDIO_UI").unwrap_or_default();
    let Some((_, entry)) = token
        .split_once(':')
        .filter(|(key, _)| key.len() == 16 && key.bytes().all(|c| c.is_ascii_hexdigit()))
    else {
        return command.status();
    };
    if input.canonicalize()? != Path::new(entry) {
        return command.status();
    }

    let output = command.stderr(std::process::Stdio::inherit()).output()?;
    for line in std::str::from_utf8(&output.stdout)
        .map_err(io::Error::other)?
        .lines()
    {
        if prepared_asset(line) {
            continue;
        }
        println!("{line}");
    }
    Ok(output.status)
}

fn compile_ui(input: &Path, file: &str, roots: &[&str], external: bool) -> io::Result<PathBuf> {
    let (out, compiler) = build_tools()?;
    emit_registrations(&out)?;
    let mut command = ui_compiler(compiler.clone())?;
    command.args(["--cargo", "--cargo-facade"]);
    for root in roots {
        command.arg("--rust-component").arg(root);
    }
    if external {
        command.arg("--rust-external-assets").arg(input);
    } else if cfg!(feature = "live-reload") && roots.is_empty() {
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
    command.arg("-o").arg(out.join(file));
    let status = run_ui_compiler(&mut command, input, external)?;
    if status.success() {
        Ok(out)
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
    println!("cargo::rerun-if-env-changed=XRACK_ITEM_FILES");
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prepared_views_leave_source_and_unknown_inputs_watched() {
        for suffix in ["xr", "rs", "json", "toml", "unknown"] {
            assert!(!prepared_asset(&format!(
                "cargo::rerun-if-changed=ui/file.{suffix}"
            )));
        }
        for path in ["hero.glb", "scene/地面.PNG", "materials/cloth.wgsl"] {
            assert!(prepared_asset(&format!("cargo::rerun-if-changed={path}")));
        }
        assert!(!prepared_asset("cargo::warning=hero.glb"));
        assert!(!prepared_asset(
            "cargo::rerun-if-env-changed=XRACK_STUDIO_UI"
        ));
    }

    #[test]
    fn compiler_search_keeps_user_and_installed_modules_ahead_of_checkout() -> io::Result<()> {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let Some(crates) = manifest
            .parent()
            .filter(|p| p.ends_with("crates") && p.join("xrack/ui").is_dir())
        else {
            return Ok(());
        };
        let custom = manifest.join("local-items");
        let compiler = manifest.join("bin/xrackc");
        let path = checkout_imports(manifest, &compiler, custom.as_os_str())?.unwrap();
        assert_eq!(
            env::split_paths(&path).collect::<Vec<_>>(),
            [custom, crates.to_owned()]
        );
        assert_eq!(
            checkout_imports(manifest, &compiler, crates.as_os_str())?,
            None
        );
        assert_eq!(
            checkout_imports(Path::new("registry/xrack-build"), &compiler, "".as_ref())?,
            None
        );
        Ok(())
    }
}
