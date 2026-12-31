//! Build one trusted AOT player per desktop target. A content workstation
//! can assemble any of these kits without executing a foreign binary.
use super::{Editor, GameProfile, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};
use xrack_assets::{AssetDatabase, cook::CookIndex};
use xrack_game::scenes::ModuleRequirement;

const PROFILE: &str = "xrack-desktop-kit-v1";
const META: &str = "player-kit.json";
const CONTENT: &str = "content.xrgame";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerKit {
    pub schema: u32,
    pub engine: String,
    pub platform: String,
    pub architecture: String,
    pub fixed_modules: Vec<ModuleRequirement>,
    pub optional_modules: BTreeMap<String, u32>,
    pub libraries: Vec<String>,
}
impl PlayerKit {
    /// Describe the local distribution without touching the file system.
    pub fn host(profile: &GameProfile, libraries: &[PathBuf]) -> io::Result<Self> {
        let kit = Self {
            schema: 1,
            engine: env!("CARGO_PKG_VERSION").into(),
            platform: std::env::consts::OS.into(),
            architecture: std::env::consts::ARCH.into(),
            fixed_modules: profile.modules().to_vec(),
            optional_modules: profile.optional_modules(),
            libraries: libraries
                .iter()
                .map(|path| {
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .map(str::to_owned)
                        .ok_or_else(|| invalid("Invalid library name"))
                })
                .collect::<io::Result<_>>()?,
        };
        kit.files()?;
        Ok(kit)
    }

    fn executable(&self) -> io::Result<&'static str> {
        match self.platform.as_str() {
            "macos" | "linux" => Ok("xrack-player"),
            "windows" => Ok("xrack-player.exe"),
            _ => Err(invalid("Unsupported desktop platform")),
        }
    }
    fn files(&self) -> io::Result<BTreeSet<PathBuf>> {
        let mut expected = BTreeSet::from([PathBuf::from(META), PathBuf::from(self.executable()?)]);
        let mut keys = expected
            .iter()
            .map(|p| p.to_string_lossy().to_lowercase())
            .collect::<BTreeSet<_>>();
        if self.libraries.len() > 254 {
            return Err(invalid("Too many player libraries"));
        }
        for name in &self.libraries {
            if name.is_empty()
                || name.len() > 255
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
                || name.starts_with('.')
                || name.ends_with('.')
                || reserved_path(name)
                || name.eq_ignore_ascii_case(CONTENT)
                || !keys.insert(name.to_lowercase())
            {
                return Err(invalid("Invalid or conflicting player library name"));
            }
            expected.insert(name.into());
        }
        Ok(expected)
    }
    /// Validate a target before an offline content build. The actual file
    /// inventory and contents are verified again during assembly.
    pub fn check(
        &self,
        platform: &str,
        arch: &str,
        modules: &[ModuleRequirement],
    ) -> io::Result<()> {
        self.files()?;
        if self.schema != 1
            || self.engine != env!("CARGO_PKG_VERSION")
            || self.platform != platform
            || self.architecture != arch
            || arch.is_empty()
            || arch.len() > 64
            || !arch
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(invalid(
                "Player kit release or platform does not match the requested target",
            ));
        }
        if !modules.is_empty()
            && modules != self.fixed_modules
            && (self.optional_modules.is_empty()
                || modules
                    .iter()
                    .any(|m| self.optional_modules.get(&m.id) != Some(&m.version)))
        {
            return Err(invalid(
                "The player kit cannot resolve this scene catalog's native modules",
            ));
        }
        Ok(())
    }
}
fn reserved_path(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "AUX" | "PRN" | "NUL")
        || matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        )
}

#[derive(Serialize)]
pub struct AssemblyReport {
    pub kit: PlayerKit,
    pub checked_on: String,
    pub levels: usize,
    pub ticks_per_level: u32,
    pub target_executed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
}
fn link_or_copy(from: &Path, to: &Path) -> io::Result<()> {
    if !from.is_file() {
        return Err(invalid("Expected a player binary or library"));
    }
    if fs::hard_link(from, to).is_err() {
        let mut dest = fs::File::create_new(to)?;
        io::copy(&mut fs::File::open(from)?, &mut dest)?;
        dest.sync_all()?;
    }
    Ok(())
}
pub fn export_player_kit(
    output: &Path,
    profile: &GameProfile,
    libraries: &[PathBuf],
) -> io::Result<PlayerKit> {
    if cfg!(feature = "studio_live") {
        return Err(invalid(
            "Use the AOT Studio distribution to produce a desktop player",
        ));
    }
    let mut kit = PlayerKit::host(profile, libraries)?;
    let temp = tempfile::tempdir()?;
    let stage = temp.path();
    let host = std::env::current_exe()?;
    kit.libraries
        .extend(crate::player_runtime::stage_support(&host, stage)?);
    let declared = kit.files()?;
    link_or_copy(&host, &stage.join(kit.executable()?))?;
    for (from, name) in libraries.iter().zip(&kit.libraries) {
        link_or_copy(&from.canonicalize()?, &stage.join(name))?;
    }
    fs::write(stage.join(META), serde_json::to_vec_pretty(&kit)?)?;
    let mut db = AssetDatabase::default();
    db.register("player", META.into(), declared)?;
    CookIndex::build(&db, stage, PROFILE)?.publish(stage, None, output)?;
    Ok(kit)
}
/// The caller chooses the kit path. Cook checks file integrity, while the
/// distributor is responsible for trusting the origin and signing the release.
pub fn assemble_player(
    root: &Path,
    kit_path: &Path,
    output: &Path,
    platform: &str,
    arch: &str,
    ticks: u32,
    profile: GameProfile,
) -> io::Result<AssemblyReport> {
    if !(1..=7200).contains(&ticks) || output.symlink_metadata().is_ok() {
        return Err(invalid(
            "Choose a new desktop output and 1 to 7200 verification ticks",
        ));
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let temp = tempfile::tempdir_in(parent)?;
    let stage = temp.path().join("release");
    let index = CookIndex::read(kit_path)?;
    if index.profile() != PROFILE || index.file_count() > 256 {
        return Err(invalid("Expected a desktop player kit"));
    }
    CookIndex::install(kit_path, None, &stage)?;
    index.verify(&stage)?;
    let meta = stage.join(META);
    if meta.metadata()?.len() > 65536 {
        return Err(invalid("Oversized player manifest"));
    }
    let kit: PlayerKit = serde_json::from_slice(&fs::read(meta)?)?;
    let source = Editor::project_levels(root, profile.clone(), false)?;
    kit.check(platform, arch, source.levels.catalog.modules())?;
    if kit.files()? != index.paths().map(Path::to_owned).collect() {
        return Err(invalid("Unexpected file in the desktop kit"));
    }
    let content = stage.join(CONTENT);
    source.write_project(&content, true)?;
    super::check_project_with_profile(&content, ticks, profile)?;
    #[cfg(unix)]
    if platform != "windows" {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            stage.join(kit.executable()?),
            fs::Permissions::from_mode(0o755),
        )?;
    }
    let levels = source.levels.catalog.names().len();
    if output.symlink_metadata().is_ok() {
        return Err(invalid("Output was created during assembly"));
    }
    fs::rename(stage, output)?;
    Ok(AssemblyReport {
        kit,
        checked_on: std::env::consts::OS.into(),
        levels,
        ticks_per_level: ticks,
        target_executed: false,
        bundle_id: None,
    })
}

/// Locate packaged content relative to the running binary. Keep both plain
/// installations and signed macOS bundles independent of the launch directory.
pub fn installed_content_path(executable: &Path) -> PathBuf {
    if let Some(folder) = executable.parent()
        && folder.ends_with("Contents/MacOS")
        && let Some(contents) = folder.parent()
        && contents
            .parent()
            .and_then(Path::extension)
            .is_some_and(|s| s == "app")
    {
        contents.join("Resources").join(CONTENT)
    } else {
        executable.with_file_name(CONTENT)
    }
}

/// Prepare the standard layout for a macOS player before platform signing.
/// The source kit may come from a separate build machine.
pub fn assemble_macos_app(
    root: &Path,
    kit_path: &Path,
    output: &Path,
    bundle_id: &str,
    arch: &str,
    ticks: u32,
    profile: GameProfile,
) -> io::Result<AssemblyReport> {
    let name = output
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty() && !s.starts_with('.') && !s.chars().any(char::is_control))
        .ok_or_else(|| invalid("Choose a name for the Mac application"))?;
    if output.extension().is_none_or(|s| s != "app") || output.symlink_metadata().is_ok() {
        return Err(invalid("Choose a new .app destination"));
    }
    if bundle_id.len() > 255
        || !bundle_id.contains('.')
        || bundle_id.split('.').any(|label| {
            label.is_empty()
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(invalid("Choose a reverse-domain application identifier"));
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let temp = tempfile::tempdir_in(parent)?;
    let bundle = temp.path().join("Player.app");
    let contents = bundle.join("Contents");
    let bin = contents.join("MacOS");
    let resources = contents.join("Resources");
    let mut report = assemble_player(root, kit_path, &bin, "macos", arch, ticks, profile)?;
    fs::create_dir(&resources)?;
    for item in [CONTENT, META] {
        fs::rename(bin.join(item), resources.join(item))?;
    }
    let name = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let version = env!("CARGO_PKG_VERSION");
    fs::write(
        contents.join("Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{name}</string>
<key>CFBundleDisplayName</key><string>{name}</string>
<key>CFBundleIdentifier</key><string>{bundle_id}</string>
<key>CFBundleExecutable</key><string>xrack-player</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
"#
        ),
    )?;
    if output.symlink_metadata().is_ok() {
        return Err(invalid("Output was created during assembly"));
    }
    fs::rename(bundle, output)?;
    report.bundle_id = Some(bundle_id.to_owned());
    Ok(report)
}
