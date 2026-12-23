//! Trusted, host-selected model converters. The project contains no program
//! path and the converter can publish only a validated, self-contained GLB.
use super::{Editor, EditorPlugin, WorldMap, invalid, project};
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use xrack_assets::AssetDatabase;

// This adapter calls Blender's import/export operators, never embedded project scripts.
const BLENDER: &str = r#"
import bpy
from pathlib import Path
import sys
source: Path = Path(sys.argv[-2])
dest: str = sys.argv[-1]
if source.suffix.lower() == ".blend":
    bpy.ops.wm.open_mainfile(filepath=str(source), load_ui=False, use_scripts=False)
else:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(source), use_image_search=False)
if not any(o.type == "MESH" for o in bpy.context.scene.objects):
    raise ValueError("No scene meshes")
bpy.ops.export_scene.gltf(filepath=dest, export_format="GLB", export_animations=True, export_yup=True, check_existing=False)
"#;
#[derive(Clone)]
pub struct ModelConverter {
    exe: PathBuf,
    formats: Vec<String>,
    blender: bool,
}
impl ModelConverter {
    pub fn blender(exe: &Path) -> io::Result<Self> {
        let mut converter = Self::external(exe, vec!["blend".into(), "fbx".into()])?;
        converter.blender = true;
        Ok(converter)
    }
    pub fn external(exe: &Path, formats: Vec<String>) -> io::Result<Self> {
        let exe = exe.canonicalize()?;
        if !exe.is_file()
            || exe == std::env::current_exe()?.canonicalize()?
            || formats.is_empty()
            || formats.len() > 32
            || formats.iter().any(|x| {
                x.is_empty()
                    || x.len() > 16
                    || !x
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                    || matches!(
                        x.as_str(),
                        "glb" | "gltf" | "obj" | "png" | "wav" | "xr" | "xrscene"
                    )
            })
        {
            return Err(invalid(
                "Expected a trusted converter and up to 32 custom model extensions",
            ));
        }
        Ok(Self {
            exe,
            formats,
            blender: false,
        })
    }
    pub fn formats(&self) -> &[String] {
        &self.formats
    }
    pub fn accepts(&self, source: &Path) -> bool {
        source
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| self.formats.iter().any(|f| s.eq_ignore_ascii_case(f)))
    }
    pub(super) fn convert(
        &self,
        source: &Path,
        dir: &Path,
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<PathBuf> {
        check()?;
        let source = source.canonicalize()?;
        if !source.is_file() || !self.accepts(&source) {
            return Err(invalid("Unsupported converter input"));
        }
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| s.len() <= 90)
            .ok_or_else(|| invalid("Invalid source model name"))?;
        let output = dir.canonicalize()?.join(format!("{stem}.glb"));
        if output.symlink_metadata().is_ok() {
            return Err(invalid("Model output already exists"));
        }
        let before = project::FileStamp::read(&source)?;
        let mut command = Command::new(&self.exe);
        if self.blender {
            command
                .args([
                    "--background",
                    "--factory-startup",
                    "--disable-autoexec",
                    "--offline-mode",
                    "--python-exit-code",
                    "1",
                    "--python-expr",
                    BLENDER,
                    "--",
                ])
                .env("BLENDER_USER_CONFIG", dir.join("config"))
                .env("BLENDER_USER_SCRIPTS", dir.join("scripts"));
        } else {
            command.arg("--xrack-import");
        }
        command.arg(&source).arg(&output).current_dir(dir);
        run(&mut command, Duration::from_secs(180), || {
            check()?;
            if output
                .symlink_metadata()
                .is_ok_and(|m| !m.is_file() || m.len() > 512 << 20)
            {
                return Err(invalid(
                    "Converted GLB exceeds 512 MiB or is not a regular file",
                ));
            }
            Ok(())
        })?;
        if project::FileStamp::read(&source)? != before
            || !output.symlink_metadata()?.is_file()
            || output.canonicalize()? != output
            || output.metadata()?.len() > 512 << 20
        {
            return Err(invalid("Source changed or conversion output is invalid"));
        }
        check()?;
        let loaded = xrack_scene_import::load_mesh_file(&output, Default::default())
            .map_err(io::Error::other)?;
        if loaded.inputs.iter().any(|p| p != &output) {
            return Err(invalid("Converter must embed all dependencies in the GLB"));
        }
        Ok(output)
    }
    /// Install a converted mesh under a stable key, preserving scene overrides.
    /// Replacements are explicit. Validate every authored animation before publishing.
    pub fn import_project(
        &self,
        root: &Path,
        source: &Path,
        key: &str,
        replace: bool,
        profile: crate::GameProfile,
    ) -> io::Result<()> {
        let root = root.canonicalize()?;
        if key.is_empty()
            || key.len() > 96
            || xrack_ecs::AssetRef::new(key).is_err()
            || !project::model_key(key)
        {
            return Err(invalid("Invalid model key"));
        }
        let editor = Editor::project_levels(&root, profile, false)?;
        if editor.sources.source(key).is_some() != replace {
            return Err(invalid("Use --replace only for an existing asset key"));
        }
        let scratch = tempfile::tempdir()?;
        let file = self.convert(source, scratch.path(), || Ok(()))?;
        let mut updates = AssetDatabase::default();
        let asset = project::load_replacement(&mut updates, key, &file)?;
        let mut models = editor.assets.clone();
        models.insert(key.to_owned(), asset);
        for (_, map) in editor.documents() {
            super::workbench::motion::validate(map, &models)?;
        }
        let mut manifest = editor.levels.asset_manifest;
        project::save_imports(&root, &updates, &mut manifest, &[key.to_owned()].into())?;
        Ok(())
    }
}
impl EditorPlugin for ModelConverter {
    fn title(&self) -> &str {
        "Blender"
    }
    fn commands(&self) -> &'static [super::plugins::PluginCommand] {
        &[]
    }
    fn describe(&self, _: &WorldMap, _: &[u32]) -> String {
        format!("Model import · {}", self.formats.join(", "))
    }
    fn model_converter(&self) -> Option<ModelConverter> {
        Some(self.clone())
    }
}
/// Signal cancellation to the converter even when it hasn't written a byte.
/// Wait for the child before the workspace drops its staging directory.
pub(super) fn run(
    command: &mut Command,
    timeout: Duration,
    mut alive: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let log = tempfile::tempfile()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log.try_clone()?)
        .spawn()?;
    let start = Instant::now();
    let result = (|| {
        loop {
            alive()?;
            if log.metadata()?.len() > 1 << 20 {
                return Err(invalid("Converter diagnostic limit exceeded"));
            }
            if let Some(status) = child.try_wait()? {
                if status.success() {
                    return Ok(());
                }
                use std::io::{Read, Seek};
                let mut log = log;
                log.rewind()?;
                let mut bytes = Vec::new();
                log.take(4096).read_to_end(&mut bytes)?;
                return Err(io::Error::other(format!(
                    "Model conversion failed ({status}) · {}",
                    String::from_utf8_lossy(&bytes)
                        .lines()
                        .find(|line| line.contains("Error:"))
                        .unwrap_or("Converter reported an error")
                )));
            }
            if start.elapsed() > timeout {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Model conversion timed out",
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}
