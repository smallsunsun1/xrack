//! Release checks run on a disposable installation, never on the live
//! editor session. Publish only the directory that was actually verified.
mod mobile;
use super::{Editor, GameProfile, invalid, project, workbench};
use crate::ProjectDocument;
use serde::Serialize;
use std::{fs, io, path::Path};
use xrack_game::save::SceneSave;

pub struct Preflight<'a> {
    pub target: &'a str,
    pub ticks: u32,
    pub host: Option<&'a Path>,
    pub output: Option<&'a Path>,
    /// Previous Cook directory, then the corresponding installed content.
    pub patch: Option<(&'a Path, &'a Path)>,
}
#[derive(Serialize)]
struct Check {
    stage: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}
#[derive(Serialize)]
pub struct PreflightReport {
    schema: u32,
    target: String,
    platform: &'static str,
    architecture: &'static str,
    project_type: &'static str,
    ticks_per_level: u32,
    incremental: bool,
    cooked_files: usize,
    installed_files: usize,
    levels: Vec<String>,
    module_resources: Vec<(String, u32)>,
    checks: Vec<Check>,
    warnings: Vec<&'static str>,
    published: bool,
    ready: bool,
}
impl PreflightReport {
    pub fn ready(&self) -> bool {
        self.ready
    }
    pub fn json(&self) -> io::Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }
    fn check<T>(
        &mut self,
        stage: &'static str,
        level: Option<&str>,
        result: io::Result<T>,
    ) -> io::Result<T> {
        self.checks.push(Check {
            stage,
            level: level.map(str::to_string),
            error: result.as_ref().err().map(ToString::to_string),
        });
        result
    }
}

/// The callback must validate a connected document with the specified
/// trusted host. Zero steps is the pre-cook check. Positive steps verify
/// the relocated installation. No executable is read from project metadata.
pub fn preflight_project(
    root: &Path,
    profile: GameProfile,
    request: Preflight<'_>,
    mut validate: impl FnMut(&ProjectDocument, &Path, u32) -> io::Result<()>,
) -> PreflightReport {
    let mut report = PreflightReport {
        schema: 1,
        target: request.target.into(),
        platform: std::env::consts::OS,
        architecture: std::env::consts::ARCH,
        project_type: "unknown",
        ticks_per_level: request.ticks,
        incremental: request.patch.is_some(),
        cooked_files: 0,
        installed_files: 0,
        levels: vec![],
        module_resources: vec![],
        checks: vec![],
        warnings: vec![],
        published: false,
        ready: false,
    };
    match report.run(root, profile, request, &mut validate) {
        Ok(()) => report.ready = true,
        Err(e) if report.checks.iter().all(|c| c.error.is_none()) => {
            let _ = report.check::<()>("staging", None, Err(e));
        }
        Err(_) => {}
    }
    report
}

impl PreflightReport {
    fn run(
        &mut self,
        root: &Path,
        profile: GameProfile,
        request: Preflight<'_>,
        validate: &mut impl FnMut(&ProjectDocument, &Path, u32) -> io::Result<()>,
    ) -> io::Result<()> {
        let generate = request.target == "mobile-project";
        let mobile = generate || request.target == "mobile-bundle";
        let desktop = request.target != "content" && !mobile;
        let supported = matches!(self.platform, "macos" | "linux" | "windows")
            && (request.target == "desktop" || request.target == self.platform);
        let support = if desktop && !supported {
            Err(io::Error::other(format!(
                "Cannot build for {} on {}. Choose content, mobile-project, mobile-bundle or a local desktop build. Mobile SDK packaging is separate.",
                request.target, self.platform
            )))
        } else if desktop && cfg!(feature = "studio_live") {
            Err(invalid(
                "A desktop player requires the AOT Studio distribution. Use --target content for a content check.",
            ))
        } else {
            Ok(())
        };
        self.check("target", None, support)?;
        if !(1..=7200).contains(&request.ticks) {
            return Err(invalid("Choose 1 to 7200 ticks"));
        }
        if desktop {
            self.warnings.push("Local desktop development build only. Signing, store distribution and device performance were not checked.");
        }
        let root = self.check("project", None, root.canonicalize())?;
        let connected = root.join("game.json").try_exists()?;
        self.project_type = if connected { "game" } else { "studio" };
        let directory = if let Some(out) = request.output {
            ensure_new(out)?;
            let parent = out
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .canonicalize()?;
            if parent.starts_with(&root) {
                return Err(invalid("Choose an output outside the source project"));
            }
            tempfile::tempdir_in(parent)?
        } else {
            tempfile::tempdir()?
        };
        let cooked = directory.path().join("cooked");
        let installed = directory.path().join("installed");
        let artifact = directory.path().join("verified");
        let previous = request.patch.map(|p| p.0);
        let base = request.patch.map(|p| p.1);
        if mobile {
            if generate && request.patch.is_some() {
                return Err(invalid(
                    "A mobile project requires a complete initial bundle",
                ));
            }
            self.warnings.push(if generate {
                "Generated Bazel package for the XRack workspace. Build and sign on the target platform. Replace the development application ID before distribution."
            }else{
                "Portable content only. The device host must include the required Rust modules. No APK, IPA or device performance check is implied."
            });
            self.check(
                "portable_host",
                None,
                if connected {
                    Err(invalid(
                        "A game.json host must provide its own mobile integration",
                    ))
                } else {
                    Ok(())
                },
            )?;
        }
        if connected {
            self.levels = self.check("catalog", None, ProjectDocument::levels(&root))?;
            let host = self.check(
                "host",
                None,
                request
                    .host
                    .ok_or_else(|| invalid("Explicit --game-host required for game.json"))
                    .and_then(Path::canonicalize)
                    .and_then(|p| {
                        if p.is_file() {
                            Ok(p)
                        } else {
                            Err(invalid("Expected a game host executable"))
                        }
                    }),
            )?;
            self.warnings.push("The game host owns its private save format. IPC checks do not verify private save compatibility.");
            let count = crate::cook_game(&root, "desktop", previous, &cooked, |doc| {
                self.check("host_open", Some(&doc.level), validate(doc, &host, 0))
            });
            self.cooked_files = self.check("cook", None, count)?;
            // install_game alone chooses and writes the fixed player path.
            // Never source it from a manifest or invoke an existing export.
            let count = crate::install_game(
                &cooked,
                base,
                &artifact,
                desktop.then_some(host.as_path()),
                |_| Ok(()),
            );
            self.installed_files = self.check("install", None, count)?;
            let (content, player) = if desktop {
                (
                    artifact.join("content.xrgame"),
                    artifact.join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX)),
                )
            } else {
                (artifact.clone(), host)
            };
            let installed_levels = ProjectDocument::levels(&content)?;
            if installed_levels != self.levels {
                return Err(invalid("Installed level list changed"));
            }
            let mut failed = false;
            for name in &installed_levels {
                let result = ProjectDocument::load(&content, Some(name))
                    .and_then(|doc| validate(&doc, &player, request.ticks));
                failed |= self.check("host_frame", Some(name), result).is_err();
            }
            if failed {
                return Err(invalid("Installed game verification failed"));
            }
        } else {
            if request.host.is_some() {
                return Err(invalid("Use --game-host only with a game.json project"));
            }
            let (catalog, _) = self.check("catalog", None, super::levels::read_catalog(&root))?;
            self.levels = catalog.names().to_vec();
            let resolved = self.check("modules", None, profile.clone().resolve(&catalog))?;
            self.module_resources = resolved
                .resource_schema()
                .declarations()
                .map(|(key, v)| (key.into(), v))
                .collect();
            if root.join(".xrack-recovery").try_exists()? {
                self.warnings
                    .push("A recovery draft exists. Only saved files were checked.");
            }
            self.warnings.push("Studio levels were simulated without rendering. Check graphics on the target device separately.");
            let mut missing = false;
            for i in 0..self.levels.len() {
                let level = self.levels[i].clone();
                missing |= self
                    .check(
                        "scene_file",
                        Some(&level),
                        super::levels::scene_path(&root, &catalog, i),
                    )
                    .is_err();
            }
            if missing {
                return Err(invalid("Missing or invalid scene files"));
            }
            self.cooked_files = self.check(
                "cook",
                None,
                project::cook_content(
                    &root,
                    "portable-1",
                    previous,
                    &cooked,
                    profile.clone(),
                    mobile,
                ),
            )?;
            let dest = if desktop || mobile {
                &installed
            } else {
                &artifact
            };
            self.installed_files = self.check(
                "install",
                None,
                project::install_with_profile(&cooked, base, dest, profile.clone()),
            )?;
            if desktop {
                self.check(
                    "bundle",
                    None,
                    super::build_project_with_profile(dest, &artifact, true, profile.clone()),
                )?;
            }
            let content = if desktop {
                artifact.join("content.xrgame")
            } else {
                dest.clone()
            };
            if mobile {
                let project = self.check(
                    "player_open",
                    None,
                    crate::player::PlayerProject::open(&content, profile.clone()),
                )?;
                let saves = tempfile::tempdir_in(directory.path())?;
                for (i, name) in project.catalog().names().iter().enumerate() {
                    let result = verify_foreground(&project, i, saves.path());
                    self.check("suspend_and_restart", Some(name), result)?;
                }
                if generate {
                    self.check(
                        "player_project",
                        None,
                        mobile::write(&root, &artifact, &cooked, &resolved),
                    )?;
                } else {
                    self.check("stage_bundle", None, fs::rename(&cooked, &artifact))?;
                }
            }
            let editor = self.check(
                "reopen",
                None,
                Editor::project_levels(&content, profile, false),
            )?;
            if editor.levels.catalog.names() != self.levels {
                return Err(invalid("Installed scene list changed"));
            }
            let mut failed = false;
            for (index, (_, map)) in editor.documents().enumerate() {
                let name = &editor.levels.catalog.names()[index];
                let result = verify_scene(&editor, map, request.ticks);
                failed |= self
                    .check("simulate_and_restore", Some(name), result)
                    .is_err();
            }
            if failed {
                return Err(invalid("Scene verification failed"));
            }
        }
        if let Some(out) = request.output {
            self.check(
                "publish",
                None,
                ensure_new(out).and_then(|()| fs::rename(&artifact, out)),
            )?;
            self.published = true;
        }
        Ok(())
    }
}

fn verify_foreground(
    project: &crate::player::PlayerProject,
    index: usize,
    saves: &Path,
) -> io::Result<()> {
    use std::time::Duration;
    let mut game = project.start(index, saves)?;
    game.verify_cells()?;
    let delta = game.simulation.session.runtime.app.time().delta;
    game.frame(Duration::ZERO)?;
    game.frame(delta)?;
    game.suspend()?;
    let late = Duration::from_secs(3600);
    if game.frame(late)? != 0 {
        return Err(invalid("Background world advanced"));
    }
    game.resume();
    if game.frame(late)? != 0 || game.simulation.tick() != 1 {
        return Err(invalid("Background time replayed"));
    }
    drop(game);
    let mut restored = project.start(index, saves)?;
    restored.frame(Duration::ZERO)?;
    if restored.frame(delta)? != 1 || restored.simulation.tick() != 2 {
        return Err(invalid("Restart lost the save clock"));
    }
    Ok(())
}

fn ensure_new(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Err(invalid("Choose a new output directory")),
    }
}

fn verify_scene(editor: &Editor, map: &xrack_game::map::WorldMap, ticks: u32) -> io::Result<()> {
    editor.validate_plugins(map)?;
    editor.inspector.validate(map)?;
    workbench::motion::validate(map, &editor.assets)?;
    let profile = editor.inspector.profile();
    let mut game = profile.start(map, Default::default())?;
    for _ in 0..ticks {
        game.step().map_err(io::Error::other)?;
    }
    let before = game.checkpoint(map)?;
    let bytes = before.encode()?;
    let mut copy = profile.restore(map, &SceneSave::decode(&bytes)?, Default::default())?;
    if copy.runtime.app.time() != game.runtime.app.time() {
        return Err(invalid("Restored simulation clock changed"));
    }
    let a = profile.resource_schema().capture(&game.runtime.app.world)?;
    let b = profile.resource_schema().capture(&copy.runtime.app.world)?;
    if a != b {
        return Err(invalid("Restored module resources changed"));
    }
    copy.runtime.app.pause(false);
    copy.step().map_err(io::Error::other)?;
    if copy.runtime.app.time().tick != u64::from(ticks) + 1 {
        return Err(invalid("Restored simulation did not advance"));
    }
    Ok(())
}
