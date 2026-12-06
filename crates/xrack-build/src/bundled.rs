use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(
        target_os = "windows",
        any(target_arch = "aarch64", target_arch = "x86_64"),
        target_env = "msvc"
    ),
))]
use host::COMPILER_TAIL;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use xrackc_bin_aarch64_apple_darwin as host;
#[cfg(all(target_os = "windows", target_arch = "aarch64", target_env = "msvc"))]
use xrackc_bin_aarch64_pc_windows_msvc as host;
#[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "gnu"))]
use xrackc_bin_aarch64_unknown_linux_gnu as host;
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
use xrackc_bin_x86_64_pc_windows_msvc as host;
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
use xrackc_bin_x86_64_unknown_linux_gnu as host;
#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(
        target_os = "windows",
        any(target_arch = "aarch64", target_arch = "x86_64"),
        target_env = "msvc"
    ),
)))]
const COMPILER_TAIL: &[u8] = &[];
#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(
        target_os = "linux",
        any(target_arch = "aarch64", target_arch = "x86_64"),
        target_env = "gnu"
    ),
    all(
        target_os = "windows",
        any(target_arch = "aarch64", target_arch = "x86_64"),
        target_env = "msvc"
    ),
)))]
mod host {
    pub const COMPILER: &[u8] = &[];
    pub const UI_MODULES: &[(&str, &[u8])] = &[];
}

pub fn materialize(out: &Path) -> io::Result<PathBuf> {
    if host::COMPILER.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no bundled xrackc for this host or source checkout; set XRACKC to an executable",
        ));
    }
    // Follow the installed SDK layout so source imports also work when
    // the live interpreter invokes this compiler outside the build script.
    let sdk = out.join("xrack-sdk");
    let ui = sdk.join("share/xrack/ui");
    for &(name, bytes) in host::UI_MODULES {
        let path = ui.join(name);
        match fs::read(&path) {
            Ok(existing) if existing == bytes => continue,
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
    }

    let bin = sdk.join("bin");
    fs::create_dir_all(&bin)?;
    let path = bin.join(format!("xrackc{}", env::consts::EXE_SUFFIX));
    let temporary = bin.join("xrackc-extract.tmp");
    {
        let mut file = fs::File::create(&temporary)?;
        let compressed = host::COMPILER.chain(COMPILER_TAIL);
        if host::COMPILER.starts_with(b"\xfd7zXZ\0") {
            io::copy(&mut lzma_rust2::XzReader::new(compressed, false), &mut file)?;
        } else {
            io::copy(&mut flate2::read::GzDecoder::new(compressed), &mut file)?;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&temporary, &path)?;
    Ok(path)
}
