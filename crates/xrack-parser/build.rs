use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=XRACK_ANTLR_DIR");
    let source = env::var_os("XRACK_ANTLR_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("generated"));
    println!("cargo:rerun-if-changed={}", source.display());
    let destination =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory")).join("antlr");
    fs::create_dir_all(&destination)?;
    for name in [
        "lib.rs",
        "xracklexer.rs",
        "xracklistener.rs",
        "xrackparser.rs",
    ] {
        // Bazel outputs can be read-only. Copy the contents only and replace
        // an older Cargo output without inheriting those permissions.
        let input = source.join(name);
        let contents = fs::read(&input).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", input.display()))
        })?;
        let target = destination.join(name);
        if fs::read(&target).is_ok_and(|before| before == contents) {
            continue;
        }
        let temporary = target.with_extension("rs.tmp");
        fs::write(&temporary, contents)?;
        #[cfg(windows)]
        if let Ok(info) = target.metadata()
            && info.permissions().readonly()
        {
            let mut permissions = info.permissions();
            permissions.set_readonly(false);
            fs::set_permissions(&target, permissions)?;
        }
        fs::rename(temporary, target)?;
    }
    Ok(())
}
