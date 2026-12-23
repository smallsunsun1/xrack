//! A browser release contains only the verified AOT game, WebGPU host and
//! page. Never run a build script or choose an executable from project data.
mod actors;
mod hud;
use super::{Editor, invalid};
use crate::logic::{ActorSource, NAME};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

pub(super) fn prepare(editor: &Editor, root: &Path, out: &Path) -> io::Result<()> {
    fs::create_dir(out)?;
    let catalog = &editor.levels.catalog;
    if !catalog.modules().is_empty() {
        return Err(io::Error::other(format!(
            "Web player requires linked Rust modules: {}",
            catalog
                .modules()
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    let mut code = Vec::<u8>::new();
    let mut sources = BTreeSet::new();
    for (i, (_, map)) in editor.documents().enumerate() {
        if map.scene.scenery.is_some() {
            return Err(invalid(
                "Export the authored scene before splitting native streaming cells",
            ));
        }
        for p in &map.objects {
            if let Some(actor) = crate::play::read::<ActorSource>(map, p.id, NAME) {
                sources.insert(actor.source);
            }
        }
        fs::write(out.join(format!("{i}.xrscene")), map.to_scene()?)?;
    }
    for (i, source) in sources.iter().enumerate() {
        actors::actor(&mut code, i, source)?;
    }
    hud::emit(&mut code, editor, root)?;
    let loaded = editor
        .assets
        .iter()
        .map(|(k, mesh)| {
            let asset = mesh
                .asset()
                .ok_or_else(|| invalid("Web mesh was not loaded"))?;
            Ok((k.clone(), asset.clone()))
        })
        .collect::<io::Result<BTreeMap<_, _>>>()?;
    let (meshes, blob) = xrack_compiler::codegen::generate_mesh_library(&loaded, "meshes.bin")
        .map_err(io::Error::other)?;
    fs::write(out.join("meshes.bin"), blob)?;
    writeln!(code, "mod meshes {{ {meshes} }}")?;
    fs::write(out.join("scenes.json"), catalog.encode()?)?;
    let settings = if let Some(settings) = editor.levels.interface.settings() {
        fs::write(
            out.join("play.json"),
            serde_json::to_vec(settings.as_ref())?,
        )?;
        "Some(include_bytes!(\"play.json\").as_slice())"
    } else {
        "None"
    };
    let input = fs::read(root.join("assets.json"))?;
    let identity = xrack_game::content::digest(&input);
    writeln!(
        code,
        "pub(super) fn load()->::std::io::Result<super::Project>{{
        use ::xrack_game_editor::assets::Assets;
        let mut assets=Assets::default();"
    )?;
    for i in 0..sources.len() {
        writeln!(code, "actor_{i}::install();")?;
    }
    for key in loaded.keys() {
        writeln!(
            code,
            "assets.meshes.insert({key:?}.into(),::xrack_runtime::MeshAsset3D::new(meshes::__xr_scene_mesh({key:?}).ok_or_else(||::std::io::Error::other(\"Corrupt mesh pack\"))?));"
        )?;
    }
    for (i, (key, texture)) in editor.images.iter().enumerate() {
        let (w, h) = (texture.width(), texture.height());
        if w <= 0 || h <= 0 || texture.rgba().len() as i64 != w * h * 4 {
            return Err(invalid("Expected a decoded RGBA texture for Web"));
        }
        fs::write(out.join(format!("t{i}.rgba")), texture.rgba())?;
        writeln!(
            code,
            "assets.images.insert({key:?}.into(),::xrack_runtime::TextureData2D::from_rgba8({w},{h},include_bytes!(\"t{i}.rgba\").to_vec()));"
        )?;
    }
    for (i, (key, sound)) in editor.sounds.iter().enumerate() {
        let mut file = io::BufWriter::new(fs::File::create(out.join(format!("s{i}.pcm")))?);
        for value in sound.stereo().iter() {
            file.write_all(&value.to_le_bytes())?;
        }
        file.flush()?;
        writeln!(
            code,
            "assets.sounds.insert({key:?}.into(),super::sound(include_bytes!(\"s{i}.pcm\"))?);"
        )?;
    }
    writeln!(
        code,
        "super::Project::open(assets,{identity:?},include_bytes!(\"scenes.json\"),{settings},vec!["
    )?;
    for i in 0..catalog.names().len() {
        writeln!(code, "include_bytes!(\"{i}.xrscene\").as_slice(),")?;
    }
    writeln!(code, "])}}")?;
    let total = fs::read_dir(out)?.try_fold(code.len() as u64, |n, f| -> io::Result<u64> {
        Ok(n.saturating_add(f?.metadata()?.len()))
    })?;
    if total > 256 << 20 {
        return Err(invalid(
            "Web bundle inputs exceed 256 MiB. Split the project or reduce embedded resources",
        ));
    }
    fs::write(out.join("project.rs"), code)
}

fn remap(from: &Path, to: &str) -> std::ffi::OsString {
    let mut flag = std::ffi::OsString::from("--remap-path-prefix=");
    flag.push(from);
    flag.push("=");
    flag.push(to);
    flag
}

fn build_flags(root: &Path, tools: &Path) -> std::ffi::OsString {
    // Match examples/web/build.sh, including user-provided compiler options.
    let mut flags = std::env::var_os("CARGO_ENCODED_RUSTFLAGS").unwrap_or_else(|| {
        std::env::var("RUSTFLAGS")
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("\x1f")
            .into()
    });
    let mut add = |path: &Path, to: &str| {
        if !flags.is_empty() {
            flags.push("\x1f");
        }
        flags.push(remap(path, to));
    };
    let home = std::env::home_dir();
    if let Some(home) = &home {
        add(home, "/home");
    }
    add(root, "/xrack");
    if let Some(cargo) = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| home.map(|h| h.join(".cargo")))
    {
        add(&cargo.join("registry/src"), "/deps");
    }
    add(tools, "/build");
    flags
}

pub(super) fn publish(sdk: &Path, generated: &Path, output: &Path) -> io::Result<()> {
    let root = sdk.canonicalize()?;
    let package = root.join("bindings/web/studio");
    if !package.join("Cargo.toml").is_file()
        || !root
            .join("crates/xrack-game-editor/player/browser.rs")
            .is_file()
    {
        return Err(invalid(
            "Choose a trusted XRack checkout with the Studio Web SDK",
        ));
    }
    let compiler = root.join("bazel-bin/crates/xrack-compiler/xrackc");
    let generator = root.join(".tools/wasm-sdk/bin/wasm-bindgen");
    let tools = root.join(".tools/cargo-build/studio-web");
    let compiler = if compiler.is_file() {
        compiler
    } else {
        return Err(invalid(
            "Build //crates/xrack-compiler:xrackc in the Web SDK first",
        ));
    };
    let instance = generated.canonicalize()?;
    fs::create_dir_all(&tools)?;
    // Keep the SDK output reserved through wasm-bindgen. Cargo's own lock
    // ends before packaging and another release could replace the binary.
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(tools.join("studio.lock"))?;
    lock.try_lock()
        .map_err(|e| io::Error::other(format!("Cannot reserve the Studio Web SDK output: {e}")))?;
    // Cargo runs from the selected SDK, not from an authored project.
    let status = Command::new("cargo")
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", &tools)
        .env("CARGO_ENCODED_RUSTFLAGS", build_flags(&root, &tools))
        .env("XRACKC", compiler)
        .env("XRACK_GAME_MODULE", instance.join("project.rs"))
        .args([
            "rustc",
            "--lib",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--manifest-path",
        ])
        .arg(package.join("Cargo.toml"))
        // Apply the per-export path only to the final crate. Otherwise a
        // fresh staging name would invalidate the entire dependency cache.
        .arg("--")
        .arg(remap(&instance, "/project"))
        .status()?;
    if !status.success() {
        return Err(invalid("WebAssembly build failed. See Cargo diagnostics"));
    }
    let bindgen = if generator.is_file() {
        generator
    } else {
        "wasm-bindgen".into()
    };
    let status = Command::new(bindgen)
        .current_dir(&root)
        .args(["--target", "web", "--remove-name-section", "--out-dir"])
        .arg(output)
        .arg(tools.join("wasm32-unknown-unknown/release/xrack_studio_web.wasm"))
        .status()?;
    if !status.success() {
        return Err(invalid(
            "wasm-bindgen failed. Install the version from the XRack Web SDK",
        ));
    }
    for file in ["index.html", "player.js", "Hack-Regular.txt"] {
        let original = if file == "Hack-Regular.txt" {
            root.join("examples/web").join(file)
        } else {
            package.join(file)
        };
        fs::copy(original, output.join(file))?;
    }
    let mut header = [0u8; 8];
    std::io::Read::read_exact(
        &mut fs::File::open(output.join("xrack_studio_web_bg.wasm"))?,
        &mut header,
    )?;
    if &header != b"\0asm\x01\0\0\0" || !output.join("xrack_studio_web.js").is_file() {
        return Err(invalid("Incomplete WebAssembly player"));
    }
    Ok(())
}
