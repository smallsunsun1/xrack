//! Only an explicit launcher decision may construct a Cargo job. Do not
//! infer executables, profiles, or compiler flags from a downloaded manifest.
use super::{Project, invalid};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
    workspace_root: PathBuf,
    resolve: Option<Graph>,
}
#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    manifest_path: PathBuf,
    source: Option<String>,
    description: Option<String>,
    license: Option<String>,
    metadata: Value,
    targets: Vec<Target>,
    dependencies: Vec<Declared>,
    features: BTreeMap<String, Vec<String>>,
}
#[derive(Deserialize)]
struct Declared {
    name: String,
    rename: Option<String>,
    kind: Option<String>,
}
impl Package {
    // Cargo uses Rust identifiers for resolve.nodes[].deps[].name. Editing
    // Cargo.toml requires the exact key, including dashes and package aliases.
    fn dependency_key(&self, name: &str, import: &str) -> io::Result<String> {
        let keys = self
            .dependencies
            .iter()
            .filter(|d| d.kind.is_none() && d.name == name)
            .map(|d| d.rename.as_ref().unwrap_or(&d.name).as_str())
            .collect::<BTreeSet<_>>();
        let key = if keys.len() == 1 {
            keys.first().copied()
        } else {
            keys.into_iter().find(|s| s.replace('-', "_") == import)
        };
        key.map(String::from)
            .ok_or_else(|| invalid(format!("Ambiguous dependency key for {name}")))
    }
}
#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}
#[derive(Deserialize)]
struct Graph {
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}
#[derive(Deserialize)]
struct Dependency {
    pkg: String,
    name: String,
    dep_kinds: Vec<Value>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Extension {
    pub name: String,
    pub alias: String,
    pub version: String,
    pub id: Option<String>,
    pub description: String,
    pub license: String,
    pub panel: Option<PathBuf>,
    pub assets: Vec<PathBuf>,
    pub api: Option<u64>,
}
#[derive(Clone, Debug)]
pub(crate) struct Build {
    pub manifest: PathBuf,
    pub content: PathBuf,
    pub bin: String,
    pub package: String,
    pub workspace: PathBuf,
    pub(super) extensions: Vec<Extension>,
    pub(super) sources: Vec<PathBuf>,
    pub(super) offline: bool,
    pub(super) locked: bool,
}
pub fn run(cmd: &mut Command) -> io::Result<Vec<u8>> {
    let result = cmd.output().map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Cannot run {}: {e}", cmd.get_program().to_string_lossy()),
        )
    })?;
    if !result.status.success() {
        let message = String::from_utf8_lossy(&result.stderr);
        let diagnostics = result
            .stdout
            .split(|&b| b == b'\n')
            .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
            .filter_map(|v| Some(v["message"]["rendered"].as_str()?.to_owned()))
            .take(8)
            .collect::<String>();
        let hint = if diagnostics.contains("incompatible code generation")
            || message.contains("incompatible code generation")
        {
            "Use XRACKC to select the compiler matching the runtime. "
        } else {
            ""
        };
        return Err(invalid(format!(
            "{hint}{diagnostics}{}",
            message
                .chars()
                .rev()
                .take(4096)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        )));
    }
    Ok(result.stdout)
}
pub(super) fn cargo(cwd: &Path) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(cwd).env("CARGO_TERM_COLOR", "never");
    if std::env::var_os("XRACKC").is_none()
        && let Ok(exe) = std::env::current_exe()
    {
        let compiler = exe.with_file_name(format!("xrackc{}", std::env::consts::EXE_SUFFIX));
        if compiler.is_file() {
            cmd.env("XRACKC", compiler);
        }
    }
    cmd
}
fn kind(t: &Target, name: &str) -> bool {
    t.kind.iter().any(|s| s == name)
}
fn project_path(root: &Path, text: &str) -> io::Result<PathBuf> {
    let path = root.join(text).canonicalize()?;
    if !path.starts_with(root) {
        return Err(invalid("Project path escapes its package"));
    }
    Ok(path)
}

impl Project {
    // Keep dependency repair available when the current graph is broken.
    fn choose(&self) -> io::Result<(Package, PathBuf)> {
        self.trusted()?;
        let file = self.manifest()?;
        let cwd = file
            .parent()
            .ok_or_else(|| invalid("Missing package folder"))?;
        let mut cmd = cargo(cwd);
        cmd.args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(&file);
        if self.offline {
            cmd.arg("--offline");
        }
        if self.locked {
            cmd.arg("--locked");
        }
        let root: Metadata = serde_json::from_slice(&run(&mut cmd)?)?;
        let is_member = root.packages.iter().any(|p| p.manifest_path == file);
        let mut members = root.packages.into_iter().filter(|p| {
            root.workspace_members.contains(&p.id)
                && self
                    .package
                    .as_ref()
                    .map_or(p.manifest_path == file || !is_member, |name| {
                        name == &p.name
                    })
                && p.targets.iter().any(|t| kind(t, "bin"))
        });
        let pkg = members
            .next()
            .filter(|_| members.next().is_none())
            .ok_or_else(|| invalid("Select a unique binary package with --package"))?;
        Ok((pkg, root.workspace_root))
    }
    pub(super) fn modify(&self, action: &str, dependency: &str) -> io::Result<()> {
        let (pkg, workspace) = self.choose()?;
        let mut cmd = cargo(&workspace);
        cmd.arg(action)
            .arg("--manifest-path")
            .arg(pkg.manifest_path);
        if self.offline {
            cmd.arg("--offline");
        }
        if action == "update" {
            cmd.args(["--package", dependency]);
        } else {
            cmd.args(["--package", &pkg.name, dependency]);
        }
        run(&mut cmd)?;
        Ok(())
    }
    pub(crate) fn resolve(&self) -> io::Result<Build> {
        self.trusted()?;
        let file = self.manifest()?;
        let cwd = file
            .parent()
            .ok_or_else(|| invalid("Missing package folder"))?;
        let version = run(Command::new("rustc").current_dir(cwd).arg("-vV"))?;
        let host = std::str::from_utf8(&version)
            .ok()
            .and_then(|v| v.lines().find_map(|l| l.strip_prefix("host: ")))
            .ok_or_else(|| invalid("Cannot determine the Cargo host triple"))?;
        let (pkg, workspace) = self.choose()?;
        let bins: Vec<_> = pkg
            .targets
            .iter()
            .filter(|t| kind(t, "bin") && self.bin.as_ref().is_none_or(|name| name == &t.name))
            .collect();
        let [bin] = bins.as_slice() else {
            return Err(invalid("Select a unique binary with --bin"));
        };
        if !pkg.features.contains_key("studio") {
            return Err(invalid("Declare a studio feature enabling xrack/studio"));
        }
        let folder = pkg
            .manifest_path
            .parent()
            .ok_or_else(|| invalid("Missing manifest directory"))?;
        let content = project_path(
            folder,
            pkg.metadata["xrack"]["content"].as_str().unwrap_or("world"),
        )?;
        xrack_game_editor::ProjectDocument::levels(&content)?;
        let mut cmd = cargo(&workspace);
        cmd.args(["metadata", "--format-version", "1", "--manifest-path"])
            .arg(&pkg.manifest_path)
            .args(["--features", "studio", "--filter-platform", host]);
        if self.offline {
            cmd.arg("--offline");
        }
        if self.locked {
            cmd.arg("--locked");
        }
        let resolved: Metadata = serde_json::from_slice(&run(&mut cmd)?)?;
        let graph = resolved
            .resolve
            .ok_or_else(|| invalid("Cargo did not resolve dependencies"))?;
        let (extensions, sources) = graph.inspect(&resolved.packages, &pkg.id)?;
        Ok(Build {
            manifest: pkg.manifest_path.clone(),
            content,
            bin: bin.name.clone(),
            package: pkg.name.clone(),
            workspace,
            extensions,
            sources,
            offline: self.offline,
            locked: self.locked,
        })
    }
}

impl Graph {
    fn inspect(
        &self,
        packages: &[Package],
        id: &str,
    ) -> io::Result<(Vec<Extension>, Vec<PathBuf>)> {
        let nodes: BTreeMap<_, _> = self
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect();
        let indexed: BTreeMap<_, _> = packages.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut seen = BTreeSet::new();
        let mut core = BTreeMap::new();
        let mut ids = BTreeSet::new();
        let mut pending = vec![(id, String::new(), false)];
        let mut extensions = Vec::new();
        let mut sources = BTreeSet::new();
        while let Some((key, alias, direct)) = pending.pop() {
            let pkg = indexed
                .get(key)
                .ok_or_else(|| invalid("Missing resolved Cargo package"))?;
            let base = pkg
                .manifest_path
                .parent()
                .ok_or_else(|| invalid("Missing crate root"))?;
            if direct {
                let info = &pkg.metadata["xrack"];
                let (id_value, api, panel) = if let Some(module) = info.get("module") {
                    let module = module
                        .as_str()
                        .filter(|s| {
                            !s.is_empty()
                                && s.len() <= 96
                                && s.bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                        })
                        .ok_or_else(|| invalid("Invalid plugin module ID"))?;
                    if !ids.insert(module) {
                        return Err(invalid(format!("Duplicate module declaration {module}")));
                    }
                    let panel = info
                        .get("panel")
                        .map(|v| {
                            project_path(
                                base,
                                v.as_str().ok_or_else(|| invalid("Invalid plugin panel"))?,
                            )
                        })
                        .transpose()?;
                    let api = info
                        .get("api")
                        .map_or(Some(1), Value::as_u64)
                        .ok_or_else(|| invalid("Expected an integer plugin API"))?;
                    if api != 1 {
                        return Err(invalid(format!(
                            "{} requires unsupported Studio panel API {api}",
                            pkg.name
                        )));
                    }
                    (Some(module.to_owned()), Some(api), panel)
                } else {
                    (None, None, None)
                };
                let mut assets = Vec::new();
                if panel.is_some()
                    && let Some(list) = info.get("panel-assets")
                {
                    let files = list
                        .as_array()
                        .filter(|v| v.len() <= 64)
                        .ok_or_else(|| invalid("Expected at most 64 panel asset paths"))?;
                    for file in files {
                        let asset = project_path(
                            base,
                            file.as_str()
                                .ok_or_else(|| invalid("Invalid panel asset path"))?,
                        )?;
                        if !asset.is_file() || asset.metadata()?.len() > 4 * 1024 * 1024 {
                            return Err(invalid("Invalid panel asset or asset larger than 4 MiB"));
                        }
                        assets.push(asset);
                    }
                }
                let alias = indexed
                    .get(id)
                    .ok_or_else(|| invalid("Missing root package"))?
                    .dependency_key(&pkg.name, &alias)?;
                extensions.push(Extension {
                    name: pkg.name.clone(),
                    alias,
                    id: id_value,
                    version: pkg.version.clone(),
                    description: pkg.description.clone().unwrap_or_default(),
                    license: pkg.license.clone().unwrap_or_default(),
                    panel,
                    assets,
                    api,
                });
            }
            if !seen.insert(key) {
                continue;
            }
            if matches!(
                pkg.name.as_str(),
                "xrack-game" | "xrack-ecs" | "xrack-runtime"
            ) && let Some(other) = core.insert(&pkg.name, key)
            {
                return Err(invalid(format!(
                    "Incompatible XRack identities in the game graph: {other} and {key}. Use cargo tree -d and align dependency versions and sources."
                )));
            }
            if pkg.source.is_none() {
                sources.insert(base.to_path_buf());
            }
            let node = nodes
                .get(key)
                .ok_or_else(|| invalid("Missing node in Cargo graph"))?;
            for dep in &node.deps {
                if dep.dep_kinds.iter().any(|k| k["kind"].is_null()) {
                    pending.push((&dep.pkg, dep.name.clone(), key == id));
                }
            }
        }
        extensions.sort_by_key(|e| (e.id.is_none(), e.alias.clone()));
        Ok((extensions, sources.into_iter().collect()))
    }
}

impl Build {
    pub(crate) fn command(&self, verb: &str) -> Command {
        let mut cmd = cargo(&self.workspace);
        cmd.arg(verb).arg("--manifest-path").arg(&self.manifest);
        if self.offline {
            cmd.arg("--offline");
        }
        if self.locked {
            cmd.arg("--locked");
        }
        cmd
    }
    pub(crate) fn compile(
        &self,
        studio: bool,
        release: bool,
        target: Option<&str>,
    ) -> io::Result<PathBuf> {
        let mut cmd = self.command("build");
        cmd.args([
            "--package",
            &self.package,
            "--bin",
            &self.bin,
            "--message-format=json-render-diagnostics",
        ]);
        if studio {
            cmd.args(["--features", "studio"]);
        }
        if release {
            cmd.arg("--release");
        }
        if let Some(triple) = target {
            cmd.args(["--target", triple]);
        }
        let output = run(&mut cmd)?;
        artifact(&output, &self.bin, &self.manifest)
    }
}
fn artifact(output: &[u8], bin: &str, manifest: &Path) -> io::Result<PathBuf> {
    let mut matches = output
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|v| {
            v["reason"] == "compiler-artifact"
                && v["target"]["name"] == bin
                && v["target"]["kind"]
                    .as_array()
                    .is_some_and(|k| k.iter().any(|s| s == "bin"))
                && v["manifest_path"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) == manifest)
        })
        .filter_map(|v| v["executable"].as_str().map(PathBuf::from));
    let path = matches
        .next()
        .ok_or_else(|| invalid("Cargo did not emit the selected game binary"))?;
    if matches.next().is_some() || !fs::metadata(&path)?.is_file() {
        return Err(invalid("Ambiguous or missing game binary"));
    }
    path.canonicalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(root: &Path, id: &str, name: &str) -> Package {
        serde_json::from_value(json!({
            "id":id,"name":name,"version":"1.0.0","metadata":{},
            "manifest_path":root.join("Cargo.toml"), "features":{}, "targets":[], "dependencies":[]
        }))
        .unwrap()
    }
    fn dependency(id: &str, import: &str) -> Dependency {
        Dependency {
            pkg: id.into(),
            name: import.into(),
            dep_kinds: vec![json!({"kind":null})],
        }
    }
    #[test]
    fn graph_preserves_aliases_and_rejects_conflicts() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join("panel.xr"), "panel")?;
        let mut project = package(&root, "project", "game");
        let mut plugin = package(&root, "plugin", "game-tools");
        project.dependencies.push(Declared {
            name: plugin.name.clone(),
            rename: Some("my-tools".into()),
            kind: None,
        });
        project.dependencies.push(Declared {
            name: "core-lib".into(),
            rename: None,
            kind: None,
        });
        plugin.metadata = json!({"xrack":{"module":"test.tool","panel":"panel.xr"}});
        let graph = Graph {
            nodes: vec![
                Node {
                    id: "project".into(),
                    deps: vec![
                        dependency("plugin", "my_tools"),
                        dependency("core", "core_lib"),
                    ],
                },
                Node {
                    id: "plugin".into(),
                    deps: vec![dependency("core", "core_lib")],
                },
                Node {
                    id: "core".into(),
                    deps: vec![],
                },
            ],
        };
        let mut pkgs = vec![project, plugin, package(&root, "core", "core-lib")];
        let (rows, _) = graph.inspect(&pkgs, "project")?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].alias, "my-tools");
        assert_eq!(rows[1].alias, "core-lib");
        assert_eq!(
            rows[0].panel.as_deref(),
            Some(root.join("panel.xr").as_path())
        );
        pkgs[2].metadata = json!({"xrack":{"module":"test.tool"}});
        assert!(graph.inspect(&pkgs, "project").is_err());
        pkgs[2].metadata = json!({"xrack":{"module":"other","api":2}});
        assert!(graph.inspect(&pkgs, "project").is_err());
        assert!(project_path(&root, "..").is_err());
        Ok(())
    }
    #[test]
    fn cargo_binary_selection_requires_exact_target_and_manifest() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("actual-game");
        fs::write(&app, "file")?;
        let file = dir.path().join("Cargo.toml");
        let row = json!({"reason":"compiler-artifact","manifest_path":file,"executable":app,"target":{"kind":["bin"],"name":"game"}});
        let output = format!("{}\n{}", json!({"reason":"build-finished"}), row);
        assert_eq!(
            artifact(output.as_bytes(), "game", &file)?,
            app.canonicalize()?
        );
        assert!(artifact(output.as_bytes(), "game", &app).is_err());
        assert!(artifact(output.as_bytes(), "host", &file).is_err());
        assert!(artifact(format!("{row}\n{row}").as_bytes(), "game", &file).is_err());
        Ok(())
    }
}
