//! Re-run a live test in a private source tree. Never edit runfiles.
use std::{fs, path::PathBuf, process::Command};

// Exercise a real geometry change without pinning the HUD's design coordinates.
pub fn shift_keep_key(source: &str, shift: u32) -> Result<String, Box<dyn std::error::Error>> {
    let start = "key-base := CouncilKey { x: ";
    let (prefix, tail) = source
        .split_once(start)
        .ok_or("missing key-base position")?;
    let (value, suffix) = tail
        .split_once("px;")
        .ok_or("expected a pixel position for key-base")?;
    let x = value
        .parse::<u32>()?
        .checked_sub(shift)
        .ok_or("key-base shift exceeds its x position")?;
    Ok(format!("{prefix}{start}{x}px;{suffix}"))
}

pub fn start() -> Result<bool, Box<dyn std::error::Error>> {
    const CHILD: &str = "IRONWOOD_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let root = PathBuf::from(
            std::env::var_os("TEST_TMPDIR").unwrap_or_else(|| std::env::temp_dir().into()),
        )
        .join(format!("ironwood-live-{}", std::process::id()));
        for directory in ["assets", "effects"] {
            let dest = root.join(directory);
            fs::create_dir_all(&dest)?;
            for file in fs::read_dir(PathBuf::from("examples/ironwood/bundle").join(directory))? {
                let file = file?;
                if file.path().is_file() {
                    // The source tree must stay writable when a test edits a staged file.
                    fs::write(dest.join(file.file_name()), fs::read(file.path())?)?;
                }
            }
        }
        fs::create_dir(root.join("i18n"))?;
        for name in ["catalog.toml", "en-US.ftl", "zh-CN.ftl"] {
            fs::copy(
                PathBuf::from("examples/ironwood/bundle/i18n").join(name),
                root.join("i18n").join(name),
            )?;
        }
        let path = root.join("ironwood.xr");
        fs::write(&path, fs::read("examples/ironwood/bundle/ironwood.xr")?)?;
        let status = Command::new(std::env::current_exe()?)
            .env(CHILD, "1")
            .env("XRACK_LIVE_FILE", path)
            .env_remove("XRACK_LIVE_PROJECT")
            .arg("--nocapture")
            .status()?;
        assert!(status.success());
        return Ok(false);
    }
    Ok(true)
}
