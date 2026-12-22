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
        for name in &self.libraries {
            if name.is_empty()
                || name.len() > 256
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
                || name.starts_with('.')
                || name.eq_ignore_ascii_case(CONTENT)
                || !keys.insert(name.to_lowercase())
            {
                return Err(invalid("Invalid or conflicting player library name"));
            }
            expected.insert(name.into());
        }
        Ok(expected)
    }
    fn check(&self, platform: &str, arch: &str, modules: &[ModuleRequirement]) -> io::Result<()> {
        if self.schema != 1
            || self.engine != env!("CARGO_PKG_VERSION")
            || self.platform != platform
            || self.architecture != arch
            || arch.is_empty()
        {
            return Err(invalid(
                "Player kit release or platform does not match the requested target",
            ));
        }
        if modules != self.fixed_modules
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
#[derive(Serialize)]
pub struct AssemblyReport {
    pub kit: PlayerKit,
    pub checked_on: String,
    pub levels: usize,
    pub ticks_per_level: u32,
    pub target_executed: bool,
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
    let kit = PlayerKit {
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
    let declared = kit.files()?;
    let temp = tempfile::tempdir()?;
    let stage = temp.path();
    link_or_copy(&std::env::current_exe()?, &stage.join(kit.executable()?))?;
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
    })
}

#[cfg(test)]
#[test]
fn desktop_kits_check_platform_modules_and_portable_filenames() -> io::Result<()> {
    let required = ModuleRequirement {
        id: "studio.birds".into(),
        version: 2,
    };
    for os in ["windows", "macos", "linux"] {
        let mut kit = PlayerKit {
            schema: 1,
            engine: env!("CARGO_PKG_VERSION").into(),
            platform: os.into(),
            architecture: "x86_64".into(),
            fixed_modules: vec![],
            optional_modules: BTreeMap::from([(required.id.clone(), 2)]),
            libraries: vec![],
        };
        kit.check(os, "x86_64", std::slice::from_ref(&required))?;
        assert!(kit.check(os, "aarch64", &[]).is_err());
        assert_eq!(kit.executable()?.ends_with(".exe"), os == "windows");
        kit.optional_modules.clear();
        assert!(
            kit.check(os, "x86_64", std::slice::from_ref(&required))
                .is_err()
        );
        kit.libraries = vec!["../data".into()];
        assert!(kit.files().is_err());
        kit.libraries = vec!["View.dll".into(), "view.dll".into()];
        assert!(kit.files().is_err());
    }
    Ok(())
}
