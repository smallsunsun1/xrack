//! Release checks run on a disposable installation, never on the live
//! editor session. Publish only the directory that was actually verified.
mod inputs;
mod mobile;
mod motion;
mod web;
use super::{Editor, GameProfile, invalid, project, workbench};
use crate::ProjectDocument;
pub use inputs::ReleasePreset;
use serde::Serialize;
use std::{fs, io, path::Path};
use xrack_game::{GameSession, save::SceneSave};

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
struct ReplayCheck {
    scripts: crate::logic::host::ScriptPreparation,
    level: String,
    checkpoint_bytes: usize,
    restored_tick: u64,
    compared_steps: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    motion: Option<motion::Comparison>,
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
    preset: ReleasePreset,
    input_bytes: u64,
    inputs: Vec<inputs::Input>,
    cooked_files: usize,
    installed_files: usize,
    levels: Vec<String>,
    module_resources: Vec<(String, u32)>,
    checks: Vec<Check>,
    replay: Vec<ReplayCheck>,
    trial_batches: usize,
    trial_events: usize,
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
    validate: impl FnMut(&ProjectDocument, &Path, u32) -> io::Result<()>,
) -> PreflightReport {
    preflight_with_frames(root, profile, request, validate, None, None)
}

#[derive(serde::Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrialBatch<E = crate::ipc::Input> {
    pub steps: u32,
    pub events: Vec<E>,
}

impl TrialBatch {
    pub const MAX_TICKS: u32 = 7200;
    pub const MAX_BYTES: usize = 1 << 20;
    pub const MAX_BATCHES: usize = 14400;

    pub fn read(path: Option<&Path>, ticks: u32) -> io::Result<Vec<Self>> {
        Self::read_checked(path, ticks, crate::ipc::Input::valid)
    }
}

impl<E> TrialBatch<E> {
    fn validate(batches: &[Self], ticks: u32, valid: fn(&E) -> bool) -> io::Result<()> {
        if !(1..=TrialBatch::MAX_TICKS).contains(&ticks)
            || !(1..=TrialBatch::MAX_BATCHES).contains(&batches.len())
            || batches.iter().any(|b| {
                (b.steps == 0 && b.events.is_empty())
                    || b.steps > crate::ipc::MAX_STEPS
                    || b.events.len() > crate::ipc::MAX_EVENTS
                    || !b.events.iter().all(valid)
            })
            || batches.iter().map(|b| b.steps).sum::<u32>() != ticks
        {
            return Err(invalid(
                "Invalid trial events, step limit or total tick count",
            ));
        }
        Ok(())
    }

    pub(super) fn read_checked(
        path: Option<&Path>,
        ticks: u32,
        valid: fn(&E) -> bool,
    ) -> io::Result<Vec<Self>>
    where
        E: serde::de::DeserializeOwned,
    {
        use std::io::Read;
        if !(1..=TrialBatch::MAX_TICKS).contains(&ticks) {
            return Err(invalid("Trial requires 1 to 7200 ticks"));
        }
        let Some(path) = path else {
            return Ok((0..ticks)
                .step_by(crate::ipc::MAX_STEPS as usize)
                .map(|start| Self {
                    steps: (ticks - start).min(crate::ipc::MAX_STEPS),
                    events: vec![],
                })
                .collect());
        };
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(TrialBatch::MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > TrialBatch::MAX_BYTES {
            return Err(invalid("Trial input exceeds 1 MiB"));
        }
        let batches: Vec<Self> = serde_json::from_slice(&bytes)?;
        Self::validate(&batches, ticks, valid)?;
        Ok(batches)
    }
}

impl TrialBatch {
    pub fn write_new(path: &Path, batches: &[Self], ticks: u32) -> io::Result<()> {
        use std::io::Write;
        Self::validate(batches, ticks, crate::ipc::Input::valid)?;
        let data = serde_json::to_vec(batches)?;
        if data.len() > Self::MAX_BYTES {
            return Err(invalid("Trial input exceeds 1 MiB"));
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

type TrialCheck = fn(&ProjectDocument, &Path, &[TrialBatch]) -> io::Result<()>;

/// Optional host-side frame readback. The staged installation stays private
/// until every requested level has produced a valid image.
pub fn preflight_with_frames(
    root: &Path,
    profile: GameProfile,
    request: Preflight<'_>,
    validate: impl FnMut(&ProjectDocument, &Path, u32) -> io::Result<()>,
    renderer: Option<&mut dyn FnMut(super::Studio) -> io::Result<()>>,
    trial: Option<(TrialCheck, Option<&Path>)>,
) -> PreflightReport {
    preflight_with_preset(
        root,
        profile,
        request,
        validate,
        renderer,
        trial,
        ReleasePreset::default(),
    )
}
pub fn preflight_with_preset(
    root: &Path,
    profile: GameProfile,
    request: Preflight<'_>,
    validate: impl FnMut(&ProjectDocument, &Path, u32) -> io::Result<()>,
    renderer: Option<&mut dyn FnMut(super::Studio) -> io::Result<()>>,
    trial: Option<(TrialCheck, Option<&Path>)>,
    preset: ReleasePreset,
) -> PreflightReport {
    preflight_with_tools(
        root,
        profile,
        request,
        validate,
        renderer,
        trial,
        preset,
        ReleaseTools::default(),
    )
}

/// Paths are chosen by the host. No release preset can run an executable.
#[derive(Default)]
pub struct ReleaseTools<'a> {
    pub play_input: Option<(&'a str, &'a Path)>,
    pub web_sdk: Option<&'a Path>,
    pub extensions: &'a [super::ProcessPlugin],
}

pub fn preflight_with_tools(
    root: &Path,
    profile: GameProfile,
    request: Preflight<'_>,
    mut validate: impl FnMut(&ProjectDocument, &Path, u32) -> io::Result<()>,
    renderer: Option<&mut dyn FnMut(super::Studio) -> io::Result<()>>,
    trial: Option<(TrialCheck, Option<&Path>)>,
    preset: ReleasePreset,
    tools: ReleaseTools<'_>,
) -> PreflightReport {
    let mut report = PreflightReport {
        schema: 1,
        preset,
        inputs: Vec::new(),
        input_bytes: 0,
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
        replay: vec![],
        trial_batches: 0,
        trial_events: 0,
        warnings: vec![],
        published: false,
        ready: false,
    };
    match report.run(
        root,
        profile,
        request,
        &mut validate,
        renderer,
        trial,
        tools,
    ) {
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
        mut renderer: Option<&mut dyn FnMut(super::Studio) -> io::Result<()>>,
        trial: Option<(TrialCheck, Option<&Path>)>,
        tools: ReleaseTools<'_>,
    ) -> io::Result<()> {
        let ReleaseTools {
            play_input,
            web_sdk,
            extensions,
        } = tools;
        let web = request.target == "web";
        if web_sdk.is_some() && !web {
            return Err(invalid("Use --web-sdk with --target web"));
        }
        let generate = request.target == "mobile-project";
        let mobile = generate || request.target == "mobile-bundle";
        let desktop = request.target != "content" && !mobile && !web;
        let supported = matches!(self.platform, "macos" | "linux" | "windows")
            && (request.target == "desktop" || request.target == self.platform);
        let support = if desktop && !supported {
            Err(io::Error::other(format!(
                "Cannot build for {} on {}. Choose content, web, mobile-project, mobile-bundle or a local desktop build. Mobile SDK packaging is separate.",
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
        if !extensions.is_empty()
            && (extensions.len() > 16 || root.join("game.json").try_exists()?)
        {
            return Err(invalid(
                "Export hooks support up to 16 extensions on a Studio project",
            ));
        }
        let connected = root.join("game.json").try_exists()?;
        if connected && play_input.is_some() {
            return Err(invalid("Use --verify-trial with a connected host"));
        }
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
        if web {
            self.check(
                "web_host",
                None,
                if connected || request.patch.is_some() {
                    Err(invalid(
                        "Web requires a standalone Studio project and a full release",
                    ))
                } else {
                    Ok(())
                },
            )?;
            self.warnings.push(if request.output.is_none(){
                "Web preflight generated the AOT sources. Supply --web-sdk and --export to build the WebAssembly player."
            }else{"Static WebAssembly export. Browser GPU presentation and persistence require browser tests."});
        }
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
        if connected && (self.preset.require_clean || self.preset.max_input_bytes.is_some()) {
            return Err(invalid("Asset and draft checks require a Studio workspace"));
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
            let batches = if let Some((_, path)) = trial {
                let batches =
                    self.check("trial_inputs", None, TrialBatch::read(path, request.ticks))?;
                self.trial_batches = batches.len();
                self.trial_events = batches.iter().map(|b| b.events.len()).sum();
                batches
            } else {
                vec![]
            };
            let mut failed = false;
            for name in &installed_levels {
                let result = ProjectDocument::load(&content, Some(name)).and_then(|doc| {
                    validate(&doc, &player, request.ticks)?;
                    Ok(doc)
                });
                match self.check("host_frame", Some(name), result) {
                    Err(_) => failed = true,
                    Ok(doc) => {
                        if let Some((check, _)) = trial {
                            failed |= self
                                .check(
                                    "host_trial_replay",
                                    Some(name),
                                    check(&doc, &player, &batches),
                                )
                                .is_err();
                        }
                    }
                }
            }
            if failed {
                return Err(invalid("Installed game verification failed"));
            }
        } else {
            if request.host.is_some() || trial.is_some() {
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
            let ui = self.check(
                "project_ui",
                None,
                crate::interface::ProjectInterface::load(&root, &catalog, &resolved),
            )?;
            let inputs = self.inspect_inputs(&root, &ui);
            self.check("asset_inputs", None, inputs)?;
            if root.join(".xrack-recovery").try_exists()? {
                if self.preset.require_clean {
                    self.check::<()>(
                        "recovery",
                        None,
                        Err(invalid(
                            "Resolve the pending recovery draft before publishing",
                        )),
                    )?;
                }
                self.warnings
                    .push("A recovery draft exists. Only saved files were checked.");
            }
            if renderer.is_none() {
                self.warnings.push("Studio levels were simulated without rendering. Check graphics on the target device separately.");
            } else {
                self.warnings.push("Frame readback checks the local Studio renderer, not display presentation or target-device performance.");
            }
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
            let dest = if desktop || mobile || web {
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
                Editor::project_levels(&content, profile.clone(), false),
            )?;
            if let Some((level, inputs)) = play_input {
                let tape = directory.path().join("trial.xrreplay");
                let (batches, events) = self.check(
                    "installed_input",
                    Some(level),
                    super::replay::record_checked(
                        &content,
                        &tape,
                        inputs,
                        request.ticks,
                        Some(level),
                        &profile,
                        Default::default(),
                    ),
                )?;
                self.trial_batches = batches;
                self.trial_events = events;
                self.check(
                    "installed_replay",
                    Some(level),
                    super::verify_replay_with_profile(&content, &tape, &profile),
                )?;
            }
            if editor.levels.catalog.names() != self.levels {
                return Err(invalid("Installed scene list changed"));
            }
            let authored = if editor.documents().any(|(_, map)| motion::linked(map)) {
                Some(self.check(
                    "motion_sources",
                    None,
                    Editor::project_levels(&root, profile.clone(), false),
                )?)
            } else {
                None
            };
            let mut failed = false;
            for (index, (_, map)) in editor.documents().enumerate() {
                let name = &editor.levels.catalog.names()[index];
                for extension in extensions {
                    use super::EditorPlugin;
                    let result = extension
                        .check_export(map)
                        .map_err(|e| io::Error::other(format!("{} · {e}", extension.title())));
                    self.check("extension_export", Some(name), result)?;
                }
                let result = verify_scene(&editor, map, name, request.ticks);
                match self.check("simulate_and_restore", Some(name), result) {
                    Ok(mut proof) => {
                        if let Some(source) = &authored
                            && motion::linked(map)
                        {
                            match self.check(
                                "animation_playback",
                                Some(name),
                                motion::compare(source, &editor, index, name, request.ticks),
                            ) {
                                Ok(data) => proof.motion = Some(data),
                                Err(_) => failed = true,
                            }
                        }
                        self.replay.push(proof);
                    }
                    Err(_) => {
                        failed = true;
                        continue;
                    }
                }
                if let Some(render) = renderer.as_deref_mut() {
                    let frame = (|| {
                        let mut player = Editor::project_levels(&content, profile.clone(), true)?;
                        player.switch_level(index)?;
                        let (ui, _scope) = super::mount(player, true)?;
                        render(ui)
                    })();
                    failed |= self.check("studio_frame", Some(name), frame).is_err();
                }
            }
            if failed {
                return Err(invalid("Scene verification failed"));
            }
            if web {
                let staged = directory.path().join("web-source");
                self.check("web_aot", None, web::prepare(&editor, &content, &staged))?;
                if request.output.is_some() {
                    let sdk=web_sdk.ok_or_else(||invalid("Select a trusted XRack checkout with --web-sdk to publish a WebAssembly release"))?;
                    self.check("web_assembly", None, web::publish(sdk, &staged, &artifact))?;
                }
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

fn verify_scene(
    editor: &Editor,
    map: &xrack_game::map::WorldMap,
    name: &str,
    ticks: u32,
) -> io::Result<ReplayCheck> {
    editor.validate_plugins(map)?;
    editor.inspector.validate(map)?;
    crate::play::validate_audio(map, &editor.sounds)?;
    workbench::motion::validate(map, &editor.assets)?;
    let profile = editor.inspector.profile();
    let mut game = profile.start_level(name, map, Default::default())?;
    if game
        .drive_to(ticks.into(), ticks)
        .map_err(io::Error::other)?
        != ticks
    {
        return Err(invalid("Unexpected pause during preflight"));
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
    // Compare two independent restores. Physics solvers can legitimately
    // rebuild contact caches differently from an uninterrupted simulation.
    let mut reference = profile.restore(map, &before, Default::default())?;
    let compared_steps = ticks.min(8);
    for step in 0..=compared_steps {
        if step != 0 {
            reference.step_checked().map_err(io::Error::other)?;
            copy.step_checked().map_err(io::Error::other)?;
        }
        if reference.checkpoint(map)?.state_digest()? != copy.checkpoint(map)?.state_digest()? {
            return Err(io::Error::other(format!(
                "Checkpoint replay diverged at tick {}",
                copy.clock().tick
            )));
        }
    }
    Ok(ReplayCheck {
        scripts: game.actors.preparation,
        level: name.to_owned(),
        checkpoint_bytes: bytes.len(),
        restored_tick: ticks.into(),
        compared_steps,
        motion: None,
    })
}
