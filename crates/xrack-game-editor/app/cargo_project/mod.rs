//! Studio's Cargo adapter. Package metadata describes data, never Rust paths
//! or executables. Rust factories remain the only source of activated modules.
mod build;
mod content;
mod cook;
mod desk;
pub(crate) mod export;
mod hub;
mod ios;
mod portable;
mod watch;
use crate::connected;
use build::{Build, cargo, run};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
pub(crate) use watch::Watch;
use xrack_game::map::WorldMap;
use xrack_game_editor::{self as studio, ipc::invalid};

#[derive(Clone, clap::Args)]
pub(crate) struct Project {
    /// Package directory, Cargo.toml or workspace.
    #[arg(default_value = ".")]
    path: PathBuf,
    #[arg(long, short = 'p')]
    package: Option<String>,
    #[arg(long)]
    bin: Option<String>,
    /// Allow Cargo, build scripts, procedural macros and the game to run as this user.
    #[arg(long)]
    trust: bool,
    #[arg(long)]
    offline: bool,
    #[arg(long)]
    locked: bool,
}

#[derive(clap::Subcommand)]
pub(crate) enum Action {
    /// Browse Cargo projects, duplicate levels, import assets and inspect references.
    Hub(hub::Hub),
    /// Create a normal game, a separate Rust plugin and a shared scene.
    New {
        path: PathBuf,
        #[arg(long, default_value = "orbit")]
        name: String,
        /// Development only. Resolve unpublished XRack crates from a source workspace.
        #[arg(long)]
        source: Option<PathBuf>,
    },
    /// Read Cargo.toml without executing the project or resolving dependencies.
    Inspect {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Review a Cargo project, manage dependencies and mount its XRack panels.
    Manage {
        #[command(flatten)]
        project: Project,
        #[arg(long,value_parser=["en-US","zh-CN"])]
        locale: Option<String>,
        #[arg(long)]
        snapshot: Option<PathBuf>,
    },
    /// Build the selected game and attach the connected viewport.
    Open {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        watch: bool,
        #[arg(long, value_enum, default_value = "auto")]
        transport: connected::Transport,
        /// Reopen the last unsaved draft if the source file has not changed.
        #[arg(long)]
        recover: bool,
        #[arg(long)]
        level: Option<String>,
    },
    /// Exercise a portable GPU viewport and optionally move state to a new game process.
    Check {
        #[command(flatten)]
        project: Project,
        #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u32).range(1..=7200))]
        ticks: u32,
        #[arg(long)]
        reload: bool,
    },
    /// Replay input on independent local or SSH players and compare checkpoints.
    Lab {
        #[command(flatten)]
        project: Project,
        #[command(flatten)]
        lab: connected::lab::Lab,
    },
    /// List direct Cargo plugins and compare them with the actual game registry.
    Plugins {
        #[command(flatten)]
        project: Project,
    },
    /// Build a player without Studio or choose another Rust target.
    Build {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        release: bool,
        #[arg(long)]
        target: Option<String>,
    },
    /// Export a WebGPU site, iOS simulator app or native mobile game library.
    Export {
        #[command(flatten)]
        project: Project,
        #[arg(long, value_enum)]
        platform: export::Platform,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        release: bool,
    },
    /// Assemble a relocatable player with its checked levels.
    Bundle {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        release: bool,
    },
    /// Inspect scene dependencies, index assets or relink an existing source.
    Assets {
        #[command(flatten)]
        project: Project,
        #[command(flatten)]
        options: content::Options,
    },
    /// Add a new level from an existing authored scene.
    Scene {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        name: String,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        entry: bool,
    },
    /// Use Cargo's own registry search.
    Search {
        query: String,
        #[arg(long,default_value_t=12,value_parser=clap::value_parser!(u8).range(1..=50))]
        limit: u8,
    },
    /// Add a dependency. Only the project's Rust code can enable its systems.
    Add {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        dependency: String,
    },
    Remove {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        dependency: String,
    },
    Update {
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        dependency: String,
    },
}

impl Project {
    fn trusted(&self) -> io::Result<()> {
        if !self.trust {
            return Err(invalid(
                "This operation executes native code. Review Cargo.toml first, then pass --trust for a project you trust",
            ));
        }
        Ok(())
    }
    fn manifest(&self) -> io::Result<PathBuf> {
        manifest(&self.path)
    }
    fn open(
        &self,
        watch: bool,
        level: Option<&str>,
        recover: bool,
        transport: connected::Transport,
    ) -> io::Result<()> {
        let build = self.resolve()?;
        let ui = build.cook_ui()?;
        let exe = build.compile_prepared(true, false, None, ui.as_ref())?;
        let watcher = if watch {
            Some(Watch::start(self.clone(), &build, &exe)?)
        } else {
            None
        };
        let launch = connected::Launch {
            surface: connected::Surface::Scene,
            check: None,
            watch,
            record: None,
        };
        connected::run_cargo(
            &build.content,
            level,
            &exe,
            transport,
            launch,
            watcher,
            recover,
        )
    }
    fn check(&self, ticks: u32, reload: bool) -> io::Result<()> {
        let build = self.resolve()?;
        let ui = build.cook_ui()?;
        let exe = build.compile_prepared(true, false, None, ui.as_ref())?;
        let inventory = content::inventory(&build.content)?;
        let mut checked = Vec::new();
        for name in studio::ProjectDocument::levels(&build.content)? {
            let doc = studio::ProjectDocument::load(&build.content, Some(&name))?;
            connected::check_release(&doc, &exe, ticks)?;
            let info = connected::cargo_probe(&doc, &exe, ticks, reload)?;
            checked.push(
                serde_json::json!({"scene":name,"ticks":ticks,"registry":info,"handoff":reload}),
            );
        }
        println!(
            "{}",
            serde_json::json!({"package":build.package,"binary":build.bin,"levels":checked,"content":inventory})
        );
        Ok(())
    }
    fn change(&self, action: &str, dependency: &str) -> io::Result<()> {
        self.trusted()?;
        if self.locked {
            return Err(invalid("Cannot change dependencies with --locked"));
        }
        let package = dependency.split('@').next().unwrap_or_default();
        if !valid_name(package)
            || dependency.len() > 140
            || !dependency
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"@-_.+".contains(&c))
        {
            return Err(invalid("Expected a crate name or crate@version"));
        }
        self.modify(action, dependency)
    }
}
fn manifest(path: &Path) -> io::Result<PathBuf> {
    let path = if path.is_dir() {
        path.join("Cargo.toml")
    } else {
        path.to_path_buf()
    };
    if path.file_name().is_none_or(|p| p != "Cargo.toml") || !path.symlink_metadata()?.is_file() {
        return Err(invalid("Choose a regular Cargo.toml"));
    }
    path.canonicalize()
}
fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn inspect(path: &Path) -> io::Result<toml::Value> {
    let raw = xrack_game::project::read_file(&manifest(path)?, 1024 * 1024)?;
    toml::from_str(std::str::from_utf8(&raw).map_err(io::Error::other)?).map_err(io::Error::other)
}
fn create(path: &Path, name: &str, source: Option<&Path>) -> io::Result<()> {
    if path.try_exists()? || !valid_name(name) || name == "orbit-motion" {
        return Err(invalid(
            "Choose a new folder and a unique portable game name",
        ));
    }
    let parent = path
        .parent()
        .filter(|s| !s.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::tempdir_in(parent)?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    for (file, body) in [
        (
            "Cargo.toml",
            include_str!("../../../../templates/cargo-game/Cargo.toml.in"),
        ),
        (
            "build.rs",
            include_str!("../../../../templates/cargo-game/build.rs.in"),
        ),
        (
            "src/lib.rs",
            include_str!("../../../../templates/cargo-game/lib.rs.in"),
        ),
        (
            "src/main.rs",
            include_str!("../../../../templates/cargo-game/main.rs.in"),
        ),
        (
            "src/studio.rs",
            include_str!("../../../../templates/cargo-game/main.rs.in"),
        ),
        (
            "ui/orbit.xr",
            include_str!("../../../../templates/cargo-game/orbit.xr"),
        ),
        (
            "plugins/orbit/Cargo.toml",
            include_str!("../../../../templates/cargo-game/plugin.toml.in"),
        ),
        (
            "plugins/orbit/src/lib.rs",
            include_str!("../../../../templates/cargo-game/plugin.rs.in"),
        ),
        (
            "plugins/orbit/catalog.toml",
            include_str!("../../../../templates/cargo-game/catalog.toml"),
        ),
        (
            "plugins/orbit/en-US.ftl",
            include_str!("../../../../templates/cargo-game/en-US.ftl"),
        ),
        (
            "plugins/orbit/zh-CN.ftl",
            include_str!("../../../../templates/cargo-game/zh-CN.ftl"),
        ),
        (
            "plugins/orbit/panel.xr",
            include_str!("../../../../templates/cargo-game/panel.xr"),
        ),
    ] {
        let mut text = body
            .replace("@NAME@", name)
            .replace("@VERSION@", env!("CARGO_PKG_VERSION"));
        if file == "Cargo.toml"
            && let Some(source) = source
        {
            text.push_str("\n[patch.crates-io]\n");
            for dep in [
                "xrack",
                "xrack-build",
                "xrack-game",
                "xrack-ecs",
                "xrack-macros",
                "xrack-syntax",
                "xrack-runtime",
                "xrack-core",
                "xrack-layout",
                "xrack-assets",
                "xrack-painter",
                "xrack-pdf",
                "xrack-platform-winit",
                "xrack-renderer-wgpu",
                "xrack-scene-import",
            ] {
                let folder = source.join("crates").join(dep).canonicalize()?;
                if !folder.join("Cargo.toml").is_file() {
                    return Err(invalid(format!("Missing source for {dep}")));
                }
                text.push_str(&format!(
                    "{dep} = {{ path = {} }}\n",
                    toml::Value::String(folder.to_string_lossy().into_owned())
                ));
            }
        }
        let destination = root.join(file);
        if let Some(dir) = destination.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(destination, text)?;
    }
    let mut map = WorldMap::new([80, 45], [16, 16])?;
    let key = map.place("actor", [640, 360])?;
    map.set_label(key, "Orbit")?;
    map.set_components(
        key,
        [(
            "Orbit".into(),
            [("angle".into(), "0".into()), ("speed".into(), "5".into())].into(),
        )]
        .into(),
    )?;
    let world = root.join("world");
    fs::create_dir(&world)?;
    xrack_game::project::Manifest {
        version: 1,
        game: name.into(),
        entry: "main".into(),
        levels: vec!["main".into(), "reverse".into()],
        requires: vec![],
        scene_schema: None,
        workspace: None,
    }
    .write(&world)?;
    fs::write(world.join("main.tmj"), map.to_tiled()?)?;
    fs::write(
        world.join("reverse.tmj"),
        WorldMap::new([80, 45], [16, 16])?.to_tiled()?,
    )?;
    fs::create_dir(world.join("assets"))?;
    fs::write(
        world.join("assets.json"),
        xrack_assets::AssetDatabase::default().manifest()?,
    )?;
    fs::rename(root, path)
}
impl Build {
    fn plugins(&self) -> io::Result<serde_json::Value> {
        let ui = self.cook_ui()?;
        let exe = self.compile_prepared(true, false, None, ui.as_ref())?;
        let doc = studio::ProjectDocument::load(&self.content, None)?;
        let info = connected::cargo_probe(&doc, &exe, 0, false)?;
        let rows=self.extensions.iter().filter(|e|e.id.is_some()).map(|e|{
            let active=info.modules.iter().find(|m|Some(&m.id)==e.id.as_ref());
            serde_json::json!({"package":e,"active":active.is_some(),"module_version":active.map(|m|m.version)})
        }).collect::<Vec<_>>();
        Ok(serde_json::json!({"dependencies":rows,"registry":info}))
    }
    fn bundle(&self, output: &Path, release: bool) -> io::Result<()> {
        if output.try_exists()? {
            return Err(invalid("Choose a new export directory"));
        }
        let temp = tempfile::tempdir()?;
        let ui = self.cook_ui()?;
        let validator = self.compile_prepared(true, release, None, ui.as_ref())?;
        let frozen = watch::freeze(&validator)?;
        let verify = |doc: &studio::ProjectDocument| connected::validate_game(doc, &frozen.path);
        let bundle = temp.path().join("content");
        studio::cook_game(&self.content, "desktop", None, &bundle, verify)?;
        let player = self.compile_prepared(false, release, None, ui.as_ref())?;
        studio::install_game(&bundle, None, output, Some(&player), verify)?;
        Ok(())
    }
}
impl Action {
    pub(super) fn execute(&self) -> io::Result<()> {
        match self {
            Self::Hub(hub) => hub.run()?,
            Self::New { path, name, source } => create(path, name, source.as_deref())?,
            Self::Assets { project, options } => options.execute(&project.resolve()?.content)?,
            Self::Scene {
                project,
                name,
                from,
                entry,
            } => content::create_level(&project.resolve()?.content, name, from.as_deref(), *entry)?,
            Self::Inspect { path } => {
                println!("{}", serde_json::to_string_pretty(&inspect(path)?)?)
            }
            Self::Manage {
                project,
                locale,
                snapshot,
            } => desk::open(project.clone(), locale.as_deref(), snapshot.as_deref())?,
            Self::Open {
                project,
                watch,
                transport,
                recover,
                level,
            } => project.open(*watch, level.as_deref(), *recover, *transport)?,
            Self::Check {
                project,
                ticks,
                reload,
            } => project.check(*ticks, *reload)?,
            Self::Lab { project, lab } => {
                let build = project.resolve()?;
                let exe = lab
                    .needs_local()
                    .then(|| {
                        lab.local_player
                            .clone()
                            .map_or_else(|| build.compile(true, false, None), Ok)
                    })
                    .transpose()?;
                lab.run(&build.content, exe.as_deref())?;
            }
            Self::Plugins { project } => println!(
                "{}",
                serde_json::to_string_pretty(&project.resolve()?.plugins()?)?
            ),
            Self::Build {
                project,
                release,
                target,
            } => println!(
                "{}",
                project
                    .resolve()?
                    .compile(false, *release, target.as_deref())?
                    .display()
            ),
            Self::Export {
                project,
                platform,
                output,
                release,
            } => project.resolve()?.export(*platform, output, *release)?,
            Self::Bundle {
                project,
                output,
                release,
            } => project.resolve()?.bundle(output, *release)?,
            Self::Search { query, limit } => println!("{}", search(query, *limit)?),
            Self::Add {
                project,
                dependency,
            } => project.change("add", dependency)?,
            Self::Remove {
                project,
                dependency,
            } => project.change("remove", dependency)?,
            Self::Update {
                project,
                dependency,
            } => project.change("update", dependency)?,
        }
        Ok(())
    }
}
fn search(query: &str, limit: u8) -> io::Result<String> {
    if query.trim().is_empty() || query.len() > 128 || query.starts_with('-') {
        return Err(invalid("Choose a registry search term"));
    }
    let dir = tempfile::tempdir()?;
    let bytes = run(cargo(dir.path()).args(["search", query, "--limit", &limit.to_string()]))?;
    String::from_utf8(bytes).map_err(io::Error::other)
}

pub(super) fn open_path(
    path: &Path,
    trust: bool,
    check: Option<u32>,
    transport: connected::Transport,
) -> io::Result<()> {
    let project = Project {
        path: path.to_owned(),
        package: None,
        bin: None,
        trust,
        locked: false,
        offline: false,
    };
    if !trust && check.is_none() {
        return hub::Hub::review(path);
    }
    if let Some(steps) = check {
        let build = project.resolve()?;
        let ui = build.cook_ui()?;
        let exe = build.compile_prepared(true, false, None, ui.as_ref())?;
        connected::run_cargo(
            &build.content,
            None,
            &exe,
            transport,
            connected::Launch {
                surface: connected::Surface::Scene,
                check: Some(steps),
                watch: false,
                record: None,
            },
            None,
            false,
        )
    } else {
        project.open(true, None, false, transport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_and_generation_do_not_execute_the_game() -> io::Result<()> {
        let parent = tempfile::tempdir()?;
        let path = parent.path().join("outside repo");
        create(&path, "orbit", None)?;
        assert!(create(&path, "other", None).is_err());
        let manifest = inspect(&path)?;
        assert_eq!(manifest["package"]["name"].as_str(), Some("orbit"));
        assert!(manifest.get("patch").is_none());
        assert!(manifest["dependencies"].get("xrack-game-editor").is_none());
        assert!(path.join("plugins/orbit/panel.xr").is_file());
        assert_eq!(
            studio::ProjectDocument::levels(&path.join("world"))?,
            vec!["main", "reverse"]
        );
        let mut project = Project {
            path: path.clone(),
            offline: true,
            locked: false,
            trust: false,
            bin: None,
            package: None,
        };
        assert!(
            project
                .resolve()
                .unwrap_err()
                .to_string()
                .contains("--trust")
        );
        assert!(project.change("add", "foo").is_err());
        project.trust = true;
        project.locked = true;
        assert!(project.change("remove", "foo").is_err());
        project.locked = false;
        assert!(project.change("add", "--path").is_err());
        assert!(!path.join("target").exists());
        assert!(!path.join("Cargo.lock").exists());
        Ok(())
    }
}
