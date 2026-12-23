//! Cargo owns compilation and selects the platform linker. The project
//! owns its embedded assets and entry point. No editor code is linked.
use super::{Build, build::run, invalid};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(clap::ValueEnum, Clone, Copy)]
pub(crate) enum Platform {
    Web,
    Ios,
    IosSimulator,
    Android,
    AndroidX86_64,
}
impl Platform {
    fn target(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Web => ("wasm32-unknown-unknown", "cdylib", "wasm"),
            Self::Ios => ("aarch64-apple-ios", "staticlib", "a"),
            Self::IosSimulator => ("aarch64-apple-ios-sim", "staticlib", "a"),
            Self::Android => ("aarch64-linux-android", "cdylib", "so"),
            Self::AndroidX86_64 => ("x86_64-linux-android", "cdylib", "so"),
        }
    }
}
impl Build {
    pub(super) fn export(
        &self,
        platform: Platform,
        output: &Path,
        release: bool,
    ) -> io::Result<()> {
        if output.try_exists()? {
            return Err(invalid("Choose a new destination"));
        }
        super::content::inventory(&self.content)?;
        // Ask the actual registered game to validate generated object sets
        // and typed asset keys as well as the raw authored documents.
        let validator = self.compile(true, false, None)?;
        for level in super::studio::ProjectDocument::levels(&self.content)? {
            let doc = super::studio::ProjectDocument::load(&self.content, Some(&level))?;
            super::connected::validate_game(&doc, &validator)?;
        }
        let (triple, kind, suffix) = platform.target();
        let mut cmd = self.command("rustc");
        cmd.args([
            "--package",
            &self.package,
            "--lib",
            "--target",
            triple,
            "--crate-type",
            kind,
            "--message-format=json-render-diagnostics",
        ]);
        if release {
            cmd.arg("--release");
        }
        if matches!(platform, Platform::Web) {
            // Only the final wasm module needs a larger stack. Debug font
            // shaping and GPU device setup can exceed the default Wasm stack.
            cmd.args(["--", "-C", "link-arg=-zstack-size=16777216"]);
        }
        if matches!(platform, Platform::Android | Platform::AndroidX86_64) {
            cmd.args(["--", "-C", "link-arg=-Wl,-z,max-page-size=16384"]);
        }
        if matches!(platform, Platform::IosSimulator | Platform::Ios) {
            cmd.env("IPHONEOS_DEPLOYMENT_TARGET", "18.0");
        }
        let raw = run(&mut cmd)?;
        let mut results = Vec::new();
        for line in raw.split(|b| *b == b'\n') {
            let Ok(message) = serde_json::from_slice::<serde_json::Value>(line) else {
                continue;
            };
            if message["reason"] != "compiler-artifact"
                || message["manifest_path"].as_str().map(Path::new) != Some(self.manifest.as_path())
            {
                continue;
            }
            for item in message["filenames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str())
            {
                let file = PathBuf::from(item);
                if file.extension().is_some_and(|s| s == suffix) && file.is_file() {
                    results.push(file);
                }
            }
        }
        let [artifact] = results.as_slice() else {
            return Err(invalid("Expected a single Cargo library artifact"));
        };
        let root = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temp = tempfile::tempdir_in(root)?;
        let staging = temp.path().join("release");
        fs::create_dir(&staging)?;
        if matches!(platform, Platform::Web) {
            run(Command::new("wasm-bindgen")
                .args(["--target", "web", "--out-name", "game", "--out-dir"])
                .arg(&staging)
                .arg(artifact))?;
            if !staging.join("game_bg.wasm").is_file()
                || !fs::read_to_string(staging.join("game.js"))?.contains("function start(")
            {
                return Err(invalid(
                    "Web games must export start(canvas) using wasm-bindgen",
                ));
            }
            fs::write(
                staging.join("index.html"),
                include_str!("../../../../templates/cargo-game/index.html"),
            )?;
        } else {
            let lib = artifact
                .file_name()
                .ok_or_else(|| invalid("Invalid library path"))?;
            fs::copy(artifact, staging.join(lib))?;
            if matches!(platform, Platform::IosSimulator | Platform::Ios) {
                super::ios::application(
                    matches!(platform, Platform::IosSimulator),
                    temp.path(),
                    &staging,
                    artifact,
                    &self.package,
                )?;
            }
            let info = serde_json::json!({"target":triple,"library":lib.to_string_lossy(),"package":self.package,"kind":kind,
                "entry":if suffix=="so" {"android_main"}else{"xrack_ios_main"}});
            fs::write(
                staging.join("library.json"),
                serde_json::to_vec_pretty(&info)?,
            )?;
        }
        if output.try_exists()? {
            return Err(invalid("Output was created during the build"));
        }
        fs::rename(&staging, output)?;
        println!("{}", output.display());
        Ok(())
    }
}
