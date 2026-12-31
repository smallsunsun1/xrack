use xrack_game_editor as studio;
mod atelier;
mod cargo_project;
mod connected;
mod resources;
mod snapshot;
mod state;
mod verify;
use clap::Parser;
use std::path::PathBuf;

#[derive(clap::Subcommand)]
enum Task {
    /// Edit, inspect and cook effect graphs, layered art and streamed maps.
    Atelier(atelier::Options),
    /// Check media or a cooked installation without opening the editor.
    Verify {
        #[command(subcommand)]
        check: verify::Check,
    },
    /// Check a saved XR entry and local XR imports without opening a window. Prints DevTools JSON.
    CheckSource {
        #[arg(long)]
        workspace: PathBuf,
        #[arg(long)]
        entry: String,
    },
    /// Resolve portable XRack modules, validate the item catalog and assemble a reusable kit.
    BuildKit {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Install resources and actor sources once. Optional placement arguments also bind one actor.
    InstallKit {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        kit: PathBuf,
        #[arg(long,requires_all=["actor","placement"])]
        level: Option<String>,
        #[arg(long, requires = "level")]
        placement: Option<u32>,
        #[arg(long, requires = "level")]
        actor: Option<String>,
        #[arg(long, requires = "level")]
        prototype: Option<u32>,
        #[arg(long)]
        upgrade: bool,
        #[arg(long)]
        output: PathBuf,
    },
    /// Validate an upgrade and report affected scenes without publishing.
    PreviewKit {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        kit: PathBuf,
    },
    /// Restore one placement while leaving the package installed.
    UnbindKit {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        level: String,
        #[arg(long)]
        placement: u32,
        #[arg(long)]
        output: PathBuf,
    },
    /// Remove an unused package and its bindings in a new project.
    UninstallKit {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Attach an installed actor to another placement without reinstalling its package.
    BindKit {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long)]
        level: String,
        #[arg(long)]
        actor: String,
        #[arg(long)]
        placement: u32,
        #[arg(long)]
        prototype: Option<u32>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Develop and package a standalone Cargo game. Inspect never executes the project.
    Cargo {
        #[command(subcommand)]
        action: cargo_project::Action,
    },
    /// Serve selected NetworkSync fields and player controls.
    ServeState(state::Serve),
    /// Read a state projection and optionally submit one player command.
    ReadState(state::Read),
    /// Record XRack interpreter stops, watches and signal results to JSONL.
    DebugActor {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        scene: Option<usize>,
        #[arg(long)]
        actor: u32,
        #[arg(long, default_value_t = 120)]
        ticks: u32,
        #[arg(long, value_name = "COMPONENT.FIELD")]
        watch: Vec<String>,
        /// Trusted, separately installed actor trace analyzer.
        #[arg(long)]
        extension: Option<PathBuf>,
        #[arg(long)]
        stop_line: Option<usize>,
        #[arg(long, requires = "stop_line")]
        when_changed: Option<String>,
        #[arg(long)]
        replay: Option<PathBuf>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Package this native AOT distribution for use by a content workstation.
    PlayerKit {
        #[arg(long)]
        output: PathBuf,
        #[arg(long = "library")]
        libraries: Vec<PathBuf>,
    },
    /// Combine a trusted desktop kit with checked Studio content.
    AssemblePlayer {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        kit: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long,value_parser=["windows","macos","linux"])]
        target: String,
        #[arg(long)]
        arch: String,
        /// Write a macOS .app before signing, with this application identifier.
        #[arg(long)]
        bundle_id: Option<String>,
        #[arg(long, default_value_t = 60)]
        ticks: u32,
    },
    /// Publish selected logical keys and all declared inputs for reuse.
    PackAssets {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, value_delimiter = ',')]
        keys: Vec<String>,
    },
    /// Inspect an asset pack, or install the whole pack under a namespace.
    ImportAssets {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        pack: PathBuf,
        #[arg(long)]
        namespace: Option<String>,
        /// Update existing keys after checking the model and animation bindings.
        #[arg(long)]
        replace: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Convert a model with a trusted Blender or editor extension and install a GLB.
    ImportModel {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        key: String,
        #[arg(
            long,
            required_unless_present = "extension",
            conflicts_with = "extension"
        )]
        blender: Option<PathBuf>,
        #[arg(long, required_unless_present = "blender")]
        extension: Option<PathBuf>,
        #[arg(long)]
        replace: bool,
    },
    /// Inspect or atomically change the order, entry and paths of stable scene IDs.
    SceneFiles {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long, requires = "plan")]
        apply: bool,
    },
    /// Preview changed asset dependencies. Pass the reviewed token to publish the revisions.
    ReimportChanged {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        apply: Option<String>,
    },
    /// Inspect source dependencies or validate a batch of input moves.
    AssetPaths {
        #[arg(long)]
        project: PathBuf,
        /// Refresh content identities after an intentional asset edit.
        #[arg(long, conflicts_with = "plan")]
        index: bool,
        /// Include registered asset slots per scene, even for missing inputs.
        #[arg(long)]
        references: bool,
        /// JSON array of project-relative from/to paths. Set relink to true
        /// for a file that already moved outside Studio.
        #[arg(long)]
        plan: Option<PathBuf>,
        /// Publish a validated plan. Without this flag the project stays intact.
        #[arg(long, requires = "plan")]
        apply: bool,
    },
    /// Mix WAV sources using a Studio audio preset and write a new WAV.
    Mix(resources::audio::Render),
    /// Render scene audio from an isolated fixed-step run without opening a device.
    Soundtrack(resources::audio::Soundtrack),
    /// Render a project view or a fixed-step play sequence to PNG.
    Snapshot(snapshot::Options),
    /// Export editable numeric fields or validate an edited sheet against the project.
    Balance {
        #[arg(long)]
        project: PathBuf,
        #[arg(long, required_unless_present = "apply", conflicts_with = "apply")]
        component: Option<String>,
        #[arg(long)]
        apply: Option<PathBuf>,
        /// Write a new project only after the whole edit succeeds.
        #[arg(long, requires = "apply")]
        export: Option<PathBuf>,
    },
    /// Generate density-adaptive visual proxies for static world cells.
    BakeHlod {
        /// Measure both tiers and leave the active index untouched.
        #[arg(long)]
        preview: bool,
        /// Bound the sum of encoded medium and far payloads.
        #[arg(long)]
        max_bytes: Option<u64>,
        #[arg(long)]
        world: PathBuf,
        /// Only these static asset keys can be grouped. Other rows are protected.
        #[arg(long, required = true, value_delimiter = ',')]
        assets: Vec<u32>,
        #[arg(long, default_value_t = 192)]
        medium_rows: usize,
        #[arg(long, default_value_t = 48)]
        far_rows: usize,
        #[arg(long, default_value_t = 2.5)]
        max_scale: f64,
    },
    /// Prepare GPU geometry pages and texture mip chains for another workstation.
    PrepareAssets {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        cache: PathBuf,
        /// Read verified pages from this trusted directory before building locally.
        #[arg(long)]
        shared: Option<PathBuf>,
    },
    /// List embedded project templates.
    Templates {
        #[arg(long)]
        json: bool,
    },
    /// Create a project from a template and exit.
    New {
        destination: PathBuf,
        #[arg(short, long)]
        template: Option<String>,
    },
    /// Create or inspect a material, animation, effect graph, layered sprite, tile world or audio mix.
    Asset {
        path: PathBuf,
        #[arg(long)]
        new: bool,
        #[arg(long)]
        model: Option<PathBuf>,
        /// Display language for a 2D or effects document.
        #[arg(long)]
        locale: Option<String>,
        /// Apply reflected field edits atomically and save before opening.
        #[arg(long = "set", value_name = "FIELD=VALUE")]
        edits: Vec<String>,
        /// Print the verified component fields without starting a window.
        #[arg(long)]
        check: bool,
    },
    /// Check the enabled GPU limits on this machine without opening a window.
    GpuCheck {
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 0)]
        shader_textures: usize,
        #[arg(long)]
        clearcoat: bool,
        #[arg(long)]
        gpu_lights: bool,
    },
    /// Open selected cells in Studio and append only changed pages on Save.
    EditCell {
        scene: PathBuf,
        #[arg(long, allow_hyphen_values = true)]
        x: i64,
        #[arg(long, allow_hyphen_values = true)]
        z: i64,
        #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u8).range(0..=16))]
        radius: u8,
        /// Print dependent cells, object count and encoded size without opening the editor.
        #[arg(long)]
        plan: bool,
        /// Include the dependency closure in the page payload budget.
        #[arg(long)]
        max_page_bytes: Option<usize>,
    },
    /// Read the directory or one signed 128-meter cell from an indexed scene.
    Cells {
        scene: PathBuf,
        #[arg(long, requires = "z", allow_hyphen_values = true)]
        x: Option<i64>,
        #[arg(long, requires = "x", allow_hyphen_values = true)]
        z: Option<i64>,
    },
    /// Stage a release, verify every installed level, and optionally publish it.
    Preflight {
        /// Saved Studio workspace or game.json directory.
        #[arg(long)]
        project: PathBuf,
        /// Reuse a JSON file containing release settings and input budgets.
        #[arg(long)]
        preset: Option<PathBuf>,
        /// Trusted XRack checkout for compiling a static WebAssembly release.
        #[arg(long)]
        web_sdk: Option<PathBuf>,
        /// Trusted executable that checks each installed scene before publication.
        #[arg(long = "extension")]
        extensions: Vec<PathBuf>,
        /// Choose content, web, mobile-project, mobile-bundle or a local desktop player.
        #[arg(long)]
        target: Option<String>,
        /// Simulation steps per level. Connected games also return a rendered frame.
        #[arg(long,value_parser=clap::value_parser!(u32).range(1..=7200))]
        ticks: Option<u32>,
        /// Render each installed Studio level into an offscreen GPU frame.
        #[arg(long)]
        render: bool,
        /// Require an isolated game-host trial with snapshot rewind and frame replay.
        #[arg(long, requires = "game_host")]
        verify_trial: bool,
        /// Replay these JSON input batches twice during the isolated trial.
        #[arg(long, requires = "verify_trial")]
        trial_input: Option<PathBuf>,
        /// Replay local player actions and assertions against the staged installation.
        #[arg(long, requires = "play_scene", conflicts_with = "verify_trial")]
        play_input: Option<PathBuf>,
        #[arg(long, requires = "play_input")]
        play_scene: Option<String>,
        /// Explicitly trusted executable, required only for game.json.
        #[arg(long)]
        game_host: Option<PathBuf>,
        /// Publish the verified build to a new directory. Omit for a dry run.
        #[arg(long)]
        export: Option<PathBuf>,
        /// Previous Cook output. Requires the matching installed content directory.
        #[arg(long, requires = "base")]
        previous: Option<PathBuf>,
        /// Installed content used to reconstruct unchanged files for the patch.
        #[arg(long, requires = "previous")]
        base: Option<PathBuf>,
    },
}

#[derive(Parser)]
#[command(args_conflicts_with_subcommands = true)]
struct Options {
    /// Opt in to scene ray tracing. The default follows XRACK_RAY_TRACING.
    #[arg(long, value_parser = ["off", "auto", "query", "compute"])]
    ray_tracing: Option<String>,
    /// Inspect an individual ray lighting channel or acceleration structure.
    #[arg(long, requires = "ray_tracing", value_parser = ["off","ao","shadow","gi","reflection","instances","lights"])]
    ray_debug: Option<String>,
    #[command(subcommand)]
    task: Option<Task>,
    /// Inspect scene files, module requirements and recovery status without launching a host.
    #[arg(long, exclusive = true)]
    inspect_project: Option<PathBuf>,
    /// Validate Studio maps and report world-space object bounds and cell counts as JSON.
    #[arg(long, exclusive = true)]
    audit_scenes: Option<PathBuf>,
    /// Explicitly trusted, independently built game executable for a game.json project.
    #[arg(long, conflicts_with_all=["record_replay","verify_replay","extension_sdk","check_extension","serve_play","join_play","serve_project","serve_map","join","merge","create","play","repair_model"])]
    game_host: Option<PathBuf>,
    /// Trust rebuilds at --game-host and reconnect while idle at tick zero.
    #[arg(long, requires = "game_host", conflicts_with = "check")]
    watch_host: bool,
    /// Record acknowledged input batches from the first isolated trial.
    #[arg(long, requires="game_host", conflicts_with_all=["export","cook","install","watch_host"])]
    record_trial: Option<PathBuf>,
    /// Choose a level from the game manifest.
    #[arg(long, requires = "game_host")]
    level: Option<String>,
    /// Select PNG, staged RGBA, native Metal or native Vulkan transport.
    #[arg(long, requires = "project", value_enum)]
    transport: Option<connected::Transport>,
    /// Start in the scene editor, Studio workbench, draft simulation or two-player debugger.
    #[arg(long, requires = "game_host", value_enum)]
    surface: Option<connected::Surface>,
    /// Record initial fixed steps or the latest verified window from --join-play.
    #[arg(long,requires_all=["project","check"],conflicts_with_all=["serve_play","export","play","check_extension","verify_replay","cook","install","join","map"])]
    record_replay: Option<PathBuf>,
    /// Feed keys, named actions, sticks, map orders, casts and choices into Play.
    /// The output is a portable named-action replay for Studio and CI.
    #[arg(long, requires = "record_replay", conflicts_with = "join_play")]
    trial_input: Option<PathBuf>,
    /// Local trial comparison scope. Default checks gameplay for all actors.
    #[arg(long, requires = "trial_input",value_parser=["input","gameplay","strict"])]
    replay_mode: Option<String>,
    /// Record controls in a named level without changing the entry scene.
    #[arg(long, requires = "trial_input")]
    trial_scene: Option<String>,
    /// Replay a recorded scene and report its first failing tick.
    #[arg(long,requires="project",conflicts_with_all=["check","serve_play","join_play","serve_project","serve_map","join","play","export","check_extension","cook","install","map"])]
    verify_replay: Option<PathBuf>,
    /// Print the declared extension API and built-in tool parameters as JSON.
    #[arg(long, exclusive = true)]
    extension_sdk: bool,
    /// Check manifest, dependency order, command values and XRack source without installing.
    #[arg(long,requires="project", conflicts_with_all=["serve_play","join_play","serve_project","serve_map","join","play","check","export","cook","install","map"])]
    check_extension: Option<PathBuf>,
    /// Serve an authoritative multiplayer preview of the project's active scene.
    #[arg(long,requires="project",conflicts_with_all=["join_play","serve_project","serve_map","join","accounts","check","play","export","cook","install","bundle","repair_model","map"])]
    serve_play: Option<std::net::SocketAddr>,
    /// Join a multiplayer preview with the same local project. Use --check for headless playback.
    #[arg(long,requires="project",conflicts_with_all=["serve_project","serve_map","join","accounts","play","export","cook","install","bundle","repair_model","map"])]
    join_play: Option<std::net::SocketAddr>,
    /// Certificate to account mapping. Only editor accounts may commit.
    #[arg(long, requires = "tls_dir", conflicts_with = "join")]
    accounts: Option<PathBuf>,
    /// Accept validated replacements of published files from authenticated editors.
    #[arg(long,requires_all=["serve_project","accounts"])]
    allow_uploads: bool,
    /// Download an existing published input to a new --asset-file and exit.
    #[arg(long,requires_all=["join","tls_dir","asset_file"],conflicts_with_all=["push_asset","scene","assets","map"])]
    fetch_asset: Option<String>,
    /// Replace a published input against an explicit local --base-file and exit.
    #[arg(long,requires_all=["join","tls_dir","asset_file","base_file"],conflicts_with_all=["scene","assets","map"])]
    push_asset: Option<String>,
    #[arg(long, requires = "push_asset")]
    base_file: Option<PathBuf>,
    /// Merge disjoint fixed-size blocks against the remote version before publishing.
    #[arg(long, requires = "push_asset")]
    merge_blocks: bool,
    #[arg(long,requires_all=["join","tls_dir"])]
    asset_file: Option<PathBuf>,
    /// Publish the validated scene catalog and its assets.
    #[arg(long,requires="project",conflicts_with_all=["serve_map","join","check","play","export","cook","create"])]
    serve_project: Option<std::net::SocketAddr>,
    /// Choose a named scene on a shared project server.
    #[arg(long, requires = "join")]
    scene: Option<String>,
    /// Require mutual TLS. Directory contains ca.pem, cert.pem and key.pem.
    #[arg(long)]
    tls_dir: Option<PathBuf>,
    /// DNS server identity when the certificate does not use the socket IP.
    #[arg(long, requires = "tls_dir")]
    server_name: Option<String>,
    /// Serve an existing --map on a trusted interface. Accepted edits persist immediately.
    #[arg(long,requires="map",conflicts_with_all=["join","export","assets","project","check","merge"])]
    serve_map: Option<std::net::SocketAddr>,
    /// Join an editor session. --map may specify a new path for local backups.
    #[arg(long,conflicts_with_all=["serve_map","export","project","check","create","merge"])]
    join: Option<std::net::SocketAddr>,
    /// Merge independently edited objects and components into a new scene.
    #[arg(long,requires_all=["ancestor","map","export"],conflicts_with_all=["project","assets","bundle","install"])]
    merge: Option<PathBuf>,
    /// Common authored scene before both revisions.
    #[arg(long, requires = "merge")]
    ancestor: Option<PathBuf>,
    /// Publish full content or changed files against a previous bundle.
    #[arg(long,requires="project",conflicts_with_all=["export","play","check","install","bundle"])]
    cook: Option<PathBuf>,
    /// Content profile and converter revision for this build.
    #[arg(long, requires = "cook")]
    profile: Option<String>,
    /// Earlier published bundle for an incremental cook.
    #[arg(long, requires = "cook")]
    previous: Option<PathBuf>,
    /// Install a bundle into a new --export directory.
    #[arg(long,requires="export",conflicts_with_all=["project","map","assets","bundle","create"])]
    install: Option<PathBuf>,
    /// Previous installed content tree used by an incremental bundle.
    #[arg(long, requires = "install")]
    base: Option<PathBuf>,
    /// Create a portable game project in a new directory and exit.
    #[arg(long="new",conflicts_with_all=["project","map","assets","export","play","check"])]
    create: Option<PathBuf>,
    /// Choose a project template.
    #[arg(long, requires = "create")]
    template: Option<String>,
    /// Open an exported project with its own declared assets.
    #[arg(long, conflicts_with_all = ["map", "assets"])]
    project: Option<PathBuf>,
    /// Explicitly allow Cargo build scripts, macros and the game to execute.
    #[arg(long,requires="project",conflicts_with_all=["game_host","cook","export","install","play"])]
    trust_cargo: bool,
    /// Explicitly trusted, separately built editor extension. Runs with your user permissions.
    #[arg(long="editor-plugin",requires="project",conflicts_with_all=["play","check","game_host","export","cook"])]
    editor_plugins: Vec<PathBuf>,
    /// Trusted executable with typed inspector, importer and export hooks.
    #[arg(long="editor-extension",requires="project",conflicts_with_all=["play","check","game_host","export","cook"])]
    editor_extensions: Vec<PathBuf>,
    /// Enable FBX and .blend imports with a trusted local Blender executable.
    #[arg(long, requires="project", conflicts_with_all=["play","check","game_host","export","cook"])]
    blender: Option<PathBuf>,
    /// Start the project in a disposable simulation world.
    #[arg(long, requires = "project", conflicts_with = "export")]
    play: bool,
    /// Write a portable project to a new directory, then exit.
    #[arg(long)]
    export: Option<PathBuf>,
    /// Include this native desktop executable as xrack-player.
    #[arg(long, requires = "export")]
    bundle: bool,
    /// Run a packaged scene for this many ticks without opening a window.
    #[arg(long, conflicts_with_all = ["play", "map", "assets", "export"])]
    check: Option<u32>,
    /// Re-import an existing mesh under its current key, even if the old source is missing.
    #[arg(long,requires_all=["project","replacement"],conflicts_with_all=["play","check","export","serve_project","cook","install","join","create"])]
    repair_model: Option<String>,
    /// New source for --repair-model. Dependencies are copied into a fresh folder.
    #[arg(long, requires = "repair_model")]
    replacement: Option<PathBuf>,
    /// An XRack scene (.xrscene) or Tiled point map (.tmj). Save creates new files.
    #[arg(long)]
    map: Option<PathBuf>,
    /// Local model to import under its filename. Repeat for multiple models.
    #[arg(long = "asset")]
    assets: Vec<PathBuf>,
}
fn art_template(file: &std::path::Path) -> Option<atelier::Sample> {
    match file.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "xrvfx" => Some(atelier::Sample::Aurora),
        "xrstage" | "xrskill" | "xratlas" => Some(atelier::Sample::Stage),
        "xrsprite" => Some(atelier::Sample::Skin),
        "xrworld" => Some(atelier::Sample::Map),
        "xrwater" => Some(atelier::Sample::Tank),
        _ => None,
    }
}
fn document_command(
    ui: &studio::Studio,
    action: &str,
    path: &str,
) -> std::io::Result<std::process::Command> {
    use std::io::Error;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    match action {
        "cargo-hub" => {
            cmd.args(["cargo", "hub"]);
            return Ok(cmd);
        }
        "atelier" => {
            cmd.args(["atelier", "--locale"]).arg(ui.get_ui_language());
            return Ok(cmd);
        }
        _ => {}
    }
    let file = PathBuf::from(path);
    if !file.is_absolute() {
        return Err(Error::other("Choose an absolute file path"));
    }
    match action {
        "cells" => {
            let cell = |s: String| {
                s.trim()
                    .parse::<i64>()
                    .map_err(|_| Error::other("Expected signed cell coordinates"))
            };
            let x = cell(ui.get_cell_x())?;
            let z = cell(ui.get_cell_z())?;
            cmd.arg("edit-cell")
                .arg(file)
                .arg("--x")
                .arg(x.to_string())
                .arg("--z")
                .arg(z.to_string());
        }
        "open" | "create" => {
            let ext = file
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if action == "open"
                && matches!(
                    ext.as_str(),
                    "png" | "psd" | "psb" | "ase" | "aseprite" | "tmj" | "tmx"
                )
            {
                cmd.args(["atelier", "--source"])
                    .arg(&file)
                    .arg("--locale")
                    .arg(ui.get_ui_language());
                return Ok(cmd);
            }
            cmd.arg("asset").arg(&file);
            if action == "create" {
                cmd.arg("--new");
            }
            if art_template(&file).is_some() {
                cmd.arg("--locale").arg(ui.get_ui_language());
            } else {
                let kind = studio::resources::Kind::from_path(&file)?;
                let model = ui.get_preview_model();
                if kind == studio::resources::Kind::Animation && !model.is_empty() {
                    cmd.arg("--model").arg(model);
                }
            }
        }
        _ => return Err(Error::other("Unknown document type")),
    }
    Ok(cmd)
}
fn configure_hub(ui: &mut studio::Studio, scope: &mut xrack_runtime::SceneScope) {
    studio::configure_project_history(ui);
    ui.set_can_connect_host(true);
    scope.keep(ui.launch_document().connect_component(ui.as_weak(),|ui,(action,path)|{
        match document_command(ui,action,path).and_then(|mut cmd|cmd.spawn()){
            Ok(mut child)=>{
                ui.set_failed(false);
                ui.set_notice(String::new());
                let weak=ui.as_weak();
                std::thread::spawn(move||{
                    if !child.wait().is_ok_and(|s|s.success()){
                        let _=weak.upgrade_in_event_loop(|mut ui|{
                            ui.set_failed(true);
                            ui.set_notice("The document could not be opened. Check the file and cell coordinates.".into());
                        });
                    }
                });
            }
            Err(e)=>{ui.set_failed(true);ui.set_notice(e.to_string());}
        }
    }));
    scope.keep(ui.connect_host().connect_component(ui.as_weak(), move |ui, (folder,host)| {
        match launch_host(folder,host) {
            Ok(mut child) => {
                ui.invoke_request_file("history-host".into(),folder.clone());
                ui.set_game_folder(String::new());
                ui.set_failed(false);
                let weak=ui.as_weak();
                std::thread::spawn(move ||{
                    if !child.wait().is_ok_and(|status|status.success()) {
                        let _=weak.upgrade_in_event_loop(|mut ui|{
                            ui.set_failed(true);
                            ui.set_notice("Connected Studio exited with an error. Check the host build and project compatibility.".into());
                        });
                    }
                });
            }
            Err(e)=>{ui.set_failed(true);ui.set_notice(e.to_string());}
        }
    }));
}

fn launch_host(folder: &str, host: &str) -> std::io::Result<std::process::Child> {
    let directory = std::fs::canonicalize(folder)?;
    let executable = std::fs::canonicalize(host)?;
    let editor = std::env::current_exe()?.canonicalize()?;
    if !executable.is_file() || executable == editor {
        return Err(std::io::Error::other(
            "Choose a game executable, not the editor",
        ));
    }
    studio::ProjectDocument::load(&directory, None)?;
    std::process::Command::new(editor)
        .arg("--project")
        .arg(directory)
        .arg("--game-host")
        .arg(executable)
        .spawn()
}

/// Run Studio with only the profiles and starters explicitly trusted by the launcher.
pub fn run(profile: studio::GameProfile, default_template: &str) -> Result<(), String> {
    let options = Options::parse();
    if let Some(Task::Atelier(ref task)) = options.task {
        return atelier::run(task);
    }
    if let Some(Task::Verify { check }) = &options.task {
        return check.run(&profile);
    }
    if let Some(Task::CheckSource { workspace, entry }) = &options.task {
        let workspace = xrack_devtools::Workspace::open(workspace).map_err(|e| e.message)?;
        let report = workspace.check_source(entry, "studio");
        println!("{}", report.value);
        return if report.exit == 0 {
            Ok(())
        } else {
            Err("XRack source check failed".into())
        };
    }
    if let Some(Task::Cargo { action }) = &options.task {
        return action.execute().map_err(|e| e.to_string());
    }
    if options.task.is_none()
        && options.game_host.is_none()
        && let Some(path) = &options.project
        && (path.file_name().is_some_and(|p| p == "Cargo.toml")
            || path.join("Cargo.toml").is_file())
    {
        return cargo_project::open_path(
            path,
            options.trust_cargo,
            options.check,
            options.transport.unwrap_or_default(),
        )
        .map_err(|e| e.to_string());
    }
    let profile = if let Some(mode) = options.ray_tracing.as_deref() {
        xrack_renderer_wgpu::configure_ray_tracing(
            mode,
            options.ray_debug.as_deref().unwrap_or("off"),
        )?;
        profile.with_preview_rays(mode != "off")
    } else {
        profile
    };
    let catalog = xrack_templates::catalog().map_err(|e| e.to_string())?;
    let profile = profile
        .with_project_starters(catalog.iter().map(|item| studio::ProjectStarter {
            id: &item.id,
            entry: &item.entry,
            scene: item.kind == "studio",
            populate: xrack_templates::populate,
        }))
        .map_err(|e| e.to_string())?;
    dispatch_task(options, profile, default_template)
}

fn dispatch_task(
    mut options: Options,
    profile: studio::GameProfile,
    default_template: &str,
) -> Result<(), String> {
    match &options.task {
        Some(Task::Soundtrack(request)) => return request.run(profile).map_err(|e| e.to_string()),
        Some(Task::DebugActor {
            project,
            scene,
            actor,
            ticks,
            watch,
            extension,
            stop_line,
            when_changed,
            replay,
            output,
        }) => {
            let analyzer = extension
                .as_deref()
                .map(studio::ProcessPlugin::extension)
                .transpose()
                .map_err(|e| e.to_string())?;
            let report = studio::trace_actor_with_extension(
                project,
                profile,
                studio::ActorTrace {
                    scene: *scene,
                    actor: *actor,
                    ticks: *ticks,
                    watches: watch,
                    stop_line: *stop_line,
                    when_changed: when_changed.as_deref(),
                    replay: replay.as_deref(),
                },
                output,
                analyzer.as_ref(),
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::PlayerKit { output, libraries }) => {
            let result = studio::export_player_kit(output, &profile, libraries)
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::AssemblePlayer {
            project,
            kit,
            output,
            target,
            arch,
            ticks,
            bundle_id,
        }) => {
            let result = if let Some(id) = bundle_id {
                if target != "macos" {
                    return Err("--bundle-id requires --target macos".into());
                }
                studio::assemble_macos_app(project, kit, output, id, arch, *ticks, profile)
            } else {
                if output.extension().is_some_and(|ext| ext == "app") {
                    return Err("Specify --bundle-id to create a macOS app".into());
                }
                studio::assemble_player(project, kit, output, target, arch, *ticks, profile)
            }
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::PreviewKit { project, kit }) => {
            let kit = studio::logic::kit::Kit::load(kit).map_err(|e| e.to_string())?;
            let report = studio::preview_kit(&kit, project, profile).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::UnbindKit {
            project,
            name,
            level,
            placement,
            output,
        }) => {
            return studio::unbind_kit(name, level, *placement, project, output, profile)
                .map_err(|e| e.to_string());
        }
        Some(Task::UninstallKit {
            project,
            name,
            output,
        }) => {
            return studio::uninstall_kit(name, project, output, profile)
                .map_err(|e| e.to_string());
        }
        Some(Task::InstallKit {
            project,
            kit,
            level,
            actor,
            placement,
            prototype,
            upgrade,
            output,
        }) => {
            let kit = studio::logic::kit::Kit::load(kit).map_err(|e| e.to_string())?;
            match (level, actor, placement) {
                (Some(level), Some(actor), Some(placement)) => studio::KitInstall {
                    level,
                    actor,
                    placement: *placement,
                    prototype: *prototype,
                    upgrade: *upgrade,
                }
                .publish(&kit, project, output, profile),
                (None, None, None) => studio::install_kit(&kit, project, output, profile, *upgrade),
                _ => return Err("Provide level, actor and placement together".into()),
            }
            .map_err(|e| e.to_string())?;
            println!("Installed {} revision {}", kit.name(), kit.revision());
            return Ok(());
        }
        Some(Task::BindKit {
            project,
            name,
            level,
            actor,
            placement,
            prototype,
            output,
        }) => {
            studio::KitInstall {
                level,
                actor,
                placement: *placement,
                prototype: *prototype,
                upgrade: false,
            }
            .bind(name, project, output, profile)
            .map_err(|e| e.to_string())?;
            println!("Bound {name} / {actor} to {level} #{placement}");
            return Ok(());
        }
        Some(Task::BuildKit { source, output }) => {
            let kit = studio::logic::kit::Kit::load(source).map_err(|e| e.to_string())?;
            kit.publish(output).map_err(|e| e.to_string())?;
            println!(
                "Built {} revision {} ({} actors)",
                kit.name(),
                kit.revision(),
                kit.actors().len()
            );
            return Ok(());
        }
        Some(Task::PackAssets {
            project,
            keys,
            output,
        }) => {
            let result =
                studio::export_asset_pack(project, keys, output).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::ImportAssets {
            project,
            pack,
            namespace,
            replace,
            apply,
        }) => {
            let install = if *replace {
                studio::reimport_asset_pack
            } else {
                studio::import_asset_pack
            };
            let result =
                install(project, pack, namespace.as_deref(), *apply).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::Mix(request)) => return request.run(profile).map_err(|e| e.to_string()),
        Some(Task::Snapshot(request)) => {
            return request.capture(profile).map_err(|e| e.to_string());
        }
        Some(Task::Balance {
            project,
            component,
            apply,
            export,
        }) => {
            if let Some(sheet) = apply {
                let count = studio::apply_balance_sheet(project, profile, sheet, export.as_deref())
                    .map_err(|e| e.to_string())?;
                println!(
                    "{}",
                    serde_json::json!({"changed":count,"published":export.is_some()})
                );
            } else {
                let name = component.as_deref().ok_or("Choose a component")?;
                println!(
                    "{}",
                    studio::balance_sheet(project, profile, name).map_err(|e| e.to_string())?
                );
            }
            return Ok(());
        }
        Some(Task::BakeHlod {
            preview,
            max_bytes,
            world,
            assets,
            medium_rows,
            far_rows,
            max_scale,
        }) => {
            use xrack_game::content::{
                Snapshot,
                hlod::{AutoHlod, Hlod},
            };
            let snapshot = Snapshot::open(world).map_err(|e| e.to_string())?;
            let (_, stats) = Hlod::prepare_auto(
                &snapshot,
                &AutoHlod {
                    groupable: assets.iter().copied().collect(),
                    medium_rows: *medium_rows,
                    far_rows: *far_rows,
                    max_scale: *max_scale,
                },
                *max_bytes,
                !*preview,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&stats).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::ServeState(options)) => {
            return tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(options.run(profile))
                .map_err(|e| e.to_string());
        }
        Some(Task::ReadState(options)) => {
            return tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(options.run())
                .map_err(|e| e.to_string());
        }
        Some(Task::ImportModel {
            project,
            source,
            key,
            blender,
            extension,
            replace,
        }) => {
            use studio::EditorPlugin;
            let tool = if let Some(exe) = blender {
                studio::ModelConverter::blender(exe).map_err(|e| e.to_string())?
            } else {
                let path = extension.as_deref().ok_or("Select a model converter")?;
                studio::ProcessPlugin::extension(path)
                    .map_err(|e| e.to_string())?
                    .model_converter()
                    .ok_or("Extension does not declare an importer")?
            };
            tool.import_project(project, source, key, *replace, profile)
                .map_err(|e| e.to_string())?;
            println!("{}", serde_json::json!({"key":key,"replaced":replace}));
            return Ok(());
        }
        Some(Task::SceneFiles {
            project,
            plan,
            apply,
        }) => {
            let actions: studio::ScenePlan = if let Some(path) = plan {
                let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
                if file.metadata().map_err(|e| e.to_string())?.len() > 2 << 20 {
                    return Err("Scene plan exceeds 2 MiB".into());
                }
                serde_json::from_reader(file).map_err(|e| e.to_string())?
            } else {
                Default::default()
            };
            let report =
                studio::organize_scenes(project, &actions, *apply).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::ReimportChanged { project, apply }) => {
            let report = studio::reimport_changed(project, profile, apply.as_deref())
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::AssetPaths {
            project,
            index,
            references,
            plan,
            apply,
        }) => {
            if *index {
                studio::index_asset_inputs(project).map_err(|e| e.to_string())?;
            }
            let actions: Vec<studio::AssetMove> = if let Some(path) = plan {
                let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
                if file.metadata().map_err(|e| e.to_string())?.len() > 2 << 20 {
                    return Err("Asset plan exceeds 2 MiB".into());
                }
                serde_json::from_reader(file).map_err(|e| e.to_string())?
            } else {
                Vec::new()
            };
            let report = studio::relocate_assets_with_usage(
                project,
                &actions,
                *apply,
                references.then_some(profile),
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::PrepareAssets {
            project,
            cache,
            shared,
        }) => {
            let report = studio::prepare_assets(project, cache, shared.as_deref())
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::Templates { json }) => {
            println!(
                "{}",
                xrack_templates::describe(*json).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Task::New {
            destination,
            template,
        }) => {
            options.create = Some(destination.clone());
            options.template = Some(template.clone().unwrap_or_else(|| "basic".into()));
        }
        _ => {}
    }
    if let Some(Task::Asset {
        path,
        new,
        model,
        locale,
        edits,
        check,
    }) = &options.task
    {
        if let Some(sample) = art_template(path) {
            if *new && path.try_exists().map_err(|e| e.to_string())? {
                return Err("Choose a new resource filename".into());
            }
            if model.is_some() {
                return Err(
                    "Use the sprite or mesh inputs on the emitter when editing an effect".into(),
                );
            }
            if *new
                && sample == atelier::Sample::Stage
                && !path
                    .extension()
                    .is_some_and(|v| v.eq_ignore_ascii_case("xrstage"))
            {
                return Err("Create a .xrstage here. Export an atlas or build a skill from the Stage workspace.".into());
            }
            let task = atelier::Options {
                profile: None,
                source: (!*new).then(|| path.clone()),
                root: None,
                locale: locale.clone(),
                sample,
                world: false,
                tick: 0,
                inspect_slot: None,
                bake_light: false,
                bake_section: false,
                material: None,
                check: *check,
                edit: !*check,
                edits: edits.clone(),
                save_as: (*new || edits.iter().any(|s| !atelier::stage_selection(s)))
                    .then(|| path.clone()),
                export: None,
                cache: None,
                replay: None,
                sheet: None,
                frames: 32,
                stride: 3,
                snapshot: None,
            };
            return atelier::run(&task);
        }
        return resources::open(path, *new, model.as_deref(), edits, *check, profile);
    }
    #[cfg(feature = "studio_live")]
    if options.bundle {
        return Err("Build standalone players with the AOT studio target".into());
    }

    run_project_tools(options, profile, default_template)
}

fn run_project_tools(
    mut options: Options,
    profile: studio::GameProfile,
    default_template: &str,
) -> Result<(), String> {
    if let Some(Task::GpuCheck {
        width,
        height,
        shader_textures,
        clearcoat,
        gpu_lights,
    }) = &options.task
    {
        use xrack_renderer_wgpu::{RenderDevice, SceneRequirements};
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let gpu = pollster::block_on(RenderDevice::request(instance, None))?;
        let adapter = gpu.adapter_info();
        let caps = gpu.scene_capabilities();
        let errors = caps.check(SceneRequirements {
            extent: [*width, *height],
            clearcoat: *clearcoat,
            shader_textures: *shader_textures,
            require_gpu_light_grid: *gpu_lights,
        });
        let report = serde_json::json!({
            "schema":1, "adapter":adapter.name,"backend":adapter.backend.to_str(),
            "platform":std::env::consts::OS, "max_side":caps.max_side,
            "vertex_attributes":caps.vertex_attributes, "varying_slots":caps.varying_slots,
            "sampled_textures":caps.sampled_textures, "shader_textures":caps.shader_textures,
            "coated_shader_textures":caps.coated_shader_textures, "gpu_light_grid":caps.gpu_light_grid,
            "timestamps":caps.timestamps,"compatible":errors.is_empty(),"errors":errors,
            "request":{"width":width,"height":height,"shader_textures":shader_textures,"clearcoat":clearcoat,"gpu_lights":gpu_lights}
        });
        println!("{report}");
        return if errors.is_empty() {
            Ok(())
        } else {
            Err("GPU compatibility check failed".into())
        };
    }
    if let Some(Task::EditCell {
        scene,
        x,
        z,
        radius,
        plan,
        max_page_bytes,
    }) = &options.task
    {
        let mut cells = Vec::new();
        let r = i64::from(*radius);
        for dx in -r..=r {
            for dz in -r..=r {
                cells.push([
                    x.checked_add(dx).ok_or("Invalid cell X")?,
                    z.checked_add(dz).ok_or("Invalid cell Z")?,
                ]);
            }
        }
        if *plan {
            let report = xrack_game::map::SceneArchive::open(scene)
                .and_then(|archive| archive.plan_edit(&cells))
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
            );
            if max_page_bytes.is_some_and(|limit| report.page_bytes > limit) {
                return Err("Cell selection exceeds the page budget".into());
            }
            return Ok(());
        }
        let (mut ui, mut scope) = studio::open_cells_bounded(
            scene,
            &cells,
            profile,
            max_page_bytes.unwrap_or(usize::MAX),
        )
        .map_err(|e| e.to_string())?;
        studio::configure_desktop_language(&mut ui);
        configure_hub(&mut ui, &mut scope);
        return xrack_platform_winit::run(ui);
    }
    if let Some(Task::Cells { scene, x, z }) = &options.task {
        let cell = x.zip(*z).map(|(x, z)| [x, z]);
        println!(
            "{}",
            studio::inspect_cells(scene, cell).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if let Some(Task::Preflight {
        preset,
        web_sdk,
        extensions,
        project,
        target,
        ticks,
        render,
        verify_trial,
        trial_input,
        play_input,
        play_scene,
        game_host,
        export,
        previous,
        base,
    }) = options.task.take()
    {
        let preset = preset
            .as_deref()
            .map(studio::ReleasePreset::read)
            .transpose()
            .map_err(|e| format!("Invalid release preset: {e}"))?
            .unwrap_or_default();
        let ticks = ticks.or(preset.ticks).unwrap_or(60);
        let render = render || preset.render;
        let target = target
            .or_else(|| preset.target.clone())
            .unwrap_or_else(|| "desktop".to_string());
        let request = studio::Preflight {
            target: &target,
            ticks,
            host: game_host.as_deref(),
            output: export.as_deref(),
            patch: previous.as_deref().zip(base.as_deref()),
        };
        let mut gpu = None;
        let mut check_frame = |ui: studio::Studio| -> std::io::Result<()> {
            if gpu.is_none() {
                gpu = Some(snapshot::renderer()?);
            }
            let renderer = gpu
                .as_mut()
                .ok_or_else(|| std::io::Error::other("Missing GPU renderer"))?;
            let mut preview = xrack_renderer_wgpu::preview::PreviewScene::new(Box::new(ui));
            let png = preview.render(renderer).map_err(std::io::Error::other)?;
            snapshot::validate(png)?;
            Ok(())
        };
        if extensions.len() > 16 {
            return Err("Choose at most 16 release extensions".into());
        }
        let extensions = extensions
            .iter()
            .map(|path| studio::ProcessPlugin::extension(path))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        let report = studio::preflight_with_tools(
            &project,
            profile,
            request,
            connected::check_release,
            if render { Some(&mut check_frame) } else { None },
            if verify_trial {
                Some((connected::check_trial, trial_input.as_deref()))
            } else {
                None
            },
            preset,
            studio::ReleaseTools {
                play_input: play_scene.as_deref().zip(play_input.as_deref()),
                web_sdk: web_sdk.as_deref(),
                extensions: &extensions,
            },
        );
        println!("{}", report.json().map_err(|e| e.to_string())?);
        return if report.ready() {
            Ok(())
        } else {
            Err("Project preflight failed. See the JSON report.".into())
        };
    }
    if let Some(root) = options.audit_scenes.as_deref() {
        println!("{}", studio::audit_scenes(root).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if let Some(root) = options.inspect_project.as_deref() {
        println!(
            "{}",
            studio::inspect_project(root, &profile).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    if let Some(exe) = options.game_host.take() {
        return run_game_host(exe, options);
    }
    run_replay_and_extensions(options, profile, default_template)
}

fn run_game_host(exe: PathBuf, options: Options) -> Result<(), String> {
    if options.install.is_some() || options.cook.is_some() || options.export.is_some() {
        if options.watch_host
            || options.level.is_some()
            || options.surface.is_some()
            || options.transport.is_some()
        {
            return Err("Game publishing operates on every level without viewport options".into());
        }
        let validate = |doc: &studio::ProjectDocument| connected::validate_game(doc, &exe);
        if let Some(bundle) = &options.install {
            let out = options
                .export
                .as_deref()
                .ok_or("Missing export destination")?;
            let count = studio::install_game(bundle, options.base.as_deref(), out, None, validate)
                .map_err(|e| e.to_string())?;
            println!("Installed {count} game files");
            return Ok(());
        }
        let root = options.project.as_deref().ok_or("Missing game project")?;
        if let Some(out) = &options.cook {
            let count = studio::cook_game(
                root,
                options.profile.as_deref().unwrap_or("desktop"),
                options.previous.as_deref(),
                out,
                validate,
            )
            .map_err(|e| e.to_string())?;
            println!("Cooked {count} game files");
            return Ok(());
        }
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let bundle = dir.path().join("full");
        let out = options
            .export
            .as_deref()
            .ok_or("Missing export destination")?;
        studio::cook_game(root, "desktop", None, &bundle, validate).map_err(|e| e.to_string())?;
        let count = studio::install_game(
            &bundle,
            None,
            out,
            options.bundle.then_some(exe.as_path()),
            validate,
        )
        .map_err(|e| e.to_string())?;
        println!("Exported {count} game files");
        return Ok(());
    }
    connected::run(
        options.project.as_deref().ok_or("Missing project")?,
        options.level.as_deref(),
        &exe,
        options.transport.unwrap_or_default(),
        connected::Launch {
            surface: options.surface.unwrap_or_else(|| {
                if options.record_trial.is_some() {
                    connected::Surface::Trial
                } else {
                    Default::default()
                }
            }),
            record: options.record_trial,
            check: options.check,
            watch: options.watch_host,
        },
    )
    .map_err(|e| e.to_string())
}

fn run_replay_and_extensions(
    options: Options,
    profile: studio::GameProfile,
    default_template: &str,
) -> Result<(), String> {
    if (options.cook.is_some() || options.export.is_some())
        && options.project.as_ref().is_some_and(|p| {
            p.join("game.json").is_file()
                || (p.ends_with("Studio")
                    && p.parent()
                        .is_some_and(|dir| dir.join("game.json").is_file()))
        })
    {
        return Err("Publish the game.json project with --game-host and the matching trusted game executable".into());
    }
    if let (Some(root), Some(path), Some(count)) =
        (&options.project, &options.record_replay, options.check)
        && options.join_play.is_none()
    {
        if let Some(inputs) = &options.trial_input {
            studio::record_input_replay_with_mode(
                root,
                path,
                inputs,
                count,
                options.trial_scene.as_deref(),
                &profile,
                match options.replay_mode.as_deref() {
                    Some("input") => studio::play::ReplayMode::Input,
                    Some("strict") => studio::play::ReplayMode::Strict,
                    _ => studio::play::ReplayMode::Gameplay,
                },
            )
        } else {
            studio::record_replay_with_profile(root, path, count, &profile)
        }
        .map_err(|e| e.to_string())?;
        println!("recorded {count} steps");
        return Ok(());
    }
    if let (Some(root), Some(path)) = (&options.project, &options.verify_replay) {
        let tick =
            studio::verify_replay_with_profile(root, path, &profile).map_err(|e| e.to_string())?;
        println!("verified through tick {tick}");
        return Ok(());
    }
    if options.extension_sdk {
        println!(
            "{}",
            studio::extension_catalog().map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if let Some(path) = options.check_extension.as_deref() {
        let root = options
            .project
            .as_deref()
            .ok_or("Extension check needs a project folder")?;
        println!(
            "{}",
            studio::inspect_extension_with_profile(root, path, profile)
                .map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    run_network_or_open(options, profile, default_template)
}

fn run_network_or_open(
    options: Options,
    profile: studio::GameProfile,
    default_template: &str,
) -> Result<(), String> {
    if options.server_name.is_some() && options.join.is_none() && options.join_play.is_none() {
        return Err("--server-name Requires --join or --join-play".into());
    }
    if let Some(addr) = options.serve_play.or(options.join_play) {
        let root = options
            .project
            .as_deref()
            .ok_or("Multiplayer requires --project")?;
        let tls = options.tls_dir.as_deref();
        let name = options.server_name.as_deref();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        if options.serve_play.is_some() {
            return runtime.block_on(async {
                let server = studio::PlayServer::bind_with_profile(root, addr, tls, &profile)
                    .await
                    .map_err(|e| e.to_string())?;
                println!(
                    "XRack Play {}",
                    server.address().map_err(|e| e.to_string())?
                );
                std::io::Write::flush(&mut std::io::stdout()).map_err(|e| e.to_string())?;
                server.run().await.map_err(|e| e.to_string())
            });
        }
        if let Some(count) = options.check {
            println!(
                "{}",
                runtime
                    .block_on(studio::check_play_with_profile(
                        root,
                        addr,
                        tls,
                        name,
                        count,
                        options.record_replay.as_deref(),
                        &profile
                    ))
                    .map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        let (ui, _scope) = runtime
            .block_on(studio::join_play_with_profile(
                root, addr, tls, name, &profile,
            ))
            .map_err(|e| e.to_string())?;
        return xrack_platform_winit::run(ui);
    }
    if let (Some(root), Some(key), Some(file)) = (
        &options.project,
        &options.repair_model,
        &options.replacement,
    ) {
        return studio::repair_model(root, key, file).map_err(|e| e.to_string());
    }
    if options.tls_dir.is_some()
        && options
            .serve_map
            .or(options.serve_project)
            .or(options.join)
            .is_none()
    {
        return Err("--tls-dir Requires --serve-map, --serve-project or --join Use".into());
    }
    if let Some(addr) = options.serve_map.or(options.serve_project).or(options.join) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        if options.serve_map.is_some() || options.serve_project.is_some() {
            return runtime.block_on(async {
                let mut server = if let Some(dir) = options.project {
                    studio::Authority::project_with_profile(addr, &dir, profile.clone()).await
                } else {
                    studio::Authority::open(
                        addr,
                        &options.map.ok_or("Use --map Specify an existing map")?,
                    )
                    .await
                }
                .map_err(|e| e.to_string())?;
                if let Some(dir) = options.tls_dir.as_deref() {
                    server = server.require_tls(dir).map_err(|e| e.to_string())?;
                }
                if let Some(policy) = options.accounts.as_deref() {
                    server = server.restrict(policy).map_err(|e| e.to_string())?;
                }
                if options.allow_uploads {
                    server = server.allow_uploads().map_err(|e| e.to_string())?;
                }
                println!(
                    "XRack map authority on {}",
                    server.address().map_err(|e| e.to_string())?
                );
                let mut tick = tokio::time::interval(std::time::Duration::from_millis(15));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tick.tick().await;
                    server.poll().map_err(|e| e.to_string())?;
                }
            });
        }
        if let Some(file) = options.asset_file.as_deref() {
            let name = options
                .fetch_asset
                .as_deref()
                .or(options.push_asset.as_deref())
                .ok_or("--asset-file Requires --fetch-asset or --push-asset")?;
            let result = runtime
                .block_on(studio::transfer_asset(
                    addr,
                    options.tls_dir.as_deref().ok_or("Requires --tls-dir")?,
                    options.server_name.as_deref(),
                    name,
                    file,
                    options.base_file.as_deref(),
                    options.merge_blocks,
                ))
                .map_err(|e| e.to_string())?;
            println!("{result}");
            return Ok(());
        }
        let path = options.map.unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join(format!("xrack-local-{}.xrscene", std::process::id()))
        });
        let (mut ui, _scope) = runtime
            .block_on(studio::join_scene(
                addr,
                path,
                &options.assets,
                options
                    .tls_dir
                    .as_deref()
                    .map(|dir| (dir, options.server_name.as_deref())),
                options.scene.as_deref(),
            ))
            .map_err(|e| e.to_string())?;
        studio::configure_desktop_language(&mut ui);
        return xrack_platform_winit::run(ui);
    }

    open_project_or_map(options, profile, default_template)
}

fn open_project_or_map(
    options: Options,
    profile: studio::GameProfile,
    default_template: &str,
) -> Result<(), String> {
    if let Some(other) = &options.merge {
        return studio::merge(
            options.ancestor.as_deref().ok_or("Common base required")?,
            options.map.as_deref().ok_or("Local map required")?,
            other,
            options.export.as_deref().ok_or("Output path required")?,
        )
        .map_err(|e| e.to_string());
    }
    if let Some(dir) = options.create {
        let id = options.template.as_deref().unwrap_or(default_template);
        let resolved = xrack_templates::find(id).map_or(id, |t| t.id.as_str());
        profile
            .create_project(&xrack_templates::destination(dir), resolved)
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let player = executable.file_stem().is_some_and(|s| s == "xrack-player");
    let project = if player {
        Some(studio::installed_content_path(&executable))
    } else {
        options.project
    };
    if let Some(out) = options.cook {
        let dir = project.ok_or("Use --project Specify project")?;
        let n = studio::cook_with_profile(
            &dir,
            options.profile.as_deref().unwrap_or("portable-1"),
            options.previous.as_deref(),
            &out,
            profile,
        )
        .map_err(|e| e.to_string())?;
        println!("packed {n} files");
        return Ok(());
    }
    if let Some(input) = options.install {
        let out = options.export.ok_or("Use --export Specify a new folder")?;
        let n = studio::install_with_profile(&input, options.base.as_deref(), &out, profile)
            .map_err(|e| e.to_string())?;
        println!("installed {n} files");
        return Ok(());
    }
    if let Some(ticks) = options.check {
        let root = project.ok_or("Use --project Specify project")?;
        let completed =
            studio::check_project_with_profile(&root, ticks, profile).map_err(|e| e.to_string())?;
        println!("simulated {completed} ticks");
        return Ok(());
    }
    if let Some(dir) = project {
        if !player && let Some(output) = &options.export {
            return studio::build_project_with_profile(&dir, output, options.bundle, profile)
                .map_err(|e| e.to_string());
        }
        let (mut ui, mut scope) = if (!options.editor_plugins.is_empty()
            || !options.editor_extensions.is_empty()
            || options.blender.is_some())
            && !player
        {
            let mut plugins = options
                .editor_plugins
                .iter()
                .map(|path| {
                    studio::ProcessPlugin::new(path)
                        .map(|p| Box::new(p) as Box<dyn studio::EditorPlugin>)
                })
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            for path in &options.editor_extensions {
                plugins.push(Box::new(
                    studio::ProcessPlugin::extension(path).map_err(|e| e.to_string())?,
                ));
            }
            if let Some(path) = options.blender.as_deref() {
                plugins.push(Box::new(
                    studio::ModelConverter::blender(path).map_err(|e| e.to_string())?,
                ));
            }
            studio::open_project_with_extensions(&dir, profile, plugins)
        } else if player {
            studio::open_installed_project(&dir, profile, None)
        } else {
            studio::open_project_with_profile(&dir, player || options.play, profile)
        }
        .map_err(|e| e.to_string())?;
        ui.set_player(player);
        if !player {
            studio::configure_desktop_language(&mut ui);
        }
        if !player && !options.play {
            configure_hub(&mut ui, &mut scope);
            ui.invoke_action("model".into());
        }
        return xrack_platform_winit::run(ui);
    }
    if options.export.is_some()
        && let Some(path) = &options.map
        && !path.is_file()
    {
        return Err("Map to export not found".into());
    }
    let default_start = options.map.is_none() && options.assets.is_empty();
    let path = options.map.unwrap_or_else(|| {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("xrack-level.xrscene")
    });
    if let Some(dir) = options.export {
        if !options.bundle {
            return studio::export(&path, &options.assets, &dir).map_err(|e| e.to_string());
        }
        return studio::bundle_map(&path, &options.assets, &dir).map_err(|e| e.to_string());
    }
    let (mut ui, mut scope) = studio::open_with_profile(&path, &options.assets, profile, None)
        .map_err(|e| e.to_string())?;
    studio::configure_desktop_language(&mut ui);
    configure_hub(&mut ui, &mut scope);
    if default_start {
        ui.set_hub(true);
    }
    xrack_platform_winit::run(ui)
}
