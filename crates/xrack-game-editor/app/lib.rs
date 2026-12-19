use xrack_game_editor as studio;
mod connected;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
struct Options {
    /// Inspect scene files, module requirements and recovery status without launching a host.
    #[arg(long, exclusive = true)]
    inspect_project: Option<PathBuf>,
    /// Explicitly trusted, independently built game executable for a game.json project.
    #[arg(long, conflicts_with_all=["record_replay","verify_replay","extension_sdk","check_extension","serve_play","join_play","serve_project","serve_map","join","merge","create","play","repair_model"])]
    game_host: Option<PathBuf>,
    /// Trust rebuilds at --game-host and reconnect while idle at tick zero.
    #[arg(long, requires = "game_host", conflicts_with = "check")]
    watch_host: bool,
    /// Choose a level from the game manifest.
    #[arg(long, requires = "game_host")]
    level: Option<String>,
    /// Force a portable PNG viewport or require the Metal transport.
    #[arg(long, requires = "game_host", value_enum)]
    transport: Option<connected::Transport>,
    /// Start in the scene editor, Studio workbench, draft simulation or two-player debugger.
    #[arg(long, requires = "game_host", value_enum)]
    surface: Option<connected::Surface>,
    /// Record initial fixed steps or the latest verified window from --join-play.
    #[arg(long,requires_all=["project","check"],conflicts_with_all=["serve_play","export","play","check_extension","verify_replay","cook","install","join","map"])]
    record_replay: Option<PathBuf>,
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
    /// Merge independently moved points or components into a new Tiled file.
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
    /// A Tiled point map. A new file is created only on Save.
    #[arg(long)]
    map: Option<PathBuf>,
    /// Local model to import under its filename. Repeat for multiple models.
    #[arg(long = "asset")]
    assets: Vec<PathBuf>,
}
fn configure_hub(ui: &mut studio::Studio, scope: &mut xrack_runtime::SceneScope) {
    studio::configure_project_history(ui);
    ui.set_can_connect_host(true);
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
    if let Some(root) = options.inspect_project.as_deref() {
        println!(
            "{}",
            studio::inspect_project(root, &profile).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if let Some(exe) = options.game_host {
        if options.install.is_some() || options.cook.is_some() || options.export.is_some() {
            if options.watch_host
                || options.level.is_some()
                || options.surface.is_some()
                || options.transport.is_some()
            {
                return Err(
                    "Game publishing operates on every level without viewport options".into(),
                );
            }
            let validate = |doc: &studio::ProjectDocument| connected::validate_game(doc, &exe);
            if let Some(bundle) = &options.install {
                let out = options
                    .export
                    .as_deref()
                    .ok_or("Missing export destination")?;
                let count =
                    studio::install_game(bundle, options.base.as_deref(), out, None, validate)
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
            studio::cook_game(root, "desktop", None, &bundle, validate)
                .map_err(|e| e.to_string())?;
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
        return connected::run(
            options.project.as_deref().ok_or("Missing project")?,
            options.level.as_deref(),
            &exe,
            options.transport.unwrap_or_default(),
            connected::Launch {
                surface: options.surface.unwrap_or_default(),
                check: options.check,
                watch: options.watch_host,
            },
        )
        .map_err(|e| e.to_string());
    }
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
        studio::record_replay_with_profile(root, path, count, &profile)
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
                .join(format!("xrack-local-{}.tmj", std::process::id()))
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
        return profile
            .create_project(
                &dir,
                options.template.as_deref().unwrap_or(default_template),
            )
            .map_err(|e| e.to_string());
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let player = executable.file_stem().is_some_and(|s| s == "xrack-player");
    let project = if player {
        Some(executable.with_file_name("content.xrgame"))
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
        let (mut ui, mut scope) =
            studio::open_project_with_profile(&dir, player || options.play, profile)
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
            .join("xrack-level.tmj")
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
